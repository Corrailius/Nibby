//! Nibblet - minimal terminal text editor.
//! Platform-independent: talks to the OS only through the `platform` module.
mod buffer;
mod keys;
mod platform;

use buffer::Buffer;
use keys::*;

const TABW: i32 = 8;

#[inline]
fn is_cont(c: u8) -> bool {
    c & 0xC0 == 0x80
}

struct Editor {
    b: Buffer,
    cur: usize, // cursor = byte offset in the buffer
    rows: i32,
    cols: i32,
    rowoff: i32,
    coloff: i32,
    goal: i32, // remembered column for up/down (-1 = unset)
    filename: Option<String>,
    dirty: bool,
    crlf: bool, // file used \r\n: preserved on save
    quit_warned: bool,
    msg: String,
    out: Vec<u8>, // reused every frame: one write per frame
}

impl Editor {
    fn new() -> Self {
        Editor {
            b: Buffer::new(),
            cur: 0,
            rows: 24,
            cols: 80,
            rowoff: 0,
            coloff: 0,
            goal: -1,
            filename: None,
            dirty: false,
            crlf: false,
            quit_warned: false,
            msg: String::new(),
            out: Vec::new(),
        }
    }

    #[inline]
    fn at(&self, i: usize) -> u8 {
        self.b.at(i)
    }

    fn set_msg(&mut self, m: &str) {
        self.msg.clear();
        self.msg.extend(m.chars().take(79));
    }

    // ---------- navigation helpers ----------
    fn line_start(&self, mut pos: usize) -> usize {
        while pos > 0 && self.at(pos - 1) != b'\n' {
            pos -= 1;
        }
        pos
    }
    fn line_end(&self, mut pos: usize) -> usize {
        let n = self.b.len();
        while pos < n && self.at(pos) != b'\n' {
            pos += 1;
        }
        pos
    }
    fn prev_char(&self, mut pos: usize) -> usize {
        if pos == 0 {
            return 0;
        }
        pos -= 1;
        while pos > 0 && is_cont(self.at(pos)) {
            pos -= 1;
        }
        pos
    }
    fn next_char(&self, mut pos: usize) -> usize {
        let n = self.b.len();
        if pos >= n {
            return n;
        }
        pos += 1;
        while pos < n && is_cont(self.at(pos)) {
            pos += 1;
        }
        pos
    }
    /// Display column of `pos` on the line beginning at `ls` (tabs expanded).
    /// NOTE: wide chars (CJK/emoji) count as 1 column for now.
    fn disp_col(&self, ls: usize, pos: usize) -> i32 {
        let mut col = 0;
        for i in ls..pos {
            let c = self.at(i);
            if is_cont(c) {
                continue;
            }
            col += if c == b'\t' { TABW - col % TABW } else { 1 };
        }
        col
    }
    fn pos_at_col(&self, ls: usize, goal: i32) -> usize {
        let n = self.b.len();
        let mut i = ls;
        let mut col = 0;
        while i < n && self.at(i) != b'\n' && col < goal {
            let c = self.at(i);
            col += if c == b'\t' { TABW - col % TABW } else { 1 };
            i = self.next_char(i);
        }
        i
    }

    // ---------- rendering ----------
    // TODO: line/offset scans are O(file size) per frame. Fine for small files;
    // replace with a cached line index when you want huge-file support.
    fn render(&mut self) {
        let mut o = std::mem::take(&mut self.out);
        o.clear();

        let cols = self.cols.max(1);
        let textrows = (self.rows - 4).max(1); // title bar + message line + 2 legend rows
        let n = self.b.len();

        let ls = self.line_start(self.cur);
        let mut line = 0;
        for i in 0..ls {
            if self.at(i) == b'\n' {
                line += 1;
            }
        }
        let col = self.disp_col(ls, self.cur);

        if line < self.rowoff {
            self.rowoff = line;
        }
        if line >= self.rowoff + textrows {
            self.rowoff = line - textrows + 1;
        }
        if col < self.coloff {
            self.coloff = col;
        }
        if col >= self.coloff + cols {
            self.coloff = col - cols + 1;
        }

        o.extend_from_slice(b"\x1b[?25l\x1b[H");

        // title bar (top)
        {
            let t = format!(
                "  Nibblet 0.1     {}{}",
                self.filename.as_deref().unwrap_or("New Buffer"),
                if self.dirty { "  Modified" } else { "" }
            );
            let r = format!("Ln {}, Col {}  ", line + 1, col + 1);
            let t: String = t.chars().take(cols as usize).collect();
            let tl = t.chars().count() as i32;
            let rl = r.chars().count() as i32;
            o.extend_from_slice(b"\x1b[7m");
            o.extend_from_slice(t.as_bytes());
            let pad = cols - tl;
            if rl <= pad {
                o.extend(std::iter::repeat(b' ').take((pad - rl) as usize));
                o.extend_from_slice(r.as_bytes());
            } else {
                o.extend(std::iter::repeat(b' ').take(pad as usize));
            }
            o.extend_from_slice(b"\x1b[m\r\n");
        }

        // skip to the first visible line
        let mut pos = 0;
        let mut ln = 0;
        while ln < self.rowoff && pos < n {
            if self.at(pos) == b'\n' {
                ln += 1;
            }
            pos += 1;
        }

        let mut more = true;
        for _ in 0..textrows {
            if more {
                let mut c = 0i32;
                let mut vis = false;
                while pos < n {
                    let ch = self.at(pos);
                    if ch == b'\n' {
                        break;
                    }
                    if is_cont(ch) {
                        // continuation byte of a UTF-8 char
                        if vis {
                            o.push(ch);
                        }
                        pos += 1;
                        continue;
                    }
                    let w = if ch == b'\t' { TABW - c % TABW } else { 1 };
                    let shown = if ch == b'\t' {
                        b' '
                    } else if ch < 32 || ch == 127 {
                        b'?'
                    } else {
                        ch
                    };
                    vis = false;
                    for k in 0..w {
                        let x = c + k;
                        if x >= self.coloff && x < self.coloff + cols {
                            o.push(shown);
                            vis = true;
                        }
                    }
                    c += w;
                    pos += 1;
                }
                if pos < n {
                    pos += 1; // skip '\n'
                } else {
                    more = false;
                }
            }
            o.extend_from_slice(b"\x1b[K\r\n");
        }

        // message line (centered, in brackets, like nano)
        {
            let m: String = if self.msg.is_empty() {
                String::new()
            } else {
                format!("[ {} ]", self.msg)
                    .chars()
                    .take(cols as usize)
                    .collect()
            };
            let ml = m.chars().count() as i32;
            o.extend(std::iter::repeat(b' ').take(((cols - ml) / 2).max(0) as usize));
            if ml > 0 {
                o.extend_from_slice(b"\x1b[7m");
                o.extend_from_slice(m.as_bytes());
                o.extend_from_slice(b"\x1b[m");
            }
            o.extend_from_slice(b"\x1b[K\r\n");
        }

        // shortcut legend (bottom two rows)
        legend(
            &mut o,
            &["^O", "^S", "^X"],
            &["Write Out", "Save", "Exit"],
            cols,
        );
        o.extend_from_slice(b"\x1b[K\r\n");
        legend(
            &mut o,
            &["Home", "End", "PgUp", "PgDn"],
            &["Line Start", "Line End", "Prev Page", "Next Page"],
            cols,
        );
        o.extend_from_slice(b"\x1b[K");

        o.extend_from_slice(
            format!(
                "\x1b[{};{}H\x1b[?25h",
                line - self.rowoff + 2,
                col - self.coloff + 1
            )
            .as_bytes(),
        );

        platform::write(&o); // the single write for this frame
        self.out = o;
    }

    // ---------- file I/O ----------
    fn load_file(&mut self, path: &str) {
        let data = match std::fs::read(path) {
            Ok(d) => d,
            Err(_) => {
                self.set_msg("New file");
                return;
            }
        };
        // detect CRLF from the first line break, then store as plain \n
        if let Some(i) = data.iter().position(|&c| c == b'\n') {
            self.crlf = i > 0 && data[i - 1] == b'\r';
        }
        if self.crlf {
            let mut clean = Vec::with_capacity(data.len());
            for (i, &c) in data.iter().enumerate() {
                if c == b'\r' && data.get(i + 1) == Some(&b'\n') {
                    continue;
                }
                clean.push(c);
            }
            self.b.insert(0, &clean);
        } else {
            self.b.insert(0, &data);
        }
    }

    fn save_file(&mut self) {
        let name = match &self.filename {
            Some(n) => n.clone(),
            None => {
                self.set_msg("No file name: start with  nibblet <file>");
                return;
            }
        };
        // TODO: write to a temp file and rename, so a crash can't corrupt the original
        let n = self.b.len();
        let mut bytes = Vec::with_capacity(n + n / 32);
        for i in 0..n {
            let c = self.at(i);
            if c == b'\n' && self.crlf {
                bytes.push(b'\r');
            }
            bytes.push(c);
        }
        use std::io::Write;
        let res = std::fs::File::create(&name).and_then(|mut f| {
            f.write_all(&bytes)?;
            f.sync_all()
        });
        match res {
            Ok(()) => {
                self.dirty = false;
                self.set_msg("Saved");
            }
            Err(e)
                if e.kind() == std::io::ErrorKind::NotFound
                    || e.kind() == std::io::ErrorKind::PermissionDenied =>
            {
                self.set_msg("Save failed: cannot open file");
            }
            Err(_) => self.set_msg("Save failed: write error"),
        }
    }

    // ---------- editing ----------
    fn insert_bytes(&mut self, s: &[u8]) {
        if self.b.insert(self.cur, s) {
            self.cur += s.len();
            self.dirty = true;
        }
    }

    fn move_lines(&mut self, mut delta: i32) {
        if self.goal < 0 {
            self.goal = self.disp_col(self.line_start(self.cur), self.cur);
        }
        let n = self.b.len();
        while delta < 0 {
            let ls = self.line_start(self.cur);
            if ls == 0 {
                break;
            }
            self.cur = self.line_start(ls - 1);
            delta += 1;
        }
        while delta > 0 {
            let le = self.line_end(self.cur);
            if le >= n {
                break;
            }
            self.cur = le + 1;
            delta -= 1;
        }
        self.cur = self.pos_at_col(self.line_start(self.cur), self.goal);
    }

    /// Returns false when the editor should exit.
    fn handle_key(&mut self, k: i32) -> bool {
        if k == KEY_EOF {
            return false;
        }
        if k == KEY_RESIZE {
            let (r, c) = platform::size();
            self.rows = r;
            self.cols = c;
            return true;
        }
        if k == KEY_NONE {
            return true;
        }

        let vertical = matches!(k, KEY_UP | KEY_DOWN | KEY_PGUP | KEY_PGDN);
        if !vertical {
            self.goal = -1;
        }
        if k != KEY_CTRL_Q && k != KEY_CTRL_X {
            self.quit_warned = false;
        }
        self.msg.clear();
        let page = if self.rows > 6 { self.rows - 5 } else { 1 };

        match k {
            KEY_CTRL_X | KEY_CTRL_Q => {
                if self.dirty && !self.quit_warned {
                    self.set_msg("Unsaved changes! Press Ctrl-X again to exit");
                    self.quit_warned = true;
                    return true;
                }
                return false;
            }
            KEY_CTRL_O | KEY_CTRL_S => self.save_file(),
            KEY_LEFT => self.cur = self.prev_char(self.cur),
            KEY_RIGHT => self.cur = self.next_char(self.cur),
            KEY_UP => self.move_lines(-1),
            KEY_DOWN => self.move_lines(1),
            KEY_PGUP => self.move_lines(-page),
            KEY_PGDN => self.move_lines(page),
            KEY_HOME => self.cur = self.line_start(self.cur),
            KEY_END => self.cur = self.line_end(self.cur),
            KEY_ENTER => self.insert_bytes(b"\n"),
            KEY_TAB => self.insert_bytes(b"\t"),
            KEY_BACKSPACE => {
                if self.cur > 0 {
                    let p = self.prev_char(self.cur);
                    self.b.delete(p, self.cur - p);
                    self.cur = p;
                    self.dirty = true;
                }
            }
            KEY_DELETE => {
                if self.cur < self.b.len() {
                    let nx = self.next_char(self.cur);
                    self.b.delete(self.cur, nx - self.cur);
                    self.dirty = true;
                }
            }
            _ => {
                // printable code point; other Ctrl+key: ignored for now
                if (32..KEY_SPECIAL_BASE).contains(&k) && k != 127 {
                    if let Some(ch) = char::from_u32(k as u32) {
                        let mut tmp = [0u8; 4];
                        let s = ch.encode_utf8(&mut tmp);
                        self.insert_bytes(s.as_bytes());
                    }
                }
            }
        }
        true
    }
}

/// nano-style shortcut row: inverse key, then its label.
fn legend(o: &mut Vec<u8>, keys: &[&str], labels: &[&str], cols: i32) {
    const W: i32 = 18;
    let mut used = 0;
    for (k, l) in keys.iter().zip(labels) {
        if used + W > cols {
            break;
        }
        o.extend_from_slice(b"\x1b[7m");
        o.extend_from_slice(k.as_bytes());
        o.extend_from_slice(b"\x1b[m ");
        o.extend_from_slice(l.as_bytes());
        let pad = W - k.len() as i32 - 1 - l.len() as i32;
        o.extend(std::iter::repeat(b' ').take(pad.max(0) as usize));
        used += W;
    }
}

fn main() {
    let mut e = Editor::new();

    if let Some(path) = std::env::args().nth(1) {
        e.load_file(&path);
        e.filename = Some(path);
    }

    // The guard restores the terminal on normal exit and on panic.
    let _guard = match platform::RawGuard::new() {
        Some(g) => g,
        None => {
            eprintln!("nibblet: needs an interactive terminal");
            std::process::exit(1);
        }
    };
    let (r, c) = platform::size();
    e.rows = r;
    e.cols = c;

    loop {
        e.render();
        if !e.handle_key(platform::read_key()) {
            break;
        }
    }
}
