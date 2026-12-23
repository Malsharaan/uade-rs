//! Format recognition by content (port of amifilemagic.c).
//!
//! Copyright 2000–2005 Heikki Orsila and Michael Doering.

static ID_0: &[(&str, &str)] = &[
    ("DIGI Booster", "DIGI"),
    ("OKTASONG", "OKT"),
    ("SYNTRACKER", "SYNMOD"),
    ("OBISYNTHPACK", "OSP"),
    ("SOARV1.0", "SA"),
    ("AON4", "AON4"),
    ("AON8", "AON8"),
    ("ARP.", "MTP2"),
    ("AmBk", "ABK"),
    ("FUCO", "BSI"),
    ("MMU2", "DSS"),
    ("GLUE", "GLUE"),
    ("ISM!", "IS"),
    ("IS20", "IS20"),
    ("SMOD", "FC13"),
    ("FC14", "FC14"),
    ("MMDC", "MMDC"),
    ("MSOB", "MSO"),
    ("MODU", "NTP"),
    ("BeEp", "JAM"),
    ("ALL ", "DM1"),
    ("YMST", "YM"),
    ("AMC ", "AMC"),
    ("P40A", "P40A"),
    ("P40B", "P40B"),
    ("P41A", "P41A"),
    ("P50A", "P50A"),
    ("P60A", "P60A"),
    ("P61A", "P61A"),
    ("SNT!", "PRU2"),
    ("MEXX_TP2", "TP2"),
    ("CPLX_TP3", "TP3"),
    ("MEXX", "TP1"),
    ("PM40", "PM40"),
    ("FC-M", "FC-M"),
    ("E.M.S. V6.", "EMSV6"),
    ("MCMD", "MCMD_org"),
    ("STP3", "STP3"),
    ("MTM", "MTM"),
    ("Extended Module:", "XM"),
    ("MLEDMODL", "ML"),
    ("FTM", "FTM"),
    ("MXTX", "MXTX"),
    ("M1.0", "FUZZ"),
    ("MSNG", "TPU"),
    ("YM!", ""),
    ("ST1.2 ModuleINFO", ""),
    ("AudioSculpture10", ""),
    ("MSXS", "MXP"),
    ("COMP", "NPP"),
    ("AN COOL", "TCB"),
    ("TMK", "TMK"),
    ("MSNG", "TPU"),
    ("PRT", "PRT"),
];

static ID_24: &[(&str, &str)] = &[
    ("UNCLEART", "DL"),
    ("DAVELOWE", "DL_deli"),
    ("J.FLOGEL", "JMF"),
    ("BEATHOVEN", "BSS"),
    ("FREDGRAY", "GRAY"),
    ("H.DAVIES", "HD"),
    ("RIFFRAFF", "RIFF"),
    ("!SOPROL!", "SPL"),
    ("F.PLAYER", "FP"),
    ("S.PHIPPS", "CORE"),
    ("DAGLISH!", "BDS"),
];

static ID_26: &[(&str, &str)] = &[
    ("JOSEPH", "RJ"),
];

/// View of the start of the module; any out-of-bounds read gives zero.
struct Buf<'a>(&'a [u8]);

impl Buf<'_> {
    fn b(&self, i: usize) -> u8 {
        self.0.get(i).copied().unwrap_or(0)
    }
    fn w(&self, i: usize) -> usize {
        (self.b(i) as usize) << 8 | self.b(i + 1) as usize
    }
    fn l(&self, i: usize) -> u32 {
        (self.w(i) << 16 | self.w(i + 2)) as u32
    }
    fn at(&self, i: usize, pat: &[u8]) -> bool {
        self.0.get(i..).is_some_and(|b| b.starts_with(pat))
    }
    /// Like `at`, but bytes past the end are zero.
    fn eq(&self, i: usize, pat: &[u8]) -> bool {
        pat.iter().enumerate().all(|(k, &p)| self.b(i + k) == p)
    }
    fn len(&self) -> usize {
        self.0.len()
    }
}

const S15_HEADER: usize = 600;
const S31_HEADER: usize = 1084;

fn tronic(b: &Buf) -> bool {
    let mut a = b.w(2) + b.w(6) + b.w(0xa) + b.w(0xe) + 0x10;
    if a + 2 >= b.len() || a & 1 != 0 {
        return false;
    }
    a += b.w(a);
    a + 8 < b.len() && a & 1 == 0 && b.l(a + 4) == 0x5800b0
}

fn sidmon1(b: &Buf, filesize: usize) -> bool {
    for i in (0..=0x100).step_by(2) {
        if b.w(i) == 0x41fa && i + 2 < filesize && i + 2 < b.len() {
            let a = i + 2 + b.w(i + 2);
            if b.at(a, b" SID-MON BY R.v.VLIET  (c) 1988 ") || b.at(a, b" Ripped with SCX Ripper ") {
                return true;
            }
        }
    }
    b.l(0) == 0x08F90001 && b.l(4) == 0x00BB41FA && matches!(b.w(0x25c), 0x4E75 | 0x4E79)
        || b.w(0) == 0x41FA && b.l(4) == 0xD1E8FFD4 && b.w(8) == 0x43FA && b.w(12) == 0x2288
}

/// TFMX variants. Returns true if detection is complete; `pre` may
/// receive a provisional value even when it is not.
fn tfmx(b: &Buf, pre: &mut &'static str) -> bool {
    let len = b.len();
    if len <= 0x208 {
        return false;
    }
    if b.at(0, b"TFHD") {
        *pre = match b.b(8) {
            1 => "TFHD1.5",
            2 => "TFHDPro",
            3 => "TFHD7V",
            _ => return false,
        };
        return true;
    }
    if !(b.at(0, b"TFMX-SONG ") || b.at(0, b"TFMX_SONG ") || b.at(0, b"TFMX \0\0\x01")
        || b.at(0, b"tfmxsong\0\0\0\x02"))
    {
        return false;
    }
    *pre = "MDAT";
    const OLD: [&[u8; 16]; 6] = [
        b"(Empty)         ", b"0/SB Absolute! (", b"0=endgegner     ",
        b"                ", b"Date : 17.10.90 ", b"Date : 14.10.90 ",
    ];
    if OLD.iter().any(|p| b.at(16, *p)) || b.b(4) == b' ' {
        if b.l(464) == 0 {
            let x = b.w(14);
            // Known TFMX Pro songs that look like TFMX 1.x.
            let pro = x == 0x0e60
                || x == 0x0860 && len > 4645 && b.w(4644) == 0x090c
                || x == 0x0b20 && len > 5121 && b.w(5120) == 0x8c26
                || x == 0x0920 && len > 3977 && b.w(3876) == 0x9305;
            if !pro {
                *pre = "TFMX1.5";
            }
        }
        return true;
    }
    let bmwi = b.w(0xe) == 0x08b0 && b.w(0x140) == 0x000b && b.w(0x1d2) == 0x0200
        && b.l(0x200) == 0xff000000 && b.l(0x204) == 0x01f4ff00;
    let bckid = (b.w(0xe) == 0x0ab0 && b.w(0x140) == 0x0015 || b.w(0xe) == 0x0b00 && b.w(0x140) == 0x0016)
        && b.w(0x1d2) == 0x0200 && b.l(0x200) == 0xeffe0003 && b.l(0x204) == 0x000d0000;
    if bmwi || bckid {
        *pre = "TFMX7V";
        return true;
    }
    let s = match b.l(0x1d0) as i32 { 0 => 0x800, s => s };
    for i in (0..0x3d).step_by(2) {
        if b.w(0x140 + i) == 0 {
            continue;
        }
        let t = (b.w(0x100 + i) as i32 * 16).wrapping_add(s) as u32 as usize;
        let e = (b.w(0x140 + i) as i32 * 16).wrapping_add(s) as u32 as usize;
        if e < len {
            for t in (t..e).step_by(2).take_while(|t| t + 6 < len) {
                if b.w(t) == 0xeffe && b.l(t + 2) == 0x0003ff00 && b.b(t + 6) == 0 {
                    *pre = "TFMX7V";
                    return true;
                }
            }
        }
    }
    let mut e = b.l(0x1d4) as usize;
    let mut t = b.l(0x1d8) as usize;
    if t + 4 < len {
        if t == 0 {
            e = b.l(0x7fc) as usize;
            t = 0x600;
        }
        t = b.l(t) as usize;
        while t < e && e <= i32::MAX as usize && t < len + 4 {
            if b.b(t) > 63 {
                *pre = "MDST";
                return true;
            }
            t += 4;
        }
    }
    false
}

/// Expected size of a module, or `None` if it is not one.
fn modlen(b: &Buf, header: usize) -> Option<usize> {
    if header > b.len() {
        return None;
    }
    let (instruments, plist) = if header == S15_HEADER { (15, header - 128) } else { (31, header - 132) };
    let max = (0..128).map(|i| b.b(plist + i)).max().unwrap() as usize;
    if max > 100 {
        return None;
    }
    let samples: usize = (0..instruments).map(|i| 2 * b.w(42 + i * 30)).sum();
    Some(header + (max + 1) * 1024 + samples)
}

#[derive(Default)]
struct Patterns {
    /// Number of uses of each effect (16.. for the extended effects).
    fx: [u32; 32],
    arg: [u8; 16],
    odd_notes: u32,
    in_octaves: bool,
}

fn scan_patterns(b: &Buf, header: usize, count: usize) -> Patterns {
    let mut p = Patterns { in_octaves: true, ..Default::default() };
    for i in 0..count * 256 {
        let o = header + i * 4;
        if o + 4 > b.len() {
            eprintln!("uade: mod pattern beyond file size: {} > {}", o + 4, b.len());
            break;
        }
        let fx = (b.b(o + 2) & 0xf) as usize;
        let arg = b.b(o + 3);
        let note = b.w(o) & 0xfff;
        if i > 0 && note > 0 {
            if !(57..=1712).contains(&note) {
                p.odd_notes += 1;
                p.in_octaves = false;
            } else if !(113..=856).contains(&note) {
                p.odd_notes += 1;
            }
        }
        match fx {
            14 => p.fx[(arg >> 4) as usize + 16] += 1,
            15 => p.fx[if arg > 0x1f { 14 } else { 15 }] += 1,
            0 => p.fx[0] += (arg != 0) as u32,
            _ => p.fx[fx] += 1,
        }
        if fx != 14 {
            p.arg[fx] = p.arg[fx].max(arg);
        }
    }
    p
}

fn has_companion(path: &str) -> bool {
    [".nt", ".NT", ".as", ".AS"].iter().any(|e| std::fs::File::open(format!("{path}{e}")).is_ok())
}

/// Modules with 31 instruments.
fn mod31(b: &Buf, filesize: usize, path: &str) -> Option<&'static str> {
    let id = |s: &[u8]| b.at(S31_HEADER - 4, s);
    if id(b"M&K!") || id(b"FEST") {
        return Some("MOD_NTKAMP");
    }
    if id(b"M!K!") {
        return Some("MOD");
    }
    if id(b"N.T.") {
        return Some("MOD_NTK2");
    }
    if id(b"FLT4") || id(b"FLT8") || id(b"EXO4") || id(b"EXO8") {
        return Some(match (has_companion(path), b.b(0x43b) == b'4') {
            (true, true) => "MOD_ADSC4",
            (true, false) => "MOD_ADSC8",
            (false, true) => "MOD_FLT4",
            (false, false) => "MOD_FLT8",
        });
    }
    let size = modlen(b, S31_HEADER)?;
    if !id(b"M.K.") && !id(b".M.K") {
        return None;
    }
    if size != filesize {
        eprintln!("uade: mod32check - file size is {filesize} but the calculated size is {size} ({path})");
    }
    if size > filesize {
        eprintln!("uade: mod32check - file seems truncated and may be played incorrectly ({path})");
    } else if size < filesize {
        eprintln!("uade: mod32check - file has trailing garbage behind the actual module data ({path})");
    }

    // Loop lengths of the instruments without a loop offset.
    let (mut slen_one, mut slen_zero, mut noslen_one, mut noslen_zero) = (0, 0, 0, 0);
    let mut finetune = false;
    for i in 0..31 {
        let slen = b.w(42 + i * 30) * 2;
        let srep = b.w(46 + i * 30) * 2;
        let sreplen = b.w(48 + i * 30) * 2;
        let fine = b.b(44 + i * 30);
        if b.b(45 + i * 30) > 64 || fine > 15 {
            return None;
        }
        finetune |= fine != 0;
        if slen > 0 && srep + sreplen > slen {
            return Some("MOD_DOC");
        }
        if srep == 0 {
            match (slen > 0, sreplen) {
                (true, 2) => slen_one += 1,
                (true, 0) => slen_zero += 1,
                (true, _) => {}
                (false, 0) => noslen_zero += 1,
                (false, _) => noslen_one += 1,
            }
        }
    }
    let max = (0..128).map(|i| b.b(1080 - 128 + i)).max().unwrap() as usize;
    if max > 100 {
        return None;
    }
    let p = scan_patterns(b, S31_HEADER - 4, max);
    if p.odd_notes > 1 && p.in_octaves {
        eprintln!("uade: mod32check - rejected, file uses extended note periods ({path})");
        return Some("MOD_PC");
    }
    let restart = b.b(0x3b7);
    if finetune || p.fx[17..].iter().any(|&n| n != 0) {
        return Some(if restart != 0x7f && restart != 0x78 { "MOD_COMP" } else { "MOD" });
    }
    if restart == 0x7f && slen_zero <= slen_one && noslen_zero <= noslen_one {
        return Some("MOD");
    }
    if restart > 0x7f {
        return Some("MOD_COMP");
    }
    if restart == 0 && slen_zero > slen_one && noslen_zero > noslen_one && p.fx[16] == 0 && p.odd_notes <= 1 {
        return Some("MOD_COMP");
    }
    if p.fx[5] != 0 || p.fx[6] != 0 || p.fx[7] != 0 || p.fx[9] != 0 {
        return Some("MOD_COMP");
    }
    if restart > 0 && restart <= b.b(0x3b6) && slen_zero <= slen_one && noslen_zero == 1 && noslen_zero <= noslen_one {
        return Some("MOD_NTK1");
    }
    if restart < 0x80 && p.fx[14] == 0 && slen_zero <= slen_one && noslen_zero >= noslen_one {
        return Some("MOD_NTK");
    }
    Some("MOD_COMP")
}

/// Modules with 15 instruments.
fn mod15(b: &Buf, filesize: usize, path: &str) -> Option<&'static str> {
    const DOC: Option<&str> = Some("MOD15");
    const UST: Option<&str> = Some("MOD15_UST");
    const MASTER: Option<&str> = Some("MOD15_MST");
    const ST_IV: Option<&str> = Some("MOD15_ST-IV");

    if b.len() < 2652 || filesize < 2652 {
        return None;
    }
    let size = modlen(b, S15_HEADER)?;
    if size != filesize {
        eprintln!("uade: mod15check - file size is {filesize} but calculated size for a mod file is {size} ({path}).");
    }
    if size > filesize {
        eprintln!("uade: mod15check - file is truncated and won't get played ({path})");
        return None;
    }
    if size + 100 < filesize {
        eprintln!("uade: mod15check - rejected for too much trailing garbage ({path})");
        return None;
    }
    if size < filesize {
        eprintln!("uade: mod15check - file has trailing garbage behind the actual module data. Please fix it. ({path})");
    }
    if b.b(0x1d6) == 0 || b.b(0x1d6) >= 0x81 || b.b(0x1f3) == 1 {
        return None;
    }
    let max = (0..128).map(|i| b.b(600 - 128 + i)).max().unwrap().max(1) as usize;
    if max > 63 {
        return None;
    }

    let (mut empty_noloop, mut empty_silent, mut loop_too_long, mut loop_overflow, mut st_disk) = (0, 0, 0, 0, 0);
    for i in 0..15 {
        let vol = b.b(45 + i * 30);
        let slen = b.w(42 + i * 30);
        let srep = b.w(46 + i * 30);
        let sreplen = b.w(48 + i * 30) * 2;
        if vol > 64 && b.b(44 + i * 30) != 0 {
            return None;
        }
        if slen == 0 {
            empty_silent += (vol == 0) as u32;
            empty_noloop += (sreplen == 0) as u32;
        } else {
            loop_too_long += (srep + sreplen > slen * 2) as u32;
        }
        loop_overflow += (slen <= 9999 && sreplen + srep > 0xffff) as u32;
        let n = 20 + i * 30;
        st_disk += (b.b(n + 5) == b':' && b.b(n + 2) == b'-' && (b.at(n, b"ST") || b.at(n, b"st"))) as u32;
    }

    let p = scan_patterns(b, S15_HEADER, max);
    if p.odd_notes > 1 && p.in_octaves {
        return None;
    }
    if p.fx[5..10].iter().any(|&n| n != 0) {
        return ST_IV;
    }
    if p.fx[0xc..0x11].iter().any(|&n| n != 0) {
        return if p.fx[0xd] != 0 && p.arg[0xd] != 0 {
            ST_IV
        } else if p.fx[0xb] != 0 || p.fx[0xd] != 0 || p.fx[0xa] != 0 || p.arg[1] > 0xe || p.arg[2] > 0xe {
            DOC
        } else {
            MASTER
        };
    }
    if (1..0x1f).contains(&p.arg[1]) || (1..0x1f).contains(&p.arg[2]) || p.fx[0] > 2 {
        return DOC;
    }
    if p.fx[1] > 0 || p.fx[2] > 0 {
        return UST;
    }
    if st_disk != 0 && empty_silent == 0 && empty_noloop == 0 && b.b(0x1d7) == 120 {
        return MASTER;
    }
    if loop_too_long == 0 && loop_overflow == 0 && (st_disk == 0 || b.b(0x1d7) != 120) {
        return UST;
    }
    MASTER
}

/// Returns the prefix of the recognised format, an empty string if there is none,
/// "reject" or "packed" for files to be refused.
pub fn detect(data: &[u8], filesize: usize, path: &str) -> &'static str {
    let b = &Buf(data);
    let len = b.len();
    let c = |i: usize| b.b(i);
    let id = |i: usize, s: &[u8]| b.eq(i, s);
    let jmps = |n: usize| (0..n).all(|i| b.w(i * 4) == 0x4efa);
    let mut pre = "";

    if len >= 44 && id(0, b"RIFF") && id(8, b"WAVEfmt ") && id(36, b"data") {
        return "reject";
    }
    if let Some(m) = mod31(b, filesize, path) {
        return m;
    }
    let digit = |i: usize| c(i).is_ascii_digit();

    if len > 0x43b
        && (digit(0x438) && digit(0x439) && id(0x43a, b"CH") || digit(0x438) && id(0x439, b"CHN")
            || id(0x438, b"TDZ") || id(0x438, b"OCTA") || id(0x438, b"CD81"))
    {
        return "MOD_PC";
    }
    if id(0x2c, b"SCRM") {
        return "S3M";
    }
    if c(0) == 0x60 && c(2) == 0x60 && (b.w(4) == 0x48e7 || b.w(4) == 0x41fa)
        || b.w(0) == 0x6000 && b.w(4) == 0x6000 && b.w(8) == 0x48e7
        || b.w(0) == 0x6000 && b.w(4) == 0x6000 && b.w(8) == 0x6000 && b.w(12) == 0x6000 && b.w(16) == 0x48e7
    {
        return "SOG";
    }
    if len > 0x34f && id(0x348, b".ZADS89.") {
        return "MKII";
    }
    if [0, 8, 0x10, 0x18].iter().all(|&i| b.w(i) == 0x2b7c)
        && b.l(0x20) == 0x303c00ff && b.l(0x24) == 0x32004eb9 && b.w(0x2c) == 0x4e75
    {
        return "JPO";
    }
    if sidmon1(b, filesize) {
        return "SID1";
    }
    if jmps(3) && c(2) == 0 && c(6) == 6 && c(10) == 7 {
        return match (c(3), c(7), c(11)) {
            (0x2a, 0xfc, 0x7c) => "SA_old",
            (0x1a, 0xc6, 0x3a) => "SA",
            _ => "",
        };
    }
    if jmps(4) {
        let fred = (0x10..256).step_by(2)
            .any(|i| b.w(i) == 0x4e75 && b.w(i + 2) == 0x47fa && b.w(i + 12) == 0x4e75);
        return if fred { "FRED" } else { "" };
    }
    if b.at(0x16c, b"sa-team 89") && b.at(0x234, b"dynamite89") {
        return "MA";
    }
    if b.l(0) == 0x28 && (0x34..=0x64).contains(&c(7)) && c(0x20) == 0x21
        && (c(0x21) == 0x54 || c(0x21) == 0x44) && b.w(0x22) == 0xffff
    {
        return "SA-P";
    }
    if jmps(3) {
        let t = b.w(2);
        let mon = t + 9 < len && b.w(2 + t) == 0x4bfa && b.w(6 + t) == 0x08ad && b.w(8 + t) == 0;
        return if mon { "MON" } else { "" };
    }
    if b.l(0) == 0x02390001 && b.w(8) == 0x6602 && b.w(10) == 0x4e75 && b.w(12) == 0x7800 && b.w(14) == 0x1839 {
        return "MON_old";
    }
    if b.l(0) == 0x48e7f1fe && b.w(4) == 0x6100 {
        let t = b.w(6);
        let dw = t + 17 < len && (0..10).step_by(2).any(|i| b.w(6 + t + i) == 0x47fa);
        return if dw { "DW" } else { "" };
    }
    if b.l(0) == 0x13fc0040 && b.w(8) == 0x4e71 && b.w(10) == 0x0439 && b.w(12) == 1
        && b.w(18) == 0x66f4 && b.w(20) == 0x4e75 && b.l(22) == 0x48e7fffe
    {
        return "EX";
    }
    let simple: &[(usize, &[u8], &'static str)] = &[
        (0x3a, b"SIDMON II", "SID2"),
        (0x28, b"RON_KLAREN", "CM"),
        (0x3e, b"ACTIONAM", "AST"),
        (26, b"V.2", "BP"),
        (26, b"V.3", "BP3"),
        (60, b"SONG", "SFX13"),
        (124, b"SO31", "SFX20"),
        (0x1a, b"EXIT", "AAM"),
        (8, b"EMODEMIC", "EMOD"),
        (4, b" **** Player by Jochen Hippel 1990 **** ", "S7G"),
    ];
    if let Some(s) = simple.iter().find(|s| b.at(s.0, s.1)) {
        return s.2;
    }
    if id(0, b"MMD") {
        if (b'0'..b'4').contains(&c(3)) {
            let s = (b.l(8) as i32).wrapping_add(768);
            if s >= 0 && (s as usize) < len {
                let s = s as usize;
                let (flags, flags2) = (c(s.wrapping_sub(1)), c(s));
                return if flags2 & 0x80 != 0 {
                    "MMD3" // software mixing
                } else if flags & 0x40 != 0 {
                    "OCTAMED" // 5 to 8 channels
                } else {
                    "MED"
                };
            }
        }
        return "";
    }
    if tfmx(b, &mut pre) {
        return pre;
    }
    if id(0, b"THX") {
        return if c(3) <= 1 { "AHX" } else { pre };
    }
    if id(1, b"MUGICIAN") {
        return if c(9) == b'2' { "MUG2" } else { "MUG" };
    }
    if id(0, b"LME\0") {
        return if len >= 4 { "LME" } else { pre };
    }
    if id(0, b"PSA\0") {
        return if len >= 4 { "PSA" } else { pre };
    }
    if id(0, b"Synth") && c(6) == b'.' && c(8) == 0 && (c(5) == b'2' || c(5) == b'3') {
        return "SYN";
    }
    if len > 0xbc9 && id(0xbc6, b".FNL") {
        return "DM2";
    }
    if id(0, b"RJP") {
        return if id(4, b"SMOD") { "RJP" } else { "" };
    }
    if id(0, b"FORM") {
        return if id(8, b"SMUS") { "SMUS" } else { pre };
    }
    if tronic(b) {
        return "TRONIC";
    }
    if b.at(0, b"ADRVPACK\0\0\0") && len >= 12 && c(11) != 0 {
        return "APS";
    }
    if len > 0x43b && id(0x438, b"PWR.") {
        return "PPK";
    }
    if len > 0x103 && id(0x100, b"SKYT") {
        return "SKT";
    }
    if len > 0x5bb && (id(0x5b8, b"IT10") || id(0x5b8, b"MTN\0")) {
        return "ICE";
    }
    if len > 0x3bb && id(0x3b8, b"KRIS") {
        return "KRIS";
    }
    for (off, table) in [(0, ID_0), (0x24, ID_24), (0x26, ID_26)] {
        if let Some((_, e)) = table.iter().find(|(p, _)| b.at(off, p.as_bytes())) {
            return e;
        }
    }
    if id(0, b"XPKF") && b.l(4) as usize + 8 == filesize && id(8, b"SQSH") {
        eprintln!("uade: The file is SQSH packed. Please depack first. You may use, for example, \
                   amigadepacker: https://gitlab.com/heikkiorsila/amigadepacker");
        return "packed";
    }
    if let Some(m) = mod15(b, filesize, path) {
        return m;
    }
    if b.l(0) == 0x3f3 {
        // Amiga executable: look for "DELIRIUM", then the DeliTags.
        let i = c(0xb) as usize * 4 + 0x1c;
        if i + 0x42 < len {
            let hit = |t: usize| {
                c(i + t) == b'D' || c(i + t + 1) == b'E' || c(i + t + 2) == b'L' || c(i + t + 3) == b'I'
            };
            if let Some(t) = (0..0x40).find(|&t| hit(t)) {
                let s = b.w(i + t + 10) + i;
                if s + 0x33 < len && (0..0x30).step_by(4).any(|k| b.l(k + s) == 0x80004455) {
                    return "CUST";
                }
            }
        }
        return pre;
    }
    if c(12) == 0 {
        let s = (c(13) as usize + 1) * 14;
        if s + 91 < len && id(80 + s, b"patt") && id(87 + s, b" patt") {
            return "PUMA";
        }
    }
    pre
}
