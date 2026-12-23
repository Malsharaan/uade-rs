//! Sound output: sound card, file or standard output.

mod file;
#[cfg(any(unix, test))]
mod alsa;
#[cfg(any(unix, test))]
mod pipe;
#[cfg(windows)]
mod winmm;

use std::io;

pub trait Sink {
    /// Sends interleaved stereo samples; waits if necessary.
    fn play(&mut self, samples: &[i16]) -> io::Result<()>;
    /// Discards what has not been heard yet.
    fn discard(&mut self) {}
    /// Waits for the sound to end and releases the output.
    fn finish(&mut self) -> io::Result<()>;
}

/// Silent output (`--get-info`).
pub struct Null;

impl Sink for Null {
    fn play(&mut self, _: &[i16]) -> io::Result<()> {
        Ok(())
    }
    fn finish(&mut self) -> io::Result<()> {
        Ok(())
    }
}

pub fn open_file(name: &str, format: &str, rate: u32) -> io::Result<Box<dyn Sink>> {
    Ok(Box::new(file::FileSink::create(name, format, rate)?))
}

#[cfg(windows)]
pub fn open_live(rate: u32, buffer_ms: u32, _device: Option<&str>) -> io::Result<Box<dyn Sink>> {
    Ok(Box::new(winmm::WaveOut::open(rate, buffer_ms)?))
}

#[cfg(unix)]
pub fn open_live(rate: u32, buffer_ms: u32, device: Option<&str>) -> io::Result<Box<dyn Sink>> {
    match alsa::Alsa::open(rate, buffer_ms, device) {
        Ok(a) => Ok(Box::new(a)),
        Err(e) if device.is_some() => Err(e),
        // Without a usable ALSA, go through a sound server's own program.
        Err(e) => match pipe::Pipe::open(rate) {
            Some(p) => Ok(Box::new(p)),
            None => Err(io::Error::other(format!("{e}; no pw-cat, pacat, aplay or play command either"))),
        },
    }
}
