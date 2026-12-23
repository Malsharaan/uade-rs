//! Custom chip registers, copper and events (port of custom.c and events.h).
//!
//! As in UADE, the blitter, disk, sprites and display are not emulated:
//! only interrupts, the copper, audio DMA and timing matter.

use super::cpu::SPC_INT;
use super::Core;

pub const MAXHPOS: u64 = 227;
const MAXVPOS_PAL: u32 = 312;
const MAXVPOS_NTSC: u32 = 262;
const DMA_COPPER: u16 = 0x80;

#[derive(Clone, Copy, PartialEq, Eq, Default)]
enum Cop { #[default] Stop, Rdelay1, Read1, Read2, BltWait, Wait1, Wait1b, Wait2 }

#[derive(Default)]
struct Copper {
    i1: u32,
    i2: u32,
    state: Cop,
    ip: u32,
    hpos: u32,
    vpos: u32,
    count: u32,
    ignore_next: bool,
    do_move: bool,
}

#[derive(Default)]
pub struct Custom {
    pub cycles: u64,
    pub nextevent: u64,
    pub hsync_evtime: u64,
    hsync_old: u64,
    pub cia_active: bool,
    pub cia_evtime: u64,
    pub cia_old: u64,
    vpos: u32,
    lof: u16,
    pub intena: u16,
    pub intreq: u16,
    pub dmacon: u16,
    pub adkcon: u16,
    cop1lc: u32,
    cop2lc: u32,
    copcon: u16,
    maxvpos: u32,
    beamcon0: u16,
    new_beamcon0: u16,
    cop: Copper,
    potgo: u16,
}

fn setclr(p: &mut u16, v: u16) {
    if v & 0x8000 != 0 { *p |= v & 0x7fff } else { *p &= !v }
}

impl Core {
    // ----- events -------------------------------------------------------

    pub fn events_schedule(&mut self) {
        let c = &mut self.custom;
        let mut min = c.hsync_evtime.wrapping_sub(c.cycles);
        if c.cia_active {
            min = min.min(c.cia_evtime.wrapping_sub(c.cycles));
        }
        c.nextevent = c.cycles.wrapping_add(min);
    }

    #[inline]
    pub fn do_cycles(&mut self, mut n: u64) {
        loop {
            let d = self.custom.nextevent.wrapping_sub(self.custom.cycles);
            if d == 0 || d > n {
                self.custom.cycles += n;
                return;
            }
            self.custom.cycles += d;
            n -= d;
            if self.custom.hsync_evtime == self.custom.cycles {
                self.hsync();
            }
            if self.custom.cia_active && self.custom.cia_evtime == self.custom.cycles {
                self.cia_handler();
            }
            self.events_schedule();
            if n == 0 {
                return;
            }
        }
    }

    fn hpos(&self) -> u32 {
        (self.custom.cycles - self.custom.hsync_old) as u32
    }

    fn hsync(&mut self) {
        let c = &mut self.custom;
        c.hsync_evtime += c.cycles - c.hsync_old;
        c.hsync_old = c.cycles;
        self.cia_hsync();
        self.update_audio();
        self.audio_dma_fetch();
        self.custom.vpos += 1;
        if self.custom.vpos == self.custom.maxvpos + (self.custom.lof != 0) as u32 {
            self.custom.vpos = 0;
            self.vsync();
        }
    }

    fn vsync(&mut self) {
        self.intreq(0x8020);
        if self.custom.beamcon0 != self.custom.new_beamcon0 {
            self.init_hz();
        }
        let ip = self.custom.cop1lc;
        self.custom.cop = Copper { state: Cop::Read1, ip, i1: self.custom.cop.i1, i2: self.custom.cop.i2, ..Copper::default() };
        self.cia_vsync();
    }

    fn init_hz(&mut self) {
        let c = &mut self.custom;
        c.beamcon0 = c.new_beamcon0;
        c.maxvpos = if c.beamcon0 & 0x20 != 0 { MAXVPOS_PAL } else { MAXVPOS_NTSC };
    }

    pub fn custom_reset(&mut self) {
        self.cia_reset();
        self.cpu.spc &= 16;
        let c = &mut self.custom;
        c.cycles = 0;
        c.vpos = 0;
        c.lof = 0;
        c.dmacon = 0;
        c.intena = 0;
        c.cop.state = Cop::Stop;
        c.copcon = 0;
        c.new_beamcon0 = 0x20;
        self.init_hz();
        self.audio_reset();
        let c = &mut self.custom;
        c.cia_active = false;
        c.cia_old = 0;
        c.hsync_old = 0;
        c.hsync_evtime = MAXHPOS;
        self.events_schedule();
    }

    // ----- interrupts -----------------------------------------------------

    pub fn intreq(&mut self, v: u16) {
        setclr(&mut self.custom.intreq, v);
        self.cpu.spc |= SPC_INT;
    }

    /// Pending interrupt level (0 if none).
    pub fn intlev(&self) -> u32 {
        let c = &self.custom;
        let m = c.intreq & c.intena;
        if m == 0 || c.intena & 0x4000 == 0 {
            return 0;
        }
        match m {
            m if m & 0x2000 != 0 => 6,
            m if m & 0x1800 != 0 => 5,
            m if m & 0x0780 != 0 => 4,
            m if m & 0x0070 != 0 => 3,
            m if m & 0x0008 != 0 => 2,
            m if m & 0x0007 != 0 => 1,
            _ => 0,
        }
    }

    // ----- registers --------------------------------------------------------

    pub fn custom_wget(&mut self, a: u32) -> u16 {
        let c = &self.custom;
        match a & 0x1fe {
            0x002 => c.dmacon | 0x2000,
            0x004 => (c.vpos >> 8) as u16 | c.lof,
            0x006 => ((c.vpos << 8) | self.hpos()) as u16,
            0x008 | 0x00a | 0x00c | 0x00e | 0x012 | 0x01a => 0,
            0x010 => c.adkcon,
            0x016 => {
                let v = (c.potgo | c.potgo << 1) & 0xaa00;
                v | v >> 1
            }
            0x01c => c.intena,
            0x01e => c.intreq,
            0x07c => 0xffff,
            _ => {
                // Read from a write-only register.
                self.custom_wput(a, 0);
                0xffff
            }
        }
    }

    pub fn custom_wput(&mut self, a: u32, v: u16) {
        let hpos = self.hpos();
        self.update_copper(hpos);
        self.custom_write(a, v);
    }

    fn custom_write(&mut self, a: u32, v: u16) {
        let a = a & 0x1fe;
        let (hi, lo) = ((v as u32) << 16, (v & 0xfffe) as u32);
        let c = &mut self.custom;
        match a {
            0x02a => c.lof = v & 0x8000,
            0x02e => c.copcon = v,
            0x034 => c.potgo = v,
            0x080 => c.cop1lc = c.cop1lc & 0xffff | hi,
            0x082 => c.cop1lc = c.cop1lc & !0xffff | lo,
            0x084 => c.cop2lc = c.cop2lc & 0xffff | hi,
            0x086 => c.cop2lc = c.cop2lc & !0xffff | lo,
            0x088 => self.copjmp(self.custom.cop1lc),
            0x08a => self.copjmp(self.custom.cop2lc),
            0x096 => self.dmacon(v),
            0x09a => {
                setclr(&mut c.intena, v);
                self.cpu.spc |= SPC_INT;
            }
            0x09c => self.intreq(v),
            0x09e => self.adkcon(v),
            0x0a0..=0x0de => self.audio_write((a as usize - 0xa0) >> 4, a & 0xf, v),
            0x1dc => c.new_beamcon0 = v & 0x20,
            _ => {}
        }
    }

    fn cop_start(&mut self, ip: u32) {
        let h = self.hpos() & !1;
        let c = &mut self.custom;
        c.cop = Copper {
            state: Cop::Read1, ip, vpos: c.vpos, hpos: h, count: h, i1: c.cop.i1, i2: c.cop.i2,
            ignore_next: false, do_move: false,
        };
    }

    fn copjmp(&mut self, ip: u32) {
        self.cop_start(ip);
        self.events_schedule();
    }

    fn dmacon(&mut self, v: u16) {
        let old = self.custom.dmacon;
        setclr(&mut self.custom.dmacon, v);
        self.custom.dmacon &= 0x1fff;
        if self.custom.dmacon & DMA_COPPER > old & DMA_COPPER {
            self.cop_start(self.custom.cop1lc);
        }
        self.audio_dmacon();
        self.events_schedule();
    }

    // ----- copper --------------------------------------------------------------

    fn update_copper(&mut self, until: u32) {
        let c = &self.custom.cop;
        if c.vpos > self.custom.vpos || c.hpos > until || c.state == Cop::Stop {
            return;
        }
        const LINE_END: u32 = MAXHPOS as u32 & !1;
        const CANT_READ: u32 = (MAXHPOS as u32 - 2) & !1;
        let vpos = self.custom.vpos;
        let compare = |c: &Copper| {
            let vp = vpos & ((c.i2 >> 8 & 0x7f) | 0x80);
            let vcmp = (c.i1 & (c.i2 | 0x8000)) >> 8;
            let hcmp = c.i1 & c.i2 & 0xfe;
            (vp, vcmp, hcmp)
        };
        let (mut chpos, mut cvpos) = (self.custom.cop.hpos, self.custom.cop.vpos);
        let (mut vp, mut vcmp, mut hcmp) = compare(&self.custom.cop);
        if self.custom.cop.state == Cop::Wait2 {
            self.custom.cop.state = Cop::Wait1b;
        }
        'run: loop {
            if chpos == LINE_END {
                chpos = 0;
                self.custom.cop.count = 0;
                cvpos += 1;
            }
            if self.custom.dmacon & DMA_COPPER == 0 || self.custom.dmacon & 0x200 == 0 {
                self.custom.cop.state = Cop::Stop;
            }
            if cvpos > vpos || chpos > until || self.custom.cop.state == Cop::Stop {
                break;
            }
            let no_blit_wait = self.custom.dmacon & 0x4000 == 0;
            let can_read = chpos < CANT_READ;
            match self.custom.cop.state {
                Cop::Rdelay1 => self.custom.cop.state = Cop::Read1,
                Cop::Read1 if can_read => 'read: {
                    if self.custom.cop.do_move {
                        self.custom.cop.do_move = false;
                        let i1 = self.custom.cop.i1;
                        if i1 < if self.custom.copcon & 2 != 0 { 0x40 } else { 0x80 } {
                            self.custom.cop.state = Cop::Stop;
                            break 'read;
                        }
                        match i1 {
                            0x88 => {
                                self.custom.cop.ip = self.custom.cop1lc;
                                self.custom.cop.state = Cop::Rdelay1;
                            }
                            0x8a => {
                                self.custom.cop.ip = self.custom.cop2lc;
                                self.custom.cop.state = Cop::Rdelay1;
                            }
                            _ => self.custom_write(i1, self.custom.cop.i2 as u16),
                        }
                        if self.custom.cop.state != Cop::Read1 {
                            break 'read;
                        }
                    }
                    let c = &mut self.custom.cop;
                    c.i1 = self.mem.chip_w(c.ip) as u32;
                    c.ip = c.ip.wrapping_add(2);
                    c.state = Cop::Read2;
                }
                Cop::Read2 if can_read => {
                    let c = &mut self.custom.cop;
                    c.i2 = self.mem.chip_w(c.ip) as u32;
                    c.ip = c.ip.wrapping_add(2);
                    if c.ignore_next {
                        c.ignore_next = false;
                        c.state = Cop::Read1;
                    } else if c.i1 & 1 == 0 {
                        c.state = Cop::Read1;
                        c.do_move = true;
                    } else {
                        (vp, vcmp, hcmp) = compare(c);
                        let hp = c.count & c.i2 & 0xfe;
                        if c.i2 & 1 == 0 {
                            c.state = if c.i1 == 0xffff && c.i2 == 0xfffe { Cop::Stop } else { Cop::Wait1 };
                        } else {
                            if (vp > vcmp || vp == vcmp && hp >= hcmp) && (c.i2 & 0x8000 != 0 || no_blit_wait) {
                                c.ignore_next = true;
                            }
                            c.state = Cop::Read1;
                        }
                    }
                }
                state @ (Cop::Wait1 | Cop::Wait1b | Cop::Wait2) if state != Cop::Wait1 || can_read => 'wait: {
                    let c = &mut self.custom.cop;
                    if state != Cop::Wait2 {
                        let mut proceed = state == Cop::Wait1b;
                        c.state = Cop::Wait2;
                        if vp == vcmp {
                            let t = c.count + 2;
                            // waitmasktab is always ~0xff in UADE.
                            let next = (t & !0xff | hcmp).max(t);
                            let nexthpos = chpos + next - c.count;
                            if nexthpos < LINE_END {
                                chpos = nexthpos;
                                c.count = next;
                                proceed = true;
                            }
                        }
                        if !proceed {
                            break 'wait;
                        }
                    }
                    if vp < vcmp {
                        cvpos += 1;
                        chpos = 0;
                        c.count = 0;
                        continue 'run;
                    }
                    let hp = c.count & c.i2 & 0xfe;
                    if vp == vcmp && hp < hcmp {
                        break 'wait;
                    }
                    c.state = if c.i2 & 0x8000 != 0 || no_blit_wait { Cop::Read1 } else { Cop::BltWait };
                }
                _ => {}
            }
            chpos += 2;
            self.custom.cop.count += 2;
        }
        self.custom.cop.hpos = chpos;
        self.custom.cop.vpos = cvpos;
    }
}
