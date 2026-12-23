//! Databases larger than 1 GiB, where the locking protocol's bytes are.
//!
//! Invariant: **a database that has grown past 1 GiB is folded, closed, opened
//! again and read beside another process's writer with every row intact, whether
//! the page at the 1 GiB mark is empty or holds data an older release put there.**
//!
//! The locking protocol locks 512 bytes at the 1 GiB mark. A Windows byte range
//! lock is mandatory, so those bytes cannot be read or written the ordinary way
//! while another handle holds one. From 2.0.7 the page they are in is never
//! handed out. A file an older release wrote can hold data in it: the board's
//! 1.9 GB database did, and every open of it failed with `disk I/O error` on
//! Windows while the same file opened on Linux, where the locks are advisory.
//!
//! The older file is made here by the engine itself, on a file system that
//! answers "no page" when asked which pages the lock bytes are in. That is the
//! one difference between the releases that matters to the layout.

use std::io::{BufRead, BufReader, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Arc;
use std::time::SystemTime;

use inillucent_base::testing::ScratchDir;
use inillucent_compat::cliproc::program;
use inillucent_engine::connect::Database;
use inillucent_engine::ImportedDatabase;
use inillucent_exec::physical::Params;
use inillucent_tree::datum::OwnedDatum;
use inillucent_vfs::os::OsVfs;
use inillucent_vfs::path::DbPath;
use inillucent_vfs::{
    AccessMode, DeviceCharacteristics, FileIdentity, FileLock, OpenOptions, SharedMemory, SyncMode,
    Vfs, VfsFile, VfsResult,
};

/// Where the lock bytes start.
const LOCK_BYTES_AT: u64 = 0x4000_0000;

/// The page size, the engine's default.
const PAGE_SIZE: usize = 32_768;

/// Pages of cache, small enough that most reads come from the file.
const FRAMES: usize = 1024;

/// How long each row's value is, the size the ticket's reproduction uses.
const VALUE: usize = 600_000;

/// How many rows are written: 1.14 GB of values.
const ROWS: i64 = 1_900;

/// How many rows one transaction inserts.
const BATCH: i64 = 100;

/// The operating system's file system, handing out the page at the lock bytes
/// as releases before 2.0.7 did.
#[derive(Debug)]
struct OlderVfs(OsVfs);

impl Vfs for OlderVfs {
    fn name(&self) -> &str {
        self.0.name()
    }
    fn open(&self, path: &DbPath, options: OpenOptions) -> VfsResult<Box<dyn VfsFile>> {
        Ok(Box::new(OlderFile(self.0.open(path, options)?)))
    }
    fn delete(&self, path: &DbPath, sync_dir: bool) -> VfsResult<()> {
        self.0.delete(path, sync_dir)
    }
    fn rename(&self, from: &DbPath, to: &DbPath) -> VfsResult<()> {
        self.0.rename(from, to)
    }
    fn access(&self, path: &DbPath, mode: AccessMode) -> VfsResult<bool> {
        self.0.access(path, mode)
    }
    fn full_pathname(&self, path: &DbPath) -> VfsResult<DbPath> {
        self.0.full_pathname(path)
    }
    fn randomness(&self, output: &mut [u8]) -> VfsResult<()> {
        self.0.randomness(output)
    }
    fn current_time(&self) -> VfsResult<SystemTime> {
        self.0.current_time()
    }
    fn temp_path(&self, prefix: &str) -> VfsResult<DbPath> {
        self.0.temp_path(prefix)
    }
    fn sleep(&self, micros: u64) -> VfsResult<()> {
        self.0.sleep(micros)
    }
}

/// A file of [`OlderVfs`].
#[derive(Debug)]
struct OlderFile(Box<dyn VfsFile>);

impl VfsFile for OlderFile {
    fn read_exact_at(&self, offset: u64, output: &mut [u8]) -> VfsResult<()> {
        self.0.read_exact_at(offset, output)
    }
    fn write_all_at(&self, offset: u64, input: &[u8]) -> VfsResult<()> {
        self.0.write_all_at(offset, input)
    }
    fn file_size(&self) -> VfsResult<u64> {
        self.0.file_size()
    }
    fn truncate(&self, size: u64) -> VfsResult<()> {
        self.0.truncate(size)
    }
    fn sync(&self, mode: SyncMode) -> VfsResult<()> {
        self.0.sync(mode)
    }
    fn lock(&self, level: FileLock) -> VfsResult<()> {
        self.0.lock(level)
    }
    fn unlock(&self, level: FileLock) -> VfsResult<()> {
        self.0.unlock(level)
    }
    fn lock_level(&self) -> FileLock {
        self.0.lock_level()
    }
    fn check_reserved_lock(&self) -> VfsResult<bool> {
        self.0.check_reserved_lock()
    }
    fn device_characteristics(&self) -> DeviceCharacteristics {
        self.0.device_characteristics()
    }
    fn shared_memory(&self) -> VfsResult<Option<Arc<dyn SharedMemory>>> {
        self.0.shared_memory()
    }
    fn file_identity(&self) -> VfsResult<FileIdentity> {
        self.0.file_identity()
    }
    /// The one answer that differs: no page is held back.
    fn pages_under_the_lock_bytes(&self, _page_size: u64) -> Vec<u64> {
        Vec::new()
    }
}

/// Returns a row's value: its id and position repeated, so a page of one row
/// read in place of another's is seen.
///
/// @param id - the row
fn value_of(id: i64) -> Vec<u8> {
    (0..VALUE as u64 / 8)
        .flat_map(|at| (((id as u64) << 32) | at).to_le_bytes())
        .collect()
}

/// Fills a new database past 1 GiB and folds it.
///
/// @param engine - the empty database
fn fill(engine: &mut ImportedDatabase) {
    let mut run = |sql: &str, params: &Params| {
        engine
            .execute_any(sql, params)
            .unwrap_or_else(|error| panic!("{sql} failed: {error:?}"));
    };
    run(
        "CREATE TABLE t (id INTEGER PRIMARY KEY, v BLOB)",
        &Params::new(),
    );
    for first in (1..=ROWS).step_by(BATCH as usize) {
        run("BEGIN", &Params::new());
        for id in first..(first + BATCH).min(ROWS + 1) {
            let params =
                Params::from_values(vec![OwnedDatum::Int(id), OwnedDatum::Blob(value_of(id))]);
            run("INSERT INTO t VALUES (?1, ?2)", &params);
        }
        run("COMMIT", &Params::new());
    }
    run("PRAGMA wal_checkpoint(TRUNCATE)", &Params::new());
}

/// Opens the file again and checks rows, one at a time, against what was written.
///
/// @param path - the database
/// @param rows - the rows to read
fn check_rows(path: &Path, rows: impl Iterator<Item = i64>) {
    let database = Database::open_with(path, FRAMES).expect("the file opens again");
    let connection = database.session();
    for id in rows {
        let read = connection
            .query(&format!("SELECT v FROM t WHERE id = {id}"))
            .unwrap_or_else(|error| panic!("row {id} was not read: {error:?}"));
        let intact = matches!(
            read.first().and_then(|row| row.first()),
            Some(OwnedDatum::Blob(value)) if *value == value_of(id)
        );
        assert!(intact, "row {id} is not what was written");
    }
}

/// Returns the first column of a query's first row, as text, on a fresh open.
///
/// @param path - the database
/// @param sql - the query
fn answer(path: &Path, sql: &str) -> String {
    let database = Database::open_with(path, FRAMES).expect("the file opens again");
    let rows = database
        .session()
        .query(sql)
        .unwrap_or_else(|error| panic!("{sql} failed: {error:?}"));
    match rows.first().and_then(|row| row.first()) {
        Some(OwnedDatum::Text(text)) => String::from_utf8_lossy(text).into_owned(),
        Some(OwnedDatum::Int(number)) => number.to_string(),
        other => format!("{other:?}"),
    }
}

/// Returns whether the page at the lock bytes holds anything but zeros.
///
/// Read with no lock held, so Windows answers it like any other page.
///
/// @param path - the database
fn the_lock_page_holds_data(path: &Path) -> bool {
    let mut file = std::fs::File::open(path).expect("the file opens");
    file.seek(SeekFrom::Start(LOCK_BYTES_AT)).expect("a seek");
    let mut page = vec![0u8; PAGE_SIZE];
    file.read_exact(&mut page)
        .expect("the file is longer than 1 GiB and one page");
    page.iter().any(|byte| *byte != 0)
}

/// Runs `body` while a shell in another process holds the write lock.
///
/// @param path - the database
/// @param body - what to do meanwhile
fn beside_a_writer(path: &Path, body: impl FnOnce()) {
    let mut child = Command::new(program("inillucent-shell"))
        .arg(path)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .expect("a shell starts");
    let (Some(mut input), Some(output)) = (child.stdin.take(), child.stdout.take()) else {
        panic!("a shell has no pipes");
    };
    input
        .write_all(b"BEGIN IMMEDIATE;\nSELECT 'holding';\n")
        .and_then(|()| input.flush())
        .expect("the shell takes its input");
    let mut line = String::new();
    BufReader::new(output)
        .read_line(&mut line)
        .expect("the shell answers");
    assert_eq!(line.trim(), "holding", "the shell holds the write lock");
    body();
    drop(input);
    let _ = child.wait();
}

/// Makes a folder for one case and names the database in it.
///
/// @param name - the case
fn area(name: &str) -> (ScratchDir, PathBuf) {
    let scratch = ScratchDir::new(&format!("past-one-gigabyte-{name}-{}", std::process::id()));
    let path = scratch.path().join("large.rdb");
    (scratch, path)
}

/// **A new database grown past 1 GiB leaves the page at the lock bytes empty,
/// and folds, reopens and reads back whole.**
#[test]
fn a_new_file_grows_past_the_lock_bytes_and_keeps_every_row() {
    let (_scratch, path) = area("new");
    let mut engine =
        ImportedDatabase::create_on(Arc::new(OsVfs::new()), path.clone(), PAGE_SIZE, FRAMES)
            .expect("a new file is created");
    fill(&mut engine);
    drop(engine);
    assert!(
        !the_lock_page_holds_data(&path),
        "the page at the lock bytes was written"
    );
    check_rows(&path, 1..=ROWS);
    assert_eq!(answer(&path, "PRAGMA integrity_check"), "ok");
}

/// **A file with data in the page at the lock bytes opens, reads beside another
/// process's writer, takes writes and folds.**
///
/// Without `windows_lock_page` the read beside the writer fails on Windows with
/// `another process has locked a portion of the file`.
#[test]
fn a_file_with_data_at_the_lock_bytes_reads_beside_a_writer_and_folds() {
    let (_scratch, path) = area("older");
    let mut engine = ImportedDatabase::create_on(
        Arc::new(OlderVfs(OsVfs::new())),
        path.clone(),
        PAGE_SIZE,
        FRAMES,
    )
    .expect("a new file is created");
    fill(&mut engine);
    drop(engine);
    assert!(
        the_lock_page_holds_data(&path),
        "the file was meant to hold data at the lock bytes, as an older release's does"
    );

    beside_a_writer(&path, || check_rows(&path, 1..=ROWS));

    // The rows around the 1 GiB mark go, which frees the page, and one row that
    // needs new pages arrives.
    let last = LOCK_BYTES_AT as i64 / VALUE as i64;
    let gone = (last - 60)..=(last + 60);
    {
        let database = Database::open_with(&path, FRAMES).expect("the file opens again");
        let connection = database.session();
        connection
            .execute_batch(&format!(
                "DELETE FROM t WHERE id BETWEEN {} AND {}; \
                 INSERT INTO t VALUES (100000, zeroblob({VALUE})); \
                 PRAGMA wal_checkpoint(TRUNCATE)",
                gone.start(),
                gone.end()
            ))
            .expect("the file takes writes and folds");
    }
    check_rows(&path, (1..=ROWS).filter(|id| !gone.contains(id)));
    assert_eq!(
        answer(&path, "SELECT count(*) FROM t"),
        (ROWS - 121 + 1).to_string()
    );
    assert_eq!(answer(&path, "PRAGMA integrity_check"), "ok");
}
