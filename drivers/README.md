# The inillucent driver

This page is for a programmer who wants to use inillucent from an application, or who is writing a
binding for a new language. It covers the Rust driver, the C library over it, and how the Python,
Node, Go, PHP, Android and Swift packages reach the engine. You do not need to read the engine's code.

If you are writing a binding, this page and
[`inillucent-driver-capi/include/inillucent_driver.h`](inillucent-driver-capi/include/inillucent_driver.h)
are all you need.

## Terms used on this page

| Term | Meaning |
|---|---|
| driver | The Rust crate `inillucent-driver`. Every call an application makes goes through the driver. |
| C library | The crate `inillucent-driver-capi`. It wraps the driver in plain C functions that any language can call. |
| ABI | The list of C functions, constants and types in `inillucent_driver.h`. A binding compiled against the ABI keeps working while the ABI keeps the same major version. |
| binding | Code in another language that calls the C library, or runs the `inillucent` program, and gives that language its own objects. |
| handle | An opaque pointer the C library returns, such as `inillucent_db *`. You free each handle with its `_free` or `_close` function. |
| session | The scope that `temp.` tables, `ATTACH` and connection pragmas belong to. |
| capability | One row in the driver's table of what the engine can do, with a support level of `yes`, `partial` or `no`. |
| `unsupported` | The status the engine returns for a construct it has not built. |

## How each language reaches the engine

```mermaid
flowchart TB
    C["A C or C++ program"] --> CAPI["The C library: inillucent-driver-capi"]
    PY["Python: the Database class"] --> CAPI
    CAPI --> DRV["The Rust driver: inillucent-driver"]
    RUST["A Rust program"] --> DRV
    NODE["Node"] --> CAPI
    NODE --> CLI["The inillucent program with --output json"]
    GO["Go"] --> CLI
    PHP["PHP"] --> CLI
    KT["Android: Kotlin through JNI"] --> CAPI
    SW["iOS and macOS: Swift"] --> CAPI
    PYRUN["Python: run and query"] --> CLI
    CLI --> DRV
    DRV --> ENG["The engine: inillucent-engine"]
```

| Language | How it reaches the engine |
|---|---|
| Rust | It calls the driver directly. |
| C and C++ | They call the C library. |
| Python | Both ways. The `Database` class calls the C library. The functions `run` and `query` at the top of the module start the `inillucent` program. |
| Node | Both ways. The C library is also a Node addon, and the npm package loads it in process for `open()` and for `query`, `exec` and `batch` when no key or root is given. Without the addon, `open()` starts one `inillucent-mcp` process and sends every call to it, and the other calls start `inillucent --output json`. |
| Go, PHP | They start `inillucent --output json` and parse the JSON it prints. |
| Kotlin and Java on Android | `packages/android` links the C library and a small JNI layer in C into one `libinillucent_jni.so` for each Android ABI, and the Kotlin classes call it. `packages/android/README.md` has the API. |
| Swift on iOS and macOS | `packages/swift` links the C library as a static library inside an XCFramework, and Swift imports its header as the module `InillucentFFI`. `packages/swift/README.md` has the API. |
| JavaScript in a browser | `packages/web` builds the C library for `wasm32-wasip1` and calls its exports from JavaScript, through a WASI host of its own. The `inillucent-web` client is built on it. `docs/web.md` in the repository explains it. |

`docs/mobile.md` covers both phone packages: what runs on a phone, the build,
search, encryption and threads.

The two routes return values in different forms.

- A binding on the C library gets typed values. A blob is bytes. An integer is a 64 bit integer.
- A binding that starts the program gets a JSON document. JSON has no byte string, and many JSON
  parsers store every number as a 64 bit float.

So on Go, PHP, the Python `run` and `query` functions and Node without the addon, a value is
whatever `--output json` prints and the language's JSON parser reads:

- **A blob is `{"blob": "<hex>"}`** in both directions. `SELECT x'00ff'` prints
  `{"blob": "00ff"}`.
- **An integer larger than 2^53 is exact in some languages and rounded in others.** PHP's
  `json_decode` and Python's `json.loads` keep it exact. JavaScript's `JSON.parse` rounds it. Go's
  `encoding/json` rounds it unless the decoder calls `UseNumber()`.

`inillucent-driver` depends on `inillucent-engine` and on no other crate in the workspace.
`inillucent-driver-capi` depends on `inillucent-driver` and on no other crate in the workspace. An
application that uses the driver does not change when crates below the engine move.

## Two rules for every application

1. **Handle `unsupported` on its own.** The engine returns `unsupported` (`INILLUCENT_UNSUPPORTED` in
   C, `Status::Unsupported` in Rust) for a construct it has not built. A mistyped statement gets a
   different status, such as `syntax`. A binding that turns both into one general error cannot tell
   "not built yet" from "wrong". For example, `EXPLAIN EXPLAIN SELECT 1`
   returns `unsupported`, because an `EXPLAIN` of another `EXPLAIN` is not built. The 416 case
   differential probe, which runs each case on inillucent and on the pinned SQLite 3.53.4, has no case that returns `unsupported`. Write the `unsupported` branch anyway,
   because the capability table lists 12 constructs the engine refuses.
2. **Read the capability table before you write unusual SQL.** The table lists what the engine can
   do, with a sentence about each row. See [The capability table](#the-capability-table).

The Python conformance runner prints the size of the table when it finishes:

```
$ python drivers/bindings/python/run_conformance.py
58 capabilities reported
```

The 58 rows are 44 `yes`, 2 `partial` and 12 `no`. The two `partial` rows are:

| Capability | Why it is `partial` |
|---|---|
| `cancel` | A running statement stops at the next leaf of a scan or the next batch of results. An operator in the middle of one indivisible step finishes that step first. |
| `readonly_open` | The driver refuses any statement that is not a query. The file itself is still open for writing, so another handle could write to it. |

## Files in this directory

| Path | What it holds |
|---|---|
| `inillucent-driver/` | The driver, in Rust. Every decision about behavior is made here. |
| `inillucent-driver-capi/` | The C library over the driver, built as a `cdylib` and a `staticlib`. |
| `inillucent-driver-capi/include/inillucent_driver.h` | The header a binding compiles against. |
| `abi.toml` | Every C symbol, with its stability and the version it first appeared in. |
| `conformance/suite.json` | The driver's expected behavior, written as test cases in JSON. |
| `bindings/python/` | The reference binding. It uses only the Python standard library. |
| `../packages/android/` | The Android library, in Kotlin and C, with instrumented tests that run this suite on an emulator. |
| `../packages/swift/` | The Swift package for iOS and macOS, with tests that run this suite on the iOS simulator and on the Mac. |

## Rust

```rust
use inillucent_driver::{Database, Status, Value};

let database = Database::open("app.rdb")?;
let connection = database.session();

connection.execute("CREATE TABLE people (id INTEGER PRIMARY KEY, name TEXT)", &[])?;
connection.execute(
    "INSERT INTO people VALUES (?1, ?2)",
    &[Value::Integer(1), Value::Text("Ada".into())],
)?;

let rows = connection.query("SELECT id, name FROM people", &[], 200)?;
println!("{} of {}{}", rows.rows.len(), rows.total, if rows.more { "+" } else { "" });

// `limit` is a count. query(.., 0) returns no rows, with `total` set to the real count.
// Use query_all to get every row.
let everything = connection.query_all("SELECT id, name FROM people", &[])?;

// Every construct the engine has not built returns Status::Unsupported.
match connection.query_all(statement, &[]) {
    Err(why) if why.status == Status::Unsupported => {
        println!("not yet: {}", why.feature.unwrap_or_default());
    }
    other => { other?; }
}
```

A result too large to hold is read with `query_each`, which hands each row to a `RowSink` while the
engine produces the next one:

```rust
use std::{cell::RefCell, ops::ControlFlow, rc::Rc};
use inillucent_driver::{Result, RowSink, Value};

struct Total(i64);

impl RowSink for Total {
    fn row(&mut self, row: &[Value]) -> Result<ControlFlow<()>> {
        if let Some(Value::Integer(id)) = row.first() {
            self.0 += id;
        }
        Ok(ControlFlow::Continue(())) // ControlFlow::Break(()) stops the statement
    }
}

let total = Rc::new(RefCell::new(Total(0)));
let done = connection.query_each("SELECT id FROM people", &[], &total)?;
println!("{} rows, ids add up to {}", done.total, total.borrow().0);
```

The sink is held in an `Rc<RefCell<..>>` so that you keep a handle on it and read what it collected
after the call. It must not use the connection the statement is running on. `Streamed::total` is
exact, counted as the rows go by.

`Database::session` returns a `Connection`. The older name `Database::connect` still works and is
deprecated.

`embed(TEXT)` is compiled in only with the `embed` feature, on `inillucent` or on
`inillucent-driver`:

```toml
[dependencies]
inillucent = { version = "1.0", features = ["embed"] }
```

The feature forwards to `inillucent-engine`. Releases up to 1.0.29 have no `embed` feature on
`inillucent` or `inillucent-driver`. With those, add
`inillucent-engine = { version = "1.0.29", features = ["embed"] }` beside the dependency, and Cargo
turns the feature on for the engine the driver uses. The model is not part of the build.
`docs/embeddings.md` says how to install it.

Releases 2.6.0 and earlier ask for `ort` `2.0.0-rc.10`, which cargo reads as any later release
candidate. A new project has no lock file, so cargo picks `2.0.0-rc.14`, and `inillucent-core` does
not compile against it. With those releases, add `ort = "=2.0.0-rc.13"` to your own
`[dependencies]`. Later releases ask for exactly `=2.0.0-rc.13`.

The `inillucent` command line has to be at least as new as the crate that wrote a file. A file that
2.5.0 or later creates is format 3, and command lines from 2.4.2 and earlier refuse it with
`this database is format version 3 and this build reads version 2`. Install the command line at the
crate's version, or run the query through a program built with the crate.

Rust calls the driver directly. It does not go through the C library. Going through the C library
would add a pointer conversion and a panic guard to every call, and would turn Rust errors into C
integers and back.

### Six behaviors to design around

| Behavior | What it means for your code |
|---|---|
| **Values are typed.** | A value is one of `Null`, `Integer`, `Real`, `Text` or `Blob`. The driver does not turn numbers into text. |
| **`Null` is its own variant.** | `Value::Null` and an empty `Value::Text` are different values. |
| **`total` is exact.** | `limit` caps the rows `query` hands back. `total` counts every row the statement produced, and `more` is true when `limit` left rows out. `query` and `query_all` hold every row the statement produced until they return, so a query over a large table costs the whole result: put a `LIMIT` in the SQL, or read the rows with `query_each`, which hands each row to a sink as it is produced and holds none. A compound query, a window function and a write with `RETURNING` are not one pipeline, so `query_each` collects them first and then hands the rows over. The C library's `step` and `inillucent_rows_json` still build the whole result. |
| **A batch is one transaction, checked before the commit.** | `Connection::transaction(work, check)` runs every statement, passes the changed row counts to `check`, and commits only when `check` returns `Ok`. Any failure rolls back all of it. `Connection::begin` returns a `Transaction` you drive one statement at a time. Dropping a `Transaction` without `commit` rolls it back. |
| **One file has one buffer pool, and the engine runs on one thread.** | A `Database` is neither `Send` nor `Sync`. |
| **Read only is enforced by the driver.** | With `OpenOptions::read_only` set, the driver refuses any statement that does not bind to a query, including a `PRAGMA`. The binder decides this, so whitespace or a comment in the SQL does not change the result. The file is still open for writing, so the `readonly_open` capability says `partial`. |

A query that fails on one row still returns `Err`, and `Error::partial` holds the rows it produced before
the failure. SQLite returns every row ahead of the failing one and then reports the error, and a program
that reads rows until a failure and reports how far it got needs those rows. `partial` is a `Rows` cut to
the same `limit` as a success. It is `None` when the failure came before the first row and for a
statement that is not a query, so a caller that ignores the field behaves as before.

The C library carries the same rows. `inillucent_error_take_rows(error)` returns them once as an
`inillucent_rows` the caller frees with `inillucent_rows_free`, and returns `NULL` when the statement
failed before its first row, when the rows were already taken, and for a `NULL` handle. Call it before
`inillucent_error_free`, which frees rows nobody took. Each binding puts them on its error as `partial`:
the Python `DriverError.partial` is a `Rows` through the C library and a list of dictionaries through
the command line helper `query`, the Node error carries an array of row objects, the PHP `Error::$partial`
is a list of associative arrays, and the Go `Error.Partial` is a slice of maps. Each is empty or `null`
when the statement failed before its first row.

`Database::open` uses these defaults from `OpenOptions`:

| Option | Default |
|---|---|
| `create` | `true` |
| `read_only` | `false` |
| `cache_frames` | 4,096 frames, which is 128 MiB at the engine's 32 KiB page |
| `diagnostics` | `false` |
| `limits` | unbounded |
| `statement_cache` | 1,000 compiled statements per connection |

## Encrypted databases

A database opened with a key is encrypted at rest with XChaCha20-Poly1305: the database file, its
log and its journals. `docs/encryption.md` in the repository describes what is encrypted and what
it costs.

| Language | How the key is given |
|---|---|
| Rust | `OpenOptions { key: Some(EncryptionKey::parse("...")), ..OpenOptions::default() }` |
| C | `inillucent_open_with_key(path, flags, key, &db, &error)`, with the key as a UTF-8 string. A null key is `inillucent_open` |
| Python over the C library | `inillucent.Database(path, key="...")` |
| npm, Go, PHP and the Python package | a `key` option. The package passes it to the command line in the `INILLUCENT_KEY` environment variable |

`x'<64 hex digits>'` is a raw 32 byte key, the text of a file `inillucent keygen` wrote is an
ML-KEM-1024 private or public key, and any other text is a passphrase. A public key creates and
writes an encrypted database that only its private key opens. `EncryptionKey::generate_ml_kem()`
makes a key pair in Rust, and `public_part()` returns its public key. A wrong key, a key for
a plaintext file and no key for an encrypted file all fail with the status `corrupt`
(`INILLUCENT_CORRUPT`), which is what SQLite answers for a file it cannot read as a database.

```rust
use inillucent_driver::{Database, EncryptionKey, OpenOptions};

let options = OpenOptions {
    key: Some(EncryptionKey::parse("correct horse battery staple")),
    ..OpenOptions::default()
};
let database = Database::open_with("app.rdb", options)?;
database.session().execute("CREATE TABLE note (body TEXT)", &[])?;
assert!(database.is_encrypted());
database.export_to("plain-copy.rdb", None)?; // a plaintext copy
```

`Database::export_to(path, key)` writes a copy encrypted with `key`, or in plaintext when `key` is
`None`. It is how a plaintext database becomes an encrypted one and back. `PRAGMA rekey = '...'`
changes the key of an encrypted database.

## The capability table

```rust
for entry in inillucent_driver::CAPABILITIES {
    println!("{:24} {:8} {}", entry.name, entry.support.name(), entry.note);
}
if inillucent_driver::supports("cancel") != Some(Support::Yes) {
    // do not promise that a Stop button is instant
}
```

In C, `inillucent_capability_count()` and `inillucent_capability(nth, ...)` read the same table, and
`inillucent_supports(name)` looks up one row. The command `inillucent capabilities --output json`
prints the same table.

An unknown name returns `None` in Rust and `INILLUCENT_SUPPORT_UNKNOWN` in C. Treat an unknown name
as "no". A capability that was never declared was never tested.

### How the table is tested

`inillucent-driver/tests/capability.rs` runs a probe for every row against a real database. The test
fails in both directions:

- A row says `yes` and its probe fails. The table claims something the engine does not do.
- A row says `no` and its probe succeeds. The engine has gained the feature, and the failure names
  the row to update.

Every row has a probe. The rows for registering a function and a collation register one, then call
it from SQL.

## The conformance suite

`conformance/suite.json` describes the driver's behavior as test cases. Two runners read the same
file:

```bash
# Rust
cargo test --manifest-path <repo>/Cargo.toml -p inillucent-driver --test conformance

# Python, through the C library
cargo build --manifest-path <repo>/Cargo.toml -p inillucent-driver-capi
python drivers/bindings/python/run_conformance.py
```

When the two runners disagree, one of the bindings is wrong.

The `about` section at the top of `suite.json` explains the format:

- A case has `setup` statements and `steps`.
- A step checks only the keys it contains.
- A value is an object with one key: `{"int": 7}`, `{"text": "one"}`, `{"null": true}`,
  `{"blob": [0, 255]}`. This keeps NULL and the empty string apart in the file.
- A case with `"connection": "per_call"` asks the runner to open a new connection for every step.

**Add a case when you fix a bug.** For example, the case `returning_gives_rows_and_a_count` was
added when `INSERT ... RETURNING a, b` returned its rows with no column names.

## Writing a binding

Every binding follows the same six steps.

1. **Load the library and check the major version from `inillucent_abi_version()`.** The value is
   `major * 1000000 + minor * 1000 + patch`. Refuse a different major version with an error that
   names both versions. Calling a function whose signature has changed fails in ways nobody can
   read.
2. **Wrap each handle in your language's resource type.** Give it a finalizer that calls the
   matching `_free`. Make the finalizer safe to run twice.
3. **After every call that takes an `inillucent_error **`, check the status first.** When it is
   not `INILLUCENT_OK`, build your exception from `inillucent_error_status`,
   `inillucent_error_message`, `inillucent_error_feature` and `inillucent_error_offset`. Then call
   `inillucent_error_free` in a `finally` block, so building the exception cannot leak the error.
   Before the free, call `inillucent_error_take_rows` and keep the result as the exception's `partial`
   rows. It is not `NULL` when the statement produced rows before it failed.
4. **Map `INILLUCENT_UNSUPPORTED` to its own exception type.** The Python binding calls it
   `Unsupported`.
5. **Copy every `const char *` into your own string.** The pointer points inside a handle, and the
   caller may free that handle.
6. **Run `conformance/suite.json`.** A binding has not been tested until the suite passes.

### Status codes

| Constant | Value | Meaning |
|---|---|---|
| `INILLUCENT_OK` | 0 | Success |
| `INILLUCENT_UNSUPPORTED` | 1 | The engine has not built this construct |
| `INILLUCENT_SYNTAX` | 2 | The statement is not valid SQL |
| `INILLUCENT_NOT_FOUND` | 3 | No such table, column or index |
| `INILLUCENT_CONSTRAINT` | 4 | A constraint refused the write |
| `INILLUCENT_READONLY` | 5 | A write on a read only database, including a file this process may not write, which opens read only |
| `INILLUCENT_BUSY` | 6 | Another writer holds the database |
| `INILLUCENT_INTERRUPTED` | 7 | The statement was cancelled |
| `INILLUCENT_CORRUPT` | 8 | The file is damaged |
| `INILLUCENT_IO` | 9 | The operating system reported an error |
| `INILLUCENT_FULL` | 10 | The disk is full |
| `INILLUCENT_TOO_BIG` | 11 | A value or result exceeds a limit, or the page cache ran out of pages it could give up. `inillucent_bind_text` and `inillucent_bind_blob` answer it for a length above 2147483647 bytes, without reading the buffer. It is also the status of a statement that nests more deeply than the stack of the calling thread holds, such as 600 nested scalar subqueries on a thread with 1 MiB. The message names the stack, and the same statement answers on a thread with more |
| `INILLUCENT_INVALID_STATE` | 12 | The caller broke the ABI's contract. `INILLUCENT_MISUSE` is the same value. It is also the status of text that holds a second statement, passed to `inillucent_execute`, `inillucent_prepare` or `inillucent_txn_execute`, which run one statement (`inillucent_execute_batch` runs several), and of `BEGIN` inside a transaction or `COMMIT` or `ROLLBACK` with none open. It is also the status of a call whose number of values is not the statement's number of parameters, with Python's `sqlite3` message `Incorrect number of bindings supplied. The current statement uses 2, and there are 1 supplied.`: a parameter with no value used to run as NULL. A value that should be NULL is passed as NULL. The Python driver also answers it for a `Statement` used after its `Connection` is closed, and a `Transaction` is rolled back when its connection closes |
| `INILLUCENT_INTERNAL` | 13 | A defect in inillucent. Please report it |

### The three ownership rules

1. A handle that has a `_free` or `_close` function is yours to free, exactly once. Freeing `NULL`
   does nothing, so a finalizer does not need to check.
2. A pointer the library **returns** points inside the handle you asked. It stays valid until that
   handle is freed. You never free it. A result is complete when it is returned, so a pointer into
   row 0 stays valid while you read row 900,000.
3. The library copies every pointer you **pass in** before the call returns. You may free your
   buffer on the next line.

Text is not terminated by a NUL byte. A text value may contain a NUL byte, so
`inillucent_value_bytes` returns the length through an output parameter.

### Lifetimes in a garbage collected language

A connection is valid only while its database is open. A garbage collector may finalize objects in
any order, so hold a strong reference from child to parent:

- A connection object keeps its database object alive.
- A statement object keeps its connection object alive.
- A result object keeps nothing alive. A result holds all its own data, and a result is the object
  most likely to outlive its statement in a loop such as `for row in query(...)`.

`inillucent_close` returns `INILLUCENT_INVALID_STATE` while any connection is still open. A wrong
order is an error your code can see, and the process does not crash.

### Threads

One file has one buffer pool, and the engine runs on one thread. Keep an `inillucent_db` and every
handle made from it on one thread, or guard every call with a lock your binding owns. The C library
has no lock inside it, and the Python binding takes one lock per `Database` around every call except
`cancel`, which is the model to copy. `inillucent_cancel` is the one call that is safe from another thread while a
statement runs. It sets a flag and touches nothing else. In Rust, `Database::cancel_handle()` returns
a `CancelHandle` that is `Send` and `Sync`: take it before the statement starts, move it to another
thread and call `cancel()` there. `Connection::cancel()` can only be called between statements,
because `Database` and `Connection` stay on one thread. Two databases on two files are independent.

### Sessions, and a connection per call

A session is what `temp.` tables, `ATTACH`, the connection pragmas and the counters belong to. As
in SQLite, `changes()`, `total_changes()` and `last_insert_rowid()` answer for the session that
asks: a statement on one session does not move another session's numbers. In C,
`inillucent_connect` opens a session and the `inillucent_conn` handle keeps it. Every call on that
handle runs in the same session.

Each connection of one `Database` has a transaction of its own. The first connection runs on the
engine the open made. Every later connection runs on an engine of its own, opened over the same file
when the connection runs its first statement, and that engine takes the file's locks the way a second
process does. A `BEGIN` on one connection is not joined by another. The other connection reads only
what is committed. A second writer waits for `busy_timeout` and then fails with `INILLUCENT_BUSY`,
and a write through one connection is kept when another connection rolls back. In SQLite and in
Python's `sqlite3` two connections behave the same way. A connection also has its own `temp.` tables,
`ATTACH`, pragmas, functions and counters. Opening that engine costs what opening a second `Database`
on the file costs, so a program keeps its connections instead of opening one per statement. In C,
`inillucent_conn_free` releases the connection's engine when the last handle on the connection, its
statements and its transactions is freed, and a transaction the connection left open is rolled back
then. In Rust, `Database::release_session` does the same for a session number.

A Rust caller that holds a connection for a long time needs one more step. `Connection<'d>` borrows
the `Database`, so one Rust struct cannot hold both. Such a caller holds the `Database`, makes a
connection for each call, and passes the session number along:

```rust
let session = database.session().session();
// later, for every call:
let connection = database.session_as(session);
```

Without `session_as`, every call is a new session. A `CREATE TEMP TABLE` typed into a query console
is then gone by the next statement. The conformance case `a_temp_table_survives_a_connection_per_call`
tests this. It is the one case that sets `"connection": "per_call"`.

### Reading and binding in one call

A foreign call costs something in every language, and in Python's `ctypes` it costs about half a
microsecond. The value accessors take two calls for each cell, so reading 20,000 rows of five
columns through them took 170 ms in Python, while the engine produced the result in 12 ms. Three
calls carry a whole result or a whole list of parameters as one JSON text instead:

| Call | What it does |
|---|---|
| `inillucent_rows_json` | Returns the whole result as one JSON object: `columns`, `types`, `rows`, `total`, `more`, `affected`, `elapsed_us` and `tag`. |
| `inillucent_bind_json` | Binds every parameter of the next execution from one JSON array, and replaces what was bound. |
| `inillucent_stmt_execute_many` | Runs a statement once for each array in a JSON array of arrays, and reports the rows changed in all. It opens no transaction. |

The values are written the same way in both directions, so a value read from one result binds into
the next statement unchanged:

| Value | JSON |
|---|---|
| NULL | `null` |
| integer | an integer, such as `42` |
| real | a number that always has a fraction or an exponent, such as `1.0` or `1e300` |
| text | a string |
| blob | `{"blob": "<hex>"}`, which is also what the command line writes |
| an infinity or NaN | `{"real": "Infinity"}`, `{"real": "-Infinity"}` or `{"real": "NaN"}` |

When binding, `true` and `false` bind as 1 and 0, and the bare words `Infinity`, `-Infinity` and
`NaN` are read as reals, because Python's `json.dumps` writes them that way. An integer that does
not fit in 64 bits is refused with `INILLUCENT_TOO_BIG`.

The Python binding uses all three when the library has them, and falls back to the value
accessors on a library older than ABI 1.3.0.

### Python objects and the Node addon

More ways for a result, and for the rows of many executions, to cross, for a binding in the same
process as the library:

| Call | What it does |
|---|---|
| `inillucent_py_init` | Takes the addresses of nine CPython functions, `None` and the exception type to raise, from the interpreter that loaded the library. The Python binding takes them from `ctypes.pythonapi` |
| `inillucent_rows_py` | Returns a result as one Python list: column names, declared types, the rows as lists, `total`, `more`, `affected` or `None`, `elapsed_us` and the tag. Call it through `ctypes.PyDLL`, which holds the interpreter lock |
| `inillucent_py_init_params` | Takes the addresses of ten CPython functions that read objects, the types `list`, `tuple`, `int`, `bool`, `float`, `str`, `bytes` and `type(None)`, `PyGILState_Ensure` and `PyGILState_Release`, and `None`. It refuses an interpreter whose objects do not keep their type in the word after the reference count, as the free threaded build does not |
| `inillucent_py_params` | Reads a list or tuple of rows, each a list or tuple of `None`, `int`, `bool`, `float`, `str` or `bytes`, into parameters. Anything else, an integer wider than 64 bits included, answers null with no exception set, and the binding sends those rows as JSON instead. Call it through `ctypes.PyDLL` |
| `inillucent_stmt_execute_params` | Runs a statement once for each row of those parameters, as `inillucent_stmt_execute_many` does, and frees them. Call it through `ctypes.CDLL`, which lets other threads run while the statement does, and keep the rows alive until it returns. The rows move into the engine, so when the one statement they run as fails, it takes the interpreter lock and reads them again to run them one at a time |
| `inillucent_params_free` | Frees parameters nothing ran |
| `inillucent_py_init_threads` | Takes the addresses of `PyEval_SaveThread` and `PyEval_RestoreThread`, which the next two use to let the interpreter lock go while a statement runs |
| `inillucent_py_stmt_execute` | Binds a list or tuple of values, runs the statement and returns its result as `inillucent_rows_py` builds it, in one call. A failure comes back as an `int`, the address of the `inillucent_error` to raise from and free, and a value it does not read comes back as `None`, so the binding binds that execution as JSON. Call it through `ctypes.PyDLL`. A point query from Python went from 17.25 us to 6.25 us a call with it |
| `inillucent_py_execute` | The same for a statement with no parameters, given as a `str` |
| `napi_register_module_v1` | The entry point Node calls when `process.dlopen` loads the library. It registers `open`, `connect`, `query`, `batch`, `disconnect` and `close` |

No CPython and no Node is linked. The Node functions are looked up in the host process when Node
loads the library, and a host that is not Node gets its exports back unchanged. A Node handle is
accepted only on the thread that opened it, and a thread's environment closes the databases it left
open when Node tears it down. An integer beyond 2^53 reaches JavaScript as a `BigInt` and a blob as a
`Buffer`.

The npm package's `query()` keeps the file open between calls whose statement starts with
`SELECT`, `WITH` or `VALUES`, and closes it one second after the last one. It checks the file's id
on every call, so a file made again at the same path is opened afresh. An open connection keeps
its read lock for at most a millisecond after a statement that only read, and lets it go then, so
another process can write, and the next statement sees the write.

### Libraries to start from

| Language | Library |
|---|---|
| Python | `ctypes` from the standard library. `bindings/python/inillucent.py` is the reference binding. |
| Node | The library itself, loaded with `process.dlopen`; see "Python objects and the Node addon". `packages/npm/inillucent/index.mjs` does this. |
| Go | `cgo`, or `purego` to avoid cgo. |
| Java | The Foreign Function and Memory API on Java 22 and later, and JNI before that. |
| C# | `DllImport` with `SafeHandle` subclasses, which follow the lifetime rule above. |

## ABI stability

`abi.toml` gives each of the 70 symbols in the header a stability and a `since` version.
`inillucent-driver-capi/tests/abi.rs` checks that the header, `abi.toml` and the Rust code name the
same symbols. It also checks that every numeric constant in the header equals the driver's own enum
value. A status renumbered in Rust without the header changing would make every binding read every
error wrongly, and both sides would still compile.

| Stability | Promise |
|---|---|
| stable | The signature will not change, and the symbol will not be removed. |
| provisional | The symbol exists and may change in a minor version. Eighteen symbols are provisional. `inillucent_cancel` asks a running statement to stop, and the statement then fails with `INILLUCENT_INTERRUPTED`. `inillucent_rows_json`, `inillucent_bind_json` and `inillucent_stmt_execute_many` are described under "Reading and binding in one call", and `inillucent_py_init`, `inillucent_rows_py`, `inillucent_py_init_params`, `inillucent_py_params`, `inillucent_stmt_execute_params`, `inillucent_params_free`, `inillucent_py_init_threads`, `inillucent_py_stmt_execute`, `inillucent_py_execute` and `napi_register_module_v1` under "Python objects and the Node addon". `inillucent_release_models` drops the loaded embedder and reranker sessions, and is described under "Releasing the embedding model before exit". `inillucent_error_take_rows` hands over the rows a statement produced before it failed, as described under the driver's `Error::partial`. `inillucent_buffer_alloc` and `inillucent_buffer_free` give a WebAssembly host memory inside the module to pass strings and bytes in. |

The ABI version is 1.6.0, and `inillucent_abi_version()` returns 1006000. Version 1.1.0 added
`inillucent_open_with_key`, version 1.2.0 added `inillucent_open_with_timeout`, version 1.3.0
added `inillucent_rows_json`, `inillucent_bind_json`, `inillucent_stmt_execute_many`,
`inillucent_py_init`, `inillucent_rows_py`, `inillucent_py_init_params`, `inillucent_py_params`,
`inillucent_stmt_execute_params`, `inillucent_params_free` and `napi_register_module_v1`, and
version 1.4.0 added `inillucent_py_init_threads`, `inillucent_py_stmt_execute` and
`inillucent_py_execute`, version 1.5.0 added `inillucent_release_models` and `inillucent_error_take_rows`, and version 1.6.0
added `inillucent_buffer_alloc` and `inillucent_buffer_free`. A binding written against 1.0.0 finds every symbol it calls.

## Releasing the embedding model before exit

A process that called `embed()` holds ONNX Runtime sessions, and ONNX Runtime has threads and C++
destructors of its own. On macOS a process that exits while a session is loaded could abort with
`mutex lock failed: Invalid argument` and exit code 134, because those destructors ran while a
session's threads were still running. `inillucent_release_models()` drops the loaded embedder and
reranker sessions, joins their threads, and returns. Call it once just before the process exits. It
takes no arguments, can be called when nothing is loaded and in a library built without embedding,
and a later `embed()` loads the model again. The Node package calls it from the `exit` event, and
the Python package registers it with `atexit` when the library has it. A binding for another
language should do the same from its own exit hook.

From 2.8.0 to 2.10.0 a process on macOS that embedded aborted the same way at exit even after this
call, and with no session loaded, because the engine kept a reference to ONNX Runtime's environment
that ONNX Runtime then freed too late. The engine no longer keeps that reference on macOS.

## Building the C library

```bash
cargo build --manifest-path <repo>/Cargo.toml -p inillucent-driver-capi
```

The build writes these files to `target/<profile>/`:

| File | Use |
|---|---|
| `inillucent_driver_capi.dll`, `libinillucent_driver_capi.so`, `libinillucent_driver_capi.dylib` | The shared library a binding loads |
| `inillucent_driver_capi.lib`, `libinillucent_driver_capi.a` | The static library a C or C++ program links |

The header needs only `stdint.h` and `stddef.h`.
