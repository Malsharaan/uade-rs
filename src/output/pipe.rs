//! Output through an external program (PipeWire, PulseAudio, ALSA or SoX).
#![cfg_attr(not(unix), allow(dead_code))]

use std::io::{self, Write};
use std::process::{Child, Command, Stdio};

pub struct Pipe {
    child: Child,
    command: &'static str,
    rate: u32,
}

// Recent `pw-cat` versions require `--raw`; older ones reject it and exit.
const COMMANDS: [&str; 6] = [
    "pw-cat -p --raw --format s16 --rate RATE --channels 2 -",
    "pw-cat -p --format s16 --rate RATE --channels 2 -",
    "pacat --format=s16le --rate=RATE --channels=2 --latency-msec=200",
    "aplay -q -t raw -f S16_LE -c 2 -r RATE -",
    "play -q -t raw -e signed -b 16 -L -c 2 -r RATE -",
    "sox -q -t raw -e signed -b 16 -L -c 2 -r RATE - -d",
];

fn start(command: &str, rate: u32) -> Option<Child> {
    let line = command.replace("RATE", &rate.to_string());
    let mut words = line.split(' ');
    let mut c = Command::new(words.next()?)
        .args(words)
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    // A program without a sound server exits at once.
    std::thread::sleep(std::time::Duration::from_millis(150));
    matches!(c.try_wait(), Ok(None)).then_some(c)
}

impl Pipe {
    pub fn open(rate: u32) -> Option<Pipe> {
        COMMANDS.iter().find_map(|&command| Some(Pipe { child: start(command, rate)?, command, rate }))
    }

    fn end(&mut self) {
        self.child.stdin = None;
        let _ = self.child.wait();
    }
}

impl super::Sink for Pipe {
    fn play(&mut self, samples: &[i16]) -> io::Result<()> {
        let b: Vec<u8> = samples.iter().flat_map(|s| s.to_le_bytes()).collect();
        self.child.stdin.as_mut().ok_or(io::ErrorKind::BrokenPipe)?.write_all(&b)
    }

    fn discard(&mut self) {
        let _ = self.child.kill();
        self.end();
        if let Some(c) = start(self.command, self.rate) {
            self.child = c;
        }
    }

    fn finish(&mut self) -> io::Result<()> {
        self.end();
        Ok(())
    }
}

impl Drop for Pipe {
    fn drop(&mut self) {
        self.end();
    }
}
