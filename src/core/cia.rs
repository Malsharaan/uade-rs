//! The two 8520 CIAs and the battery-backed clock (port of cia.c).

use super::Core;

const DIV10: u64 = 5;

/// An 8520: timers A and B, TOD counter, ports and interrupt register.
#[derive(Default)]
pub struct Cia {
    pra: u8,
    prb: u8,
    dra: u8,
    drb: u8,
    sdr: u8,
    icr: u8,
    imask: u8,
    cra: u8,
    crb: u8,
    ta: u64,
    tb: u64,
    la: u64,
    lb: u64,
    tod: u32,
    tol: u32,
    alarm: u32,
    tod_on: bool,
    latch: bool,
}

#[derive(Default)]
pub struct Cias {
    a: Cia,
    b: Cia,
    div10: u64,
    lastdiv10: u64,
    pub led: bool,
    /// Bit 1: state is forced; bit 0: forced state.
    pub led_forced: u32,
    clock: [u32; 3],
}

impl Cia {
    fn reset(&mut self) {
        self.latch = false;
        self.tod = 0;
        self.tod_on = false;
        self.icr = 0;
        self.imask = 0;
        self.cra = 4;
        self.crb = 4;
        (self.la, self.lb, self.ta, self.tb) = (0xffff, 0xffff, 0xffff, 0xffff);
    }

    /// Advances the timers; returns the overflows of A and B.
    fn advance(&mut self, clocks: u64) -> (bool, bool) {
        let (mut oa, mut ob) = (false, false);
        if self.cra & 0x21 == 0x01 {
            if self.ta + 1 == clocks {
                oa = true;
                if self.crb & 0x61 == 0x41 {
                    ob = self.tb == 0;
                    self.tb = self.tb.wrapping_sub(1);
                }
            }
            self.ta = self.ta.wrapping_sub(clocks);
        }
        if self.crb & 0x61 == 0x01 {
            ob = self.tb + 1 == clocks;
            self.tb = self.tb.wrapping_sub(clocks);
        }
        (oa, ob)
    }

    /// Time in cycles before each overflow (-1 if none).
    /// The 32-bit truncation is UADE's.
    fn times(&self, div10: u64) -> [i32; 2] {
        let mut a = -1i32;
        let mut b = -1i32;
        if self.cra & 0x21 == 0x01 {
            a = (DIV10 - div10 + DIV10 * self.ta) as i32;
        }
        if self.crb & 0x61 == 0x41 && a >= 0 && (self.tb == 0 || self.cra & 8 == 0) {
            b = (a as i64 as u64).wrapping_add(self.la.wrapping_mul(DIV10).wrapping_mul(self.tb)) as i32;
        }
        if self.crb & 0x61 == 0x01 {
            b = (DIV10 - div10 + DIV10 * self.tb) as i32;
        }
        [a, b]
    }

    fn tick_tod(&mut self) -> bool {
        if self.tod_on {
            self.tod = (self.tod + 1) & 0xffffff;
        }
        self.tod == self.alarm
    }

    fn read(&mut self, reg: u32) -> u8 {
        let tod = if self.latch { self.tol } else { self.tod };
        match reg {
            0 => self.pra,
            1 => self.prb,
            2 => self.dra,
            3 => self.drb,
            4 => self.ta as u8,
            5 => (self.ta >> 8) as u8,
            6 => self.tb as u8,
            7 => (self.tb >> 8) as u8,
            8 => {
                self.latch = false;
                tod as u8
            }
            9 => (tod >> 8) as u8,
            10 => {
                self.latch = true;
                self.tol = self.tod;
                (self.tol >> 16) as u8
            }
            12 => self.sdr,
            14 => self.cra,
            15 => self.crb,
            _ => 0,
        }
    }

    fn write(&mut self, reg: u32, v: u8) {
        let w = v as u64;
        match reg {
            1 => self.prb = v,
            2 => self.dra = v,
            3 => self.drb = v,
            4 => self.la = self.la & 0xff00 | w,
            5 => {
                self.la = self.la & 0xff | w << 8;
                if self.cra & 1 == 0 {
                    self.ta = self.la;
                }
                if self.cra & 8 != 0 {
                    self.ta = self.la;
                    self.cra |= 1;
                }
            }
            6 => self.lb = self.lb & 0xff00 | w,
            7 => {
                self.lb = self.lb & 0xff | w << 8;
                if self.crb & 1 == 0 {
                    self.tb = self.lb;
                }
                if self.crb & 8 != 0 {
                    self.tb = self.lb;
                    self.crb |= 1;
                }
            }
            8..=10 => {
                let sh = (reg - 8) * 8;
                let set = |x: u32| x & !(0xff << sh) | (v as u32) << sh;
                if self.crb & 0x80 != 0 {
                    self.alarm = set(self.alarm);
                } else {
                    self.tod = set(self.tod);
                    self.tod_on = reg == 8;
                }
            }
            12 => self.sdr = v,
            13 => {
                if v & 0x80 != 0 { self.imask |= v & 0x7f } else { self.imask &= !v }
            }
            14 => {
                self.cra = v & !0x10;
                if v & 0x10 != 0 {
                    self.ta = self.la;
                }
            }
            15 => {
                self.crb = v & !0x10;
                if v & 0x10 != 0 {
                    self.tb = self.lb;
                }
            }
            _ => {}
        }
    }
}

impl Core {
    fn rethink_a(&mut self) {
        if self.cia.a.imask & self.cia.a.icr != 0 {
            self.cia.a.icr |= 0x80;
            self.custom_wput(0xdff09c, 0x8008);
        } else {
            self.cia.a.icr &= 0x7f;
        }
    }

    fn rethink_b(&mut self) {
        if self.cia.b.imask & self.cia.b.icr != 0 {
            self.cia.b.icr |= 0x80;
            self.custom_wput(0xdff09c, 0xa000);
        } else {
            self.cia.b.icr &= 0x7f;
        }
    }

    fn cia_update(&mut self) {
        let ccount = self.custom.cycles - self.custom.cia_old + self.cia.lastdiv10;
        let clocks = ccount / DIV10;
        self.cia.lastdiv10 = self.cia.div10;
        self.cia.div10 = ccount % DIV10;
        let (aa, ab) = self.cia.a.advance(clocks);
        let (ba, bb) = self.cia.b.advance(clocks);
        if aa {
            self.cia.a.icr |= 1;
            self.rethink_a();
            let c = &mut self.cia.a;
            c.ta = c.la;
            if c.cra & 8 != 0 { c.cra &= !1 }
        }
        if ab {
            self.cia.a.icr |= 2;
            self.rethink_a();
            let c = &mut self.cia.a;
            c.tb = c.lb;
            if c.crb & 8 != 0 { c.crb &= !1 }
        }
        if ba {
            self.cia.b.icr |= 1;
            self.rethink_b();
            let c = &mut self.cia.b;
            c.ta = c.la;
            if c.cra & 8 != 0 { c.cra &= !1 }
        }
        if bb {
            self.cia.b.icr |= 2;
            self.rethink_b();
            let c = &mut self.cia.b;
            c.tb = c.lb;
            if c.crb & 8 != 0 { c.crb &= !1 }
        }
    }

    fn cia_calctimers(&mut self) {
        self.custom.cia_old = self.custom.cycles;
        let [a, b] = self.cia.a.times(self.cia.div10);
        let [c, d] = self.cia.b.times(self.cia.div10);
        let next = [a, b, c, d].into_iter().filter(|&t| t != -1).map(|t| t as i64 as u64).min();
        self.custom.cia_active = next.is_some();
        if let Some(t) = next {
            self.custom.cia_evtime = t.wrapping_add(self.custom.cycles);
        }
        self.events_schedule();
    }

    pub fn cia_handler(&mut self) {
        self.cia_update();
        self.cia_calctimers();
    }

    pub fn cia_hsync(&mut self) {
        if self.cia.b.tick_tod() {
            self.cia.b.icr |= 4;
            self.rethink_b();
        }
    }

    pub fn cia_vsync(&mut self) {
        if self.cia.a.tick_tod() {
            self.cia.a.icr |= 4;
            self.rethink_a();
        }
    }

    pub fn led_from_port(&mut self) {
        self.cia.led = self.cia.a.pra & 2 == 0;
    }

    pub fn cia_bget(&mut self, a: u32) -> u8 {
        let reg = a >> 8 & 0xf;
        match a & 0x3001 {
            0x2001 => match reg {
                0 => 0xc0, // no button pressed
                13 => {
                    let v = std::mem::take(&mut self.cia.a.icr);
                    self.rethink_a();
                    v
                }
                _ => self.cia.a.read(reg),
            },
            0x1000 => match reg {
                13 => {
                    let v = std::mem::take(&mut self.cia.b.icr);
                    self.rethink_b();
                    v
                }
                _ => self.cia.b.read(reg),
            },
            _ => 0,
        }
    }

    pub fn cia_bput(&mut self, a: u32, v: u8) {
        let reg = a >> 8 & 0xf;
        let timer = matches!(reg, 4..=7 | 14 | 15);
        let is_a = match a & 0x3001 {
            0x2001 => true,
            0x1000 => false,
            _ => return,
        };
        if timer {
            self.cia_update();
        }
        if is_a {
            self.cia.a.write(reg, v);
            match reg {
                0 => {
                    self.cia.a.pra = self.cia.a.pra & !3 | v & 3;
                    if self.cia.led_forced == 0 {
                        self.led_from_port();
                    } else {
                        self.cia.led = self.cia.led_forced & 1 != 0;
                    }
                }
                1 => self.cia.a.icr |= 0x10,
                _ => {}
            }
        } else {
            self.cia.b.write(reg, v);
            if reg == 0 {
                self.cia.b.pra = v;
            }
        }
        if timer {
            self.cia_calctimers();
        }
    }

    pub fn cia_reset(&mut self) {
        let c = &mut self.cia;
        c.clock = [9, 0, 4];
        c.led_forced = 0;
        c.a.reset();
        c.b.reset();
        c.a.pra = 3;
        c.div10 = 0;
        c.lastdiv10 = 0;
        self.cia_calctimers();
        self.cia.b.pra = 0x8c;
    }

    /// Real-time clock (UTC).
    pub fn clock_bget(&self, a: u32) -> u32 {
        let secs = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_secs());
        let days = (secs / 86400) as i64;
        let (sec, min, hour) = ((secs % 60) as u32, (secs / 60 % 60) as u32, (secs / 3600 % 24) as u32);
        // Converts the day count to a civil date (Gregorian calendar).
        let z = days + 719468;
        let era = z.div_euclid(146097);
        let doe = z.rem_euclid(146097);
        let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
        let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
        let mp = (5 * doy + 2) / 153;
        let day = (doy - (153 * mp + 2) / 5 + 1) as u32;
        let month = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
        let year = (yoe + era * 400 + (month <= 2) as i64 - 1900) as u32;
        match a & 0x3f {
            0x03 => sec % 10,
            0x07 => sec / 10,
            0x0b => min % 10,
            0x0f => min / 10,
            0x13 => hour % 10,
            0x17 => hour / 10,
            0x1b => day % 10,
            0x1f => day / 10,
            0x23 => month % 10,
            0x27 => month / 10,
            0x2b => year % 10,
            0x2f => year / 10,
            0x33 => ((days + 4) % 7) as u32,
            0x37 => self.cia.clock[0],
            0x3b => self.cia.clock[1],
            0x3f => self.cia.clock[2],
            _ => 0,
        }
    }

    pub fn clock_bput(&mut self, a: u32, v: u32) {
        match a & 0x3f {
            0x37 => self.cia.clock[0] = v,
            0x3b => self.cia.clock[1] = v,
            0x3f => self.cia.clock[2] = v,
            _ => {}
        }
    }
}
