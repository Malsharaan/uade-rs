//! Song databases: song.conf (per-song options) and contentdb (durations).

use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::time::SystemTime;
use std::{fs, io};

use super::config::Attributes;
use super::eagleplayer::{conf_lines, is_comment};
use super::md5;
use crate::data::{home_dir, Dir};

#[derive(Default)]
pub struct SongDb {
    songs: HashMap<String, Attributes>,
    /// Durations in milliseconds, by MD5 digest.
    times: BTreeMap<String, u32>,
    path: Option<PathBuf>,
    loaded_at: Option<SystemTime>,
    modified: bool,
}

fn is_md5(s: &str) -> bool {
    s.len() == 32 && s.bytes().all(|c| c.is_ascii_hexdigit())
}

impl SongDb {
    pub fn load(base: &Dir, forced: bool, content_db: bool) -> SongDb {
        let mut db = SongDb::default();
        let home = home_dir().map(Dir::Real);
        let order = if forced { [Some(base), home.as_ref()] } else { [home.as_ref(), Some(base)] };
        if let Some(d) = order.into_iter().flatten().find_map(|d| d.read("song.conf")) {
            db.parse_songs(&String::from_utf8_lossy(&d));
        }
        if content_db {
            if let Some(d) = base.read("contentdb") {
                db.merge_times(&String::from_utf8_lossy(&d));
            }
            if let Some(p) = home_dir().map(|h| h.join("contentdb")) {
                db.loaded_at = fs::metadata(&p).and_then(|m| m.modified()).ok();
                if let Ok(d) = fs::read(&p) {
                    db.merge_times(&String::from_utf8_lossy(&d));
                }
                db.path = Some(p);
            }
        }
        db
    }

    fn parse_songs(&mut self, text: &str) {
        for (n, words) in conf_lines(text) {
            let md5 = words[0].get(..4).filter(|k| k.eq_ignore_ascii_case("md5=")).map(|_| &words[0][4..]);
            let Some(md5) = md5.filter(|m| m.len() == 32) else {
                eprintln!("Line {n} must begin with md5= and a valid md5sum in song.conf");
                continue;
            };
            let mut a = Attributes::default();
            for w in words[1..].iter().take_while(|w| !is_comment(w)) {
                if !a.parse(w) {
                    eprintln!("song option {w} is invalid");
                }
            }
            self.songs.insert(md5.to_ascii_lowercase(), a);
        }
    }

    /// Adds the missing durations; those already known are kept.
    fn merge_times(&mut self, text: &str) {
        for (n, words) in conf_lines(text) {
            if words.len() < 2 || !is_md5(words[0]) {
                continue;
            }
            match words[1].parse() {
                Ok(t) => {
                    self.times.entry(words[0].to_ascii_lowercase()).or_insert(t);
                }
                Err(_) => eprintln!("Invalid playtime on contentdb line {n}: {}", words[1]),
            }
        }
    }

    pub fn attributes(&self, md5: &str) -> Option<&Attributes> {
        self.songs.get(md5)
    }

    pub fn playtime(&self, md5: &str) -> Option<u32> {
        self.times.get(md5).copied().filter(|&t| t > 0)
    }

    pub fn record(&mut self, md5: &str, ms: u32) {
        if self.path.is_some() && ms >= 3000 && self.times.insert(md5.to_string(), ms) != Some(ms) {
            self.modified = true;
        }
    }

    pub fn save(&mut self) {
        let Some(path) = self.path.clone().filter(|_| self.modified) else { return };
        // Another player may have saved durations in the meantime.
        if fs::metadata(&path).and_then(|m| m.modified()).ok() != self.loaded_at {
            if let Ok(d) = fs::read(&path) {
                self.merge_times(&String::from_utf8_lossy(&d));
            }
        }
        let text: String = self.times.iter().map(|(m, t)| format!("{m} {t}\n")).collect();
        match write_atomically(&path, text.as_bytes()) {
            Ok(()) => self.modified = false,
            Err(e) => eprintln!("uade: Can not write content db {}: {e}", path.display()),
        }
    }
}

fn write_atomically(path: &Path, data: &[u8]) -> io::Result<()> {
    if let Some(d) = path.parent() {
        fs::create_dir_all(d)?;
    }
    let tmp = path.with_extension(format!("tmp{}", std::process::id()));
    fs::write(&tmp, data)?;
    fs::rename(&tmp, path).inspect_err(|_| drop(fs::remove_file(&tmp)))
}

/// Replaces a song's options in ~/.uade/song.conf.
pub fn set_song_options(song: &str, options: &str) -> Result<(), String> {
    if options.len() > 128 {
        return Err("Too long song.conf options.".into());
    }
    let path = home_dir().ok_or("No home directory for song.conf")?.join("song.conf");
    let data = fs::read(song).map_err(|e| format!("{song}: {e}"))?;
    let md5 = md5::hex(&data);
    let old = match fs::read(&path) {
        Ok(d) => d,
        Err(e) if e.kind() == io::ErrorKind::NotFound => Vec::new(),
        Err(e) => return Err(format!("{}: {e}", path.display())),
    };
    write_atomically(&path, &update_conf(&old, &md5, options, song))
        .map_err(|e| format!("{}: {e}", path.display()))
}

fn update_conf(old: &[u8], md5: &str, options: &str, song: &str) -> Vec<u8> {
    let key = format!("md5={md5}");
    let mut out = Vec::new();
    for line in old.split_inclusive(|&c| c == b'\n') {
        if !line.get(..key.len()).is_some_and(|l| l.eq_ignore_ascii_case(key.as_bytes())) {
            out.extend_from_slice(line);
        }
    }
    if out.last().is_some_and(|&c| c != b'\n') {
        out.push(b'\n');
    }
    out.extend_from_slice(format!("{key}\t{options}\tcomment {song}\n").as_bytes());
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn song_conf_update() {
        let m = "0123456789abcdef0123456789abcdef";
        let old = format!("# a\nMD5={m}\tntsc\nmd5=ff");
        let new = update_conf(old.as_bytes(), m, "gain=2", "x.mod");
        assert_eq!(String::from_utf8(new.clone()).unwrap(), format!("# a\nmd5=ff\nmd5={m}\tgain=2\tcomment x.mod\n"));
        let mut db = SongDb::default();
        db.parse_songs(std::str::from_utf8(&new[11..]).unwrap());
        assert!(db.attributes(m).is_some());
    }

    #[test]
    fn known_times_win() {
        let m = "0123456789abcdef0123456789abcdef";
        let mut db = SongDb::default();
        db.merge_times(&format!("{m} 5000\n"));
        db.merge_times(&format!("{m} 7000\nbad 1\n"));
        assert_eq!(db.playtime(m), Some(5000));
        assert_eq!(db.times.len(), 1);
    }
}
