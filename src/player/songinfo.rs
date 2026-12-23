//! Text information contained in modules (port of songinfo.c).

use super::eagleplayer::basename;
use super::filemagic;

fn w(d: &[u8], i: usize) -> u32 {
    d.get(i..i + 2).map_or(0, |b| u16::from_be_bytes([b[0], b[1]]) as u32)
}

fn l(d: &[u8], i: usize) -> usize {
    d.get(i..i + 4).map_or(0, |b| u32::from_be_bytes(b.try_into().unwrap()) as usize)
}

/// Zero-terminated string, or `None` if it runs past the end of the file.
/// Control characters are neutralised for the terminal.
fn text(d: &[u8], i: usize) -> Option<String> {
    let s = d.get(i..)?;
    let n = s.iter().position(|&c| c == 0)?;
    Some(s[..n].iter().map(|&c| if c < 32 && c != b'\n' || (127..160).contains(&c) { ' ' } else { c as char }).collect())
}

fn cut(s: &str, n: usize) -> String {
    s.chars().take(n).collect()
}

fn find(d: &[u8], pat: &[u8]) -> Option<usize> {
    d.windows(pat.len()).position(|x| x == pat)
}

fn ahx(d: &[u8]) -> Option<String> {
    let mut o = w(d, 4) as usize;
    let title = text(d, o)?;
    let mut out = format!("\nSong title:     {title}\n");
    for _ in 0..*d.get(12)? {
        o += 1 + d[o..].iter().position(|&c| c == 0)?;
        match text(d, o) {
            Some(s) => out += &format!("\n           {s}"),
            None => break,
        }
    }
    Some(out)
}

fn protracker(d: &[u8], instruments: usize) -> Option<String> {
    let mut out = format!("\nSong title:     {}", cut(&text(d, 0)?, 18));
    if let Some(n) = d.get(if instruments == 31 { 0x3b6 } else { 0x1d6 }) {
        out += &format!("\nmax positions:  {n}\n");
    }
    out += "\nINST - NAME                     SIZE VOL FINE LSTART LSIZE\n";
    if d.len() >= 0x14 + instruments * 0x1e {
        for i in 0..instruments {
            let o = i * 0x1e;
            let Some(name) = text(d, 0x14 + o) else { break };
            out += &format!("[{:2}] - {:<23} {:6}  {:2}  {:2} {:6} {:6}\n", i + 1, cut(&name, 23),
                w(d, 42 + o) * 2, d[45 + o], d[44 + o], w(d, 46 + o) * 2, w(d, 48 + o) * 2);
        }
    }
    Some(out)
}

fn digibooster(d: &[u8]) -> Option<String> {
    if d.len() < 642 + 0x30 * 0x1e {
        return None;
    }
    let mut out = format!("\nSong title:     {} \n", cut(&text(d, 610)?, 28));
    out += &format!("max positions:  {}\n", d[47]);
    out += "\nINST - NAME                                 SIZE VOL  FINE      LSTART       LSIZE\n";
    for i in 0..31 {
        let Some(name) = text(d, 642 + i * 0x1e) else { break };
        out += &format!("[{:2}] - {:<30} {:11}  {:2}   {:3} {:11} {:11}\n", i + 1, cut(&name, 30),
            l(d, 176 + i * 4), d[548 + i], d[579 + i], l(d, 300 + i * 4), l(d, 424 + i * 4));
    }
    Some(out)
}

fn custom(d: &[u8]) -> Option<String> {
    if l(d, 0) != 0x3f3 {
        return None;
    }
    let i = find(d, &[0x70, 0xff, 0x4e, 0x75])?;
    let hunk = &d[i..];
    if !matches!(hunk.get(4..12), Some(b"DELIRIUM" | b"EPPLAYER")) {
        return None;
    }
    let mut out = String::new();
    if hunk.get(16..21) == Some(b"$VER:") {
        let o = 21 + hunk[21..].iter().position(|&c| c != b' ')?;
        out += &format!("\nVERSION:\n{}\n\n", text(hunk, o)?);
    }
    for tag in hunk.get(l(hunk, 12)..).unwrap_or(&[]).chunks_exact(8) {
        match l(tag, 0) {
            0 => break,
            0x8000445a => match text(hunk, l(tag, 4)) {
                Some(s) => out += &format!("\nCREDITS:\n{s}\n\n"),
                None => break,
            },
            _ => {}
        }
    }
    Some(out)
}

/// Wanted Team "loadseg" modules: three text pointers after the identifier.
fn wanted_team(d: &[u8], id: &[u8], rel: usize) -> Option<String> {
    let at = find(d, id)? + 4;
    let chunk = at.checked_sub(8)?;
    let mut out = String::new();
    for (i, label) in ["MODULENAME", "AUTHORNAME", "SPECIALINFO"].iter().enumerate() {
        let o = l(d, at + rel + 4 * i);
        if o != 0 && o + chunk < d.len() {
            match text(d, o + chunk) {
                Some(s) => out += &format!("\n{label}:\n {s}\n"),
                None => break,
            }
        }
    }
    Some(out)
}

pub fn describe(d: &[u8], file: &str) -> String {
    let ext = filemagic::detect(d, d.len(), file);
    let details = match ext {
        "CUST" => custom(d),
        "DM2" => text(d, 0x148).map(|s| format!("\nRemarks:\n{s}")),
        "DIGI" => digibooster(d),
        "AHX" => ahx(d),
        "MOD15" | "MOD15_UST" | "MOD15_MST" | "MOD15_ST-IV" => protracker(d, 15),
        "PPK" | "ICE" => protracker(d, 31),
        e if e == "MOD" || e.starts_with("MOD_") => protracker(d, 31),
        "DL" => wanted_team(d, b"UNCLEART", 0x28),
        "BSS" => wanted_team(d, b"BEATHOVE", 0x1c),
        "GRAY" => wanted_team(d, b"FREDGRAY", 0x10),
        "JMF" => wanted_team(d, b"J.FLOGEL", 0x14),
        "SPL" => wanted_team(d, b"!SOPROL!", 0x10),
        "HD" => wanted_team(d, b"H.DAVIES", 24),
        "RIFF" => wanted_team(d, b"RIFFRAFF", 0x14),
        "FP" => wanted_team(d, b"F.PLAYER", 8),
        "CORE" => wanted_team(d, b"S.PHIPPS", 0x20),
        "BDS" => wanted_team(d, b"DAGLISH!", 0x14),
        _ => None,
    };
    format!("UADE2 MODINFO:\n\nFile name:      {}\nFile length:    {} bytes\nFile prefix:    {ext}.*\n{}",
        basename(file), d.len(), details.unwrap_or_default())
}

pub fn hexdump(d: &[u8]) -> String {
    let mut out = String::new();
    for (i, line) in d[..d.len().min(2048)].chunks(16).enumerate() {
        let hex = |r: &[u8]| r.iter().map(|b| format!("{b:02x} ")).collect::<String>();
        let ascii: String = line.iter().map(|&c| if (32..127).contains(&c) { c as char } else { '.' }).collect();
        let (a, b) = line.split_at(line.len().min(8));
        out += &format!("{:03x}:  {:<24} {:<24} |{ascii}|\n", i * 16, hex(a), hex(b));
    }
    out
}
