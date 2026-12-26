//! Linux / macOS terminal layer (termios + ANSI escapes).
use crate::keys::*;
use std::mem::MaybeUninit;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;

static mut ORIG: MaybeUninit<libc::termios> = MaybeUninit::uninit();
static RAW: AtomicBool = AtomicBool::new(false);
static RESIZED: AtomicBool = AtomicBool::new(false);

fn orig_ptr() -> *mut libc::termios {
    std::ptr::addr_of_mut!(ORIG) as *mut libc::termios
}

// Small input buffer: one read() syscall can serve many keystrokes (pasting).
struct Input {
    buf: [u8; 256],
    pos: usize,
    len: usize,
}
static INPUT: Mutex<Input> = Mutex::new(Input {
    buf: [0; 256],
    pos: 0,
    len: 0,
});

pub fn write(mut p: &[u8]) {
    while !p.is_empty() {
        let w = unsafe { libc::write(libc::STDOUT_FILENO, p.as_ptr() as *const _, p.len()) };
        if w < 0 {
            if std::io::Error::last_os_error().raw_os_error() == Some(libc::EINTR) {
                continue;
            }
            return;
        }
        if w == 0 {
            return;
        }
        p = &p[w as usize..];
    }
}

pub fn leave_raw() {
    if !RAW.swap(false, Ordering::SeqCst) {
        return;
    }
    write(b"\x1b[?25h\x1b[?1049l"); // show cursor, leave alt screen
    unsafe {
        libc::tcsetattr(libc::STDIN_FILENO, libc::TCSAFLUSH, orig_ptr());
    }
}

extern "C" fn on_winch(_: libc::c_int) {
    RESIZED.store(true, Ordering::SeqCst);
}

extern "C" fn on_fatal_signal(sig: libc::c_int) {
    leave_raw();
    unsafe {
        libc::signal(sig, libc::SIG_DFL);
        libc::raise(sig);
    }
}

pub fn enter_raw() -> bool {
    unsafe {
        if libc::isatty(libc::STDIN_FILENO) == 0
            || libc::tcgetattr(libc::STDIN_FILENO, orig_ptr()) != 0
        {
            return false;
        }
        let mut t: libc::termios = *orig_ptr();
        t.c_iflag &= !(libc::BRKINT | libc::ICRNL | libc::INPCK | libc::ISTRIP | libc::IXON);
        t.c_oflag &= !libc::OPOST;
        t.c_cflag |= libc::CS8;
        t.c_lflag &= !(libc::ECHO | libc::ICANON | libc::IEXTEN | libc::ISIG);
        t.c_cc[libc::VMIN] = 1; // block until at least 1 byte: 0% CPU while idle
        t.c_cc[libc::VTIME] = 0;
        if libc::tcsetattr(libc::STDIN_FILENO, libc::TCSAFLUSH, &t) != 0 {
            return false;
        }
        RAW.store(true, Ordering::SeqCst);

        let mut sa: libc::sigaction = std::mem::zeroed();
        libc::sigemptyset(&mut sa.sa_mask);
        sa.sa_flags = 0; // no SA_RESTART: poll() must be interrupted by SIGWINCH
        sa.sa_sigaction = on_winch as usize;
        libc::sigaction(libc::SIGWINCH, &sa, std::ptr::null_mut());
        sa.sa_sigaction = on_fatal_signal as usize;
        libc::sigaction(libc::SIGTERM, &sa, std::ptr::null_mut());
        libc::sigaction(libc::SIGHUP, &sa, std::ptr::null_mut());
    }
    write(b"\x1b[?1049h\x1b[2J\x1b[H"); // alt screen, clear
    true
}

pub fn size() -> (i32, i32) {
    unsafe {
        let mut ws: libc::winsize = std::mem::zeroed();
        if libc::ioctl(libc::STDOUT_FILENO, libc::TIOCGWINSZ, &mut ws) != 0
            || ws.ws_col == 0
            || ws.ws_row == 0
        {
            return (24, 80);
        }
        (ws.ws_row as i32, ws.ws_col as i32)
    }
}

enum Rb {
    Byte(u8),
    Timeout,
    Interrupted,
    Eof,
}

fn read_byte(inp: &mut Input, timeout_ms: i32) -> Rb {
    if inp.pos < inp.len {
        let c = inp.buf[inp.pos];
        inp.pos += 1;
        return Rb::Byte(c);
    }
    let mut pfd = libc::pollfd {
        fd: libc::STDIN_FILENO,
        events: libc::POLLIN,
        revents: 0,
    };
    let r = unsafe { libc::poll(&mut pfd, 1, timeout_ms) };
    if r < 0 {
        return if std::io::Error::last_os_error().raw_os_error() == Some(libc::EINTR) {
            Rb::Interrupted
        } else {
            Rb::Eof
        };
    }
    if r == 0 {
        return Rb::Timeout;
    }
    let n = unsafe {
        libc::read(
            libc::STDIN_FILENO,
            inp.buf.as_mut_ptr() as *mut _,
            inp.buf.len(),
        )
    };
    if n > 0 {
        inp.len = n as usize;
        inp.pos = 1;
        return Rb::Byte(inp.buf[0]);
    }
    if n < 0 && std::io::Error::last_os_error().raw_os_error() == Some(libc::EINTR) {
        return Rb::Interrupted;
    }
    Rb::Eof
}

/// Next byte within 30 ms, or None.
fn next_byte(inp: &mut Input) -> Option<u8> {
    match read_byte(inp, 30) {
        Rb::Byte(b) => Some(b),
        _ => None,
    }
}

fn parse_escape(inp: &mut Input) -> i32 {
    let a = match next_byte(inp) {
        Some(a) => a,
        None => return KEY_ESC, // lone Escape key
    };

    if a == b'[' {
        let mut f = match next_byte(inp) {
            Some(b) => b,
            None => return KEY_NONE,
        };
        let mut num = 0i32;
        let mut semi = false;
        while f < 0x40 {
            // parameter bytes
            if f.is_ascii_digit() {
                if !semi {
                    num = num.saturating_mul(10).saturating_add((f - b'0') as i32);
                }
            } else if f == b';' {
                semi = true; // ignore modifiers (Ctrl/Shift+arrow act as plain arrow)
            }
            f = match next_byte(inp) {
                Some(b) => b,
                None => return KEY_NONE,
            };
        }
        return match f {
            b'A' => KEY_UP,
            b'B' => KEY_DOWN,
            b'C' => KEY_RIGHT,
            b'D' => KEY_LEFT,
            b'H' => KEY_HOME,
            b'F' => KEY_END,
            b'~' => match num {
                1 | 7 => KEY_HOME,
                4 | 8 => KEY_END,
                3 => KEY_DELETE,
                5 => KEY_PGUP,
                6 => KEY_PGDN,
                _ => KEY_NONE,
            },
            _ => KEY_NONE,
        };
    }
    if a == b'O' {
        return match next_byte(inp) {
            Some(b'A') => KEY_UP,
            Some(b'B') => KEY_DOWN,
            Some(b'C') => KEY_RIGHT,
            Some(b'D') => KEY_LEFT,
            Some(b'H') => KEY_HOME,
            Some(b'F') => KEY_END,
            _ => KEY_NONE,
        };
    }
    KEY_NONE // Alt+key etc: not handled yet
}

fn decode_utf8(inp: &mut Input, c: u8) -> i32 {
    let (len, mut cp) = if c & 0xE0 == 0xC0 {
        (1, (c & 0x1F) as i32)
    } else if c & 0xF0 == 0xE0 {
        (2, (c & 0x0F) as i32)
    } else if c & 0xF8 == 0xF0 {
        (3, (c & 0x07) as i32)
    } else {
        return KEY_NONE;
    };
    for _ in 0..len {
        match next_byte(inp) {
            Some(b) if b & 0xC0 == 0x80 => cp = (cp << 6) | (b & 0x3F) as i32,
            _ => return KEY_NONE,
        }
    }
    cp
}

pub fn read_key() -> i32 {
    let mut inp = INPUT.lock().unwrap_or_else(|e| e.into_inner());
    let c;
    loop {
        if RESIZED.swap(false, Ordering::SeqCst) {
            return KEY_RESIZE;
        }
        match read_byte(&mut inp, -1) {
            Rb::Byte(b) => {
                c = b;
                break;
            }
            Rb::Interrupted => continue, // signal: loop re-checks RESIZED
            _ => return KEY_EOF,
        }
    }
    if c == 27 {
        return parse_escape(&mut inp);
    }
    if c == 8 {
        return KEY_BACKSPACE; // Ctrl-H: some terminals send it for Backspace
    }
    if c < 0x80 {
        return c as i32;
    }
    decode_utf8(&mut inp, c)
}
