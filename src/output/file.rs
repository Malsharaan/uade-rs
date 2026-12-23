//! WAV, AU or raw output (16-bit PCM), to a file or to standard output.

use std::fs::File;
use std::io::{self, BufWriter, Seek, SeekFrom, Write};

enum Out {
    File(BufWriter<File>),
    Stdout(io::Stdout),
}

impl Out {
    fn w(&mut self) -> &mut dyn Write {
        match self {
            Out::File(f) => f,
            Out::Stdout(s) => s,
        }
    }
}

pub struct FileSink {
    out: Out,
    wav: bool,
    big_endian: bool,
    bytes: u64,
}

fn wav_header(rate: u32, bytes: u32) -> Vec<u8> {
    let mut h = Vec::with_capacity(44);
    h.extend_from_slice(b"RIFF");
    h.extend_from_slice(&bytes.saturating_add(36).to_le_bytes());
    h.extend_from_slice(b"WAVEfmt \x10\0\0\0\x01\0\x02\0");
    h.extend_from_slice(&rate.to_le_bytes());
    h.extend_from_slice(&(rate * 4).to_le_bytes());
    h.extend_from_slice(b"\x04\0\x10\0data");
    h.extend_from_slice(&bytes.to_le_bytes());
    h
}

impl FileSink {
    pub fn create(name: &str, format: &str, rate: u32) -> io::Result<Self> {
        let (wav, au) = match format {
            "wav" => (true, false),
            "au" => (false, true),
            "raw" => (false, false),
            _ => return Err(io::Error::other(format!("Invalid output format {format}: expected wav, au or raw"))),
        };
        let out = if name == "-" || name == "/dev/stdout" {
            Out::Stdout(io::stdout())
        } else {
            Out::File(BufWriter::new(File::create(name)?))
        };
        let mut s = FileSink { out, wav, big_endian: au, bytes: 0 };
        if wav {
            // Unknown size: fixed at the end if the output is a file.
            s.out.w().write_all(&wav_header(rate, u32::MAX))?;
        } else if au {
            for v in [0x2e736e64, 24, u32::MAX, 3, rate, 2] {
                s.out.w().write_all(&v.to_be_bytes())?;
            }
        }
        Ok(s)
    }
}

impl super::Sink for FileSink {
    fn play(&mut self, samples: &[i16]) -> io::Result<()> {
        let big = self.big_endian;
        let b: Vec<u8> = samples.iter().flat_map(|s| if big { s.to_be_bytes() } else { s.to_le_bytes() }).collect();
        self.bytes += b.len() as u64;
        self.out.w().write_all(&b)
    }

    fn finish(&mut self) -> io::Result<()> {
        self.out.w().flush()?;
        if let Out::File(f) = &mut self.out {
            let n = u32::try_from(self.bytes).unwrap_or(u32::MAX);
            let f = f.get_mut();
            // A named pipe cannot be rewound: the header remains valid.
            if self.wav && f.seek(SeekFrom::Start(4)).is_ok() {
                f.write_all(&n.saturating_add(36).to_le_bytes())?;
                f.seek(SeekFrom::Start(40))?;
                f.write_all(&n.to_le_bytes())?;
            }
        }
        Ok(())
    }
}
