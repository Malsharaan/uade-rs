//! Paula state machine, resampling and filters (port of audio.c).
//!
//! Copyright 1995–1997 Bernd Schmidt, 1996 Marcus Sundberg and Manfred Thole,
//! 2005 Heikki Orsila and Antti S. Lankila.

use super::custom::MAXHPOS;
use super::sinctable::WINSINC_INTEGRAL;
use super::write_audio::{Pet, WriteAudio};
use super::Core;

const SOUNDTICKS: f32 = 3546895.0;
const SINC_QUEUE: usize = 256;
const SINC_MAX_AGE: i32 = 2048;
/// Avoids denormal numbers, which are very slow on some processors.
const DENORMAL_OFFSET: f64 = 1e-10;

#[derive(Clone, Copy, PartialEq, Eq, Default)]
pub enum FilterModel { None, #[default] A500, A1200 }

#[derive(Clone, Copy, PartialEq, Eq, Default)]
pub enum Resampler { #[default] Default, Sinc, None }

struct Channel {
    /// 0 until ADKCON has been written (like UADE), -1 if the channel is audible.
    adk_mask: i32,
    evtime: u64,
    dmaen: bool,
    intreq2: bool,
    want_data: bool,
    lc: u32,
    pt: u32,
    state: u8,
    wlen: u16,
    current_sample: i32,
    accum: i32,
    accum_time: i32,
    output_state: i32,
    queue: [(i32, i32); SINC_QUEUE],
    queue_time: i32,
    queue_head: usize,
    vol: i32,
    dat: u16,
    nextdat: u16,
    per: u16,
    len: u16,
}

impl Default for Channel {
    fn default() -> Self {
        Channel {
            adk_mask: 0, evtime: 0, dmaen: false, intreq2: false, want_data: false, lc: 0, pt: 0,
            state: 0, wlen: 0, current_sample: 0, accum: 0, accum_time: 0, output_state: 0,
            queue: [(0, 0); SINC_QUEUE], queue_time: 0, queue_head: 0, vol: 0, dat: 0, nextdat: 0,
            per: 65535, len: 0,
        }
    }
}

impl Channel {
    #[inline]
    fn output(&self) -> i32 {
        self.current_sample.wrapping_mul(self.vol) & self.adk_mask
    }
}

#[derive(Default)]
pub struct Audio {
    ch: [Channel; 4],
    interval: f32,
    next_sample: f32,
    pub mutemask: u32,
    pub filter: FilterModel,
    pub resampler: Resampler,
    last_cycles: u64,
    per_warned: bool,
    rc: [[f32; 5]; 2],
    a500_1: f32,
    a500_2: f32,
    filter_a0: f32,
    pub writer: Option<WriteAudio>,
}

fn clamp16(v: i32) -> i32 {
    v.clamp(-32768, 32767)
}

/// Coefficient b0 of a first-order low-pass filter (-3 dB at `cutoff`).
fn rc_a0(rate: u32, cutoff: u32) -> f32 {
    if cutoff >= rate / 2 {
        return 1.0;
    }
    let mut omega = (2.0 * std::f64::consts::PI * cutoff as f64 / rate as f64) as f32;
    omega = (((omega / 2.0) as f64).tan() * 2.0) as f32;
    1.0 / (1.0 + 1.0 / omega)
}

impl Core {
    pub fn audio_reset(&mut self) {
        let a = &mut self.audio;
        a.filter = FilterModel::A500;
        a.ch = Default::default();
        a.last_cycles = 0;
        a.next_sample = a.interval;
        a.per_warned = false;
        a.rc = Default::default();
        a.resampler = Resampler::Default;
        a.mutemask = 0;
    }

    pub fn audio_set_rate(&mut self, rate: u32) {
        let a = &mut self.audio;
        a.interval = SOUNDTICKS / rate as f32;
        a.a500_1 = rc_a0(rate, 6200);
        a.a500_2 = rc_a0(rate, 20000);
        a.filter_a0 = rc_a0(rate, 7000);
    }

    pub fn audio_set_filter(&mut self, model: FilterModel, force: u32) {
        self.audio.filter = model;
        if force & 2 != 0 {
            self.cia.led_forced = force & 3;
            self.cia.led = force & 1 != 0;
        } else {
            self.cia.led_forced = 0;
            self.led_from_port();
        }
    }

    fn pet(&mut self, nr: usize, ev: Pet, v: u16) {
        if let Some(w) = &mut self.audio.writer {
            w.event(nr, ev, v);
        }
    }

    // ----- output ---------------------------------------------------------

    fn filter(&mut self, side: usize, input: i32) -> i32 {
        let a = &mut self.audio;
        let rc = &mut a.rc[side];
        let (normal, led);
        let f = a.filter_a0;
        let g = 1.0 - f;
        if a.filter == FilterModel::A500 {
            rc[0] = ((a.a500_1 * input as f32 + (1.0 - a.a500_1) * rc[0]) as f64 + DENORMAL_OFFSET) as f32;
            rc[1] = a.a500_2 * rc[0] + (1.0 - a.a500_2) * rc[1];
            normal = rc[1];
            rc[2] = f * normal + g * rc[2];
            rc[3] = f * rc[2] + g * rc[3];
            rc[4] = f * rc[3] + g * rc[4];
            led = rc[4];
        } else {
            normal = input as f32;
            rc[1] = ((f * normal + g * rc[1]) as f64 + DENORMAL_OFFSET) as f32;
            rc[2] = f * rc[1] + g * rc[2];
            rc[3] = f * rc[2] + g * rc[3];
            led = rc[3];
        }
        clamp16(if self.cia.led { led } else { normal } as i32)
    }

    fn write_left_right(&mut self, left: i32, right: i32) {
        if let Some(w) = &mut self.audio.writer {
            w.left_right(left, right);
        }
        self.sndbuf.push(left as i16);
        self.sndbuf.push(right as i16);
        self.check_sound_buffers();
    }

    fn sample(&mut self) {
        let mut out = [0i32; 4];
        match self.audio.resampler {
            Resampler::None => {
                for (o, c) in out.iter_mut().zip(&self.audio.ch) {
                    *o = c.output();
                }
            }
            Resampler::Default => {
                for (o, c) in out.iter_mut().zip(&mut self.audio.ch) {
                    // Average of Paula's output over the elapsed window.
                    *o = c.accum.checked_div(c.accum_time).unwrap_or(0);
                    c.accum = 0;
                    c.accum_time = 0;
                }
            }
            Resampler::Sinc => {
                let table = match self.audio.filter {
                    FilterModel::A500 => self.cia.led as usize,
                    FilterModel::A1200 => 2 + self.cia.led as usize,
                    FilterModel::None => 4,
                };
                let win = &WINSINC_INTEGRAL[table];
                for (o, c) in out.iter_mut().zip(&self.audio.ch) {
                    let mut sum = c.output_state << 17;
                    let mut pos = c.queue_head;
                    for _ in 0..SINC_QUEUE {
                        let (time, output) = c.queue[pos];
                        let age = c.queue_time.wrapping_sub(time);
                        if !(0..SINC_MAX_AGE).contains(&age) {
                            break;
                        }
                        sum = sum.wrapping_sub(win[age as usize].wrapping_mul(output));
                        pos = (pos + 1) & (SINC_QUEUE - 1);
                    }
                    *o = sum >> 16;
                }
            }
        }
        for (i, o) in out.iter_mut().enumerate() {
            if self.audio.mutemask >> i & 1 != 0 {
                *o = 0;
            }
        }
        let (mut l, mut r) = (out[0] + out[3], out[1] + out[2]);
        if self.audio.resampler == Resampler::Sinc {
            (l, r) = (clamp16(l), clamp16(r));
        } else {
            l <<= 1;
            r <<= 1;
            if self.audio.filter != FilterModel::None {
                l = self.filter(0, l);
                r = self.filter(1, r);
            }
        }
        self.write_left_right(l, r);
    }

    fn pre_sample(&mut self, dt: u64) {
        match self.audio.resampler {
            Resampler::None => return,
            Resampler::Default => for c in &mut self.audio.ch {
                c.accum = c.accum.wrapping_add(c.output().wrapping_mul(dt as i32));
                c.accum_time = c.accum_time.wrapping_add(dt as i32);
            },
            Resampler::Sinc => for c in &mut self.audio.ch {
                let output = c.output();
                if c.output_state != output {
                    c.queue_head = c.queue_head.wrapping_sub(1) & (SINC_QUEUE - 1);
                    c.queue[c.queue_head] = (c.queue_time, output - c.output_state);
                    c.output_state = output;
                }
                c.queue_time = c.queue_time.wrapping_add(dt as i32);
            },
        }
        let mute = self.audio.mutemask;
        if let Some(w) = &mut self.audio.writer {
            let mut out = [0; 4];
            for (i, c) in self.audio.ch.iter().enumerate() {
                if mute >> i & 1 == 0 {
                    out[i] = c.output();
                }
            }
            w.write(&out, dt as u32);
        }
    }

    // ----- state machine ------------------------------------------------------

    fn channel_event(&mut self, nr: usize) {
        let adk = self.custom.adkcon;
        let (audav, audap) = (adk & (1 << nr) != 0, adk & (16 << nr) != 0);
        let napnav = !audap || audav;
        let irq = 0x8000 | (0x80 << nr) as u16;
        let c = &mut self.audio.ch[nr];
        match c.state {
            1 => {
                // First hsync after DMA was enabled.
                c.evtime = MAXHPOS;
                c.state = 5;
                if c.wlen != 1 {
                    c.wlen = c.wlen.wrapping_sub(1);
                }
                c.nextdat = self.mem.chip_w(c.pt);
                let looping = c.pt == c.lc;
                self.intreq(irq);
                if looping {
                    self.pet(nr, Pet::Loop, 0);
                }
            }
            5 => {
                c.evtime = c.per as u64;
                c.dat = c.nextdat;
                c.current_sample = (c.dat >> 8) as i8 as i32;
                c.state = 2;
                if napnav {
                    c.want_data = true;
                }
            }
            2 => {
                c.current_sample = c.dat as i8 as i32;
                c.evtime = c.per as u64;
                c.state = 3;
                if audap {
                    let irq_now = c.intreq2 && c.dmaen;
                    c.intreq2 = false;
                    c.dat = c.nextdat;
                    if c.dmaen {
                        c.want_data = true;
                    }
                    let dat = c.dat;
                    if nr < 3 {
                        self.audio.ch[nr + 1].per = if dat == 0 { 65535 } else { dat };
                    }
                    if irq_now {
                        self.intreq(irq);
                    }
                }
            }
            3 => {
                c.evtime = c.per as u64;
                if self.custom.intreq & (0x80 << nr) as u16 != 0 && !c.dmaen {
                    c.state = 0;
                    c.current_sample = 0;
                    return;
                }
                c.state = 2;
                let irq_now = napnav && (c.intreq2 || !c.dmaen);
                c.intreq2 = false;
                c.dat = c.nextdat;
                c.current_sample = (c.dat >> 8) as i8 as i32;
                if c.dmaen && napnav {
                    c.want_data = true;
                }
                let dat = c.dat;
                if audav && nr < 3 {
                    self.audio.ch[nr + 1].vol = dat as i32;
                }
                if irq_now {
                    self.intreq(irq);
                }
            }
            _ => c.state = 0,
        }
    }

    /// Brings Paula's state up to the current cycle.
    pub fn update_audio(&mut self) {
        let mut n = self.custom.cycles - self.audio.last_cycles;
        while n > 0 {
            let mut best = n + 1;
            for c in &self.audio.ch {
                if c.state != 0 {
                    best = best.min(c.evtime);
                }
            }
            let a = &mut self.audio;
            let mut rounded = a.next_sample.floor() as u64;
            if (a.next_sample - rounded as f32) >= 0.5 {
                rounded += 1;
            }
            best = best.min(rounded).min(n);
            a.next_sample -= best as f32;
            self.pre_sample(best);
            for c in &mut self.audio.ch {
                c.evtime = c.evtime.wrapping_sub(best);
            }
            n -= best;
            if rounded == best {
                self.audio.next_sample += self.audio.interval;
                self.sample();
            }
            for i in 0..4 {
                if self.audio.ch[i].evtime == 0 && self.audio.ch[i].state != 0 {
                    self.channel_event(i);
                }
            }
        }
        self.audio.last_cycles = self.custom.cycles;
    }

    /// DMA fetch done at the start of each line.
    pub fn audio_dma_fetch(&mut self) {
        for nr in 0..4 {
            let c = &mut self.audio.ch[nr];
            if !c.want_data {
                continue;
            }
            c.want_data = false;
            c.nextdat = self.mem.chip_w(c.pt);
            if c.wlen != 1 {
                c.pt = c.pt.wrapping_add(2);
            }
            if c.state == 2 || c.state == 3 {
                if c.wlen == 1 {
                    c.pt = c.lc;
                    c.wlen = c.len;
                    c.intreq2 = true;
                    self.pet(nr, Pet::StartBuffer, 0);
                } else {
                    c.wlen = c.wlen.wrapping_sub(1);
                }
            }
        }
    }

    pub fn audio_dmacon(&mut self) {
        self.update_audio();
        let to_hsync = self.custom.hsync_evtime.wrapping_sub(self.custom.cycles);
        let dmacon = self.custom.dmacon;
        for i in 0..4 {
            let c = &mut self.audio.ch[i];
            c.dmaen = dmacon & 0x200 != 0 && dmacon >> i & 1 != 0;
            if c.dmaen {
                if c.state == 0 {
                    c.state = 1;
                    c.pt = c.lc;
                    c.wlen = c.len;
                    c.want_data = true;
                    c.evtime = to_hsync;
                    self.pet(i, Pet::StartBuffer, 0);
                }
            } else if c.state == 1 || c.state == 5 {
                c.state = 0;
                c.current_sample = 0;
            }
        }
    }

    pub fn adkcon(&mut self, v: u16) {
        self.update_audio();
        if v & 0x8000 != 0 { self.custom.adkcon |= v & 0x7fff } else { self.custom.adkcon &= !v }
        let t = self.custom.adkcon | self.custom.adkcon >> 4;
        for (i, c) in self.audio.ch.iter_mut().enumerate() {
            c.adk_mask = (t >> i & 1) as i32 - 1;
        }
    }

    /// Write to an AUDx register (`reg` is the offset from the channel base).
    pub fn audio_write(&mut self, nr: usize, reg: u32, v: u16) {
        let pet = match reg {
            0x0 => Pet::Lch,
            0x2 => Pet::Lcl,
            0x4 => Pet::Len,
            0x6 => Pet::Per,
            0x8 => Pet::Vol,
            0xa => Pet::Dat,
            _ => return,
        };
        self.pet(nr, pet, v);
        if self.text_scope {
            let (t, hz) = (self.custom.cycles, SOUNDTICKS as u64);
            let name = ["LCH", "LCL", "Len", "Per", "Vol", "Dat"][reg as usize / 2];
            println!("{:6}:{:06} {}{name} {v:5} {nr}", (t / hz) & 0x1ffff, t % hz * 1_000_000 / hz, " ".repeat(nr * 20));
        }
        self.update_audio();
        let irq_pending = self.custom.intreq & (0x80 << nr) as u16 != 0;
        let c = &mut self.audio.ch[nr];
        match reg {
            0x0 => c.lc = c.lc & 0xffff | (v as u32) << 16,
            0x2 => c.lc = c.lc & !0xffff | (v & 0xfffe) as u32,
            0x4 => c.len = v,
            0x6 => {
                c.per = match v {
                    0 => 65535,
                    // Like UADE, limits the period to spare the host processor.
                    1..=15 => 16,
                    _ => v,
                };
                if (1..16).contains(&v) && !self.audio.per_warned {
                    self.audio.per_warned = true;
                    self.debug(format!("Eagleplayer inserted {} into aud{}per.", v, nr));
                }
            }
            0x8 => c.vol = if v & 64 != 0 { 63 } else { (v & 63) as i32 },
            _ => {
                c.dat = v;
                if c.state == 0 && !irq_pending {
                    c.state = 2;
                    c.evtime = c.per as u64;
                    self.intreq(0x8000 | (0x80 << nr) as u16);
                }
            }
        }
    }
}
