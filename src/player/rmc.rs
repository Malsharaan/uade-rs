//! RMC containers: a module and its companion files, encoded in bencode.

const PREFIX: &[u8] = b"l9:rmc\x00\xfb\x13\xf6\x1f\xa2";

pub enum Ben {
    Int(i64),
    Str(Vec<u8>),
    List(Vec<Ben>),
    Dict(Vec<(Ben, Ben)>),
}

use Ben::*;

impl Ben {
    fn parse(d: &[u8], pos: &mut usize, depth: u32) -> Option<Ben> {
        if depth > 64 {
            return None;
        }
        let first = *d.get(*pos)?;
        if first == b'l' || first == b'd' {
            *pos += 1;
            let mut v = Vec::new();
            while *d.get(*pos)? != b'e' {
                v.push(Ben::parse(d, pos, depth + 1)?);
            }
            *pos += 1;
            if first == b'l' {
                return Some(List(v));
            }
            let mut pairs = Vec::new();
            let mut it = v.into_iter();
            while let Some(k) = it.next() {
                pairs.push((k, it.next()?));
            }
            return Some(Dict(pairs));
        }
        let end = if first == b'i' { b'e' } else { b':' };
        let start = *pos + (first == b'i') as usize;
        let len = d[start..].iter().take(24).position(|&c| c == end)?;
        let text = std::str::from_utf8(&d[start..start + len]).ok()?;
        *pos = start + len + 1;
        if first == b'i' {
            return Some(Int(text.parse().ok()?));
        }
        let n: usize = text.parse().ok()?;
        let s = d.get(*pos..pos.checked_add(n)?)?.to_vec();
        *pos += n;
        Some(Str(s))
    }

    fn pairs(&self) -> Option<&[(Ben, Ben)]> {
        if let Dict(p) = self { Some(p) } else { None }
    }

    /// Exact search, then ignoring case.
    fn get(&self, key: &[u8]) -> Option<&Ben> {
        let find = |eq: &dyn Fn(&[u8]) -> bool| {
            self.pairs()?.iter().find(|(k, _)| matches!(k, Str(k) if eq(k))).map(|(_, v)| v)
        };
        find(&|k| k == key).or_else(|| find(&|k| k.eq_ignore_ascii_case(key)))
    }
}

pub struct Rmc {
    files: Ben,
    pub song: Vec<u8>,
    /// Total duration in milliseconds.
    pub duration_ms: i64,
}

pub fn is_rmc(d: &[u8]) -> bool {
    d.starts_with(PREFIX)
}

impl Rmc {
    pub fn decode(d: &[u8]) -> Result<Rmc, String> {
        let Some(List(mut l)) = Ben::parse(d, &mut 0, 0) else {
            return Err("RMC: invalid container".into());
        };
        if l.len() < 3 {
            return Err("RMC: incomplete container".into());
        }
        let files = l.swap_remove(2);
        let meta = l.swap_remove(1);
        let entries = files.pairs().ok_or("RMC: no file dictionary")?;
        let song = match (meta.get(b"song"), entries) {
            (Some(Str(s)), _) => s.clone(),
            (None, [(Str(s), _)]) => s.clone(),
            _ => return Err("RMC: ambiguous song file".into()),
        };
        let mut duration_ms = 0i64;
        for (n, t) in meta.get(b"subsongs").and_then(Ben::pairs).ok_or("RMC: subsongs not found")? {
            match (n, t) {
                (Int(n), Int(t)) if *n >= 0 && *t > 0 => duration_ms = duration_ms.saturating_add(*t),
                _ => return Err("RMC: invalid subsong data".into()),
            }
        }
        if duration_ms >= 1 << 31 {
            return Err("RMC: too long a song".into());
        }
        let rmc = Rmc { files, song, duration_ms };
        if rmc.file(&rmc.song).is_none() {
            return Err("RMC: module not in the container".into());
        }
        Ok(rmc)
    }

    pub fn file(&self, name: &[u8]) -> Option<&[u8]> {
        if name.starts_with(b".") || name.starts_with(b"/") || name.windows(2).any(|w| w == b"/.") {
            return None;
        }
        let mut node = &self.files;
        for part in name.split(|&c| c == b'/') {
            node = node.get(part)?;
        }
        if let Str(s) = node { Some(s) } else { None }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn container() {
        let mut d = PREFIX.to_vec();
        d.extend_from_slice(b"d4:song5:a.mod8:subsongsdi0ei5000ei1ei2500eee");
        d.extend_from_slice(b"d5:a.mod3:XYZ3:Dird1:f2:ab1:gi3eeee");
        assert!(is_rmc(&d));
        let r = Rmc::decode(&d).unwrap();
        assert_eq!((r.song.as_slice(), r.duration_ms), (&b"a.mod"[..], 7500));
        assert_eq!(r.file(b"dir/F"), Some(&b"ab"[..]));
        assert_eq!(r.file(b"dir/g"), None);
        assert_eq!(r.file(b"../a.mod"), None);
        assert!(Rmc::decode(&d[..d.len() - 4]).is_err());
    }
}
