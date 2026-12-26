//! The ONLY module the rest of the editor uses to talk to the OS.
//! Each backend exports:
//!   enter_raw() -> bool           raw mode + alternate screen; false on failure
//!   leave_raw()                   restore terminal (idempotent)
//!   size() -> (rows, cols)        current terminal size (24x80 fallback)
//!   read_key() -> i32             blocks; returns a key event (see keys.rs)
//!   write(&[u8])                  write UTF-8 / ANSI bytes to the terminal

#[cfg(unix)]
mod posix;
#[cfg(unix)]
pub use posix::*;

#[cfg(windows)]
mod windows;
#[cfg(windows)]
pub use windows::*;

/// Restores the terminal when dropped (normal exit or panic unwinding).
pub struct RawGuard;

impl RawGuard {
    pub fn new() -> Option<RawGuard> {
        if enter_raw() {
            Some(RawGuard)
        } else {
            None
        }
    }
}

impl Drop for RawGuard {
    fn drop(&mut self) {
        leave_raw();
    }
}
