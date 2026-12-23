//! Protocol between the Amiga sound core ("score"), the emulator and the frontend (port of uade.c).

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::Arc;
use std::thread::JoinHandle;

use crate::data::from_latin1 as latin1;

use super::write_audio::WriteAudio;
use super::{decode, memory, Core, FilterModel, Resampler, Stop};

const MODULE_ADDR: u32 = 0x100;
const MODULE_LEN: u32 = 0x104;
const PLAYER_ADDR_PTR: u32 = 0x108;
const RELOC_ADDR: u32 = 0x10c;
const USER_STACK_PTR: u32 = 0x110;
const SUPER_STACK_PTR: u32 = 0x114;
const FORCE: u32 = 0x118;
const SET_SUBSONG: u32 = 0x11c;
const SUBSONG: u32 = 0x120;
const NTSC: u32 = 0x124;
const MODULE_NAME_PTR: u32 = 0x128;
const HAVE_SONGEND: u32 = 0x12c;
const POSTPAUSE: u32 = 0x180;
const PREPAUSE: u32 = 0x184;
const EXEC_DEBUG: u32 = 0x18c;
const MODULECHANGE: u32 = 0x198;
const INPUT_MSG: u32 = 0x200;
const SCORE_INPUT_MSG: u32 = 0x300;
const MODULE_NAME_ADDR: u32 = 0x400;
const SCORE_ADDR: u32 = 0x1000;
const USER_STACK: u32 = 0x8500;
const SUPER_STACK: u32 = 0x8f00;
const PLAYER_ADDR: u32 = 0x9000;

const HIGHMEM: u32 = memory::CHIP_SIZE as u32;
const DEDUP_MAX: usize = 180_000;

/// Commands sent to the core; they are only read while it holds the token.
pub enum Command {
    ChangeSubsong(i32),
    SetSubsong(i32),
    Filter(FilterModel, u32),
    IgnoreCheck,
    Frequency(u32),
    MuteMask(u32),
    PlayerOption(Vec<u8>),
    Resampling(Resampler),
    WriteAudio(String),
    SpeedHack,
    Read(usize),
    Ntsc,
    SongEndNotPossible,
    TextScope,
    Token,
}

pub enum Event {
    Data(Vec<i16>),
    SongEnd { happy: bool, tail_bytes: usize, reason: String },
    SubsongInfo { min: i32, max: i32, cur: i32 },
    PlayerName(Vec<u8>),
    ModuleName(Vec<u8>),
    FormatName(Vec<u8>),
    Message(String),
    /// Core measurements, formatted as a Python dictionary.
    Log(String),
    FileRequest(Vec<u8>),
    Token,
    /// The emulation thread ended abnormally.
    Died,
}

pub struct Song<'a> {
    pub score: &'a [u8],
    pub player: &'a [u8],
    pub player_name: &'a [u8],
    /// `None` for a "custom" module: the player is then the module itself.
    pub module: Option<&'a [u8]>,
    pub module_name: &'a [u8],
}

/// The frontend's handle on the emulation thread.
pub struct Handle {
    commands: Sender<Command>,
    pub events: Receiver<Event>,
    files: Sender<Option<Vec<u8>>>,
    quit: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl Handle {
    pub fn send(&self, c: Command) {
        let _ = self.commands.send(c);
    }

    pub fn reply_file(&self, data: Option<Vec<u8>>) {
        let _ = self.files.send(data);
    }
}

impl Drop for Handle {
    fn drop(&mut self) {
        // The core is emulating, or waiting for a command or a file.
        self.quit.store(true, Ordering::Relaxed);
        self.commands = channel().0;
        self.files = channel().0;
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

/// Loads a song and starts emulating it.
pub fn spawn(song: &Song) -> Result<Handle, String> {
    let (ctx, crx) = channel();
    let (etx, erx) = channel();
    let (ftx, frx) = channel();
    let quit = Arc::new(AtomicBool::new(false));
    let mut core = Core {
        ops: decode::build_table(),
        cpu: Default::default(),
        mem: memory::Memory::new(),
        custom: Default::default(),
        cia: Default::default(),
        audio: Default::default(),
        sndbuf: Vec::new(),
        bytes_per_second: 0,
        time_critical: false,
        speed_hack: false,
        stop: None,
        commands: crx,
        events: etx,
        files: frx,
        quit: quit.clone(),
        text_scope: false,
        start_logged: false,
        read_size: 0,
        audio_output: false,
        slow_warned: false,
        audio_skip: 0,
        old_led: false,
        ep_options: Vec::new(),
        cached_file: None,
        dedup: Default::default(),
    };
    core.load_song(song)?;
    let thread = std::thread::Builder::new()
        .name("uadecore".into())
        .spawn(move || {
            let events = core.events.clone();
            let run = std::panic::AssertUnwindSafe(move || {
                core.cpu_reset();
                core.custom_reset();
                core.old_led = core.cia.led;
                core.handle_r_state();
                if core.stop.is_none() {
                    core.run();
                }
            });
            if std::panic::catch_unwind(run).is_err() {
                let _ = events.send(Event::Died);
            }
        })
        .map_err(|e| e.to_string())?;
    Ok(Handle { commands: ctx, events: erx, files: ftx, quit, thread: Some(thread) })
}

fn be32(d: &[u8], i: usize) -> Option<u32> {
    Some(u32::from_be_bytes(d.get(i * 4..i * 4 + 4)?.try_into().unwrap()))
}

/// Size in memory of an AmigaDOS executable (sum of its hunks).
fn reloc_size(d: &[u8]) -> Option<u32> {
    if be32(d, 0)? != 0x3f3 || be32(d, 1)? != 0 {
        return None;
    }
    let hunks = be32(d, 2)? & 0xffff;
    let mut size = 0u32;
    for i in 0..hunks as usize {
        size = size.wrapping_add(4 * (be32(d, 5 + i)? & 0xff_ffff));
    }
    (size > 0 && size < HIGHMEM).then_some(size)
}

impl Core {
    fn put(&mut self, a: u32, v: u32) {
        if self.valid_address(a, 4) {
            self.write_bytes(a, &v.to_be_bytes());
        }
    }

    fn get(&self, a: u32) -> u32 {
        be32(self.bytes(a, 4), 0).unwrap_or(0)
    }

    pub fn debug(&self, msg: String) {
        let _ = self.events.send(Event::Message(msg));
    }

    fn load_song(&mut self, song: &Song) -> Result<(), String> {
        self.put(HAVE_SONGEND, 1);
        self.put(EXEC_DEBUG, 0);
        self.put(MODULECHANGE, 0);
        let copy = |core: &mut Core, dst: u32, data: &[u8]| {
            let ok = !data.is_empty() && dst < HIGHMEM && data.len() <= (HIGHMEM - dst) as usize;
            if ok {
                core.write_bytes(dst, data);
            }
            ok
        };
        if !copy(self, PLAYER_ADDR, song.player) {
            return Err("the eagleplayer does not fit into Amiga memory".into());
        }
        self.put(PLAYER_ADDR_PTR, PLAYER_ADDR);
        let len = reloc_size(song.player).ok_or("the eagleplayer is not a valid Amiga executable")?;
        let reloc = ((PLAYER_ADDR + song.player.len() as u32) & 0x7fff_f000) + 0x4000;
        let modaddr = ((reloc + len) & 0x7fff_f000) + 0x2000;
        self.put(RELOC_ADDR, reloc);
        self.put(MODULE_ADDR, modaddr);
        let name = if let Some(m) = song.module {
            if !copy(self, modaddr, m) {
                return Err("the module does not fit into Amiga memory".into());
            }
            self.put(MODULE_LEN, m.len() as u32);
            song.module_name
        } else {
            song.player_name
        };
        self.write_bytes(MODULE_NAME_ADDR, &name[..name.len().min(1023)]);
        self.put(MODULE_NAME_PTR, MODULE_NAME_ADDR);
        if !copy(self, SCORE_ADDR, song.score) {
            return Err("invalid sound core".into());
        }
        self.cpu.r[15] = SCORE_ADDR;
        self.setpc(SCORE_ADDR);
        for a in [FORCE, SET_SUBSONG, SUBSONG, NTSC, PREPAUSE, POSTPAUSE, SCORE_INPUT_MSG] {
            self.put(a, 0);
        }
        self.put(USER_STACK_PTR, USER_STACK);
        self.put(SUPER_STACK_PTR, SUPER_STACK);
        self.set_frequency(44100);
        Ok(())
    }

    fn set_frequency(&mut self, rate: u32) {
        self.bytes_per_second = 4 * rate as usize;
        self.audio_set_rate(rate);
        self.sndbuf.clear();
    }

    // ----- to the frontend ----------------------------------------------------

    pub fn song_end(&mut self, reason: &str, kill: bool) {
        let _ = self.events.send(Event::SongEnd {
            happy: !kill,
            tail_bytes: self.sndbuf.len() * 2,
            reason: reason.to_string(),
        });
        // The client may be waiting for its first block: output must start.
        self.audio_output = true;
    }

    pub fn check_sound_buffers(&mut self) {
        if self.quit.load(Ordering::Relaxed) {
            self.stop = Some(Stop::Quit);
        }
        if self.stop.is_some() {
            self.sndbuf.clear();
            return;
        }
        let bytes = self.sndbuf.len() * 2;
        if !self.audio_output {
            self.audio_skip += bytes;
            if !self.slow_warned && self.audio_skip >= self.bytes_per_second * 600 {
                self.slow_warned = true;
                self.debug("Warning: slow audio output start".into());
            }
            self.sndbuf.clear();
            return;
        }
        if !self.start_logged {
            self.start_logged = true;
            let t = self.audio_skip as f64 / self.bytes_per_second as f64;
            let _ = self.events.send(Event::Log(format!("{{'uadecore:audio_start_time': {t:.2}}}")));
        }
        if bytes == self.read_size {
            if self.old_led != self.cia.led {
                self.old_led = self.cia.led;
                self.debug(format!("LED is {}", if self.cia.led { "ON" } else { "OFF" }));
            }
            let data = std::mem::replace(&mut self.sndbuf, Vec::with_capacity(bytes / 2));
            let _ = self.events.send(Event::Data(data));
            self.read_size = 0;
            let _ = self.events.send(Event::Token);
            self.handle_r_state();
            self.sndbuf.clear();
        }
    }

    /// Handles frontend commands until it gives the token back.
    pub fn handle_r_state(&mut self) {
        loop {
            let Ok(cmd) = self.commands.recv() else {
                self.stop = Some(Stop::Quit);
                return;
            };
            match cmd {
                Command::Token => return,
                Command::ChangeSubsong(n) => {
                    self.put(SUBSONG, n as u32);
                    self.put(SCORE_INPUT_MSG, 1);
                    self.sndbuf.clear();
                }
                Command::SetSubsong(n) => {
                    self.put(SET_SUBSONG, 1);
                    self.put(SUBSONG, n as u32);
                }
                Command::Filter(m, force) => self.audio_set_filter(m, force),
                Command::IgnoreCheck => self.put(FORCE, 1),
                Command::Frequency(f) => self.set_frequency(f),
                Command::MuteMask(m) => self.audio.mutemask = m,
                Command::PlayerOption(o) => {
                    if self.ep_options.len() + o.len() < 256 {
                        self.ep_options.extend_from_slice(&o);
                        self.ep_options.push(0);
                    } else {
                        self.debug(format!("Warning: uade eagleplayer option overflow: {}", latin1(&o)));
                    }
                }
                Command::Resampling(r) => self.audio.resampler = r,
                Command::WriteAudio(name) => match WriteAudio::create(&name) {
                    Ok(w) => self.audio.writer = Some(w),
                    Err(e) => self.debug(format!("Can not open {} to write audio: {}", name, e)),
                },
                Command::SpeedHack => {
                    self.speed_hack = true;
                    self.time_critical = true;
                }
                Command::Read(n) => self.read_size = n,
                Command::Ntsc => self.put(NTSC, 1),
                Command::TextScope => self.text_scope = true,
                Command::SongEndNotPossible => self.put(HAVE_SONGEND, 0),
            }
        }
    }

    // ----- messages from the Amiga --------------------------------------------

    /// Zero-terminated string, limited to `max` bytes.
    fn cstring(&self, a: u32, max: usize) -> Vec<u8> {
        let b = self.bytes(a, max);
        b[..b.iter().position(|&c| c == 0).unwrap_or(b.len())].to_vec()
    }

    /// String whose address is given by the Amiga; `None` if it leaves memory.
    fn pointed_string(&self, a: u32) -> Option<Vec<u8>> {
        if !self.valid_address(a, 1) {
            return None;
        }
        Some(self.cstring(a, memory::CHIP_SIZE))
    }

    fn request_file(&mut self, name: &[u8]) -> Option<Vec<u8>> {
        if self.cached_file.as_ref().map_or(true, |(n, _)| n != name) {
            let _ = self.events.send(Event::FileRequest(name.to_vec()));
            let data = match self.files.recv() {
                Ok(d) => d,
                Err(_) => {
                    self.stop = Some(Stop::Quit);
                    None
                }
            };
            self.cached_file = Some((name.to_vec(), data));
        }
        self.cached_file.as_ref().unwrap().1.clone()
    }

    fn safe_copy(&mut self, dst: u32, data: &[u8]) -> u32 {
        if dst >= HIGHMEM || data.len() > (HIGHMEM - dst) as usize {
            return 0;
        }
        self.write_bytes(dst, data);
        data.len() as u32
    }

    pub fn get_amiga_message(&mut self) {
        let arg = |c: &Core, n: u32| c.get(INPUT_MSG + 4 + 4 * n);
        let msg = self.get(INPUT_MSG);
        match msg {
            2 => self.song_end("player", false),
            3 | 4 | 11 => {
                let s = self.cstring(0x204, 255);
                let _ = self.events.send(match msg {
                    3 => Event::PlayerName(s),
                    4 => Event::ModuleName(s),
                    _ => Event::FormatName(s),
                });
            }
            5 => {
                let (min, mut max, cur) = (arg(self, 0) as i32, arg(self, 1) as i32, arg(self, 2) as i32);
                if (max as u32) < min as u32 || cur as u32 > (max as u32).max(min as u32) {
                    self.debug(format!(
                        "Odd subsongs. Eagleplayer reported (min, cur, max) == ({}, {}, {})", min, cur, max));
                    max = (max as u32).max(min as u32).max(cur as u32) as i32;
                }
                let _ = self.events.send(Event::SubsongInfo { min, max, cur });
            }
            6 => self.song_end("module check failed", true),
            7 => self.song_end("score crashed", true),
            8 => self.song_end("score died", true),
            9 => self.debug(latin1(&self.cstring(0x204, 255))),
            12 => self.msg_load(),
            13 => self.msg_read(),
            14 => self.msg_filesize(),
            15 => self.time_critical = arg(self, 0) != 0,
            16 => self.msg_get_info(),
            17 => self.audio_output = true,
            18 => self.debug("Test message 18".into()),
            20 => self.put(0x204, 0), // state detection: disabled in the sound core
            21 => self.debug(format!("score log: {}", latin1(&self.cstring(0x204, 255)))),
            22 => self.debug(format!("{}: 0x{:x}", latin1(&self.cstring(0x208, 255)), arg(self, 0))),
            23 => self.debug(format!("{}: 0x{:x} {}", latin1(&self.cstring(0x20c, 255)), arg(self, 0), arg(self, 1) as i32)),
            24 => {
                // Loop detection: 1 if this position has already been met.
                let size = arg(self, 0);
                if size > 64 {
                    return self.debug(format!("Invalid song end helper size: {}", size));
                }
                if size == 0 {
                    self.dedup.clear();
                }
                let seen = if self.dedup.len() >= DEDUP_MAX {
                    false
                } else {
                    let key = self.bytes(0x208, size as usize).to_vec();
                    !self.dedup.insert(key)
                };
                self.put(0x204, seen as u32);
            }
            _ => self.debug(format!("Unknown message from score ({})", msg)),
        }
    }

    fn msg_load(&mut self) {
        let Some(name) = self.pointed_string(self.get(0x204)) else {
            return self.debug("Load name in invalid address range.".into());
        };
        let shown = latin1(&name);
        let Some(data) = self.request_file(&name) else {
            return self.debug(format!("load: file not found: {}", shown));
        };
        let dst = self.get(0x208);
        let len = self.safe_copy(dst, &data);
        if len == 0 && !data.is_empty() {
            self.debug("load: too long a file to copy".into());
        }
        self.put(0x20c, len);
        self.debug(format!("load: {} ptr 0x{:x} size 0x{:x}", shown, dst, len));
    }

    fn msg_read(&mut self) {
        let Some(name) = self.pointed_string(self.get(0x204)) else {
            return self.debug("Read name in invalid address range.".into());
        };
        let shown = latin1(&name);
        let mut n = 0;
        if let Some(data) = self.request_file(&name) {
            let (dst, off, len) = (self.get(0x208), self.get(0x20c) as usize, self.get(0x210) as usize);
            if off >= data.len() {
                self.debug("read: file offset over the file end".into());
            } else {
                n = self.safe_copy(dst, &data[off..(off + len).min(data.len())]);
            }
            self.debug(format!("read: {} dst 0x{:x} off 0x{:x} len 0x{:x} bytesread 0x{:x}", shown, dst, off, len, n));
        } else {
            self.debug(format!("read: file not found: {}", shown));
        }
        self.put(0x214, n);
    }

    fn msg_filesize(&mut self) {
        let Some(name) = self.pointed_string(self.get(0x204)) else {
            return self.debug("Filesize name in invalid address range.".into());
        };
        let shown = latin1(&name);
        let (len, found) = match self.request_file(&name) {
            Some(d) => (d.len() as u32, true),
            None => (0, false),
        };
        self.debug(if found {
            format!("filesize: file {} res 0x{:x}", shown, len)
        } else {
            format!("filesize: file not found: {}", shown)
        });
        self.put(0x208, len);
        self.put(0x20c, if found { u32::MAX } else { 0 });
    }

    /// An eagleplayer asks for the value of an attribute.
    fn msg_get_info(&mut self) {
        let (src, dst, len) = (self.get(0x204), self.get(0x208), self.get(0x20c));
        let Some(query) = self.pointed_string(src) else { return };
        if len as i32 <= 0 || !self.valid_address(dst, len) {
            return;
        }
        let query = latin1(&query);
        self.debug(format!("score issued an info request: {} (maxlen {})", query, len));
        let mut ret = u32::MAX;
        if query.eq_ignore_ascii_case("eagleoptions") {
            if self.ep_options.len() <= len as usize {
                ret = self.ep_options.len() as u32;
                let opts = self.ep_options.clone();
                self.write_bytes(dst, &opts);
            } else {
                self.debug("too long eagleplayer options".into());
            }
        } else {
            self.debug(format!("Unknown eagleplayer attribute queried: {}", query));
        }
        self.put(0x20c, ret);
    }
}
