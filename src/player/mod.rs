//! Playing a song: loading, subsong sequencing, timeouts and
//! seeking (port of uadestate.c and uadecontrol.c).

pub mod config;
pub mod eagleplayer;
pub mod effects;
mod filemagic;
mod md5;
mod rmc;
pub mod songdb;
pub mod songinfo;

use std::collections::VecDeque;
use std::path::Path;

use crate::core::{self, Command, Event, FilterModel, Handle, Resampler};
use crate::data::{self, from_latin1, Dir};
use config::{Config, Overrides};
use effects::Effects;
use songdb::SongDb;

/// Bytes requested from the core at each read.
const CHUNK: usize = 4096;
const FRAME: i64 = 4;

macro_rules! debug {
    ($cfg:expr, $($arg:tt)*) => { if $cfg.is_verbose() { eprintln!($($arg)*); } };
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum State { Initialized, Receive, SongEndPending, WaitSubsong }

#[derive(Clone, Default)]
struct SongEnd {
    tail_bytes: usize,
    happy: bool,
    stop_now: bool,
    reason: String,
}

#[derive(Default)]
pub struct Info {
    pub module_name: String,
    pub player_name: String,
    pub format_name: String,
    pub module_file: String,
    pub player_file: String,
    pub module_bytes: usize,
    pub player_bytes: usize,
    pub md5: String,
    pub content: bool,
    pub custom: bool,
    /// Known duration, in seconds (0 if unknown).
    pub duration: f64,
    pub sub_min: i32,
    pub sub_max: i32,
    pub sub_cur: i32,
    sub_def: i32,
    pub sub_bytes: i64,
    pub song_bytes: i64,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum SeekMode { Song, Subsong }

pub enum Seek {
    /// From the start of the song.
    Song(f64),
    /// From the start of a subsong.
    Subsong(i32, f64),
    /// Relative to the current position.
    Relative(f64),
}

pub enum Note {
    Message(String),
    SongEnd { happy: bool, reason: String },
}

struct Song {
    core: Handle,
    state: State,
    info: Info,
    module: Vec<u8>,
    rmc: Option<rmc::Rmc>,
    playerdir: Dir,
    end: SongEnd,
    record: bool,
    silence: i64,
    next_subsong: bool,
    /// Requested seek, handled when the core gives the token back.
    seek_request: Option<(SeekMode, i32, i64)>,
    /// Seek in progress: target position in bytes.
    seeking: Option<(SeekMode, i64)>,
    queue: Vec<Command>,
    stash: VecDeque<i16>,
}

enum Step {
    Again,
    Data(Vec<i16>),
    End(SongEnd),
    Message(String),
    PlayerName(String),
    ModuleName(String),
    FormatName(String),
    Subsongs,
}

pub struct Uade {
    base: Dir,
    file_config: Config,
    cmdline: Config,
    pub config: Config,
    store: eagleplayer::Store,
    db: SongDb,
    pub effects: Effects,
    pub collect_logs: bool,
    song: Option<Song>,
}

impl Uade {
    pub fn new(basedir: Option<&str>, cmdline: Config) -> Result<Uade, String> {
        let base = data::base_dir(basedir);
        let file_config = Config::load(&base, basedir.is_some());
        let mut config = file_config.clone();
        config.merge(&cmdline);
        let db = SongDb::load(&base, basedir.is_some(), config.no_content_db != Some(true));
        let store = eagleplayer::Store::load(&base)?;
        let effects = Effects::new(config.rate(), 1.0, 0.7);
        Ok(Uade { base, file_config, cmdline, config, store, db, effects, collect_logs: false, song: None })
    }

    pub fn info(&self) -> Option<&Info> {
        self.song.as_ref().map(|s| &s.info)
    }

    pub fn module(&self) -> &[u8] {
        self.song.as_ref().map_or(&[], |s| &s.module)
    }

    /// True if the file is playable, judging by its first 64 KiB and its name.
    pub fn is_our_file(&self, path: &str) -> bool {
        use std::io::Read;
        let Ok(mut f) = std::fs::File::open(path) else { return false };
        let size = f.metadata().map_or(0, |m| m.len()) as usize;
        let mut head = Vec::new();
        if f.by_ref().take(65536).read_to_end(&mut head).is_err() {
            return false;
        }
        rmc::is_rmc(&head) || self.store.analyze(&head, path, size, self.config.is_verbose()).is_some()
    }

    /// Loads a song and waits until the Amiga player is initialised.
    /// `Err`: the song is not playable.
    pub fn play(&mut self, path: &str, subsong: Option<i32>) -> Result<(), String> {
        self.stop();
        let mut module = std::fs::read(path).map_err(|e| e.to_string())?;
        let mut name = path.to_string();
        let mut amiga_name = data::amiga_name(path);
        let mut container = None;
        if rmc::is_rmc(&module) {
            let r = rmc::Rmc::decode(&module)?;
            module = r.file(&r.song).unwrap().to_vec();
            name = from_latin1(&r.song);
            amiga_name = r.song.clone();
            container = Some(r);
        }

        self.config = self.file_config.clone();
        self.config.merge(&self.cmdline);
        let md5 = md5::hex(&module);
        let verbose = self.config.is_verbose();
        let found = self.store.analyze(&module, &name, module.len(), verbose).ok_or("unknown format")?;
        let by_content = self.config.content_detection == Some(true) || found.player.attributes.content_detection();
        if !found.content && by_content {
            return Err("format not recognized by content".into());
        }
        debug!(self.config, "Player candidate: {}", found.player.name);

        // Order of precedence: player, song, then command line.
        let mut over = Overrides::default();
        found.player.attributes.apply(&mut self.config, &mut over);
        if over.player.take().is_some() {
            eprintln!("Error: the player attribute is only valid in song.conf.");
        }
        if let Some(a) = self.db.attributes(&md5) {
            a.apply(&mut self.config, &mut over);
        }
        self.config.merge(&self.cmdline);
        let cfg = &self.config;

        let custom = found.player.name == "custom";
        let players = self.base.sub("players");
        let load = |dir: &Dir, n: &str| {
            let d = dir.read(n).ok_or_else(|| format!("Could not load player {}", dir.display(n)))?;
            Ok::<_, String>((Some(d), dir.clone(), dir.display(n)))
        };
        let dir_of = |p: &str| {
            let n = eagleplayer::basename(p);
            (Dir::Real(p[..p.len() - n.len()].into()), n.to_string())
        };
        // A "custom" module is its own player.
        let (player, playerdir, player_file) = if let Some(f) = &cfg.player_file {
            let (d, n) = dir_of(f);
            load(&d, &n)?
        } else if let Some(n) = &over.player {
            load(&players, n)?
        } else if custom {
            (None, dir_of(&name).0, name.clone())
        } else {
            load(&players, &found.player.name)?
        };
        let score = match &cfg.score_file {
            Some(f) => std::fs::read(f).map_err(|e| format!("{f}: {e}"))?,
            None => self.base.read("score").ok_or("the sound core (score) is missing")?,
        };

        self.effects = Effects::new(cfg.rate(), cfg.gain.unwrap_or(1.0), cfg.panning.unwrap_or(0.7));
        self.effects.allow = cfg.no_postprocessing != Some(true);
        self.effects.gain = cfg.gain.is_some();
        self.effects.pan = cfg.panning_enable == Some(true);
        self.effects.headphones = cfg.headphones == Some(true);
        self.effects.headphones2 = cfg.headphones2 == Some(true);

        let core = core::spawn(&core::Song {
            score: &score,
            player: player.as_deref().unwrap_or(&module),
            player_name: &amiga_name,
            module: player.is_some().then_some(&module[..]),
            module_name: &amiga_name,
        })?;
        send_options(&core, cfg, &over.ep_options);

        let duration = match &container {
            Some(r) => r.duration_ms as f64 / 1000.0,
            None => self.db.playtime(&md5).unwrap_or(0) as f64 / 1000.0,
        };
        let info = Info {
            module_file: name,
            player_file,
            module_bytes: module.len(),
            player_bytes: player.as_ref().map_or(module.len(), Vec::len),
            md5,
            content: found.content,
            custom,
            duration,
            ..Default::default()
        };
        self.song = Some(Song {
            core,
            state: State::Initialized,
            info,
            module,
            rmc: container,
            playerdir,
            end: SongEnd::default(),
            record: true,
            silence: 0,
            next_subsong: false,
            seek_request: subsong.map(|n| (SeekMode::Subsong, n, 0)),
            seeking: None,
            queue: Vec::new(),
            stash: VecDeque::new(),
        });
        let r = self.wait_subsongs();
        if r.is_err() {
            self.song = None;
        }
        r
    }

    fn wait_subsongs(&mut self) -> Result<(), String> {
        loop {
            let step = self.step()?;
            let info = &mut self.song.as_mut().unwrap().info;
            match step {
                Step::Subsongs => return Ok(()),
                Step::PlayerName(s) => info.player_name = s,
                Step::ModuleName(s) => info.module_name = s,
                Step::FormatName(s) => info.format_name = s,
                Step::Message(m) => debug!(self.config, "Got Amiga message before playloop: {m}"),
                Step::End(e) => return Err(format!("Song ended prematurely due to error: {}", e.reason)),
                Step::Data(_) | Step::Again => {}
            }
        }
    }

    /// Next block of samples; empty at the end of the song.
    pub fn read(&mut self, notes: &mut Vec<Note>) -> Result<Vec<i16>, String> {
        let want = CHUNK / 2;
        let mut out = Vec::with_capacity(want);
        while out.len() < want {
            let Some(song) = self.song.as_mut() else { break };
            if !song.stash.is_empty() {
                let n = song.stash.len().min(want - out.len());
                out.extend(song.stash.drain(..n));
                continue;
            }
            match self.step()? {
                Step::Data(d) => self.song.as_mut().unwrap().stash.extend(d),
                Step::Message(m) => notes.push(Note::Message(m)),
                Step::End(e) => {
                    notes.push(Note::SongEnd { happy: e.happy, reason: e.reason });
                    if e.stop_now || !self.next_subsong() {
                        break;
                    }
                }
                _ => {}
            }
        }
        Ok(out)
    }

    fn set_end(song: &mut Song, tail_bytes: usize, happy: bool, stop: bool, reason: &str) -> SongEnd {
        let i = &song.info;
        let last = i.sub_cur >= i.sub_max || i.sub_cur < i.sub_min;
        song.end = SongEnd { tail_bytes, happy, stop_now: !happy || stop || last, reason: reason.into() };
        song.record &= happy;
        song.end.clone()
    }

    /// Advances by one event.
    fn step(&mut self) -> Result<Step, String> {
        loop {
            let song = self.song.as_mut().ok_or("no song")?;
            match song.state {
                State::Initialized => {
                    if song.seek_request.is_some() {
                        song.change_subsong();
                    }
                    song.request();
                    song.state = State::Receive;
                }
                State::Receive => return self.receive(),
                State::SongEndPending => {
                    song.state = State::WaitSubsong;
                    return Ok(Step::End(song.end.clone()));
                }
                State::WaitSubsong => {
                    if !self.next_subsong() {
                        let song = self.song.as_mut().unwrap();
                        return Ok(Step::End(Self::set_end(song, 0, true, true, "No more subsongs left")));
                    }
                    self.song.as_mut().unwrap().state = State::Receive;
                }
            }
        }
    }

    fn receive(&mut self) -> Result<Step, String> {
        loop {
            let song = self.song.as_mut().unwrap();
            let step = match song.core.events.recv() {
                Err(_) | Ok(Event::Died) => return Err("the emulation stopped unexpectedly".into()),
                Ok(Event::SongEnd { happy, tail_bytes, reason }) => {
                    Self::set_end(song, tail_bytes, happy, false, &reason);
                    // Carry on until the last block of data.
                    song.state = State::SongEndPending;
                    continue;
                }
                Ok(Event::Data(d)) => match self.handle_data(d) {
                    Some(s) => return Ok(s),
                    None => continue,
                },
                Ok(Event::Token) => {
                    if song.next_subsong || song.seek_request.is_some() {
                        song.change_subsong();
                    }
                    for c in std::mem::take(&mut song.queue) {
                        song.core.send(c);
                    }
                    song.request();
                    return Ok(Step::Again);
                }
                Ok(Event::FileRequest(name)) => {
                    let shown = from_latin1(&name);
                    debug!(self.config, "Amiga requests file: {shown}");
                    // The RMC container supplies everything except the volumes (ENV:, S:).
                    let file = match &song.rmc {
                        Some(r) if !name.contains(&b':') => r.file(&name).map(<[u8]>::to_vec),
                        _ => data::read_amiga_file(&name, &song.playerdir, &song.info.module_file),
                    };
                    debug!(self.config, "{} file: {shown}", if file.is_some() { "Sending" } else { "Can not send" });
                    song.core.reply_file(file);
                    continue;
                }
                Ok(Event::Log(l)) => {
                    if self.collect_logs {
                        println!("uade_logs: {l}");
                    }
                    debug!(self.config, "uade_logs: {l}");
                    continue;
                }
                Ok(Event::SubsongInfo { min, max, cur }) => {
                    let cur = cur.max(0);
                    let min = if min < 0 { cur } else { min };
                    let max = if max < 0 { cur } else { max };
                    if min > cur || cur > max {
                        eprintln!("uade warning: The eagleplayer is broken. Subsong info does not match in {}",
                            song.info.module_file);
                    }
                    let i = &mut song.info;
                    (i.sub_min, i.sub_max, i.sub_cur, i.sub_def) = (min.min(cur), max.max(cur), cur, cur);
                    debug!(self.config, "subsong: {cur} from range [{}, {}]", i.sub_min, i.sub_max);
                    Step::Subsongs
                }
                Ok(Event::Message(m)) => Step::Message(m),
                Ok(Event::PlayerName(s)) => Step::PlayerName(from_latin1(&s)),
                Ok(Event::ModuleName(s)) => Step::ModuleName(from_latin1(&s)),
                Ok(Event::FormatName(s)) => Step::FormatName(from_latin1(&s)),
            };
            if song.state != State::SongEndPending {
                return Ok(step);
            }
        }
    }

    fn handle_data(&mut self, mut d: Vec<i16>) -> Option<Step> {
        let song = self.song.as_mut().unwrap();
        let is_end = song.state == State::SongEndPending;
        if is_end {
            d.truncate(song.end.tail_bytes / 2);
        }
        let bytes = d.len() as i64 * 2;
        song.info.sub_bytes += bytes;
        song.info.song_bytes += bytes;
        if !is_end {
            if let Some((reason, stop)) = song.timed_out(&d, &self.config) {
                return Some(Step::End(Self::set_end(song, 0, true, stop, reason)));
            }
        }
        if let Some((mode, target)) = song.seeking {
            let pos = if mode == SeekMode::Song { song.info.song_bytes } else { song.info.sub_bytes };
            let keep = pos - target;
            if keep >= 0 {
                song.seeking = None;
            }
            if keep > 0 {
                let skip = (bytes - keep).max(0) as usize / 2;
                d.drain(..skip);
            } else if !is_end {
                return None;
            } else {
                d.clear();
            }
        }
        self.effects.run(&mut d);
        Some(Step::Data(d))
    }

    /// Requests the next subsong; false if there is none.
    fn next_subsong(&mut self) -> bool {
        let Some(song) = self.song.as_mut() else { return false };
        if song.info.sub_cur < 0 || song.info.sub_cur >= song.info.sub_max {
            return false;
        }
        if self.config.one_subsong == Some(true) {
            song.record = false;
            return false;
        }
        song.record &= song.state == State::WaitSubsong;
        song.next_subsong = true;
        true
    }

    pub fn seek(&mut self, seek: Seek) -> Result<(), String> {
        let rate = self.config.rate() as f64;
        let bytes = |s: f64| (s * rate) as i64 * FRAME;
        let Some(song) = self.song.as_mut() else { return Ok(()) };
        let i = &song.info;
        let request = match seek {
            Seek::Song(s) => {
                song.record &= bytes(s) >= i.song_bytes;
                (SeekMode::Song, 0, bytes(s))
            }
            Seek::Subsong(n, s) => {
                if n < 0 || n > i.sub_max {
                    return Err(format!("Bad subsong number: {n}"));
                }
                song.record = false;
                (SeekMode::Subsong, n, bytes(s))
            }
            Seek::Relative(s) => {
                let from = match (song.seek_request, song.seeking) {
                    (Some((SeekMode::Subsong, _, t)), _) | (_, Some((SeekMode::Subsong, t))) => t,
                    _ => i.sub_bytes,
                };
                let to = (from + bytes(s)).max(0);
                song.record &= to >= i.sub_bytes;
                (SeekMode::Subsong, i.sub_cur, to)
            }
        };
        song.seek_request = Some(request);
        song.stash.clear();
        Ok(())
    }

    /// Toggles the LED (the filter) and takes control of it.
    pub fn toggle_filter(&mut self) -> bool {
        let on = self.config.led_state != Some(true);
        self.config.led_state = Some(on);
        self.config.led_forced = Some(true);
        if let Some(s) = self.song.as_mut() {
            s.queue.push(filter_command(&self.config));
        }
        on
    }

    /// Stops the song and records its duration if it ended by itself.
    pub fn stop(&mut self) {
        let Some(song) = self.song.take() else { return };
        if self.collect_logs {
            // Let the core finish its block to get its measurements.
            while let Ok(e) = song.core.events.recv() {
                match e {
                    Event::Log(l) => println!("uade_logs: {l}"),
                    Event::FileRequest(_) => song.core.reply_file(None),
                    Event::Token | Event::Died => break,
                    _ => {}
                }
            }
        }
        if song.record && song.state == State::WaitSubsong {
            let ms = song.info.song_bytes * 1000 / (FRAME * self.config.rate() as i64);
            self.db.record(&song.info.md5, ms as u32);
        }
    }

    pub fn close(&mut self) {
        self.stop();
        self.db.save();
    }
}

impl Song {
    fn request(&self) {
        self.core.send(Command::Read(CHUNK));
        self.core.send(Command::Token);
    }

    fn change_subsong(&mut self) {
        let mut new = None;
        if self.next_subsong {
            self.next_subsong = false;
            new = Some(self.info.sub_cur + 1);
            if matches!(self.seeking, Some((SeekMode::Subsong, _))) {
                self.seeking = None;
            }
        } else if let Some((mode, sub, target)) = self.seek_request.take() {
            self.seeking = Some((mode, target));
            // Going backwards requires starting over from the beginning.
            match mode {
                SeekMode::Subsong if sub != self.info.sub_cur || target < self.info.sub_bytes => new = Some(sub),
                SeekMode::Song if target < self.info.song_bytes => {
                    new = Some(self.info.sub_def);
                    self.info.song_bytes = 0;
                }
                _ => {}
            }
        }
        if let Some(n) = new {
            self.core.send(if self.state == State::Initialized {
                Command::SetSubsong(n)
            } else {
                Command::ChangeSubsong(n)
            });
            self.info.sub_bytes = 0;
            self.info.sub_cur = n;
            self.silence = 0;
        }
    }

    /// End by silence or timeout: the reason, and whether the whole song stops.
    fn timed_out(&mut self, d: &[i16], cfg: &Config) -> Option<(&'static str, bool)> {
        let rate = FRAME * cfg.rate() as i64;
        let limit = cfg.silence_timeout.unwrap_or(20);
        if limit >= 0 {
            // A block is silent if less than 2% of its bytes exceed 1% of the maximum.
            let bytes = d.len() * 2;
            let loud = d.iter().filter(|s| s.unsigned_abs() >= 327).count();
            if loud > 0 && loud >= bytes * 2 / 100 {
                self.silence = 0;
            } else {
                self.silence += bytes as i64;
                if self.silence / rate >= limit {
                    self.silence = 0;
                    return Some(("silence", false));
                }
            }
        }
        if cfg.use_timeouts == Some(false) {
            return None;
        }
        let timeout = cfg.timeout.unwrap_or(-1);
        if timeout >= 0 && self.info.song_bytes / rate >= timeout {
            self.record = false;
            return Some(("song timeout", true));
        }
        let timeout = cfg.subsong_timeout.unwrap_or(512);
        if timeout >= 0 && self.info.sub_bytes / rate >= timeout {
            self.record = false;
            return Some(("subsong timeout", false));
        }
        None
    }
}

fn filter_command(c: &Config) -> Command {
    let model = match c.no_filter {
        Some(true) => FilterModel::None,
        _ => c.filter_type.unwrap_or_default(),
    };
    let force = if c.led_forced == Some(true) { 2 + (c.led_state == Some(true)) as u32 } else { 0 };
    Command::Filter(model, force)
}

fn send_options(core: &Handle, c: &Config, song_options: &[String]) {
    if c.ignore_player_check == Some(true) {
        core.send(Command::IgnoreCheck);
    }
    if c.no_ep_end == Some(true) {
        core.send(Command::SongEndNotPossible);
    }
    core.send(filter_command(c));
    if let Some(r) = &c.resampler {
        core.send(Command::Resampling(match r.to_ascii_lowercase().as_str() {
            "default" => Resampler::Default,
            "sinc" => Resampler::Sinc,
            "none" => Resampler::None,
            _ => {
                eprintln!("Unknown resampling method: {r}. Using the default.");
                Resampler::Default
            }
        }));
    }
    if let Some(f) = &c.write_audio {
        core.send(Command::WriteAudio(f.clone()));
    }
    core.send(Command::MuteMask(c.mutemask.unwrap_or(0)));
    if c.speed_hack == Some(true) {
        core.send(Command::SpeedHack);
    }
    if c.ntsc == Some(true) {
        core.send(Command::Ntsc);
    }
    if c.rate() != 44100 {
        core.send(Command::Frequency(c.rate()));
    }
    if c.text_scope == Some(true) {
        core.send(Command::TextScope);
    }
    for o in song_options.iter().chain(c.ep_options.iter().flatten()) {
        core.send(Command::PlayerOption(data::to_latin1(o)));
    }
}

/// Absolute path, without the Windows `\\?\` prefix.
pub fn canonical(path: &str) -> String {
    let Ok(p) = std::fs::canonicalize(Path::new(path)) else { return path.into() };
    let s = p.to_string_lossy().into_owned();
    match s.strip_prefix(r"\\?\UNC\") {
        Some(r) => format!(r"\\{r}"),
        None => s.strip_prefix(r"\\?\").map(str::to_string).unwrap_or(s),
    }
}
