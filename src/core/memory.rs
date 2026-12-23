//! Memory map of the emulated Amiga (port of memory.c).

use super::Core;

pub const CHIP_SIZE: usize = 0x80_0000;
const CHIP_MASK: u32 = CHIP_SIZE as u32 - 1;
const KICK_SIZE: usize = 0x8_0000;
const KICK_MASK: u32 = KICK_SIZE as u32 - 1;
/// Guard bytes after each area, for accesses straddling its end.
pub const SLACK: usize = 16;

pub struct Memory {
    pub chip: Vec<u8>,
    /// Missing Kickstart ROM: area filled with zeros.
    pub kick: Vec<u8>,
}

impl Memory {
    pub fn new() -> Self {
        Memory { chip: vec![0; CHIP_SIZE + SLACK], kick: vec![0; KICK_SIZE + SLACK] }
    }

    #[inline]
    pub fn chip_w(&self, addr: u32) -> u16 {
        let a = (addr & CHIP_MASK) as usize;
        u16::from_be_bytes([self.chip[a], self.chip[a + 1]])
    }

    #[inline]
    fn chip_l(&self, addr: u32) -> u32 {
        let a = (addr & CHIP_MASK) as usize;
        u32::from_be_bytes(self.chip[a..a + 4].try_into().unwrap())
    }

    fn kick_n(&self, addr: u32, n: usize) -> u32 {
        let a = (addr & KICK_MASK) as usize;
        self.kick[a..a + n].iter().fold(0, |v, &b| v << 8 | b as u32)
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Bank { Chip, Kick, Cia, Custom, Clock, Dummy }

#[inline]
pub fn bank(addr: u32) -> Bank {
    match addr >> 16 {
        0x00..=0x7f | 0xe0..=0xf7 => Bank::Chip,
        0xa0..=0xbf => Bank::Cia,
        0xdc => Bank::Clock,
        0xc0..=0xdf => Bank::Custom,
        0xf8..=0xff => Bank::Kick,
        _ => Bank::Dummy,
    }
}

impl Core {
    pub fn get_long(&mut self, a: u32) -> u32 {
        match bank(a) {
            Bank::Chip => self.mem.chip_l(a),
            Bank::Kick => self.mem.kick_n(a, 4),
            Bank::Custom => {
                let hi = self.custom_wget(a & 0xfffe) as u32;
                hi << 16 | self.custom_wget(a.wrapping_add(2) & 0xfffe) as u32
            }
            Bank::Cia => self.cia_bget(a.wrapping_add(3)) as u32,
            Bank::Clock => self.clock_bget(a.wrapping_add(3)),
            Bank::Dummy => 0,
        }
    }

    pub fn get_word(&mut self, a: u32) -> u32 {
        match bank(a) {
            Bank::Chip => self.mem.chip_w(a) as u32,
            Bank::Kick => self.mem.kick_n(a, 2),
            Bank::Custom => self.custom_wget(a) as u32,
            Bank::Cia => self.cia_bget(a.wrapping_add(1)) as u32,
            Bank::Clock => self.clock_bget(a.wrapping_add(1)),
            Bank::Dummy => 0,
        }
    }

    pub fn get_byte(&mut self, a: u32) -> u32 {
        match bank(a) {
            Bank::Chip => self.mem.chip[(a & CHIP_MASK) as usize] as u32,
            Bank::Kick => self.mem.kick_n(a, 1),
            Bank::Custom => (self.custom_wget(a & 0xfffe) as u32) >> if a & 1 != 0 { 0 } else { 8 },
            Bank::Cia => self.cia_bget(a) as u32,
            Bank::Clock => self.clock_bget(a),
            Bank::Dummy => 0,
        }
    }

    pub fn put_long(&mut self, a: u32, v: u32) {
        match bank(a) {
            Bank::Chip => {
                let i = (a & CHIP_MASK) as usize;
                self.mem.chip[i..i + 4].copy_from_slice(&v.to_be_bytes());
            }
            Bank::Custom => {
                self.custom_wput(a & 0xfffe, (v >> 16) as u16);
                self.custom_wput(a.wrapping_add(2) & 0xfffe, v as u16);
            }
            Bank::Cia => self.cia_bput(a.wrapping_add(3), v as u8),
            Bank::Kick | Bank::Clock | Bank::Dummy => {}
        }
    }

    pub fn put_word(&mut self, a: u32, v: u32) {
        match bank(a) {
            Bank::Chip => {
                let i = (a & CHIP_MASK) as usize;
                self.mem.chip[i..i + 2].copy_from_slice(&(v as u16).to_be_bytes());
            }
            Bank::Custom => self.custom_wput(a, v as u16),
            Bank::Cia => self.cia_bput(a.wrapping_add(1), v as u8),
            Bank::Kick | Bank::Clock | Bank::Dummy => {}
        }
    }

    pub fn put_byte(&mut self, a: u32, v: u32) {
        match bank(a) {
            Bank::Chip => self.mem.chip[(a & CHIP_MASK) as usize] = v as u8,
            Bank::Custom => self.custom_wput(a, (v as u16) << 8 | (v & 0xff) as u16),
            Bank::Cia => self.cia_bput(a, v as u8),
            Bank::Clock => self.clock_bput(a, v),
            Bank::Kick | Bank::Dummy => {}
        }
    }

    /// True if `size` bytes from `addr` lie within an area of real memory.
    pub fn valid_address(&self, addr: u32, size: u32) -> bool {
        match bank(addr) {
            Bank::Chip => (addr & CHIP_MASK) as u64 + size as u64 <= CHIP_SIZE as u64,
            Bank::Kick => (addr & KICK_MASK) as u64 + size as u64 <= KICK_SIZE as u64,
            _ => false,
        }
    }

    /// Bytes of an area already checked with `valid_address`.
    pub fn bytes(&self, addr: u32, size: usize) -> &[u8] {
        let (buf, a) = if bank(addr) == Bank::Kick {
            (&self.mem.kick, (addr & KICK_MASK) as usize)
        } else {
            (&self.mem.chip, (addr & CHIP_MASK) as usize)
        };
        &buf[a..(a + size).min(buf.len())]
    }

    pub fn write_bytes(&mut self, addr: u32, data: &[u8]) {
        let (buf, a) = if bank(addr) == Bank::Kick {
            (&mut self.mem.kick, (addr & KICK_MASK) as usize)
        } else {
            (&mut self.mem.chip, (addr & CHIP_MASK) as usize)
        };
        let n = data.len().min(buf.len() - a);
        buf[a..a + n].copy_from_slice(&data[..n]);
    }
}
