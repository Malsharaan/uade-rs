//! List of Amiga players and choice of the player for a module (port of eagleplayer.c).

use std::collections::HashMap;

use super::config::Attributes;
use super::filemagic;
use crate::data::Dir;

pub struct Eagleplayer {
    pub name: String,
    pub attributes: Attributes,
}

pub struct Store {
    players: Vec<Eagleplayer>,
    by_ext: HashMap<String, usize>,
}

pub struct Detection<'a> {
    pub player: &'a Eagleplayer,
    /// Recognised by content rather than by name.
    pub content: bool,
}

/// Last component of a path.
pub fn basename(path: &str) -> &str {
    path.rsplit(|c| c == '/' || cfg!(windows) && c == '\\').next().unwrap_or(path)
}

/// Words of a configuration file, line by line, without the comments.
pub fn conf_lines(text: &str) -> impl Iterator<Item = (usize, Vec<&str>)> {
    text.lines()
        .enumerate()
        .filter(|(_, l)| !l.starts_with('#'))
        .map(|(n, l)| (n + 1, l.split_whitespace().collect::<Vec<_>>()))
        .filter(|(_, w)| !w.is_empty())
}

fn has_prefix(s: &str, prefix: &str) -> bool {
    s.get(..prefix.len()).is_some_and(|p| p.eq_ignore_ascii_case(prefix))
}

/// A "comment:" word ends the line.
pub fn is_comment(word: &str) -> bool {
    has_prefix(word, "comment")
}

impl Store {
    pub fn load(base: &Dir) -> Result<Store, String> {
        let conf = base.read("eagleplayer.conf")
            .ok_or_else(|| format!("Tried to load {}, but failed", base.display("eagleplayer.conf")))?;
        let conf = String::from_utf8_lossy(&conf);
        let mut s = Store { players: Vec::new(), by_ext: HashMap::new() };
        for (_, words) in conf_lines(&conf) {
            let mut p = Eagleplayer { name: words[0].to_string(), attributes: Attributes::default() };
            for w in &words[1..] {
                if has_prefix(w, "prefixes=") {
                    for e in w[9..].split(',').filter(|e| !e.is_empty()) {
                        s.by_ext.entry(e.to_ascii_lowercase()).or_insert(s.players.len());
                    }
                } else if is_comment(w) {
                    break;
                } else if !p.attributes.parse(w) {
                    eprintln!("Unrecognized option: {w}");
                }
            }
            s.players.push(p);
        }
        Ok(s)
    }

    fn get(&self, ext: &str) -> Option<&Eagleplayer> {
        self.by_ext.get(&ext.to_ascii_lowercase()).map(|&i| &self.players[i])
    }

    /// Determines the player from the content, then from the file name.
    pub fn analyze(&self, data: &[u8], name: &str, filesize: usize, verbose: bool) -> Option<Detection<'_>> {
        if data.is_empty() {
            return None;
        }
        let ext = filemagic::detect(data, filesize, name);
        if ext == "reject" {
            return None;
        }
        if !ext.is_empty() {
            if verbose {
                eprintln!("Content recognized: {ext} ({name})");
            }
            if ext == "packed" {
                return None;
            }
            if let Some(player) = self.get(ext) {
                return Some(Detection { player, content: true });
            }
            eprintln!("uade warning: {ext} not in eagleplayer.conf");
        }
        let base = basename(name);
        let (prefix, _) = base.split_once('.')?;
        let (_, postfix) = base.rsplit_once('.')?;
        let player = [prefix, postfix].iter().filter(|e| e.len() < 16).find_map(|e| self.get(e))?;
        if verbose {
            eprintln!("Format detection by filename: {name}");
        }
        Some(Detection { player, content: false })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detection_by_name() {
        let s = Store::load(&Dir::Builtin(String::new())).unwrap();
        let name = |n| s.analyze(&[1u8; 64], n, 64, false).map(|d| d.player.name.clone());
        assert_eq!(name("dir.x/AHX.song").as_deref(), Some("AbyssHighestExperience"));
        assert_eq!(name("song.ahx").as_deref(), Some("AbyssHighestExperience"));
        assert_eq!(name("song.unknown"), None);
        assert_eq!(name("ahx"), None);
        for p in &s.players {
            let found = Dir::Builtin("players".into()).read(&p.name).is_some();
            // TFMX-1.5-TFHD is missing from the UADE sources too.
            assert!(found || ["custom", "TFMX-1.5-TFHD"].contains(&p.name.as_str()), "lecteur manquant : {}", p.name);
        }
    }
}
