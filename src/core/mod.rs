//! Emulation core: 68020, memory, CIAs, copper, Paula and UADE's sound core.
//!
//! In UADE, `uadecore` is a separate process that talks to the frontend
//! through sockets. Here the core runs in a thread and the same protocol
//! (token, read requests, replies) goes through channels.

mod audio;
mod cia;
mod cpu;
mod custom;
mod decode;
mod memory;
mod score;
mod sinctable;
mod write_audio;

use std::sync::mpsc::{Receiver, Sender};

pub use audio::{FilterModel, Resampler};
pub use score::{spawn, Command, Event, Handle, Song};

/// Reason why the emulation stopped.
pub enum Stop { Quit }

pub struct Core {
    ops: Vec<decode::Op>,
    cpu: cpu::Cpu,
    mem: memory::Memory,
    custom: custom::Custom,
    cia: cia::Cias,
    audio: audio::Audio,
    /// Samples produced, interleaved stereo.
    sndbuf: Vec<i16>,
    bytes_per_second: usize,
    /// Each instruction counts as a single cycle ("speed hack").
    time_critical: bool,
    speed_hack: bool,
    stop: Option<Stop>,

    commands: Receiver<Command>,
    events: Sender<Event>,
    files: Receiver<Option<Vec<u8>>>,
    quit: std::sync::Arc<std::sync::atomic::AtomicBool>,
    text_scope: bool,
    start_logged: bool,
    /// Bytes left to produce for the current read request.
    read_size: usize,
    audio_output: bool,
    slow_warned: bool,
    audio_skip: usize,
    old_led: bool,
    ep_options: Vec<u8>,
    cached_file: Option<(Vec<u8>, Option<Vec<u8>>)>,
    /// States already seen by the song end detector.
    dedup: std::collections::HashSet<Vec<u8>>,
}
