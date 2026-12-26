//! Windows console layer (Console API for input, ANSI/VT sequences for output).
//! Needs Windows 10+ (ENABLE_VIRTUAL_TERMINAL_PROCESSING).
use crate::keys::*;
use std::sync::atomic::{AtomicBool, AtomicU16, AtomicU32, AtomicUsize, Ordering};
use windows_sys::Win32::Foundation::HANDLE;
use windows_sys::Win32::Storage::FileSystem::WriteFile;
use windows_sys::Win32::System::Console::{
    GetConsoleMode, GetConsoleOutputCP, GetConsoleScreenBufferInfo, GetStdHandle,
    ReadConsoleInputW, SetConsoleMode, SetConsoleOutputCP, CONSOLE_SCREEN_BUFFER_INFO,
    DISABLE_NEWLINE_AUTO_RETURN, ENABLE_ECHO_INPUT, ENABLE_LINE_INPUT, ENABLE_PROCESSED_INPUT,
    ENABLE_PROCESSED_OUTPUT, ENABLE_VIRTUAL_TERMINAL_PROCESSING, ENABLE_WINDOW_INPUT, INPUT_RECORD,
    KEY_EVENT, STD_INPUT_HANDLE, STD_OUTPUT_HANDLE, WINDOW_BUFFER_SIZE_EVENT,
};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    VK_BACK, VK_DELETE, VK_DOWN, VK_END, VK_ESCAPE, VK_HOME, VK_LEFT, VK_NEXT, VK_PRIOR, VK_RETURN,
    VK_RIGHT, VK_TAB, VK_UP,
};

const CP_UTF8: u32 = 65001;

static IN: AtomicUsize = AtomicUsize::new(0);
static OUT: AtomicUsize = AtomicUsize::new(0);
static IN_MODE: AtomicU32 = AtomicU32::new(0);
static OUT_MODE: AtomicU32 = AtomicU32::new(0);
static OUT_CP: AtomicU32 = AtomicU32::new(0);
static RAW: AtomicBool = AtomicBool::new(false);
static HIGH: AtomicU16 = AtomicU16::new(0); // pending UTF-16 high surrogate

fn h_in() -> HANDLE {
    IN.load(Ordering::Relaxed) as HANDLE
}
fn h_out() -> HANDLE {
    OUT.load(Ordering::Relaxed) as HANDLE
}

pub fn write(mut p: &[u8]) {
    while !p.is_empty() {
        let chunk = p.len().min(32768) as u32;
        let mut w: u32 = 0;
        let ok = unsafe { WriteFile(h_out(), p.as_ptr(), chunk, &mut w, std::ptr::null_mut()) };
        if ok == 0 || w == 0 {
            return;
        }
        p = &p[w as usize..];
    }
}

pub fn leave_raw() {
    if !RAW.swap(false, Ordering::SeqCst) {
        return;
    }
    write(b"\x1b[?25h\x1b[?1049l");
    unsafe {
        SetConsoleMode(h_in(), IN_MODE.load(Ordering::Relaxed));
        SetConsoleMode(h_out(), OUT_MODE.load(Ordering::Relaxed));
        SetConsoleOutputCP(OUT_CP.load(Ordering::Relaxed));
    }
}

pub fn enter_raw() -> bool {
    unsafe {
        let hin = GetStdHandle(STD_INPUT_HANDLE);
        let hout = GetStdHandle(STD_OUTPUT_HANDLE);
        IN.store(hin as usize, Ordering::Relaxed);
        OUT.store(hout as usize, Ordering::Relaxed);

        let (mut in_mode, mut out_mode) = (0u32, 0u32);
        if GetConsoleMode(hin, &mut in_mode) == 0 || GetConsoleMode(hout, &mut out_mode) == 0 {
            return false;
        }
        IN_MODE.store(in_mode, Ordering::Relaxed);
        OUT_MODE.store(out_mode, Ordering::Relaxed);
        OUT_CP.store(GetConsoleOutputCP(), Ordering::Relaxed);

        let mut im = in_mode;
        im &= !(ENABLE_ECHO_INPUT | ENABLE_LINE_INPUT | ENABLE_PROCESSED_INPUT);
        im |= ENABLE_WINDOW_INPUT; // deliver resize events
        if SetConsoleMode(hin, im) == 0 {
            return false;
        }

        let mut om = out_mode
            | ENABLE_PROCESSED_OUTPUT
            | ENABLE_VIRTUAL_TERMINAL_PROCESSING
            | DISABLE_NEWLINE_AUTO_RETURN;
        if SetConsoleMode(hout, om) == 0 {
            om &= !DISABLE_NEWLINE_AUTO_RETURN;
            if SetConsoleMode(hout, om) == 0 {
                SetConsoleMode(hin, in_mode);
                return false;
            }
        }
        SetConsoleOutputCP(CP_UTF8);
    }
    RAW.store(true, Ordering::SeqCst);
    write(b"\x1b[?1049h\x1b[2J\x1b[H");
    true
}

pub fn size() -> (i32, i32) {
    unsafe {
        let mut csbi: CONSOLE_SCREEN_BUFFER_INFO = std::mem::zeroed();
        if GetConsoleScreenBufferInfo(h_out(), &mut csbi) == 0 {
            return (24, 80);
        }
        let w = &csbi.srWindow;
        ((w.Bottom - w.Top + 1) as i32, (w.Right - w.Left + 1) as i32)
    }
}

pub fn read_key() -> i32 {
    loop {
        let mut rec: INPUT_RECORD = unsafe { std::mem::zeroed() };
        let mut n: u32 = 0;
        if unsafe { ReadConsoleInputW(h_in(), &mut rec, 1, &mut n) } == 0 || n == 0 {
            return KEY_EOF;
        }

        if rec.EventType == WINDOW_BUFFER_SIZE_EVENT as u16 {
            return KEY_RESIZE;
        }
        if rec.EventType != KEY_EVENT as u16 {
            continue;
        }
        let k = unsafe { rec.Event.KeyEvent };
        if k.bKeyDown == 0 {
            continue;
        }

        match k.wVirtualKeyCode {
            VK_UP => return KEY_UP,
            VK_DOWN => return KEY_DOWN,
            VK_LEFT => return KEY_LEFT,
            VK_RIGHT => return KEY_RIGHT,
            VK_HOME => return KEY_HOME,
            VK_END => return KEY_END,
            VK_PRIOR => return KEY_PGUP,
            VK_NEXT => return KEY_PGDN,
            VK_DELETE => return KEY_DELETE,
            VK_BACK => return KEY_BACKSPACE,
            VK_RETURN => return KEY_ENTER,
            VK_TAB => return KEY_TAB,
            VK_ESCAPE => return KEY_ESC,
            _ => {}
        }

        // Note: we do NOT filter on Alt: AltGr (needed for @ # { } [ ] on many
        // keyboards, e.g. French AZERTY) is reported as Ctrl+Alt.
        let w = unsafe { k.uChar.UnicodeChar };
        if w == 0 {
            continue; // modifier-only or unmapped key
        }
        if (0xD800..=0xDBFF).contains(&w) {
            HIGH.store(w, Ordering::Relaxed); // wait for the low surrogate
            continue;
        }
        if (0xDC00..=0xDFFF).contains(&w) {
            let high = HIGH.swap(0, Ordering::Relaxed);
            if high == 0 {
                continue;
            }
            return 0x10000 + (((high as i32) - 0xD800) << 10) + ((w as i32) - 0xDC00);
        }
        return w as i32;
    }
}
