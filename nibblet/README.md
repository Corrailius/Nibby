# Nibblet (Rust port of Nib)

Keys: arrows / Home / End / PgUp / PgDn, Backspace, Delete, Enter, Tab,
Ctrl-S or Ctrl-O save, Ctrl-X or Ctrl-Q quit (press twice if unsaved).

    cargo build --release
    ./target/release/nibblet notes.txt      # Windows: target\release\nibblet.exe

Layout (mirrors the C++ version):

    src/platform/mod.rs      picks the OS backend; the only OS-facing API
    src/platform/posix.rs    termios + ANSI (libc)
    src/platform/windows.rs  Console API + VT sequences (windows-sys)
    src/keys.rs              key codes
    src/buffer.rs            gap buffer (+ unit tests)
    src/main.rs              editor state, rendering, input handling