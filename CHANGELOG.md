# Changelog

Every released version, what it was for, and what it is known not to do. The
dates are the dates the release was cut.

The version is the workspace's, which every package carries: the command line,
the shell, the MCP server, the migration tool, the C ABI library, and the Go,
npm, PyPI and Composer wrappers are all one number. `tools/doc-facts/check.mjs`
fails the build when any copy of it disagrees.

## 2.11.1, 23 December 2026

**On Windows, a database that holds data at the 1 GiB mark can be read and written beside another
connection.** The locking protocol locks 512 bytes at that offset, and releases before 2.0.7 stored a
page of data there once a file grew past 1 GiB. Windows refuses an ordinary read or write of bytes
another handle has locked, so such a file failed with `disk I/O error` and
`The process cannot access the file because another process has locked a portion of the file. (os
error 33)`. The Windows file layer now reads and writes those bytes through a mapped view, which
Windows does not apply byte range locks to. The lock offsets have not moved, so a process running an
older release still excludes this one. New files are not affected: 2.0.7 stopped using that page.
`VACUUM` moves an old file's data out of it.

## 2.11.0, 8 December 2026

**Post quantum encryption with ML-KEM-1024 key pairs.** `inillucent keygen <name>` writes
`<name>.private.key` and `<name>.public.key`, an ML-KEM-1024 key pair. ML-KEM-1024 is the key
encapsulation of FIPS 203 and the one NSA's CNSA 2.0 requires; NIST deprecates RSA and elliptic
curve keys after 2030. A database created or opened with the private key file is encrypted for the
key pair, and `PRAGMA encryption` answers `xchacha20-poly1305+ml-kem-1024`. The public key file
alone writes an encrypted database with `encrypt`, `backup`, `VACUUM INTO` and `rekey`, and only the
private key opens it. A key file is given wherever a key already is: `--key-file`,
`INILLUCENT_KEY`, the shell's `-key-file`, `ATTACH ... KEY`, `PRAGMA rekey`, the C library and every
driver. ML-KEM-1024 is written in this repository and passes every ML-KEM-1024 case of NIST's ACVP
test vectors. A database encrypted for a key pair has a version 2 file header, which earlier
releases refuse as damaged. Passphrases and raw keys are unchanged. `inillucent capabilities` lists
`post_quantum_encryption`. See [Encryption at rest](docs/encryption.md#encrypt-for-a-post-quantum-key-pair).

## 2.10.3, 2 December 2026

**Two processes that create tables in one file at the same moment no longer give two tables one
tree.** Every table and index has a tree identifier, stored in its catalog row. A connection numbered
new trees from a counter it set when it opened the file, and rereading the catalog after another
process committed did not move that counter. So a process that opened the file before another
process created a table gave its own next table the identifier the other table already had. Every
later open found two catalog rows naming one tree. It read one table through the other table's
tree, so a filter on a column only one of them has failed with "the tree read for FROM term 0 does
not carry column 10". `PRAGMA integrity_check` named the root pages of the tree it could not reach
as never used, and an insert could reuse a rowid and fail with a `UNIQUE` constraint. Two processes
running one batch of `CREATE TABLE IF NOT EXISTS` statements on a new file, with no transaction
around it, did this in every run on Linux. A new tree's identifier is now above every identifier
in the catalog the connection holds. A file already damaged this way is not repaired: create the
tables again in a new file and copy the rows.

**A table another process creates in an attached file can be read.** The catalog of an attached file
was reread after another process committed, but the new table was given no tree in this connection,
and every query of it failed with "bad parameter or other API misuse".

**A statically linked musl program can run statements on its main thread.** The guard that refuses
a statement nested deeper than the calling thread's stack can hold read the main thread's stack from
`pthread_getattr_np`. musl answers that for the main thread with only the part of the stack mapped
so far, which is less than the 128 KB the guard keeps in reserve, so every statement on the main
thread was refused with `too_big`, the open included. On musl the main thread is now taken to have
three quarters of `RLIMIT_STACK`, or of 8 MiB when the limit is unlimited. The kernel counts the
program's arguments and environment against the same limit, and they may use up to a quarter of
it. [Embeddings](docs/embeddings.md#the-build-needs-the-embed-feature) now says that `embed(TEXT)`
is not available in a static musl program.

## 2.10.2, 19 November 2026

**A read only connection no longer treats a log that ends in a cut short record as a new commit.**
A writer that stops in the middle of an append leaves the start of a record after the last whole
one. A writable open cuts those bytes off, and a read only connection may not. From 2.10.1 a read
only connection compared the length of the log on disk with where its replay ended, so on such a
log every statement looked like a commit by another process: `PRAGMA data_version` rose on each
one, and each one replayed the whole log again. The connection now reads the bytes where its
replay ended and counts a commit only when a whole record of the log starts there.

**A `GROUP BY` read through an index sorts for an `ORDER BY` in another collation or key order.**
When the rows were grouped by walking an index, the executor took the groups to be sorted for any
`ORDER BY` over the group keys. A walk of a `NOCASE` index answered
`GROUP BY e ORDER BY e COLLATE BINARY` in `NOCASE` order. The sort is now skipped only when the
`ORDER BY` names the group keys in the walk's own order and collation.

**Two dependencies move up.** `windows-sys` goes from 0.59 to 0.61 and `tokenizers` from 0.21 to
0.23. Nothing a program sees changes.

**`inillucent embed` on the processor writes the same bytes as `embed()` again.** On an Apple M4 Pro,
114 of 295 vectors the command wrote at the default batch size differed from `embed(prefix || text)`
in their last bits, though [Embeddings](docs/embeddings.md#embedding-a-whole-table) promised they
were equal byte for byte. The command padded the shorter texts in a batch to the longest one, and
on that processor a padded text rounds differently from the same text alone. On the processor a
batch now holds only texts with the same number of tokens, so nothing is padded. The 2,661 passages
of the example corpus took 339 s and 295 s that way, against 358 s and 319 s before. A graphics
card still pads. The test that checks the promise had only run on the Windows development machine.

## 2.10.1, 19 November 2026

**`inillucent setup-embeddings runtime` installs ONNX Runtime from NuGet.** Every URL in the
`github.com/microsoft/onnxruntime` repository, release downloads included, now answers 404, so the
command could not install the runtime on any platform. It now downloads Microsoft's
`Microsoft.ML.OnnxRuntime` package from `api.nuget.org`, or `Microsoft.ML.OnnxRuntime.Gpu.Windows`
and `Microsoft.ML.OnnxRuntime.Gpu.Linux` with `--gpu`. The packages are pinned by SHA-256, and only
the folder of the package for this machine's platform is decompressed. The CPU package holds every
platform's library and is 121 MB, so the first `setup-embeddings all` downloads about 670 MB where
it used to download about 620 MB. ONNX Runtime is still 1.22.0. A new test, run when
`INILLUCENT_NETWORK_TESTS` is set, checks that every package in the table is served and installs the
runtime for the machine it runs on. An earlier release can still use a runtime set with
`ORT_DYLIB_PATH`.

**A process on macOS that called `embed()` or `rerank()` exits with code 0 again.** From 2.8.0,
every `inillucent`, `inillucent-shell` and `inillucent-mcp` process on a Mac that embedded printed
the right answer and then aborted at exit with exit code 134 and `mutex lock failed: Invalid
argument`, under every residency profile. A script that reads the exit code saw every embedding as a
crash. 2.8.0 began holding one reference to ONNX Runtime's environment for the life of the process,
on every operating system, to stop a crash at exit on Windows and Linux. On macOS the `ort` crate
releases the environment before ONNX Runtime's own destructors run, and that release has to be the
last one: with the reference held, ONNX Runtime freed the environment itself, after a mutex it locks
was gone. The engine no longer holds the reference on Apple targets, and every other target is
unchanged. The C library and the Node and Python packages use the same engine code; only the three
programs were run on a Mac. The three suites that drive `embed()` and `rerank()` through the command line read the
abort as a machine with no model and skipped, so none of them failed on a Mac. They now skip only
when the program printed a refusal, and a new case checks the exit code under every residency
profile.

**Fixes contributed through pull requests.**

- In safe mode, `.trace FILE` in the shell opens no file, as in the reference.
- On macOS, the TLS loader opens libssl with the dynamic loader flags libc defines for that
  system. Before, every migration over verified TLS on a Mac was refused, even with
  Homebrew's OpenSSL installed.
- A refused TLS load says why each candidate library was passed over, and keeps looking past a
  library that opens without the functions it needs.
- A correlated subquery in a `LEFT JOIN`'s `ON` runs when the right table is read through an
  index.
- The buffer of an index join is bounded at 8 MiB, and joins of more than eight tables are ordered by
  cost. A join of 19 small tables written out of order had grown past 3 GB.
- A setuid or setgid process loads no ONNX Runtime.
- A read only shell writes nothing to the database, and a read only connection reads the commits
  of a writer that stays open. A read only look at a database with a log used to replay the log
  into the file.

## 2.10.0, 1 November 2026

This release runs inillucent in a web page. The engine compiles to WebAssembly for the
`wasm32-wasip1` target, and two new npm packages carry it. [docs/web.md](docs/web.md) has the
details.

**`inillucent-wasm` is the engine as one WebAssembly module.** It is the C library, 6.6 MiB and
2.4 MiB compressed with gzip, with a WASI host written in JavaScript, because browsers provide no
WASI functions. Files are kept in memory, or in the browser's origin private file system from a
worker. It passes the 35 cases of `drivers/conformance/suite.json` under Node, and the OPFS test
passes in Chromium and Firefox: rows and a full text index survive a page reload, and a second
worker on the same database is refused with `DatabaseBusyError`.

**`inillucent-web` is the client for a page.** It has the API the other clients have. After one
`await connect()`, every call is synchronous and the database is in memory; `exportDatabase()`
returns it as a `.rdb` file. `openPersistent(name)` keeps a database between visits, with calls
that return promises. It lives in the inillucent-clients repository.

**The C ABI is 1.6.0.** `inillucent_buffer_alloc` and `inillucent_buffer_free` give a
WebAssembly host memory inside the module to pass SQL text and bytes in. Both are provisional, and
nothing else in the ABI changed.

**The engine changes are below the SQL.** `inillucent-vfs` has a WASI platform beside Windows and
POSIX. Its locks are decided inside the instance, which is one process with one thread, and its
shared memory is on the heap. The stack guard that refuses a statement nesting too deeply with
`too_big` now finds the stack's ends on WebAssembly; before, it limited nothing there.
`std::process::id` and `std::env::temp_dir` panic on WASI, so the engine asks
`inillucent_base::process::id` and uses `/tmp` there.

**Known limits.** `embed()` is not in the WebAssembly build, because the ONNX runtime it needs does
not build for WebAssembly. A statement with thousands of nested parentheses can run out of the
JavaScript engine's own call stack before the engine's guard sees it; the instance stops,
`inillucent-web` swaps in a second one on the same files, and the statement is reported as
`too_big`. Playwright's WebKit on Windows has no OPFS, so Safari's OPFS path is not tested here.

## 2.9.0, 30 October 2026

This release fixes the defects found by the eleventh bug hunt. Eight areas were compared with SQLite
3.53.4 by about 1.2 million generated and hand written statements: applications written through the
language packages, files that older releases and real SQLite wrote, JSON, window functions, dates
and numbers, FTS5 and R*Tree, the bugs other projects found since mid October, and the pragmas. 421
new cases in `compat/corpus/usage/bug-hunt-11-*.sql` compare each fix with SQLite.

**A table that a release before 2.1.0 altered after a table constraint is read again.** Those
releases wrote `ALTER TABLE ... ADD COLUMN` by appending the column after the table's constraints in
the stored `CREATE TABLE`. Releases from 2.1.0 refuse that text, and the open skipped the table, so
the table and its rows were missing with no message. The columns are now moved in front of the
constraints when the stored text is read, `.dump` writes the reordered text, and the next checkpoint
writes it back to the file. A table, index or trigger whose stored text still cannot be read now
stops the open with a message that names it. The fixture `tests/interop/alter-after-constraint/` was
written by 2.0.2.

**`rtree_i32` stores 32 bit integers, and a table an earlier release wrote reads correctly.**
Releases up to 2.8.1 stored `rtree_i32` cells as floats. A table made by this release records that
it holds integers. A table without that record is read as floats and converted by its first write.
A value an earlier release had already rounded, such as 16777217 stored as 16777216, stays rounded.

**FTS5 matches SQLite's query language and scoring.** The query parser follows SQLite's grammar:
`NOT` takes the phrases after it, nested column filters combine with the outer one, and the nesting
limits and error messages are SQLite's. `bm25`, `highlight` and `snippet` count a phrase only in rows
where its part of the query matched, and `NEAR` with three or more phrases is decided as SQLite
decides it. `bm25` no longer reads the other rows to score one, so it went from 40.4 s to 0.1 s over
20,000 rows in a debug build. The trigram tokenizer is built, with `case_sensitive` and
`remove_diacritics`, and narrows `LIKE` and `GLOB`. FTS5, R*Tree and geopoly tables work in temp and
attached databases. `unicode61` character classes, `categories`, `tokenchars` and `separators` follow
SQLite's tables for every code point. External content tables read columns by name and honour a
`content_rowid` that names an ordinary column. `INSERT OR ROLLBACK` on an FTS5 table no longer empties
it.

**Foreign keys.** A deferred foreign key fails a commit only when the transaction left more rows
breaking it than there were before the transaction wrote a table the key involves, as in SQLite. A
row that broke the key before, written while `foreign_keys` was off, no longer fails every later
commit. Foreign key actions compare the child's stored value under the parent column's affinity,
as SQLite's development version does (its `test/fkey8.test`), so a cascade no longer deletes a
child whose value only matches after conversion. The pinned 3.53.4 still applies the child column's affinity.

**Pragmas and lifecycle commands.** `PRAGMA query_only` refuses writes to virtual tables, `VACUUM`,
`ANALYZE`, `REINDEX` and `user_version`. `ALTER TABLE ... DROP COLUMN` is refused while a quoted or
non ASCII reference to the column remains. `PRAGMA data_version` counts other connections' commits,
`schema_version` follows another connection's change and is kept per database, and `cache_size` and
`synchronous` are per database. `integrity_check` reports rows that break a `CHECK` constraint.
`VACUUM` keeps non ASCII names and `sqlite_stat1` and removes its temporary file when it fails. A
collated index in a file an older release wrote is detected and rebuilt, in `main` and in attached
files.

**Speed.**
- `CREATE INDEX`, `CREATE VIEW` and `CREATE TRIGGER` derive only the table they change: 800 tables
  with an index, a view and a trigger each went from 6.0 s to 0.57 s.
- Expression indexes answer ranges, `BETWEEN`, `IN`, `ORDER BY ... LIMIT`, `min()`, `max()` and
  `GROUP BY`. Over 200,000 rows `min(json_extract(p,'$.k'))` went from 42 ms to 0.3 ms.
- Sliding window aggregates are linear in the size of the frame.
- Nested `json_each` over a column went from 14.5 s to 0.2 s.
- A correlated subquery that is fed the same outer value again answers it once.
- Rows of 800 or more integer columns share a leaf: 1,000 rows of 900 columns take 10.6 MiB, where
  they took 31.4 MiB. SQLite takes 3.9 MiB.

**Queries.** A `LIMIT` reaches a recursive CTE read through a view, a derived table or a chain of
CTEs, so a view over an unbounded recursion read with `LIMIT 5` returns five rows. A CTE inside a
view no longer collides with the query that reads the view. A sort above a window pass reads rows
larger than its buffer. Constant `WHERE` terms stop at the first false one. A `FROM` list past 200
terms and a join of more than 64 tables are refused with SQLite's messages. An aggregate of an outer
query held only by an unread column of a `UNION ALL` subquery is dropped, as SQLite drops it.

**Dates, numbers and text.** On Windows `localtime` and `utc` use the current rules of the time zone
for years before 2007 and after 2037. `printf` flags, `subsec` rounding, date modifiers with two
signs, `log()` of text and blobs, and `unistr_quote` of a NUL match SQLite. The shell prints
`char(1114111)` as UTF-8.

**Language packages.** A deeply nested statement is refused for want of stack where it overflowed
the stack. The Node package refuses several statements in one call and accepts a script that holds
its own `BEGIN`. A missing parameter value is refused with `Incorrect number of bindings supplied`.
A closed Python connection ends its statements.

**Migration.** `inillucent migrate` reads a short record's missing columns as their defaults, stores
the full key of a `WITHOUT ROWID` index, keeps the order of triggers, rebuilds an external content
FTS5 table from its owner, carries R*Tree tables, and accepts a zero byte file.

**A process that starts while a killed fold's journal is on disk replays the log from the right place.**
A fold writes its meta record and then deletes its rollback journal, and the journal holds the previous
meta record. A writer killed between the two leaves a finished fold and a journal that undoes it. The next
process to find the journal put back the old pages and the old meta record, and announced the old
record's generation plus one, which is the generation the killed fold had written. A process that had
already read the killed fold's record compared the two numbers, found them equal, and replayed the log
from the killed fold's checkpoint over the old pages. It failed with `page is not a leaf`, or a reader saw
half of a transfer. The restore now announces a generation above the one the file held before it began.
The nightly storm on an encrypted file with a 64 page pool, with kills four times as often as the nightly
run makes them, failed in 3 of about 35 runs before the change and in none of 72 after.

**Known limits.** An FTS5 query with three levels of nested `AND`, `OR`, `NOT` and `NEAR` still gives a
different `bm25` or highlight from SQLite in about 2 to 4 of 100 random queries. A table and an index
each take at least one 32 KiB page, so 3,000 tables with one index each take 197 MB where SQLite
takes 25 MB.

## 2.8.1, 17 October 2026

**`UNION ALL` with `OFFSET` no longer evaluates the select list of the rows it skips.** SQLite hands
a `UNION ALL`'s `OFFSET` to its arms, and each arm counts a row off before it computes its result
columns, so in `SELECT a, CASE WHEN a=3 THEN json('x') END FROM s UNION ALL SELECT 8, 9 LIMIT 1
OFFSET 5` the skipped third row never runs `json('x')`. 2.8.0 did this for one `SELECT` and still
projected every arm's rows before the compound applied its `OFFSET`, so the skipped row raised
`malformed JSON`. The arms now share one count of rows to skip, and each arm skips below its
projection when nothing above it decides which rows survive. An arm with `DISTINCT`, an aggregate
or a window still counts the rows it answers, and `UNION`, `INTERSECT`, `EXCEPT` and a sorted
compound still apply the `OFFSET` to the finished answer, as SQLite does. Nine differential cases
compare it with SQLite, and four of them failed before this change.

**`ntile` reads its bucket count from the first row of each partition.** SQLite takes the argument
when it steps a partition's first row and never reads it again, so
`ntile(CASE WHEN a > 10 THEN 0 ELSE 2 END) OVER ()` answers every row in two buckets. The engine
read the count on every row and failed at the eleventh with `argument of ntile must be a positive
integer`. A window function whose value fails over a partition it computes whole, such as any call
`OVER ()`, returns no row of that partition before the error, as in SQLite; new differential and
Rust driver cases check it through the shell and the driver.

**FTS3 and FTS4 `MATCH` binds its operators the way SQLite does.** `OR` binds tighter than two
words side by side, so `x y OR z` is `x AND (y OR z)` where FTS5 would read `(x AND y) OR z`. A
`-` term is taken out of where it stands and applied to the whole query, so `x -y NEAR/3 w` is
`(x NEAR/3 w) NOT y` and not `x NOT (y NEAR/3 w)`, and `-x y` is `y NOT x` where it was refused.
Parentheses only separate words, a `-` directly before a word inside another (`x-y`) is a `-` term,
and a column name after a `-` is a word. 15 FTS4 and 3 FTS3 queries in the usage corpus compare the
answers with SQLite, and 17 of them differed from it in 2.8.0. An FTS5 table refuses a character that no FTS5
token starts with, so `MATCH 'x NEAR/3 y'` is `fts5: syntax error near "/"`, as in SQLite, where it
matched nothing.

**A correlated subquery over a table with no index finds its rows by a hash table when its key is
an expression of the outer row.** A block such as `EXISTS (SELECT 1 FROM i WHERE i.k = o.a + 1)` or
`(SELECT v FROM i WHERE i.n = lower(o.name))` read its whole table for every outer row; only a bare
outer column was a key. The block now computes the expression once per outer row and looks it up in
the table it builds once per execution. An expression that fails is left to the scan, which fails
on the same row, and a function whose answer can change between calls, such as `random()`, keeps
the scan. At 20,000 rows in each table the `EXISTS` went from 11.0 s to 76 ms and the `lower()` key
from 41.2 s to 61 ms. On the full gate `correlated.exists.expression` went from 0.08x to 1.22x and
`correlated.scalar.expression` from 0.28x to 54x against SQLite.

**`INSERT ... SELECT` into an empty table past 32 MiB is as fast as it was before 2.8.0 moved its
source rows to a file.** The rows were read back from the file, built and checked once to find a
failing row before anything was written, and then read, built and checked a second time to write
them. The build now checks each row once as it writes it. A row that fails, or a rowid that does not
increase, ends the input, the tree of the rows before it is finished and given back by the
statement's undo, and the statement reports the failure or hands the rows to the row by row insert,
as before. Copying 3,000,000 rows of an integer key, an integer and a short text, two runs of four
after a quiet window: 2.7.0 0.75 to 0.79 s, 2.8.0 1.05 to 1.08 s, now 0.76 to 0.79 s. With an index on
the target: 1.34 to 1.40 s, 1.80 to 1.98 s and 1.53 to 1.57 s; the rest of that difference is the
index's sort writing runs to a file, which is what keeps its memory bounded. Peak memory is 2.8.0's:
161 MB, and 199 MB with the index, against 550 MB and 598 MB in 2.7.0.

**A CUDA card that the driver does not have is refused before ONNX Runtime's CUDA provider loads,
and the command line exits normally again.** About one process in 300 that asked for
`INILLUCENT_EMBED_DEVICE=cuda:99` crashed at exit, and 2.8.0 worked around it by ending every
process that had loaded ONNX Runtime with `TerminateProcess`. Full page heap shows the cause:
ONNX Runtime's CUDA provider, unloaded after it failed to start, releases a static `shared_ptr`
whose control block it had already freed, and writes into freed memory. The engine now asks the
NVIDIA driver (`nvcuda.dll` or `libcuda.so.1`) how many cards there are first, and refuses a card
that is not there with the same message, so the provider never loads for it. That covers the C
library and the packages that load it too, which had no workaround. The command line
now ends with `TerminateProcess` only after a CUDA provider loaded and then failed to start; a run
on the processor, on a card that exists, or with `on-demand` residency exits normally and runs clean
under full page heap. 600 runs each: `cuda:99` exits 1 every time, the processor exits 0 every time.

**A range `DELETE` through the `Connection` is level with SQLite.** Bug 40 was a measurement of
2.4.2 at 0.30x. On 2.8.0, both engines on the performance cores, 10 rounds, two runs after a quiet
window: 1.03x and 1.00x. It is closed with those numbers.

**Three costs that single row inserts gained after 2.4.2 are gone.** An append to a full leaf of wide rows
tried a splice and a sizing pass before the split it was always going to take; after one failed
pack of a leaf of unpacked rows the tree now splits its next appends at once. The leaf sizing pass and the encoder read every
value of a row twice to work out the wide row threshold, which only matters for a value longer than
64 bytes. A `UNIQUE` probe that missed searched the leaf again to see whether the key could
continue in the next leaf, where one comparison answers it. Five alternating runs of 40 rounds,
2.8.0 with only these changes against 2.8.0: `write.insert.batch` 2.34x to 2.37x against 2.31x to 2.35x,
about 1%, where 2.4.2 reads 2.56x to 2.59x. The rest of that difference, about 8%, is the per row cost
of the format 4 leaf encoder (narrow integer slots and a class for each value), which is part of the
file format and stays.

**Bug 23 did not reproduce under heavier load.** One run of `durability::process_readers` on
29 September 2026 lost an acknowledged row under 24 way parallel load. A stress harness,
`tools/stress-process-readers.mjs`, runs the suite many times at once beside busy loops: 1,200
rounds, 2,400 runs of a writer and four readers that resynchronise after every commit, six copies at
once beside eight busy loops, found no lost row and no gap. With the 960 runs of the previous release
that is 3,360 runs. There is no code change.

## 2.8.0, 14 October 2026

**A query that fails partway returns the rows before the failure through the C library and the
Python, Node, PHP and Go packages.** SQLite hands out every row ahead of the one that raised the
error and then reports the error, as the Rust driver and the command line now do (see below).
The C library dropped those rows, so a query that failed on its 4th row gave a Python, Node or C
caller the error and none of the first 3 rows. `inillucent_error_take_rows` (ABI 1.5.0, provisional)
returns them once as a result the caller frees with `inillucent_rows_free`, and returns `NULL` when
the statement failed before its first row. The Python `DriverError.partial` is a `Rows` through the
C library and a list of dictionaries through the command line helper `query`. The Node error has an
array of row objects as `partial`, the PHP `Error::$partial` is a list of associative arrays, and the
Go `Error.Partial` is a slice of maps. Each is empty or `null` when no row came before the failure.

**A query that fails partway returns the rows it produced before the failure, then the error.**
SQLite hands out every row ahead of the one that raised the error and then reports the error. The
Rust driver and the command line reported only the error. In Rust, `Error` has a new field,
`partial`, which holds those rows cut to the same `limit` as a success. It is `None` when the failure
came before the first row and for a statement that is not a query. `Error` no longer implements
`Eq`, because `partial` can hold floating point values. `==` still works through `PartialEq`, but code
that needs `Error: Eq`, such as a generic bound or a key in a `HashSet`, has to change. `inillucent query` and the MCP tools return the rows in
the `rows` member of the failure, and the shell prints them before the error. A sort, an aggregate,
`UNION`, `INTERSECT` and `EXCEPT` build their whole answer first, so they return no rows before an
error.

**An `UPDATE ... FROM` in a trigger body writes the joined values.** The body statement was run
with only its target table, so the `FROM` table its assignments named did not exist when the body
ran. It now joins its `FROM` terms as the same statement does outside a
trigger. Four differential cases compare it with SQLite, with `BEFORE` and
`AFTER` triggers, `new` and `old` values, and a `FROM` table that matches a row more than once.

**A trigger that writes a second table with a vector index updates that table's index.** A row a
trigger body inserted, updated or deleted in another table that had its own vector index was
applied to the index of the table that fired the trigger, so the second table's index lost the
row or kept an old vector, and a search over it returned wrong rows. Each write now goes to the
index of the table it changed.

**`PRAGMA integrity_check` compares search tables and vector indexes with their rows.** An
`inillucent_search` table whose index had lost a row, or a vector index missing a row its table
still had, passed the check. Both are now reported by name.

**A cosine table accepts a query vector of any length.** The table scaled the stored vectors to
length 1 and used the query vector as it was passed, so the order of the hits was right but
`confidence(docs)` changed with the query vector's length: 0.517 for `'[0.2, 0, 0]'` against 0.753
for `'[1, 0, 0]'`. The query vector is now scaled to length 1 too, and both give the same answer. A
query vector of length 0 is used as given, and an `l2` table still uses the query vector as given,
because length is part of an L2 distance.

New tests fail each package's call when the rows are missing.

**`LIMIT` with `OFFSET` no longer evaluates the select list of the rows it skips.** In
`SELECT a, CASE WHEN a = 3 THEN json('x') END FROM t LIMIT 1 OFFSET 5` SQLite skips row 3 without
running `json('x')` and answers row 6. The engine projected every row ahead of the `LIMIT`, so the
skipped row raised `malformed JSON`. The `OFFSET` is now applied below the projection when the rows
reach the `LIMIT` in the order they are answered in: no `ORDER BY` that needs a sort, no `DISTINCT`,
no aggregate and no window function. Those four keep evaluating every row, as SQLite does. A
`UNION ALL` with an `OFFSET` still projects the rows it skips.

**A join with a derived table that is known to be small returns its rows in SQLite's order.**
`SELECT t.a, j.k FROM t, (SELECT 1 k UNION ALL SELECT 2) j` returned `10|1, 10|2, 20|1, 20|2` where
SQLite returns `10|1, 20|1, 10|2, 20|2`. SQLite sizes a subquery it cannot flatten and makes the
small one the outer loop. The planner gave every subquery the row count of a table it had not
analysed, so both orders cost the same and the written order stood. A subquery with no `FROM`
clause, a `UNION` or `UNION ALL` of such subqueries, and one with a constant `LIMIT` are now sized
the way SQLite sizes them, which puts them first. A subquery over a table keeps the default size,
so it stays where it was written, as it does in SQLite. A `CROSS JOIN` still pins the order. Ten
join statements in the ordering differential suite compare the order with SQLite, and five of them
failed before this change.

**`DISTINCT`, compound selects and window functions no longer hold every row.** Only `ORDER BY` wrote sorted runs to a temporary file; the others kept every row in memory. Over 3,000,000 rows `row_number() OVER (ORDER BY a)` peaked at 650 MB, a running `sum` with `rank` at 884 MB, `SELECT DISTINCT` at 434 MB, a `UNION` at 893 MB and an `EXCEPT` at 692 MB; they peak at 108 MB, 147 MB, 160 MB, 176 MB and 192 MB now. `DISTINCT`, `UNION`, `INTERSECT` and `EXCEPT` hash while their keys and rows fit in 32 MiB and sort in runs past that, and the answers are the same rows in the same order. Each arm of a compound is pushed into the set operation by its own pipeline instead of being collected first. A window computes one partition at a time and hands its rows on, so it holds the largest partition and not the table. A partition larger than 32 MiB is computed a run of peer groups at a time when every call is `row_number`, `rank`, `dense_rank` or an aggregate over the default frame; a window with another call, such as `ntile`, `lead` or a frame with following rows, still holds one partition whole. A window query with a `LIMIT` stops reading once the limit is met, so an overflow in a row past the limit is no longer reported.

**`INSERT ... SELECT` no longer holds every source row in memory.** The statement still reads all of its source before it writes a row, so no row it writes is read back by its own source. Source rows past 32 MiB are now appended to a temporary file as they arrive and read back in order. Into a table that holds rows or has a `UNIQUE` index, the rows are written one at a time inside the same statement, so a failure on any row puts every earlier row back and names the same constraint as before. Into an empty table the rows are built and checked twice from the file and written a chunk at a time while the indexes sort in runs; a source whose rowids do not increase takes the row by row insert. Copying 3,000,000 rows peaked at 622 MB into a table that held a row and 527 MB into an empty one, and peaks at 167 MB and 142 MB now.

**`CREATE INDEX` and `REINDEX` no longer hold every entry in memory.** The entries were scanned into one arena of about 105 bytes an entry and sorted there, so an index over 5,000,000 rows peaked at 543 to 616 MB where SQLite stays near 10 MB. The arena now holds at most 32 MiB. When it fills, the entries held are sorted and written to a temporary file as a run, and the runs are merged into the tree builder a chunk at a time. A `UNIQUE` index is checked over the merge before any page is written, so a failure leaves nothing behind. An index over 3,000,000 rows peaked at 321 MB before and 132 MB after.
**Two connections on one file see each other's commits when the log rolls to a new segment, and an
attached file does too.** The log moves to a new segment when the open one reaches 64 MiB, and that
writes no meta record. A connection asks whether the next segment exists, and on Windows it skips
that question while its segment's oplock says no other process opened it. A second connection in
the same process shares the segment's file object, so its roll left the oplock unbroken and the
first connection read pages without the commit, and a write from those pages gave two connections
different rows. A roll now moves the segment's token on. A file attached with `ATTACH` never asked
about the next segment at all, so it showed a stale file in the same case; it asks now. A new test
sets the segment size to 128 bytes so that every statement rolls.

**A session that only reads no longer leaves a discarded transaction to be found at every open.**
A writer killed inside a large transaction leaves records with no commit record, and the next open
discards them and says so. Recovery wrote nothing about that, a session that only read did not
fold on close, and every later open scanned the same records and printed `recovered the log` again.
A connection that can write now folds on close after an open that discarded a transaction, so the
second open recovers nothing.

**A table another process created is found by an open connection.** This was reported for a
connection that ran `CREATE TABLE a` and then met a table `b` made by the command line in another
process, and it already works: a statement that fails to compile checks whether the schema moved and
compiles again, and a column added by another process is read by the next statement. A test now runs
those exact steps, with and without parameters.

**Printing a large result and loading a large file no longer hold the whole result or the whole
file.** `inillucent-shell` collected every row of a statement before it printed the first, and
`SELECT a, b FROM t` over 3,000,000 rows peaked at 984 MB where `sqlite3` stays near 10 MB. The
shell now prints the rows as the engine produces them in `list`, `csv`, `tabs`, `quote`, `ascii`,
`tcl`, `c`, `jatom`, `line`, `insert`, `json`, `jobject`, `html` and `count` modes, and the same
statement peaks at 67 MB. `inillucent query` kept every row to cut the list to `--limit` and peaked
at 896 MB with the default limit; it keeps the rows it prints and counts the rest, so `total` is
unchanged and the peak is 71 MB. `.import` read and parsed the whole file before it inserted a row
(407 MB for 1,000,000 rows); it reads a block of the file at a time and inserts at most 20,000 rows
in one statement, and the same file peaks at 70 MB. A sorted result still needs the memory of the
sort. The modes that size each column to the widest value (`column`, `table`, `box`, `markdown`,
`qbox`, `psql`, `split`) and `--limit 0` of `inillucent query` hold the result, as they must.
`Connection::query_each` in the Rust driver hands each row to a `RowSink` as it is produced.

**A process that used `embed()`, or asked for a CUDA card that would not start, no longer crashes as
it exits.** On Windows about 30 of 100 runs of `INILLUCENT_EMBED_DEVICE=cuda:99 inillucent query
"SELECT length(embed('a word'))"` printed the refusal and then ended with `STATUS_ACCESS_VIOLATION`
or `STATUS_STACK_BUFFER_OVERRUN`, and a process that dropped a session ended the same way about one
run in six. The `ort` crate released ONNX Runtime's environment while the process was exiting, after
other libraries had started to unload, and the release read freed memory. The engine now holds one
reference to the environment from the moment it first builds a session, on every operating system,
so that release is never the last one. A few runs in a thousand still crashed when many programs ran at once, because `ExitProcess` ends the CUDA and ONNX Runtime threads in the middle of a heap operation and an unrelated library then freed into that heap. On Windows the `inillucent` program now flushes its output and ends the process with the exit code it chose, without running library detach code, once ONNX Runtime was loaded. `inillucent embed` no longer keeps finished sessions in a
static to avoid the drop. The idle reaper leaves a session alone once the process has started to
exit. A new C call, `inillucent_release_models` (ABI 1.5.0), drops the loaded embedder and reranker
sessions, and the Node and Python packages call it when the process exits. The macOS abort in Node
(`mutex lock failed: Invalid argument`, exit code 134) has the same cause; the change is made for
Apple targets as well, and it has not been run on a Mac.

**Each connection of one `Database` has a transaction of its own.** `Database::session` in Rust,
`Database.connect()` in Python and `inillucent_connect` in C returned connections that shared one
transaction. A `BEGIN` on one was joined by the other, the other read its uncommitted rows, and a
write through the second was undone by the first one's `ROLLBACK`, so an acknowledged write was lost.
The first connection still runs on the engine the open made. Every later connection runs on an engine
of its own over the same file, which takes the file lock the way a second process does: it reads only
what is committed, and a second writer is refused with `busy` after the busy timeout. A function, a
collation, an authorizer or a pragma set on one connection is no longer set on another. The C library
frees a connection's engine when its last handle is freed. A program that opened a connection for every
statement now pays the cost of opening an engine each time and should keep its connections.

**Every call on a Python `Database` takes one lock the database owns.** The Python binding let the
interpreter lock go while the engine ran, so two threads could be inside one connection together. A
second thread now waits for the first call to finish. `Connection.cancel()` does not take the lock.

**An FTS5 table can take its content from a view, and an external content table scans its owner.**
`CREATE VIRTUAL TABLE f USING fts5(body, content='v', content_rowid='id')` with `v` a view returned
no rows from `SELECT * FROM f`, and `rebuild` indexed nothing, because the module read the owner
through a tree and a view has none. The rows of the view are now read with a query, as SQLite does,
for a scan, for a lookup by rowid, for `highlight()` and `snippet()`, and for `rebuild`. A scan of
any external content table, FTS3, FTS4 and FTS5, also reads the owner's rows instead of the rows
the index has been told about, so it answers before the first `rebuild`, as SQLite does.

**A commit to an FTS5 table writes what its rows add, not the lists of every word they contain.**
A load that committed each statement read the whole list of each word a row contained and wrote it
back, so a word in every row was rewritten for every row and the work grew as the square of the rows. The index now writes each commit's postings as a segment of its own and merges
small segments into larger ones, so each posting is written a number of times that grows with the
logarithm of the rows. A deleted row is hidden by a marker in a newer segment until a merge drops
it, and `INSERT INTO t(t) VALUES('optimize')` merges everything into one run. An index an earlier
build wrote is read as before and is marked as layout 3 on its first write, so a build that does
not read segments refuses it by name. `SELECT count(*) FROM t_idx` after deleting every row is no
longer 0 until `optimize` runs.

**FTS3 and FTS4 `MATCH` reads SQLite's default query language.** `MATCH 'x NOT y'` was an
exclusion here and is a search for the three words `x`, `NOT` and `y` in SQLite. `AND` is a word
too. `NEAR` and `NEAR/n` were handed to the FTS5 parser, which needs the `NEAR(a b, n)` spelling, so
`x NEAR/3 y` matched nothing. A bare `NEAR` is `NEAR/10`. A `NEAR` with no term on one side is the
error `malformed MATCH expression`. A `-` in front of a quoted phrase is only a separator.

**A checkpoint makes the data pages durable before it writes the meta record.** The checkpoint
that follows a log fold wrote the pages and the shadow meta slot and synced once for both, so a
power loss inside that sync could leave the new meta record beside a torn catalog page that the log
no longer covered, and the next open refused the file. The pages now have a sync of their own, which
makes a fold sync the data file three times instead of twice. A test cuts the power at every sync of
a `DELETE` followed by `PRAGMA wal_checkpoint`; 8 of 168 cuts damaged the file before, none after.

**A reader on Windows notices a rollback journal that another process put back.** A reader that
holds the oplock on its log segment skips reading the meta record, and a journal restore changes the
record without opening the segment, so the reader went on answering from pages the restore had taken
away. The process that restores a journal now opens the log segments first and holds them until it
is done.

**A row of 2,000 integer columns fits a 32 KiB page.** A row of about 1,940 integer columns or more
failed with `a row of N columns does not fit one page`, where SQLite allows 2,000. A leaf spends eight
bytes on each column's directory entry and the tagged form of an integer took nine. A row whose numbers
take more than half a page in that form is now written with each integer in the fewest bytes that hold
it: two bytes under 128, three under 32,768, five under 2,147,483,648. That holds about 3,200 such
columns. A row of integers that need eight bytes each still holds about 1,925, and a longer one is
refused as before. The first wide row moves the file to format 4, with the `FormatRaised` log record, and
a release that stops at format 3 refuses the file by name. Tables with narrower rows, and files that
hold none, are written exactly as before.

**`ALTER TABLE ... ADD COLUMN` takes time that does not depend on the number of rows.** It read every
row, built a new tree from them and freed the old one: 783 ms for `ADD COLUMN e DEFAULT 5` on 800,000
rows, where SQLite takes 19, and 1,841 ms with a `CHECK`. It now writes the catalog row and no leaf
when the default is a literal. A leaf written before the column existed reads the default for it, and
is rewritten with the column the first time a write lands in it, one leaf at a time. A read writes
nothing, a delete widens nothing, and a table with no row, a statement inside a transaction and a
default the engine has to evaluate take the old path. `CHECK` is still run over the existing rows,
as SQLite runs it. The first such column moves the file to **format 4**, with a log record of its own,
`FormatRaised`: a release that stops at format 3 refuses the file with
`this database is format version 4 and this build reads version 3`, and refuses a log that holds the
record by kind. A file that never gains a column on a table with rows stays at the format it had.
`docs/relational-architecture.md` has the details.

**`VACUUM aux` shortens the file of an attached database.** It used to fold the log and leave the
file at its old length. A delete that left every leaf a tenth full freed one page of 147, so the
free map had nothing to give back either. `VACUUM aux` now packs each table and index of the
attached file into new trees in the same file and cuts the file after the commit. It does not
rename a new file over the old one, so another process that has the file attached keeps working.

**`ATTACH` takes any expression as its file name.** `ATTACH ?1 AS x`, `ATTACH 'a' || 'b' AS x` and
`ATTACH (SELECT path FROM p) AS x` exited 3 with `unsupported`. The engine now evaluates the
expression when the statement runs, with the statement's bound parameters, and reads the value as
text as SQLite does, so a NULL names a private temporary database. `--root` confines the evaluated
name the same way it confines a literal one. `VACUUM INTO ?1` takes its parameter the same way.
The `attach_computed_path` row of `inillucent capabilities` is now `yes`. The examples of the
`unsupported` status in the documentation, the skills and the conformance suite use
`EXPLAIN EXPLAIN SELECT 1`.

**A correlated lookup into a grouped view or derived table reads the view once.** A query such as
`SELECT (SELECT g FROM agg WHERE agg.s = o.v) FROM o`, where `agg` is a view with a `GROUP BY`,
ran the view's query again for every row of `o`. `EXPLAIN` already printed the automatic index
SQLite builds there, and the engine built it only for a plain table. A correlated subquery whose one
table is a derived table or a view that reads nothing from the outer row now runs the view's query
once and probes the rows. Doubling the rows of `o` from 400 to 800 changes the pages fetched from 225
to 226. A comparison against an expression of the outer row, such as `agg.s = o.v * 5`, still runs the
view's query for each outer row.

**Two tests count the work of a range `DELETE` and of a key comparison.** A `DELETE` of 40,000 rows
of a table with an integer primary key writes 81 `DeleteRows` records and fetches about 1,700 pages,
at every release from 2.1.5 to this one, and the new tests fail if it writes a record for each row
or fetches more. The test that a key is stored out of line is now inlined into the comparison of a
leaf's key with a probe, and the delta area tests one tag byte before it slices a row. Each was a
function call and a returned `Result` for every key column of every comparison, and together they
were about 5% of `write.insert.batch` once keys could be stored out of line.

## 2.7.0, 14 October 2026

**`ROLLBACK` restores everything a transaction changed, including after `DROP` and `ALTER TABLE`.**
Bug hunt 10 found rollbacks that lost or kept rows. With foreign keys on, `BEGIN; DROP TABLE p;
ROLLBACK` brought `p` back with no rows, because the rows `DROP TABLE` deletes first were put back
into a tree that was no longer attached. `INSERT`, `UPDATE` or `DELETE` followed by `ALTER TABLE ...
ADD COLUMN` or `DROP COLUMN` in one transaction kept those changes after `ROLLBACK`, and lost rows
the transaction had deleted. A rollback now puts each row back into the tree the restored catalog
names. Also: a rolled back `DROP` of an FTS5 table or of a table with a vector index leaves the
table usable, `ROLLBACK` of `DROP TABLE` keeps the `AUTOINCREMENT` counter, `ROLLBACK TO s0` ends
the savepoints opened after `s0`, `REINDEX` and `ROLLBACK` leave the index as it was, and
`schema_version` goes back too.

**Attached and temporary databases keep their own foreign keys, triggers, counters and schema
changes.** A foreign key in an attached or temporary table looked up its parent in `main`, so every
write to the child failed with `no such table: main.p`, or was checked against a `main` table of the
same name. A trigger in an attached database read and wrote `main` when its body named a table
without a database. `AUTOINCREMENT` counters of two databases were kept in one `sqlite_sequence`.
`DROP TRIGGER`, `DROP VIEW` and `ALTER TABLE ... RENAME` of an attached file inside a transaction
were lost when the file was opened again. `VACUUM aux` wrote `main`'s statistics into `aux`'s
catalog, and `VACUUM aux INTO` copied `main`. `DROP TRIGGER` of a temporary trigger on a `main` table
reported success and left the trigger firing. Each is fixed.

**A connection can always end its transaction.** `ROLLBACK`, a `COMMIT` of a transaction that wrote
nothing, and pragmas that set only the connection, such as `busy_timeout`, take no lock. They used to
fail `busy` while another connection held the file to write it, which left the transaction open, and
the statements after it reported success and were lost at close. A transaction that has read and
written nothing goes on after another connection's `VACUUM`, where every statement and its
`ROLLBACK` were refused until the connection closed.

**A failed statement keeps nothing it should not.** With a foreign key that can reach its own table
anywhere in the schema, a statement on a table with a trigger that broke a foreign key failed and
kept its rows; the `todo-mvc` example's own test found it.

**A write transaction's memory no longer grows with the rows it changes.** Each changed row kept a
before image in memory until the transaction ended, so `UPDATE` of every row of a 564 MB table
peaked at 825 MB. Past 16 MiB the oldest before images now go to a temporary file, which only a
rollback reads; that `UPDATE` peaks at 219 MB. `VACUUM` reads a table a page at a time instead of
whole. `CREATE INDEX` and the shell's `.import` still hold their input in memory.

**`ALTER TABLE` rewrites only what it renames.** `RENAME TO` rewrote a CTE that had the table's name,
`RENAME COLUMN` rewrote an `ORDER BY` that named a result alias, so a view returned its rows in
another order, and both missed temporary views and triggers when a temporary table of the same name
existed. `ADD COLUMN c AS (c)` was accepted and the next statement overflowed the stack; it now
fails with `generated column loop on "c"`, and an `ADD COLUMN` generated expression is checked as
`CREATE TABLE` checks one. `RENAME` of a table with a vector index carries the index, and
`ALTER TABLE ... RENAME` of an FTS5 or `inillucent_search` table renames its shadow tables. The
shadow tables of a module can no longer be dropped, altered or given triggers on a defensive
connection, which the shell is. `DROP VIEW` drops the view's triggers.

**Dumps and migration.** `.dump` and `inillucent dump` panicked on a table name with a character of
several bytes. A SQLite `.dump` of a database with an `AUTOINCREMENT` table or an FTS5 table loads
into `inillucent-shell`, the FTS5 table with its rows. `inillucent migrate` brings over FTS5
`UNINDEXED` columns and tables of up to about 1,900 integer columns, and `VACUUM` works on a file
release 0.1.1 wrote with an FTS5 table.

**Queries.** An `IN` subquery correlated to the query two levels out failed with `the tree read for
FROM term 1 does not carry column 0`; a random generator hit it in 540 of 3,432 queries. A
recursive CTE that read itself on the right of a `LEFT JOIN` ran until it was stopped, and is now
refused as SQLite refuses it. A string or blob result over the 1,000,000,000 byte limit fails with
`string or blob too big` before it is built. A recursive CTE compares with the column's affinity and
removes duplicates with its collation, a bare column beside `max()` under `GROUP BY` comes from the
max row, and an uncorrelated subquery's error is raised only if its value is used. `x IN (SELECT
...)` over a table valued function went from 6.2 s to 0.09 s.

**A table loaded in key order takes about the pages a bulk build gives it, and `VACUUM` keeps that.**
Twenty thousand rows of two integer columns loaded in 500 row `INSERT ... VALUES` statements took 25
pages of 32 KiB. The same rows copied by one `INSERT ... SELECT` took 10, and SQLite's file for them
was 2.3 to 2.5 times smaller than this engine's. A row of two integers takes about 30 bytes in a
leaf's delta area and about 12 bytes once the leaf is packed. A full leaf that rows were being
appended to was split at once, so it kept the 40% of a page its rows packed to. It is now packed
again first when that frees a third of the page, and split when it does not, which is what a wide
row does. The same 20,000 rows now take 11 pages. `VACUUM` reloads a table in chunks of 20,000 rows
and only the first chunk is built in one pass, so a table of 2,000,000 rows came out of `VACUUM` at
1,898 pages from 1,910. A file already written keeps its layout until `VACUUM` rewrites it. Loading
400,000 rows of two integers in 500 row statements took 13% to 16% more processor time in the
shell, and the wall time stayed within the 8% spread between runs.

**An older copy of the database file, put back beside the log segments of the newer file, opens.**
A segment names its database by uuid, and a copy of the file has the same uuid. The open replayed the
newer file's log into the copy, which lacks the pages the newer file's bulk builds wrote straight into
it, and failed with `replaying the log: record kind 18 ... read 0 of 32768 bytes`, or, when the pages
held something else, wrote rows into them and left `integrity_check` failing. The open now stops
before it writes anything when a committed bulk build names a root page the file does not hold or
holds from before the checkpoint, renames the segments with `.foreign` added to their names, and opens
the file as the copy was. The command line says so, and `--output json` carries
`log_segments_set_aside`. A log that belongs to the file is replayed as before.

**`IN` and range filters on an `inillucent_search` facet are applied inside the search.** Before,
only `facet = value` was. `facet IN (...)`, `>`, `>=`, `<`, `<=` and `BETWEEN` were applied by the
engine to the `k` rows the search had already chosen, so `day >= '2026-06-01' AND k = 1` returned no
row whenever the best row was older, while newer matching rows existed. No error said so. An
application filtering a Slack archive by date and by several channels found it.

- The search now chooses its `k` rows from the rows that pass the filter. A range compares the facet
  as text, byte by byte, which is what SQL does with a `TEXT` column, so ISO dates and zero padded
  numbers select the rows SQL would select.
- An `IN` list runs as one search, so `k` counts the whole answer and `ORDER BY rank` holds across
  every value. A virtual table module can now ask for an `IN` list's values all at once, the way
  SQLite's `sqlite3_vtab_in` works: `IndexQuery::take_whole_list` in `best_index`, and
  `FilterPlan::list` in `filter`. `IndexQuery::collation` tells a module which collation a
  constraint compares under.
- Any other test on a facet, such as `!=`, `NOT IN`, `LIKE`, an `OR`, or a comparison under
  `COLLATE NOCASE`, is still applied to the `k` rows the search returns. `docs/vector-search.md`
  lists which tests run where.

**A bug hunt over random write workloads found 21 more differences from SQLite 3.53.4, and this
fixes them.** The workloads were compared with SQLite after every block, including
`PRAGMA integrity_check` and a reopen.

- An `INSERT` refused for a duplicate key no longer leaves the pages of a long value it had already
  written. Ten refused inserts of a 9,000 byte text grew the file by four pages, and
  `integrity_check` reported `Page 5: never used`. `integrity_check` inside a transaction also no
  longer reports the pages of an index that `REINDEX` replaced, or of a dropped table, before the
  commit gives them back.
- An immediate foreign key is checked after `NOT NULL`, `UNIQUE` and `CHECK`, so a row that breaks
  one of those reports that error. `INSERT OR IGNORE` of a row skipped by one of them no longer
  raises the foreign key error. `INSERT OR FAIL` of several rows keeps nothing when a row it wrote
  broke a key and a later row failed another constraint. A deferred key that fails an autocommit
  `INSERT ... RETURNING` returns the rows and then the error.
- `UPDATE` and `DELETE` visit rows in the order SQLite does: the table in rowid order, for a
  statement with no `WHERE` or with a `WHERE` no index answers. They used the narrowest index that
  held the columns the statement read. A `WITHOUT ROWID` table is read in key order unless a
  covering index was created after its primary key, as SQLite does.
- `INSERT OR REPLACE` and `UPDATE OR REPLACE` recompute a `STORED` generated column after a default
  replaced a `NULL`. A `WITHOUT ROWID` table with a `UNIQUE` column that is also a `DESC` primary
  key column opens and updates, and an `ON CONFLICT` target on a unique index that holds the rowid
  alias is refused. The refusal names the clause by position when there are several.
- An upsert's `excluded.col` and `new.col` and `old.col` in a trigger compare without the column's
  affinity: `excluded.c1 > 3` over a `TEXT` column given 21 is true, and `new.c0 = 7` over a `TEXT`
  column holding `'7'` is false.
- `changes()` and `total_changes()` count the row whose `AFTER` trigger raised `RAISE(FAIL)`.
  A `STRICT` table is type checked before its `BEFORE INSERT` triggers fire.

**The published `inillucent` crate builds with the `embed` feature in a new project.**
`inillucent-core` asked for `ort` version `2.0.0-rc.10`, which cargo reads as any later release
candidate. With no lock file, cargo picked `2.0.0-rc.14`, which changed `Session::builder` and removed
`EnvironmentBuilder::commit`, so the first build failed. The requirement is now `=2.0.0-rc.13`, the
version this workspace builds and tests with. A project that depends on 2.6.0 or earlier with the
`embed` feature can add `ort = "=2.0.0-rc.13"` to its own `[dependencies]` to get the same result.

**A failed model download no longer leaves a `.part` file and an empty folder.** `inillucent
setup-embeddings` said "Nothing was installed" when a proxy refused the download, and left
`model.onnx.part` in a new model folder. The partial file is now removed whenever a later run could
not continue it: always for the `curl` transport that macOS uses, and when it is empty for the built
in client, which resumes a partial file with a `Range` request. A model folder the failed run left
empty is removed too.

**The command line, the shell and the Node package agree with the documentation in several places.**

- `inillucent query` and the MCP tool `inillucent_query` report `syntax` for a statement that does
  not parse, such as `SELEC 1`. They reported `readonly`.
- `PRAGMA aux.encryption` answers for the attached database `aux`. It answered for the main
  database whatever the qualifier said.
- `strftime()` and `geopoly_svg()` with no arguments return NULL, as in SQLite.
- `inillucent-shell`: `.header off` works, as does any prefix of `.headers` that SQLite accepts.
  `.mode --quote csv` and `.mode --quote list` read the mode name after `--quote` as SQLite does. A
  usage error in a dot command given as an argument starts with `argv[N]:`. `.open --readonly
  missing.db` reports the failure, switches to an in memory database and exits 0, as SQLite does.
  `.trace stdout` writes each statement. `.archive` with no arguments prints the usage text.
  `.connection` names a database opened as `:memory:` by that name.
- The Node package's in process route carries `feature` on a failure, as the program route does,
  and refuses a write through `query()` with status `readonly`. `ATTACH ?1 AS o` through `query()`
  was `unsupported` on one route and `readonly` on the other.
- The refusal of an FTS5 `tokenize='trigram'` says `the fts5 tokenizer trigram is not built`.
- A JSON vector of the wrong width in a `VECTOR(N)` column, and in an `inillucent_search` table, says
  it is not a vector of the declared width. The search table said `SQL logic error`.
- `k = 1000001` on an `inillucent_search` table is refused. It was lowered to 1,000,000 without a
  word.
- `docs/pragmas.md` names the column each pragma answers. Pages that gave a count, a
  message, a plan number or a path that differs from what the programs print now match them.

## 2.6.0, 13 October 2026

**An `inillucent_search` table can tokenize a language other than English.** Until now every table
stemmed with Snowball English and dropped English stopwords, so Portuguese text was indexed as if it
were English: `notificações` did not reach `notificação`, and `notificacao`, typed without accents,
never found it.

- `tokenize = '<name>'` names a tokenizer pack: a JSON file that gives a Snowball stemmer (any of
  the 18 that `rust-stemmers` links, or none), a stopword list, accent folding and suffix rules.
  `porter`, the built in English tokenizer, stays the default, and a table that names no tokenizer
  produces exactly the terms it produced before. A test compares 61 lines of text against the terms
  recorded before the change.
- `inillucent tokenizer list`, `install --file` and `remove --name` manage the installed packs, and
  `inillucent-mcp` serves the same command as `inillucent_tokenizer`. That is 35 commands and 30 MCP
  tools.
- `examples/tokenizers/pt-br.json` is a Brazilian Portuguese pack: the Snowball Portuguese stemmer,
  PostgreSQL 17.5's `portuguese.stop`, accent folding, and 12 suffix rules. On 2,311 Portuguese
  words it gives PostgreSQL's folded stem for 2,297, and for 376 of the 389 accented ones.
- A table copies its pack into its `%_config` when it is created, and every later open reads that
  copy. Removing the installed pack does not affect the table, and the file opens on a machine that
  never installed it.
- A name that is not installed is refused with the status `invalid_state`, and the message lists
  `porter` and the installed packs. A stored pack in a later format is refused as `unsupported`.
- An older release from 2.5.5 on opens a database that holds a pack table, and only a statement
  that uses the pack table fails, with `no such tokenizer`. Releases up to 2.5.4 cannot open such a
  file at all. `docs/tokenizer-packs.md` has the details.

## 2.5.5, 12 October 2026

**A virtual table whose module refuses to connect no longer stops the whole file from opening.**
The open used to fail at the first module that refused, so a file holding one search table with an
option this build does not know could not be read at all, plain tables included. Now the file
opens, every other table reads and writes, and a statement that uses the refused table fails with
the module's own error, such as `no such tokenizer: pt-br`. A table whose module this build does
not have answers `no such module: <name>`, as SQLite does. This is what lets a release from
before tokenizer packs read a database that holds a table with a pack.

- A module an application registers with `Database::register_module` now connects the tables in
  the file that use it. The open ran before the module was registered, so such a table was never
  connected after a reopen and every statement on it failed.
- A `CREATE VIRTUAL TABLE` that a module refused after its shadow tables were written left its
  undone writes open in the log when nothing else followed it, and every later open reported a
  discarded transaction. A failed schema change now commits its undo, as a failed `INSERT`,
  `UPDATE` or `DELETE` already did.

## 2.5.0 to 2.5.4, 10 and 11 October 2026

**The shell now matches `sqlite3` 3.53 on its command line, exit codes, bytes and modes.** Text
and files that are not UTF-8 pass through unchanged, `.exit N` sets the exit code, statement
arguments run one at a time, `.open` takes its options, `.backup`, `.save`, `.clone` and
`.dbtotxt` work on a database in memory, `.backup aux FILE` copies `aux`, `.tables`, `.schema`
and `.indexes` list `temp` and attached databases, and `.mode` has `ascii`, `qbox`, `tcl` and the
options `sqlite3` has. `docs/getting-started.md` lists what changed.

**A bug hunt driven by real applications found about 100 defects, and this fixes most of them.**
Eight hunts ran: application schemas the way ORMs write them, messy real data, speed against
SQLite, the command line's round trips, two processes on one file, processes killed while they
write, search with writes and reopens, and SQLite's own fixed bugs from 3.46 to 3.53. Each fix has
a test that failed before it. `tasks/task-2217-bug-hunt-8.md` has every defect, its test and the
ones left open. The usage corpus can now close the database and open it again in the middle of a
case: a line `-- reopen` runs the rest of the case in a new shell process.

Wrong answers and lost data:

- A `UNIQUE` index accepted a duplicate of the first key of every leaf after the first: 6529, 13057
  and 19585 in a 20,000 row integer column. Plain `INSERT`, `OR IGNORE`, `OR REPLACE`, both upsert
  forms and `UPDATE` all let it through. `PRAGMA integrity_check` reports such a duplicate as
  "non-unique entry in index"; delete the extra row and run `REINDEX`.
- A process that kept a database open ran each statement with the plan it compiled before another
  process changed the schema: `SELECT *` returned the old columns, a dropped column failed with an
  internal error, and an `INSERT` after another process dropped and recreated the table reported
  success and was lost. A table, view or column another process created was never found.
- Two processes that opened a missing database at the same moment could delete the file the other
  had just created, and a process could fail with "cannot find the file" because another created
  the file a moment after it looked. An empty file now opens as an empty database, as in SQLite.
  In 2.5.0 a process that opened the file while another was still creating it could still fail
  every statement with "the database has no catalog tree", because the creating process let the
  file go before it wrote the catalog. It now holds the file until the catalog is written, for
  `ATTACH` of a new file as well.
- `n IN (1, '1')` over an index returned the row twice and an `UPDATE` applied twice; the same for a
  `NOCASE` column and `IN ('a@x.com', 'A@X.COM')`.
- `INSERT INTO t(rowid, ...)` ignored the value when the table has an `INTEGER PRIMARY KEY`, so
  `INSERT INTO new(rowid, a) SELECT rowid, a FROM old` renumbered every row.
- `PRAGMA user_version` and `PRAGMA application_id` set inside a transaction survived `ROLLBACK`.
- `VACUUM` reset the `AUTOINCREMENT` high water mark, so an id could be handed out twice, and dropped
  WAL mode from the file. It is also about 150 times faster: it copied each row in a transaction of
  its own.
- A table deleted from the front, such as a queue or a log trimmed to its newest rows, never gave a
  page back, and the file grew by every round of inserts it took. At pages smaller than the default
  it then still kept an interior page and a leaf for each parent a trim emptied, about 6 pages a
  round at 4,096 byte pages; such an interior page now hands its last child to the one beside it
  and is freed, and the file stays the same size over 40 rounds.
- A foreign key's `CASCADE`, `SET NULL` and `SET DEFAULT` ran after the parent's `AFTER` triggers,
  and a `DELETE`'s `RETURNING` was computed before them.
- `inillucent backup` onto the database it copies destroyed it. A backup over an existing database
  now replaces it only after the copy is checked, and removes the replaced database's log.
- FTS5: integer `bm25()` weights were ignored, a prefix query after a write in the same transaction
  failed, `UPDATE ... SET rowid` wrote the rowid into the first column, a failed multi row insert
  kept its earlier rows, `'rebuild'` added to the statistics, `snippet()` did not choose or centre
  its window as SQLite does, `rank MATCH 'bm25(...)'` was refused, and a multi row update or delete
  took time that grew as the square of the rows. FTS3 and FTS4: `docid` writes, reads through
  `content=`, the default `snippet()` column, `notindexed` and the `merge` commands. The `ascii`
  tokenizer and the `porter` stemmer now give SQLite's tokens.
- `VACUUM` in one process lost rows another process inserted beside it: 265 of 502 acknowledged
  inserts in one measurement, with no error and a clean `integrity_check`. `VACUUM` let go of the
  write lock before it renamed the rebuilt file into place, and a process that still had the old
  file open went on writing to it, and could truncate the rebuilt file's log by name. `VACUUM` now
  waits for readers to finish, as SQLite's does, removes the old log and renames the rebuilt file
  while it holds the file exclusively. Every connection that takes a lock, and every open, checks
  that its path still names the file it opened, and reopens when it does not. A backup written
  over a database another process has open holds that database's write lock across the rename
  too. In the bug hunt's `VACUUM` scenario with writers killed at random, 4 of 30 runs lost commits
  before and 0 of 80 after.
- After a process was killed in the middle of a write, the processes that opened the file at the
  same moment could lose acknowledged commits. One of them put back the rollback journal the
  killed process left, and every other one opening at that moment skipped the journal and read
  pages it had not been put back over. They failed with "replaying InsertRow ... found no room
  in leaf", and the next open that succeeded stopped at that record and dropped every commit
  after it. An open now waits while such a journal is being put back.
- With several processes writing and one checkpointing, a process could checkpoint without the
  commits another process had made after a roll of the log to a new segment, and those commits
  were lost. A connection now notices the roll before it relies on what it last read.
- `SELECT DISTINCT` over an index that later writes had filled, from several processes, returned
  too few values or failed with "database disk image is malformed".
- A connection that ran a statement and then a deferred `BEGIN`, such as a process per request
  that sets `PRAGMA busy_timeout` first, could wait out the whole busy timeout beside another
  process doing the same. Four such workers finished 16 to 31 of 60 transactions; they now finish
  all 60.
- `inillucent backup`, `VACUUM INTO` and `PRAGMA wal_checkpoint` beside another process's open
  transaction waited the whole busy timeout and then failed. The backup and `VACUUM INTO` now copy
  the file and its log under a shared lock, and `wal_checkpoint` answers with `busy` set to 1, as
  SQLite does. A process that opened the file beside another's transaction waited 5 to 10 seconds
  before its first read, and `PRAGMA user_version` and the other pragmas that only read asked for
  the write lock. Both now answer at once.
- A nearest neighbour query on an empty vector index failed, and an `inillucent_search` `MATCH`
  silently read FTS5 operators as words; they are now refused as unsupported.
- `DETACH` of a database attached before another one that the open transaction had written was
  refused, where SQLite detaches it and commits the write. After any `DETACH` of an earlier
  database, `<later>.sqlite_schema` was "no such table".
- A process waiting for a lock slept longer between tries the longer it had waited, up to 50 ms, so
  a process that had just committed and wanted the lock again took it ahead of one that had waited
  seconds. With 16 processes each running `BEGIN IMMEDIATE` for 15 s, the slowest transaction
  waited 4.9 s of the 5 s busy timeout. A wait now tries every 2 or 3 ms once it has waited 15 ms:
  the slowest transaction waited under 0.9 s, the 99th percentile fell from about 2 s to about
  0.4 s, and 70% more transactions committed.
- `PRAGMA max_page_count` was reported and not enforced, so a write past it succeeded. A statement
  that needs a page past the ceiling now fails with `database or disk is full` (status `full`),
  takes no page and is undone. As in SQLite for a statement that writes many rows, the open
  transaction stays open; SQLite rolls the whole transaction back when a statement of one row
  fails this way, and this engine does not. A ceiling of 0, a negative number or text is ignored,
  as in SQLite, where it used to lower the ceiling to the page count.
- `PRAGMA auto_vacuum = FULL` and `INCREMENTAL` changed nothing, and `PRAGMA incremental_vacuum`
  rebuilt the whole file. A file in FULL mode now gives pages back at every commit and a file in
  INCREMENTAL mode gives back N pages for `PRAGMA incremental_vacuum(N)`. Each step moves the last
  page of the file into the lowest free page, rewrites the one reference that named it, lowers the
  page count and lets the next checkpoint cut the file. A leaf, an interior page, an out of line
  value chain, a shared extent page and a root move. A page that cannot be placed stays where it
  is and the step stops. Table and index roots are kept at the start of the file in both modes.
  A delete now frees the out of line values of the rows it deletes in the same statement, where
  they used to stay allocated until the row's page was rewritten. Deleting 1,900 of 2,000 rows
  of 480 bytes at 8,192 byte pages leaves a file of 27 pages, down from 311, and no free page.
  New files are format 3 and write owned extent pages, which record the tree and the key of
  their owner so that a page can be moved. A format 2 file keeps the older extent layout until
  a long key or `VACUUM` raises it to format 3. `.dbinfo` reports the largest root page.
- A database made at a page size other than the default and opened without naming the size kept
  the default size in memory, so `VACUUM` rebuilt the file at 32,768 byte pages.
- FTS3 and FTS4 `snippet()` chose its window the way FTS5 does, so for long text it showed
  different words from SQLite. It now uses SQLite's FTS3 fragment selection, which picks up to
  four fragments that cover the most phrases and joins them with the ellipsis text.
- About 40 smaller differences from SQLite in `GLOB`, affinity, `IS`, `strftime`, `unistr`, JSON5,
  `printf`, window frames and the parser.
- An indexed or primary key value over about 32 KB was refused with "this row is larger than a page
  even with its large values stored outside it; a key column is never stored outside the page", and
  an index over keys of about 17 KB could fail to split with "bad parameter or other API misuse".
  SQLite stores a 50,000 character value in an indexed `TEXT` column. A key over `page_size / 8`
  bytes, 4,096 at the default page size, is now stored on pages of its own like any other large
  value, and the leaf keeps a reference and the first 512 bytes of it, so a search compares the
  prefix and reads the rest only when the prefix ties. A separator in an interior page is shortened
  to the shortest prefix that still separates its two leaves, and stored out of line when two
  neighbouring keys share a prefix that long, which is what duplicates of a long value in an indexed
  column produce. Nothing changes for a key under the threshold, and the longest key is now
  1,048,576 bytes, refused with a message that says so. The same change prices both halves of a
  split, so a row too large for a page is refused with a sentence instead of "bad parameter or other
  API misuse".

**Every new file is format 3, and no earlier release opens a format 3 file.** A format 3 file may
store a key or a separator out of line, and its extent pages record the tree and key of the row
that owns them. A file an earlier release created stays at format 2 until it first stores a key or
a separator out of line or is rebuilt by `VACUUM`, which write a new log record (kind 19) before the
first page. A format 2 file that does neither stays byte for byte a format 2 file, which every
release from 0.1.8 on reads. Releases from 0.1.5 to 2.4.2 refuse a format 3 file by name as
`unsupported`, 0.1.1 to 0.1.3 report it as malformed, and a log holding the new record is refused by
kind, as with every record added since 0.1.8. So a database created by this release cannot be
opened by an earlier one. Files written by released versions open with no migration, and nothing
lowers a file's number once it has moved.
`docs/relational-architecture.md` section 6 has the table of what each release sees.

Speed, measured on 10,000 rows in each of two tables with no index on the compared column, against
SQLite 3.53.4 (median of three runs through each shell):

- A correlated subquery whose table has no index for its comparison with the enclosing query read
  that table once for every outer row. It now reads the table once into a hash table and looks up
  each outer row in it. `WHERE EXISTS (SELECT 1 FROM b WHERE b.k = a.k)` went from 1.219 s to 5 ms
  (SQLite 5 ms), `NOT EXISTS` from 1.226 s to 5 ms (SQLite 0.94 s), and `SELECT sum((SELECT
  count(*) FROM b WHERE b.k = a.k)) FROM a` from 2.185 s to 7 ms (SQLite 1.73 s). The whole
  condition of the subquery still runs over the rows found, so only the rows it reads change.
  `PRAGMA automatic_index = OFF` turns it off, and a request byte budget too small for the table
  makes the subquery scan as before and the statement succeed. A subquery inside `UPDATE`,
  `DELETE` and `INSERT` keeps scanning. A statement with a single outer row pays for reading the
  table into the hash table: about 3 ms for 10,000 rows.
- A join whose condition had anything beside equalities, such as `ON a.k = b.k AND a.id < b.id`,
  or whose equality had an expression on one side, such as `ON a.k = b.k + 1`, ran as a nested
  loop although its plan printed an automatic index. It now runs through the hash join: 2.0 to
  2.8 s became 5 to 7 ms (SQLite 3 to 5 ms). The hash join tests the rest of the condition for
  each pair its key finds, so a row of `a` whose partners all fail it is still null extended in a
  `LEFT` join, and `RIGHT` and `FULL` joins keep the rows nothing matched.
- `EXPLAIN QUERY PLAN` shows these. A subquery used as an aggregate argument, as in `sum((SELECT
  ...))`, printed no node and now does. A correlated `IN` printed a `CREATE BLOOM FILTER` line that
  SQLite does not print and no longer does. A positive `EXISTS` over a table read this way prints
  the loop and automatic index lines SQLite prints for it, other correlated subqueries print the
  same two lines under their node, an index that is `PARTIAL` or keyed on a constant says so, and a
  key that is an expression prints as `(<expr>=?)`. `docs/sql.md` lists where the text still
  differs from SQLite.

The command line: `import` drops a byte order mark, pads short rows and keeps going past a rejected
row as `sqlite3` does, and renames duplicate header names; `batch` runs a script that has its own
`BEGIN` and `COMMIT`; `export <table> --format insert` names the table; status codes name the cause;
and 110 messages and help texts no longer hold a run of spaces where a line was joined.

**2.5.4 is faster than SQLite on 110 of the 116 workloads its benchmark times**, and 499% faster on
the engine plan in a graded run of 11 October 2026 (`docs/performance.md`). 2.5.2 was faster on 74.
The changes, measured by `inillucent-fullgate` against SQLite 3.53.4 on the medium fixture through
the `Connection` API (`tasks/task-2226-performance-hillclimb-8.md` has every figure):

- A statement through the `Connection` asked Windows by file name, three times, whether another
  process had replaced the database or rolled the log. Each question took about 20 us, and a point
  read by rowid was 400% slower than SQLite. On Windows the questions are now skipped while the
  batch oplock on the log segment is unbroken, because neither event can happen without another
  process opening the segment, which breaks it. The same read is now 1,943% faster than SQLite.
- `DELETE` of a range of rowids unlinks the leaves it empties instead of merging each into its
  neighbour: 43 ms to 11 ms for 40,000 rows, level with SQLite.
- `UPDATE` of every row: 18.4 ms to 13.5 ms for 25,000 rows, against SQLite's 14.0 ms. The undo
  image of each leaf's updated rows is one copy of the leaf.
- `INSERT ... SELECT` into an empty table: 47.7 ms to 37.6 ms for 100,000 rows, against SQLite's
  42.6 ms. The rows are collected into a few large buffers instead of an allocation per row and
  per text value.
- A join of many outer rows through an index on one integer key walks the index once for the
  outer rows past the first tenth of the index's size, and gives the rows in the order the probes
  would: a dashboard query over 12,500 outer rows, 102.8 ms to 70.5 ms against SQLite's 78.3 ms.
- A `WHERE` made of integer comparisons is tested a batch of rows at a time.

`inillucent-fullgate --api connection` now compiles a statement the plan marks `prepare: once`
before it starts the clock, as its documentation, the engine arm and SQLite's arm always did. It
used to compile inside the clock, which made a statement run once look slower than it is. Published
`Connection` figures for such workloads taken before this change include a compile SQLite's do not.

Two workloads stay slower than SQLite. `edge.delete.range` in the 48 workload plan reads 0.33x
because the log's fold to the database file (about 23 ms) lands on it every round; the delete alone
is level with SQLite. `prepare.trivial` through the engine API reads 0.56x; through the
`Connection` it is 66% faster.

## 2.3.4 to 2.4.2, 7 and 8 October 2026

The entries in this section were written for the releases from 2.3.4 to 2.4.2 and are not split by
release. 2.3.4 carries the processor share of the test runner and the bug hunt. 2.4.0 carries the
hill climb on common operations. 2.4.1 and 2.4.2 change tests only.

**Measured on 8 October 2026, release 2.4.2 against SQLite 3.53.4:** the engine plan is 505% faster
(484% for 2.3.0), the 48 common and edge case workloads through the `Connection` API are 276% faster
on the training set and 261% on the held out set with 67% less processor time, and the 25 workloads
called the way programs call them are 74% faster (69% for 2.3.0 in the same rounds). None of the
engine runs was graded, because SQLite ran 4% slower than its idle reference. `docs/performance.md`
has every figure.

**Common operations are 51.5% faster than in 2.3.4, and search much more than that.** Measured by
the gate's 82 workloads through the `Connection` API against 2.3.4, with SQLite timed in the same
rounds, and by a new search benchmark, `inillucent-searchprobe`. All 88 cases together are 61%
faster. `tasks/task-2209-performance-hillclimb-7.md` has every change, its measurement and its test.

- A search after an insert into an `inillucent_search` table is 158 times faster: the connection
  keeps its loaded index across its own writes and commits and adds only the new rows to it. A
  keyword search is 3.1 times faster, a first search after an open 1.7 times, a vector search and a
  hybrid one about 1.5 times, and inserts 1.5 times, because a table in the default exact mode no
  longer builds a full graph it never reads.
- A read after a write keeps the read lock for the next statement, as a read after a read already
  did: a point read by rowid after inserts is 3 to 5 times faster.
- On Windows a process holds an opportunistic lock on its open log segment while no other process
  has the segment open, and then knows the log's length without asking the operating system before
  every statement. An autocommit point read went from 1.8 us to 0.5 us. Another process's open of the
  segment waits until this process has stopped trusting its own count, so its commits are always
  seen. `INILLUCENT_LOG_OPLOCK=0` turns this off; see `docs/sql.md`.
- Aggregates read their arguments and their `GROUP BY` key a batch of rows at a time, and a
  `GROUP BY` on one small integer key finds its group by value: `SELECT grp, count(*), sum(amount)
  ... GROUP BY grp` is 7.8 times faster, `sum(length(label))` over a table 1.5 times.
- `ORDER BY a, b LIMIT n` rejects rows by the first term without reading the rest, 1.75 times faster.
- An insert no longer searches the tree for the largest rowid on every row.
- Known cost: `write.insert.batch` is about 4% slower, from the overlapped I/O the shared log
  segment uses on Windows.

**The test runner and the release scripts use 80% of the machine's processors, and the test build
is optimised.** `inillucent-testrun` confines itself, its cargo builds and every test process to
80% of the logical processors, rounded down, fastest first: 19 of 24 on the development machine. It
runs that many test binaries at once and sets `CARGO_BUILD_JOBS` to the same count. `--cpu
<percent>` or `INILLUCENT_CPU_PERCENT` changes the share and 100 removes it; CI sets 100.
`ship.ps1`, `release-all.ps1` and `nightly.ps1` do the same, and `pwsh tools/capped.ps1 <command>`
runs any command under the same limit. The limit is the processor affinity mask, which every child
inherits. A Windows job object was tried first and does not hold here, because the Store `pwsh`
lets its children leave every job. The dev and test profile now builds at `opt-level = 1`, which
pays for the processors the share gives back: the change cadence's tests took 503 s on 19
processors against 493 s on all 24 before. A cold build takes about a minute longer, and a rebuild
after an edit is no slower. `tasks/task-2205-build-and-test-cpu-tdd.md` has the
measurements.

**A bug hunt through other engines' bug reports and SQLite's own tests, and what it found.** About
1,200 cases were written from Turso issues, SQLite release notes and SQLite forum threads, and
10,657 more were converted from SQLite's TCL test suite. Each case runs through `inillucent-shell`
and the pinned `sqlite3` and the output is compared byte for byte. The cases that found a defect are
in `compat/corpus/usage/bug-hunt-*.sql`; the rest are a new nightly suite,
`nightly::research_corpus`, over `compat/corpus/research/`. `tasks/task-2201-bug-hunt-tdd.md` has
every defect, its cause and its fix.

Two fixes change what an index holds. **Run `REINDEX` on a file written before this release** if
it has a partial index, or an index on an expression with a `COLLATE` other than `BINARY`:

- A partial index held the rows whose predicate is NULL, so `WHERE b = 'x' AND a > 5` could return
  rows where `a` is NULL.
- An index on an expression with `COLLATE NOCASE` compared its keys in `BINARY` order, so a unique
  index accepted 'arth' beside 'ARTH' and a search through it found only the exact case.
- `RTRIM` compared the shared bytes before it dropped trailing spaces, so a string ending in spaces
  sorted after one ending in a control character. Only an `RTRIM` index holding such values needs
  `REINDEX`.

Wrong answers fixed:

- `DROP TABLE t` also deleted a trigger named `t` that belonged to another table.
- A column declared `b GENERATED ALWAYS AS (...)` took `GENERATED` as its type and NUMERIC affinity,
  so a stored `556.0` came back as `556`.
- `x IN ((SELECT ...))` with the subquery in extra parentheses tested only its first row.
- A nested `WITH` inside a common table expression's body could capture the outer names.
- A filter was pushed into the arms of a `UNION`, `INTERSECT` or `EXCEPT` whose columns compare
  under `NOCASE`, which changed which rows the compound kept.
- `substr(x, -2000000000)`, a `->>` label with a JSON5 escape, `printf` with an unknown
  conversion, `printf('%p')` in upper case, and the column names of `AS ''` now answer as SQLite
  does.
- On a `WITHOUT ROWID` table whose primary key has `COLLATE NOCASE` or `RTRIM`, `UPDATE` and
  `DELETE` changed the wrong row or no row, and `INSERT OR IGNORE` and upserts overwrote the row
  already there.
- `<`, `<=`, `>` and `>=` bound as loosely as `=`, so `2 = 1 < 3` was 1.
- A subquery two levels deep that read both its parent and the outermost query answered the first
  outer row's value for every row.
- `FROM j, json_each(j.doc) e JOIN t ON t.id = e.value` returned no rows.
- A table function on the right of a `RIGHT` or `FULL JOIN` returned nothing.
- On an FTS5 table, `SELECT * FROM t('query')` and `WHERE t = 'query'` returned no rows, the `delete`
  command failed, and `rank` ignored the weights set with `INSERT INTO t(t, rank)`.
- Window frames: `RANGE` with NULLs first, a `RANGE` offset of 0.5, `GROUPS` frames and
  `dense_rank()` gave wrong values in some partitions.
- A window function in the first arm of a compound derived table dropped every other arm.
- JSON: `json_group_array` over a derived table or over `json_each` quoted objects it should have
  nested, and `json_extract` with a NULL among its paths did not return NULL.
- `INSERT OR REPLACE` on a table whose foreign key cascades to itself deleted the new row too, and a
  `REPLACE` constraint replaced a row that a constraint with the default `ABORT` refused.
- A table whose `VIRTUAL` generated column comes before other columns decoded the wrong column in
  some `WHERE` clauses, `UPDATE`s and `DELETE`s.
- `last_insert_rowid()` inside a trigger, `sqlite_sequence` after triggers that insert into the same
  table, `LIKE ... ESCAPE '%'`, a skip scan with `NULLS LAST`, an `ON` term after a `RIGHT JOIN`,
  the affinity of a `USING` column of a `FULL JOIN`, and the collation and affinity of a compound
  derived table's columns now answer as SQLite does.

Crashes and hangs fixed: a recursive trigger under `recursive_triggers` overflowed the stack and
stopped the process; it now stops at the trigger depth limit with an error. A recursive common table
expression whose step aggregates, or has a different number of columns, ran forever; both are
refused as SQLite refuses them.

SQL that was refused and now runs: a table function followed by a derived table; `json_group_array`,
`json_group_object`, `median` and `percentile` over a window; a column constraint that is only
`DEFERRABLE INITIALLY DEFERRED`; table constraints with no comma between them; a string as a key
column name, as in `PRIMARY KEY('a')`; join words in any order, as in `OUTER LEFT NATURAL JOIN`; and a `USING` column of a parenthesised
join named by an outer `USING` or by its bare name, which was refused as ambiguous.
`contentless_delete=1` on an FTS5 table, which was accepted and ignored, is now refused with exit
code 3.

Faster: a running `sum() OVER (ORDER BY ...)` over 100,000 rows took more than 60 seconds and is
now linear; `json_each` over a 20,000 element array went from 2.0 s to 0.011 s; and joining
`json_each(j.doc)` to rows with large documents went from 2.1 s to 0.02 s at 20,000 elements. A
filter on the grouping column of an aggregate view now reaches the view's index.

## 1.0.31 to 2.3.3, 25 September to 7 October 2026

The entries in this section were written for the releases from 1.0.31 to 2.3.3 and are not split by
release. The changelog in each release's tag is the one that release was cut with.

**2.3.3 fixes a race that could leave a process with no thread to end its read leases.** The thread
that lets an idle lease go was started from inside the call that records it, and a thread that ran
before that call finished found nothing recorded and exited. A process where that happened kept
SHARED after a read until the connection's next statement or its close, so a writer in another
process waited for its busy timeout and was then refused. It affects 2.3.0, 2.3.1 and 2.3.2, and
depends on thread timing, so most processes were not affected. The thread is now started after the
call returns. It was found by the public tests of 2.3.2, where two lease tests and a busy timeout
test failed on Linux.

**2.3.2 makes the crash campaigns give the same report on every run.** 2.3.0's read lease keeps
SHARED for up to 1 ms after a statement that only read. Whether it does depends on the clock, and a
thread lets an idle lease go at a moment the clock chooses. The crash campaigns number every call
the simulated file system receives and cut the power at each one, so with the lease the same seed
made 41, 42 or 43 calls, and the public tests of 2.3.1 failed because the campaigns rewrote their
checked in reports. A file now says whether it may be leased (`VfsFile::may_lease`, true unless a
file system says otherwise), and the simulated file system says no. The campaigns' reports are
again the ones measured before the lease, and every cut point still recovers to a state the
campaign accepts. Files on disk lease as in 2.3.0.

**2.3.1 changes no behaviour of 2.3.0.** The public tests of 2.3.0 failed on one line of the
benchmark program `inillucent-fullgate` that was not in `rustfmt`'s layout. 2.3.1 has that line
fixed, and two tests that failed on timing are fixed:

- `the_recorded_stages_nest_the_way_the_calls_do` failed in 10 of 20 runs. The check for room in a
  leaf has run inside the key search since 2.2.0, so its time is part of the search's time, and the
  test and the benchmark's write breakdown added it a second time.
- `a_lease_holds_the_file_until_it_is_idle` opened its second file handle after the 1 ms read lease
  started, so on a busy machine the lease had already ended.

**64% faster than SQLite called the way most programs call it.** Measured on 25 workloads (one
`inillucent` process per command, a SQL script piped into `inillucent-shell`, the Python driver and
the npm package) against the same use of SQLite 3.53.4, the build after 2.1.5's changes was 51%
slower and 2.2.0 is 46% faster. After the changes below the 25 together are 64% faster, where 2.2.0
measured 50% faster in the same runs on 6 October 2026: the Python driver 136% faster, the npm
package 207% faster, scripts piped into the shell 46% faster and the command line 3% faster. Six of
the 25 are 200% faster or more. Four command line calls are within 1% of SQLite either way, because
starting a program costs both engines the same. `docs/performance.md` has every workload. The
changes:

- The C library is a Node addon, and the npm package runs `query`, `exec` and `batch` in the Node
  process. `query()` keeps a file open for the next read of the same file and closes it one second
  after the last.
- The Python driver gets results as Python objects and sends `execute_many`'s rows as Python
  objects, through four new provisional C calls, `inillucent_py_init_params`,
  `inillucent_py_params`, `inillucent_stmt_execute_params` and `inillucent_params_free`. ABI 1.3.0.
- A database is opened from the handle that created it. On Windows the second open waited for the
  virus scanner, about 6 ms of every program that created a database.
- An `INSERT` of many rows of literals, a prepared `INSERT` run many times, a run of single row
  inserts in the shell and `.import` insert their rows as one statement, with an exact fallback to
  one row at a time when a row fails.
- An open reads the file's first pages once, opens the log segment once and reads the schema at
  the first statement. A new file is written with one sync, and a fold under a rollback journal
  syncs the data file once.
- An index entry for a new row searches only the rows added since its leaf was packed, and the leaf
  hint covers the leaf's whole key range.
- The allocators keep blocks under 8 bytes and from 4 KiB to 64 KiB, and the Windows programs load
  `bcrypt.dll` on first use.
- The Windows release is built with profile guided optimisation. `packaging/release-all.ps1` builds
  it instrumented, runs `packaging/pgo/train.mjs` against it and builds it again with the counts.
  Against the same commit built without a profile, Python inserts of 10,000 rows were 20% faster
  and 200 grouped aggregates 28% faster. `-NoProfile` builds it the old way.
- A page read into a buffer pool frame used for the first time is read into the frame's reserved
  memory, instead of into 32 KiB of zeros written first.
- An open asks the file system once whether a rollback journal is there. When the newer by name
  query answered that it was not, the older query was asked the same question again.
- An open reads the meta record without taking the shared lock, and reads it again under the lock
  only when the copy it read does not check out. The first statement takes the lock and checks the
  record as it did. On Windows the file's identity is read when something asks for it, not at every
  open. A Python open and close went from 40 us to 29 us.
- Page and log checksums are computed with the processor's instructions where it has them:
  carryless multiply on x86-64 and `CRC32X` on aarch64. They compute the same CRC-32 polynomial, so
  no stored value changes. A 32 KiB page takes 0.64 us instead of 3.93 us.
- `inillucent --db f exec` folds its change into the data file before it reports success, and its
  commit no longer syncs the log on its own: a one row `exec` makes two syncs instead of three. Only
  the command line's `exec` does this; the MCP server and the drivers are unchanged.
- A Python execution is one foreign call: `inillucent_py_stmt_execute` and `inillucent_py_execute`
  read the parameters out of their Python objects, run the statement with the interpreter lock let
  go and return the result as Python objects, and `inillucent_py_init_threads` takes the two
  CPython functions that let the lock go. Three new provisional C calls, ABI 1.4.0. A point query
  from Python went from 17.25 us to 6.25 us a call.
- A statement that only read keeps its shared lock for up to 1 ms with nothing running and 250 us
  in all, so the statement after it takes no lock and reads no meta record. A thread lets an idle
  lease go, and a connection in the same process that needs the file takes it away at once. A
  point query from Python went to 3.3 us a call, against 18 to 22 us for Python's `sqlite3`.
- `inillucent-shell` writes its output in 64 KiB blocks when standard output is not a terminal,
  and writes what it holds before anything goes to standard error and before it waits for input.
  60,000 point queries through the shell went from 340 ms to 170 ms.
- An `ORDER BY` encodes its sort keys into one buffer, and an interior page guesses the child in 64
  bits instead of with a 128 bit division.
- `docs/performance.md` gives the current figures only: the engine against SQLite overall and by
  family, and each way of calling it, in percent. Every earlier run, each hill climb and the
  investigations behind them moved to `docs/performance-history.md`.
- The meta record keeps the log segment's length when a fold leaves nothing after its checkpoint,
  and a first statement that finds the segment that long by name reads no log and opens the segment
  only when it writes. A command after another process wrote the file no longer waits for the virus
  scanner on the segment.
- The command line and the shell carve buffer pool frames and every other block from 4 KiB to
  64 KiB out of page aligned chunks, and carve every smaller block from one shared chunk instead of
  one chunk per size. A cold 100 row query takes about 140 fewer page faults.
- The rollback journal writes its header and all its records in one call when it is sealed, instead
  of two writes per page. A checkpoint writes the 128 byte meta record into each slot instead of the
  slot's whole page.
- Random numbers come from `ProcessPrng` instead of `BCryptGenRandom`, so a write no longer loads
  `bcrypt.dll`. That load was about 0.7 ms of every command line `exec`.
- A transaction's inserts share one `InsertRows` log record, one entry per row, instead of one
  record per row and per index entry. A build older than 2.3.0 cannot replay a log holding one,
  which it meets only after a newer build crashed without closing.

**A third performance hill climb through the `Connection`.** Of the workloads the hillclimb and
contract plans run, 12 are still slower than SQLite 3.53.4, where 16 were on 2.1.3. Against 2.1.3,
the hillclimb plan's train set is 16% faster and its test set 18% faster, the contract plan's train
set 9% faster and its test set 5% faster, and a round of each plan uses 16% and 17% less processor
time. The changes:

- `length()` counts eight ASCII bytes at a time and finds the terminating NUL in the same pass.
  Copying and scanning a text column that calls it is about three times as fast.
- An autocommit statement asks Windows for the log's length with `GetFileSizeEx`. A point select
  outside a transaction went from 6.79 µs to 5.10 µs.
- A merge of two leaves packs both straight from their pages, the delta area is searched from the
  previous key's place, and a bulk `DELETE` reads a deleted row from the copy of its leaf. Deleting
  half of a table is 26% faster.
- A prepared `INSERT` keeps its plan, its declarations and its `VALUES` expressions between
  executions. Refilling a table row by row is 21% faster.
- A bulk `DELETE` or `UPDATE` keeps its keys as slices of one buffer.
- A literal `json_extract` path is parsed when the statement is compiled.

`docs/performance.md` lists the 12 workloads still slower than SQLite and why.

**Two ways a process killed while writing could damage a database that other processes had open.**
Both were found by running eight copies of the process storm with a 64 page pool at the same time,
where about one storm in sixteen failed. Readers reported `page 156 checksum 00000000`, a shared
extent slot the page did not hold, or a page that was not a blob extent, and one storm left a file
that failed `integrity_check` with `page 126 checksum 00000000`.

- A writer holding the file exclusively writes some pages into it before its fold finishes, with
  their old images in `<database>-journal`. When that writer was killed, other processes went on
  reading those pages, because the journal is put back only by a process that can take the RESERVED
  lock and a live writer may hold it. When a process did put the journal back, the file went back
  under the others, and neither the meta record nor the log had moved, so none of them read the file
  again. One of them could then fold without a page the journal had taken back, and move the
  checkpoint past the log records that would have rebuilt it. Putting a journal back now writes the
  meta record with its generation moved on, so every connection rebuilds its cache from the log on
  its next statement.
- An eviction under the exclusive lock wrote a page holding an open transaction's changes into the
  database file. If that writer was killed, other processes could read those rows before the
  journal was put back. Such a page now goes to the connection's own spill file, which no other
  process can read, and reaches the database file at the fold after its transaction commits.

Afterwards 446 of 448 storms passed. The two that failed read a page from before the journal was put
back in a statement that came after it, and the cause of that is not found yet.

**A second performance hill climb through the `Connection`.** On the 48 workloads of
`inillucent-fullgate --plan hillclimb` this release is 69% faster than SQLite 3.53.4, where 2.1.2 was
34% faster in the same day's run, with 22% less peak memory and 21% less processor time. On the
contract plan through the `Connection` its train and test sets are 16% faster than 2.1.2. Of the 82
workloads the two plans run, 17 are still slower than SQLite, where 29 were. The changes:

- A correlated `EXISTS` whose `WHERE` is an equality on an index is answered by probing the index
  for each outer row, and a correlated `IN` over two `NOT NULL` columns is lowered to one `EXISTS`.
  `x IN (SELECT y FROM t WHERE y = x)` went from 900% slower than SQLite to 10% slower.
- A correlated block's plan and chain are kept with the cached statement, and a statement holding
  one is kept as a compiled chain like any other.
- A scan reads only the columns the statement reads, including through a correlated block and on
  the inner side of an index nested loop join.
- A reader keeps a packed copy of a leaf that took writes once it has read it twice, until the page
  changes.
- A `GROUP BY` term in the select list is read from the group's key. It was also kept as a column
  of one of the group's rows, which copied every row.
- A hash `GROUP BY` keeps its keys in one table, and keeps a plain `count(*)` as one number a group.
  With the change above, a `GROUP BY` over 50,000 groups is 241% faster.
  A grouping by the outer term's walk streams through inner and left joins.
- A bulk `DELETE` logs one record per leaf it changes and reads a deleted row only when something
  needs it. A bulk `UPDATE` whose new value outgrows its slot repacks the leaf once.
- A recursive CTE step that reads only its queue is evaluated directly, without building a batch
  for a pass of one row.
- `json_extract` over distinct documents builds only the part of a document its path reads, and a
  JSON call over literals is answered once.
- `LIKE '%text%'` searches for the first byte before comparing.
- CRC-32 over a long piece runs four streams side by side and joins them, the same answer: 12.2 us
  to 3.9 us for a 32 KiB page.
- A window computes its values over its rows and moves them, where it copied every row five times.
- Compiling a statement no longer copies each table's schema into the plan.

`docs/performance.md` lists the 17 workloads still slower than SQLite and why.

**A statement outside a transaction makes one system call fewer.** Under `locking_mode = normal`
each such statement checks whether another process changed the database. The check read the meta
record from both meta pages and now reads it from the second page only. A checkpoint writes the
same record to both pages and now always writes the second page first, under a rollback journal as
it already did under the write ahead log, so a checkpoint that changed either page changed the
second one. On Windows the lock and the check are six system calls a statement where they were
seven. Through the `Connection`, a point select outside a transaction went from 4,866 ns to
3,967 ns, 23% faster, and the hillclimb plan's train and test sets were 7.5% and 8.6% faster.

**A `DELETE` or `UPDATE` of many rows changes each leaf once.** When no trigger, foreign key action,
`RETURNING` or correlated subquery can watch the statement, its rows are taken a leaf at a time: the
leaf is read once, each row still gets its own log record and undo entry, and the leaf is changed
once. An `UPDATE` does this for rows where one column outside the key changes and the new value fits
where the old one lies, and writes every other row as before. Through the `Connection`, deleting
40,000 rows by a rowid range is 35% faster (181% slower than SQLite 3.53.4 before, 107% after),
deleting half of a table with two indexes is 13% faster, and updating every row of a table is 13%
faster. Recovery and rollback read the same records as before. Under `OR FAIL`, `OR IGNORE` or
`OR REPLACE` an `UPDATE` keeps the order the query found its rows in, so it keeps the same rows as
before. Removing rows from a leaf's delta area now zeroes the bytes they leave, so a page recovery
rebuilds is the same as the page the session wrote.

**`INSERT ... SELECT` into an empty table builds the table in one pass.** When the target holds no
row and the query returns at least 1,024 rows, every row is built and checked first, then the table's
tree and each of its indexes are packed the way `CREATE INDEX` packs an index, with no page images
in the log. A copy of 100,000 rows went from 191 ms to 56 ms through the `Connection`, from 352%
slower than SQLite 3.53.4 to 35% slower, and with a plain and a unique index from about 715 ms to about 110 ms,
faster than SQLite's 132 ms. One round of the hillclimb plan used 5.3% less peak memory and 11% less
processor time. A failing statement reports the same error and the same `last_insert_rowid()` as
before, a rollback or a crash leaves the table empty, and a duplicate in a unique index hands the
statement back to the row by row insert. `CREATE TABLE ... AS SELECT` gets the same build.
`docs/relational-architecture.md` lists the shapes that still insert row by row.

**The three issues reported against 2.0.7, investigated.**

- **Damage after SIGTERM with a reader open** (`a reference names slot 5 of a shared page that
  holds 5`) is not reproduced on this release. A new storm case in the shape of the report rewrites
  values of 4 to 20 KB in autocommit statements, lets the readers write, and ends with every
  process killed at the same moment. It passes 12 of 12 rounds here and fails from its first round
  on 2.0.7, where processes are refused at open and one round met a replay error. Leaving out the
  log record of a shared page's image makes the case fail with the report's message word for word,
  which is the class of defect the multi process fixes after 2.0.7 removed.
- **A commit that finishes a segment merge no longer reads the merged segment and its inputs back.**
  It reread the accumulator it had just built and every input, only to learn which row ids each
  held. With the report's script the slowest commits went from 7.5, 7.4 and 6.2 s to 6.3, 6.2 and
  4.8 s on the development machine.
- **The 2,000 row publish commit is the fold the 4 MiB log bar triggers.** It writes the 2,384
  leaves the random rowids touched, and the data file sync is most of it. 2.0.4 did the same fold
  one publish earlier. Nothing is changed; smaller batches spread it, as the report found.

**A leaf split logs what it did instead of three whole pages.** The new `SplitLeaf` log record
carries the rows that moved, the key the parent gained and how many rows the leaf kept, and recovery
rebuilds each of the three pages from that page's own state, so a crash after any one of them
reached the file still recovers. A split record went from 98,384 bytes at a 32 KiB page to 5,148 on
average for 2,000 inserts into a table with two indexes, and that workload's log from 1,553.9 KiB to
734.4 KiB. Over the hillclimb plan through the `Connection`, 20,000 inserts into a table with two
indexes are 11.7% faster, appended inserts 14.9% faster, and growing updates of existing rows 52.9%
faster, with the held out workloads 2.9% faster overall and processor time 3.8% lower. A root split,
a split whose parent is full and a split that moves a value stored outside the page still log the
pages whole. A build of 2.1.2 or earlier refuses a log holding this record, which only arises when a
connection stopped without closing.

**Two wrong answers fixed, found by a new performance plan.**

- **`WHERE g = ? ORDER BY c DESC LIMIT n` over an index on `(g, c)` returned rows from the middle
  of the group**, or fewer than `n` rows, when the group's entries crossed a leaf boundary: the
  backward walk started at the leaf where the group begins. It now starts past the group's last
  entry and applies the upper bound on every leaf.
- **`LIMIT n OFFSET <expression over a parameter>` kept the first execution's offset** when the
  statement was prepared once and bound again, so every page after the first repeated it.

**One more wrong answer fixed, and the last SQLite differences in the usage corpus that were
defects.**

- **A `WHERE` term on the side a `RIGHT` or `FULL` join null extends** became a search on that
  table, and the term was not tested again after the join: `s RIGHT JOIN r ON r.a = s.a WHERE
  s.k = 1` over an empty `s` returned every row of `r`. The term is tested after the join now, and
  a join the `WHERE` keeps from null extending is planned as an inner join, as SQLite plans it.
- **An FTS5 `MATCH` written after a rowid equality** (`WHERE rowid = 1 AND f MATCH 'x'`) returned
  no rows, because the module took the rowid lookup and the match was then tested outside it. The
  module now takes the match wherever it is written, and the rowid is tested against the matches.
- **`EXPLAIN QUERY PLAN` prints SQLite's tree**: `CO-ROUTINE`, `MATERIALIZE`, `COMPOUND QUERY`,
  `MERGE`, `LIST SUBQUERY` and the other nodes, with parent ids. Derived tables, views and CTEs are
  flattened into the query where SQLite flattens them, and a `LEFT JOIN` the `WHERE` makes an inner
  join is planned as one.
- **A derived table in a correlated subquery is run again for each outer row** where SQLite runs it
  as a co-routine, so an `UPDATE` that reads the table it changes sees what SQLite sees.
- **`sinh`, `cosh`, `tanh`, `asin` and `acos` on Windows** return the last digit SQLite's Windows
  shell returns.
- **A sliding window `sum`, `total` or `avg`** stays infinite after an overflow, as in SQLite.
- **`PRAGMA reverse_unordered_selects`** reverses joined rows and the rows of a subquery.
- **Date and time functions** follow SQLite for raw numbers, `'subsec'`, out of range days and the
  `'localtime'` and `'utc'` edge cases.
- **`generate_series`** converts its own constraint values (`stop IN ('3')`) and tests an `IN` list
  on its columns as SQLite does.
- **A `STRICT` table with a generated column** reports a type error before a `NOT NULL` error, in
  SQLite's order.

**Faster for the statements an application sends.** Measured through the `Connection` API against
SQLite 3.53.4 with `inillucent-fullgate --plan hillclimb --api connection`, a plan of 48 workloads
over tables built with `INSERT`, the same tables after updates and deletes, common application
queries and edge cases (see `docs/performance.md`). Released in 2.1.2. Against 2.1.1, over that
plan:

- the 28 workloads the changes were tuned on are 53% faster: 18% slower than SQLite before, 30%
  faster after;
- the 20 held out workloads are 71% faster: 49% slower than SQLite before, 15% faster after;
- one round's peak memory is 18% lower, 100.96 to 82.82 MiB;
- one round's processor time is 55% lower, 3,906 to 1,750 ms, which is now 7% less than SQLite's;
- the contract plan through the `Connection` is 22% faster: 94% faster than SQLite before, 137%
  faster after.

The changes:

- **An insert that lets the engine choose the rowid** read every live row of the last leaf to find
  the largest one. It reads two values now: 19.0 to 2.6 microseconds for a single row insert, and 20,000 inserts
  into a table with two indexes are 246% faster.
- **An `OR` whose every arm can use the rowid or an index** is one search per arm, read by rowid once
  each, where it scanned the table: 100 queries of `WHERE key = ?1 OR id = ?1` over 100,000 rows
  take 0.88 ms where they took 588 ms. SQLite takes 1.38 ms. `EXPLAIN QUERY PLAN` prints `MULTI-INDEX OR`.
- **`IN` and `NOT IN` over eight or more values**, written out or returned by a subquery, use a
  binary search: two queries of `NOT IN (SELECT ...)` over 25,000 rows take 4.44 ms where they
  took 958 ms. SQLite takes 5.01 ms.
- **A query that reads no table** (`SELECT 1`, `SELECT json_extract(?1, '$.a')`) takes no file
  lock under `locking_mode = normal`, as in SQLite. Through a `Connection`, 4,000 `SELECT 1`
  statements take 0.82 ms where they took 23.3 ms, and SQLite takes 1.62 ms.
- **A recursive CTE** compiles its step once instead of once per pass: 211% faster on a
  10,000 pass counter.
- **A `GROUP BY` with many groups** keeps its accumulators in one vector and each accumulator is
  144 bytes: 89% faster on 50,000 groups, and a lower peak memory.
- **`LIKE '%text%'`, `'text%'`, `'%text'` and plain text** compare in place without the general
  matcher: 160% faster on a scan of 100,000 rows.
- **Bulk `DELETE` and `UPDATE`** look first in the leaf the last row used, and a scan of a table
  that took writes fills its columns without a vector per row: deleting half a table is 56%
  faster, an `UPDATE` of every row 69% faster, and a counter upsert 145% faster.
- **`INSERT ... SELECT` no longer copies the query's rows**, which lowered that statement's rise in
  peak memory from 65 to 46 MiB on 100,000 rows and made it 23% faster.
- **`json_extract` over a column of distinct documents** stops keeping each document after a few
  misses in a row, 9% faster.

**A usage corpus of 1,719 application scripts, and the defects it found, fixed.** The new suite
`differential::usage_corpus` runs the scripts in `compat/corpus/usage` through `inillucent-shell` and
through the pinned `sqlite3` 3.53.4 shell and compares the output byte for byte, including column
names, storage classes and error text. The scripts are the statements applications send: the pragmas
a driver runs on connect, the catalog queries an ORM runs to read a schema, a migration's table
rebuild, ordinary create, read, update and delete code, and the error messages those tools parse.
`compat/corpus/usage/known.toml` lists the cases that still differ, each as a `defect` or a
`deviation`, and the suite fails on a case that differs without an entry and on an entry whose case
now matches. `INILLUCENT_USAGE_REPORT=<file>` writes every difference to a JSON file.

The shell:

- **With `.headers on`, a statement that returns no rows prints nothing.** It printed an empty line.
- **`.mode insert` with headers on names the columns**, as in `INSERT INTO tab(a,b) VALUES(...)`, and
  quotes a name only where SQLite's shell does.
- **`.headers` is a choice that survives `.mode`.** Without one, the `column`, `table`, `box`,
  `markdown` and `html` modes show headers and the other modes do not. With headers off, the drawn
  modes size columns by their values and draw no header.
- **`inillucent export` of an empty result still writes the header line.**
- **`.mode quote` prints text that holds control characters as `unistr('...')`.**
- **Input runs in chunks the way `sqlite3_complete` splits it.** A parse error abandons the rest of
  that input line, and the excerpt and caret lines under an error match SQLite's.
- **`.parameter set` evaluates its value as an expression**, so `NULL` is `NULL`, and
  `.parameter set ?2 20` binds `?2`.

Schema changes:

- **`ALTER TABLE ... RENAME TO` rewrites `REFERENCES` in other tables, table qualifiers in views,
  trigger bodies, and temporary triggers and views.** `RENAME COLUMN` rewrites trigger bodies
  (`new.col`), `UPDATE OF` lists, upsert targets, partial and expression indexes and child
  `REFERENCES t(col)`. Both check every dependent view and trigger first and fail with SQLite's
  `error in view v: ...` messages. A name that starts with `sqlite_` is refused.
- **`PRAGMA legacy_alter_table` can be set and changes `RENAME` as in SQLite.**
- **`ALTER TABLE ADD COLUMN` refuses a default that is not constant, a `CURRENT_TIMESTAMP` default,
  and a `REFERENCES` column with a default that is not `NULL` when the table has rows.** The new
  column is written before the table constraints in the stored SQL.
- **`ALTER TABLE DROP COLUMN` follows SQLite's rules and messages**, and cuts the stored SQL as
  SQLite does.
- **The SQLite 3.53 forms `ALTER COLUMN c SET NOT NULL`, `ALTER COLUMN c DROP NOT NULL`,
  `ADD CONSTRAINT n CHECK (...)` and `DROP CONSTRAINT` run.**
- **`CREATE VIEW` stores the body without resolving it.** An error in the body, including a column
  list of the wrong width, appears when the view is read.
- **`CREATE TABLE` refuses what SQLite refuses at create time**: an unknown collation, a
  `DEFAULT (nosuch)`, a duplicate `WITH` name, a qualified table name in a trigger body, and two
  primary keys. A persistent view cannot name another database.
- **`DROP TABLE` and `DROP INDEX` remove the table's `sqlite_stat1` rows**, and SQLite's own tables
  and constraint indexes cannot be dropped.
- **`PRIMARY KEY(a AUTOINCREMENT)` at table level and quoted type names parse.**

Writes:

- **`UPDATE` and `DELETE` on a view run its `INSTEAD OF UPDATE` and `INSTEAD OF DELETE` triggers**,
  including `UPDATE ... FROM`. `INSERT ... ON CONFLICT` on a view fails with `cannot UPSERT a view`.
  Triggers on views are still there after the file is closed and opened again.
- **`ON CONFLICT` may name a partial unique index or an expression index.** The `WHERE` must match
  the index predicate. The capability rows `on_conflict_partial_index` and
  `on_conflict_expression_index` changed from `no` to `yes`.
- **Upsert `DO UPDATE` runs the `CHECK`, `NOT NULL` and `STRICT` checks and fires the table's
  `UPDATE` triggers.**
- **`REPLACE` and `UPDATE OR REPLACE` run the foreign key actions of every row they remove.** Delete
  triggers fire for those rows only with `recursive_triggers` on.
- **A `BEFORE UPDATE` trigger's change to the same row is kept**, and constraints are checked after
  the `BEFORE` triggers. The rowid of a new row is chosen after the `BEFORE INSERT` triggers, and a
  `BEFORE INSERT` trigger sees `-1` for an unassigned rowid.
- **A trigger body inherits the conflict action of the statement that fired it.**
- **`UPDATE t SET id = id + 1` visits rows in rowid order** and fails with the `UNIQUE` error where
  SQLite does.
- **A column assigned twice in `UPDATE` takes the last value**, and a column listed twice in `INSERT`
  follows SQLite's rule.
- **A foreign key compares with the parent column's collation**, and a row may reference itself.
- **`INSERT ... AS alias` works for upsert**, `last_insert_rowid()` works inside `RETURNING`, and
  the `sqlite_sequence` rows for `AUTOINCREMENT` follow SQLite.

Generated columns:

- **Virtual and stored generated columns follow SQLite**: their result names, the declared affinity
  and collation, `STRICT` checks, `NOT NULL`, `UNIQUE` and `ON CONFLICT`, foreign keys as parent or
  child, real values in `OLD`, `NEW` and `excluded`, and `NULL` for the missing row of an outer join.

Queries:

- **`ORDER BY` is applied when an `IN` list is answered from an index**, and `LIMIT -1 OFFSET n`
  keeps the offset in every query shape.
- **`x IS TRUE` is true for any number that is not zero.**
- **A scalar subquery keeps its column affinity.** A compound subquery column has an affinity only
  when its arms agree, and `WHERE` terms over a compound subquery are pushed into its arms as SQLite
  does.
- **Recursive CTEs accept `ORDER BY`, which orders the queue, and `LIMIT` and `OFFSET`.**
- **A result column alias may be used in `WHERE`.**
- **`(a, b) IN (SELECT ...)` runs.** The capability row `row_value_in_subquery` changed from `no` to
  `yes`, and the example of an unbuilt construct in the docs is now `ATTACH ? AS other`.
- **`SELECT *` on a rowid table walks the table in rowid order** unless a narrower covering index
  exists.
- **View and `CREATE TABLE ... AS SELECT` column names follow SQLite**: an expression such as
  `a + b` is named by its text, and duplicate names get `:1` and `:2` suffixes.
- **A constant false `WHERE` is tested once before any scan**, so `generate_series(1) WHERE 0`
  returns at once. `generate_series` with a `NULL` argument returns no rows, and a negative step
  works.
- **`count()` with no argument is valid.** `sum`, `total` and `avg` of overflowing reals give `Inf`,
  and bare columns next to `min` and `max` follow SQLite's rule.
- **`IN` lists take affinity and collation from the left operand.** `COLLATE` on an `ORDER BY`
  ordinal or alias works, and a compound takes its collation from the leftmost arm that has one.
- **`printf` supports `*` for width and precision**, and an unknown conversion returns `NULL`.
- **Infinity prints as `9.0e+999` in `quote()` and the JSON constructors**, and numeric literals
  accept `_` separators.
- **`PRAGMA reverse_unordered_selects` reverses the outer scan.**

Pragmas and the catalog:

- **A `pragma_*` table valued function can take its argument from an earlier `FROM` term**, as in
  `FROM sqlite_master m, pragma_index_list(m.name)`. This is how EF Core and Rails read a schema.
  `pragma_foreign_key_check` exists, and `PRAGMA foreign_key_check` reports rows whose parent table
  does not exist.
- **`PRAGMA foreign_keys` inside a transaction does nothing**, and `BEGIN IMMEDIATE` fails under
  `query_only`.
- **`mmap_size`, `wal_autocheckpoint`, `journal_size_limit`, `temp_store = FILE`,
  `synchronous = EXTRA`, `threads`, the heap limits, `cache_spill` and the flag pragmas are stored
  and read back as SQLite reports them.** They do not change how inillucent runs: it maps no pages,
  has one thread, and folds the log at checkpoints.
- **`index_list` reports the origin `u`, `pk` or `c`.** `foreign_key_list` numbers its rows and names
  the implicit parent column as SQLite does, `table_list` and `database_list` report schema names,
  `function_list` reports the type `w`, and standard type names are upper case.

Messages and functions:

- **Error messages and error classes match SQLite's text across the corpus.** That includes
  `datatype mismatch`, which printed a Rust debug value, `misuse of aggregate function count()`,
  `table t has 2 columns but 3 values were supplied`, `UNIQUE constraint failed: index 'i'` for an
  expression index, and `no such table: main.x` where SQLite names the schema.
- **Date and time functions follow SQLite's `date.c`**: negative years, the `+YYYY-MM-DD HH:MM:SS`
  modifier, fractional months and `subsec`.
- **JSON functions handle malformed paths and wrong argument counts as `json.c` does.**

Joins and subqueries:

- **`WHERE` terms are pushed into the arms of a compound subquery**, as SQLite does.
- **`RIGHT` and `FULL` joins after an inner join keep unmatched rows**, and parenthesised joins work.
- **Subqueries work in a join's `ON`, in `RETURNING` and in the `SET` and `WHERE` of an upsert.**
- **`INSERT ... VALUES ... UNION ALL VALUES` inserts every row**, and `LEFT JOIN json_each(NULL)`
  keeps the left row.
- **Rows produced before a run time error are returned before the error.**
- **`AND`, `OR`, `coalesce`, `ifnull` and `iif` skip the operands SQLite skips**, and an `EXISTS`
  select list is never evaluated.
- **A CTE used twice is evaluated once when it calls a volatile function**, and a subquery that calls
  `random()` is evaluated for every row.
- **A subquery with several columns works as a row value**, and fails with
  `sub-select returns N columns - expected 1` where one value is needed.
- **A view in `main` no longer reads a temporary table that shadows its base table.**
- **`INDEXED BY` a partial index works where SQLite accepts it.**
- **`RETURNING` is evaluated right after each row is written, before `AFTER` triggers.**
- **An aggregate whose arguments read only the outer query belongs to the outer query when it is used
  inside a subquery**, as in `SELECT (SELECT max(t.a)) FROM t`.

Errors and ordering:

- **`ORDER BY` or `LIMIT` before a compound operator is an error with SQLite's wording**, and a
  circular CTE fails with `circular reference: name`.
- **`GROUP BY` takes the direction of an `ORDER BY` with the same number of terms**, which sets the
  order of tied groups.
- **`CREATE TABLE ... AS` stores the query's values without applying the new column's affinity.**
- **`MATCH` on a plain column fails for each row**, an unknown function's error keeps its name as
  written, and `NULLS FIRST` and `NULLS LAST` on an index key are refused as in SQLite.
- **A `WITHOUT ROWID` table with a `DESC` primary key term answers range predicates and `ORDER BY`
  correctly.** They returned no rows before.
- **`PRAGMA page_size = n` prints nothing**, and `PRAGMA cache_size` reads a value outside 32 bits
  as 0.
- **`EXPLAIN QUERY PLAN` prints attached schema names, automatic index lines and `LEFT-JOIN` markers**
  as SQLite does. It still prints a flat list, with no `MATERIALIZE`, `CO-ROUTINE`, `MERGE` or
  `COMPOUND QUERY` blocks.

JSON and dates:

- **JSON5 input accepts Unicode whitespace**, and an unpaired surrogate escape is read as SQLite
  reads it.
- **A blob that is not JSONB is read as JSON text**, and `json_each` and `json_tree` give SQLite's
  `id` values at a path.
- **A date function accepts a blob as the format or a modifier and `subsec` as the time value**, and
  `timediff` works in both directions.

Differences from SQLite that stay, each listed in `known.toml` as a `deviation`: `DELETE ... LIMIT`
and `UPDATE ... LIMIT` are accepted, because the pinned `sqlite3` is built without
`SQLITE_ENABLE_UPDATE_DELETE_LIMIT` and many distribution builds enable it. `page_size` defaults to
32768 and `cache_size` to -131072, and `PRAGMA page_size` before the first write, and
`PRAGMA aux.page_size`, are ignored, because the page size is part of inillucent's own file format.
`page_count`, `freelist_count` and `max_page_count` count the larger pages, `busy_timeout` defaults to
5000, `sqlite_schema.rootpage` numbers differ, and a `WITHOUT ROWID` table with a `DESC` primary key
returns rows in ascending key order when a query has no `ORDER BY`.

**Eleven defects found by new tests that run several real processes against one file, and fixed.**
Four workers and two readers open one file, commit seeded transactions, and are killed at random
moments; a checker rebuilds every acknowledged transaction from its seed and compares the file byte
for byte. On 2.0.7 its first minute found the first four defects below with no kill at all. Each
defect below has a test that fails without its fix.

- **A checkpoint or a backup called on the database handle undid another process's commit.**
  `Database::checkpoint` and `backup_to` folded this process's pages as they stood, without first
  catching up with the log, so rows another process had deleted came back and an extent page could
  be overwritten with a leaf. They now take the lock the way a statement does.
- **Opening a file while another process held a write transaction failed with `busy` at once**,
  whatever busy timeout was set. The open tried to fold the pages it replayed, and the writer's
  lock refused it. The open now leaves that fold to the writer.
- **Opening with a small page cache beside a writer failed with `every frame in the buffer pool is
  pinned`.** The open's replay had no spill file to put pages in. It has one now.
- **`BEGIN` took the write lock, so a read transaction in one process failed with `busy` while any
  other process had a transaction open.** `BEGIN` and `BEGIN DEFERRED` now take no lock, as in
  SQLite, and the first statement inside the transaction takes the lock it needs. `BEGIN IMMEDIATE`
  and `BEGIN EXCLUSIVE` still take the write lock at once. A transaction that reads first and then
  writes is refused with `busy` when another process committed in between, as in SQLite.
- **Making `BEGIN` deferred had been tried before and lost acknowledged inserts.** The cause was the
  transaction manager raising the lock on its own after the statement had checked for other
  processes' commits, so a transaction wrote from stale pages into a log segment the next recovery
  started after. It no longer raises the lock. Two writer processes running 60 inserts each lost up
  to 12 of 120; they lose none in 8 runs now.
- **An open kept its lock after it finished**, so the first statement of the first transaction
  trusted the open's replay, and a commit could be written over another process's committed
  records in the log. Every later recovery stopped at those bytes, losing acknowledged transactions
  and leaving indexes that disagreed with their tables. An open now releases the lock when it is
  done, and writes the file itself only when the log has not moved since its replay.
- **A transaction could reuse a number another process had used**, which made the records of a
  killed process's unfinished transaction look committed: readers saw part of a transaction that
  never committed. A transaction that has written nothing is renumbered when its first statement
  catches up with the log.
- **A full disk made a connection refuse every statement until it was closed.** The log stays
  refused for the statement that met the failure, and the next statement rebuilds it from the
  files, so the same connection writes again once space is free.
- **A file the process may not write could not be opened, even to read.** It now opens read only:
  reads work and a write fails with the status `readonly`. A connection opened read only also
  refuses a write itself now, where it used to report one row changed and keep it only in memory.
- **`inillucent batch` and `inillucent analyze` reported `busy` as `syntax`**, and the driver
  reported out of memory as `syntax`. They report `busy` and `too_big`.
- A commit of a transaction that wrote nothing no longer appends a commit record to the shared log
  without the write lock.

New suites: `durability::process_storm` (the storms above, with a 64 page pool, the search table
and an encrypted file), `durability::process_interleavings` (one test per defect above, each the
smallest sequence that shows it), `durability::file_damage` (a copy taken during a write, a removed
or foreign log segment, and damage at every page), `durability::environment` (a full disk, a read
only file, one file under several spellings of its path, and unusual paths), and
`nightly::storm_nightly`. The program they drive is `inillucent-chaos`.

**Six problems a user of 2.0.4 reported, fixed, and five more found while fixing them.** Each was
reproduced first, with the user's own scripts where there were scripts, and every number below was
measured with the same script before and after.

- **A file could be damaged after a process was stopped, when another process had it open.** A
  `ROLLBACK`, or a statement undone after it failed, puts rows back through the B+trees, so the page
  splits the transaction made stay in place, and the next transaction writes into those pages. No
  commit record followed the undo, so a replay of the log skipped the transaction and its undo and
  did not know those pages existed. The replay that goes wrong is the next open after a crash, or
  another process catching up on the log; both happen when a writer is stopped while a reader keeps
  it from folding. The next open failed with `read 0 of 32768 bytes at` the file's size, or applied
  rows to an older copy of a page (`row 7766 missing from index`), and a fold then wrote that into
  the file. Reproduced in one process with no signal at all: commit, roll back, commit, exit without
  closing, and 2.0.4 cannot open the file. A finished rollback now ends with a commit record, so the
  replay applies the transaction and its undo together. Killing a background job and a search
  service at random moments, in the shape of the user's workload, left a file that would not open in
  5 of 19 rounds on 2.0.4 and in none of 12 rounds now.
- **A connection whose replay of the log failed part way could fold what it had replayed.** It now
  drops every page the failed replay produced, so the file never takes a half applied log.
- **A reader waited for a write transaction larger than about 50 MiB, and then failed with `busy`.**
  A transaction whose changed pages outgrew the writer's page cache wrote them into the database
  file early, which needs the EXCLUSIVE lock, and kept that lock until it committed. Such a page now
  goes to a spill file the writer owns: a temporary file deleted when it is closed or when the
  process ends, encrypted with a key of its own when the database is encrypted. The database file is
  written only by a fold. With the user's script, a reader beside transactions of 10,000 to 60,000
  rows of 3 KB values reads in 0.04 to 0.23 s where it failed after its three second timeout from
  20,000 rows on.
- **Deleting rows from a search table by rowid was slow.** `rowid IN (...)` on a virtual table read
  every row and tested it against the whole list. The list is now offered to the module as `=` and
  the module runs once per value. Deleting 2,000 rowids of 120,000 took 4.94 s and takes 0.12 s.
- **`id IN (...)` with more than 512 values scanned the table**, on any table. The union of seeks
  that answers a list was built for at most 512 values, and a longer list tested every row against
  all of them: 2,000 ids on a table of 120,000 rows took 3.85 s and take 0.066 s. A list of up to
  100,000 values is now sought by key. This is most of the time the user's `INSERT INTO ...
  SELECT ... WHERE c.id IN (...)` took, which went from 4.29 s to 0.114 s on the same shape.
- **A reader's first search after another process wrote the search table was slow.** The reader
  applied each changed row to its cached index one at a time, one graph insert at a time on one
  core. The changes now go in as one batch on every core: 3.26 s became 0.52 s after 2,000 changed
  rows, and 0.94 s became 0.15 s after 500.
- **With default options, some commits to a search table took 30 to 40 seconds.** Three causes.
  Loading one segment read every row of `%_gen`, each a blob of up to 512 KiB, about 1 GB on a table
  of 120,000 rows of 768 numbers; a segment is now read by rowid from a map the table keeps in
  `%_state`. Folding a segment into a merge inserted one document at a time on one core; it is one
  batch on every core now. And one commit could fold twice its `merge_budget`; a second fold now has
  to fit what is left. With the user's script the commits that merge took 13.7, 17.7 and 21.3 s on
  this machine and take 2.1, 2.8 and 3.3 s. The first search in a new process over a table of
  120,000 rows held in many segments took 420.6 s and takes 24.2 s.
- **`drop-old-generations` made a search table unreadable.** A merge that takes more than one
  commit leaves a segment stored as a chain of links, and the command kept only the last link: every
  later query failed with `segment N is unreadable`. It keeps every link of every live segment now.
  `rebuild` repairs a table an earlier version damaged this way.
- **On Windows, a file larger than 1 GiB that two processes had open failed reads with `disk I/O
  error`.** The locking protocol locks bytes at 1 GiB, as SQLite does, and Windows stops every other
  handle from reading or writing locked bytes. SQLite never puts data in that page. inillucent did;
  the free map now never hands that page out. A file an older release wrote keeps what it already
  stores there.
- **`inillucent setup-embeddings model --from <folder>`**, and the same for `reranker`, installs
  from a folder already on the machine, for a network that cannot reach Hugging Face. Each file is
  found by its installed name or by its path in the repository, such as `onnx/model.onnx`, and is
  checked against the size and SHA-256 this release pins before anything is copied. One file missing
  or different and nothing is installed.

The new durability suite `large_transactions` runs a reader beside a transaction larger than the
page cache, and kills a writer after a rollback and a commit. Both fail on 2.0.4.

**The GitHub tests ran again, and a release now waits for them.** From 2026-09-24 the tests
workflow was not valid YAML, so GitHub ran no job on either repository, and 1.0.30 to 2.0.4 were
released without a CI result. The workflow parses again, and what the week without CI let through is
fixed:

- **`x IN (SELECT ...)` against a REAL column matched as SQLite does.** SQLite tests membership in
  an index that stores an integer as a real, so `9223372036854775806 IN (SELECT a FROM t)` is true
  when the REAL column `a` holds 9223372036854775807. inillucent compared the integer exactly and
  answered false. The correlated form had the same difference.
- **A compound `IN` took its rules from the wrong arm.** `'7' IN (SELECT r FROM t UNION ALL SELECT
  'x')` used the REAL affinity of the first arm. SQLite uses the last arm, and so does inillucent
  now, for the collation as well.
- **`PRAGMA data_store_directory` on Linux and macOS answers no column**, as SQLite does there. The
  pragma exists only in SQLite's Windows build.
- **`LIKE`, `GLOB` and `quote()` end text at its first zero byte**, as SQLite does, which reads
  them as C strings. `('1' || x'00ff') LIKE '_'` is 1 now.
- **A function takes its collation from the first argument that has one.** `min(CASE ... END, b)`
  with `b` declared `COLLATE NOCASE` compared with BINARY before.
- **`a GLOB '1*'` over an index on a column with no declared type finds an integer 1.** A pattern
  becomes an index range only over a column with TEXT affinity, as in SQLite.
- **`LIMIT 0` evaluates nothing.** A WHERE clause that would fail on a row, such as `abs()` of the
  smallest integer, failed the statement before.
- **A connection that was already open removes an empty journal a killed writer left.** On Linux
  the writer can die after it creates `<database>-journal` and before it writes the header, and the
  empty file stayed until the next process opened the database.
- **A release is not finished until GitHub's tests run of it passes.** `ship.ps1`'s new last route,
  `ci`, starts the tests workflow on the public mirror once the release is there and waits for it.
  `packaging/ci-status.ps1` runs that check on its own.
- **CI runs only on the public mirror, at night.** Both workflows run at 03:00 UTC and by hand, in
  Black-Rainbow-Labs/Inillucent only, and split the suite across jobs with the new
  `inillucent-testrun --shard <k>/<n>`: four on Windows and three on Linux for the tests, four for
  the nightly.

**Nine problems a user of 2.0.3 on macOS reported, fixed.**

- **`$1` and `$2` bind by their number.** `SET a = $2 WHERE id = $1` used to bind the first value to
  `$2`, because `$N` was numbered by the order it appeared, which is SQLite's rule for a name. It
  matched no row and reported no error. `$N` now binds the Nth value, as `?N` does and as PostgreSQL
  does. The driver conformance suite has a case for it, so every language binding checks it.
- **A facet filter with `=` dropped rows after many small commits.** Merging a search table's
  segments rebuilt each row without its facet values, so `src = 'slack'` missed the merged rows
  while `src IN ('slack')` found them. Merges now keep the values, and a table written by an earlier
  release has the missing values read back from its rows when a segment loads, without a `compact`.
- **A process that used `embed()` crashed as it exited.** On macOS it aborted with exit code 134
  under the `idle` and `resident` profiles; on Linux it crashed under `on-demand`. Both came from
  ONNX Runtime being torn down in the wrong order. A loaded model is now dropped before ONNX
  Runtime's own exit code runs.
- **`embed()` failed from the command line on macOS.** The programs are signed with the
  `com.apple.security.cs.disable-library-validation` entitlement, so they can load ONNX Runtime,
  and the release refuses a program without it. A runtime that will not load is now an error that
  names the file, not a panic.
- **`inillucent setup-embeddings` aborted on macOS before downloading anything.** It loaded the
  system's private OpenSSL, which macOS refuses. Downloads on macOS now go through `/usr/bin/curl`,
  and the digest of every file is still checked before it is installed.
- **An open can wait as long as the caller says.** `INILLUCENT_BUSY_TIMEOUT` in milliseconds,
  `OpenOptions::busy_timeout` in Rust, `inillucent_open_with_timeout` in C (ABI 1.2.0) and
  `busy_timeout_ms` in Python set how long an open waits for a file another process is writing.
  The open used to fail after five seconds with nothing to set.
- **A reader no longer waits for a write transaction in another process.** A write holds the
  RESERVED lock, which readers share, and a reader reads the last committed state. The writer takes
  the EXCLUSIVE lock only to write the database file. A reader waited up to 15.6 seconds before.
  `PRAGMA busy_timeout` and the other settings of a connection no longer take the write lock.
- **inillucent.com/install.md named 1.0.29.** The release now rewrites it, and refuses to finish
  when the live page names another version.
- **The client libraries' tests asserted version 1.0.** They check the format now, and the
  TypeScript client, published to npm as `inillucent-client`, finds the library where the engine's
  installers put it.

**Three fixes for one file shared by two processes.** A 3.5 GB database was damaged twice in one
day while one process wrote large batches and another had the file open. One copy had four pages
of zeros near its end. The other had a table whose leaf chain reached three leaves its interior
levels did not.

- **A second process could undo a writer's committed pages.** A statement whose dirty pages outgrow
  the buffer pool writes some of them to the file early, and saves their old images in
  `<database>-journal` first. The journal stayed on the disk after the statement committed and the
  lock was released. A process that opened the file in that window took it for a journal left by a
  crash and wrote the old images back. The writer did not notice and kept building on the old
  pages. A test with a 64 frame pool lost 505 of 4,800 committed updates, and in another run the
  file could no longer be opened. A connection now folds before it releases the lock whenever its
  journal holds old images.
- **A reader could not catch up on a log larger than its pool.** Every statement failed with
  `writing it would put the data file ahead of the log` until the writer folded. The replay now
  writes the pages it has to evict. Before it writes the file it raises its lock to exclusive, so a
  connection holding the shared lock never writes the file, the journal or the log.
- **A connection that was already open ignored a journal left by a process that died.** It replayed
  the log over the file as it stood, while an open puts the old pages back first. It now puts them
  back first too.

The new durability suite `process_journal_handoff` runs three shells on one file and fails on 2.0.2
in all three ways. A file damaged by an earlier release is not repaired by upgrading.

**Two fixes found by keeping a mailbox's search table current.**

- **A facet compared with an integer outside a search matched nothing.** A `FACET` column stores
  its value as text. Inside a search `email_id = 3` matched, but in a plain `SELECT`, `UPDATE` or
  `DELETE` the engine compared the stored `'3'` with the integer 3 and matched no row, so
  `DELETE FROM email_search WHERE email_id = 3` reported `0 rows changed` and left the chunks
  searchable. A facet column now has text affinity, and the engine applies a comparison's affinity
  when it tests a constraint a virtual table did not apply itself, as SQLite does. A virtual table
  column with no declared type compares as before.
- **A write that changed no rows left its transaction in the log for good.** `DELETE FROM t WHERE
  x = 5` with no such row committed a transaction that the connection did not fold into the file
  when it closed, so every later open printed `replayed the log: 1 committed transactions`. A
  connection now folds on close whenever it wrote to the log.

The docs now show how a program keeps an `inillucent_search` table current: embed each document in
the statement that stores it, delete and insert a changed document's chunks, and use `inillucent
embed` for the first import. See [Keep the search table current](docs/rag-explained.md#keep-the-search-table-current).

**Retrieval for a language model, out of the box.** A retrieval study on a mailbox of 67,369 emails
found which techniques put the right text in front of a language model. This release turns the
winning setup into features. See [Retrieval for RAG, explained from the start](docs/rag-explained.md).

- **A reranker.** `inillucent setup-embeddings reranker` installs `gte-reranker-modernbert-base`, a
  cross encoder of about 600 MB, from a pinned Hugging Face commit with a pinned SHA-256 for every
  file. `rerank(question, passage)` returns a score from 0 to 1. A search table reranks its own
  results when a query names `question`, and `rerank_depth` says how many rows the reranker scores
  (default 60). `inillucent search --rerank` does the same from the command line. `setup-embeddings
  all` does not install the reranker.
- **A `fusion` option on `inillucent_search`.** `fusion = 'rrf'` combines the keyword list and the
  vector list with reciprocal rank fusion. `'adaptive'` is the default and is unchanged, and
  `'weighted'` is what `vector_weight` alone has always meant. An RRF score is at most 2/61.
- **`inillucent embed`.** Fills a vector column for every row whose vector is `NULL`, on the processor
  or on a graphics card, in transactions of `--commit-every` rows, so a stopped run continues where it
  ended. It reports the rows embedded, the rows skipped and the rows cut at the token limit.
- **`chunk_text(text, size, overlap, heading)`.** A table function that cuts a document into
  windows, ending each at a paragraph break, a sentence end or a space, with the heading written at
  the start of every chunk.
- **`INILLUCENT_EMBED_THREADS` and `INILLUCENT_EMBED_DEVICE`**, and `setup-embeddings --threads` and
  `--device`, for `embed()`, `rerank()` and reranked searches. The defaults are unchanged. A device of
  `cuda` that will not start is an error that names `inillucent setup-embeddings runtime --gpu`.
- **`embed_tokens(text)`** counts the tokens the embedding model sees before its limit is applied.
- The test runner passes a row's `inillucent-cli/...` features to the build of the programs.

Two things an older release does differently. A reader from before this change ignores the
`fusion` and `rerank_depth` keys of a table, so a table declared with `fusion = 'rrf'` searches with
the adaptive weight there. It refuses a query that names `question` with `no such column`, because
the hidden column `question` is new. The hidden column `rank` of an `inillucent_search` table moved
from the fifth position to the sixth, behind `question`.

**Encryption at rest.** A database opened with a key is encrypted with XChaCha20-Poly1305: the
database file, its log segments, its rollback journal and its sort and spill files. A byte changed
without the key is found on the next read. The key is a passphrase, stretched with
PBKDF2-HMAC-SHA256 at 600,000 iterations, or a raw 32 byte key written `x'<64 hex digits>'`. The
command line, the shell and the MCP server take it from `--key-file` or `INILLUCENT_KEY`, never as a
word on the command line. The Rust driver has `OpenOptions::key`, the C library has
`inillucent_open_with_key`, and the npm, Go, PHP and Python packages have a `key` option. New
commands `inillucent encrypt`, `inillucent decrypt` and `inillucent rekey` write an encrypted copy,
write a plaintext copy and change the key. `PRAGMA encryption`, `PRAGMA rekey` and `ATTACH ... KEY`
work, with SQLCipher's rules. A wrong key, a missing key and a key for a plaintext file all fail
with the status `corrupt`. An encrypted file is 1.6% larger at the default page size, and opening
one with a passphrase costs about 200 ms. The cryptography is written in this repository and checked
against the published test vectors. The C ABI version is 1.1.0. See
[Encryption at rest](docs/encryption.md).

**A connection with a full buffer pool keeps working after another process writes the file.**
When another process writes, a connection throws its cache away and replays the log before its
next statement. Every frame it let go was left off the free list, so a connection whose pool had
filled up had nothing to read into afterwards, and every statement failed with `every frame in the
buffer pool is pinned` until the process restarted. A server holding one connection over a file
larger than its pool is always in that state. An insert into a table whose rowid is generated,
after the table's newest rows were deleted, took rowid 1 when the rightmost leaf held no live row
and failed with `UNIQUE constraint failed: <table>.rowid`; it now takes the largest rowid left plus
one. `integrity-check` lists every page the free map calls allocated and no tree reaches, one
`Page N: never used` line each up to a hundred, where it stopped at the first. It now names the table or index a
tree check failed on and the leaf pages involved, and checks the trees in the same order every
time.

**The statement matrix's first run found 67 ways inillucent answered differently from SQLite
3.53.4, and 66 of them are fixed.** Fixing them and running the matrix's random layer found seven
more, and six of those are fixed. The matrix runs every case against the pinned SQLite and
compares rows, result codes and counters. What changed, by what a caller sees:

- **Result codes.** A refused `BEGIN`, `COMMIT` or `ROLLBACK`, an `ATTACH` past ten, an `ADD COLUMN
  NOT NULL` with no default, an `ESCAPE` that is not one character and a write to `sqlite_schema`
  answer code 1, where they answered 21. A unique index built over duplicates answers 19 and 2067. A
  `LIMIT` of 2.7 or NULL answers 20, `datatype mismatch`. `ON DELETE RESTRICT` reports 1811, and a
  `UNIQUE` index over a `WITHOUT ROWID` key reports 2067.
- **Counters.** `changes()`, `total_changes()` and `last_insert_rowid()` belong to each
  connection, so another connection's statement no longer moves them. `CREATE TABLE ... AS SELECT`
  moves none of them. A row that `OR IGNORE`, a `CHECK` or `RAISE(IGNORE)` skips gives its rowid
  back, so the rows are stored as 1, 2, 3 where they were 1, 3, 6. An immediate foreign key is
  checked when the statement ends, so one `INSERT` can write a child before its parent.
- **SQL that was refused as not built.** `LIMIT` and `OFFSET` take any expression that reads no
  row. `UPDATE ... SET (a, b) = (...)` and `= (SELECT ...)`, and row values with `IS`, `BETWEEN`
  and a `CASE` operand, all run. A full text `MATCH` under an `OR`, and a `MATCH` written on one
  FTS5 column, run. An `IN` list on a joined table, a correlated subquery over a nested subquery,
  an `UPDATE` of a virtual table computed from the row, and a correlated `EXISTS` in a join's `ON`
  clause all run. `CREATE TABLE ... AS WITH ...`,
  `CREATE INDEX` on a temporary table, `CREATE TEMP TABLE temp.t` and `ANALYZE` of an attached
  schema run. Every pragma that returns a value has its `pragma_<name>` table function.
- **Wrong answers.** A `RIGHT` or `FULL JOIN` put the right table's values in the left table's
  columns; it no longer does. `UNION`, `EXCEPT` and `INTERSECT` return their rows in key order,
  and when two rows are equal but not identical, such as `0` and `0.0`, they keep the row SQLite
  keeps. `sum()` over text holding integers is an integer, the remainder of a
  real is a real, a `STRICT` table's `ANY` column keeps text as text, and negative zero, `unicode()`,
  `substr()`, `replace()`, a unary minus on text and a division by text answer what SQLite answers.
  An `OR` conflict clause no longer applies to a `STRICT` column's type check. A `DROP COLUMN` a
  view uses is refused, `PRAGMA auto_vacuum` survives a reopen, and VACUUM keeps a
  table with a stored generated column.
- **The Rust driver can cancel a statement from another thread.** `Database::cancel_handle()`
  returns a `CancelHandle` that is `Send` and `Sync`, and `inillucent_cancel` in the C library now
  sets the flag and touches nothing else.

Two are left. A table whose columns do not fit one page, such as 2,000 columns at a page of 4,096
bytes, is refused with exit code 3 and a message that names the column count and says a larger
page size holds it. And when the query of an `INSERT ... SELECT` fails part way, SQLite has already
written and undone the earlier rows, so `last_insert_rowid()` names the last of them, while
inillucent evaluates the query before it writes any row and leaves `last_insert_rowid()` where it
was. The table ends the same in both.

**A new example, `examples/coffee-shop`: a coffee shop's orders, stock and double entry books, as a
REST API in Rust.** It takes orders with sizes and modifiers, prices them with promotion codes,
loyalty points and sales tax, takes split cash and card payments, and keeps the stock and the books
in one database built on inillucent 1.0.30 from crates.io. Triggers post every sale and refund to
the journal and use up the stock, and a view proves that every journal entry balances. Its README
shows the SQL for each use case with the answer it returned on the seed data, from the ticket
number to the trial balance, and lists eleven ways 1.0.30 answers differently from SQLite, with what
the example does in each case.

**A new example, `examples/todo-mvc`: a todo service with a REST API, in Rust.** It keeps people,
lists, todos with subtasks to any depth, tags and comments in one database built on inillucent
1.0.30 from crates.io, and its README explains the SQL behind each route: foreign keys that cascade,
triggers that write a history, a view, recursive CTEs, window functions, filtered aggregates,
`UPSERT`, JSON functions and FTS5 search. Its README also lists six ways 1.0.30 answers differently
from SQLite, and what the example does in each case.

**`RAISE()` takes any expression as its message.** `SELECT RAISE(ABORT, 'too big: ' || NEW.n)` and
`RAISE(FAIL, printf('huge: %d', NEW.n))` in a trigger body report the computed text, as SQLite
does. Release 1.0.30 refused both `CREATE TRIGGER` statements with a syntax error at the `||`.
NULL is an empty message and a number is its text.

**A `json_group_array` or `json_group_object` result nests inside another JSON function.**
`json_object('day', day, 'items', json_group_array(item))` answered
`{"day":"2026-09-20","items":"[\"Latte\",\"Croissant\"]"}`, the array quoted as a string, where
SQLite answers `{"day":"2026-09-20","items":["Latte","Croissant"]}`. The same holds for
`json_array(...)` around one, and for a scalar subquery whose one column is a JSON value.

**A table valued function over another one's column, and a join on an expression of one.**
`FROM json_each(doc) s, json_each(s.value) r` and a `json_tree` or `generate_series` over an outer
`json_each` failed with "the tree read for FROM term 1 does not carry column 8", and `JOIN
ingredient i ON i.id = c.value ->> '$.id'` failed with "a seek key or range bound reads a column".
Both now answer as SQLite does. The same planner fix applies to a registered function's call and to
an FTS5 auxiliary function in a join condition.

**A `WHERE` on a view or derived table filters inside it.** `SELECT * FROM order_summary WHERE id
= 57` built every row of the view, correlated subqueries included, before it applied the `WHERE`,
so its cost grew with the table: 2.50 ms against 0.048 ms for the same query written without the
view, on the coffee shop example's 270 orders. A condition that reads only the view's columns is
now copied into the view's own query, which can then search by key. In a debug build, 30 runs of
that lookup over 2,000 orders went from 4,581 ms to 88 ms, the same as the query written out. The
copy is not made where it could change the answer: the right side of a `LEFT JOIN`, a view with
`DISTINCT`, `LIMIT`, `GROUP BY`, a window function or a compound, and a condition holding a
subquery or `random()`.

**Two window function queries that were refused now run.** A correlated scalar subquery in the
select list beside a window function, such as a count of each order's lines next to `row_number()
OVER (ORDER BY paid_at)`, was refused with "a correlated subquery used as a value". A windowed
query ordered by an expression, such as `ORDER BY low DESC` over `on_hand <= reorder_level AS low`
or `ORDER BY lower(name)`, was refused with "a windowed query ordered by a computed expression".

**`ORDER BY` a name that is both an alias and a table column sorts by the alias.**
`SELECT item, sum(quantity) AS quantity FROM order_line GROUP BY item ORDER BY quantity DESC`
sorted by `order_line.quantity`, read from whichever row stood for each group, so a list of best
sellers came out in the wrong order with nothing to say so. In a `SELECT`'s `ORDER BY`, a bare name
that matches an alias written in the result list now names that result column first, as in SQLite.
A name inside an expression, such as `quantity + 0`, still reads the table column in both engines.

**`UPDATE ... FROM` changes a target row once when several rows of the join match it.** It was
changed once per match, `changes()` counted every match, and `RETURNING` listed the row once per
match. SQLite changes it once, with the values of one match.

**`inillucent describe` lists generated columns.** It read `PRAGMA table_info`, which leaves them
out as SQLite's does, so a table with 18 columns was described as having 16. It now lists every
column, and a new `kind` column says `generated stored`, `generated virtual`, or `hidden` for a
hidden column of a virtual table. The MCP tool `inillucent_describe` answers the same.

**`inillucent-shell` no longer cuts a trigger at the `END` of a `CASE`.** A body written as
`SELECT CASE WHEN NEW.n < 0 THEN RAISE(ABORT, 'negative') END; END;` was sent to the parser after
the first `END;` and refused as incomplete. The shell now ends a trigger only at an `END` that
follows a semicolon, which is SQLite's rule.

**An index on a `VIRTUAL` generated column.** `CREATE INDEX payment_day ON payment (business_day)`
over `business_day TEXT GENERATED ALWAYS AS (date(at)) VIRTUAL` was refused with "an index on a
column the tree does not carry". The index is now kept as an index on the column's expression, so a
query on the column seeks it, every write keeps it current, and a `UNIQUE` one refuses a duplicate
computed value.

**`julianday()` gives SQLite's digits.** `julianday('2026-09-25T17:30:00Z')` answered
`2461309.229166667` where SQLite answers `2461309.2291666665`. The value is now computed in whole
milliseconds, as SQLite keeps it, so a difference of two Julian days multiplied by 24 gives the
same number of hours in both engines.

**The Rust rag example uses what 1.0.30 added.** It depends on `inillucent` alone with
`features = ["embed"]`, fills `chunk_search` from `chunk` with one `INSERT ... SELECT` per document,
embeds each question inside the search SQL, declares `vector_weight = 0.5`, and compacts the search
table after a sync that changed it. The command line example fills its FTS5 table with
`INSERT ... SELECT` in place of a second CSV file.

**`ship.ps1` prepares the release checkout the way the nightly prepares its own.** It copies the
pinned SQLite build, the gate fixtures and `tests/prerequisites.local.toml` from the main checkout,
and sets `INILLUCENT_NETWORK_TESTS`. Without them the 1.0.30 release was refused twice while every
test passed.

**What an unloaded model leaves on a graphics card is measured and documented.** A model dropped
from a CUDA session leaves about 500 MiB on the card until the process exits. That is the CUDA
context. ONNX Runtime releases its memory arena and the weights when the session is dropped, and it
has no call that releases the context. `inillucent-bench embed-residency --memory` reads the card
after each load, embed and drop, and [Embeddings](docs/embeddings.md#what-stays-on-a-graphics-card-after-the-model-is-dropped)
prints the run.

**Two changes for a Rust caller of `inillucent-core`.** `Branches::runs_vector()` and
`Branches::runs_lexical()` are public, so a caller of `Index::search_branches` can report the same
path `hybrid_search_grouped` does. `ModelManifest::read` and `ModelManifest::write` return
`anyhow::Result` in place of `Result<_, String>`, so `.with_context` and `?` work on them. A caller
that matched on the `String` error needs to change.

## 1.0.30 — 2026-09-25

**`embed(TEXT)` works in an `inillucent_search` or FTS5 table's `VALUES` row, and as a search's
query vector.** Release 1.0.29 refused `INSERT INTO chunk_search (..., vector) VALUES (...,
embed('...'))` and `WHERE vector = embed('search_query: ' || ?1)` with the status `unsupported`,
while the same call worked on an ordinary table and in `ORDER BY`.

**`INSERT ... SELECT` into a virtual table runs.** `INSERT INTO docs(body) SELECT body FROM t` fills
an FTS5 or `inillucent_search` table from a query. The query is read in full before the first row is
written. The capability `insert_select_into_virtual_table` is now `yes`, and 17 capabilities are
`no`.

**`inillucent batch` reports the engine's status.** A failure inside a batch was always `syntax`
with exit code 1. A statement the engine has not built is now `unsupported` with exit code 3, as
under `exec`.

**The `inillucent` and `inillucent-driver` crates have an `embed` feature.** It forwards to
`inillucent-engine`, so a Rust application no longer names the engine crate to get `embed(TEXT)`.

**`inillucent_search` takes a `vector_weight` option.** It fixes the vector list's weight in a search
with both parts, in place of the weight chosen for each query. The default is unchanged. On the
`examples/rag-agent` corpus, a fixed 0.5 raised the mean reciprocal rank from 0.681 to 0.789 and made
`confidence` separate answerable questions from unrelated ones. `docs/vector-search.md` also says
when `confidence` is not reliable, and what the first search in a process costs.

**A change is tested by what it touched, and the rest runs on a merge or at night.** Every tier in
`tests/selection.toml` now has a cadence. `inillucent-testrun --changed` runs a `durability` or
`perf` target only when a crate that changed is in the target's `covers`, and never runs the
`nightly` tier. CI runs every tier but `nightly` on each push, and a pull request runs what its
change can break at that cadence. A new workflow, `nightly.yml`, runs every tier on Linux once a day.
The runner builds only the packages and targets it selected, instead of the whole workspace. A
change to the parser alone now gets a strict verdict in 159 seconds, 165 targets. A one line change
to the command line program gets one in 116 seconds, and links 24 executables where the build step
used to link 283.

**`gates_fail_closed` no longer builds a second workspace.** Its nested runners read the executables
the outer run located from an artifact list, `--artifacts`, and start no cargo. The target took 36
minutes of a 37 minute run, alone at the end. Through the runner it now takes about 30 seconds, beside
the other targets.

**`inillucent-compat`'s 149 integration test files are seven binaries, one per tier.** Each file is a
module, `tests/<tier>/<name>.rs`, and its target is `inillucent-compat::<tier>::<name>`. The runner
still runs each suite in a process of its own. The test names in every suite were compared before and
after the move: 149 suites and 1,189 tests, identical. With debug and test builds keeping line tables
only, a cold test build of the workspace takes 50 seconds instead of 102, an edit to
`inillucent-base` rebuilds in 30 seconds instead of 78, and the target directory after a full test
build is 10.2 GB instead of 41.1 GB.

**A machine can declare the prerequisites it will never have.** The gitignored
`tests/prerequisites.local.toml` lists them. A strict run reports the suites they excuse under their
own heading and does not fail for them.

**A release relies on the nightly.** `packaging/nightly.ps1`, registered as a scheduled task by
`packaging/register-nightly.ps1`, runs every tier, builds all five release targets in parallel, runs
the gates and the scorecard on that build, replaces a rolling `nightly` pre release, commits the
timings, and files a ticket when anything is red. `ship.ps1` reads its verdict for the commit being
released instead of running a suite of its own, and says so in the release notes. The five release
builds now run at once: 257 seconds cold, against 646 seconds one after another. `--strict` passes
on the development machine for the first time, with four suites reported as not evidenced there by
declaration.

**A gate that misses only a known bar does not make the night red.** `inillucent-fullgate` exits 1
on any missed bar, and three bars have been missed on every graded run: `open.prepare`, `schema` and
the peak resident set. `compat/perf/known-misses.txt` lists them, and the nightly is red only when a
gate misses a bar that is not on the list, disagrees with SQLite, puts a family under the floor, or
does not finish. A gate that was not graded because the machine was busy is reported and is not red.
The first nightly also failed to publish, because `gh` was never logged in on the machine; it now
uses the token `git push` already uses, as `ship.ps1` does. And `latest.json` now records a commit
hash: the first night recorded git's `HEAD is now at` message, which no release commit could match.

**A new `CREATE INDEX ... USING inillucent_hnsw` index walks its HNSW graph.** An index used to be
created in exact mode, which compares the query with every stored vector on every query. There was
no setting to change that, so the graph the index built was never used. A new index is now
approximate unless it says `WITH (mode = 'exact')`, which matches pgvector's `USING hnsw`. `mode` is
an accepted index setting. `mode` on a `USING ivfflat` index is refused, because that module would
ignore it. An index created by 1.0.29 or earlier recorded exact mode in its own configuration and
keeps it, so the rows it returns do not change on upgrade. Drop it and create it again to get the new
default. A table declared `USING inillucent_search` directly is still exact unless it says otherwise.

Measured on 200,000 random vectors of 256 numbers, a query through a new index is 361% faster than
through an exact one (0.858 ms against 3.952 ms at the median), and its recall of the top 10 is
0.074. Random vectors are the worst case for a graph. On the 185,078 chunk corpus the same graph has
recall 0.8775 at the default `ef_search` of 64. `docs/vector-search.md` has both measurements and
says how to check recall on your own vectors. That page used to tell readers to write
`WHERE mode = 'approximate'` in a query, which fails with `no such column: mode`.

## 1.0.29 — 2026-09-24

**`DELETE` and `UPDATE` take `ORDER BY`, `LIMIT` and `OFFSET`.** They were refused with
`near "LIMIT": syntax error`, in the words of the pinned SQLite build, which is compiled without
`SQLITE_ENABLE_UPDATE_DELETE_LIMIT`. Apple's SQLite and many application builds have the option, and
`DELETE FROM t WHERE ... LIMIT 1000` in a loop is how a large table is trimmed without one large
transaction. The statement changes exactly the rows a `SELECT` with the same `WHERE`, `ORDER BY`,
`LIMIT` and `OFFSET` would return, which is how SQLite defines it. An `ORDER BY` with no `LIMIT` is
refused with SQLite's message, `ORDER BY without LIMIT on DELETE`. The two cases in the feature probe
that test this clause now answer where the pinned build refuses.

**A bare `REINDEX` runs on a database holding a `WITHOUT ROWID` table.** It failed with
`the index has no catalog row`, and so did `REINDEX` naming the table. A `WITHOUT ROWID` table is
its own primary key tree, so there is no separate index to rebuild. Its secondary indexes are still
rebuilt.

**A scalar subquery can be a value in an insert or update of a virtual table, and in a trigger
body.** `INSERT INTO docs(title, body) VALUES ((SELECT title FROM shelf LIMIT 1), 'x')` into an FTS5
table was refused as "a correlated subquery used as a value", although the same insert into an
ordinary table ran. A statement inside a trigger body was refused the same way, and so was an insert
through a view's `INSTEAD OF` trigger. A trigger body's `WHEN EXISTS (...)` guard and its
`WHERE ... IN (SELECT ...)` also failed when the statement that fired the trigger held a subquery of
its own.

**`inillucent run` reports the same status and exit code as `exec`.** A statement the engine has not
built was reported as `syntax` with exit code 1 when it was part of a `run` script, and as
`unsupported` with exit code 3 under `exec`. Exit code 3 now means the same thing under both.

**`inillucent capabilities` has four more rows**: `update_delete_limit`,
`subquery_value_in_a_virtual_table`, `subquery_in_a_trigger_body`, and `load_extension`, which is
`no` because there is no C extension interface to load a library into.

## 0.1.9 — 2026-09-24

**The macOS `.pkg` opens in Installer.app again.** The 0.1.8 package crashed the macOS Installer
with `abort()` in `_ReadFreeList` as soon as it was opened, because the `Bom` inside it had no free
list after its block table. The `Bom` writer now writes the free list and counts blocks in the
header the way Apple's tools do. It also writes the paths tree as a `Bom` from Apple's tools has
it: one leaf directly under the tree, with entries sorted by parent and name. `install.sh` and
Homebrew were not affected.

## 0.1.8 — 2026-09-24

**The file format is 2, and an index costs a write about 40% of what it did.** A leaf's delta area -
the rows written to it since it was last packed - now opens with a directory kept in key order, so a
lookup in it is a binary search and the area is as large as the page's free space rather than 32
rows. A compaction that finds the new rows fit the page's existing column widths splices them in
rather than packing every row again. On the index count sweep, 5,000 inserts into a 100,000 row
table, the cost of each secondary index went from 5.2 µs a row to 2.0, and at ten indexes the
workload went from 0.43x SQLite to 1.28x. A page's checksum also covers its LSN now, which it did
not.

**A lookup past the last key of a leaf that has been written to costs one comparison in its delta
area**, where it cost a binary search of it. Appending at the end of a table does this twice a row,
and so does a lookup of a rowid past the end, so rows appended since the leaf was packed no longer
slow either down; the gate's `txn.large` went from 2.852 ms to 2.708 pinned to the performance cores,
5.0% faster, and a range
probe into such a leaf now reads only the rows inside its bounds.

**This build reads every earlier file**, written by any release from 0.1.1 on, and a file becomes
format 2 at the first checkpoint after this build writes to it. **No earlier release reads a format
2 file**: 0.1.5 and later refuse it by name as `unsupported`, and 0.1.1 to 0.1.3 report it as
malformed. `docs/relational-architecture.md` section 5a has the details.

**A search table can filter inside the search: `FACET` columns.** A column of an `inillucent_search`
table declared `live FACET` is stored and can be constrained in a search - `WHERE docs MATCH ?1 AND
k = 10 AND live = '1'` - and the constraint is compiled into the filter the scan runs under rather
than applied to what the scan answered. Several narrow rather than widen. A facet's value is not
indexed as text, so it changes no ranking of the prose beside it, and it is an ordinary column
otherwise: it comes back from a `SELECT`, and on a query that is not a search the engine evaluates
it itself.

The difference between filtering inside the search and filtering after it is not small, and it is
why the feature exists. The keyword ranking rescores the best `k * 6` hits by where the query's
terms sit inside them, the rescore only ever lowers a score, and a hit below that window keeps its
full score and competes against rescored ones - so which hits are in the window depends on which
rows the scan admitted. Measured on a 400 row corpus, a constraint applied afterwards shared one hit
of the top ten with the same constraint applied inside. Filtering afterwards also returns fewer rows
than the `LIMIT` asked for.

**A table declaring a facet is stored in format 2** and an older build refuses to open it, by name,
naming the release to install. A table declaring none is stored in format 1 exactly as before, so
nothing already written becomes unreadable.

**`inillucent-migrate` uses it, and its `filter.deleted` check was wrong until it did.** The legacy
engine excludes a tombstoned document's chunks inside the posting scan. The copy had no way to
exclude anything before it ranked, so the migration claimed that joining to `document` and dropping
the deleted rows reproduced the legacy default - which it does not, for the reason above. A migrated
database now carries the flag on the search table's own `live` facet, and the check asks both sides
the same question at the same depth instead of comparing an answer ranked over the live chunks against one ranked over every chunk and
filtered afterwards. A second check goes in beside it, `filter.unreachable`, which asks whether
any chunk of a tombstoned document comes back at all.

**`PRAGMA integrity_check` and `PRAGMA quick_check` account for every page of the file.** They used
to read one tree at a time and each index against its table, and neither of those can see a page two
tables both own: each tree is a well formed tree and neither is an index of the other, so a file
where `SELECT count(*) FROM p` answers with `q`'s rows passed both and was reported `ok`. Two new
answers: `page N is used by table p and also by table q`, and `page N is used by table t but the
free map says it is free`, which is the state the first one grows out of at the next allocation.

The two pragmas stop being one pass under two names. `quick_check` reads every tree and accounts for
every page; `integrity_check` does that and then reads each index against its table. The line is at
the index pass because that is the expensive one, which was counted rather than assumed: over a
table of sixty out-of-line values the whole page walk cost 4 page fetches on top of 133, because it
takes an out-of-line value's pages from the reference in the leaf rather than by reading the value.
The pinned SQLite 3.53.4 draws it in the same place.

**The two page leaks this found are fixed.** A rolled-back `CREATE TABLE` or
`CREATE INDEX` kept its tree's root page, and `DROP TABLE` kept every page the table's out-of-line
values sat on. Both were dead space rather than lost data. Abandoning a transaction now gives back
every tree it built, a commit that drops a table frees the pages its out-of-line values used, and a
`REINDEX` gives back the pages of the index it replaced. A leak is now a state no statement
produces, and `PRAGMA integrity_check` reports one as `Page N: never used`, as SQLite does.
`docs/relational-architecture.md` has the details.

**A commit is one append to the log and one sync of it.** It used to be a
checkpoint: the log folded into the file, and a rollback journal holding the
pre-image of every page the fold was about to overwrite, which is six to eight
`fsync` class calls a statement. The fold is deferred now - until the log passes
four mebibytes, until a caller asks for a checkpoint, or until the connection
closes - and it is made safe without a rollback journal by appending the after
image of every page it is about to write to the log first. Measured on the
gate's own counters, an autocommit `UPDATE`'s hundred statements make **100 log
writes, 100 log syncs, no data file syncs and no folds**, where the same
workload used to make 202 syncs and write 3,252 KiB of log for 50 KiB of rows.

A bulk index build writes each page into the file directly rather than through
a buffer pool frame that then has to be evicted. `count(*)` is one addition a
batch rather than one accumulator call a row. The retrieval index builds on
every core, the two legs of a hybrid search run in parallel, and the distance
kernel dispatches once to an explicit AVX2 and FMA version.

Measured against SQLite 3.53.4, four consecutive 30-round runs either side of
the work on one machine, minutes apart:

| | before | after |
|---|---:|---:|
| weighted over the ten families | 3.55x | **4.53x** |
| 95% lower bound | 3.42x | **4.21x** |
| processor time, ratio to SQLite's | 0.635 | **0.400** |
| peak resident set, ratio to SQLite's | 1.140 | **1.100** |
| an autocommit `UPDATE` of one row | 0.13x | **0.94x** |
| an autocommit `INSERT` | 0.47x | **3.04x** |
| `count(*)` over 100,000 rows | 11.41x | **52.16x** |
| `GROUP BY` over the same | 7.89x | **27.51x** |
| `CREATE INDEX` over 100,000 rows | 0.66x | **1.37x** |
| the retrieval index build, 185,078 chunks | 129.7 s | **16.8 s** |
| vector search p50 | 0.934 ms | **0.8462 ms** |

The retrieval score card's ranking verdicts are unchanged - 15 better, 1
equivalent, 1 inconclusive, 0 worse, every correctness gate passing - which is
the condition the parallel build had to meet, because a parallel build's graph
is not the serial one.

**A statement run outside a transaction no longer reads the meta record twice on its way in.**
Under `locking_mode = normal` a statement takes the file lock, asks whether another process has
folded since this connection last held it, and gives the lock back. Both halves of that question
read both meta slots in full: a buffer one page long allocated and zeroed for each slot, a page read
into each, and a crc32 pass over each before a field could be read. At the 32 KiB default page size
that is four 32 KiB allocations, four 32 KiB reads and four crc32 passes over 32 KiB, per
statement, to compare a record that occupies 116 bytes. The record's own bytes are compared
instead, and the two callers share the one answer they both make under the same SHARED lock, which
a writer cannot hold at the same time. Bytes that differ still go to the full read and its
checksum, which is what decides.

A release from SHARED also unlocks one byte range rather than three. RESERVED is taken only on the
way to RESERVED and `take_shared` gives PENDING back before it returns, so two of the six lock and
unlock calls a statement made were unlocking a range the handle did not hold.

Measured through `Connection` on the medium fixture, `SELECT 1` cost **132,884 nanoseconds outside
a transaction and 1,126 inside one**, and costs **10,095 against 727** now. The two readings were
taken minutes apart on a box with two other agents working, so the ratio going from 118 to 13.9 is
the claim and the nanoseconds are not.

**No published figure moved, which is why this survived.** The scorecard and the performance
contract are measured with `inillucent-fullgate`, which drives the engine's own `plan`, `prepare`
and `pipeline` calls and never opens a connection. Nothing that grades this engine paid the cost or
would have noticed it moving. `inillucent-prepareperf` prints both columns, and
`crates/inillucent/tests/budget.rs` now counts what a statement outside a transaction reads so the
cost cannot come back unnoticed.

**An index a build cannot read is refused by name rather than answered with no rows.** The FTS5
index layout changed in 0.1.2, and 0.1.1 reads a file a later build wrote almost perfectly: the
tables, the `WITHOUT ROWID` entries, a blob stored over a page, the row that exists only in the log,
`SELECT count(*) FROM note_fts` as 5 and `SELECT rowid, title FROM note_fts` as all five rows. The
one thing it gets wrong is `WHERE note_fts MATCH 'segment'`, which comes back as no rows at all -
because it read the new doclist blob as a page number, found no such page, and a term with no
doclist is a term in no documents. That is the worst answer a compatibility break can give: an empty
result set is a legitimate answer to a search, so an application has nothing to tell it apart from
"there are no matching documents".

0.1.1 is published and its answer can never be fixed. What changes is the next one. An FTS5 index
written from this release on carries a layout record - one `%_data` row holding a magic, the layout
number and the release that wrote it - and a reader that meets a layout it has not got refuses with
the status `unsupported`, naming both, on `MATCH`, on any write, and on `fts5vocab`. The record is
stamped at `CREATE VIRTUAL TABLE` and by `rebuild` and `delete-all`, the two places the whole index
is written from scratch, and deliberately not by an ordinary insert: a file 0.1.2 through 0.1.7 wrote
has no record and may hold rows in both layouts at once, so a record stamped on the next write would
claim something the file cannot support. A missing record means "some layout up to and including
this build's" and is read exactly as it was, so no existing database changes behaviour.

An `inillucent_search` table's `%_config` gains a `writer` row beside the format number it already
carried, and its refusal now carries `unsupported` and names that release. The format was also
checked only in `begin`, which is the start of a write transaction, so an ordinary `SELECT` against a
table a later build wrote was answered out of a store whose format had never been checked; the read
path asks now. The database file's own format version already answered this way and is what the two
were made to match.

Two quieter instances of the same defect went with it. A `%_idx` row naming a `%_data` row that is
not there, or holding a third column that is neither a doclist nor a page number, resolved to "no
doclist", and every reader but `integrity-check` read that as "this term is in no documents" - so a
search over an index full of documents answered nothing, with no error anywhere. `term_row` was
worse: it staged the unreadable doclist as an empty one and the flush wrote it back, so a write to
the table destroyed the postings it could not read. Both refuse now.

`docs/relational-architecture.md` §5a states the promise for all three layouts in one table.
`crates/inillucent-compat/tests/format_refusal.rs` manufactures a record from a build that does not
exist and checks each refusal, including the command line's exit code.

**Every published release can search a graph this release wrote, and nothing was asking.**
`tests/interop/verify.sql` asks an `inillucent_search` table for its rows and its content, which is a
read of `%_content`; it never asked it to search, so no term query, no ranked query and no
nearest-neighbour query had been run by an older binary against a graph a newer build wrote - the
half of the file SQLite has no equivalent of, and the half a format change is most likely to move.
`tests/interop/retrieval.sql` asks it now, of an `approximate` table over twelve vectors compacted
into a stored generation, and 0.1.1 through 0.1.7 answer every question identically to this build.

**Measured against SQLite 3.53.4 on 2026-09-23**, four consecutive
30-round runs at 100,000 rows in a quiet window, with both engines pinned to the
performance cores:

| | 2026-09-20 | 2026-09-23 |
|---|---:|---:|
| weighted over the ten families | 4.53x | **4.97x** |
| 95% lower bound | 4.21x | **4.62x** |
| the `write` family | 2.12x | **3.04x** |
| 2,000 inserts in one transaction | 0.72x | **1.47x** |
| processor time, ratio to SQLite's | 0.400 | **0.500** |
| peak resident set | 40.76 MiB | **40.76 MiB** |

**The benchmark was measuring the two engines on different cores.** The machine
has 8 performance cores and 16 efficiency cores, and unpinned, Windows ran the
gate process, which is this engine's arm, on the efficiency cores and the SQLite
child on the performance cores. The same run unpinned reads 4.40x. The published
figure pins both; `docs/performance.md` has the evidence, and the gates now pin
themselves.

**The processor ratio got worse** because the plan gained four correlated
subquery workloads, which this engine answers once per outer row and SQLite as a
join: 182 ms of each round against under half a millisecond.

**Known not to do.** Six of the thirty weighted workloads are still slower than
SQLite: compiling `SELECT 1` on every call, a join over an index range, building
an FTS5 index, a range scan of the join's shape, `json_extract`, and an
autocommit `UPDATE` of one row. In that run a correlated subquery was 9,395% to
118,020% slower than SQLite, depending on the shape; the correlated fix under
"Speed without a change in answers" below takes a correlated `EXISTS` over 400
outer rows from 59.69 ms to 0.40 ms, measured on passes the gate did not grade
because the machine was busy. The resident set is 9.5% more than
SQLite's against a bar asking for 5% less, and the allocator is measured out of
the difference: a trivial binary's floor is 3.62 MiB with it and 3.62 MiB
without. At 600,000 rows this engine spends 30% more processor than SQLite on the
whole plan while finishing it 434% faster.

**Eleven correctness fixes the audit before release found, and nine smaller
differences from SQLite beside them.**

- A database file shorter than its own header is refused before a page is read
  out of it, saying how many pages the header claims and how many the file
  holds. It used to open and answer queries.
- A zeroed sector in the middle of the redo log stops recovery there. It used to
  end that segment's scan and carry on into the next one, replaying records
  whose predecessors had never been read.
- Creating a file forces the directory entry that names it on POSIX, and
  `PRAGMA synchronous = FULL` is `F_FULLFSYNC` on macOS. A log segment could be
  fsynced, acknowledged, and lost whole to a power loss.
- `randomblob(n)` answers `n` bytes up to the connection's value bound and
  refuses above it by name. It was silently clamped to 1,000,000, so
  `length(randomblob(100000000))` answered `1000000`.
- `CREATE TABLE` and `ALTER TABLE ... ADD COLUMN` are charged against
  `SQLITE_LIMIT_COLUMN`. A 2,100 column table used to be accepted.
- A recursive CTE has no pass limit. The guard at a million passes refused a
  series generator past a million rows, which is an ordinary idiom; what stops a
  recursion that settles neither way is the request budget, charged per row.
- A reader waits for a busy file for as long as its own `PRAGMA busy_timeout`
  says. It waited five seconds whatever the pragma was set to.
- A CSV that is not UTF-8 is refused with the byte that does not decode and its
  offset, instead of `cannot open "<path>"`.
- `PRAGMA aux.user_version` is about the attached database it names. Every
  pragma that is about a file answered about `main`.
- `--readonly` admits the `run` verb and the shell refuses each write inside it,
  so a read only agent can reach the dot commands.
- `run` exits 1 on a statement the shell refused, and `inillucent_run` over MCP
  answers `"isError": true`. Both used to report success.
- A blank line no longer ends an MCP session.
- The `CHECK` named in a refusal is the one that failed. Two unnamed `CHECK`s on
  one table always reported the first.
- `ESCAPE ''` is refused as SQLite refuses it, and an escape character of more
  than one byte is the whole character rather than its first byte.
- `date('2024-1-1')` and `date(' 2024-01-01')` are NULL, as they are in SQLite;
  the field widths are exact and only trailing whitespace is skipped.
- `printf('%.20f', 1.0/3)` answers sixteen significant digits and fills the rest
  with zeros, which is what SQLite prints; `!` raises it to twenty.
- An empty CSV field that is not NULL is written as two quotes, so an exported
  blob is no longer indistinguishable from a NULL.
- A path a confined process may not reach is reported as `invalid_state` rather
  than as a syntax error.

### The release blockers

The review before release named fifteen defects that had to be fixed before the
next release. Fourteen are fixed, each with a test that fails without the fix.

- **`inillucent integrity-check` answered `"ok": true` and exit 0 on a corrupt
  database.** It listed the pragma's rows without reading them. It now returns
  the status `corrupt` for any answer that is not exactly `ok`, including no
  rows at all.
- **`--params-file` read any file on the machine**, past `--root` and
  `--readonly`, and `query` and `exec` both take it over MCP. The path is
  confined now, `-` is refused on a confined server, and the file is capped at
  one mebibyte.
- **One request could stop the MCP server.** A line of 120,000 `[` overflowed
  the JSON parser's stack. Nesting is bounded at 1,000 levels, the server
  answers such a request with `-32700 nested more than 1000 deep`, and it
  answers the next request normally.
- **A free map chain that loops made `Database::open` run forever**, from every
  command including `integrity-check`. The open now refuses in under a second
  and names the chain.
- **`migrate --kind sqlite` did none of the checks it documents.** A database
  whose only content was an FTS5 table migrated to an empty file and reported
  success. The verb now runs the same verified migration as `inillucent-migrate`,
  and it carries `application_id` and `user_version` across.
- **`PRAGMA cache_size = -1000000000` grew the process to 3.3 GB.** The cache
  has a hard maximum now, `INILLUCENT_LIMIT_CACHE_SIZE`, and a request above it
  is refused in 74 ms.
- **`substr`, `trim`, `ltrim` and `rtrim` replaced bytes that are not valid
  UTF-8** with U+FFFD, and were quadratic in the length. They borrow the bytes
  now and follow SQLite's rule for a character: `substr(x'fffe80',1,2)` is
  `x'fffe80'`, as in SQLite.
- **Recovery dropped log records and counted them as applied.** A dropped record
  is now counted, reported by the driver and printed by the command line.
- **The HNSW and BM25 readers sized allocations from a count in the file**, so a
  damaged file could stop the process. The first fuzzing campaign found one of
  these, reachable from an ordinary `SELECT`.
- **Three C ABI entry points read a caller's pointer before checking it**:
  `inillucent_txn_execute`, `inillucent_txn_commit` and
  `inillucent_clear_bindings`. A freed handle is now answered from a table of
  live handles and is never read.
- **An outer `ORDER BY ... LIMIT` over a recursive CTE applied the limit
  before sorting**, so it returned the first rows generated rather than the
  first rows in order.
- **A vector query failed as soon as its HNSW index existed.** With an index,
  the literal `'[1,0,0]'` was read as seven raw bytes and refused against a
  three dimension index. One vector parser now serves both plans.
- **`dump` left out every row of a table whose name or a column name is a
  reserved word**, at exit 0, and dropped a column named `""`.
- **A blob came out of `--output json` as the text `x'00ff'`**, typed `text`, so
  bytes could be written and not read back by the Node, Go and PHP wrappers or
  the Python subprocess path. A blob is now `{"blob":"<hex>"}` in both
  directions, the column type says `blob`, and all four wrappers decode it.

The fifteenth, how an integer above 2^53 is carried in JSON, is not done. The
wrappers disagree today: given 9007199254740993, Node answers 9007199254740992,
and Python and PHP answer 9007199254740993. Changing the format would change
what the correct callers receive, so it has its own ticket.

### Correctness fixes after the review

Each of these was found by comparing against the pinned SQLite 3.53.4 or by a
test that reopens the file, and each has a test that fails without the fix.

**Rows that were lost or changed.**

- `ALTER TABLE t DROP COLUMN b` on a table `(a, b, c, d)` left `c` holding
  `b`'s values and `d` holding `c`'s, and it survived a reopen. Dropping the last
  column was correct, which is why nothing caught it.
- A rolled-back `DROP TABLE` followed by `CREATE TABLE` lost every row of the
  dropped table, durably, and `PRAGMA integrity_check` said `ok`. A dropped
  tree's pages are now freed when the transaction commits, not while the
  statement runs.
- A rolled-back `ALTER TABLE` left the connection reading and writing a tree
  the catalog no longer named, for the rest of the connection's life.
- An index built on pages that a `DROP` or an `ALTER TABLE ADD COLUMN` had just
  freed could come back damaged after a reopen, because redo replayed what those
  pages held before.
- `ALTER TABLE ADD COLUMN` and `DROP COLUMN` on an attached database failed with
  an I/O error, and altered the table in `main` when one of the same name was
  there. Every `ALTER` on a `TEMP` table was refused. All three work now.
- Below the default 32 KiB page size, an ordinary `INSERT` could answer
  `SQLITE_CORRUPT` or lose rows: two hundred FTS5 documents at a 4,096 byte
  page refused on row 42, and the third `CREATE TABLE` in a 512 byte database
  refused. Every page size the engine accepts now writes and reads back.
- Opening a database whose header was one checkpoint behind cut live pages off
  the end of the file, and every open after that failed. The trim now happens
  only after the open has read the schema, so an open that refuses leaves the
  file as it found it.

**Answers that differed from SQLite.**

- `SELECT count(*) AS n FROM t HAVING n > 0` was a syntax error. A `HAVING`
  without a `GROUP BY` filters the one group an aggregate makes, and the shapes
  SQLite refuses are refused in its words.
- `SELECT 1 UNION ALL SELECT count(*) FROM t` was refused, and with a
  `GROUP BY` on the later arm it returned one blank row per group. An aggregate
  or window function in any arm of a compound select now answers.
- Each `BETWEEN` bound is compared with its own operand's affinity and
  collation, and a `COLLATE` inside an operand, as in `'B' = 'b' || '' COLLATE
  NOCASE`, reaches the comparison around it.
- A `COLLATE` inside an aggregate or window call, as in `max(s COLLATE NOCASE)`,
  and each `CASE WHEN` decide their own comparison.
- An index seek converts its key with the comparison's affinity rather than the
  column's declared type, so a join into an untyped column or one of another
  affinity finds the rows SQLite finds, and a `NULL` key matches nothing.
- A seek key that is a `CAST` or a built in call, as in `id = CAST('8' AS
  INTEGER)` or `k = abs(-4)`, is evaluated rather than refused.

**Command line and migration.**

- `export --out <file>`, `.once` and `.output` wrote an empty file, answered
  `"ok": true`, and returned the rows in the response instead, including inside
  a script run by `run` over MCP. The rows go to the file now.
- Migrating a SQLite database with a `VIRTUAL` generated column failed its
  digest check and deleted a correct result. The digest compares the columns
  the source stores, a new `columns.<table>` check compares the declared list,
  and a digest failure now names the rows that differ.

**Speed without a change in answers.**

- A whole table `DELETE` below the default page size was quadratic: 8,000 rows
  took 1,301 ms and take 17.5 now. A `DELETE` visits the table and each index
  in that tree's own order, which makes the 32 KiB delete about 10 times
  cheaper a row.
- A correlated subquery is evaluated only for rows the query's cheaper
  conditions keep, and it no longer builds and frees a 3.2 MB slot
  array on every execution. `correlated.exists` made 45,414 page
  faults an execution and makes none, and the full gate plan now takes about
  4,200 page faults a round against SQLite's 11,638. Over 400 outer rows a
  correlated `EXISTS` went from 59.69 ms to 0.40 ms and a correlated `IN` from
  118.19 ms to 0.92, measured on passes the gate did not grade because the
  machine was busy.
- `LeafRef::column` reads its directory entry once, and a probe key whose
  affinity changes nothing is no longer copied: `join.range` went from 28.4 ms
  a round to 26.1.
- A statement that uses `%`, `/`, `||` or a bitwise operator is kept and run
  again from its compiled form. It used to be compiled again on every run,
  because those operators read the connection's settings through the same path
  as `changes()` and `random()`. A kept statement now records the settings it
  was built under and is rebuilt only when they change.

### The test and performance review

**A retrieval index holds a fifth less of itself in memory.** The BM25 postings
were a `HashMap<String, Vec<Posting>>` beside a second `Vec<String>` of the same
terms in sorted order, so each of 1.7 million terms was charged for three times:
a string in the map and a string in the list, a `Vec` header and its own heap
block however few postings it had, and a hash map slot with its stored hash.
They are flat arrays now - one byte array for the terms, one array for the
postings, a start per term, and a binary search instead of a hash - with an
overflow map that takes appends and is folded back in once it holds an eighth of
the postings. And the chunk text is left in `store.bin` and read a range at a
time, the way `vectors.bin` already was. Measured on a 185,078 chunk index, each
figure taken twice: the postings went from 306.2 MiB resident to 209.4 for
211.1 MiB on disk, and the whole index from 541.3 MiB to 444.3. **Neither
changes the file format**, so an index written by any build opens under this one
and the other way round.

**`NOT INDEXED` reaches the planner.** The clause parsed, an `INDEXED BY` was
checked for a name that exists, and then the hint was dropped: nothing carried it
past the binder, so both were accepted and ignored. `SELECT count(*) FROM h NOT
INDEXED WHERE a = 3 AND b = 100` on a 600 row table with two indexes planned as
`SCAN h` in SQLite 3.53.4 and as `SEARCH h USING INDEX h_b (b=?)` here. It
mattered beyond the plan: `inillucent integrity-check` reads every table
`SELECT * FROM "t" NOT INDEXED` to build its digest, on the argument that the
clause is what makes the digest a fact about the rows - and a table whose index
disagreed with it was being digested through the index.

**`INDEXED BY` forces the index it names.** It used to be checked for
a name that exists and then ignored. The planner now offers the named index and
nothing else, walks it whole when nothing seeks it, and refuses a statement the
index cannot answer with `no query solution`, as SQLite does. `UPDATE` and
`DELETE` obey it on their target, and `INDEXED BY` or `NOT INDEXED` on an
`UPDATE` or `DELETE` inside a trigger body is refused in SQLite's words. Two
planner defects went with it: a partial or expression index was never usable on
a `FROM` term after the first, and `SELECT count(*) FROM s CROSS JOIN h WHERE
h.b > 595` was refused with exit code 3.

**`printf` and every printed double use SQLite's own digits.** The
sixteen digit cap reached `%f` alone at first, so `printf('%.20g',
3.14159265358979)` was `3.1415926535897900074` here and `3.14159265358979` there.
Capping `%e` and `%g` took the disagreements from 222 of 675 generated statements
to 7, all in the last digit of a double in the exponent tail. Those 7 are closed
by printing through a transcription of SQLite's `sqlite3FpDecode`, whose last
digit is not always the correctly rounded one: `1.1304293785495057e251` printed
`...058e+251` here and prints `...057e+251` now, as SQLite does. The `!` and `,`
flags follow SQLite too: `printf('%!.25f', 0.1)` is `0.1000000000000000056` and
`printf('%,.10g', 1234567.0)` is `1,234,567`. The test population grew from 224
values to 1,024 and every statement must now match the pinned shell exactly.

**`.show` reports what was set.** `explain`, `stats` and `output` were written
into its format strings as `auto`, `off` and `stdout`, so `.explain on` then
`.show` answered `auto`, and a shell whose rows were going into a file said they
were going to the terminal.

**A sort that does not fit in memory spills to a run file and merges it back**,
where it used to hold every surviving row and be killed by the operating system.
The sort also encodes each row's key once and compares byte strings, instead of
dispatching on the value's type for every one of the `n log n` comparisons.

**`NOCASE` stops at a NUL, as SQLite's does.** SQLite's `NOCASE`
ends the comparison at a NUL both values hold at the same position and then
compares the byte lengths. This engine used to read every byte. The difference is
reachable only through `CAST(x'..' AS TEXT)` or a bound parameter, because no SQL
string literal can carry a NUL. The comparison, the index key and the `CREATE
INDEX` sort all follow SQLite's rule now. The same change found that a walk of a
`BINARY` index was taken as the order for `ORDER BY`, `GROUP BY` and `DISTINCT`
under `NOCASE`: with rows `b A a B c`, `GROUP BY x COLLATE NOCASE` answered five
groups where SQLite answers three. It answers three now.

**And the suite grew where it could not fail.** Sixteen fuzz targets that had
never been run are run by `tools/run-fuzz.ps1`, with a row per target in
`tests/fuzz-history.tsv`; the first campaign found an allocation sized from an
unvalidated `u32` in the HNSW reader, reachable from an ordinary `SELECT`. The
nightly tier's ledger is checked for freshness, so a scheduled task that stops
running is a failure rather than a silence. `docs/repository.md`'s coverage table
has a floor per crate and a test that reads it. And `semantics.rs`'s 235 probed
constructs are eight parallel groups rather than one serial test, with a guard
that every category belongs to a group - which found seven `fts5` cases being
graded by nothing.

## 0.1.7 — 2026-09-19

**`packaging/install.sh` had been unrunnable for three releases, and the reason it
was the one script nobody noticed is that it was the one script git left alone.**
`.gitattributes` converts every `.sh` in the repository to LF, and git skips a
file that already holds a carriage return - `install.sh` holds a literal one
inside a `tr -d` argument, so the conversion passed over it and it shipped with
CRLF. `sh` on Debian and Ubuntu is dash, which reads the carriage return as part
of the command and dies on the first line with `set: Illegal option -`. Anybody
who ran the `curl | sh` line off inillucent.com got that. The site route now
refuses to publish a shell script that does not parse or that holds a carriage
return, so this cannot ship again without the release stopping.

**Composer read the wrong commit, because a registry pins a version's commit the
first time it sees the tag and never moves it.** Packagist is a route of
`ship.ps1` now rather than something a person remembers, and it runs after the
mirror and after the GitHub release for that reason. The same rule is why
inillucent's Go module at v0.1.5 and its Composer package at v0.1.6 name the
previous release's source and cannot be corrected.

The mirror route pushes. It had never pushed anything, and `gh release create`
against a tag that does not exist makes one at the repository's current HEAD, so
a registry reading the mirror cached whatever was there. `-Only site,pypi` works
when the script is launched with `-File`. The straggler scan stops reporting a
dependency's version as a straggler.

`AGENTS.md` carries what three releases taught, at the top where it is read
before the first command rather than after the first mistake.

## 0.1.6 — 2026-09-19

**The first real release run found four places the plan and the run disagreed,
and this version is what they cost.** `ship.ps1 -WhatIf` printed a plan that
every route would follow, and then two routes could never have run at all: one
named a parameter the function does not take, and one was unreachable. A
`-WhatIf` that prints a route the run cannot take is worse than no plan, because
it is read as evidence.

**The mirror is pushed before the GitHub release is created against its tag.**
proxy.golang.org and Packagist both pin a version's commit the first time they
see the tag, and `gh release create` against a tag the mirror does not have makes
one at that repository's HEAD. Ordering the two routes is the whole fix and it
cannot be retried, which is why it is written down in `AGENTS.md` as well as
fixed here.

The PyPI route builds a wheel for every platform rather than only the one the
release was cut on - 0.1.5 published a single wheel, so `pip install inillucent`
worked on Windows and found nothing anywhere else. The Windows build imports the
MSVC environment itself: `onig_sys` compiles oniguruma with `cl.exe`, and a shell
that is not a Developer PowerShell has no `INCLUDE`, so the build stopped on
`stddef.h`. The crates.io route needs no prompt. The version phase commits every
file it wrote, rather than leaving some of them for the next run to trip on. The
Go wrapper's pinned release is a version carrier, so it moves with the other
seven. The release deploys inillucent.com rather than printing an instruction to
deploy it.

## 0.1.5 — 2026-09-19

**One command releases inillucent, and says what reached where.**
`packaging/ship.ps1` publishes to twelve destinations - five build targets, the
Linux packages, the signature over `SHA256SUMS`, the tag, the GitHub release, the
public mirror, inillucent.com, and the crates.io, npm, PyPI, Go module and
Homebrew routes - in five phases, and verifies each by asking the destination
what it serves rather than by reading an exit code. A route with no credential
is a skip carrying the sentence that fixes it, because a script that refuses
without all twelve is one nobody runs. Every credential is sealed under
`%LOCALAPPDATA%\inillucent\signing` and unsealed to a RAM disk for the run.

**The macOS release is built on the Windows box, with no Mac involved.** zig
cross-links the Mach-O and `rcodesign` replaces `lipo`, `codesign`, `productsign`,
`notarytool` and `stapler`; Apple's notary is an HTTPS API. The `.pkg` Apple
refused had three things wrong with it, all of them recorded in
`tasks/task-1995-macos-releases-without-a-mac-tdd.md`.

**Two lost writes, both where a file is handed back.** A rollback journal put
back after the pages it describes had already been superseded, and a checkpoint
writing a file it no longer held the lock on. The crash record moved eight cut
points from the new state to the old one, which is the evidence that the fix
changed what the engine does under power loss rather than only what it reports.

**Five things a statement stopped doing on its way out of the file**,
and a tombstoned document counts as one document rather than one per chunk.
An extent reference says what its value reads back as.

The part eight review closed thirteen defects across `inillucent-cli`, the bench
crate and the schema function authorizer, and the suite's own honesty work landed
with it: the PHP round trip ran for the first time, a Python wrapper that
resolved and would not start was fixed, the expected absences come from
`tests/selection.toml` rather than from a list of four, and a run that had every
prerequisite says so. Coverage was measured rather than estimated.

**Known not to do.** The Go module at this version names the previous release's
source, permanently: proxy.golang.org saw the tag before the mirror was pushed
and a registry does not re-read a version it has cached. PyPI carries one wheel
rather than four, so `pip install inillucent` finds nothing on macOS or Linux at
this version; 0.1.6 is the first with all four.

## 0.1.4 — 2026-09-17

**A statement no longer pays for the log's housekeeping on its way out, which
is worth a factor of two to four on every autocommit write.** `locking_mode =
normal` became the default in this version, and under it a connection
checkpoints and releases the file after every statement that wrote. A
checkpoint also makes the catalog's statistics honest, rolls a log segment,
writes a checkpoint record and deletes the segments it has made redundant -
work that belongs to a checkpoint somebody asked for, and that was running once
a statement. Nothing released carries the cost: 0.1.3 shipped with
`locking_mode = exclusive` as the default, under which a connection checkpoints
at close.

Measured on the medium gate against pinned SQLite 3.53.4, the same fixture and
the same disk: an autocommit insert 27.4 ms before and 8.2 ms after, an
autocommit update 22.6 ms and 8.6 ms, `schema.index` 61.5 ms and 54.2 ms. Two
thousand autocommit inserts through `inillucent-shell` took 73.4 s and now take
28.6 s, and the per-statement checkpoint is flat where it used to climb from
20 ms to 38 ms as the run went on.

What is left of an autocommit statement, timed: about 4 ms is the fold - five or
six pages written, three `fsync`s and a rollback journal created and deleted -
and about 4 ms is the statement's own execution and commit sync.

**What this costs, so it is not a surprise.** Between reclamations the log
keeps the segments that would have been deleted, up to four mebibytes - the
same bar SQLite draws at `SQLITE_DEFAULT_WAL_AUTOCHECKPOINT`, which is 1,000
pages of its 4 KiB default. **Nothing in this engine checkpoints when a
connection closes**, so that is also what a process leaves on disk when it
exits without asking for one; it was previously near zero only because the
per-statement checkpoint reclaimed every statement. Measured: 4,000 autocommit
statements against a 320 KB database leave 3.3 MB of log in one segment. A
process killed without closing leaves that same amount for the next open to
replay, where it used to leave at most one statement's worth, so the reopen
after a crash reads more and reports it. `PRAGMA wal_checkpoint`, the
`checkpoint` verb and `Database::checkpoint` all reclaim on demand.

**`Wal::retire_segments_below` was quadratic and unbounded.** It walked every
sequence number from 1, opening a file per sequence to read its header, so
every call re-asked about every segment an earlier call had already deleted.
Two thousand autocommit inserts opened 1.5 million segment headers, 1.49
million of them for a file that is not there. The sequence number is read back
from the meta record, so the cost survived a close: the same database reopened
with 2,030 segments behind it spent 19.5 ms a statement, more than half the
checkpoint, deleting nothing. It now starts at the lowest sequence that might
still be there, and deletes exactly the same files.

**`Wal::sequence_containing` answers for the segment being appended to without
reading its header off disk**, which is the answer almost every call gets.

**The staleness check a statement makes on its way in no longer opens a file.**
Before every statement a connection asks whether another process has written,
and the log half of that question cost a path lookup and a file open: it went
through `tail_on_disk`, which takes a path and walks forward from a sequence,
calling `access` at each one and opening the file to read its header. Its own
doc comment prices the check at "one `file_size` per lock acquisition", and
`Wal::tail_of_open_segment` is what makes that true - the log already holds
that segment open. Measured at 3.2 ms of an 8.8 ms autocommit statement, where
the meta-record half of the same check cost 0.03 ms. Only the open segment has
to be asked: a checkpoint is the only thing that rolls a segment, and it moves
the meta record's generation before it releases the file lock, so the
generation is seen first.

Statistics are written by a checkpoint somebody asked for - a close, `PRAGMA
wal_checkpoint`, `VACUUM`, a backup, an integrity check, a journal-mode switch -
rather than by every statement. Between those, a tree's recorded row and leaf
counts are the shape as of the last one. They were already an estimate rather
than an invariant: `PagedTree::attach` derives the leftmost leaf from the file
instead of trusting the recorded copy, and `PagedTree::check` compares the
sibling chain against the interior levels rather than against the recorded leaf
count.

**`embed(TEXT)` is `direct_only`, which is a behaviour change to a shipped
function.** A schema may no longer name it: a `CHECK` constraint, an index
expression, a generated column, a `DEFAULT`, a view or a trigger that calls
`embed` is refused with "may only be used from top-level SQL". A statement may
call it exactly as before.

It was registered with `FunctionFlags { deterministic: true, ..Default::default() }`,
and the `Default` derive is every flag false - so the flag said a schema may
name it while the function's own doc comment said "It stays `direct_only`: a
function that loads a 275 MB model has no business being called out of a `CHECK`
constraint or an index expression". Nothing published promised the old
behaviour: `PRAGMA function_list` does not report the bit, and no document said
a schema could call it. A `CREATE INDEX i ON t (embed(body))` would load the
model once per row of the table, inside the statement that creates the index.

`UserFunction::external` is the constructor a registrant should use for this;
`FunctionFlags::default()` exists for `builtin()`'s sake and is not what
anything registered from outside wants.

**And the binder consults it**, which it did not before this.
`Registry::authorize_function` had no caller anywhere in the workspace, so
`direct_only`, `innocuous` and `PRAGMA trusted_schema` were a policy with a
passing unit test and no effect on the engine: a `CHECK`, an index expression,
a generated column, a `DEFAULT`, a partial-index predicate, a view and a trigger
could each name any registered function whatever its flags said.

The rule itself moved down to `inillucent_sql::function::schema_refusal`, below
the binder that enforces it, and `Registry::authorize_function` calls that same
function - so an application asking the registry directly and a statement the
binder compiles cannot answer differently. `FunctionFlags` and `CallSite` moved
with it and are re-exported from `inillucent_ext::registry`, so every path an
application already writes resolves to the same type it did.

The binder carries a call site that is set at seven places: a `DEFAULT`, a
`CHECK`, a generated column's expression, an index expression, a partial-index
predicate, a view's body and a trigger's body. Two of those paths - the nested
binders in `Binder::bind_alone` and `dml.rs::bind_schema_expr` - also dropped
the connection's registered functions and collations on the way, so a schema
expression naming a registered function did not resolve at all; they inherit
them now.

**`CREATE INDEX` on an expression is refused when the index is created**, not on
the next write of the table. Such an index is filled by a `SELECT` the engine
builds out of the index's own expression, and a `SELECT` is a statement - so
that one query was the place a schema expression reached the machine with a
statement's permissions, and `CREATE INDEX i ON t (embed(body))` loaded the model
once per row before anything was refused.

**`PRAGMA trusted_schema` reports and sets the connection's own policy.** It
used to answer a constant 0 from the fixed-answer table while the connection's
policy said the opposite, which was harmless only for as long as nothing read
either one. The library's default is on, which is SQLite's; turning it off
refuses every registered function a schema names unless the registration said
`innocuous`.

**And `inillucent-shell` turns it off at startup**, which is what the reference's
shell does and why `.dbconfig` on the reference prints `trusted_schema off` on a
connection whose library default was on. A shell is a program that opens files it
did not write, which is the case the flag exists for. `.dbconfig trusted_schema`
reads and writes that setting now instead of printing a constant beside it.
`semantics.rs`'s `shell.dbconfig` case grades the whole listing against the
pinned SQLite and is what caught the difference.

**`PRAGMA defensive` refuses a write to a module's shadow table**, which is the
same defect in the same file: `Registry::authorize_shadow_write` was the whole of
that promise, it read a `Policy::defensive` nothing ever set, and nothing called
it. The shell turns defensive on for every connection it opens, so what
`.dbconfig defensive on` actually refused was `PRAGMA journal_mode = OFF` and
nothing else. Which names are shadow tables is derived from the roots each module
was connected with rather than from the spelling, so `docs_backup` is still an
ordinary table beside `docs_data`.

`Registry::authorize_extension` still has no caller and that is not the same
defect: nothing in this engine loads a shared library. `load_extension(path)`
refuses every path and so does the shell's `.load`, and those two refusals are
what `crates/inillucent-compat/tests/schema_function_policy.rs` checks, because
they are the guarantee a caller has. There is no `authorize_module` at all.

### The census: sixty-one places that could report success having checked nothing

The rest of this release is this review's answer to one question - how
many places in this repository can print a green result without having checked
anything - and the answer was 61, against a page that named 5.

- **One skip helper.** `inillucent_base::testing::skipping` prints the one
  marker and panics under `INILLUCENT_STRICT`, and it is below every crate, so
  the three production crates that could not reach the test harness no longer
  print their own sentence. Twenty-four raw prints across nine files are gone,
  including a local `announce_skip` in `tests/differential.rs` that shadowed the
  library one and let nine of that file's ten tests pass on a machine with no
  SQLite oracle.
- **The map and the suites have to agree.** `tests/selection.toml` gained a
  prerequisite on seventeen rows and lost one from six that could not skip, and
  `selection.rs` now fails in both directions: a suite that can skip without a
  declared prerequisite, and a declared prerequisite whose suite cannot skip.
- **An instrument can answer about an older tree, which looks exactly like an
  answer about this one.** `tools/doc-facts/check.mjs` measured the published
  test count with `target/release/inillucent-testrun.exe`, because its binary
  lookup prefers a release build - while both validate scripts build the runner
  into `target/debug` and run it from there. The release copy on the machine
  that cut this was four days old and reported 3,010 tests where the current one
  reports 3,016. The check now takes the newer of the two and refuses one older
  than any source it was built from, naming the file and the rebuild command.
- **A contract file is only as good as the lines its parser reads.**
  `tests/selection.toml` was carrying a bare array and a repeated key, left by an
  edit that removed half a row. `toml_lite` drops the first and keeps the last of
  the second, so the file parsed, 188 rows came back and every check over it
  passed. `every_line_of_the_map_is_one_the_parser_reads` compares the file to
  itself rather than through the parser, because a line the parser drops is a
  line no other check looks at.
- **The checks outside cargo fail when they cannot check.**
  `tools/doc-facts/check.mjs` treats an instrument that cannot answer as a
  failure rather than a skip - ten of its sixteen facts were skipping on any
  fresh clone - refuses a feature-probe result recorded at another commit, and
  runs as a stage of both validate scripts and of `packaging/release.sh`.

### End to end

The layer a user touches was the layer nothing exercised. Eighteen of the thirty
command line verbs had never been passed to a spawned binary, no test had seen
exit code 3 from outside a process, no MCP tool had been called by name over
real pipes, thirty of the seventy-one dot commands appeared in no test file, and
no durability test had ever killed a real writer.

- `cli_commands.rs`: one subprocess test per verb, asserting a named field of
  parsed `--output json` or a specific exit code, and one that drives a built
  binary to exit code 3.
- `mcp_wire.rs`: one handshake, twenty-eight `tools/call` requests, one process.
- `dot_commands.rs`: every dispatched name through a real shell, and the
  63-of-65 claim held to the pinned `sqlite3`'s own list in both directions.
- `process_crash.rs`: the operating system ends a real writer twenty times and
  the file is reopened from the parent.
- `crates/inillucent-migrate/tests/cli.rs`: the migration tool as a process,
  which it had never been.
- Round trips for the npm and PHP wrappers, which had only ever read their own
  source as text, and the Python conformance runner, which `drivers/README.md`
  calls the proof that a second language can implement the driver and which was
  run by nothing.

**Two defects those tests found**, both in verbs nothing had spawned:
`inillucent --db app.rdb shell` ignored `--db` and opened `:memory:`, and
`inillucent restore <file>` accepted a backup that is not there, exited 0 and
created an empty database.

### Known not to do

- A `CHECK`, a `DEFAULT`, a generated column or an index expression that names a
  function a schema may not name is refused when the statement that reads it is
  bound, not when the schema object is created. SQLite refuses the `CREATE`
  itself. `CREATE INDEX` is the exception and is refused at creation, because
  that is the one form this engine binds while it builds it.
- The Go wrapper's engine tests did not run on the machine that cut this: Go
  is not installed there, and `winget install --id GoLang.Go -e` downloaded
  1.27.0, verified its hash and ended with `Installer failed with exit code:
  1603`, which is the MSI declining to install without elevation. The `wrappers`
  validate stage names the absent toolchain and the install URL rather than
  passing over it silently. The other three wrappers ran: the npm suite 8 of 8,
  both PHP suites, and the Python conformance runner's 18 cases and 69 steps.
- The retrieval baseline names 19 files under `crates/inillucent-bench` that
  moved without an amendment, so `the_retrieval_baseline_is_unchanged` fails and
  with it the `contracts`, `tests` and `doc-facts` stages of both validate
  scripts. Every other stage of `tools/validate.ps1` passes. The amendment
  belongs to whoever changed those files.

## 0.1.3 — 2026-09-15, published 2026-09-19

**Published.** https://github.com/Black-Rainbow-Labs/Inillucent/releases/tag/v0.1.3
carries eleven assets and inillucent.com serves nine downloads, all naming 0.1.3.
This is the first inillucent release with macOS binaries: `inillucent-0.1.3.pkg`
is signed with a Developer ID and notarised by Apple, and
`inillucent-0.1.3-universal-apple-darwin.tar.gz` holds the same universal
binaries. It is also the first with signed `.deb` and `.rpm` packages, for x86-64
and aarch64, and the first whose `SHA256SUMS` carries a signature anyone can
check: `SHA256SUMS.minisig`, against `packaging/inillucent.pub`.

It was tagged on 2026-09-15 and left unpublished for four days. The GitHub
release stayed a **draft**, which is worse than nothing having happened: `gh
release view` finds a draft, so the release step uploaded every asset into it and
reported success while the release stayed invisible and untagged.
`Publish-GitHubRelease` publishes a draft it uploaded into now, and
`packaging/ship.ps1`'s preflight asks GitHub who it is rather than checking that
`gh` is installed — `gh` had never been logged in on the release machine.

This entry is written after the fact, because the release that cut the tag did
not write one and a hole between 0.1.2 and 0.1.4 is the kind of thing a reader
assumes is a mistake in their checkout.

What is in it is the public Rust surface reduced to one - the facade
is a re-export of the driver rather than a second API over the same engine -
`Connection::begin`, the engine's `lib.rs` from 7,307 lines to 1,279 and
`physical.rs` from 5,708 to 297, the parameter lists that were really types,
`ImportedDatabase`'s 63 fields in six groups behind their own cells, six
roadmap items, and coverage measured at 77.2% of regions.

Seven version pins moved together, because nothing downstream can tell which is
the real one, and `tools/doc-facts/check.mjs` fails the build when any copy
disagrees.

## 0.1.2 — 2026-09-13

**`embed(TEXT)` answers in a published binary.** Every archive up to 0.1.1 was
built without `--features inillucent-cli/embed`, so
`inillucent setup-embeddings all` downloaded 620 MB of ONNX Runtime and weights
and the program that downloaded them then answered `no such function: embed`.
The feature is in the release scripts now; the published Windows and Linux
archives both answer `SELECT length(embed('hello'))` with `3072`, the Linux one
after `setup-embeddings all` on a machine that had never run it.

Cutting it found three defects in the release gate, none of them reachable by
building the workspace:

- Five release checks spoke an MCP handshake the server no longer accepts. It
  enforces the lifecycle now — `initialize` needs `protocolVersion`,
  `capabilities` and `clientInfo`, and every other method answers `-32002` until
  `notifications/initialized` arrives — and `packaging/release.ps1`'s smoke test
  refused to build the archive at all.
- Two of those read the answer through `grep -q`, which stops at its first match
  and closes the pipe; the server's next write then failed and `set -o pipefail`
  reported a pipeline that had answered correctly as failed.
- No release had ever carried an ARM Linux archive, because `rust-toolchain.toml`
  named only the two x86-64 targets.

A fourth was not about the gate: a clean checkout on Windows turned every shell
script into CRLF, because `core.autocrlf` is true and the repository carried no
`.gitattributes`. `*.sh` is pinned to LF.

## 0.1.1 — 2026-09-11

**0.1.0 is withdrawn rather than patched.** Its archives carried `README.md`,
`docs/getting-started.md` and the quickstart skill from before the Go command
was renamed, so all three told a reader to run
`go install .../packages/go/cmd/inillucent@latest` — and `@latest` resolves to a
module where that directory no longer exists. The archive the site handed out
contained an install command that failed. Replacing those archives in place
would have left two different archives both called 0.1.0, so the version was
withdrawn instead; its archives answer 404 and its GitHub release is marked
*withdrawn — use 0.1.1*.

Also in this release, each found by running a command the release ships rather
than the same command from the repository:

- `SHA256SUMS` was written with CRLF, so Linux `awk` kept the carriage return
  and `curl -fsSL .../install.sh | sh` on Ubuntu said Linux had no build and
  then listed the Linux archive on the next line.
- Two one-liners pointed at `raw.githubusercontent.com`, which answered 404.
- `install.sh` used `set -o pipefail` and `${BASH_SOURCE[0]}`, both bash-only,
  against a documented command that pipes into `sh` — which on Debian and Ubuntu
  is dash. The script is POSIX now.
- `release.ps1` could produce an empty `SHA256SUMS` and exit 0, when an inherited
  `PSModulePath` shadowed `Microsoft.PowerShell.Utility` and `Get-FileHash`
  resolved to nothing. It checks for the cmdlets it needs before doing anything.

## 0.1.0 — 2026-09-10, withdrawn

The first release: the command line, the `sqlite3`-shaped shell, the MCP server
and the migration tool, with Windows and Linux archives on inillucent.com and
the Go module published as a tag.

Withdrawn the next day for the reason above. Its archives are removed from the
site and its GitHub release keeps its assets attached, because deleting them
would remove the record of what was published.
