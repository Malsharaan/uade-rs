//! Access to the data files (Amiga players, sound core, configuration)
//! and file lookup in the Amiga namespace.

use std::path::{Path, PathBuf};

mod embedded {
    include!(concat!(env!("OUT_DIR"), "/files.rs"));
}

/// A real directory, or a directory embedded in the executable.
#[derive(Clone, Debug)]
pub enum Dir {
    Real(PathBuf),
    Builtin(String),
}

/// Decodes Latin-1 bytes, the encoding of names on the Amiga side.
pub fn from_latin1(b: &[u8]) -> String {
    b.iter().map(|&c| c as char).collect()
}

/// Encodes to Latin-1; other characters become "?".
pub fn to_latin1(s: &str) -> Vec<u8> {
    s.chars().map(|c| u8::try_from(c as u32).unwrap_or(b'?')).collect()
}

impl Dir {
    pub fn read(&self, name: &str) -> Option<Vec<u8>> {
        match self {
            Dir::Real(d) => std::fs::read(d.join(name)).ok(),
            Dir::Builtin(d) => {
                let full = if d.is_empty() { name.to_string() } else { format!("{d}/{name}") };
                embedded::FILES.iter().find(|f| f.0 == full).map(|f| f.1.to_vec())
            }
        }
    }

    pub fn sub(&self, name: &str) -> Dir {
        match self {
            Dir::Real(d) => Dir::Real(d.join(name)),
            Dir::Builtin(d) if d.is_empty() => Dir::Builtin(name.to_string()),
            Dir::Builtin(d) => Dir::Builtin(format!("{d}/{name}")),
        }
    }

    /// Displayable name of a file in the directory.
    pub fn display(&self, name: &str) -> String {
        match self {
            Dir::Real(d) => d.join(name).to_string_lossy().into_owned(),
            Dir::Builtin(d) if d.is_empty() => format!("<built-in>/{name}"),
            Dir::Builtin(d) => format!("<built-in>/{d}/{name}"),
        }
    }

    fn entries(&self) -> Vec<String> {
        match self {
            Dir::Real(d) => std::fs::read_dir(if d.as_os_str().is_empty() { Path::new(".") } else { d })
                .map(|r| r.flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect())
                .unwrap_or_default(),
            Dir::Builtin(d) => {
                let prefix = if d.is_empty() { String::new() } else { format!("{d}/") };
                let mut v: Vec<String> = embedded::FILES
                    .iter()
                    .filter_map(|f| f.0.strip_prefix(&prefix))
                    .map(|n| n.split('/').next().unwrap().to_string())
                    .collect();
                v.dedup();
                v
            }
        }
    }

    /// Real name of the entry requested by the Amiga: exact match first, then
    /// ignoring case, like AmigaDOS.
    fn lookup(&self, name: &[u8]) -> Option<String> {
        if name == b"." || name == b".." {
            return Some(from_latin1(name));
        }
        let s = from_latin1(name);
        if let Dir::Real(d) = self {
            // Avoids reading the directory, which may be large or unreadable.
            if !s.contains('\\') && d.join(&s).exists() {
                return Some(s);
            }
        }
        let entries = self.entries();
        entries
            .iter()
            .find(|e| to_latin1(e) == name)
            .or_else(|| entries.iter().find(|e| to_latin1(e).eq_ignore_ascii_case(name)))
            .cloned()
    }

    /// Reads a file from its Amiga path relative to this directory.
    fn read_amiga(self, path: &[u8]) -> Option<Vec<u8>> {
        let mut dir = self;
        let mut parts = path.split(|&c| c == b'/').filter(|p| !p.is_empty()).peekable();
        while let Some(p) = parts.next() {
            let name = dir.lookup(p)?;
            if parts.peek().is_some() {
                dir = dir.sub(&name);
                continue;
            }
            return match &dir {
                Dir::Real(d) if d.join(&name).is_dir() => {
                    // A directory reads as an empty file (some SunTronic customs).
                    eprintln!("uade warning: File ({}) is a directory", from_latin1(path));
                    Some(Vec::new())
                }
                _ => dir.read(&name),
            };
        }
        // The path refers to the directory itself.
        Some(Vec::new())
    }
}

/// Base directory: `--basedir`, then `UADE_BASEDIR`, then a `uade` folder
/// next to the executable, and finally the embedded data.
pub fn base_dir(forced: Option<&str>) -> Dir {
    if let Some(d) = forced {
        return Dir::Real(d.into());
    }
    if let Some(d) = std::env::var_os("UADE_BASEDIR").filter(|d| !d.is_empty()) {
        return Dir::Real(d.into());
    }
    let beside = std::env::current_exe().ok().and_then(|e| Some(e.parent()?.join("uade")));
    match beside.filter(|d| d.join("eagleplayer.conf").is_file()) {
        Some(d) => Dir::Real(d),
        None => Dir::Builtin(String::new()),
    }
}

/// The user's directory, `~/.uade`.
pub fn home_dir() -> Option<PathBuf> {
    ["HOME", "USERPROFILE"]
        .iter()
        .find_map(|v| std::env::var_os(v).filter(|h| !h.is_empty()))
        .map(|h| Path::new(&h).join(".uade"))
}

/// Name of a host file as the Amiga player will see it.
///
/// AmigaDOS reserves ":" for volumes: on Windows, `C:\a\b` becomes `/C/a/b`
/// and `\\server\share\x` becomes `/UNC/server/share/x`.
pub fn amiga_name(path: &str) -> Vec<u8> {
    if !cfg!(windows) {
        return to_latin1(path);
    }
    let mut p = path.replace('\\', "/");
    if let Some(r) = p.strip_prefix("//?/") {
        p = match r.strip_prefix("UNC/") {
            Some(r) => format!("//{r}"),
            None => r.to_string(),
        };
    }
    if let Some(r) = p.strip_prefix("//") {
        p = format!("/UNC/{r}");
    } else if p.as_bytes().get(1) == Some(&b':') {
        if p.as_bytes().get(2) == Some(&b'/') {
            p = format!("/{}{}", &p[..1], &p[2..]);
        } else if let Ok(full) = std::path::absolute(path) {
            // "C:name" depends on the current directory of the drive.
            let full = full.to_string_lossy().replace('\\', "/");
            p = format!("/{}", full.replacen(':', "", 1));
        }
    }
    to_latin1(&p)
}

/// Root and remainder of an absolute path produced by `amiga_name`.
fn absolute_root(path: &[u8]) -> (PathBuf, &[u8]) {
    if cfg!(windows) {
        if let Some(r) = path.strip_prefix(b"/UNC/") {
            let mut it = r.splitn(3, |&c| c == b'/');
            if let (Some(server), Some(share)) = (it.next(), it.next()) {
                let root = format!("\\\\{}\\{}\\", from_latin1(server), from_latin1(share));
                return (root.into(), it.next().unwrap_or(b""));
            }
        }
        if let [b'/', drive, rest @ ..] = path {
            if drive.is_ascii_alphabetic() && (rest.is_empty() || rest[0] == b'/') {
                return (format!("{}:\\", *drive as char).into(), rest);
            }
        }
    }
    ("/".into(), path)
}

/// Reads a file requested by an Amiga player.
pub fn read_amiga_file(name: &[u8], playerdir: &Dir, module: &str) -> Option<Vec<u8>> {
    if let Some(i) = name.iter().position(|&c| c == b':') {
        let (volume, rest) = (from_latin1(&name[..i]).to_ascii_lowercase(), &name[i + 1..]);
        let dir = match volume.as_str() {
            "env" => playerdir.sub("ENV"),
            "s" => playerdir.sub("S"),
            "instruments" => {
                let d = Dir::Real(Path::new(module).parent()?.to_path_buf());
                let real = d.lookup(b"instruments")?;
                d.sub(&real)
            }
            _ => {
                eprintln!("uade warning: unknown amiga volume ({})", from_latin1(name));
                return None;
            }
        };
        return dir.read_amiga(rest);
    }
    read_host_file(name).or_else(|| read_host_file(&tfmx_pc_samples(name)?))
}

fn read_host_file(name: &[u8]) -> Option<Vec<u8>> {
    if name.starts_with(b"/") {
        let (root, rest) = absolute_root(name);
        return Dir::Real(root).read_amiga(rest);
    }
    Dir::Real(PathBuf::new()).read_amiga(name)
}

/// For `title.tfx`, the TFMX player requests `smpl.title.tfx`, whereas modules
/// named the PC way keep their samples in `title.sam`.
fn tfmx_pc_samples(name: &[u8]) -> Option<Vec<u8>> {
    let start = name.iter().rposition(|&c| c == b'/').map_or(0, |i| i + 1);
    let (dir, file) = name.split_at(start);
    let (prefix, song) = file.split_at_checked(5)?;
    let (title, ext) = song.split_at_checked(song.len().checked_sub(4)?)?;
    if title.is_empty() || !prefix.eq_ignore_ascii_case(b"smpl.") || !ext.eq_ignore_ascii_case(b".tfx") {
        return None;
    }
    Some([dir, title, b".sam"].concat())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builtin_volume() {
        let players = Dir::Builtin("players".into());
        assert!(read_amiga_file(b"env:eagleplayer/AHX", &players, "").is_some());
        assert!(read_amiga_file(b"ENV:EaglePlayer/none", &players, "").is_none());
    }

    #[test]
    fn host_files_are_case_insensitive() {
        let d = std::env::temp_dir().join(format!("uade-test-{}", std::process::id()));
        std::fs::create_dir_all(d.join("Sous Rep")).unwrap();
        std::fs::write(d.join("Sous Rep/Été.Mod"), b"abc").unwrap();
        let name = amiga_name(d.join("sous rep/Été.mod").to_str().unwrap());
        assert!(!name.contains(&b':'));
        let r = read_amiga_file(&name, &Dir::Builtin(String::new()), "");
        std::fs::remove_dir_all(&d).unwrap();
        assert_eq!(r.as_deref(), Some(&b"abc"[..]));
    }

    #[test]
    fn tfmx_pc_pairs() {
        assert_eq!(tfmx_pc_samples(b"/C/a.tfx/smpl.x.y.TFX").as_deref(), Some(&b"/C/a.tfx/x.y.sam"[..]));
        for n in ["smpl.x", "smpl..tfx", "smpl.tfx", "mdat.x.tfx", "x.tfx", "smpl.x.tfx/a", "", "smpl."] {
            assert_eq!(tfmx_pc_samples(n.as_bytes()), None, "{n}");
        }

        let d = std::env::temp_dir().join(format!("uade-tfx-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        let read = || {
            let name = amiga_name(d.join("smpl.Song.TFX").to_str().unwrap());
            read_amiga_file(&name, &Dir::Builtin(String::new()), "")
        };
        let none = read();
        std::fs::write(d.join("SONG.SAM"), b"pc").unwrap();
        let pc = read();
        // The name requested by the player takes precedence.
        std::fs::write(d.join("smpl.Song.TFX"), b"amiga").unwrap();
        let amiga = read();
        std::fs::remove_dir_all(&d).unwrap();
        assert_eq!((none, pc, amiga), (None, Some(b"pc".to_vec()), Some(b"amiga".to_vec())));
    }

    #[cfg(windows)]
    #[test]
    fn windows_names() {
        assert_eq!(amiga_name(r"C:\mods\a.mod"), b"/C/mods/a.mod");
        assert_eq!(amiga_name(r"\\?\D:\x"), b"/D/x");
        assert_eq!(amiga_name(r"\\srv\part\x"), b"/UNC/srv/part/x");
        assert_eq!(amiga_name(r"mods\a.mod"), b"mods/a.mod");
        assert_eq!(absolute_root(b"/UNC/srv/part/x").0, PathBuf::from(r"\\srv\part\"));
    }
}
