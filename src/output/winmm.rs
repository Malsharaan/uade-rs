//! Windows audio output through the waveOut API, available on every version.

use std::ffi::c_void;
use std::{io, ptr};

#[repr(C)]
struct WaveFormat {
    tag: u16,
    channels: u16,
    rate: u32,
    bytes_per_second: u32,
    align: u16,
    bits: u16,
    extra: u16,
}

#[repr(C)]
struct WaveHdr {
    data: *mut i16,
    len: u32,
    recorded: u32,
    user: usize,
    flags: u32,
    loops: u32,
    next: *mut WaveHdr,
    reserved: usize,
}

const WHDR_DONE: u32 = 1;
const WAVE_MAPPER: u32 = u32::MAX;
const CALLBACK_EVENT: u32 = 0x50000;
const HDR: u32 = size_of::<WaveHdr>() as u32;

#[link(name = "winmm")]
extern "system" {
    fn waveOutOpen(h: *mut *mut c_void, dev: u32, f: *const WaveFormat, cb: usize, inst: usize, flags: u32) -> u32;
    fn waveOutPrepareHeader(h: *mut c_void, hdr: *mut WaveHdr, size: u32) -> u32;
    fn waveOutUnprepareHeader(h: *mut c_void, hdr: *mut WaveHdr, size: u32) -> u32;
    fn waveOutWrite(h: *mut c_void, hdr: *mut WaveHdr, size: u32) -> u32;
    fn waveOutReset(h: *mut c_void) -> u32;
    fn waveOutClose(h: *mut c_void) -> u32;
}

#[link(name = "kernel32")]
extern "system" {
    fn CreateEventW(attr: *const c_void, manual: i32, state: i32, name: *const u16) -> *mut c_void;
    fn WaitForSingleObject(h: *mut c_void, ms: u32) -> u32;
    fn CloseHandle(h: *mut c_void) -> i32;
}

/// Samples per buffer.
const BLOCK: usize = 2048;

pub struct WaveOut {
    handle: *mut c_void,
    event: *mut c_void,
    /// Headers and data, at fixed addresses as long as the driver uses them.
    headers: Box<[WaveHdr]>,
    _data: Vec<Box<[i16]>>,
    next: usize,
    fill: usize,
}

fn check(code: u32, what: &str) -> io::Result<()> {
    if code == 0 { Ok(()) } else { Err(io::Error::other(format!("{what} failed (MMSYSERR {code})"))) }
}

impl WaveOut {
    pub fn open(rate: u32, buffer_ms: u32) -> io::Result<Self> {
        let blocks = (rate as u64 * 2 * buffer_ms as u64 / 1000).div_ceil(BLOCK as u64).clamp(3, 4096) as usize;
        let format = WaveFormat {
            tag: 1, channels: 2, rate, bytes_per_second: rate * 4, align: 4, bits: 16, extra: 0,
        };
        // SAFETY: the structures follow mmeapi.h; the event outlives the device.
        unsafe {
            let event = CreateEventW(ptr::null(), 0, 0, ptr::null());
            if event.is_null() {
                return Err(io::Error::last_os_error());
            }
            let mut handle = ptr::null_mut();
            if let Err(e) = check(waveOutOpen(&mut handle, WAVE_MAPPER, &format, event as usize, 0, CALLBACK_EVENT), "waveOutOpen") {
                CloseHandle(event);
                return Err(e);
            }
            let mut data: Vec<Box<[i16]>> = (0..blocks).map(|_| vec![0; BLOCK].into_boxed_slice()).collect();
            let mut headers: Box<[WaveHdr]> = data
                .iter_mut()
                .map(|d| WaveHdr {
                    data: d.as_mut_ptr(), len: (BLOCK * 2) as u32, recorded: 0, user: 0, flags: 0, loops: 0,
                    next: ptr::null_mut(), reserved: 0,
                })
                .collect();
            let mut prepared = Ok(());
            for h in headers.iter_mut() {
                prepared = prepared.and(check(waveOutPrepareHeader(handle, h, HDR), "waveOutPrepareHeader"));
                h.flags |= WHDR_DONE;
            }
            let w = WaveOut { handle, event, headers, _data: data, next: 0, fill: 0 };
            prepared.map(|_| w)
        }
    }

    fn done(&self, i: usize) -> bool {
        // SAFETY: the driver changes `flags` asynchronously, hence the volatile read.
        unsafe { ptr::read_volatile(&self.headers[i].flags) & WHDR_DONE != 0 }
    }

    fn wait(&self, i: usize) -> io::Result<()> {
        let mut idle = 0;
        while !self.done(i) {
            // SAFETY: the event is valid until `drop`.
            if unsafe { WaitForSingleObject(self.event, 1000) } == 0 {
                idle = 0;
            } else {
                idle += 1;
                if idle == 10 {
                    return Err(io::Error::other("the audio device stopped responding"));
                }
            }
        }
        Ok(())
    }

    fn submit(&mut self) -> io::Result<()> {
        let h = &mut self.headers[self.next];
        h.len = (self.fill * 2) as u32;
        h.flags &= !WHDR_DONE;
        // SAFETY: the header is prepared, the data valid until WHDR_DONE.
        let r = check(unsafe { waveOutWrite(self.handle, h, HDR) }, "waveOutWrite");
        if r.is_err() {
            h.flags |= WHDR_DONE;
        }
        self.fill = 0;
        self.next = (self.next + 1) % self.headers.len();
        r
    }
}

impl super::Sink for WaveOut {
    fn play(&mut self, mut s: &[i16]) -> io::Result<()> {
        while !s.is_empty() {
            if self.fill == 0 {
                self.wait(self.next)?;
            }
            let n = s.len().min(BLOCK - self.fill);
            // SAFETY: the buffer is free (WHDR_DONE) and `fill + n` does not exceed BLOCK.
            unsafe {
                ptr::copy_nonoverlapping(s.as_ptr(), self.headers[self.next].data.add(self.fill), n);
            }
            self.fill += n;
            s = &s[n..];
            if self.fill == BLOCK {
                self.submit()?;
            }
        }
        Ok(())
    }

    fn discard(&mut self) {
        // SAFETY: the device is open; all buffers have been returned.
        unsafe { waveOutReset(self.handle) };
        self.fill = 0;
    }

    fn finish(&mut self) -> io::Result<()> {
        if self.fill > 0 {
            self.submit()?;
        }
        (0..self.headers.len()).try_for_each(|i| self.wait(i))
    }
}

impl Drop for WaveOut {
    fn drop(&mut self) {
        // SAFETY: waveOutReset returns all the buffers before they are freed.
        unsafe {
            waveOutReset(self.handle);
            for h in self.headers.iter_mut() {
                waveOutUnprepareHeader(self.handle, h, HDR);
            }
            waveOutClose(self.handle);
            CloseHandle(self.event);
        }
    }
}
