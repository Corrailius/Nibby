//! A key event is an `i32`:
//!   0..=0x10FFFF       -> a Unicode code point (Ctrl+letter arrives as 1..=26)
//!   >= KEY_SPECIAL_BASE -> a special key below
//!   KEY_EOF            -> input closed / error
#![allow(dead_code)]

pub const KEY_EOF: i32 = -1;

pub const KEY_CTRL_O: i32 = 15;
pub const KEY_CTRL_Q: i32 = 17;
pub const KEY_CTRL_S: i32 = 19;
pub const KEY_CTRL_X: i32 = 24;
pub const KEY_TAB: i32 = 9;
pub const KEY_ENTER: i32 = 13;
pub const KEY_ESC: i32 = 27;
pub const KEY_BACKSPACE: i32 = 127;

pub const KEY_SPECIAL_BASE: i32 = 0x110000;
pub const KEY_UP: i32 = KEY_SPECIAL_BASE;
pub const KEY_DOWN: i32 = KEY_SPECIAL_BASE + 1;
pub const KEY_LEFT: i32 = KEY_SPECIAL_BASE + 2;
pub const KEY_RIGHT: i32 = KEY_SPECIAL_BASE + 3;
pub const KEY_HOME: i32 = KEY_SPECIAL_BASE + 4;
pub const KEY_END: i32 = KEY_SPECIAL_BASE + 5;
pub const KEY_PGUP: i32 = KEY_SPECIAL_BASE + 6;
pub const KEY_PGDN: i32 = KEY_SPECIAL_BASE + 7;
pub const KEY_DELETE: i32 = KEY_SPECIAL_BASE + 8;
pub const KEY_RESIZE: i32 = KEY_SPECIAL_BASE + 9;
/// Unrecognised sequence: ignore.
pub const KEY_NONE: i32 = KEY_SPECIAL_BASE + 10;
