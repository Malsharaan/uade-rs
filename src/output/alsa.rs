//! ALSA output. The library is loaded at run time: the program builds
//! and starts without it.
#![cfg_attr(not(unix), allow(dead_code))]

use std::ffi::{c_char, c_int, c_long, c_uint, c_ulong, c_void, CStr, CString};
use std::{io, ptr};

type Pcm = *mut c_void;

#[cfg(unix)]
extern "C" {
    fn dlopen(name: *const c_char, flags: c_int) -> *mut c_void;
    fn dlsym(lib: *mut c_void, name: *const c_char) -> *mut c_void;
}

// Lets this module be built for the tests on other systems.
#[cfg(not(unix))]
unsafe fn dlopen(_: *const c_char, _: c_int) -> *mut c_void {
    ptr::null_mut()
}
#[cfg(not(unix))]
unsafe fn dlsym(_: *mut c_void, _: *const c_char) -> *mut c_void {
    ptr::null_mut()
}

struct Api {
    open: unsafe extern "C" fn(*mut Pcm, *const c_char, c_int, c_int) -> c_int,
    set_params: unsafe extern "C" fn(Pcm, c_int, c_int, c_uint, c_uint, c_int, c_uint) -> c_int,
    writei: unsafe extern "C" fn(Pcm, *const c_void, c_ulong) -> c_long,
    recover: unsafe extern "C" fn(Pcm, c_int, c_int) -> c_int,
    prepare: unsafe extern "C" fn(Pcm) -> c_int,
    drain: unsafe extern "C" fn(Pcm) -> c_int,
    drop: unsafe extern "C" fn(Pcm) -> c_int,
    close: unsafe extern "C" fn(Pcm) -> c_int,
    strerror: unsafe extern "C" fn(c_int) -> *const c_char,
}

impl Api {
    fn load() -> Option<Api> {
        // SAFETY: the signatures are those of alsa/pcm.h; the library stays loaded.
        unsafe {
            let lib = [c"libasound.so.2", c"libasound.so"]
                .iter()
                .map(|n| dlopen(n.as_ptr(), 2))
                .find(|l| !l.is_null())?;
            macro_rules! sym {
                ($name:literal) => {{
                    let p = dlsym(lib, $name.as_ptr());
                    if p.is_null() {
                        return None;
                    }
                    std::mem::transmute(p)
                }};
            }
            Some(Api {
                open: sym!(c"snd_pcm_open"),
                set_params: sym!(c"snd_pcm_set_params"),
                writei: sym!(c"snd_pcm_writei"),
                recover: sym!(c"snd_pcm_recover"),
                prepare: sym!(c"snd_pcm_prepare"),
                drain: sym!(c"snd_pcm_drain"),
                drop: sym!(c"snd_pcm_drop"),
                close: sym!(c"snd_pcm_close"),
                strerror: sym!(c"snd_strerror"),
            })
        }
    }

    fn check(&self, code: c_long, what: &str) -> io::Result<()> {
        if code >= 0 {
            return Ok(());
        }
        // SAFETY: snd_strerror always returns a static string.
        let msg = unsafe { CStr::from_ptr((self.strerror)(code as c_int)) }.to_string_lossy().into_owned();
        Err(io::Error::other(format!("ALSA: {what}: {msg}")))
    }
}

pub struct Alsa {
    api: Api,
    pcm: Pcm,
}

impl Alsa {
    pub fn open(rate: u32, buffer_ms: u32, device: Option<&str>) -> io::Result<Self> {
        let api = Api::load().ok_or_else(|| io::Error::other("libasound.so.2 is not available"))?;
        let name = CString::new(device.unwrap_or("default"))?;
        let mut pcm = ptr::null_mut();
        // SND_PCM_FORMAT_S16 in the machine's byte order.
        let format = if cfg!(target_endian = "big") { 3 } else { 2 };
        // SAFETY: `pcm` is only used after a successful open.
        unsafe {
            api.check((api.open)(&mut pcm, name.as_ptr(), 0, 0) as c_long, "open")?;
            let a = Alsa { api, pcm };
            let r = (a.api.set_params)(pcm, format, 3, 2, rate, 1, buffer_ms.saturating_mul(1000));
            a.api.check(r as c_long, "set_params")?;
            Ok(a)
        }
    }
}

impl super::Sink for Alsa {
    fn play(&mut self, mut s: &[i16]) -> io::Result<()> {
        while s.len() >= 2 {
            // SAFETY: `s` holds s.len() / 2 stereo frames.
            let n = unsafe { (self.api.writei)(self.pcm, s.as_ptr().cast(), (s.len() / 2) as c_ulong) };
            if n < 0 {
                // Buffer underrun (EPIPE) or suspend: restart the stream.
                let r = unsafe { (self.api.recover)(self.pcm, n as c_int, 1) };
                self.api.check(r as c_long, "write")?;
            } else {
                s = &s[n as usize * 2..];
            }
        }
        Ok(())
    }

    fn discard(&mut self) {
        // SAFETY: the stream is open.
        unsafe {
            (self.api.drop)(self.pcm);
            (self.api.prepare)(self.pcm);
        }
    }

    fn finish(&mut self) -> io::Result<()> {
        // SAFETY: the stream is open; `prepare` allows playing again afterwards.
        unsafe {
            (self.api.drain)(self.pcm);
            (self.api.prepare)(self.pcm);
        }
        Ok(())
    }
}

impl Drop for Alsa {
    fn drop(&mut self) {
        // SAFETY: closed only once.
        unsafe { (self.api.close)(self.pcm) };
    }
}
