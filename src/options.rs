//! Command line, compatible with that of uade123.

use crate::player::config::{Config, Opt};
use crate::playlist::Playlist;
use crate::terminal::Out;

const HELP: &str = include_str!("help.txt");
pub const KEYS: &str = include_str!("keys.txt");

pub struct Options {
    pub config: Config,
    pub basedir: Option<String>,
    pub playlist: Playlist,
    pub files: Vec<String>,
    pub list: Option<String>,
    pub output: Option<String>,
    pub format: String,
    pub out: Out,
    pub keys: bool,
    pub info: bool,
    pub scan: bool,
    pub set: Option<String>,
    pub shuffle: bool,
    pub recursive: bool,
    pub subsong: Option<i32>,
    pub jump: f64,
    pub buffer_ms: u32,
}

#[derive(Clone, Copy)]
enum Do {
    Set(Opt),
    AoOption, Basedir, BufferTime, File, Format, Help, Info, Jump, Keys, List, Quiet, Recursive, Repeat, Scan,
    Scope, SetSong, Shuffle, Stderr, Stdout, Subsong, Unsupported, Version,
}

#[derive(Clone, Copy, PartialEq)]
enum Arg { No, Required, Optional }
use Arg::*;

/// Long name, letter, argument, action.
const TABLE: &[(&str, char, Arg, Do)] = &[
    ("ao-option", '\0', Required, Do::AoOption),
    ("basedir", '\0', Required, Do::Basedir),
    ("buffer-time", '\0', Required, Do::BufferTime),
    ("debug", 'd', No, Do::Unsupported),
    ("detect-format-by-content", '\0', No, Do::Set(Opt::ContentDetection)),
    ("disable-timeouts", '\0', No, Do::Set(Opt::DisableTimeouts)),
    ("enable-timeouts", '\0', No, Do::Set(Opt::EnableTimeouts)),
    ("ep-option", 'x', Required, Do::Set(Opt::EpOption)),
    ("filter", '\0', Optional, Do::Set(Opt::FilterType)),
    ("force-led", '\0', Required, Do::Set(Opt::ForceLed)),
    ("frequency", '\0', Required, Do::Set(Opt::Frequency)),
    ("gain", 'G', Required, Do::Set(Opt::Gain)),
    ("get-info", 'g', No, Do::Info),
    ("headphones", '\0', No, Do::Set(Opt::Headphones)),
    ("headphones2", '\0', No, Do::Set(Opt::Headphones2)),
    ("help", 'h', No, Do::Help),
    ("ignore", 'i', No, Do::Set(Opt::IgnorePlayerCheck)),
    ("interpolator", '\0', Required, Do::Set(Opt::Resampler)),
    ("jump", 'j', Required, Do::Jump),
    ("keys", 'k', Required, Do::Keys),
    ("list", '@', Required, Do::List),
    ("magic", '\0', No, Do::Set(Opt::ContentDetection)),
    ("mute", 'm', Required, Do::Set(Opt::MuteMask)),
    ("no-ep-end-detect", 'n', No, Do::Set(Opt::NoEpEnd)),
    ("no-song-end", '\0', No, Do::Set(Opt::NoEpEnd)),
    ("ntsc", '\0', No, Do::Set(Opt::Ntsc)),
    ("one", '1', No, Do::Set(Opt::OneSubsong)),
    ("pal", '\0', No, Do::Set(Opt::Pal)),
    ("panning", 'p', Required, Do::Set(Opt::Panning)),
    ("quiet", 'q', No, Do::Quiet),
    ("recursive", 'r', No, Do::Recursive),
    ("repeat", '\0', No, Do::Repeat),
    ("resampler", '\0', Required, Do::Set(Opt::Resampler)),
    ("scan", '\0', No, Do::Scan),
    ("scope", '\0', No, Do::Scope),
    ("set", '\0', Required, Do::SetSong),
    ("shuffle", 'z', No, Do::Shuffle),
    ("silence-timeout", 'y', Required, Do::Set(Opt::SilenceTimeout)),
    ("speed-hack", '\0', No, Do::Set(Opt::SpeedHack)),
    ("stderr", '\0', No, Do::Stderr),
    ("stdout", 'c', No, Do::Stdout),
    ("subsong", 's', Required, Do::Subsong),
    ("subsong-timeout", 'w', Required, Do::Set(Opt::SubsongTimeout)),
    ("timeout", 't', Required, Do::Set(Opt::Timeout)),
    ("verbose", 'v', No, Do::Set(Opt::Verbose)),
    ("version", '\0', No, Do::Version),
    ("write-audio", '\0', Required, Do::Set(Opt::WriteAudio)),
    ("write-audio-fd", '\0', Required, Do::Unsupported),
    ("", 'e', Required, Do::Format),
    ("", 'f', Required, Do::File),
    ("", 'P', Required, Do::Set(Opt::PlayerFile)),
    ("", 'S', Required, Do::Set(Opt::ScoreFile)),
    ("", 'u', Required, Do::Unsupported),
];

pub fn help() -> String {
    format!("uade123 {}\n\n{HELP}{KEYS}\nExample: Play all songs under /chip/fc directory in shuffling mode:\n  \
             uade123 -z -r /chip/fc\n", env!("CARGO_PKG_VERSION"))
}

fn find_long(name: &str) -> Result<usize, String> {
    if let Some(i) = TABLE.iter().position(|t| t.0 == name) {
        return Ok(i);
    }
    // Like getopt_long, accepts an unambiguous abbreviation.
    let found: Vec<usize> = (0..TABLE.len()).filter(|&i| !name.is_empty() && TABLE[i].0.starts_with(name)).collect();
    match found[..] {
        [i] => Ok(i),
        [] => Err(format!("unrecognized option '--{name}'")),
        _ => Err(format!("option '--{name}' is ambiguous")),
    }
}

pub fn parse(args: Vec<String>) -> Result<Options, String> {
    let mut o = Options {
        config: Config::default(), basedir: None, playlist: Playlist::default(), files: Vec::new(), list: None,
        output: None, format: "wav".into(), out: Out::Stdout, keys: true, info: false, scan: false, set: None,
        shuffle: false, recursive: false, subsong: None, jump: 0.0, buffer_ms: 300,
    };
    let (mut quiet, mut stderr) = (false, false);
    let mut args = args.into_iter();
    while let Some(a) = args.next() {
        if a == "--" {
            o.files.extend(args);
            break;
        }
        if let Some(long) = a.strip_prefix("--") {
            let (name, value) = match long.split_once('=') {
                Some((n, v)) => (n, Some(v.to_string())),
                None => (long, None),
            };
            let t = &TABLE[find_long(name)?];
            let value = match (t.2, value) {
                (No, Some(_)) => return Err(format!("option '--{}' doesn't allow an argument", t.0)),
                (Required, None) => {
                    Some(args.next().ok_or_else(|| format!("option '--{}' requires an argument", t.0))?)
                }
                (_, v) => v,
            };
            o.apply(t.3, value, &mut quiet, &mut stderr)?;
        } else if a.len() > 1 && a.starts_with('-') {
            let mut rest = &a[1..];
            while let Some(c) = rest.chars().next() {
                rest = &rest[c.len_utf8()..];
                let t = TABLE.iter().find(|t| t.1 == c).ok_or_else(|| format!("invalid option -- '{c}'"))?;
                let mut value = None;
                if t.2 == Required {
                    value = Some(match std::mem::take(&mut rest) {
                        "" => args.next().ok_or_else(|| format!("option requires an argument -- '{c}'"))?,
                        v => v.to_string(),
                    });
                }
                o.apply(t.3, value, &mut quiet, &mut stderr)?;
            }
        } else {
            o.files.push(a);
        }
    }
    // Sound on standard output pushes messages to standard error.
    stderr |= matches!(o.output.as_deref(), Some("-" | "/dev/stdout"));
    o.out = if quiet { Out::Quiet } else if stderr { Out::Stderr } else { Out::Stdout };
    Ok(o)
}

impl Options {
    fn apply(&mut self, d: Do, value: Option<String>, quiet: &mut bool, stderr: &mut bool) -> Result<(), String> {
        let v = value.as_deref().unwrap_or("");
        match d {
            Do::Set(opt) => self.config.set(opt, value.as_deref())?,
            Do::AoOption => self.config.set(Opt::AoOption, Some(v))?,
            Do::Basedir => self.basedir = value,
            Do::BufferTime => {
                self.buffer_ms = v.parse().ok().filter(|&n| n > 0)
                    .ok_or_else(|| format!("Invalid value: expect > 0. Got {v}"))?;
            }
            Do::File => (self.output, self.keys) = (value, false),
            Do::Stdout => (self.output, self.keys) = (Some("-".into()), false),
            Do::Format => self.format = v.to_ascii_lowercase(),
            Do::Help => {
                print!("{}", help());
                std::process::exit(0);
            }
            Do::Version => {
                println!("uade123 {} (Rust)", env!("CARGO_PKG_VERSION"));
                std::process::exit(0);
            }
            Do::Info => (self.info, *quiet, self.keys) = (true, true, false),
            Do::Jump => {
                self.jump = v.replace(',', ".").parse().ok().filter(|&j: &f64| j >= 0.0 && j.is_finite())
                    .ok_or_else(|| format!("Invalid jump position: {v}"))?;
            }
            Do::Keys => {
                self.keys = match v {
                    "0" => false,
                    "1" => true,
                    _ => return Err(format!("Invalid value: expect 0 or 1. Got {v}")),
                }
            }
            Do::List => self.list = value,
            Do::Quiet => *quiet = true,
            Do::Recursive => self.recursive = true,
            Do::Repeat => self.playlist.repeat = true,
            Do::Scan => (self.scan, self.recursive) = (true, true),
            Do::Scope => {
                *quiet = true;
                self.config.set(Opt::TextScope, None)?;
            }
            Do::SetSong => self.set = value,
            Do::Shuffle => self.shuffle = true,
            Do::Stderr => *stderr = true,
            Do::Subsong => {
                self.subsong = Some(v.parse().ok().filter(|n| (0..=255).contains(n))
                    .ok_or_else(|| format!("Invalid subsong string: {v}"))?);
            }
            Do::Unsupported => {
                return Err("--debug, --write-audio-fd and -u are not supported by this version".into());
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(a: &[&str]) -> Result<Options, String> {
        parse(a.iter().map(|s| s.to_string()).collect())
    }

    #[test]
    fn getopt_style() {
        let o = p(&["-1vt", "60", "a.mod", "--filter=a1200", "--panning", "1", "-s3", "--", "-b"]).unwrap();
        assert_eq!(o.files, ["a.mod", "-b"]);
        assert_eq!((o.config.timeout, o.config.panning, o.subsong), (Some(60), Some(1.0), Some(3)));
        assert_eq!((o.config.one_subsong, o.config.verbose), (Some(true), Some(true)));
        assert!(p(&["--rec"]).unwrap().recursive);
        assert!(p(&["--re"]).is_err() && p(&["-t"]).is_err() && p(&["--bogus"]).is_err() && p(&["-m4"]).is_err());
        assert!(p(&["-m", "23"]).unwrap().config.no_ep_end.is_none());
    }
}
