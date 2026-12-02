//! How much stack the calling thread has left.
//!
//! Invariant: **[`room`] never reports more stack than the operating system gave the calling
//! thread, and reports no limit at all only where the operating system will not say.** A caller
//! that asks [`has_room`] before it recurses is told no while [`MARGIN`] bytes still remain, so the
//! frames that run between two checks always have somewhere to go.
//!
//! ## Why this exists
//!
//! The engine recurses over the shape of a statement: the parser over nested parentheses and
//! subqueries, the binder over an expression tree and the views and common table expressions a
//! query names, the planner and the executor over the same trees, and the trigger machinery over
//! the writes a trigger makes. Each level costs about 6 KB of native stack. The command line
//! programs run a statement on a thread with 64 MiB, which fits the depth limit of 1,000. A language
//! binding runs a statement on whatever thread its caller owns: Python's main thread on Windows has
//! 2,000,000 bytes, a thread Rust or C starts has 1 MiB, and 350 `OR` terms, 300 nested scalar
//! subqueries or a chain of 600 views ended the process with a stack overflow, which no caller can
//! catch.
//!
//! The limit is a property of the thread, so it is read from the operating system once per thread
//! and kept in a thread local. Asking costs one thread local read and one subtraction.
//!
//! ## Why the `unsafe` is here
//!
//! The bounds of the running thread's stack have no representation in the standard library.
//! `GetCurrentThreadStackLimits` on Windows, `pthread_getattr_np` on Linux and
//! `pthread_get_stackaddr_np` on macOS each write integers into memory this module owns and keep
//! no pointer to it. On musl the main thread's bounds also need `getrlimit` and the thread id
//! from `gettid`; `main_thread_bounds` says why. This file holds those calls and nothing else.

use std::cell::Cell;

/// How many bytes must remain before a recursive step may go one level deeper.
///
/// The frames between two checks are the ones a check does not cover: a function that calls a
/// builtin, formats an error or drops a partly built tree. Measured on the deepest of them, those
/// use well under 64 KB, so 128 KB leaves them twice the room they were seen to need. The
/// operating system's own guard pages at the low end of the stack are inside this margin.
pub const MARGIN: usize = 128 * 1024;

/// The message every refusal made for want of stack carries, so one phrase names the cause in the
/// parser, the binder and the executor.
pub const REFUSAL: &str = "statement nests too deeply for the stack of the calling thread; run it on a thread with a larger stack or flatten the statement";

thread_local! {
    /// The lowest and highest addresses of this thread's stack. `(0, 0)` before the first
    /// question, and `(1, 1)` when the operating system would not say, which leaves every question
    /// answered with a very large room.
    static BOUNDS: Cell<(usize, usize)> = const { Cell::new((0, 0)) };
}

/// Returns an address close to the current top of the calling thread's stack.
///
/// The address of a local is within one frame of the stack pointer, which is the precision a
/// margin of 128 KB needs.
#[inline(always)]
fn stack_pointer() -> usize {
    let marker = 0u8;
    std::ptr::addr_of!(marker) as usize
}

/// Returns how many bytes of stack the calling thread has left.
///
/// Answers `usize::MAX` when the operating system does not report the thread's bounds, and when
/// the address of a local is not inside them. **An address sanitizer can move a local whose
/// address is taken to a fake stack on the heap** (`detect_stack_use_after_return`), so under
/// `-Zsanitizer=address` the marker in [`stack_pointer`] can be anywhere. Subtracting the low
/// bound from such an address answered no room, and the C library's sanitized conformance program
/// had its first open refused with `too_big`. A guard that cannot see the stack then limits
/// nothing, and the sanitized build gets that.
pub fn room() -> usize {
    let (low, high) = BOUNDS.with(|cell| {
        let known = cell.get();
        if known.0 != 0 {
            return known;
        }
        let asked = stack_bounds()
            .filter(|(low, high)| *low != 0 && low < high)
            .unwrap_or((1, 1));
        cell.set(asked);
        asked
    });
    let here = stack_pointer();
    if low == 1 || here < low || here > high {
        return usize::MAX;
    }
    here.saturating_sub(low)
}

/// Builds the error a recursive step returns when [`has_room`] answered false.
///
/// `SQLITE_TOOBIG`, which the driver reports as `too_big`: the statement is valid and its nesting
/// is past what this thread can hold, the same reading as a value past a hard limit.
pub fn refusal() -> crate::DbError {
    crate::DbError::primary(crate::PrimaryCode::TooBig)
        .with_message(REFUSAL)
        .with_detail(REFUSAL)
}

/// Whether the calling thread has more than [`MARGIN`] bytes of stack left.
///
/// A recursive function calls this where it descends and refuses the statement when it answers
/// false.
#[inline]
pub fn has_room() -> bool {
    room() > MARGIN
}

/// Asks the operating system for the lowest and highest addresses of the calling thread's stack.
#[cfg(windows)]
#[allow(unsafe_code)]
fn stack_bounds() -> Option<(usize, usize)> {
    let mut low: usize = 0;
    let mut high: usize = 0;
    // SAFETY: the call writes the two integers it is handed and keeps no pointer to them; both
    // live on this frame for the length of the call.
    unsafe {
        windows_sys::Win32::System::Threading::GetCurrentThreadStackLimits(&mut low, &mut high);
    }
    Some((low, high))
}

/// Asks the operating system for the lowest and highest addresses of the calling thread's stack.
#[cfg(any(target_os = "linux", target_os = "android"))]
#[allow(unsafe_code)]
fn stack_bounds() -> Option<(usize, usize)> {
    // SAFETY: an all zero `pthread_attr_t` is the state `pthread_getattr_np` expects to overwrite.
    let mut attributes: libc::pthread_attr_t = unsafe { std::mem::zeroed() };
    // SAFETY: `pthread_self` names the calling thread, which is alive, and `attributes` is a valid
    // place to write to for the length of the call.
    if unsafe { libc::pthread_getattr_np(libc::pthread_self(), &mut attributes) } != 0 {
        return None;
    }
    let mut address: *mut libc::c_void = std::ptr::null_mut();
    let mut size: libc::size_t = 0;
    // SAFETY: `attributes` was filled by the successful call above, and the two outputs are
    // locals on this frame.
    let answered =
        unsafe { libc::pthread_attr_getstack(&attributes, &mut address, &mut size) } == 0;
    // SAFETY: `attributes` was initialised by `pthread_getattr_np` and is destroyed once.
    unsafe {
        libc::pthread_attr_destroy(&mut attributes);
    }
    let low = address as usize;
    let reported = (low, low.saturating_add(size));
    #[cfg(target_env = "musl")]
    let reported = match is_main_thread() {
        true => main_thread_bounds(reported, stack_limit()),
        false => reported,
    };
    answered.then_some(reported)
}

/// The stack a main thread is taken to have when `RLIMIT_STACK` is unlimited or unreadable.
///
/// Eight MiB, the limit Linux distributions set by default. An unlimited stack grows until it
/// meets another mapping, and where that is cannot be read without parsing `/proc/self/maps`.
#[cfg(any(test, all(target_os = "linux", target_env = "musl")))]
const MAIN_STACK_WHEN_UNLIMITED: usize = 8 << 20;

/// Widens the bounds musl reports for the main thread to the stack the kernel will grow it to.
///
/// **musl answers `pthread_getattr_np` for the main thread with the part of the stack that is
/// mapped so far.** It probes downwards from the top with `mremap` and stops at the first page
/// the kernel has not mapped yet, which at the first statement of a program is a few dozen
/// kilobytes and less than [`MARGIN`]. So [`has_room`] answered no at once, and a statically
/// linked musl program had every statement on its main thread refused with `too_big`, the open
/// included. glibc reads `RLIMIT_STACK` for the main thread instead, so this is musl's alone.
/// The main thread's stack grows on demand up to that limit, which is what this reports.
///
/// **Three quarters of the limit, not all of it.** The kernel counts the program's arguments and
/// environment, which sit above the top musl reports, against the same limit, and `execve`
/// allows them up to a quarter of it. So three quarters is room the thread is sure to have, and
/// the invariant at the top of this file holds. Bounds that are already wider are kept.
///
/// @param reported - the lowest and highest addresses musl reported
/// @param limit - `RLIMIT_STACK` in bytes, or `None` when it is unlimited or could not be read
#[cfg(any(test, all(target_os = "linux", target_env = "musl")))]
fn main_thread_bounds(reported: (usize, usize), limit: Option<usize>) -> (usize, usize) {
    let (low, high) = reported;
    let limit = limit.unwrap_or(MAIN_STACK_WHEN_UNLIMITED);
    let sure = limit.saturating_sub(limit.checked_div(4).unwrap_or(0));
    let wider = high.saturating_sub(sure);
    (low.min(wider).max(1), high)
}

/// Reports whether the calling thread is the process's main thread, whose thread id is the
/// process id.
#[cfg(all(target_os = "linux", target_env = "musl"))]
#[allow(unsafe_code)]
fn is_main_thread() -> bool {
    // SAFETY: `gettid` takes no arguments and only answers the calling thread's id, and
    // `getpid` reads the process id; neither touches memory this program owns.
    let (thread, process) = unsafe { (libc::syscall(libc::SYS_gettid), libc::getpid()) };
    thread == libc::c_long::from(process)
}

/// Returns `RLIMIT_STACK` in bytes, or `None` when it is unlimited or cannot be read.
#[cfg(all(target_os = "linux", target_env = "musl"))]
#[allow(unsafe_code)]
fn stack_limit() -> Option<usize> {
    let mut limit = libc::rlimit {
        rlim_cur: 0,
        rlim_max: 0,
    };
    // SAFETY: `getrlimit` writes one `rlimit` into the structure it is handed, which lives on
    // this frame for the length of the call, and keeps no pointer to it.
    if unsafe { libc::getrlimit(libc::RLIMIT_STACK, &mut limit) } != 0 {
        return None;
    }
    match limit.rlim_cur == libc::RLIM_INFINITY {
        true => None,
        false => usize::try_from(limit.rlim_cur).ok(),
    }
}

/// Asks the operating system for the lowest and highest addresses of the calling thread's stack.
#[cfg(target_os = "macos")]
#[allow(unsafe_code)]
fn stack_bounds() -> Option<(usize, usize)> {
    // SAFETY: `pthread_self` names the calling thread, and both calls only read that thread's
    // recorded stack bounds.
    let (high, size) = unsafe {
        let thread = libc::pthread_self();
        (
            libc::pthread_get_stackaddr_np(thread) as usize,
            libc::pthread_get_stacksize_np(thread),
        )
    };
    high.checked_sub(size).map(|low| (low, high))
}

/// Asks the operating system for the lowest and highest addresses of the calling thread's stack.
///
/// A system this module has no call for answers nothing, which [`room`] reads as no limit.
#[cfg(not(any(
    windows,
    target_os = "linux",
    target_os = "android",
    target_os = "macos",
    target_family = "wasm"
)))]
fn stack_bounds() -> Option<(usize, usize)> {
    None
}

/// Asks the linker where the WebAssembly module's stack lies.
///
/// A WebAssembly module keeps its Rust stack in its own linear memory, below the static data,
/// and `wasm-ld` names both ends with `__stack_low` and `__stack_high`. Answering nothing here
/// would leave the guard limiting nothing, and a statement that nests past the stack would then
/// trap the whole module with an out of bounds access instead of being refused with `too_big`.
/// The stack is placed first in memory, so its low end is address 0, and [`room`] reads a low end
/// of 0 or 1 as "not known". It is raised to 1024, which under-reports the room by one kilobyte.
#[cfg(target_family = "wasm")]
#[allow(unsafe_code)]
fn stack_bounds() -> Option<(usize, usize)> {
    extern "C" {
        static __stack_low: u8;
        static __stack_high: u8;
    }
    // Only the addresses of the two linker symbols are taken, which needs no
    // `unsafe`; neither symbol is read.
    let low = std::ptr::addr_of!(__stack_low) as usize;
    let high = std::ptr::addr_of!(__stack_high) as usize;
    Some((low.max(1024), high))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Recurses until [`has_room`] says no and returns how deep it got.
    ///
    /// @param depth - the levels so far
    fn descend(depth: usize) -> usize {
        if !has_room() {
            return depth;
        }
        let padding = [depth as u8; 512];
        let reached = descend(depth + 1);
        std::hint::black_box(&padding);
        reached
    }

    /// A thread asked for a stack of 1 MiB reports room near that, and a recursion that asks
    /// [`has_room`] stops before it overflows.
    ///
    /// **Linux gives such a thread about 2 MiB.** glibc rounds the request up and adds the
    /// thread's static TLS, and the first Linux run of this test reported 2,092,175 bytes, so the
    /// bound is 4 MiB and the depth is checked against the room the thread reported.
    #[test]
    fn a_small_thread_runs_out_of_room_before_it_overflows() {
        let reached = std::thread::Builder::new()
            .stack_size(1 << 20)
            .spawn(|| {
                let at_start = room();
                (at_start, descend(0))
            })
            .expect("the thread starts")
            .join()
            .expect("the thread finished");
        let (at_start, depth) = reached;
        assert!(at_start <= (4 << 20), "room at the start was {at_start}");
        assert!(at_start > MARGIN, "room at the start was {at_start}");
        // The room minus the margin, in frames of at least 512 bytes.
        let most = (at_start - MARGIN) / 512;
        assert!(
            depth > 100 && depth <= most,
            "descended {depth} levels of at most {most}"
        );
    }

    /// A main thread musl reported with a few dozen kilobytes mapped is given three quarters of
    /// its stack limit, and the top it reported is kept.
    #[test]
    fn a_main_thread_is_given_three_quarters_of_its_limit() {
        let high = 0x7fff_0000_0000usize;
        let mapped = (high - (40 << 10), high);
        assert_eq!(
            main_thread_bounds(mapped, Some(8 << 20)),
            (high - (6 << 20), high)
        );
        assert_eq!(
            main_thread_bounds(mapped, Some(64 << 20)),
            (high - (48 << 20), high)
        );
    }

    /// An unlimited or unreadable stack limit is read as eight MiB, and bounds already wider
    /// than the limit allows are kept as reported.
    #[test]
    fn an_unlimited_main_thread_gets_eight_mib_and_wide_bounds_stay() {
        let high = 0x7fff_0000_0000usize;
        let mapped = (high - (40 << 10), high);
        assert_eq!(main_thread_bounds(mapped, None), (high - (6 << 20), high));
        let wide = (high - (16 << 20), high);
        assert_eq!(main_thread_bounds(wide, Some(8 << 20)), wide);
    }

    /// A limit larger than the address of the top cannot put the low end at zero, which
    /// [`room`] would read as bounds the operating system did not give.
    #[test]
    fn a_limit_past_address_zero_stops_at_one() {
        assert_eq!(main_thread_bounds((4096, 8192), Some(1 << 30)), (1, 8192));
    }

    /// A thread with a larger stack reports more room, so the answer follows the thread.
    #[test]
    fn a_larger_thread_reports_more_room() {
        let big = std::thread::Builder::new()
            .stack_size(16 << 20)
            .spawn(room)
            .expect("the thread starts")
            .join()
            .expect("the thread finished");
        assert!(big > (8 << 20), "room on a 16 MiB thread was {big}");
    }
}
