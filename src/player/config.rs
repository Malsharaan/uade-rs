//! Options: uade.conf, eagleplayer.conf, song.conf and command line (port of uadeconf.c).

use crate::core::FilterModel;
use crate::data::Dir;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Opt {
    AoOption, ContentDetection, DisableTimeouts, EnableTimeouts, EpOption, FilterType, ForceLed,
    ForceLedOff, ForceLedOn, Frequency, Gain, Headphones, Headphones2, IgnorePlayerCheck, MuteMask,
    NoContentDb, NoEpEnd, NoFilter, NoHeadphones, NoPanning, NoPostprocessing, Ntsc, OneSubsong, Pal,
    Panning, PlayerFile, Resampler, ScoreFile, SilenceTimeout, SpeedHack, SubsongTimeout, TextScope,
    Timeout, Verbose, WriteAudio,
}

/// uade.conf keys with their number of significant characters.
const KEYS: &[(&str, usize, Opt)] = &[
    ("ao_option", 2, Opt::AoOption),
    ("detect_format_by_detection", 18, Opt::ContentDetection),
    ("disable_timeout", 1, Opt::DisableTimeouts),
    ("enable_timeout", 2, Opt::EnableTimeouts),
    ("ep_option", 2, Opt::EpOption),
    ("filter_type", 2, Opt::FilterType),
    ("force_led_off", 12, Opt::ForceLedOff),
    ("force_led_on", 12, Opt::ForceLedOn),
    ("force_led", 9, Opt::ForceLed),
    ("frequency", 2, Opt::Frequency),
    ("gain", 1, Opt::Gain),
    ("headphones2", 11, Opt::Headphones2),
    ("headphone", 9, Opt::Headphones),
    ("ignore_player_check", 2, Opt::IgnorePlayerCheck),
    ("interpolator", 2, Opt::Resampler),
    ("magic_detection", 2, Opt::ContentDetection),
    ("mutemask", 2, Opt::MuteMask),
    ("no_content_db", 4, Opt::NoContentDb),
    ("no_ep_end_detect", 4, Opt::NoEpEnd),
    ("no_filter", 4, Opt::NoFilter),
    ("no_song_end", 4, Opt::NoEpEnd),
    ("ntsc", 2, Opt::Ntsc),
    ("one_subsong", 1, Opt::OneSubsong),
    ("pal", 3, Opt::Pal),
    ("panning_value", 3, Opt::Panning),
    ("resampler", 1, Opt::Resampler),
    ("silence_timeout_value", 2, Opt::SilenceTimeout),
    ("speed_hack", 2, Opt::SpeedHack),
    ("subsong_timeout_value", 2, Opt::SubsongTimeout),
    ("timeout_value", 1, Opt::Timeout),
    ("verbose", 1, Opt::Verbose),
];

/// Boolean options of eagleplayer.conf and song.conf.
const FLAGS: &[(&str, Option<(Opt, Option<&str>)>)] = &[
    ("a500", Some((Opt::FilterType, Some("a500")))),
    ("a1200", Some((Opt::FilterType, Some("a1200")))),
    ("always_ends", Some((Opt::DisableTimeouts, None))),
    ("broken_song_end", Some((Opt::NoEpEnd, None))),
    ("detect_format_by_content", Some((Opt::ContentDetection, None))),
    ("ignore_player_check", Some((Opt::IgnorePlayerCheck, None))),
    ("led_off", Some((Opt::ForceLedOff, None))),
    ("led_on", Some((Opt::ForceLedOn, None))),
    ("never_ends", None),
    ("no_ep_end_detect", Some((Opt::NoEpEnd, None))),
    ("no_filter", Some((Opt::NoFilter, None))),
    ("no_headphones", Some((Opt::NoHeadphones, None))),
    ("no_panning", Some((Opt::NoPanning, None))),
    ("no_postprocessing", Some((Opt::NoPostprocessing, None))),
    ("ntsc", Some((Opt::Ntsc, None))),
    ("one_subsong", Some((Opt::OneSubsong, None))),
    ("pal", Some((Opt::Pal, None))),
    ("reject", None),
    ("speed_hack", Some((Opt::SpeedHack, None))),
];

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Attr { EpOption, Player, Subsongs, Set(Opt) }

const ATTRS: &[(&str, Attr)] = &[
    ("epopt", Attr::EpOption),
    ("gain", Attr::Set(Opt::Gain)),
    ("interpolator", Attr::Set(Opt::Resampler)),
    ("panning", Attr::Set(Opt::Panning)),
    ("player", Attr::Player),
    ("resampler", Attr::Set(Opt::Resampler)),
    ("silence_timeout", Attr::Set(Opt::SilenceTimeout)),
    ("subsong_timeout", Attr::Set(Opt::SubsongTimeout)),
    ("subsongs", Attr::Subsongs),
    ("timeout", Attr::Set(Opt::Timeout)),
];

/// Options attached to a player or to a song.
#[derive(Clone, Default, Debug)]
pub struct Attributes {
    flags: u32,
    list: Vec<(Attr, String)>,
}

/// What the attributes provide besides the configuration.
#[derive(Default)]
pub struct Overrides {
    pub player: Option<String>,
    pub ep_options: Vec<String>,
}

impl Attributes {
    /// Parses one word of the line; false if it is not recognised.
    pub fn parse(&mut self, item: &str) -> bool {
        if let Some(i) = FLAGS.iter().position(|f| f.0.eq_ignore_ascii_case(item)) {
            self.flags |= 1 << i;
            return true;
        }
        let Some((key, value)) = item.split_once('=') else { return false };
        match ATTRS.iter().find(|a| a.0.eq_ignore_ascii_case(key)) {
            Some(a) => {
                self.list.push((a.1, value.to_string()));
                true
            }
            None => false,
        }
    }

    pub fn content_detection(&self) -> bool {
        FLAGS.iter().enumerate().any(|(i, f)| self.flags >> i & 1 != 0 && f.0 == "detect_format_by_content")
    }

    pub fn apply(&self, config: &mut Config, over: &mut Overrides) {
        for (i, (name, action)) in FLAGS.iter().enumerate() {
            if self.flags >> i & 1 != 0 {
                match action {
                    Some((opt, value)) => config.set_or_warn(*opt, *value),
                    None => eprintln!("uade warning: {name} is not implemented."),
                }
            }
        }
        // UADE stacks the attributes: the last one written is applied first.
        for (attr, value) in self.list.iter().rev() {
            match attr {
                Attr::EpOption => over.ep_options.push(value.clone()),
                Attr::Player => over.player = Some(value.clone()),
                Attr::Subsongs => eprintln!("Subsongs not implemented."),
                Attr::Set(o) => config.set_or_warn(*o, Some(value)),
            }
        }
    }
}

/// Configuration; `None` means "not specified".
#[derive(Clone, Default)]
pub struct Config {
    pub ao_options: Option<Vec<String>>,
    pub content_detection: Option<bool>,
    pub ep_options: Option<Vec<String>>,
    pub filter_type: Option<FilterModel>,
    pub frequency: Option<u32>,
    pub gain: Option<f32>,
    pub headphones: Option<bool>,
    pub headphones2: Option<bool>,
    pub ignore_player_check: Option<bool>,
    pub led_forced: Option<bool>,
    pub led_state: Option<bool>,
    pub mutemask: Option<u32>,
    pub no_content_db: Option<bool>,
    pub no_ep_end: Option<bool>,
    pub no_filter: Option<bool>,
    pub no_postprocessing: Option<bool>,
    pub ntsc: Option<bool>,
    pub one_subsong: Option<bool>,
    pub panning: Option<f32>,
    pub panning_enable: Option<bool>,
    pub player_file: Option<String>,
    pub resampler: Option<String>,
    pub score_file: Option<String>,
    pub silence_timeout: Option<i64>,
    pub speed_hack: Option<bool>,
    pub subsong_timeout: Option<i64>,
    pub text_scope: Option<bool>,
    pub timeout: Option<i64>,
    pub use_timeouts: Option<bool>,
    pub verbose: Option<bool>,
    pub write_audio: Option<String>,
}

fn number(value: &str, low: f64, high: f64, what: &str) -> Result<f32, String> {
    match value.trim().replace(',', ".").parse::<f64>() {
        Ok(v) if v >= low && v <= high => Ok(v as f32),
        _ => Err(format!("Invalid {what} value: {value}")),
    }
}

impl Config {
    pub fn set(&mut self, opt: Opt, value: Option<&str>) -> Result<(), String> {
        let need = || value.ok_or_else(|| format!("option {opt:?} needs a value"));
        let seconds = |what: &str| -> Result<Option<i64>, String> {
            let v = need()?;
            match v.trim().parse::<i32>() {
                Ok(t) if t >= -1 => Ok(Some(t as i64)),
                _ => Err(format!("Invalid {what} value: {v}")),
            }
        };
        let yes = Some(true);
        match opt {
            Opt::AoOption => self.ao_options.get_or_insert_default().push(need()?.into()),
            Opt::ContentDetection => self.content_detection = yes,
            Opt::DisableTimeouts => self.use_timeouts = Some(false),
            Opt::EnableTimeouts => self.use_timeouts = yes,
            Opt::EpOption => self.ep_options.get_or_insert_default().push(need()?.into()),
            Opt::FilterType => {
                self.no_filter = Some(false);
                if let Some(v) = value.map(str::to_ascii_lowercase) {
                    if v == "none" {
                        self.no_filter = yes;
                    } else {
                        self.filter_type = Some(FilterModel::A500);
                        if v.starts_with("a1200") {
                            self.filter_type = Some(FilterModel::A1200);
                        } else if !v.starts_with("a500") {
                            return Err(format!("Unknown filter model: {v}"));
                        }
                    }
                }
            }
            Opt::ForceLed => {
                self.led_state = Some(match need()?.to_ascii_lowercase().as_str() {
                    "off" | "0" => false,
                    "on" | "1" => true,
                    v => return Err(format!("Unknown force led argument: {v}")),
                });
                self.led_forced = yes;
            }
            Opt::ForceLedOff => (self.led_forced, self.led_state) = (yes, Some(false)),
            Opt::ForceLedOn => (self.led_forced, self.led_state) = (yes, yes),
            Opt::Frequency => {
                let v = need()?;
                let f: i64 = v.trim().parse().map_err(|_| format!("Invalid frequency number: {v}"))?;
                // The upper bound is the bus frequency of an NTSC Amiga.
                if !(1..=3579545).contains(&f) {
                    self.frequency = Some(44100);
                    return Err(format!("Frequency out of bounds: {f}"));
                }
                self.frequency = Some(f as u32);
            }
            Opt::Gain => self.gain = Some(number(need()?, 0.0, 128.0, "gain")?),
            Opt::Headphones => self.headphones = yes,
            Opt::Headphones2 => self.headphones2 = yes,
            Opt::IgnorePlayerCheck => self.ignore_player_check = yes,
            Opt::MuteMask => {
                let mut m = self.mutemask.unwrap_or(0);
                for c in value.unwrap_or("").chars() {
                    match c.to_digit(4) {
                        Some(d) => m |= 1 << d,
                        None => return Err(format!(
                            "expected string consisting of characters 0, 1, 2 or 3. Got {}", value.unwrap())),
                    }
                }
                self.mutemask = Some(m);
            }
            Opt::NoContentDb => self.no_content_db = yes,
            Opt::NoEpEnd => self.no_ep_end = yes,
            Opt::NoFilter => self.no_filter = yes,
            Opt::NoHeadphones => (self.headphones, self.headphones2) = (Some(false), Some(false)),
            Opt::NoPanning => self.panning_enable = Some(false),
            Opt::NoPostprocessing => self.no_postprocessing = yes,
            Opt::Ntsc => self.ntsc = yes,
            Opt::OneSubsong => self.one_subsong = yes,
            Opt::Pal => self.ntsc = Some(false),
            Opt::Panning => {
                self.panning = Some(number(need()?, 0.0, 2.0, "panning")?);
                self.panning_enable = yes;
            }
            Opt::PlayerFile => self.player_file = Some(need()?.into()),
            Opt::Resampler => self.resampler = Some(need()?.into()),
            Opt::ScoreFile => self.score_file = Some(need()?.into()),
            Opt::SilenceTimeout => self.silence_timeout = seconds("silence timeout")?,
            Opt::SpeedHack => self.speed_hack = yes,
            Opt::SubsongTimeout => self.subsong_timeout = seconds("subsong timeout")?,
            Opt::TextScope => self.text_scope = yes,
            Opt::Timeout => self.timeout = seconds("timeout")?,
            Opt::Verbose => self.verbose = yes,
            Opt::WriteAudio => self.write_audio = Some(need()?.into()),
        }
        Ok(())
    }

    pub fn set_or_warn(&mut self, opt: Opt, value: Option<&str>) {
        if let Err(e) = self.set(opt, value) {
            eprintln!("uade warning: {e}");
        }
    }

    /// Options specified in `other` take precedence.
    pub fn merge(&mut self, other: &Config) {
        macro_rules! merge {
            ($($f:ident)*) => { $( if other.$f.is_some() { self.$f = other.$f.clone(); } )* };
        }
        merge!(ao_options content_detection ep_options filter_type frequency gain headphones headphones2
            ignore_player_check led_forced led_state mutemask no_content_db no_ep_end no_filter
            no_postprocessing ntsc one_subsong panning panning_enable player_file resampler score_file
            silence_timeout speed_hack subsong_timeout text_scope timeout use_timeouts verbose write_audio);
        // An explicit timeout re-enables timeouts.
        if other.timeout.is_some() {
            self.use_timeouts = Some(true);
        }
    }

    fn parse(text: &str, name: &str) -> Config {
        let mut c = Config::default();
        for (n, line) in text.lines().enumerate() {
            let mut words = line.split_whitespace();
            let Some(key) = words.next().filter(|_| !line.starts_with('#')) else { continue };
            let found = KEYS.iter().find(|k| key.as_bytes().starts_with(&k.0.as_bytes()[..k.1]));
            match found {
                Some(k) => c.set_or_warn(k.2, words.next()),
                None => eprintln!("Unknown config key in {name} on line {}: {key}", n + 1),
            }
        }
        c
    }

    /// Loads uade.conf: from the forced directory, the user's, or the one supplied.
    pub fn load(base: &Dir, forced: bool) -> Config {
        let home = crate::data::home_dir().map(Dir::Real);
        let order = if forced { [Some(base), home.as_ref(), None] } else { [home.as_ref(), Some(base), None] };
        for dir in order.into_iter().flatten() {
            if let Some(d) = dir.read("uade.conf") {
                return Config::parse(&String::from_utf8_lossy(&d), &dir.display("uade.conf"));
            }
        }
        eprintln!("uade warning: uade.conf not loaded");
        Config::default()
    }

    pub fn is_verbose(&self) -> bool {
        self.verbose == Some(true)
    }

    pub fn rate(&self) -> u32 {
        self.frequency.unwrap_or(44100)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn file_then_command_line() {
        let mut c = Config::parse("# note\npanning 0,5\nforce_led_on\ntimeout 5\nfilter none\n", "test");
        assert_eq!((c.panning, c.led_state, c.timeout, c.no_filter), (Some(0.5), Some(true), Some(5), Some(true)));
        let mut o = Config::default();
        o.set(Opt::FilterType, Some("A1200")).unwrap();
        o.set(Opt::MuteMask, Some("13")).unwrap();
        c.set(Opt::DisableTimeouts, None).unwrap();
        c.merge(&o);
        assert_eq!((c.no_filter, c.mutemask, c.use_timeouts), (Some(false), Some(0b1010), Some(false)));
        o.set(Opt::Timeout, Some("9")).unwrap();
        c.merge(&o);
        assert_eq!((c.timeout, c.use_timeouts), (Some(9), Some(true)));
        assert!(o.set(Opt::Panning, Some("3")).is_err());
    }
}
