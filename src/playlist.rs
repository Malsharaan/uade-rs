//! Playlist (port of playlist.c).

use std::path::Path;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Direction { Current, Next, Previous, Exit, Failure }

#[derive(Default)]
pub struct Playlist {
    pub files: Vec<String>,
    pos: usize,
    pub random: bool,
    pub repeat: bool,
    seed: u64,
}

impl Playlist {
    /// Random integer in [0, max[ (xorshift, seeded by the system).
    fn pick(&mut self, max: usize) -> usize {
        if self.seed == 0 {
            use std::hash::{BuildHasher, Hasher};
            self.seed = std::hash::RandomState::new().build_hasher().finish() | 1;
        }
        self.seed ^= self.seed << 13;
        self.seed ^= self.seed >> 7;
        self.seed ^= self.seed << 17;
        (self.seed >> 16) as usize % max
    }

    pub fn shuffle(&mut self) {
        for i in 0..self.files.len() {
            let r = i + self.pick(self.files.len() - i);
            self.files.swap(i, r);
        }
    }

    /// Adds a file or, if `recursive`, the contents of a directory.
    pub fn add(&mut self, name: &str, recursive: bool) -> bool {
        let path = Path::new(name);
        if path.is_file() {
            self.files.push(name.to_string());
            return true;
        }
        if !path.is_dir() {
            // The Windows command interpreter does not expand wildcards.
            let found = if cfg!(windows) { expand(name) } else { Vec::new() };
            if found.is_empty() {
                eprintln!("uade: Can not open {name}");
                return false;
            }
            return found.iter().fold(true, |ok, f| self.add(f, recursive) && ok);
        }
        if recursive {
            self.walk(name.trim_end_matches(|c| c == '/' || cfg!(windows) && c == '\\'));
        } else {
            eprintln!("Not adding directory {name}. Use -r to add recursively.");
        }
        true
    }

    fn walk(&mut self, dir: &str) {
        let Ok(entries) = std::fs::read_dir(if dir.is_empty() { "/" } else { dir }) else { return };
        let mut entries: Vec<_> = entries.flatten().collect();
        entries.sort_by_key(|e| e.file_name());
        for e in entries {
            let name = format!("{dir}/{}", e.file_name().to_string_lossy());
            // file_type() does not follow symbolic links: no loop is possible.
            match e.file_type() {
                Ok(t) if t.is_file() => self.files.push(name),
                Ok(t) if t.is_dir() => self.walk(&name),
                _ => {}
            }
        }
    }

    pub fn get(&mut self, dir: Direction) -> Option<String> {
        let n = self.files.len();
        if n == 0 {
            return None;
        }
        match dir {
            Direction::Next => {
                self.pos += 1;
                if self.pos >= n {
                    if !self.repeat {
                        return None;
                    }
                    self.pos = 0;
                }
                if self.random {
                    let r = self.pos + self.pick(n - self.pos);
                    self.files.swap(self.pos, r);
                }
            }
            Direction::Previous if self.pos > 0 => self.pos -= 1,
            Direction::Previous if self.repeat => self.pos = n - 1,
            _ => {}
        }
        Some(self.files[self.pos].clone())
    }
}

/// Expands the wildcards of the last path component.
fn expand(pattern: &str) -> Vec<String> {
    let cut = pattern.rfind(['/', '\\']).map_or(0, |i| i + 1);
    let (dir, pat) = pattern.split_at(cut);
    if !pat.contains(['*', '?']) {
        return Vec::new();
    }
    let pat: Vec<char> = pat.to_lowercase().chars().collect();
    let Ok(entries) = std::fs::read_dir(if dir.is_empty() { "." } else { dir }) else { return Vec::new() };
    let mut v: Vec<String> = entries
        .flatten()
        .filter(|e| e.path().is_file())
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .filter(|n| glob(&pat, &n.to_lowercase().chars().collect::<Vec<_>>()))
        .map(|n| format!("{dir}{n}"))
        .collect();
    v.sort();
    v
}

fn glob(p: &[char], s: &[char]) -> bool {
    let (mut i, mut j, mut star) = (0, 0, None);
    while j < s.len() {
        if i < p.len() && p[i] == '*' {
            star = Some((i, j));
            i += 1;
        } else if i < p.len() && (p[i] == '?' || p[i] == s[j]) {
            i += 1;
            j += 1;
        } else if let Some((si, sj)) = star {
            star = Some((si, sj + 1));
            (i, j) = (si + 1, sj + 1);
        } else {
            return false;
        }
    }
    p[i..].iter().all(|&c| c == '*')
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wildcards() {
        let m = |p: &str, s: &str| glob(&p.chars().collect::<Vec<_>>(), &s.chars().collect::<Vec<_>>());
        assert!(m("*.mod", "a.b.mod") && m("mod.*", "mod.") && m("a?c*", "abcdef") && m("*", ""));
        assert!(!m("*.mod", "a.modx") && !m("a?c", "ac"));
    }

    #[test]
    fn order() {
        let mut p = Playlist { files: vec!["a".into(), "b".into()], ..Default::default() };
        assert_eq!(p.get(Direction::Current).unwrap(), "a");
        assert_eq!(p.get(Direction::Next).unwrap(), "b");
        assert_eq!(p.get(Direction::Previous).unwrap(), "a");
        p.get(Direction::Next);
        assert!(p.get(Direction::Next).is_none());
        p.shuffle();
        p.files.sort();
        assert_eq!(p.files, ["a", "b"]);
    }
}
