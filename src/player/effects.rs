//! Postprocessing: panning, gain and headphone effects (port of effects.c).

const HP_LEN: usize = 22;
const HP_DIRECT: f64 = 0.3;
const HP2_MAX: usize = 48;

#[derive(Default, Clone, Copy)]
struct Biquad {
    b0: f32,
    b1: f32,
    b2: f32,
    a1: f32,
    a2: f32,
    x: [f32; 2],
    y: [f32; 2],
}

impl Biquad {
    /// Shelving filter attenuating the treble by `g` dB.
    fn shelve(fs: f64, fc: f64, g: f64) -> Biquad {
        let a = 10f32.powf((g / 40.0) as f32);
        let mut omega = (2.0 * std::f64::consts::PI * fc / fs) as f32;
        omega = (((omega / 2.0) as f64).tan() * 2.0) as f32;
        let (sn, cs) = ((omega as f64).sin() as f32, (omega as f64).cos() as f32);
        let beta = ((a + a) as f64).sqrt() as f32;
        let b0 = a * ((a + 1.0) + (a - 1.0) * cs + beta * sn);
        let b1 = -2.0 * a * ((a - 1.0) + (a + 1.0) * cs);
        let b2 = a * ((a + 1.0) + (a - 1.0) * cs - beta * sn);
        let a0 = (a + 1.0) - (a - 1.0) * cs + beta * sn;
        let a1 = 2.0 * ((a - 1.0) - (a + 1.0) * cs);
        let a2 = (a + 1.0) - (a - 1.0) * cs - beta * sn;
        Biquad { b0: b0 / a0, b1: b1 / a0, b2: b2 / a0, a1: a1 / a0, a2: a2 / a0, ..Default::default() }
    }

    /// First-order low-pass filter.
    fn rc(fs: f64, fc: f64) -> Biquad {
        if fc >= fs / 2.0 {
            return Biquad { b0: 1.0, ..Default::default() };
        }
        let mut omega = (2.0 * std::f64::consts::PI * fc / fs) as f32;
        omega = (((omega / 2.0) as f64).tan() * 2.0) as f32;
        let b0 = 1.0 / (1.0 + 1.0 / omega);
        Biquad { b0, a1: -1.0 + b0, ..Default::default() }
    }

    fn run(&mut self, input: f32) -> f32 {
        let mut out = 1e-10f32;
        out += input * self.b0 + self.x[0] * self.b1 + self.x[1] * self.b2;
        out -= self.y[0] * self.a1 + self.y[1] * self.a2;
        self.x = [input, self.x[0]];
        self.y = [out, self.y[0]];
        out
    }
}

/// All-pass delay, which places the source outside the head.
fn allpass(input: f32, state: &mut [f32], k: f64) -> f32 {
    let tmp = (input as f64 - k * state[0] as f64) as f32;
    let out = (state[0] as f64 + k * tmp as f64) as f32;
    state.copy_within(1.., 0);
    *state.last_mut().unwrap() = tmp;
    out
}

pub struct Effects {
    /// Master switch for postprocessing.
    pub allow: bool,
    pub pan: bool,
    pub gain: bool,
    pub headphones: bool,
    pub headphones2: bool,
    gain_amount: i32,
    pan_amount: i32,
    hp_ap: [[f32; HP_LEN]; 2],
    hp_rc: [f32; 2],
    hp2_ap: [Vec<f32>; 2],
    hp2_rc: [Biquad; 2],
    hp2_shelve: [Biquad; 2],
}

impl Effects {
    pub fn new(rate: u32, gain: f32, pan: f32) -> Effects {
        let rate = rate as f64;
        let mut delay = (0.49e-3 * rate + 0.5) as usize;
        if delay > HP2_MAX {
            eprintln!("effects: truncating headphone delay line due to samplerate exceeding 96 kHz.");
            delay = HP2_MAX;
        }
        let line = vec![0.0; delay.max(1)];
        Effects {
            allow: true,
            pan: false,
            gain: false,
            headphones: false,
            headphones2: false,
            gain_amount: (gain as f64 * 256.0) as i32,
            pan_amount: (pan as f64 * 128.0) as i32,
            hp_ap: [[0.0; HP_LEN]; 2],
            hp_rc: [0.0; 2],
            hp2_ap: [line.clone(), line],
            hp2_rc: [Biquad::rc(rate, 8000.0); 2],
            hp2_shelve: [Biquad::shelve(rate, 100.0, -2.0); 2],
        }
    }

    pub fn run(&mut self, samples: &mut [i16]) {
        if !self.allow {
            return;
        }
        let clip = |v: i32| v.clamp(-32768, 32767) as i16;
        if self.pan {
            for f in samples.chunks_exact_mut(2) {
                let (l, r) = (f[0] as i32, f[1] as i32);
                let m = (r - l) * self.pan_amount;
                f[0] = (((l << 8) + m) >> 8) as i16;
                f[1] = (((r << 8) - m) >> 8) as i16;
            }
        }
        if self.headphones {
            for f in samples.chunks_exact_mut(2) {
                let mut d = [0f32; 2];
                for i in 0..2 {
                    d[i] = allpass(f[i] as f32, &mut self.hp_ap[i], HP_DIRECT);
                    let lp = (d[i] as f64 * 0.53) as f32;
                    d[i] = (lp as f64 + 0.47 * self.hp_rc[i] as f64) as f32;
                    self.hp_rc[i] = d[i];
                }
                let l = ((f[0] as f64 + d[1] as f64 * 0.80) / 2.0) as i32;
                let r = ((f[1] as f64 + d[0] as f64 * 0.80) / 2.0) as i32;
                (f[0], f[1]) = (clip(l), clip(r));
            }
        }
        if self.headphones2 {
            for f in samples.chunks_exact_mut(2) {
                let mut d = [0f32; 2];
                for i in 0..2 {
                    d[i] = allpass(f[i] as f32, &mut self.hp2_ap[i], 0.15);
                    d[i] = self.hp2_rc[i].run(d[i]);
                    d[i] = self.hp2_shelve[i].run(d[i]);
                }
                let l = ((f[0] as f32 + d[1]) / 2.0) as i32;
                let r = ((f[1] as f32 + d[0]) / 2.0) as i32;
                (f[0], f[1]) = (clip(l), clip(r));
            }
        }
        if self.gain {
            for s in samples {
                *s = clip(*s as i32 * self.gain_amount >> 8);
            }
        }
    }
}
