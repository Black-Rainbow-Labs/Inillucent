//! `ATTACH`, `DETACH`, and the temporary database a connection makes for
//! itself.
//!
//! Invariant: **a schema is a file, and a handle is this connection's name for
//! one of its trees.** The file numbers its own trees, writes those numbers into
//! its catalog rows and into every log record, and knows nothing about any other
//! file. The connection numbers the trees of *every* file it holds, so that a
//! plan can say "read tree 3,221,225,472" and mean exactly one tree. `main`'s
//! two numbers are the same number, which is what makes a connection that never
//! attached anything the connection it was before this module existed.
//!
//! ## What `ATTACH` may not do
//!
//! `main` and `temp` are not names another database can take, a name in use is
//! in use, and a file may not be attached past the limit. Each of those is a
//! refusal by name rather than a silent second binding, because every one of
//! them would otherwise be a query that reads a different table from the one it
//! names - the worst failure this engine has.
//!
//! ## Why `DETACH` is refused inside a transaction
//!
//! SQLite refuses it, and the reason is the same here: the schemas are numbered
//! in attachment order, an open transaction's participant set is recorded by
//! those numbers, and removing one from the middle would renumber a set that is
//! already being counted. Refusing is not a limitation being worked around; it
//! is the rule that makes the participant set mean something.

use std::path::PathBuf;
use std::sync::Arc;

use inillucent_base::error::{confinement_refusal, refusal, statement_refusal};
use inillucent_base::DbResult;
use inillucent_pool::{Database, Options};
use inillucent_vfs::memory::MemoryVfs;
use inillucent_vfs::{DbPath, Vfs};

use super::recovery::{open_file, OpenedFile};
use super::{
    load_schema, Attached, ImportedDatabase, LoadedSchema, FIRST_ATTACHED, FIRST_CREATED_ROOT,
    MAIN, MAX_ATTACHED,
};

/// The name a caller writes to ask for a database with no file behind it.
pub const IN_MEMORY: &[u8] = b":memory:";

/// The name of the connection's own temporary database.
pub const TEMP: &[u8] = b"temp";

impl ImportedDatabase {
    /// Returns the schema one name refers to, when this connection holds it.
    ///
    /// @param name - the name as a statement wrote it
    pub(crate) fn schema_named(&self, name: &[u8]) -> Option<usize> {
        if name.eq_ignore_ascii_case(b"main") {
            return Some(MAIN);
        }
        if name.eq_ignore_ascii_case(TEMP) {
            return Some(super::TEMP);
        }
        self.session_state
            .attached
            .iter()
            .position(|held| held.name.eq_ignore_ascii_case(name))
            .map(|nth| nth.saturating_add(FIRST_ATTACHED))
    }

    /// Returns the name a statement writes for one schema.
    ///
    /// The inverse of [`ImportedDatabase::schema_named`], for code that has a
    /// schema number and must build SQL that names it.
    ///
    /// @param at - the schema, as the binder numbers them
    pub(crate) fn schema_name_of(&self, at: usize) -> Vec<u8> {
        if at == MAIN {
            return b"main".to_vec();
        }
        if at == super::TEMP {
            return TEMP.to_vec();
        }
        self.session_state
            .schema_at(at)
            .map(|held| held.name.clone())
            .unwrap_or_default()
    }

    /// Adds a database file to this connection under a name.
    ///
    /// The file is created when it is not there, which is what `ATTACH` does:
    /// naming a database that does not exist yet is how one is made.
    ///
    /// **`KEY` chooses the file system the attachment is opened on.** A key
    /// opens it through an encrypting one, `KEY ''` through the operating
    /// system's, and no `KEY` clause through whichever `main` uses, with
    /// `main`'s key - which is SQLCipher's rule, so a script that attaches a
    /// second encrypted database under one passphrase needs no change.
    ///
    /// @param file - the path, as the statement's literal
    /// @param name - the name it will be known by
    /// @param key - the `KEY` clause's text, if there was one
    pub(crate) fn attach(&mut self, file: &[u8], name: &[u8], key: Option<&[u8]>) -> DbResult<()> {
        if name.eq_ignore_ascii_case(b"main") || name.eq_ignore_ascii_case(TEMP) {
            return Err(refusal(format!(
                "database {} is already in use",
                String::from_utf8_lossy(name)
            )));
        }
        if self
            .session_state
            .attached
            .iter()
            .any(|held| held.name.eq_ignore_ascii_case(name))
        {
            return Err(refusal(format!(
                "database {} is already in use",
                String::from_utf8_lossy(name)
            )));
        }
        // `SQLITE_ERROR` (1), as the pinned reference answers; `refusal` would
        // answer `SQLITE_MISUSE` (21).
        if self.session_state.attached.len() >= MAX_ATTACHED {
            return Err(statement_refusal(format!(
                "too many attached databases - max {MAX_ATTACHED}"
            )));
        }
        let mut keyed = false;
        let (vfs, path, held) = if file == IN_MEMORY || file.is_empty() {
            let vfs: Arc<dyn Vfs> = Arc::new(MemoryVfs::new());
            (
                vfs,
                DbPath::from(format!("/memory/{}.db", String::from_utf8_lossy(name)).as_str()),
                None,
            )
        } else {
            let text = String::from_utf8_lossy(file).into_owned();
            let key = self.attachment_key(key)?;
            // **A confined process refuses the path here, by name.** The VFS
            // refuses it too, and that is the guarantee - but the VFS has only
            // an extended result code to answer with, and an agent told
            // "access permission denied" cannot tell a confinement from a file
            // it lacks rights to. `ATTACH` is the statement that can reach a
            // database outside `--root`, so it is the one that says what
            // happened.
            let path = match inillucent_vfs::confine::process_root() {
                None => DbPath::from(text.as_str()),
                Some(root) => match root.admit(&text) {
                    Ok(inside) => DbPath::new(inside),
                    Err(refused) => return Err(confinement_refusal(refused.message())),
                },
            };
            let held = path.as_path().to_path_buf();
            keyed = key.is_some();
            crate::encryption::check_the_file_matches_the_key(&held, key.as_ref())?;
            let vfs = crate::encryption::file_system(key, self.storage.page_size)?;
            (vfs, path, Some(held))
        };
        self.attach_file(vfs, path, held, name.to_vec(), None)
            .map_err(|error| crate::encryption::explain_a_wrong_key(error, keyed))
    }

    /// Decides the key an attachment is opened with.
    ///
    /// @param clause - the `KEY` clause's text, if there was one
    fn attachment_key(&self, clause: Option<&[u8]>) -> DbResult<Option<crate::EncryptionKey>> {
        match clause {
            Some([]) => Ok(None),
            Some(text) => Ok(Some(crate::EncryptionKey::parse(&String::from_utf8_lossy(
                text,
            )))),
            None => self.encryption_key(),
        }
    }

    /// Opens or creates one file and registers it as a schema of this
    /// connection.
    ///
    /// Shared by `ATTACH` and by the temporary database, which differs from an
    /// attachment in two ways and only two: it has no file, and it belongs to
    /// one connection rather than to the database.
    ///
    /// @param vfs - the file system the file and its log live on
    /// @param path - where the file is, on that file system
    /// @param held - the path to report, or `None` when there is no file
    /// @param name - the name a statement qualifies with
    /// @param session - the connection this schema belongs to, for a `temp`
    /// Makes the file an `ATTACH` names, when the path holds nothing.
    ///
    /// `ATTACH` on a path that holds nothing makes the database, which is what SQLite
    /// does and what makes `ATTACH ':memory:'` mean anything at all.
    ///
    /// An empty catalog is a catalog tree with no rows, not the absence of one: every
    /// later `CREATE TABLE` inserts into it, so the fresh file gets one before it is
    /// closed again.
    ///
    /// The page size is the connection's, because an attachment created here has no
    /// file to read one from; a file that already exists keeps its own.
    ///
    /// Split out of `attach_file` in task-2006, which design 1's two settings took
    /// past the 150 line bar `policy.rs` holds a new function to.
    ///
    /// @param vfs - the file system the attachment lives on
    /// @param path - where it lives
    fn create_if_absent(&self, vfs: &dyn Vfs, path: &DbPath) -> DbResult<()> {
        if vfs.access(path, inillucent_vfs::AccessMode::Exists)?
            && vfs.size_by_name(path)?.is_none_or(|length| length > 0)
        {
            return Ok(());
        }
        // **Created only if it is still empty once the lock is held.** Two
        // processes attaching the same new file both found nothing; the second
        // used to truncate the database the first had just written, as the
        // open of `main` did. The lock is held until `finish_new_file`, so
        // another process never reads the file before its catalog exists; see
        // `Database::create_held`.
        let created = Database::create_held(
            vfs,
            path,
            Options::default()
                .with_page_size(self.storage.page_size)
                .with_frames(self.storage.frames.max(64)),
            true,
        )?;
        let Some(mut fresh) = created else {
            return Ok(());
        };
        let _ = inillucent_catalog::paged::write_new_catalog(&mut fresh)?;
        fresh.finish_new_file()?;
        drop(fresh);
        Ok(())
    }

    pub(crate) fn attach_file(
        &mut self,
        vfs: Arc<dyn Vfs>,
        path: DbPath,
        held: Option<PathBuf>,
        name: Vec<u8>,
        session: Option<u64>,
    ) -> DbResult<()> {
        self.create_if_absent(vfs.as_ref(), &path)?;
        // **A hot rollback journal is replayed before anything reads a
        // page, exactly as `ImportedDatabase::open_on` does for `main`.**
        // An attached file checkpoints in place the same way `main` does, so
        // one a previous process left mid-checkpoint - by crashing, or by
        // being attached here straight off a crash - is describing a
        // database that cannot be trusted until its pre-images are put back.
        // Skipping this for an attached file is what let `ATTACH` open such a
        // file, write and checkpoint into it, and retire the log segments
        // that could have rebuilt it - after which the file's own hot journal
        // is stale and a later `main` open of it would replay old pages back
        // over the newer ones this session wrote.
        crate::recovery::replay_hot_journal_holding_the_log(vfs.as_ref(), &path)?;
        let doubtful = self.doubt_for(&path)?;
        let in_doubt = !doubtful.is_empty();
        let OpenedFile {
            mut database,
            wal,
            catalog_tree,
            // An attachment's own recovery is reported by the statement that
            // attached it rather than kept, because `PRAGMA` and the result
            // envelope both describe the connection's main file.
            recovery: _,
            highest_txn,
        } = open_file(&vfs, &path, self.storage.frames, &doubtful)?;
        // **This attachment gets its own rollback journal, matching `main`.**
        // `Pool::checkpoint` writes an attached file's pages in place exactly
        // as it does `main`'s, so without this a checkpoint interrupted on an
        // attached file is exactly as unrecoverable as `main` used to be
        // before `journal_for` existed. The mode is the connection's, not a
        // per-file choice - `PRAGMA journal_mode` names the whole connection
        // - but the page size is this file's own, read off the file it just
        // opened, because an attached file can have been created at a
        // different page size than this connection's default.
        let journal = super::journal_for(self.pragmas.journal_mode()).map(|protection| {
            inillucent_pool::journal::Journal::new(
                Arc::clone(&vfs),
                &path,
                protection,
                database.page_size(),
            )
        });
        database.pool().set_journal(journal);
        // **And the fold's protection follows the mode** (task-2000, design 1a).
        // Under `wal` the fold appends an after image of every page it is about
        // to write to the log it already has, so it asks the journal for
        // nothing; the journal stays in place for an eviction, which is undo and
        // needs a pre image. See `Pool::fold_protected_by_log`.
        database.pool().set_fold_protected_by_log(
            self.pragmas.journal_mode() == inillucent_pool::journal::JournalMode::Wal,
        );
        // **And the owner replays whenever this cache is thrown away**
        // (task-2000, design 1b). With the fold lazy, a connection holds dirty
        // pages between statements, so a take where another process has folded
        // finds a cache that is stale and dirty at once. `resync_from_file`
        // replays the log from the file's own checkpoint on every such take,
        // which is what makes dropping those frames rather than refusing them
        // lose nothing. See `Database::replayed_by_its_owner`.
        database.set_replayed_by_its_owner(true);
        // **The connection has one transaction counter and now two logs.** A
        // file attached mid-session may hold higher numbers than anything this
        // connection has issued, and a number reused across the two would make
        // a crashed run's records replay under a live transaction's commit.
        self.writing.raise_transactions_past(highest_txn);

        // A temporary database is schema one whoever it belongs to; an
        // attachment takes the next number after the ones already there.
        let index = match session {
            Some(_) => super::TEMP,
            None => self
                .session_state
                .attached
                .len()
                .saturating_add(FIRST_ATTACHED),
        };
        let mut next = self.schema.next_handle;
        let mut take = |count: u32| -> u32 {
            let handle = next;
            next = next.saturating_add(count);
            handle
        };
        let catalog_handle = take(1);
        let loaded = load_schema(
            &database,
            catalog_tree,
            index,
            &name,
            catalog_handle,
            &mut |_local| take(1),
        )?;
        if next <= self.schema.next_handle {
            return Err(refusal(
                "this connection holds too many attached objects to name them all",
            ));
        }
        self.schema.next_handle = next;

        let LoadedSchema {
            trees,
            layouts,
            covering,
            entries,
            tables: _,
            schema_info,
            handles,
            skipped,
            highest_identifier,
        } = loaded;
        // **And this file's tail, now that its schema has been read**
        // (task-2070). See `engine::open::header_accounts_for_every_object`.
        if crate::engine::open::header_accounts_for_every_object(&entries, &database) {
            database.trim_to_page_count()?;
        }
        for root in trees.keys() {
            self.session_state.owner.insert(*root, index);
        }
        self.schema.trees.extend(trees);
        self.schema.layouts.extend(layouts);
        self.schema.covering.extend(covering);
        self.schema.skipped.extend(skipped);
        let held = Attached {
            name,
            path: held,
            vfs,
            database,
            wal,
            in_doubt,
            entries,
            next_root: highest_identifier.saturating_add(1).max(FIRST_CREATED_ROOT),
            handles,
            catalog_handle,
            schema_info,
            session,
        };
        match session {
            Some(_) => self.session_state.temps.push(held),
            None => self.session_state.attached.push(held),
        }
        self.publish_attached_schema()?;
        self.withdraw_indexes_written_without_their_collation()
    }

    /// Makes an attached file's tables visible to statements, connecting its virtual tables.
    ///
    /// **The virtual tables the file declares are connected as an open connects them.** Only
    /// `main` was walked, so an FTS5, R*Tree or fts5vocab table in an attached file answered
    /// `no module is connected`. The catalog is built again once the modules are connected,
    /// because a virtual table's columns are the module's answer and nobody could be asked before.
    fn publish_attached_schema(&mut self) -> DbResult<()> {
        self.rebuild_tables()?;
        self.refresh_catalog();
        self.connect_missing()?;
        self.rebuild_tables()?;
        self.refresh_catalog();
        Ok(())
    }

    /// Removes a database this connection attached.
    ///
    /// @param name - the name it was attached under
    pub(crate) fn detach(&mut self, name: &[u8]) -> DbResult<()> {
        // SQLite refuses `main` by name, and treats `temp` as a database that cannot
        // be attached or detached by name at all: `no such database: temp`.
        if name.eq_ignore_ascii_case(b"main") {
            return Err(refusal(format!(
                "cannot detach database {}",
                String::from_utf8_lossy(name)
            )));
        }
        if name.eq_ignore_ascii_case(TEMP) {
            return Err(refusal(format!(
                "no such database: {}",
                String::from_utf8_lossy(name)
            )));
        }
        let Some(at) = self.schema_named(name) else {
            return Err(refusal(format!(
                "no such database: {}",
                String::from_utf8_lossy(name)
            )));
        };
        // SQLite refuses to detach a database the open transaction has used and says
        // `database aux is locked`. This engine also refuses a detach while any write
        // batch is open, because the batch numbers its participants by position, and
        // that case keeps its own wording since SQLite allows it.
        if self.writing.touched() & crate::schema_bit(at) != 0 {
            return Err(refusal(format!(
                "database {} is locked",
                String::from_utf8_lossy(name)
            )));
        }
        // **A detach inside a transaction renumbers what the transaction recorded.** The
        // transaction names the schemas it wrote by position, and detaching an earlier one
        // moves every later one down; `Writing::schema_detached` moves the records with them.
        // It was refused instead, while SQLite runs `BEGIN; INSERT INTO a2.t ...; DETACH a1`
        // and commits the row. The schema being detached is never one the transaction wrote:
        // that is refused above as SQLite refuses it.
        let Some(nth) = at.checked_sub(FIRST_ATTACHED) else {
            return Err(refusal("cannot detach database main"));
        };
        let Some(mut held) = (nth < self.session_state.attached.len())
            .then(|| self.session_state.attached.remove(nth))
        else {
            return Err(refusal(format!(
                "no such database: {}",
                String::from_utf8_lossy(name)
            )));
        };
        self.pragmas.database_detached(at);
        // **Its handles go with it.** A plan built while it was attached names
        // trees this connection no longer holds; the statement cache is emptied
        // by `refresh_catalog` below, and these maps are emptied here so that a
        // handle cannot be answered by a tree that was detached.
        let gone: Vec<u32> = self
            .session_state
            .owner
            .iter()
            .filter(|(_, owner)| **owner == at)
            .map(|(root, _)| *root)
            .collect();
        for root in gone {
            self.session_state.owner.remove(&root);
            self.schema.trees.remove(&root);
            self.schema.layouts.remove(&root);
            self.schema.covering.remove(&root);
            for roots in self.schema.covering.values_mut() {
                roots.retain(|kept| *kept != root);
            }
        }
        // **Every schema after it moves down one.** The binder numbers schemas
        // by their position, so a gap would make `aux2` answer to the number
        // `aux3` was bound under - which is a statement reading a different
        // file from the one it names.
        let moved: Vec<(u32, usize)> = self
            .session_state
            .owner
            .iter()
            .filter(|(_, owner)| **owner > at)
            .map(|(root, owner)| (*root, owner.saturating_sub(1)))
            .collect();
        for (root, owner) in moved {
            self.session_state.owner.insert(root, owner);
        }
        self.writing.schema_detached(at);
        // The virtual tables the file declared go with it, and the schemas after it move down
        // one as the owner map above did.
        self.session_state
            .virtual_tables
            .retain(|_, connected| connected.arguments.database != at);
        for connected in self.session_state.virtual_tables.values_mut() {
            if connected.arguments.database > at {
                connected.arguments.database = connected.arguments.database.saturating_sub(1);
            }
        }
        // **Each later file's own `sqlite_schema` moves with it.** Its declaration was
        // built under the file's old number, and the binder matches `a2.sqlite_schema`
        // by number, so without this `a2.sqlite_schema` is "no such table" once an
        // earlier file is detached, while SQLite still answers it.
        for later in self.session_state.attached.iter_mut().skip(nth) {
            later.schema_info.database = later.schema_info.database.saturating_sub(1);
        }
        // The log is folded into the file before the file goes, so that what is
        // left on disk is a database rather than a database and a log nobody
        // will open again.
        // **Only a database that has a file.** `ATTACH ':memory:'` keeps its pages and its log in
        // memory and the drop below frees both, so folding the log into pages that are about to be
        // freed was most of what a detach cost: 140 of 170 microseconds, which made 40,000
        // attaches and detaches take 6.8 s against SQLite's 0.26 s.
        if held.path.is_some() {
            held.database.checkpoint()?;
        }
        drop(held);
        // The indexes withdrawn from the file that went are forgotten, and the later files'
        // numbers move down with their schemas.
        self.schema
            .repairs
            .unusable_indexes
            .retain(|(database, _)| *database != at);
        for (database, _) in &mut self.schema.repairs.unusable_indexes {
            if *database > at {
                *database = database.saturating_sub(1);
            }
        }
        self.rebuild_tables()?;
        self.refresh_catalog();
        Ok(())
    }
}
