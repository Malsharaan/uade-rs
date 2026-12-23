//! Messages, control keys and Ctrl-C interruption.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, Receiver};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Key { Char(char), Up, Down, Left, Right }

static INTERRUPTED: AtomicBool = AtomicBool::new(false);

/// True after a first Ctrl-C; a second one stops the program immediately.
pub fn interrupted() -> bool {
    INTERRUPTED.load(Ordering::Relaxed)
}

/// Where messages meant for the user go.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Out { Stdout, Stderr, Quiet }

impl Out {
    pub fn print(self, s: &str) {
        use std::io::Write;
        // A closed output ("| head") must not interrupt playback.
        let _ = match self {
            Out::Stdout => {
                let mut o = std::io::stdout();
                o.write_all(s.as_bytes()).and_then(|_| o.flush())
            }
            Out::Stderr => std::io::stderr().write_all(s.as_bytes()),
            Out::Quiet => Ok(()),
        };
    }
}

/// Terminal keys; `None` if there is no terminal.
pub struct Terminal {
    keys: Receiver<Key>,
    _raw: sys::Raw,
}

impl Terminal {
    pub fn open() -> Option<Terminal> {
        let (tx, keys) = channel();
        let (raw, mut read) = sys::open()?;
        std::thread::Builder::new()
            .name("keys".into())
            .spawn(move || while let Some(k) = read() {
                if tx.send(k).is_err() {
                    break;
                }
            })
            .ok()?;
        Some(Terminal { keys, _raw: raw })
    }

    pub fn poll(&self) -> Option<Key> {
        self.keys.try_recv().ok()
    }

    /// Waits for a key or an interruption.
    pub fn wait(&self) {
        use std::sync::mpsc::RecvTimeoutError::Timeout;
        while !interrupted() && self.keys.recv_timeout(std::time::Duration::from_millis(100)) == Err(Timeout) {}
    }
}

pub use sys::catch_interrupt;

#[cfg(windows)]
mod sys {
    use super::{Key, Ordering, INTERRUPTED};
    use std::fs::File;
    use std::os::windows::io::AsRawHandle;

    pub struct Raw;

    /// INPUT_RECORD, reduced to its keyboard variant.
    #[repr(C)]
    #[derive(Default)]
    struct Input {
        kind: u16,
        down: i32,
        repeat: u16,
        vk: u16,
        scan: u16,
        ch: u16,
        control: u32,
    }

    #[link(name = "kernel32")]
    extern "system" {
        fn GetConsoleMode(h: *mut std::ffi::c_void, mode: *mut u32) -> i32;
        fn ReadConsoleInputW(h: *mut std::ffi::c_void, rec: *mut Input, n: u32, read: *mut u32) -> i32;
        fn SetConsoleCtrlHandler(f: extern "system" fn(u32) -> i32, add: i32) -> i32;
    }

    pub fn open() -> Option<(Raw, impl FnMut() -> Option<Key> + Send)> {
        // CONIN$ refers to the console even if standard input is redirected.
        let con = File::options().read(true).write(true).open("CONIN$").ok()?;
        let mut mode = 0;
        // SAFETY: the handle is valid as long as `con` exists.
        if unsafe { GetConsoleMode(con.as_raw_handle(), &mut mode) } == 0 {
            return None;
        }
        Some((Raw, move || loop {
            let (mut r, mut n) = (Input::default(), 0);
            // SAFETY: `Input` has the size and alignment of INPUT_RECORD.
            if unsafe { ReadConsoleInputW(con.as_raw_handle(), &mut r, 1, &mut n) } == 0 || n == 0 {
                return None;
            }
            if r.kind != 1 || r.down == 0 {
                continue;
            }
            match r.vk {
                0x25 => return Some(Key::Left),
                0x26 => return Some(Key::Up),
                0x27 => return Some(Key::Right),
                0x28 => return Some(Key::Down),
                _ => {}
            }
            match char::from_u32(r.ch as u32) {
                Some('\r') => return Some(Key::Char('\n')),
                Some(c) if c != '\0' => return Some(Key::Char(c)),
                _ => {}
            }
        }))
    }

    extern "system" fn on_ctrl(event: u32) -> i32 {
        // 0 and 1: Ctrl-C and Ctrl-Break. Returning 0 lets Windows kill the program.
        (event <= 1 && !INTERRUPTED.swap(true, Ordering::Relaxed)) as i32
    }

    pub fn catch_interrupt() {
        // SAFETY: the function only touches an atomic boolean.
        unsafe { SetConsoleCtrlHandler(on_ctrl, 1) };
    }

    #[cfg(test)]
    #[test]
    fn input_record_layout() {
        assert_eq!(size_of::<Input>(), 20);
    }
}

#[cfg(unix)]
mod sys {
    use super::{decode, Key, Ordering, INTERRUPTED};
    use std::ffi::c_int;
    use std::fs::File;
    use std::io::Read;
    use std::process::{Command, Stdio};

    /// Original terminal settings, restored on close.
    pub struct Raw(String);

    // `stty` avoids depending on each system's termios structure.
    fn stty(args: &[&str]) -> Option<String> {
        let tty = File::open("/dev/tty").ok()?;
        let o = Command::new("stty").args(args).stdin(tty).stderr(Stdio::null()).output().ok()?;
        o.status.success().then(|| String::from_utf8_lossy(&o.stdout).trim().to_string())
    }

    impl Drop for Raw {
        fn drop(&mut self) {
            stty(&[&self.0]);
        }
    }

    pub fn open() -> Option<(Raw, impl FnMut() -> Option<Key> + Send)> {
        let mut tty = File::open("/dev/tty").ok()?;
        let raw = Raw(stty(&["-g"])?);
        stty(&["-icanon", "-echo", "min", "1", "time", "0"])?;
        let mut next = move || {
            let mut b = [0];
            match tty.read(&mut b) {
                Ok(1) => Some(b[0]),
                _ => None,
            }
        };
        Some((raw, move || decode(&mut next)))
    }

    extern "C" {
        fn signal(sig: c_int, handler: usize) -> usize;
    }

    extern "C" fn on_signal(sig: c_int) {
        INTERRUPTED.store(true, Ordering::Relaxed);
        // SAFETY: signal() is allowed in a handler; 0 = SIG_DFL.
        unsafe { signal(sig, 0) };
    }

    pub fn catch_interrupt() {
        // SAFETY: SIGINT (2) and SIGTERM (15); the handler only does safe operations.
        unsafe {
            signal(2, on_signal as extern "C" fn(c_int) as usize);
            signal(15, on_signal as extern "C" fn(c_int) as usize);
        }
    }
}

/// Decodes the keys of a Unix terminal, including ESC [ sequences.
#[cfg(any(unix, test))]
fn decode(next: &mut dyn FnMut() -> Option<u8>) -> Option<Key> {
    loop {
        match next()? {
            0x1b => match next()? {
                b'[' | b'O' => match next()? {
                    b'A' => return Some(Key::Up),
                    b'B' => return Some(Key::Down),
                    b'C' => return Some(Key::Right),
                    b'D' => return Some(Key::Left),
                    // Unknown sequence: skip to its last byte.
                    mut c => while !(0x40..=0x7e).contains(&c) {
                        c = next()?;
                    },
                },
                c => return Some(Key::Char(c as char)),
            },
            c if c < 128 => return Some(Key::Char(c as char)),
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn escape_sequences() {
        let mut bytes = b"q\x1b[A\x1b[15~\x1b[D\xc3\xa9\n".iter().copied();
        let mut next = || bytes.next();
        let mut keys = Vec::new();
        while let Some(k) = decode(&mut next) {
            keys.push(k);
        }
        assert_eq!(keys, [Key::Char('q'), Key::Up, Key::Left, Key::Char('\n')]);
    }
}
