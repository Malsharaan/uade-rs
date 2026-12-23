//! 68020 decoding table, built from `table68k` (port of readcpu.c).

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[repr(u8)]
pub enum Mode {
    Dreg, Areg, Aind, Aipi, Apdi, Ad16, Ad8r, AbsW, AbsL, PC16, PC8r,
    Imm, Imm0, Imm1, Imm2, ImmI, None, Illegal,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[repr(u8)]
pub enum Size { B, W, L }

#[allow(non_camel_case_types, clippy::upper_case_acronyms)]
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[repr(u8)]
pub enum M {
    ILLG, OR, AND, EOR, ORSR, ANDSR, EORSR, SUB, SUBA, SUBX, SBCD, ADD, ADDA, ADDX, ABCD,
    NEG, NEGX, NBCD, CLR, NOT, TST, BTST, BCHG, BCLR, BSET, CMP, CMPA, MVPRM, MVPMR,
    MOVE, MOVEA, MVSR2, MV2SR, SWAP, EXG, EXT, MVMEL, MVMLE, TRAP, MVR2USP, MVUSP2R, NOP,
    RESET, RTE, RTD, LINK, UNLK, RTS, STOP, TRAPV, RTR, JSR, JMP, BSR, Bcc, LEA, PEA, DBcc,
    Scc, DIVU, DIVS, MULU, MULS, CHK, CHK2, ASR, ASL, LSR, LSL, ROL, ROR, ROXL, ROXR,
    ASRW, ASLW, LSRW, LSLW, ROLW, RORW, ROXLW, ROXRW, MOVE2C, MOVEC2, CAS, CAS2, MULL, DIVL,
    BFTST, BFEXTU, BFCHG, BFEXTS, BFCLR, BFFFO, BFSET, BFINS, PACK, UNPK, TAS, BKPT, CALLM,
    RTM, TRAPcc, MOVES,
}

fn mnemonic(name: &str) -> M {
    macro_rules! table { ($($m:ident),* $(,)?) => { match name { $(stringify!($m) => M::$m,)* _ => M::ILLG } } }
    if name == "CMPM" {
        return M::CMP;
    }
    table!(
        OR, AND, EOR, ORSR, ANDSR, EORSR, SUB, SUBA, SUBX, SBCD, ADD, ADDA, ADDX, ABCD, NEG, NEGX,
        NBCD, CLR, NOT, TST, BTST, BCHG, BCLR, BSET, CMP, CMPA, MVPRM, MVPMR, MOVE, MOVEA, MVSR2,
        MV2SR, SWAP, EXG, EXT, MVMEL, MVMLE, TRAP, MVR2USP, MVUSP2R, NOP, RESET, RTE, RTD, LINK,
        UNLK, RTS, STOP, TRAPV, RTR, JSR, JMP, BSR, Bcc, LEA, PEA, DBcc, Scc, DIVU, DIVS, MULU,
        MULS, CHK, CHK2, ASR, ASL, LSR, LSL, ROL, ROR, ROXL, ROXR, ASRW, ASLW, LSRW, LSLW, ROLW,
        RORW, ROXLW, ROXRW, MOVE2C, MOVEC2, CAS, CAS2, MULL, DIVL, BFTST, BFEXTU, BFCHG, BFEXTS,
        BFCLR, BFFFO, BFSET, BFINS, PACK, UNPK, TAS, BKPT, CALLM, RTM, TRAPcc, MOVES,
    )
}

#[derive(Clone, Copy, Debug)]
pub struct Op {
    pub m: M,
    pub size: Size,
    pub smode: Mode,
    pub dmode: Mode,
    /// Source register number or short immediate value.
    pub sreg: i8,
    pub dreg: i8,
    pub cc: u8,
    /// True if the instruction is privileged on the 68020.
    pub privileged: bool,
    /// Duration in cycles (static, as in UADE).
    pub cycles: u8,
}

const ILLEGAL: Op = Op {
    m: M::ILLG, size: Size::L, smode: Mode::None, dmode: Mode::None,
    sreg: 0, dreg: 0, cc: 0, privileged: false, cycles: 4,
};

fn mode_from_str(s: &[u8]) -> Mode {
    match &s[..4] {
        b"Dreg" => Mode::Dreg, b"Areg" => Mode::Areg, b"Aind" => Mode::Aind, b"Apdi" => Mode::Apdi,
        b"Aipi" => Mode::Aipi, b"Ad16" => Mode::Ad16, b"Ad8r" => Mode::Ad8r, b"absw" => Mode::AbsW,
        b"absl" => Mode::AbsL, b"PC16" => Mode::PC16, b"PC8r" => Mode::PC8r, b"Immd" => Mode::Imm,
        _ => panic!("table68k : mode inconnu"),
    }
}

fn mode_from_mr(mode: u32, reg: u32) -> Mode {
    match mode {
        0 => Mode::Dreg, 1 => Mode::Areg, 2 => Mode::Aind, 3 => Mode::Aipi,
        4 => Mode::Apdi, 5 => Mode::Ad16, 6 => Mode::Ad8r,
        _ => match reg {
            0 => Mode::AbsW, 1 => Mode::AbsL, 2 => Mode::PC16, 3 => Mode::PC8r, 4 => Mode::Imm,
            _ => Mode::Illegal,
        },
    }
}

/// Values of an opcode's variable fields, indexed by the pattern letter.
struct Bits { val: [u32; 128], cnt: [u32; 128] }

/// Parses an operand. Returns `None` if the opcode does not match the pattern.
fn operand(s: &[u8], pos: &mut usize, b: &Bits) -> Option<(Mode, i8)> {
    let c = s[*pos];
    *pos += 1;
    let v = |c: u8| b.val[c as usize];
    match c {
        b'D' | b'A' => {
            let reg = v(s[*pos]) as i8;
            *pos += 1;
            let mut mode = if c == b'D' { Mode::Dreg } else { Mode::Areg };
            if c == b'A' && *pos < s.len() {
                if s[*pos] == b'p' { mode = Mode::Apdi; *pos += 1; }
                else if s[*pos] == b'P' { mode = Mode::Aipi; *pos += 1; }
            }
            Some((mode, reg))
        }
        b'#' => {
            let k = s[*pos];
            *pos += 1;
            Some(match k {
                b'z' => (Mode::Imm, 0),
                b'0' => (Mode::Imm0, 0),
                b'1' => (Mode::Imm1, 0),
                b'2' => (Mode::Imm2, 0),
                b'i' => (Mode::ImmI, v(b'i') as u8 as i8),
                _ => (Mode::ImmI, v(k) as i8),
            })
        }
        b'd' | b's' => {
            let (mb, rb) = if c == b'd' { (b'd', b'D') } else { (b's', b'S') };
            let reg = v(rb);
            let mut mode = mode_from_mr(v(mb), reg);
            if mode == Mode::Illegal {
                return None;
            }
            if *pos < s.len() && s[*pos] == b'[' {
                *pos += 1;
                let end = *pos + s[*pos..].iter().position(|&x| x == b']').unwrap();
                let list = &s[*pos..end];
                *pos = end + 1;
                if list[0] == b'!' {
                    if list[1..].split(|&x| x == b',').any(|m| mode_from_str(m) == mode) {
                        return None;
                    }
                } else if list.len() > 4 && list[4] == b'-' {
                    if mode_from_str(list) != mode {
                        return None;
                    }
                    mode = mode_from_str(&list[5..]);
                } else {
                    if !list.split(|&x| x == b',').any(|m| mode_from_str(m) == mode) {
                        return None;
                    }
                    return Some((mode, reg as i8));
                }
            }
            if c == b'd' && matches!(mode, Mode::Imm | Mode::PC16 | Mode::PC8r) {
                return None;
            }
            Some((mode, reg as i8))
        }
        _ => panic!("table68k: unknown operand"),
    }
}

pub fn build_table() -> Vec<Op> {
    let mut table = vec![ILLEGAL; 65536];
    for line in include_str!("../../data/table68k").lines() {
        if line.starts_with('%') || line.trim().is_empty() {
            continue;
        }
        let mut f = line.splitn(6, ':');
        let pattern: Vec<u8> = f.next().unwrap().bytes().filter(|c| *c != b' ').collect();
        let levels = f.next().unwrap().as_bytes();
        let (clev, plev) = (levels[0] - b'0', levels[1] - b'0');
        let text = f.nth(3).unwrap().trim();
        if clev > 2 {
            continue; // FPU and MMU: absent, as in UADE's configuration
        }
        assert_eq!(pattern.len(), 16);
        let nvar = pattern.iter().filter(|c| !matches!(c, b'0' | b'1')).count();
        for variant in 0u32..1 << nvar {
            let mut b = Bits { val: [0; 128], cnt: [0; 128] };
            let mut opc = 0u32;
            let mut left = nvar;
            for &c in &pattern {
                let bit = match c {
                    b'0' => 0,
                    b'1' => 1,
                    _ => {
                        left -= 1;
                        let bit = (variant >> left) & 1;
                        b.val[c as usize] = b.val[c as usize] << 1 | bit;
                        b.cnt[c as usize] += 1;
                        bit
                    }
                };
                opc = opc << 1 | bit;
            }
            if let Some(op) = decode_one(text, &mut b, plev) {
                table[opc as usize] = op;
            }
        }
    }
    table
}

fn decode_one(text: &str, b: &mut Bits, plev: u8) -> Option<Op> {
    if b.val[b'j' as usize] == 0 {
        b.val[b'j' as usize] = 8;
    }
    if b.val[b'z' as usize] == 3 || b.val[b'C' as usize] == 1 {
        return None;
    }
    if b.cnt[b'I' as usize] > 0 {
        let v = b.val[b'I' as usize];
        if v == 0 || v == 0xff {
            return None;
        }
        b.val[b'i' as usize] = v;
    }
    if b.cnt[b'C' as usize] > 0 {
        b.val[b'c' as usize] = b.val[b'C' as usize];
    }
    let mut words = text.split_whitespace();
    let mut name = words.next().unwrap();
    let mut size = Size::L;
    if let Some(dot) = name.find('.') {
        size = match name.as_bytes()[dot + 1] {
            b'B' => Size::B,
            b'W' => Size::W,
            b'L' => Size::L,
            _ => [Size::B, Size::W, Size::L][b.val[b'z' as usize] as usize],
        };
        name = &name[..dot];
    }
    let dir = if b.val[b'f' as usize] == 0 { "R" } else { "L" };
    let m = mnemonic(&name.replace('f', dir));
    if m == M::ILLG {
        assert_eq!(name, "ILLEGAL");
        return None;
    }
    let (mut smode, mut dmode, mut sreg, mut dreg) = (Mode::None, Mode::None, 0, 0);
    if let Some(ops) = words.next() {
        let s = ops.as_bytes();
        let mut pos = 0;
        (smode, sreg) = operand(s, &mut pos, b)?;
        if smode == Mode::Areg && size == Size::B {
            return None;
        }
        if pos < s.len() && s[pos] == b',' {
            pos += 1;
            (dmode, dreg) = operand(s, &mut pos, b)?;
            if dmode == Mode::Areg && size == Size::B {
                return None;
            }
        }
    }
    if matches!(m, M::BTST | M::BSET | M::BCLR | M::BCHG) {
        size = if dmode == Mode::Dreg { Size::L } else { Size::B };
    }
    let privileged = match plev {
        0 => false,
        1 | 2 => true,
        _ => size != Size::B,
    };
    let mut op = Op {
        m, size, smode, dmode, sreg, dreg, privileged, cycles: 0,
        cc: b.val[b'c' as usize] as u8,
    };
    op.cycles = cycles(&op);
    Some(op)
}

fn is_mem(m: Mode) -> bool {
    matches!(m, Mode::Aind | Mode::Aipi | Mode::Apdi | Mode::Ad16 | Mode::Ad8r
        | Mode::AbsW | Mode::AbsL | Mode::PC16 | Mode::PC8r)
}

/// Cost of a `genamode`: extension words, plus a memory read if `fetch`.
fn ea(m: Mode, size: Size, fetch: bool) -> u8 {
    let mem = if size == Size::L { 4 } else { 2 };
    let ext = match m {
        Mode::Ad16 | Mode::AbsW | Mode::PC16 | Mode::Imm0 | Mode::Imm1 => 2,
        Mode::AbsL | Mode::Imm2 => 4,
        Mode::Imm => mem,
        _ => 0,
    };
    ext + if fetch && is_mem(m) { mem } else { 0 }
}

/// Cost of a `genastore`.
fn st(m: Mode, size: Size) -> u8 {
    if !is_mem(m) { 0 } else if size == Size::L { 4 } else { 2 }
}

/// Reproduces `insn_n_cycles` from gencpu.c.
fn cycles(op: &Op) -> u8 {
    use Size::*;
    let (s, d, z) = (op.smode, op.dmode, op.size);
    let src = ea(s, z, true);
    let dst = ea(d, z, true);
    2 + match op.m {
        M::OR | M::AND | M::EOR | M::SUB | M::SUBX | M::SBCD | M::ADD | M::ADDX | M::ABCD
        | M::BCHG | M::BCLR | M::BSET | M::CAS => src + dst + st(d, z),
        M::BTST | M::CMP | M::CHK => src + dst,
        M::ORSR | M::EORSR | M::ANDSR | M::TST | M::STOP | M::TRAP | M::MVR2USP | M::BSR | M::Bcc
        | M::MOVE2C | M::MOVEC2 | M::CAS2 | M::TRAPcc | M::DBcc => src + if op.m == M::DBcc { dst } else { 0 },
        M::SUBA | M::ADDA | M::CMPA => src,
        M::NEG | M::NEGX | M::NBCD | M::NOT | M::TAS | M::ASRW | M::ASLW | M::LSRW | M::LSLW
        | M::ROLW | M::RORW | M::ROXLW | M::ROXRW => src + st(s, z),
        M::CLR | M::Scc => ea(s, z, false) + st(s, z),
        M::MVPRM | M::MVPMR | M::PACK | M::UNPK => 2,
        M::MOVE => src + ea(d, z, false) + st(d, z),
        M::MOVEA => src,
        M::MVSR2 => ea(s, W, false) + st(s, W),
        M::MV2SR => ea(s, W, true),
        M::MVMEL | M::MVMLE => 2 + ea(d, z, false),
        M::RTE => 8,
        M::RTD => 4 + src,
        M::LINK => 4 + dst,
        M::UNLK => 4,
        M::RTR => 6,
        M::JSR | M::JMP => ea(s, z, false),
        M::LEA => ea(s, z, false),
        M::PEA => ea(s, z, false) + 4,
        M::DIVU => ea(s, W, true) + 68,
        M::DIVS => ea(s, W, true) + 72,
        M::MULU | M::MULS => ea(s, W, true) + 32,
        M::CHK2 => src + ea(d, z, false),
        M::MULL | M::DIVL => src + dst,
        M::MOVES => src + ea(d, z, false) + st(d, z) + dst,
        M::BFTST | M::BFEXTU | M::BFCHG | M::BFEXTS | M::BFCLR | M::BFFFO | M::BFSET | M::BFINS =>
            src + ea(d, L, false),
        M::SWAP | M::EXG | M::EXT | M::MVUSP2R | M::NOP | M::RESET | M::RTS | M::TRAPV
        | M::BKPT | M::CALLM | M::RTM | M::ILLG => 0,
        M::ASR | M::ASL | M::LSR | M::LSL | M::ROL | M::ROR | M::ROXL | M::ROXR => 0,
    }
}

#[cfg(test)]
mod tests {
    /// Prints `opcode cycles` for comparison with cpuemu.c.
    #[test]
    fn dump_cycles() {
        let t = super::build_table();
        assert_eq!(t.iter().filter(|o| o.m != super::M::ILLG).count() > 40000, true);
        if let Ok(path) = std::env::var("UADE_DUMP_CYCLES") {
            let mut s = String::new();
            for (i, o) in t.iter().enumerate() {
                if o.m != super::M::ILLG {
                    s += &format!("{} {}\n", i, o.cycles);
                }
            }
            std::fs::write(path, s).unwrap();
        }
    }
}
