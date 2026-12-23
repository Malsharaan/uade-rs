//! Recording of Paula's registers and raw output (`--write-audio`).

use std::fs::File;
use std::io::{self, BufWriter, Write};

const MAGIC: &[u8; 16] = b"uade_osc_0\x00\xec\x17\x31\x03\x09";

#[derive(Clone, Copy)]
pub enum Pet { Vol = 1, Per, Dat, Len, Lch, Lcl, Loop, Output, StartBuffer }

pub struct WriteAudio {
    f: BufWriter<File>,
    started: bool,
    failed: bool,
    events: [[Option<u16>; 10]; 4],
}

impl WriteAudio {
    pub fn create(name: &str) -> io::Result<Self> {
        let mut f = BufWriter::new(File::create(name)?);
        f.write_all(MAGIC)?;
        Ok(WriteAudio { f, started: false, failed: false, events: Default::default() })
    }

    pub fn event(&mut self, ch: usize, ev: Pet, v: u16) {
        self.events[ch][ev as usize] = Some(v);
    }

    fn frame(&mut self, tdelta: u32, data: [u8; 8]) {
        let ok = self.f.write_all(&tdelta.to_be_bytes()).and_then(|_| self.f.write_all(&data));
        if ok.is_err() && !self.failed {
            self.failed = true;
            eprintln!("uade: Unable to write paula frame");
        }
    }

    fn event_frame(&mut self, tdelta: u32, ch: u8, ev: u8, v: u16) {
        let [h, l] = v.to_be_bytes();
        self.frame(tdelta | 0x8000_0000, [ch, ev, h, l, 0, 0, 0, 0]);
    }

    pub fn write(&mut self, out: &[i32; 4], mut dt: u32) {
        for (ch, evs) in std::mem::take(&mut self.events).iter().enumerate() {
            for (ev, v) in evs.iter().enumerate() {
                if let Some(v) = v {
                    self.event_frame(dt, ch as u8, ev as u8, *v);
                    dt = 0;
                }
            }
        }
        self.started |= out.iter().any(|&o| o != 0);
        if self.started {
            let mut d = [0; 8];
            for (b, o) in d.chunks_mut(2).zip(out) {
                b.copy_from_slice(&(*o as i16).to_be_bytes());
            }
            self.frame(dt, d);
        }
    }

    pub fn left_right(&mut self, l: i32, r: i32) {
        if self.started {
            self.event_frame(0, 0, Pet::Output as u8, l as u16);
            self.event_frame(0, 1, Pet::Output as u8, r as u16);
        }
    }
}
