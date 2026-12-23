//! uade123: command-line Amiga music player.

mod core;
mod data;
mod options;
mod output;
mod player;
mod playlist;
mod terminal;

use std::process::ExitCode;

use options::Options;
use output::Sink;
use player::{songdb, songinfo, Note, Seek, Uade};
use playlist::Direction;
use terminal::{interrupted, Key, Out, Terminal};

fn main() -> ExitCode {
    let args = std::env::args_os().skip(1).map(|a| a.to_string_lossy().into_owned()).collect();
    match options::parse(args).and_then(run) {
        Ok(true) => ExitCode::SUCCESS,
        Ok(false) => ExitCode::FAILURE,
        Err(e) => {
            eprintln!("uade: {e}");
            ExitCode::FAILURE
        }
    }
}

struct App {
    o: Options,
    uade: Uade,
    sink: Box<dyn Sink>,
    keys: Option<Terminal>,
}

/// Runs the program; false if a song could not be played.
fn run(mut o: Options) -> Result<bool, String> {
    let mut uade = Uade::new(o.basedir.as_deref(), o.config.clone())?;
    let mut ok = true;

    if let Some(l) = o.list.take() {
        let text = std::fs::read(&l).map_err(|e| format!("Can not open list file {l}: {e}"))?;
        for line in String::from_utf8_lossy(&text).lines().filter(|l| !l.is_empty() && !l.starts_with('#')) {
            o.playlist.add(line, o.recursive);
        }
    }
    for f in std::mem::take(&mut o.files) {
        ok &= o.playlist.add(&f, o.recursive);
    }

    if o.scan {
        for f in &o.playlist.files {
            if uade.is_our_file(f) {
                println!("{}", player::canonical(f));
            }
        }
        return Ok(ok);
    }
    if let Some(opts) = &o.set {
        for f in &o.playlist.files {
            songdb::set_song_options(f, opts).map_err(|e| format!("Could not update song.conf entry: {e}"))?;
        }
        return Ok(ok);
    }
    if o.playlist.files.is_empty() {
        if ok {
            print!("{}", options::help());
        }
        return Ok(ok);
    }
    if o.shuffle {
        o.playlist.shuffle();
    }

    terminal::catch_interrupt();
    let rate = uade.config.rate();
    let device = uade.config.ao_options.iter().flatten().filter_map(|a| a.strip_prefix("dev:")).next_back();
    let sink = if o.info {
        Box::new(output::Null)
    } else if let Some(f) = &o.output {
        output::open_file(f, &o.format, rate).map_err(|e| format!("Can not open {f}: {e}"))?
    } else {
        output::open_live(rate, o.buffer_ms, device).map_err(|e| format!("Can not open audio device: {e}"))?
    };
    uade.collect_logs = o.info;
    let keys = if o.keys { Terminal::open() } else { None };

    let mut app = App { o, uade, sink, keys };
    let r = app.play_all();
    app.uade.close();
    let end = if interrupted() { app.sink.discard(); app.sink.finish() } else { app.sink.finish() };
    end.map_err(|e| e.to_string())?;
    Ok(ok & r)
}

fn python_bytes(s: &str) -> String {
    s.bytes()
        .map(|c| if (32..127).contains(&c) && c != b'\'' && c != b'\\' { (c as char).to_string() } else { format!("\\x{c:x}") })
        .collect()
}

impl App {
    fn say(&self, s: &str) {
        self.o.out.print(s);
    }

    fn play_all(&mut self) -> bool {
        let mut ok = true;
        let mut dir = Direction::Current;
        while let Some(name) = self.o.playlist.get(dir) {
            if interrupted() {
                break;
            }
            // Keep the direction: "previous" must be able to skip an unreadable file
            // without getting stuck at the start of the list.
            dir = Direction::Next;
            if !self.uade.is_our_file(&name) {
                eprintln!("Unknown format: {name}");
                ok = false;
            } else if let Err(e) = self.uade.play(&name, self.o.subsong) {
                eprintln!("Can not play {name}: {e}");
                ok = false;
            } else {
                dir = self.play_song();
                self.uade.stop();
            }
            // With --repeat, a list without any playable song would loop forever.
            if !ok && self.o.playlist.repeat && self.o.playlist.files.len() == 1 {
                break;
            }
            match dir {
                Direction::Exit => break,
                Direction::Failure => return false,
                _ => {}
            }
        }
        ok
    }

    fn print_info(&self) {
        let i = self.uade.info().unwrap();
        if self.o.info {
            let b = |v| if v { "True" } else { "False" };
            println!("formatname: {}\nmodulename: {}\nplayername: {}", i.format_name, i.module_name, i.player_name);
            println!("subsongs: cur {} min {} max {}", i.sub_cur, i.sub_min, i.sub_max);
            println!("modulefname: {}\nplayerfname: {}", i.module_file, i.player_file);
            let duration = if i.duration > 0.0 { format!("'uade:duration': {:.6}, ", i.duration) } else { String::new() };
            println!("uade_logs: {{'uade:content_detection': {}, {duration}'uade:is_custom': {}, 'uade:max_subsong': {}, \
                      'uade:min_subsong': {}, 'uade:modulefname': b'{}', 'uade:playerfname': b'{}', }}",
                b(i.content), b(i.custom), i.sub_max, i.sub_min, python_bytes(&i.module_file), python_bytes(&i.player_file));
            return;
        }
        if self.uade.config.is_verbose() {
            eprintln!("Player: {} ({} bytes)", i.player_file, i.player_bytes);
            eprintln!("Format name: {}\nModule name: {}\nPlayer name: {}", i.format_name, i.module_name, i.player_name);
        }
        if self.o.out != Out::Quiet {
            eprintln!("Song: {} ({} bytes)", i.module_file, i.module_bytes);
        }
        let n = 1 + i.sub_max - i.sub_min;
        if n > 1 {
            self.say(&format!("There are {n} subsongs in range [{}, {}].\n", i.sub_min, i.sub_max));
        }
    }

    fn print_time(&self) {
        let Some(i) = self.uade.info().filter(|_| self.o.out != Out::Quiet) else { return };
        let ds = i.sub_bytes * 10 / (4 * self.uade.config.rate() as i64);
        let total = if i.duration > 0.0 {
            format!("(all subs {:.1}s)  ", (i.duration * 10.0).floor() / 10.0)
        } else {
            " ".repeat(19)
        };
        self.say(&format!("Playing time position {}.{}s in subsong {} / {} {total}\r", ds / 10, ds % 10, i.sub_cur, i.sub_max));
    }

    fn play_song(&mut self) -> Direction {
        self.print_info();
        if self.o.info {
            return Direction::Next;
        }
        if self.o.jump > 0.0 {
            let _ = self.uade.seek(Seek::Song(self.o.jump));
        }
        let mut notes = Vec::new();
        let dir = loop {
            if interrupted() {
                break Direction::Exit;
            }
            if let Some(d) = self.keys.as_ref().and_then(Terminal::poll).and_then(|k| self.key(k)) {
                self.sink.discard();
                break d;
            }
            let data = self.uade.read(&mut notes);
            for n in notes.drain(..) {
                self.say(&match n {
                    Note::Message(m) => format!("\nAmiga message: {m}\n"),
                    Note::SongEnd { happy, reason } => {
                        format!("\n{}: {reason}\n", if happy { "song end" } else { "bad song end" })
                    }
                });
            }
            match data {
                Ok(d) if d.is_empty() => break Direction::Next,
                Ok(d) => {
                    if let Err(e) = self.sink.play(&d) {
                        eprintln!("\nAudio output error: {e}");
                        break Direction::Failure;
                    }
                    self.print_time();
                }
                Err(e) => {
                    eprintln!("\nPlayback error: {e}");
                    break Direction::Next;
                }
            }
        };
        self.say("\n");
        dir
    }

    fn seek(&mut self, s: Seek) {
        match self.uade.seek(s) {
            Ok(()) => self.sink.discard(),
            Err(e) => self.say(&format!("\n{e}\n")),
        }
    }

    fn effect(&mut self, name: &str, f: fn(&mut player::effects::Effects) -> &mut bool) {
        let e = &mut self.uade.effects;
        let v = f(e);
        *v = !*v;
        let on = *v;
        let state = match (on, e.allow) {
            (true, true) => "ON",
            (true, false) => "ON (Remember to turn ON postprocessing!)",
            _ => "OFF",
        };
        self.say(&format!("\n{name} {state}\n"));
    }

    /// Handles a key; returns the direction if the song must change.
    fn key(&mut self, k: Key) -> Option<Direction> {
        let (cur, min, max) = self.uade.info().map(|i| (i.sub_cur, i.sub_min, i.sub_max))?;
        match k {
            Key::Left => self.seek(Seek::Relative(-10.0)),
            Key::Right | Key::Char('.') => self.seek(Seek::Relative(10.0)),
            Key::Down => self.seek(Seek::Relative(-60.0)),
            Key::Up => self.seek(Seek::Relative(60.0)),
            Key::Char(c) => match c {
                '<' => return Some(Direction::Previous),
                '>' | '\n' => return Some(Direction::Next),
                'q' => return Some(Direction::Exit),
                'b' if cur >= max => return Some(Direction::Next),
                'b' => self.seek(Seek::Subsong(cur + 1, 0.0)),
                'z' if cur <= min => return Some(Direction::Previous),
                'z' => self.seek(Seek::Subsong(cur - 1, 0.0)),
                'x' => self.seek(Seek::Subsong(cur, 0.0)),
                '0'..='9' => self.seek(Seek::Subsong(c as i32 - '0' as i32, 0.0)),
                'c' | ' ' => {
                    self.say("\nPaused. Press any key to continue...\n");
                    self.keys.as_ref()?.wait();
                }
                'f' => {
                    let on = self.uade.toggle_filter();
                    self.say(&format!("\nForcing LED {}\n", if on { "ON" } else { "OFF" }));
                }
                'g' => self.effect("Gain effect", |e| &mut e.gain),
                'H' => self.effect("Headphones effect", |e| &mut e.headphones),
                'p' => self.effect("Postprocessing effects", |e| &mut e.allow),
                'P' => self.effect("Panning effect", |e| &mut e.pan),
                'h' => self.say(&format!("\n\n{}\n", options::KEYS)),
                'i' => {
                    let file = &self.uade.info()?.module_file;
                    self.say(&format!("\n{}\n", songinfo::describe(self.uade.module(), file)));
                }
                'I' => self.say(&format!("\n{}\n", songinfo::hexdump(self.uade.module()))),
                's' => {
                    self.o.playlist.random ^= true;
                    self.say(if self.o.playlist.random { "\nShuffle mode\n" } else { "\nNormal mode\n" });
                }
                'v' => {
                    let on = !self.uade.config.is_verbose();
                    self.uade.config.verbose = Some(on);
                    self.say(&format!("\nVerbose mode {}\n", if on { "ON" } else { "OFF" }));
                }
                c if c.is_whitespace() || c == '\x03' => {}
                c => eprintln!("\nKey '{}' is not a valid command", c.escape_default()),
            },
        }
        None
    }
}
