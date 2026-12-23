# How the relational engine works

This page describes the SQL half of inillucent: how rows are stored, how a transaction commits, what
the log holds, what happens on the next open after a crash, and what a checkpoint, a backup and
`--root` do. [Architecture](architecture.md) describes the other half, the retrieval engine.
[Architecture in one page](architecture-overview.md) is a shorter version of both.

The page is for two readers. One is an operator who needs to know what a crash can cost. The other
is an engineer who is about to change the engine. Neither needs to have built a database before.
Each rule on this page names the test that checks it.

## Terms used on this page

| Term | What it means here |
|---|---|
| **Page** | The fixed size block the database file is divided into. Every read and write moves whole pages. The default is 32,768 bytes. |
| **Frame** | One slot in the buffer pool. A frame holds one page. |
| **Buffer pool** | The pages the engine keeps in memory, so a read does not go to the disk. `PRAGMA cache_size` sets its size. |
| **Pin** | Holding a page in its frame while code reads it, so the buffer pool cannot evict that page during the read. |
| **B+tree** | The structure a table or an index is stored in. Rows sit only in the bottom pages, and the pages above hold keys and page numbers. |
| **Leaf** | A page at the bottom of a B+tree. Leaves hold the rows. |
| **WAL** | The write ahead log. Records are appended to it before the database file changes. In inillucent it exists in every journal mode, in files named `<database>-wal.NNNNNNNNNN`. |
| **LSN** | Log sequence number: the byte position of a record in the log. Every page stores the LSN of the last record applied to it. |
| **Redo** | Applying a log record to a page during recovery, so the page gets a change the file did not have yet. |
| **Undo** | Putting back what a transaction changed when it rolls back. |
| **Checkpoint** | Writing the changed pages from memory into the database file, then deleting the log that is no longer needed. The engine code calls this a fold. |
| **fsync** | The operating system call that makes written bytes reach the disk. It is the slow part of a commit. |
| **Snapshot** | The state of the database at one moment. A reader with a snapshot sees the same rows for the whole of its transaction. |
| **Group commit** | Several commits that share one log write and one fsync. |
| **Journal mode** | `PRAGMA journal_mode`. In inillucent it chooses how a checkpoint is protected against a crash. It does not change where a commit goes: a commit always goes to the log. |

[The glossary](glossary.md) has these terms and more, one sentence each.

## Defaults

These are the values a new connection starts with. Each was read from the source and printed by
`PRAGMA <name>` against the 1.0.29 release build.

| Setting | Default | Where the source sets it |
|---|---|---|
| `page_size` | `32768` bytes. `PRAGMA page_size = N` and `VACUUM` do not change it. The engine API `Database::open_at` can create a file with 8192, 16384 or 65536 byte pages | `PAGE_SIZE` in `crates/inillucent-engine/src/connect.rs`, `PageSize::DEFAULT` in `crates/inillucent-pool/src/page.rs` |
| `cache_size` | `-131072`, which is 131,072 KiB: 4,096 frames of 32 KiB, or 128 MiB | `DEFAULT_FRAMES` in `crates/inillucent-engine/src/lib.rs` |
| largest `cache_size` | 262,144 frames. A larger request fails with the status `too_big` | the `CacheSize` row in `crates/inillucent-base/src/limits.rs` |
| `journal_mode` | `delete` | `Pragmas::fresh`, and the `journal_mode` handler in `crates/inillucent-engine/src/pragma/tuning.rs` |
| `synchronous` | `2`, which is `FULL` | `Synchronous` in `crates/inillucent-wal/src/writer.rs` |
| `busy_timeout` | `5000` milliseconds | `DEFAULT_BUSY_MILLIS` in `crates/inillucent-pool/src/file.rs` |
| `locking_mode` | `normal` | the `locking_mode` handler in `crates/inillucent-engine/src/pragma/tuning.rs` |

Run the same check yourself:

```sh
inillucent create demo.rdb
inillucent --db demo.rdb query "PRAGMA page_size"      # 32768
inillucent --db demo.rdb query "PRAGMA cache_size"     # -131072
inillucent --db demo.rdb query "PRAGMA journal_mode"   # delete
inillucent --db demo.rdb query "PRAGMA synchronous"    # 2
inillucent --db demo.rdb query "PRAGMA busy_timeout"   # 5000
inillucent --db demo.rdb query "PRAGMA locking_mode"   # normal
```

---

## 1. How the parts fit together

```mermaid
flowchart TB
    SQL["SQL text"] --> Parse["Parse, bind and plan<br/>inillucent-sql"]
    Catalog["Table and index definitions<br/>inillucent-catalog"] --> Parse
    Parse --> Exec["Run the plan in batches<br/>inillucent-exec"]
    Exec --> Engine["Locks, transactions, checkpoints<br/>inillucent-engine"]
    Engine --> Tree["B+trees<br/>inillucent-tree"]
    Engine --> Wal["The log<br/>inillucent-wal"]
    Tree --> Pool["Buffer pool<br/>inillucent-pool"]
    Tree --> Wal
    Pool --> Vfs["Files, locks, clocks<br/>inillucent-vfs"]
    Wal --> Vfs
```

A statement moves down this picture in five steps.

1. **Parse.** `inillucent-sql` turns the text into a syntax tree. It reads no file and needs no
   catalog. A parse error carries a byte offset into the statement.
2. **Bind.** Names become columns, checked against a snapshot of the catalog. The binder decides
   here whether the statement reads or writes. `--readonly` refuses on that decision, so
   `SELECT 1; DROP TABLE t` is refused and a `SELECT` that contains the word "delete" is not.
3. **Plan.** The planner first copies each derived table, view and CTE into the query where SQLite
   would, and plans an outer join the `WHERE` cannot null extend as an inner join. Then it picks an
   access path and a join order. For up to eight tables joined without an outer join or a
   `CROSS JOIN` between them, it prices every order. For more, it builds orders one table at a
   time and keeps the cheapest ten of them at each step, as SQLite does. It keeps the
   written order when no order it built is cheaper. A
   derived table that stays a subquery is sized the way SQLite sizes
   it: a `SELECT` with no `FROM` clause is one row, a `UNION` adds its arms, and a constant `LIMIT`
   caps it. A small one becomes the outer loop. `EXPLAIN QUERY PLAN` prints its choice as SQLite's tree.
4. **Compile.** The plan becomes a chain of operators. The compiled form is cached by statement text,
   so preparing the same text again is a lookup.
5. **Run.** Batches of column values flow up the chain. A statement runs to the end on its first
   step and keeps the rows it produced. That is why `total` in a result is an exact count.

**A runtime error in the middle of a result.** SQLite evaluates a result one row at a time, so a row that raises an error is preceded by every row
before it. The engine evaluates a batch of up to 2048 rows at a time. `Project` and `Filter` stop at
the first row that fails and push the rows before it downstream before they return the error, and the
`DISTINCT` operator sends each new row on when it is found instead of holding the rows until the end.
A `LIMIT` that is satisfied by those rows ends the statement without the error, as SQLite does,
because the failing row is never reached. A compound query made only of `UNION ALL` arms with no
`ORDER BY` hands out each arm's rows as it goes. `UNION`, `EXCEPT`, `INTERSECT`, a sort and an
aggregate build their whole answer first, so no row comes out before the error in those. The rows are
kept beside the error. A constant right operand of `AND` or `OR` in a result column, such as
`abs(-9223372036854775808)`, is evaluated before the first row of the result is projected, because SQLite
evaluates it once up front and fails before it returns anything. `Statement::step` returns them and then the error, `inillucent-shell` prints them
before the error line, the driver puts them in `Error::partial`, and `inillucent query` and the MCP
server put them in the failure's `rows` member.

**Checked by:** the `engine` and `differential` test tiers. The `differential` tier runs the same SQL
through inillucent and a pinned SQLite 3.53.4 and compares the answers.

---

## 2. Who owns what

Each crate knows about the layer below it and nothing above it.

| Layer | Crate | What it knows | What it must not know |
|---|---|---|---|
| file system | `inillucent-vfs` | files, locks, clocks, randomness | anything above it |
| buffer pool | `inillucent-pool` | frames, page headers, the free map, values stored outside a page, the rollback journal | what a column is called |
| log | `inillucent-wal` | log segments, the record format, group commit, the recovery scan | pages and trees |
| B+trees | `inillucent-tree` | pages, keys, row bytes, collations | what a column is called |
| transactions | `inillucent-txn` | snapshots, the writer slot, undo, savepoints | SQL |
| SQL front end | `inillucent-sql` | parsing, binding, planning | files |
| execution | `inillucent-exec` | operators, batches, expressions | names |
| catalog | `inillucent-catalog` | `sqlite_schema`, root pages, declared types | plans |
| the database | `inillucent-engine` | all of the above, assembled into a database a caller opens | nothing is above it inside the engine |

Three rules follow from this table.

- **`inillucent-vfs` is the only crate that touches a file.** A test can therefore replace the disk
  with a simulated one, and the crash tests use that to fail a chosen write or sync. `--root` is
  enforced in `inillucent-vfs` for the same reason (section 8). Encryption at rest is a file system
  that wraps the operating system's one for the same reason: every file the engine opens goes
  through it, and no crate above it knows whether the database is encrypted. See
  [Encryption at rest](encryption.md).
- **The log does not depend on the buffer pool.** A log record stores a page number as a plain
  `u64`. The pool is told the highest LSN that is safe on disk, and it refuses to write a page whose
  LSN is at or above that number. The log therefore reaches the disk before any page it describes.
- **The parser sits below the catalog.** The catalog uses the parser to read the `CREATE` text it
  stores. A parse needs no catalog, so the binder works against a read only view of the catalog and
  does no file access.

**Checked by:** `docs/invariants/layering.toml` lists which crate may depend on which.
`cargo test -p inillucent-compat --test tooling policy::` reads every crate's manifest and fails on a
dependency the file does not allow. The same test fails on an unformatted crate, on `unsafe` code
outside the operating system layer, and on a module that does not state its invariant.

---

## 3. Storage: pages and the buffer pool

A database is one file of equal sized pages. Page 0 and page 1 are the two copies of the meta page,
which records the page size, the catalog's root page, the free map and the log position of the last
checkpoint. The format version is at byte 8 of the meta page (section 6). Every other page belongs to
a B+tree, to the free map, or to a value too large to fit in its leaf.

Every page carries a checksum and the LSN of the last log record applied to it. A page whose
checksum fails is reported as damage. Recovery also treats a page whose checksum fails as a page
with no LSN, so every log record for that page is applied again.

The page that holds byte 1 GiB of the file is never given to data. The locking protocol locks bytes
from that offset, as SQLite does, and on Windows a byte range lock stops every other handle from
reading or writing the bytes it covers. SQLite never allocates that page. Before version 2.0.7 the
free map handed it out like any other page, so on Windows a file larger than 1 GiB that two
processes had open failed reads and folds with `disk I/O error`, and a fold that failed part way
left the file damaged.

A file an older release wrote keeps whatever it already stores in that page. On Windows those 512
bytes are read and written through a mapped view when a lock refuses the ordinary call, because
Windows does not apply byte range locks to a mapped view. The lock offsets are the same in every
release, so an older release and a newer one still exclude each other. Once the data in the page is
deleted, the page is never used again.

### The buffer pool

The buffer pool holds pages in frames. A frame's memory is taken the first time the frame is used,
so a large `cache_size` costs little until pages are read into it.

| What you want | What to run |
|---|---|
| See the pool size | `PRAGMA cache_size`. A negative number is KiB, a positive number is pages |
| Make the pool larger | `PRAGMA cache_size = -524288` for 512 MiB |
| Make the pool smaller | a smaller `cache_size`. The pool keeps the memory it has and uses fewer frames |
| See hits, misses and evictions | `.stats` in `inillucent-shell` |

`PRAGMA cache_size` above 262,144 frames fails with `too_big`. At 32 KiB pages that ceiling is
8 GiB.

A changed page stays in its frame until a checkpoint writes it out. A transaction can change more
pages than the pool holds, and the pool then has to make room. A connection that holds the file
without the exclusive lock, which is every write under `locking_mode = normal` on a connection with
no database attached, writes such a page to a spill file of its own and reads it back from there
when it needs the page again. The spill file is a temporary file that the operating system deletes
when it is closed and when the process ends, and an encrypted database's spill file is encrypted
with a key of its own. Nothing in it has to survive a crash, because every change it holds is in the
log. A fold writes the spilled pages into the database file, under the exclusive lock, with the rest
of the changed pages.

So a reader in another process keeps reading the last committed state through the whole of a large
transaction. Before version 2.0.7 the pool wrote such a page into the database file early, which
needs the exclusive lock, and the writer kept that lock until it committed: every reader in another
process waited for the rest of the transaction and then failed with `busy`. An `UPDATE` of 20,000
rows of 3 KB values was enough, with the default page cache of 128 MiB.

A connection that holds the exclusive lock already, under `locking_mode = exclusive`, with a
database attached, or in the middle of a fold, writes a changed page whose transaction has committed
to the file early. That early write is protected by a rollback journal, so a crash before the fold
finishes can put the old page back. In `wal` mode the journal file is still created for this case.
A page that holds changes of a transaction that has not committed goes to the spill file even under
the exclusive lock. If the writer were killed with such a page in the database file, other processes
could read rows of a transaction that will never commit before anybody put the journal back.

The journal never outlives the file lock. Under `locking_mode = normal`, a connection whose journal
holds old page images folds the log into the file before it releases the lock, and the fold removes
the journal. So a journal that another process finds beside an unlocked file always belongs to a
process that died while it held the lock. Before version 2.0.3 the journal stayed until the next
fold. A second process that opened the file in that window wrote the old images back over pages
the first connection had committed, and the first connection kept working from pages it believed
were current. That lost committed rows, and it produced pages of zeros and B+tree levels that did
not reach every leaf.

Putting a dead process's journal back moves the meta record's generation on. Other processes may
have read the pages the dead process wrote early before the journal was put back, because putting
it back needs the RESERVED lock and a live writer may hold it. Every connection compares the meta
record on each statement, so the new generation makes each of them rebuild its cache from the log
over the file as it now is. Before version 2.1.5 nothing changed in the meta record or the log when
a journal was put back, and a connection that had read the newer pages could fold without one of
them and lose it for good.

---

## 4. Transactions and isolation

inillucent allows one writer at a time for each file. Other processes can read the file between
writes.

| Setting | What it does |
|---|---|
| `locking_mode = normal` (default) | a statement takes the file lock when it starts and releases it when it ends. A read takes a shared lock. A write takes an exclusive lock. An open transaction keeps the lock from its first write to its `COMMIT`. A query that reads no table, such as `SELECT 1`, takes no lock |
| `locking_mode = exclusive` | the connection keeps the lock until it closes. No other process can use the file |
| `busy_timeout` | how long a statement waits for a lock another process holds. After 5000 milliseconds by default, the statement fails with the status `busy` |

A reader in another process waits while a writer holds the exclusive lock. It does not read an older
snapshot past that writer. `inillucent-txn` contains a snapshot implementation, and the shipped
engine does not use it between processes. There is no shared memory index a reader in another
process could use to find the log, so the engine holds the file lock instead. [The roadmap](roadmap.md) describes the change that would let a
reader of another process read a snapshot while a writer works.

`BEGIN` and `BEGIN DEFERRED` take no lock, which is what SQLite's do. The first statement inside the
transaction takes the lock that statement needs: a read takes the shared lock and a write takes the
write lock. The transaction keeps the lock it holds until `COMMIT` or `ROLLBACK`. So a reader's
`BEGIN; SELECT ...; COMMIT` reads beside another process's open write transaction. `BEGIN IMMEDIATE`
and `BEGIN EXCLUSIVE` take the write lock at once. A transaction that reads first and then writes is
refused with `busy` when another process committed after its first read. Roll it back and run it
again, or start it with `BEGIN IMMEDIATE`. Before version 2.0.8 every `BEGIN` took the write lock,
so a read transaction failed with `busy` for as long as any other process had a transaction open.

When a connection takes the lock, it checks whether another process changed the file or the log
since it last looked. If either moved, it drops its cached pages and replays the log from the file's
last checkpoint before it reads anything. If a rollback journal is beside the file at that moment,
a process died while it held the lock, and the connection puts the journal's old pages back before
it replays, as an open does. When several processes find such a journal at once, one puts it back
and the others wait, holding no lock, until it is gone. An open that went ahead read pages the
journal had not been put back over yet.

The log is a chain of segment files, and it moves on to the next segment when the open one reaches
64 MiB. That move writes no meta record, and it writes nothing to the segment it leaves when
everything for that segment was already written. So the connection also asks whether the segment
after its open one exists, for `main` and for every attached file, and replays the log when it does.
Two connections in one process share one file object for each segment, and the check that skips the
question for a quiet segment on Windows cannot see one of them move the log on, so the log ends that
quiet when it moves to a new segment.

A schema another process changed is the schema a statement runs against. A statement is compiled
before it takes the lock, so when taking the lock rereads the catalog, the statement is compiled
again and run, as `sqlite3_step` does after `SQLITE_SCHEMA`. A statement that fails to compile, for
example because it names a table another process created after this one opened the file, takes the
shared lock once to see whether the schema moved, and is compiled again when it did.

An open that finds no database creates one without deleting anything, and only while the file is
still empty under the exclusive lock. A second process that opened the same missing path at the same
moment waits for that lock and then opens the database the first one wrote. An empty file opens as
an empty database, as in SQLite.

The check costs two reads. The connection reads the 128 bytes of the meta record in the second of
the file's two meta pages, the shadow copy, and the length of the log segment it appends to. A
checkpoint writes the same record to both meta pages and always writes the shadow copy first, so a
checkpoint that has changed either page has changed the shadow copy. On Windows a statement outside
a transaction makes six system calls for the lock and the check: three to take the shared lock, the
two reads, and one to release the lock. Version 2.1.4 and earlier read both meta pages, which was a
seventh call.

Three more moments make the same check:

- **The end of an open.** An open replays the log under the shared lock and then releases the lock,
  so the first statement takes its own lock and sees what other processes committed during the
  open. Through `connect::Database` and every driver, the replay is the first statement's: the open
  itself reads the meta record without taking the shared lock, and the first statement takes the
  lock and replays. A meta record read while a checkpoint rewrites it may be the older of the two
  copies, and the first statement's check then finds the shadow copy changed and reads the record
  again. When neither copy the open read checks out, the open reads them again under the lock and
  reports what that read finds. The open writes the file itself only when the log still ends where its replay ended.
  Before version 2.0.8 an open kept its lock, and a commit by its first statement could be appended
  at the end of the log as the open had read it, over another process's committed records.
- **A transaction's number.** A deferred `BEGIN` numbers its transaction before any lock is taken,
  and the first statement's check renumbers it above every number in the log. Recovery decides
  which records to replay by transaction number, so a reused number made the records of another
  process's unfinished transaction look committed.
- **A checkpoint called on the database handle.** `Database::checkpoint`, `backup_to` and an export
  take the lock the way a statement does before they fold. Before version 2.0.8 they folded this
  connection's pages as they stood, over another process's newer commit.

A write the file system refuses, for example because the disk is full, fails its statement with the
status `full` and poisons the connection's log for that statement. The next statement outside a
transaction rebuilds the log from the files, so once space is free the same connection writes
again. A file the process may not write is opened read only. Its rows can be read, and a statement
that writes fails with the status `readonly`.

A connection holding the shared lock never writes the file. A replay can change more pages than
the pool holds, and the pool then spills them, as a writer's pool does (section 3), so the replay
needs no lock beyond the shared one. A replay that fails part way drops every page it produced, so
that no later fold on that connection, and not its close, writes a half applied log into the file.

`ROLLBACK` is done from the log. It works the same way in every journal mode, including `off`.

A transaction keeps each row it changed as the row was before, so that a rollback can put it back.
These images stay in memory until the transaction holds 16 MiB of them. Past that, the connection
writes the older images to a temporary file on the database's file system, in chunks of about 1 MiB,
and keeps the newest image in memory. Only `ROLLBACK` and `ROLLBACK TO` read the file, newest chunk
first, and a commit discards it unread. The operating system deletes the file when the connection
closes it and when the process ends. Nothing in it has to survive a crash, because recovery never
applies a transaction that was open when the process stopped. A transaction can therefore change
more rows than fit in memory, and `PRAGMA cache_size` is not what limits it. If the file cannot be
written, the images stay in memory and the transaction goes on.

A rollback puts the rows back through the B+trees, so the page splits and new pages the transaction
made stay in the trees, holding the rows as they were. The undo is logged under the same transaction
as the changes, and a finished rollback ends with a commit record, so a replay applies the
transaction and its undo together and arrives at the pages the connection holds. A statement that
fails in autocommit mode and is undone, for example with `busy`, ends the same way. Before version
2.0.7 no commit record followed a rollback, so a replay skipped the transaction and its undo, and the
records of the next committed transaction named pages the replay did not know: the next open after
a crash failed with `read 0 of 32768 bytes at` the file's own size, or applied rows to an older copy
of a page, and a fold then wrote the result into the file.

Two statements are refused inside an open transaction in some cases:

| Statement | Error |
|---|---|
| `DETACH` | `cannot DETACH database within transaction`, or `database NAME is locked` when the transaction has written to that file |
| `VACUUM` | `cannot VACUUM from within a transaction` |

`DETACH` is allowed for a file the transaction has not written to, as in SQLite, when no file
attached after it has been written to either. A transaction records the files it writes to by their
attachment number, and removing a file renumbers the ones attached after it. A `DETACH` that would
renumber a file the transaction has written to is refused until the transaction ends. SQLite allows
that case. `VACUUM` is refused because it reads committed rows, and an open transaction has not
committed.

A transaction that writes to more than one attached file is decided by a super journal outside those
files. Each file's log holds a vote. Recovery reads the super journal to learn whether the vote
became a commit.

**Checked by:** `inillucent-txn`'s own `transactions` and `durability` suites, and the
`multi_database_commit` and `multi_database_participants` suites in `inillucent-compat`. The model in
`crates/inillucent-model` is a second, separate implementation of the transaction rules. It depends
on one crate only, so it cannot share a bug with the engine.

---

## 5. The log, and what a crash costs

### What a commit does

```mermaid
sequenceDiagram
    participant App as Application
    participant Engine as inillucent-engine
    participant Log as Log file
    participant Pool as Buffer pool
    participant File as Database file
    App->>Engine: COMMIT
    Engine->>Log: append row changes and a commit record
    Engine->>Log: write and fsync
    Log-->>Engine: durable up to this LSN
    Engine->>Pool: pages below this LSN may now be written
    Engine-->>App: ok
    Note over Pool,File: Later, at a checkpoint
    Pool->>File: write the changed pages
```

The rule is **write ahead**: a log record reaches the disk before the page it describes. A commit
appends its row changes and a commit record to the log, then writes and syncs the log. The changed
pages stay in the buffer pool. A later checkpoint writes them into the database file. Until then an
acknowledged commit exists only in the log, and the log is enough to rebuild it.

`inillucent-engine` connects the two halves. After every sync of the log it tells the buffer pool the
new durable LSN. The buffer pool refuses to write a page whose LSN is at or above that number.

**Group commit.** Several connections that commit at the same moment share one log write and one
fsync. The first committer writes and syncs the log for all of them. The others wait until their own
records are on disk. A single connection does one write and one sync for each commit under
`synchronous = FULL`.

**A failed write stops the log.** If a log write or sync fails, the log keeps the error and every
later call returns it. The engine then refuses to start new work, because a log with a gap in its
durable records cannot be trusted.

**Inserts share a record.** The rows one transaction inserts in a row, into its table and its
indexes, go into one `InsertRows` record of up to 64 KiB, one entry per row, with one header and one
checksum. 10,000 inserts into a table with two indexes wrote 30,000 records and now write a few tens.
The record stays open at the end of the log's buffer while the transaction keeps inserting, and it
is closed before any other record is appended and before the buffer is written to the file. Every
page an entry changes is stamped with the record's LSN, so the write ahead rule keeps the page out of
the file until the whole record is in the log. Recovery decides for each page once whether it already
has the record, then applies that page's entries. A build older than 2.3.0 cannot replay a log that
holds one and refuses it with `a log record has kind 18, which this format does not define`. A clean
close folds the log into the file, so this only matters for a database whose connection stopped
without closing and is then opened by an older build.

### The command line's `exec`

`inillucent --db f exec` runs one statement and exits, and its close folds the change into the data
file. A one row `INSERT` made three syncs: the log at the commit, then the rollback journal and the
data file in the fold. SQLite makes three too. `exec` now folds inside the statement, before it lets
the lock go, and prints its result once the data file holds the change:

1. The commit appends its records to the log and does not sync it.
2. The statement keeps its lock, raises it to EXCLUSIVE and folds. The fold hands the log's records
   to the file system without a sync, saves the old page images in the rollback journal and syncs
   it, writes the pages and the meta record and syncs the data file, and deletes the journal.
3. `exec` reports success.

That is two syncs. A crash before the journal is synced leaves the data file as it was, and the
log's tail either reached the disk, so recovery replays a transaction nobody was told had committed,
or did not. A crash after the journal is synced and before it is deleted puts the old pages back.
After it is deleted the data file and its meta record hold the change on their own, and a log tail
lost below the meta record's checkpoint is never read.
`durability.rs`'s `power_loss_at_every_cut_point_of_a_commit_the_fold_holds` cuts the power at each
of the 51 file calls of this path and checks that every one recovers to the state before the
statement or after it, and to the state after it once `exec` returned.

Only the command line program does this, and only for `exec`. The MCP server and every driver keep
the log sync at the commit, because a connection that runs many statements would pay two syncs a
statement instead of one. Under `journal_mode = wal`, with an attached file, or when the fold has to
shrink the log, `exec` syncs the log first as it always did.

### A copy into an empty table

`INSERT INTO t SELECT ...` writes its rows one at a time like any other insert, with one exception.
When `t` holds no row and the query returns at least 1,024 rows, the engine builds `t`'s tree in one
pass instead:

1. Every row is built and checked first: column affinity, `NOT NULL`, `CHECK`, `STRICT` types, and
   the rowid against the rows already built. Nothing is written yet. A row that fails a check fails
   the statement with the same error, and the same `last_insert_rowid()`, as the row by row insert.
2. The rows are sorted by rowid and packed into full leaves. Each index of `t` is built the way
   `CREATE INDEX` builds one. A duplicate in a `UNIQUE` index hands the statement back to the row by
   row insert, which reports the constraint SQLite reports.
3. The pages go straight into the database file, and the file is synced before the commit. The log
   gets one allocation record per page and no page images. The catalog rows are rewritten to name
   the new roots.

A crash before the commit leaves `t` empty. A crash after it leaves every row. A rollback, a
`ROLLBACK TO` and a statement that fails all leave `t` empty with every page given back.

The engine uses the row by row insert when `t` is a `WITHOUT ROWID` table, has `AUTOINCREMENT`, has
a trigger or a foreign key in either direction, is followed by a vector index, or when the statement
has `RETURNING`, an upsert, or a conflict clause other than `ABORT`. A column's own
`NOT NULL ON CONFLICT IGNORE` or `REPLACE` does not stop the bulk build. `CREATE TABLE ... AS
SELECT` fills its table through the same statement, so it gets the bulk build too.

The bulk build holds the rows it is given until it has built every page. A query whose rows pass
32 MiB is therefore handled the way the next section describes.

### Statements that read more rows than fit in memory

Five kinds of statement used to hold every row they read. Each now holds at most about 32 MiB of
rows or entries, and writes the rest to a temporary file on the database's file system. `ORDER BY`
already did, and is in the table to show the same limit. The
operating system deletes the file when it is closed and when the process ends, and nothing in it
has to survive a crash. If the file cannot be opened, the statement holds everything, as it did
before.

| Statement | What it holds | What goes to the file |
|---|---|---|
| `INSERT ... SELECT` | the query's rows | the rows, in the order they arrive |
| `CREATE INDEX` and `REINDEX` | the entries of the new index | sorted runs of entries, merged into the tree builder a chunk at a time |
| `SELECT DISTINCT` | the key of every row kept; the rows go on as they are found | every later row with its key and its arrival number, sorted into runs |
| `UNION`, `INTERSECT`, `EXCEPT` | the key of every row kept, and the row | every row with its key, the arm it came from and its arrival number, sorted into runs |
| a window function | one partition | nothing: a partition that passes the limit is computed a run of peer groups at a time, when every call allows it |
| `ORDER BY` | the rows, as it already did | sorted runs |

**`INSERT ... SELECT`.** The statement still reads all of its query before it writes a row, so
no row it writes is read back by its own query. Past 32 MiB the rows are appended to the file as
they arrive. Into a table that holds rows, or that has a `UNIQUE` index, the rows are then read
back one at a time inside the one statement, so a failure on any row puts every earlier row back
and names the constraint the row by row insert names. Into an empty table the engine reads the file
twice. The first read builds and checks every row in order and keeps nothing, so a constraint that
fails is found before a page is written. The second builds each row again, hands the finished rows
to the tree builder a chunk at a time, and sorts the entries of each index in runs. This needs
the rowids to increase, which a copy from a rowid table does. Any other order takes the row by row
insert.

**`CREATE INDEX`.** The entries are scanned into an arena of about 105 bytes an entry. When the
arena holds 32 MiB it is sorted and written as a run, and the runs are merged under the comparison
the tree uses. A `UNIQUE` index is checked over the merge, and the keys are checked against the
key length limit, before any page is written.

**`DISTINCT` and the set operations.** While the keys and rows fit, they are hashed, and the
answer is what it always was. Past the limit the hash set is dropped and every row goes to a
sorter. For `DISTINCT` the rows found before the switch were handed on already, so their keys go to the sorter as markers
that drop any later row with the same key; the first later row of each other key, by arrival, is kept and the survivors are sorted
back into arrival order, which is the order the hash set answered in. For the set operations the
row kept for a key is the one from the later arm, or the first row of its arm, and the answer
comes out in key order, as it does when everything fits.

**Window functions.** The rows of the query that feeds a window arrive sorted by its `PARTITION
BY` and `ORDER BY`. The window computes a partition when the next one starts and hands its rows
on, so it holds the largest partition and not the table. A partition that passes 32 MiB, in a
window whose calls are only `row_number`, `rank`, `dense_rank` and aggregates over the default
frame, is computed in pieces of whole peer groups, carrying the counts and the accumulators from
piece to piece. A window with any other call (`ntile`, `lag`, `lead`, a frame that looks at
following rows, `last_value` over a whole partition, a `DISTINCT` aggregate) holds a partition
whole, so one partition larger than memory is still held in memory for such a window. Calls with
different frames are computed one after another: the rows are numbered as they arrive, sorted into
the next frame's order, and sorted back by the number at the end.

A query with a `LIMIT` stops reading its input once the limit is met, so a window that is followed
by a `LIMIT` computes only the partitions it has to. An error in a window call part way through
the input is reported after the rows before it, as SQLite does.

### A `DELETE` or `UPDATE` of many rows

A `DELETE` or an `UPDATE` that nothing can watch changes each leaf once for all of the statement's
rows in that leaf. Nothing can watch the statement when it has no trigger, no foreign key action and
no `RETURNING`, and, for an `UPDATE`, no `FROM` and no subquery that reads the row being changed.

1. The rows are put in the table's order.
2. For each leaf, the engine reads the leaf once and finds every row of the statement that the leaf
   holds.
3. A `DELETE` writes one `DeleteRows` record for all of the leaf's rows, which names the leaf and
   lists the keys, and one undo entry per row. The undo entry is read from a copy of the leaf. The
   values the statement needs to remove the row's index entries are read from the same copy, so a
   row is copied out only when the leaf holds a value stored outside the page. An `UPDATE` writes
   one log record and one undo entry per row, the records the row by row path writes.
4. It changes the leaf once and stamps it with the last record's LSN.
5. A `DELETE` checks once whether the leaf has emptied enough to merge with its neighbour. An
   interior page that a merge leaves with one child hands that child to the interior page beside it
   and is freed; the root is never freed, so a tree's height never shrinks. Then it removes each
   index's entries the same way, in that index's order.

An `UPDATE` writes a row this way when exactly one column outside the key changes. When a new value
fits where the old one lies, the row is changed in place. When one does not, the leaf is packed again
with every change of the run, and the new page is logged whole as one `CompactLeaf` record; a leaf
the changes no longer fit in is split. The row by row path writes every other row: a row whose key or
index entry changes, and a row with more than one changed column.

A build older than 2.1.3 cannot replay a log that holds a `DeleteRows` record, and refuses it with
`a log record has kind 17, which this format does not define`. A clean close folds the log into the
file, so this only matters for a database whose connection stopped without closing and is then
opened by an older build.

The order rows are written in can change what an `UPDATE` leaves. `OR FAIL` keeps the rows written
before the failing one, and `OR IGNORE` and `OR REPLACE` keep the first row to claim a unique value.
When the statement or a constraint carries one of those clauses, the engine keeps the order the query
found the rows in, and uses the leaf at a time write only when that order is already the table's.
A statement that fails part way has the rows before the failing row written first, so it leaves what
the row by row path leaves.

### A leaf split

A leaf splits when it has no room for a row and its rows do not fit one page after they are packed
again. The first rows stay on the leaf, the rest move to a new page, and the parent gains a key that
points at the new page. When rows arrive in key order the leaf keeps 95% of a page. Otherwise the
rows are split evenly.

A full leaf that rows are being appended to is packed again before it is split, when packing frees a
third of the page. A row of two integers takes about 30 bytes in the delta area and about 12 bytes
once the leaf is packed, so a leaf that was full of appended rows has room again after it is packed,
and it is packed again each time it fills. A wide row packs to about the size it had, frees no
third, and splits as before. Twenty thousand rows of two integers loaded in 500 row `INSERT`
statements take 11 pages, and one `INSERT ... SELECT` takes 10. Without the repack they took 25.
`VACUUM` reloads a table in chunks of 20,000 rows, so it depends on this too.

The log describes most splits by what they did, in one `SplitLeaf` record. Recovery rebuilds each of
the three pages from that page's own state:

| Page | How recovery rebuilds it |
|---|---|
| the leaf that split | packs again the first rows it keeps, read from the leaf itself |
| the new page | packs the moved rows, which the record carries |
| the parent | adds the key and the pointer, which the record carries |

Each page stands alone because the buffer pool can write one of the three pages to the file before
the other two. If the new page were rebuilt from the old leaf's rows, a crash after the old leaf had
reached the file would leave nothing to rebuild the new page from.

Three kinds of split still log the three pages whole: a split of the root, a split whose parent has
no room for the key, and a split that moved a value stored outside the page. Three whole pages are
98,304 bytes of log at a 32 KiB page. A `SplitLeaf` record is the moved rows, four bytes for each
of them, the key, and 104 bytes.

A build of 2.1.2 or earlier cannot replay a log that holds a `SplitLeaf` record, and refuses it with
`a log record has kind 16, which this format does not define`. A clean close folds the log into the
file, so this only matters for a database whose connection stopped without closing and is then
opened by an older build.

The log is stored in segment files beside the database: `app.rdb-wal.0000000001`,
`app.rdb-wal.0000000002`, and so on. A segment holds up to 64 MiB before the log moves to the next
one. A checkpoint deletes the segments it no longer needs. After a clean close, one small segment
file stays beside the database.

### `PRAGMA synchronous`: what a crash can lose

| `synchronous` | When the log is synced | A crash of the process | A power loss |
|---|---|---|---|
| `2`, `FULL` (default) | on every commit | loses nothing that was acknowledged | loses nothing that was acknowledged |
| `1`, `NORMAL` | when 64 MiB of log has built up, before a checkpoint, and when a statement that wrote releases the file lock | loses nothing that was acknowledged | may lose the most recent commits, and does not damage the database |
| `0`, `OFF` | never | the source makes no promise | may lose commits and may damage the database |

`PRAGMA synchronous = 3` (`EXTRA`) is accepted and behaves as `FULL`.

These rules come from `NORMAL_SYNC_BYTES` and the `Synchronous` type in
`crates/inillucent-wal/src/writer.rs`. Under `NORMAL` a commit is acknowledged when its record has
been written to the operating system. The operating system keeps those bytes when the process dies.
A power loss can drop them.

### Recovery on open

```mermaid
flowchart TB
    A["Open the file"] --> B{"Is a journal left<br/>from a checkpoint?"}
    B -- yes --> C["Put the old page images back"]
    B -- no --> D["Read the meta page:<br/>the LSN of the last checkpoint"]
    C --> D
    D --> E["Scan the log from that LSN"]
    E --> F["Apply each committed record<br/>to pages that do not have it yet"]
    F --> G["Discard transactions<br/>with no commit record"]
    G --> H["Replay page allocations and frees<br/>in log order"]
    H --> I["Cut the log after<br/>its last valid record"]
    I --> J["Read the catalog and<br/>accept statements"]
```

Recovery runs before anything reads a page of a table. It runs the same way for the main database
and for every file `ATTACH` opens.

An open through `connect::Database`, which is what the command line, the shell and every driver
use, runs in two halves, the way `sqlite3_open_v2` does. The open itself puts a journal back when
one is left, opens the file, checks its format and reads the meta record, so a file that is not a
database, has a newer format, needs a key or has a torn meta record is refused by the open. The
rest of the chart, from the log scan on, runs at the first statement, as SQLite reads its schema
at the first statement. A damaged log is therefore reported by the first statement, and an open
that is closed again without a statement reads nothing past the meta record and writes nothing. When the log held committed transactions that the file
did not have yet, the command line prints a line such as this one:

```text
replayed the log: 1 committed transactions were in the log and not yet in the database file (3 records scanned, 2 applied). A connection that still has the file open, or one that ended before a checkpoint, wrote them.
```

**A first statement after a clean close reads no log.** A fold that leaves nothing after its
checkpoint writes the length of the log segment into the meta record. A first statement asks the file
system for that segment's length by name, and for whether a segment after it exists, without opening
either file. When the segment is still that long and nothing follows it, nothing was appended since
the fold, and the statement skips the scan. A writable connection then opens the segment at its first
write, or at the second statement that checks the log's end, which a long session does once. On
Windows the first open of a file another process wrote waits for the virus scanner, about 3 ms, and
a command after a write paid it for the data file and for the segment, where SQLite has one file.
Any difference sends the statement down the path in the chart. The length by name was tested against
a process appending to the segment without closing or syncing it: no query that began after a write
returned a smaller length, in about 650,000 queries. A file written before this field existed has a
zero there, which means the log is read.

That is the normal state while another process has the database open and has not checkpointed, so
the line says nothing about damage. When the log also held a transaction with no commit record, which
is what a process killed in the middle of a transaction leaves, the line starts with `recovered the
log` and counts the transactions it discarded:

```text
recovered the log: 3 records scanned, 2 applied, 1 transactions committed, 1 discarded.
```

With `--output json`, both cases carry the same `recovered` member with the five counts.

A connection that can write folds the log when it closes after an open that discarded a transaction.
The fold moves the recovery point past the discarded records, so the next open scans nothing and
prints nothing. Before this, a session that only read left the discarded records below the recovery
point, and every later open printed the same `recovered the log` line until a session wrote. A read
only connection cannot fold, so it recovers again at each open.

**A log that belongs to an older copy of the file is set aside.** A segment names its database by
uuid and its place in the chain by sequence number, and a copy of the file has both. An older copy
put back over the file it was copied from, with the newer file's segments still beside it, passes
every check in the segment header. What the copy lacks is the pages that a bulk build of the newer
file wrote straight into it. When a committed bulk build names a root page that the file does not
hold, or holds with a stamp from before the checkpoint the replay starts at, the open stops the
replay before it writes anything, renames every segment from the checkpoint's sequence upward with
`.foreign` added to its name, and opens the file as the copy was. The command line says so in the
same place it reports a replay, and `--output json` carries `log_segments_set_aside`. A log that
belongs to the file is replayed as before.

Four rules make recovery safe:

1. **Replay can run twice.** A page stores the LSN of the last record applied to it, so a record the
   page already has is skipped.
2. **A record for a page that no longer exists is skipped.** The page may have been freed and the
   file made shorter.
3. **A page stamped with an LSN this log cannot have written is refused.** Such a page would skip
   every later record, and those writes would be lost with no error.
4. **Allocations and frees are replayed in log order.** A page that was freed and then allocated
   again inside the replayed range must come back allocated. If all frees were replayed last, a live
   page would be marked free, and the next allocation would give it to a second owner.

A read only connection replays the log into its own memory and writes nothing to the disk. If a read
only connection finds a journal left by an interrupted checkpoint, it refuses to open, because
putting the old pages back is a write.

**Checked by:** `crates/inillucent-compat/tests/durability/new_engine_free_map_recovery.rs`,
`new_engine_recovery_shapes.rs`, `wal_crash.rs`, `multi_database_crash.rs`, and the `durability` tier.
The `durability` tier stops a simulated machine at a chosen write or sync, then reads back what the
file holds.

### Giving pages back: the step, and its two log records

In `FULL` mode every commit runs a step on each file that has a free page below its end, and in
`INCREMENTAL` mode a commit runs it for the number of pages `PRAGMA incremental_vacuum(N)` asked for.
The step is in `crates/inillucent-engine/src/shrink.rs` and runs inside `commit_across`, after
the trees are built and before the commit is voted on. It looks at the last page of the file. A page
that is free is dropped from the end by lowering the page count. A page in use is moved to the lowest
free page, the one reference to it is rewritten, and the page count is lowered by one.

The step finds the one reference to a page by the page's kind. A leaf or an interior page is found by
descending its tree with the page's first key. An extent page in the owned layout is found by its
owner tree and owner key, and a chain page by its `prev` link. A free map page is found by walking the
chain of free map pages. The step moves only these. It stops, and the file keeps the pages above that
page, at a root, at an extent page in the older layout, at an extent page with no owner key, and at a
page that no tree owns. `PRAGMA integrity_check` reports a page that no tree owns.

Two log record kinds belong to the step, so that recovery repeats a move exactly:

| Record | Kind | What it says |
|---|---|---|
| `Relink` | 20 | one field that named a moved page now names its new page number |
| `PageCount` | 21 | the file now has this many pages |

A move writes the page image to its new number under a `WritePage` record, then a `Relink` for each
field that named the page, then frees the old number. A build older than this one cannot replay a log
that holds either record and refuses it with `a log record has kind 20, which this format does not
define`. A clean close folds the log into the file, so this matters only for a database whose
connection stopped without closing and is then opened by an older build.

The file is cut by the checkpoint. After the meta record that holds the lower page count is durable,
the checkpoint shortens the file to that many pages. A crash before the cut leaves a file longer than
its meta record says, and the next open cuts it. A file is never shorter than its meta record says.
The code is in `crates/inillucent-pool/src/pool/truncate.rs` and `fold.rs`.

**The root rule.** The step must never meet a root at the end of the file, because a root is named by
a row of the catalog and moving one is a schema change for every connection. So in `FULL` and
`INCREMENTAL` mode the roots are kept at the start of the file, as SQLite keeps them. The meta record
holds `largest_root`, the highest page number that is a root, at offset 128, and the meta record is
136 bytes. A new table or index takes the page above `largest_root`, and whatever page was there moves
out of the way. A `DROP` moves the highest root into the slot the dropped root frees at the commit and
rewrites that table's catalog row. In `NONE` mode `largest_root` is 0 and none of this applies.

`DELETE` frees the out of line values of the rows it deletes at once. A deleted row's references to
extent pages are overwritten with a dead reference, so the pages are free when the step looks.

### Checkpoints

A checkpoint writes the changed pages from the buffer pool into the database file, records the new
recovery point in the meta page, and deletes the log segments that are no longer needed.

```mermaid
flowchart TB
    A["Sync the log"] --> B{"Journal mode"}
    B -- "wal" --> C["Append the new image of each page<br/>to the log, then sync"]
    B -- "delete, truncate, persist" --> D["Save the old image of each page<br/>to the journal, then sync"]
    B -- "memory, off" --> E["No protection"]
    C --> F["Write the pages into<br/>the database file"]
    D --> F
    E --> F
    F --> G["Write the meta page:<br/>the new recovery LSN"]
    G --> H["Finish the journal"]
    H --> I["Delete log segments<br/>below the recovery LSN"]
```

A checkpoint runs at four moments:

| When | What starts it |
|---|---|
| The log has grown by 4 MiB since the last checkpoint | a statement that wrote, as it releases the file lock. The number is `RECLAIM_BYTES` in `crates/inillucent-engine/src/checkpoint.rs` |
| The connection closes | the connection holds pages the file does not have, or a journal with old page images in it |
| Somebody asks | `PRAGMA wal_checkpoint`, `inillucent checkpoint`, `VACUUM`, `inillucent backup`, an integrity check, or the driver's `checkpoint` |
| The journal mode or the locking mode changes | `PRAGMA journal_mode` or `PRAGMA locking_mode` |

A checkpoint writes pages in place. If the power fails halfway, some pages hold new bytes and some
hold old bytes. The log alone cannot always repair that, because most log records hold row changes
and not whole pages. The journal mode decides what protects the checkpoint:

| `journal_mode` | What protects a checkpoint | After the checkpoint | After a crash during a checkpoint |
|---|---|---|---|
| `delete` (default) | old page images in `<database>-journal`, synced before any page is written | the journal file is deleted, and the directory is synced | the old images are put back, then recovery replays the log |
| `truncate` | the same journal | the journal is cut to zero bytes | the same as `delete` |
| `persist` | the same journal | the journal's header is zeroed | the same as `delete` |
| `wal` | the new image of every page, appended to the log and synced before any page is written | nothing to finish | recovery installs the page images from the log |
| `memory` | nothing | nothing to finish | a half written checkpoint stays half written |
| `off` | nothing | nothing to finish | the same as `memory` |

In `wal` mode a `<database>-journal` file is still created when a transaction's pages outgrow the
buffer pool (section 3). Writing an uncommitted page early needs an old image to undo it, and a log
of new images cannot undo.

`inillucent` and `inillucent-shell` turn on `PRAGMA defensive`. Under `PRAGMA defensive`,
`PRAGMA journal_mode = off` is refused, and the pragma answers with the mode already in force.

The journal has a checksum on its header and on every record. Recovery stops at the first record
that fails its checksum. A record can fail only if it was written after the journal's last sync, and
no page is overwritten before the sync that covers its old image. So every record from the failure
onward names a page the checkpoint had not reached. Each record also carries the transaction's
nonce, so `persist` mode cannot replay a record left from an earlier transaction. The two meta pages
are journaled like any other page, so an interrupted checkpoint cannot leave a meta page that names
a checkpoint which never finished.

### The evidence

The crash campaigns stop a simulated machine at every write and every sync of a workload, then
recover and compare the result. Each campaign runs from a fixed seed and writes its result into
`tests/crash/`. A change to one of these files is a change in what the engine does under failure.

| File in `tests/crash/` | What it records |
|---|---|
| `delete-full-crash.txt` | 94 cut points, 56 acknowledged commits, no detected damage, nothing lost |
| `truncate-full-crash.txt` | 166 cut points, 55 acknowledged commits, no detected damage, nothing lost |
| `persist-full-crash.txt` | 166 cut points, 55 acknowledged commits, no detected damage, nothing lost |
| `delete-full-checkpoint-crash.txt` | 55 cut points inside a checkpoint, every one recovered to the committed state |
| `truncate-full-checkpoint-crash.txt` | 54 cut points inside a checkpoint, every one recovered to the committed state |
| `persist-full-checkpoint-crash.txt` | 54 cut points inside a checkpoint, every one recovered to the committed state |
| `wal-commit.tsv` | 32 cut points in `wal` mode: 29 recovered the old state, 3 the new state, none damaged |
| `wal-checkpoint.tsv` | 62 cut points in a `wal` checkpoint: 29 old, 33 new, none damaged |

**Checked by:** `crates/inillucent-compat/tests/durability/durability.rs` and `wal_crash.rs` write those files.
`crash_reports.rs` fails when a campaign reports fewer cut points than the number a person accepted.
`new_engine_log_retire.rs` checks that a checkpoint deletes the log it no longer needs.

---

## 6. What a file's format version promises

The first eight bytes of a database are `RDB2` and four zero bytes. The next four bytes are the
**format version**. This build reads formats `1`, `2`, `3` and `4`. It writes format `3` to every file it
creates, moves a format `2` file to format `3` at the first of three events (see "Format 3" below),
and moves a file to format `4` the first time a table of it gains a column while it has rows (see
"Format 4" below).
The number is covered by the meta page's checksum, so a hand edited version fails the checksum.

| Rule | What it means |
|---|---|
| A point release reads every file an earlier point release of the same minor version wrote | a bug fix never changes the format version |
| A change to the layout of a page, a record or the header raises the format version | that is a minor version, and it comes with a migration |
| A build that meets a higher version refuses the file by name | the error is `this database is format version N and this build reads version 4; upgrade inillucent to open it`, with the status `unsupported`. The command line exits 3 |
| A version below 1 is reported as damage | there is no format 0, so a zero means the header was overwritten |

A migration is `inillucent-migrate`, which reads the older file and writes a new one. It does not
rewrite the file in place, because a crash could stop a rewrite halfway.

### Format 2, and how a format 1 file still opens

Format 2 changed two things in a page:

- **A leaf's delta area has a directory.** The delta area holds rows written to a leaf since it was
  last packed. Format 2 starts it with a list of two byte entries in key order, so a lookup is a
  binary search, and the area can use the leaf's whole free space. The layout is in
  `crates/inillucent-tree/src/leaf/delta.rs`.
- **A page's checksum covers its LSN.** In format 1 a flipped bit in the LSN went undetected. The
  rule is in `crates/inillucent-pool/src/page.rs`. The checksum is CRC-32/ISO-HDLC. A processor
  that has the instructions computes it with them: carryless multiply on x86-64 and `CRC32X` on
  aarch64, which compute the same polynomial, so the values do not change. A 32 KiB page takes
  0.64 us that way against 3.93 us in the tables. Without them it is computed from tables as four
  interleaved streams joined with zlib's combine arithmetic, which gives the same value as one
  stream. `crates/inillucent-base/src/crc_hardware.rs` is the one file in that crate allowed
  `unsafe`, and a test compares its answers with the tables at every length to 300 bytes and at
  random lengths to 70 KiB.

A read of a leaf that took writes merges the delta area into the packed rows. The second time a
reader reads such a leaf without the page changing, it packs a copy of the leaf, and the buffer pool
keeps up to 64 of these copies beside their pages. Later reads use the copy until the page changes.
A copy is never written to the file or the log; the pool drops it when the page's bytes change.
The code is `crates/inillucent-pool/src/pool/merged.rs` and `crates/inillucent-tree/src/paged/copies.rs`.

This build reads a format 1 file page by page. A leaf carries the flag `LEAF_DELTA_DIRECTORY` that
says which layout its delta area uses, and a checksum is accepted under either rule. A format 1 leaf
keeps format 1's rules until a compaction or a split rewrites it. That rule exists because recovery
replays the log onto the pages the file holds, and it must produce the same bytes the log was written
against. The file's own version becomes 2 at the next checkpoint.

Releases 0.1.5, 0.1.6 and 0.1.7 refuse a format 2 file with
`this database is format version 2 and this build reads version 1; upgrade inillucent to open it`.
Releases 0.1.1, 0.1.2 and 0.1.3 answer `database disk image is malformed: neither meta page is
readable`. None of them reads the file.

### Format 3, and when a file moves to it

Format 3 means that the file may hold a key or a separator stored out of line, extent pages in the
owned layout, or both. A file this build creates says format 3 from the start and always writes extent
pages in the owned layout. A file at format 2 keeps writing extent pages in the older layout. It moves
to format 3 at the first of three events: the first key stored out of line, a `VACUUM`, which rebuilds
it as a new file, and `PRAGMA auto_vacuum` set to `FULL` or `INCREMENTAL`. Every reader handles both
layouts on every page. Nothing lowers the number again: the number says what a reader has to be able to
read, and lowering it would need a walk of every page.

A value over `page_size / 8` bytes, 4,096 at the default page size, goes out of line in any column,
an indexed column and a primary key included. A row whose values are each under that size but
together more than half a page moves its longest values that are not key columns out of line,
longest first, until half a page or less is left inline, so seventeen text columns of 2,000 bytes
fit as they do in SQLite. `wide_row_threshold` in `crates/inillucent-tree/src/leaf/layout.rs` holds
the rule, and the write path and the leaf builder both use it. A row of many numbers can
still be larger than a page, because a number is shorter than the reference that would replace it.
A leaf spends a directory entry, a class array and an aligned slot array on every column, about 24
to 32 bytes, so a row of more than about a thousand columns does not fit the sorted part of a
32 KiB leaf. Such rows are kept in the delta area of a leaf that has no sorted rows, which costs the
directory entry and the row's tagged values (`crates/inillucent-tree/src/leaf/encode/oversize.rs`).
A leaf takes as many consecutive rows as its page holds after the column directory. A bulk build,
`VACUUM` and `INSERT ... SELECT` fill each leaf this way, and an insert that finds such a leaf full
splits it with every existing row on the left and the arriving row starting an empty right leaf.
A leaf with no sorted rows and several delta rows is the leaf a table holds after its first few
inserts, so every reader and every log record handles it without change. On 2026-10-30, 1,000 rows
of 900 integer columns took 31.4 MiB and now take 10.6 MiB, where SQLite takes 3.9 MiB. A table of
128 columns or more also keeps its rows in the delta area when the delta area holds at least as many
of them as the sorted part does, up to 64 rows a leaf. A row of
integers that each need eight bytes holds about 1,925 of them. A row whose integers fit 32 bits is
written more compactly, see "Format 4" below, and holds about 3,200. A row of more values than
fits fails with `a row of N columns does not fit one page`.
The first time a transaction writes one, it moves the
file to format 3 in memory and writes one log record, `Format` (kind 19), before the first page of the
value. That record belongs to no transaction, so recovery replays it whether or not the transaction
that wrote it committed. The next checkpoint writes the meta page with the new number. The rule that
holds all of this together: the data file never holds a page of a key stored out of line while its meta
page says 2 and its log holds no `Format` record.

| File | This build | Releases 0.1.8 to 2.4.2 | Releases 0.1.5 to 0.1.7 | Releases before 0.1.5 |
|---|---|---|---|---|
| format 1, written by 0.1.1 to 0.1.7 | opens, and writes format 2 at the first checkpoint | the same | opens | opens |
| format 2, written by an earlier build, none of the three events yet | opens, stays 2 | opens | refuses by name, status `unsupported` | `database disk image is malformed` |
| format 3, created by this build or raised by one of the three events | opens | refuses by name: `format version 3`, status `unsupported`, exit code 3 | the same | `database disk image is malformed` |
| format 2 in the file, and a log holding a `Format` record after a crash | recovers | refuses: `a log record has kind 19, which this format does not define` | the same | the same |

### Format 4, and when a file moves to it

Format 4 means that the file may hold a leaf with fewer columns than its table, or a row in the
compact integer encoding. A file moves to it at the first of those two events.

**The compact integer encoding.** A leaf spends eight bytes on every column's directory entry, and a
tagged integer took nine, so a row of 1,940 integer columns filled a 32 KiB page and SQLite's limit of
2,000 columns could not be reached. A row whose numbers and NULLs take more than half a page in the
ordinary encoding (`Datum::row_is_wide`, in `crates/inillucent-tree/src/datum.rs`) is written with
each integer in the fewest bytes that hold it: the tag `7` and one byte for a number from -128 to
127, the tag `8` and two bytes up to 16 bits, the tag `9` and four bytes up to 32 bits, and the
ordinary nine bytes beyond. A text or a blob is not counted, so a row with a long text in it is
written as before. A row of 2,000 integers up to 2,147,483,647 takes 10,000 bytes of directory and 10,000
of values at most, and fits one page. A row of integers that each need eight bytes still holds about
1,925. A reader decodes both encodings in every delta row, so a leaf needs no flag. The file moves to
format 4 with the same `FormatRaised` record before the first such row is written, in the write
path and in a bulk build, and a replay writes the logged bytes as they were.

**A leaf with fewer columns than its table.**
`ALTER TABLE ... ADD COLUMN` on a table that has rows writes no leaf: it writes the catalog row, and
the table's tree takes the longer column list. A leaf written before that holds one column fewer, and
every reader of it is given the new column's default, which is the same for all of its rows. The
default is read from the column's declaration, so it is not stored anywhere, and it is a literal
(a number, a string, a blob, `NULL`, a sign in front of a number, or a bare word). A default the
engine has to evaluate, `CAST('5' AS INTEGER)`, is stored in every row as before. A table with no row,
a statement inside a transaction, and a column the tree does not hold (a virtual generated column) also
take the old path, or need no tree change at all.

The first write that lands in a short leaf rewrites that leaf with every column. The leaf is read
through the pad, so each row has the default in the new column, and is packed again by the same
path as any other compaction. That path logs the page image, so a replay copies the result and never has
to know what the default was. When the wider rows no longer fit one page the leaf is split first
with the columns it has, which halves it, and each half is widened in turn
(`widen_short_leaf` in `crates/inillucent-tree/src/write.rs`). A delete does not widen a leaf,
because it touches no column. A read never writes.

The file moves to format 4 before the catalog row is committed, in memory, with one log record,
`FormatRaised` (kind 22). The record belongs to no transaction. It is a kind of its own, and not a
`Format` record with a higher number, because a release that stops at format 3 knows kind 19: it
would read `version: 4`, raise its own number and go on replaying records it cannot read. Kind 22 is
refused by name, `a log record has kind 22, which this format does not define`. A release that opens
the file after a checkpoint reads the number in the meta page and refuses it with
`this database is format version 4 and this build reads version 3`.

| File | This build | Releases 2.5.0 to this one |
|---|---|---|
| format 3, neither of those events yet | opens, stays 3 | opens |
| format 4, a table gained a column while it had rows, or a row of many integers was stored | opens | refuses by name: `format version 4`, status `unsupported`, exit code 3 |
| format 3 in the file, and a log holding a `FormatRaised` record after a crash | recovers | refuses: `a log record has kind 22, which this format does not define` |

The longest key is 1,048,576 bytes of encoded key. A longer one is refused before any page is touched,
with `an index or primary key entry is longer than 1,048,576 bytes`. The limit exists because a delete
and an in place update carry the whole key in their log record, and a record is at most 4 MiB.

### The owned extent layout

An extent page in the owned layout records who refers to it, so the step that gives pages back can
rewrite the reference when it moves the page. Bit `EXTENT_OWNED` of the FLAGS byte in the common
header says a page is in this layout; a page without the bit is in the older layout, and every reader
handles both.

| Page | Owned layout |
|---|---|
| a chain page of a value larger than a page | the `next` link at offset 32, a `prev` link at offset 40, the payload length at 48, the owner key length at 52 (0 except on the first page), a flag word at 54 whose bit 0 `HEAD` marks the first page, then on the first page the owner key, then the payload. The owner tree is the `TREE` field of the common header |
| a shared page of values smaller than a page | each directory entry is 16 bytes, `(offset, length, owner tree)`, and the bytes of a slot begin with a two byte key length and the owner key, then the value |

An owner key longer than a quarter of the page is not stored, so that page has a key length of 0. A
separator stored out of line in an interior page is written the same way. The step does not move such
a page. `crates/inillucent-pool/src/extent/owned.rs` and `shared.rs` hold the layouts.

### Values stored outside a page

A value too large for its leaf, including a key, is stored on other pages. The leaf keeps a sixteen
byte **extent reference**: a page number and a length. Two bits above the page number, `CLASS_STATED` and
`CLASS_TEXT`, say whether the value is text or a blob when the column's declared type would give the
wrong answer. A column declared with no type, as in `CREATE TABLE t (a)`, is such a case.

Every other reference is written exactly as before. A build older than the class bits reads a stated
reference as a page number above 2^62, fails to fetch it, and reports an error. It never returns the
bytes with the wrong type. `ExtentClass` in `crates/inillucent-pool/src/extent.rs` holds the
encoding. `extent_class_for` and `extent_datum` in `crates/inillucent-tree/src/leaf/layout.rs` write
and read it.

**A key column keeps a prefix beside the reference.** The leaf's record for a key stored out of line
is the sixteen byte reference, a two byte prefix length and then the first 512 bytes of the value, or
the first `page_size / 8` bytes at a page under 4,096. A comparison reads the prefix first and reads
the rest from the pages only when the prefix does not decide. A delta row holds the same record under
its own tag, `KEY_EXTENT`, so a decoder knows how long it is without knowing the column. A leaf that
the tree has not given a pool or the values refuses a comparison the prefix does not settle, with an
error, and never guesses an order.

**A separator is shortened, and stored out of line when that is not enough.** A split writes the
shortest prefix of the right leaf's first key that sorts above the left leaf's last key, when the
whole key is over `page_size / 8` bytes. When even that is over the limit, which two neighbouring keys
sharing a long prefix produce, the interior page keeps the reference, the prefix length and the
prefix in the separator's slot. The slot's length word has its top bit set, and bit 0 of the page's
flag byte says the page holds at least one such slot. No page has ever set either, so every page
written before this one reads as it always did.

### Layouts inside the file

The format version covers pages, records and the header. It does not cover what a virtual table
stores in its shadow tables. Those layouts carry their own numbers:

| Layout | Where its number is | What a newer number does |
|---|---|---|
| pages, records and header | byte 8 of the meta page, `crates/inillucent-pool/src/meta.rs` | the database does not open |
| an FTS5 index | a `%_data` row, `crates/inillucent-ext/src/vtab/fts5/layout.rs` | the database opens and the table's rows read. `MATCH`, any write, and `fts5vocab` fail with `the full-text index on T is in layout N, written by inillucent X.Y.Z, and this build reads layouts up to 3` |
| an `inillucent_search` index | the `format` row of `%_config`, `crates/inillucent-search/src/options.rs` | the database opens. Every read and write of the table fails with `the table is in format N, written by inillucent X.Y.Z, and this build reads formats 1 and 2` |

All three refusals carry the status `unsupported`, so the command line exits 3. An application can
then tell "upgrade and try again" apart from a wrong query and from an empty result.

A search table with no facet column stores format `1`. A search table with a facet column stores
format `2`, so a build that does not know facets refuses that table by name.

A missing FTS5 layout record means "a layout this build can read". Files written before the record
existed have none, and they open. The record is written by `CREATE VIRTUAL TABLE`, `rebuild` and
`delete-all`. An ordinary insert does not write it, because a file written by 0.1.2 through 0.1.7 can
hold rows in both FTS5 layouts. `term_value` in `crates/inillucent-ext/src/vtab/fts5/index.rs`
reads such a file one row at a time.

Release 0.1.1 is the one published build that misreads a later file. It answers
`WHERE note_fts MATCH 'segment'` with no rows on a file whose FTS5 index a later build wrote. Every
other query on that file answers correctly in 0.1.1.

**Checked by:** `crates/inillucent-compat/tests/nightly/release_format_history.rs` runs every published
release's own binary against a file this build wrote. The 0.1.1 `MATCH` answer is a row in its
`KNOWN_GAPS` list. `tests/interop/<version>/` holds a file each release wrote, and
`release_format.rs` opens each one, writes to it, crashes, and recovers. `format_refusal.rs` builds a
record from a future build and checks each refusal, including the command line's exit code.

---

## 7. Backup, `VACUUM` and integrity checks

| Command | What it does |
|---|---|
| `inillucent backup <file>` | copies the database file and its log files, under the shared lock, to a scratch file beside `<file>`, opens the copy and checks every tree in it, then renames it to `<file>`. A file already at `<file>` is replaced only then, while the backup holds that database's RESERVED lock, and the log files of the database it held are removed. The database being copied is refused as the destination |
| `inillucent restore <file>` | points this session at `<file>`. It changes no file. To replace a database, copy the backup over it |
| `VACUUM` | rebuilds the database: it runs the stored `CREATE` statements again, copies every row back through the normal write path, writes the result beside the database, and renames it over the database |
| `VACUUM INTO '<file>'` | writes a compacted copy the same way. It refuses a file that already exists, with `output file already exists` |
| `inillucent checkpoint` | runs `PRAGMA wal_checkpoint`. Run it before you copy a database file by hand |

`VACUUM` reads an ordinary table that has a rowid a page of rows at a time, in rowid order, about
8 MiB to a page, and writes each page into the new file before it reads the next. It does not hold a
whole table in memory. A `WITHOUT ROWID` table and a table with a column named `rowid`, `oid` or
`_rowid_` are read whole.

A rename replaces a directory entry in one step, so a crash leaves either the old file or the new
one. `VACUUM` holds the write lock from the start, so no other process can commit to the old file
after the rebuild read it, and takes the file exclusively before it removes the old log and renames
the rebuilt file, so every reader has finished with the old one. A process that still has the old
file open finds out the next time it takes a lock, or as it opens: it compares the number the file
system gives the path now with the one it read when it opened the file, and reopens when they
differ. On Windows that is one `GetFileInformationByName` call, and on Linux and macOS one `stat`. `VACUUM` and `VACUUM INTO` both fail inside an open transaction. `--root` confines both
(section 8).

`VACUUM` does all its file work through the connection's own `Vfs`: it creates the new file, renames
it with `Vfs::rename`, and deletes the old log segments through the same `Vfs`. An application that
supplies an encrypting or in memory `Vfs` therefore gets a `VACUUM` that stays inside it. The code is
in `crates/inillucent-engine/src/rebuild.rs`.

`VACUUM` also applies the `auto_vacuum` mode a connection set on a file that already had tables.
`PRAGMA auto_vacuum = FULL` on such a file changes nothing until the next `VACUUM`, which writes the
new file in that mode, raises it to format 3, and creates every root before any row page, so the roots
come out consecutive at the start of the file and `largest_root` names the highest of them. `VACUUM
INTO` writes the mode the source file has.

**Checked by:** `crates/inillucent-compat/tests/engine/vacuum_on_vfs.rs`, and `vacuum_crash.rs`, which
crashes a simulated machine inside the rename.

### `PRAGMA integrity_check` and `PRAGMA quick_check`

| Pass | What it finds | `quick_check` | `integrity_check` |
|---|---|---|---|
| every tree on its own | a leaf that does not parse, keys out of order, a separator that does not match its child, a sibling chain that skips a leaf | yes | yes |
| every page against every other page and the free map | a page two trees both reach, a page a tree reaches that the free map calls free, a page marked allocated that no tree reaches | yes | yes |
| every index against its table | a duplicate in a `UNIQUE` index, a row with no index entry, an index entry for a row that is not there | no | yes |
| every `inillucent_search` table and vector index against its rows | an index that holds a different number of vectors than the rows it indexes, a vector index whose row count differs from the non NULL vectors of its table | no | yes |

The page pass finds a page that two tables share. Each tree looks correct on its own in that case,
so only the page pass can report it.

A page that is allocated and that no tree reaches is lost space. No data is lost with it. No
statement leaves such a page behind: a dropped table, a `CREATE` that rolled back, and a `REINDEX`
all give their pages back.

Both checks read and never repair. Neither proves the database opens, because damage in the log is
outside the file they read. To check a database before you rely on it, open it and run a statement.

---

## 8. Limits on one request, and `--root`

### What one request may spend

`inillucent_base::budget` limits the rows, the bytes and the time one request may use, and holds the
flag `cancel` sets. The engine checks the budget at three points:

- every batch a result collects, which limits what the caller receives;
- every leaf a scan reads, which limits the work done on the way. A `SELECT` whose `WHERE` rejects
  every row still stops;
- every table a statement reads into memory to answer faster. The build side of a hash join counts
  its bytes, and a statement whose build side does not fit fails with `bytes`. A correlated
  subquery reads its table once into a hash table when no index serves its key. When that table
  does not fit, the subquery scans the table for each outer row as it did before, and the
  statement succeeds.

| Program | Rows scanned | Row bytes | Time | Rows one call returns | Request and reply size |
|---|---|---|---|---|---|
| a Rust application, a driver, `inillucent`, `inillucent-shell` | no limit | no limit | no limit | no limit | no limit |
| `inillucent-mcp` | 10,000,000 | 256 MiB | 60 seconds | 10,000. `limit=0` is refused by name. The default is 200 | a request line up to 1 MiB, a reply up to 8 MiB |

An application that links the engine has no reason to limit itself. A server that hands a database to
an agent does, so only `inillucent-mcp` sets limits. The numbers are `Limits::served` in
`crates/inillucent-base/src/budget.rs` and `MAX_ROWS`, `MAX_REQUEST_BYTES` and `MAX_RESPONSE_BYTES`
in `crates/inillucent-cli/src/mcp.rs`.

A join through an index holds rows for its own reason and has a limit of its own, outside the
budget. Once enough outer rows have arrived, it keeps them to pair them all with one walk of the
index instead of one search each. It emits them whenever they reach 8 MiB, and searches for them
one by one when the walk would find more than 8 MiB of matches. A walk that reads more of the index
than the searches would have cost makes the join search for every later row. Before the limit it
held every outer row until the end, and a join of 19 small tables passed 3 GB.

`cancel` sets its flag from any thread. The statement fails with the status `interrupted`, and the
connection stays usable. `inillucent capabilities` reports `cancel` as `partial`, because an operator
finishes the piece of work it is in before it sees the flag.

**Checked by:** `crates/inillucent-compat/tests/e2e/budgets.rs`, which drives the shipped
`inillucent-mcp` over `JSON-RPC`. One case checks that the command line has no limit, so a change
that put the limit everywhere fails.

### `--root` confinement

```sh
inillucent --root /srv/data --db /srv/data/app.rdb backup /tmp/copy.rdb
# Error [invalid_state]: "/tmp/copy.rdb" resolves to /tmp/copy.rdb, which is outside /srv/data,
# which this server is confined to.
```

`--root DIR` means no file outside `DIR` is opened for a request. `inillucent-vfs` enforces it, and
`inillucent-vfs` is the only crate that opens files. So `ATTACH DATABASE`, `VACUUM INTO`, `backup`,
`restore`, `import`, `export` and the database named with `--db` all follow the same rule.

The check resolves the real path. Each part of the path is followed through the file system, so a
Windows junction or a Unix symbolic link inside the root is replaced by its target before the
check. `..` removes the last part of the resolved path. A path that does not exist yet is checked up
to its deepest existing parent, so a file about to be created can be allowed.

**Checked by:** `crates/inillucent-compat/tests/e2e/confinement.rs`, which drives the shipped programs.
It first shows that each escape works without `--root`, so a refusal proves the confinement works.

---

## 9. Extensions and virtual tables

The host hands a virtual table module the root pages of its shadow tables. The module never looks up
a name and never opens a transaction of its own. FTS5 and the R-Tree keep their indexes in ordinary
tables, and this rule keeps them away from the catalog and the session.

`inillucent_search` is registered at the connection, one layer above the other modules.
`Registry::with_builtins` sits two crates below the retrieval engine, and registering it there would
link a vector index into every database.

**Checked by:** `fts5.rs`, `rtree.rs`, `vtab.rs`, `new_engine_vtab.rs` and
`new_engine_vtab_stream.rs`.

---

## 10. Keeping a vector index current

An `inillucent_search` table keeps its index in five shadow tables:

| Shadow table | What it holds |
|---|---|
| `%_content` | the rows, one column per declared column, facets included |
| `%_delta` | a log of the rows that changed since the index was last built |
| `%_gen` | the published generations of the built index |
| `%_state` | which generation is current and how far it covers |
| `%_config` | the declaration, including which columns are facets |

A facet's value goes into the index as an attribute of the row, so a search can filter on it before
it ranks.

Four operations touch the index, and each costs a different amount:

| Operation | What it does |
|---|---|
| a write | an `INSERT`, `UPDATE` or `DELETE` writes the row and one delta row. It does not touch the HNSW graph |
| a query | loads the current generation, applies the delta rows it does not cover, and answers from the merged index. BM25 scores depend on the whole corpus, so the delta must be merged before ranking. The merged index is cached on the connection for the same delta entries |
| a commit that folds | when the delta log passes its limit, the commit inserts each pending entry into the current generation and publishes the result as the next generation. The graph work is one insert per delta entry |
| `compact` or `rebuild` | `INSERT INTO docs(docs) VALUES('compact')` reads every row and builds a new graph. It removes the chunks earlier folds marked as deleted. It runs inside the caller's transaction like any other write |

### The settings

| Declaration | What it does | What it costs |
|---|---|---|
| no `compact` clause | the delta log folds at 1,024 entries (`COMPACT_FLOOR` in `crates/inillucent-search/src/options.rs`) | a fold builds a segment from its own batch and writes nothing else, so a commit's cost does not grow with the table |
| `compact = N` | the delta log folds at `N` entries | a larger `N` means fewer, larger segments: less work at query time, more work in the commit that folds |
| `compact = 0` | nothing folds automatically | the delta log grows without limit, and every query reads all of it until `compact` runs. A bulk load wants this, and the migration declares it |
| `threads = N` | a fold and a build use `N` cores | `threads = 1` keeps the engine on one core and makes a fold about `N` times slower |
| `mode = 'exact'` (the default for a table declared `USING inillucent_search`) | a vector search compares every row | recall is 1.000, and a fold cannot change an answer |
| `mode = 'approximate'` (the default for an index made with `CREATE INDEX ... USING inillucent_hnsw`) | a vector search walks the HNSW graph | recall depends on the graph |

### What folding costs

`inillucent-foldgate` runs two arms on the same corpus, vectors and commit boundaries, one row per
transaction, each arm in its own process. The `fold` arm folds. The `build` arm declares
`compact = 0` and runs `compact` at the commits where `fold` folds, which is the older behavior. The
run below used 40,000 documents of 64 dimensions, `mode = 'approximate'`, on a 24 core Windows
machine. It was recorded on this page on 9 September 2026.

| | fold | build |
|---|---:|---:|
| chunks inserted into the graph, whole run | 35,579 | 255,989 |
| chunks inserted by the largest single publish | 4,447 | 35,579 |
| generations published | 19 | 19 |
| commit time, median | 5.0 ms | 5.3 ms |
| commit time, 99th percentile | 17.1 ms | 17.2 ms |
| commit time, slowest | 5,189.0 ms | 4,085.1 ms |
| recall at ten, against an exact scan | 0.704 | 0.637 |
| peak memory | 180.9 MiB | 196.4 MiB |
| database file | 204.6 MiB | 204.6 MiB |
| reopen and answer the query set | 2,875.6 ms | 3,015.4 ms |
| reads served by a second connection during the run | 14,700 at 5.2 ms median | 17,912 at 5.0 ms median |
| reads refused | 0 | 0 |

Both arms answered the query set the same way after a close and a reopen. Folding did 7.2 times less
graph work over the run, and its largest publish was 8.0 times smaller. The slowest commit was
slower with folding, because a fold reads and decodes the generation it folds into before it writes
the new one. The median and 99th percentile commits were the same or faster.

Segmented generations then made the default fold limit a constant 1,024 entries. Measured on
100,000 documents, one row per commit, the median commit went from 0.152 ms to 0.032 ms and the
99th percentile from 0.923 ms to 0.097 ms. That run was recorded on this page on 13 September 2026.

Version 2.0.7 changed three things about a commit that merges segments, and one about the first
query after another process writes:

- **A segment is read by rowid.** `%_state` holds `gen_rows`, a map of where each segment's rows are
  in `%_gen`. Without it, loading one segment read every row of `%_gen`, each a blob of up to
  512 KiB: on a table of 120,000 rows of 768 numbers that was about 1 GB a load. A table an older
  release wrote has no map, and the first write that adds a segment builds it.
- **A fold is one batch on every core.** Folding a segment into a merge, and applying the delta rows
  a query has not seen, used to insert one document at a time into the graph on one core.
- **A merge stays within `merge_budget`.** A second fold in one commit happens only when it fits
  what is left of the budget.
- **A reader catches up in one batch.** After another process deleted and inserted 2,000 rows, a
  connection's next search took 3.26 s and now takes 0.52 s.

Measured with 2,000 rows of 768 numbers a commit and the default options, on a 24 core Windows
machine: the commits that merge took 13.7, 17.7 and 21.3 s at 40,000, 80,000 and 120,000 rows, and
take 2.1, 2.8 and 3.3 s.

### What an application can read back

`%_state` is an ordinary table:

| Key | What it says |
|---|---|
| `rows` | live rows in `%_content` |
| `chunks` | chunks in the current generation, live and deleted |
| `inserted` | chunks the last build inserted into the graph |
| `folds` | folds since the last `compact` or `rebuild` |
| `generation` | which generation is current |
| `covered` | the highest delta sequence the current generation contains |
| `gen_rows` | where each segment's rows are in `%_gen`, as three integers a segment: its id, its first rowid and its number of rows |

`chunks` minus `rows` is how many chunks the graph holds that no live row points at. An update marks
the old chunk deleted and adds a new one, and only `compact` or `rebuild` removes the old one. When
that difference or `folds` is large, run `compact`.

### What a failure leaves

Publishing a generation is a set of ordinary writes inside the caller's transaction. A crash during
a publish leaves the old generation current and the delta log unchanged. The generation a `compact`
or `rebuild` replaces stays in the file until `drop-old-generations` runs, because a snapshot opened
before the switch may still read it. A merge of segments deletes the rows of the segments it
replaces in the same transaction that names the merged segment, so a reader sees the segments
before the merge or the merged one, and never the name of a segment that was freed.

A merge that takes more than one commit leaves a segment stored as a chain: the segment's id names
its last link, and each link names the one before it. `drop-old-generations` keeps every link of
every live segment. Before version 2.0.7 it kept only the id the manifest names and deleted the
earlier links, and the table could no longer be read (`segment 42 is unreadable`). `rebuild`
repairs a table that lost links that way.

If a generation cannot be read back, the query fails with an error, and `rebuild` repairs it.
`%_content` holds every row, so the index can always be built again from the database alone.
`integrity-check` compares the recorded row count with the rows, checks every vector's width, names
any delta entry whose row is missing, and compares the number of vectors the index holds with the
number of rows. `PRAGMA integrity_check` runs the same check on every `inillucent_search` table, and
for a vector index made with `CREATE INDEX ... USING inillucent_hnsw` it also compares the index with
the non NULL vectors of the table it is on.

**Checked by:** `search.rs`, `search_crash.rs`, `vector.rs`, `new_engine_search.rs`, the graph's own
tests in `crates/inillucent-core/src/hnsw.rs`, and `inillucent-foldgate` for the numbers.

---

## 11. Where to go next

| Question | Page |
|---|---|
| Which SQL runs, and what differs from SQLite? | [SQL support](sql.md) |
| What does each pragma do? | [Pragmas](pragmas.md) |
| How fast is it, and on what machine? | [Performance](performance.md) |
| What do the 416 measured cases show? | [Feature comparison](feature-comparison.md) |
| How does the retrieval engine work? | [Architecture](architecture.md) |
| What may a crate link? | [Dependency policy](dependency-policy.md) |
| What is not built yet? | [Roadmap](roadmap.md) |
| What is each crate for? | [Repository](repository.md) |
| What does a term mean? | [Glossary](glossary.md) |
