//! Reading and writing the bytes the locking protocol locks, on Windows.
//!
//! Invariant: only the bytes in `PENDING_BYTE..PENDING_BYTE + LOCK_BYTES` are
//! ever read or written here, and only after an ordinary read or write of them
//! was refused with `ERROR_LOCK_VIOLATION`. No view outlives the call that made
//! it.
//!
//! **A file written before 2.0.7 can hold a page of data there.** Those
//! releases handed out the page at the one gigabyte mark like any other. A
//! Windows byte range lock is mandatory: a shared lock refuses a write even from
//! the handle that holds it, and an exclusive lock refuses every other handle's
//! read. So a database that had grown past 1 GiB could not be folded or have its
//! rollback journal applied, and every open failed with `disk I/O error`.
//! `VfsFile::pages_under_the_lock_bytes` keeps new data out of the page, and
//! this module reaches the data that is already in it.
//!
//! **Through a mapped view, because Windows does not apply byte range locks to
//! one.** The lock offsets stay where they are, so a process running an older
//! release still excludes this one. A view and an ordinary read of the same
//! local file see the same bytes, because both go through the system cache.
//!
//! Going round the lock is safe because the lock was never about these bytes.
//! The protocol decides who may read or write the *database*, and a caller
//! reaches this module holding the level its operation needs.

use std::fs::File;
use std::io;
use std::os::windows::io::AsRawHandle;

use windows_sys::Win32::Foundation::{CloseHandle, HANDLE};
use windows_sys::Win32::System::Memory::{
    CreateFileMappingW, FlushViewOfFile, MapViewOfFile, UnmapViewOfFile, FILE_MAP_READ,
    FILE_MAP_WRITE, MEMORY_MAPPED_VIEW_ADDRESS, PAGE_READONLY, PAGE_READWRITE,
};

use crate::os::ranges::{LOCK_BYTES, PENDING_BYTE};

/// `ERROR_LOCK_VIOLATION`: the range is locked in a way that refuses the call.
const LOCK_VIOLATION: i32 = 33;

/// What to do with a read or write that a byte range lock refused.
#[derive(Debug, Eq, PartialEq)]
enum Step {
    /// Do this many bytes the ordinary way; they stop before the lock bytes.
    Ordinary(usize),
    /// Do this many bytes through a view; they are all lock bytes.
    Mapped(usize),
    /// The lock that refused the call is not the locking protocol's.
    Refuse,
}

/// Returns the next step for a refused call of `len` bytes at `offset`.
///
/// One step covers one side of a boundary, and the callers' loops ask for the
/// rest, the way they do after any partial read or write.
///
/// @param offset - where the refused call started
/// @param len - how many bytes it asked for
fn next_step(offset: u64, len: usize) -> Step {
    let end = PENDING_BYTE.saturating_add(LOCK_BYTES);
    let upto = |stop: u64| {
        usize::try_from(stop.saturating_sub(offset))
            .unwrap_or(usize::MAX)
            .min(len)
    };
    if offset < PENDING_BYTE && offset.saturating_add(len as u64) > PENDING_BYTE {
        return Step::Ordinary(upto(PENDING_BYTE));
    }
    if (PENDING_BYTE..end).contains(&offset) {
        return Step::Mapped(upto(end));
    }
    Step::Refuse
}

/// Finishes a read that failed, when the lock bytes are why it failed.
///
/// Returns how many bytes were read, which can be fewer than asked for, and
/// zero at the end of the file. Any other failure is returned as it came.
///
/// @param file - the open file
/// @param failure - what the ordinary read answered
/// @param offset - where the read started
/// @param output - where the bytes go
/// @param ordinary - the ordinary read, for the bytes before the lock bytes
pub fn finish_read<T: Copy>(
    file: &File,
    failure: io::Error,
    offset: u64,
    output: &mut [T],
    ordinary: impl FnOnce(&mut [T]) -> io::Result<usize>,
) -> io::Result<usize> {
    const { assert!(std::mem::size_of::<T>() == 1) };
    if failure.raw_os_error() != Some(LOCK_VIOLATION) {
        return Err(failure);
    }
    match next_step(offset, output.len()) {
        Step::Refuse => Err(failure),
        Step::Ordinary(count) => match output.get_mut(..count) {
            Some(part) => ordinary(part),
            None => Err(failure),
        },
        Step::Mapped(count) => {
            let held = super::platform::file_len(file)?.saturating_sub(offset);
            let count = count.min(usize::try_from(held).unwrap_or(usize::MAX));
            if count == 0 {
                return Ok(0);
            }
            let view = LockView::over(file, false)?;
            let from = view.at(offset, count)?;
            // SAFETY: `at` proved that `count` bytes from `from` lie inside the
            // view, `count` is at most `output.len()` elements of one byte
            // each, and `output` is memory Rust owns, so it cannot overlap it.
            unsafe { std::ptr::copy_nonoverlapping(from, output.as_mut_ptr().cast(), count) };
            Ok(count)
        }
    }
}

/// Finishes a write that failed, when the lock bytes are why it failed.
///
/// Returns how many bytes were written, which can be fewer than asked for. Any
/// other failure is returned as it came.
///
/// @param file - the open file
/// @param failure - what the ordinary write answered
/// @param offset - where the write started
/// @param input - the bytes
/// @param ordinary - the ordinary write, for the bytes before the lock bytes
pub fn finish_write(
    file: &File,
    failure: io::Error,
    offset: u64,
    input: &[u8],
    ordinary: impl FnOnce(&[u8]) -> io::Result<usize>,
) -> io::Result<usize> {
    if failure.raw_os_error() != Some(LOCK_VIOLATION) {
        return Err(failure);
    }
    match next_step(offset, input.len()) {
        Step::Refuse => Err(failure),
        Step::Ordinary(count) => match input.get(..count) {
            Some(part) => ordinary(part),
            None => Err(failure),
        },
        Step::Mapped(count) => {
            // A view cannot reach past the end of the file, so a write that
            // extends it makes the room first. Setting the length is not
            // subject to byte range locks.
            let end = offset.saturating_add(count as u64);
            if super::platform::file_len(file)? < end {
                file.set_len(end)?;
            }
            let view = LockView::over(file, true)?;
            let to = view.at(offset, count)?;
            // SAFETY: `at` proved that `count` bytes from `to` lie inside the
            // view, which was mapped writable, `count` is at most
            // `input.len()`, and `input` cannot overlap a view made just above.
            unsafe { std::ptr::copy_nonoverlapping(input.as_ptr(), to, count) };
            view.flush()?;
            Ok(count)
        }
    }
}

/// A view of the lock bytes, or of as many of them as the file holds.
struct LockView {
    /// Where the view starts, which is `PENDING_BYTE` in the file.
    start: *mut u8,
    /// How many bytes of the file the view covers.
    len: usize,
}

impl LockView {
    /// Maps the lock bytes of a file.
    ///
    /// `PENDING_BYTE` is a multiple of the allocation granularity, which is
    /// where Windows needs a view to start.
    ///
    /// @param file - the open file, which must reach past `PENDING_BYTE`
    /// @param writable - whether the view will be written through
    fn over(file: &File, writable: bool) -> io::Result<LockView> {
        let held = super::platform::file_len(file)?.saturating_sub(PENDING_BYTE);
        let len = usize::try_from(held.min(LOCK_BYTES)).unwrap_or(0);
        if len == 0 {
            return Err(io::Error::from(io::ErrorKind::UnexpectedEof));
        }
        let (protection, access) = match writable {
            true => (PAGE_READWRITE, FILE_MAP_READ | FILE_MAP_WRITE),
            false => (PAGE_READONLY, FILE_MAP_READ),
        };
        // SAFETY: the handle is valid for the life of `file`, a null security
        // descriptor and a null name mean "default, unnamed", and a zero size
        // means "as large as the file".
        let mapping = unsafe {
            CreateFileMappingW(
                file.as_raw_handle() as HANDLE,
                std::ptr::null(),
                protection,
                0,
                0,
                std::ptr::null(),
            )
        };
        if mapping.is_null() {
            return Err(io::Error::last_os_error());
        }
        // SAFETY: `mapping` is a valid mapping handle and the range asked for
        // lies inside the file it was made from.
        let view = unsafe {
            MapViewOfFile(
                mapping,
                access,
                (PENDING_BYTE >> 32) as u32,
                (PENDING_BYTE & 0xffff_ffff) as u32,
                len,
            )
        };
        let failure = io::Error::last_os_error();
        // The view keeps the mapping alive, so the handle is closed here.
        // SAFETY: `mapping` was created above and has not been closed.
        unsafe { CloseHandle(mapping) };
        if view.Value.is_null() {
            return Err(failure);
        }
        Ok(LockView {
            start: view.Value.cast(),
            len,
        })
    }

    /// Returns the address of `count` bytes at a file offset, when the view
    /// covers all of them.
    ///
    /// @param offset - the offset in the file
    /// @param count - how many bytes
    fn at(&self, offset: u64, count: usize) -> io::Result<*mut u8> {
        let within = offset
            .checked_sub(PENDING_BYTE)
            .and_then(|within| usize::try_from(within).ok())
            .filter(|within| within.saturating_add(count) <= self.len)
            .ok_or_else(|| io::Error::from(io::ErrorKind::UnexpectedEof))?;
        // SAFETY: `within` is at most `self.len`, so the result is inside the
        // view or one past its end.
        Ok(unsafe { self.start.add(within) })
    }

    /// Hands the view's changed bytes to the file system.
    ///
    /// `FlushFileBuffers`, which is what a sync calls, does not promise to write
    /// bytes changed through a view, so they are handed over here and the sync
    /// that follows the write makes them durable with the rest.
    fn flush(&self) -> io::Result<()> {
        // SAFETY: the view is mapped for the life of `self` and is `len` long.
        match unsafe { FlushViewOfFile(self.start.cast(), self.len) } {
            0 => Err(io::Error::last_os_error()),
            _ => Ok(()),
        }
    }
}

impl Drop for LockView {
    /// Releases the view. One left mapped would refuse a later truncation.
    fn drop(&mut self) {
        // SAFETY: the address came from `MapViewOfFile` and only this value
        // owns it, so it is unmapped once.
        unsafe {
            UnmapViewOfFile(MEMORY_MAPPED_VIEW_ADDRESS {
                Value: self.start.cast(),
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::contract::{FileKind, FileLock, OpenOptions, SyncMode, Vfs, VfsFile};
    use crate::os::OsVfs;
    use crate::path::DbPath;
    use inillucent_base::testing::ScratchDir;

    /// The page size the cases below use, the engine's default.
    const PAGE: usize = 32_768;

    /// Opens a file as a database, so the locking protocol applies to it.
    ///
    /// @param path - the file
    /// @param read_only - whether the handle may write
    fn open(path: &std::path::Path, read_only: bool) -> Box<dyn VfsFile> {
        let options = OpenOptions {
            read_only,
            create: !read_only,
            ..OpenOptions::of_kind(FileKind::MainDb)
        };
        OsVfs::new()
            .open(&DbPath::new(path), options)
            .expect("the file opens")
    }

    /// Makes a file sparse, so a case does not write a gigabyte of zeros.
    ///
    /// A file system that cannot do it only makes the case slower.
    ///
    /// @param path - the file, created when it is not there
    fn sparse(path: &std::path::Path) {
        File::create(path).expect("the file is created");
        let _ = std::process::Command::new("fsutil")
            .args(["sparse", "setflag"])
            .arg(path)
            .output();
    }

    /// Returns a page whose bytes differ from one position to the next.
    ///
    /// @param seed - what tells one page from another
    fn page(seed: usize) -> Vec<u8> {
        (0..PAGE).map(|at| ((at * 7 + seed) % 251) as u8).collect()
    }

    /// Each side of the lock bytes is its own step, and a refusal anywhere else
    /// is somebody else's lock.
    #[test]
    fn a_refused_call_is_cut_at_the_lock_bytes() {
        assert_eq!(next_step(PENDING_BYTE - 100, 4096), Step::Ordinary(100));
        assert_eq!(next_step(PENDING_BYTE, 4096), Step::Mapped(512));
        assert_eq!(next_step(PENDING_BYTE + 500, 4096), Step::Mapped(12));
        assert_eq!(next_step(PENDING_BYTE + 10, 20), Step::Mapped(20));
        assert_eq!(next_step(PENDING_BYTE - 100, 100), Step::Refuse);
        assert_eq!(next_step(PENDING_BYTE + 512, 4096), Step::Refuse);
    }

    /// **The page is written and read at every level a handle can hold**, and a
    /// second handle reads it while the first holds each of them.
    ///
    /// Before this module the write at SHARED and at RESERVED failed with error
    /// 33, and so did the second handle's read beside RESERVED and above.
    #[test]
    fn the_page_is_reached_at_every_lock_level() {
        let scratch = ScratchDir::new("lock-page-levels");
        let path = scratch.path().join("levels.rdb");
        sparse(&path);
        let writer = open(&path, false);
        writer.truncate(PENDING_BYTE + 4 * PAGE as u64).unwrap();
        let reader = open(&path, true);
        let levels = [
            FileLock::None,
            FileLock::Shared,
            FileLock::Reserved,
            FileLock::Exclusive,
        ];
        for (seed, level) in levels.into_iter().enumerate() {
            if level != FileLock::None {
                writer.lock(level).unwrap();
            }
            let wanted = page(seed);
            writer.write_all_at(PENDING_BYTE, &wanted).unwrap();
            writer.sync(SyncMode::Full).unwrap();
            let mut own = vec![0u8; PAGE];
            writer.read_exact_at(PENDING_BYTE, &mut own).unwrap();
            assert!(own == wanted, "the writer reads its page at {level:?}");
            let mut fresh = Vec::new();
            reader
                .read_exact_into(PENDING_BYTE, &mut fresh, PAGE)
                .unwrap();
            assert!(fresh == wanted, "another handle reads it beside {level:?}");
        }
    }

    /// A write that starts before the page and ends after it, as a fold of
    /// neighbouring pages makes, arrives whole.
    #[test]
    fn a_run_of_pages_across_the_lock_bytes_arrives_whole() {
        let scratch = ScratchDir::new("lock-page-run");
        let path = scratch.path().join("run.rdb");
        sparse(&path);
        let writer = open(&path, false);
        writer.lock(FileLock::Exclusive).unwrap();
        let run: Vec<u8> = (0..3).flat_map(page).collect();
        let from = PENDING_BYTE - PAGE as u64;
        writer.write_all_at(from, &run).unwrap();
        assert_eq!(writer.file_size().unwrap(), from + run.len() as u64);
        let mut back = vec![0u8; run.len()];
        writer.read_exact_at(from, &mut back).unwrap();
        assert!(back == run, "the run reads back as it was written");
        writer.unlock(FileLock::None).unwrap();
        drop(writer);
        let plain = open(&path, true);
        back.fill(0);
        plain.read_exact_at(from, &mut back).unwrap();
        assert!(back == run, "the run is in the file with no lock held");
    }

    /// A read that runs off the end of the file inside the lock bytes is short,
    /// and the file can be cut back below them afterwards.
    #[test]
    fn a_file_that_ends_in_the_lock_bytes_reads_short_and_truncates() {
        let scratch = ScratchDir::new("lock-page-short");
        let path = scratch.path().join("short.rdb");
        sparse(&path);
        let writer = open(&path, false);
        writer.lock(FileLock::Exclusive).unwrap();
        writer.write_all_at(PENDING_BYTE, &[9u8; 100]).unwrap();
        assert_eq!(writer.file_size().unwrap(), PENDING_BYTE + 100);
        let mut back = vec![1u8; 200];
        let short = writer.read_exact_at(PENDING_BYTE, &mut back).unwrap_err();
        assert!(
            short.detail().contains("read 100 of 200"),
            "the read says how much there was: {short:?}"
        );
        assert_eq!(back.get(..100), Some(&[9u8; 100][..]));
        assert_eq!(back.get(100..), Some(&[0u8; 100][..]));
        writer.truncate(4096).unwrap();
        assert_eq!(writer.file_size().unwrap(), 4096);
    }
}
