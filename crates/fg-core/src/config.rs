//! Per-game profile read from a small `key = value` file (a TOML subset), reloaded when the
//! file changes.

use std::path::PathBuf;
use std::time::SystemTime;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    Off,
    Present,
}

/// What the layer writes under the log directory: nothing, the log and counters, or everything.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Logging {
    Off,
    Basic,
    Full,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Profile {
    pub mode: Mode,
    pub consistency_low: f32,
    pub consistency_high: f32,
    pub hud_threshold: f32,
    pub occlusion_low: f32,
    pub occlusion_high: f32,
    pub vignette: f32,
    pub hold_circles: [[f32; 3]; fg_gpu::MAX_HOLD_CIRCLES],
    pub shortest_interval_ms: u64,
    pub longest_interval_ms: u64,
    pub real_fps_limit: u32,
    pub overlay: bool,
    pub generated_marker: bool,
    /// Timing windows, fill traces and their log lines; off removes the bookkeeping from the
    /// present path.
    pub telemetry: bool,
    pub logging: Logging,
    /// Lets the `dump_burst` trigger file start a frame recording.
    pub recorder: bool,
    pub force_fifo: bool,
    pub min_present_gap_micros: u32,
    /// Generated frames per real frame: 1 is 2x, 2 is 3x.
    pub generated_frames: usize,
    /// The layer picks the number of generated frames itself to reach `target_fps`.
    pub auto: bool,
    /// Frames per second to show while `auto` is on.
    pub target_fps: u32,
    /// With `auto`: fill every missing display slot instead of stepping between 2x and 3x.
    pub exact_fill: bool,
    /// With `exact_fill`: real frames per second the game is held to while the display grid stays at
    /// `target_fps`; the missing slots are filled with up to 3 generated frames. 0 holds the game at `target_fps`.
    pub fill_cap: u32,
    /// With `exact_fill`: every display slot gets its own moment of motion, and a real frame that
    /// misses a slot is replaced by an interpolated one (even timeline).
    pub fill_even: bool,
}

impl Default for Profile {
    fn default() -> Profile {
        Profile {
            mode: Mode::Off,
            consistency_low: 0.03,
            consistency_high: 0.12,
            hud_threshold: 0.05,
            occlusion_low: 0.10,
            occlusion_high: 0.30,
            vignette: 0.0,
            hold_circles: [[0.0; 3]; fg_gpu::MAX_HOLD_CIRCLES],
            shortest_interval_ms: 8,
            longest_interval_ms: 100,
            real_fps_limit: 0,
            overlay: false,
            generated_marker: false,
            telemetry: false,
            logging: Logging::Basic,
            recorder: false,
            force_fifo: true,
            min_present_gap_micros: 11_100,
            generated_frames: 1,
            auto: false,
            target_fps: 90,
            exact_fill: false,
            fill_cap: 0,
            fill_even: false,
        }
    }
}

/// `explicit` (DECKFG_PROFILE) wins; otherwise the profile is named after the running executable,
/// so a process without its own profile file runs with the layer off.
pub fn profile_path(explicit: Option<String>, home: &str, process_name: &str) -> PathBuf {
    if let Some(path) = explicit {
        return PathBuf::from(path);
    }
    let stem = process_name
        .trim()
        .rsplit_once('.')
        .map_or(process_name.trim(), |(stem, _)| stem)
        .to_lowercase();
    let stem = if stem.is_empty() { "unknown".to_string() } else { stem };
    PathBuf::from(format!("{home}/.config/deck-framegen/profiles/{stem}.toml"))
}

impl Profile {
    pub fn factor(&self) -> crate::pacing::Factor {
        let generated = match (self.auto, self.exact_fill && (self.fill_cap > 0 || self.fill_even)) {
            (true, true) => self.generated_frames.max(3),
            (true, false) => 2,
            (false, _) => self.generated_frames,
        };
        crate::pacing::Factor::new(generated).unwrap_or(crate::pacing::Factor::SINGLE)
    }

    pub fn parse(text: &str) -> Result<Profile, String> {
        let mut profile = Profile::default();
        let mut circles = 0;
        for (number, line) in text.trim_start_matches('\u{feff}').lines().enumerate() {
            let line = line.split('#').next().unwrap_or("").trim();
            if line.is_empty() {
                continue;
            }
            let (key, value) = line
                .split_once('=')
                .ok_or_else(|| format!("line {}: expected key = value", number + 1))?;
            let (key, value) = (key.trim(), value.trim().trim_matches('"'));
            let float = || {
                value
                    .parse::<f32>()
                    .ok()
                    .filter(|parsed| parsed.is_finite())
                    .ok_or_else(|| format!("line {}: bad number for {key}", number + 1))
            };
            let boolean = || match value {
                "true" => Ok(true),
                "false" => Ok(false),
                _ => Err(format!("line {}: {key} must be true or false", number + 1)),
            };
            let integer = || {
                value
                    .parse::<u64>()
                    .map_err(|_| format!("line {}: bad integer for {key}", number + 1))
            };
            match key {
                "mode" => {
                    profile.mode = match value {
                        "off" => Mode::Off,
                        "present" => Mode::Present,
                        _ => return Err(format!("line {}: mode must be off or present", number + 1)),
                    }
                }
                "consistency_low" => profile.consistency_low = float()?,
                "consistency_high" => profile.consistency_high = float()?,
                "hud_threshold" => profile.hud_threshold = float()?,
                "occlusion_low" => profile.occlusion_low = float()?,
                "occlusion_high" => profile.occlusion_high = float()?,
                "vignette" => profile.vignette = float()?,
                "hold_circle" => {
                    let numbers: Vec<f32> = value
                        .split(',')
                        .map(|part| part.trim().parse::<f32>().ok().filter(|parsed| parsed.is_finite()))
                        .collect::<Option<_>>()
                        .unwrap_or_default();
                    if numbers.len() != 3 || circles == fg_gpu::MAX_HOLD_CIRCLES {
                        return Err(format!(
                            "line {}: hold_circle takes x, y, radius and at most {} circles",
                            number + 1,
                            fg_gpu::MAX_HOLD_CIRCLES
                        ));
                    }
                    profile.hold_circles[circles] = [numbers[0], numbers[1], numbers[2]];
                    circles += 1;
                }
                "shortest_interval_ms" => profile.shortest_interval_ms = integer()?,
                "longest_interval_ms" => profile.longest_interval_ms = integer()?,
                "overlay" => profile.overlay = boolean()?,
                "generated_marker" => profile.generated_marker = boolean()?,
                "telemetry" => profile.telemetry = boolean()?,
                "recorder" => profile.recorder = boolean()?,
                "logging" => {
                    profile.logging = match value {
                        "off" => Logging::Off,
                        "basic" => Logging::Basic,
                        "full" => Logging::Full,
                        _ => return Err(format!("line {}: logging is off, basic or full", number + 1)),
                    }
                }
                "force_fifo" => profile.force_fifo = boolean()?,
                "min_present_gap_micros" => profile.min_present_gap_micros = integer()?.min(50_000) as u32,
                "generated_frames" => profile.generated_frames = integer()?.clamp(1, 4) as usize,
                "auto" => profile.auto = boolean()?,
                "exact_fill" => profile.exact_fill = boolean()?,
                "fill_cap" => profile.fill_cap = integer()?.min(90) as u32,
                "fill_even" => profile.fill_even = boolean()?,
                "target_fps" => profile.target_fps = integer()?.clamp(30, 90) as u32,
                "real_fps_limit" => profile.real_fps_limit = integer()?.min(240) as u32,
                _ => return Err(format!("line {}: unknown key {key}", number + 1)),
            }
        }
        Ok(profile)
    }
}

pub struct ProfileFile {
    error: Option<String>,
    path: PathBuf,
    modified: Option<SystemTime>,
    current: Profile,
}

impl ProfileFile {
    pub fn new(path: PathBuf) -> ProfileFile {
        let mut file = ProfileFile {
            path,
            modified: None,
            current: Profile::default(),
            error: None,
        };
        file.refresh();
        file
    }

    /// The parse error of the last reload, once; a missing file is not an error.
    pub fn take_error(&mut self) -> Option<String> {
        self.error.take()
    }

    pub fn current(&self) -> &Profile {
        &self.current
    }

    /// Re-reads the file when its modification time changed. A missing or invalid file
    /// keeps generation off, so a typo never leaves a half-applied profile.
    pub fn refresh(&mut self) -> bool {
        let modified = std::fs::metadata(&self.path)
            .and_then(|metadata| metadata.modified())
            .ok();
        if modified == self.modified {
            return false;
        }
        self.modified = modified;
        let parsed = std::fs::read_to_string(&self.path)
            .map_err(|error| error.to_string())
            .and_then(|text| Profile::parse(&text));
        self.error = match (&parsed, modified) {
            (Err(error), Some(_)) => Some(error.clone()),
            _ => None,
        };
        let loaded = parsed.unwrap_or_default();
        let changed = loaded != self.current;
        self.current = loaded;
        changed
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn profile_is_named_after_the_executable() {
        let path = |explicit: Option<&str>, name: &str| {
            super::profile_path(explicit.map(String::from), "/home/deck", name)
                .to_string_lossy()
                .into_owned()
        };
        assert_eq!(
            path(None, "RDR2.exe"),
            "/home/deck/.config/deck-framegen/profiles/rdr2.toml"
        );
        assert_eq!(
            path(None, "HogwartsLegacy.exe\n"),
            "/home/deck/.config/deck-framegen/profiles/hogwartslegacy.toml"
        );
        assert_eq!(path(None, ""), "/home/deck/.config/deck-framegen/profiles/unknown.toml");
        assert_eq!(path(Some("/tmp/custom.toml"), "RDR2.exe"), "/tmp/custom.toml");
    }

    use super::*;

    #[test]
    fn parses_values_and_comments() {
        let profile = Profile::parse("# rdr2\nmode = \"present\"\nhud_threshold = 0.1 # strict\n").unwrap();
        assert_eq!(profile.mode, Mode::Present);
        assert_eq!(profile.hud_threshold, 0.1);
        assert_eq!(profile.consistency_low, Profile::default().consistency_low);
    }

    #[test]
    fn parses_hold_circles_and_vignette() {
        let profile =
            Profile::parse("vignette = 1.2\nhold_circle = 0.12, 0.8, 0.09\nhold_circle = 0.05,0.7,0.02\n").unwrap();
        assert_eq!(profile.vignette, 1.2);
        assert_eq!(profile.hold_circles[0], [0.12, 0.8, 0.09]);
        assert_eq!(profile.hold_circles[1], [0.05, 0.7, 0.02]);
        assert_eq!(profile.hold_circles[2], [0.0; 3]);
        assert!(Profile::parse("hold_circle = 0.1, 0.2").is_err());
        assert!(Profile::parse(&"hold_circle = 0.1, 0.2, 0.3\n".repeat(5)).is_err());
    }

    #[test]
    fn parses_real_fps_limit() {
        assert_eq!(Profile::parse("real_fps_limit = 30").unwrap().real_fps_limit, 30);
        assert_eq!(Profile::parse("").unwrap().real_fps_limit, 0);
    }

    #[test]
    fn parses_min_present_gap() {
        assert_eq!(
            Profile::parse("min_present_gap_micros = 11500")
                .unwrap()
                .min_present_gap_micros,
            11500
        );
        assert_eq!(Profile::parse("").unwrap().min_present_gap_micros, 11_100);
        assert_eq!(
            Profile::parse("min_present_gap_micros = 0")
                .unwrap()
                .min_present_gap_micros,
            0
        );
    }

    #[test]
    fn fifo_is_forced_by_default_and_can_be_switched_off() {
        assert!(Profile::parse("").unwrap().force_fifo);
        assert!(!Profile::parse("force_fifo = false").unwrap().force_fifo);
    }

    #[test]
    fn marker_and_telemetry_are_off_by_default_and_can_be_switched_on() {
        assert!(!Profile::parse("").unwrap().generated_marker);
        assert!(Profile::parse("generated_marker = true").unwrap().generated_marker);
        assert!(!Profile::parse("").unwrap().telemetry);
        assert!(Profile::parse("telemetry = true").unwrap().telemetry);
    }

    #[test]
    fn parses_overlay_flag() {
        assert!(Profile::parse("overlay = true").unwrap().overlay);
        assert!(!Profile::parse("overlay = false").unwrap().overlay);
        assert!(!Profile::parse("").unwrap().overlay);
    }

    #[test]
    fn rejects_unknown_keys_and_modes() {
        assert!(Profile::parse("speed = 3").is_err());
        assert!(Profile::parse("mode = on").is_err());
        assert!(Profile::parse("mode").is_err());
    }

    #[test]
    fn booleans_and_numbers_are_strict() {
        for line in [
            "overlay = True",
            "overlay = 1",
            "force_fifo = flase",
            "generated_marker = yes",
        ] {
            assert!(Profile::parse(line).is_err(), "{line}");
        }
        for line in [
            "vignette = nan",
            "hud_threshold = inf",
            "hold_circle = 0.1, 0.2, x",
            "hold_circle = 0.1, 0.2",
        ] {
            assert!(Profile::parse(line).is_err(), "{line}");
        }
    }

    #[test]
    fn a_byte_order_mark_is_ignored() {
        assert_eq!(Profile::parse("\u{feff}mode = present\n").unwrap().mode, Mode::Present);
    }

    #[test]
    fn every_key_the_plugin_writes_is_known() {
        let source = include_str!("../../../decky-plugin/py_modules/profile_files.py");
        let start = source.find("PROFILE_KEYS = {").unwrap();
        let line = &source[start..start + source[start..].find("\n}\n").unwrap()];
        let keys: Vec<&str> = line
            .split("\":")
            .filter_map(|part| part.rsplit('"').next())
            .filter(|key| !key.is_empty() && key.chars().all(|c| c.is_ascii_lowercase() || c == '_'))
            .collect();
        assert!(keys.len() >= 3, "{keys:?}");
        for key in keys {
            if let Err(error) = Profile::parse(&format!("{key} = 1")) {
                assert!(!error.contains("unknown key"), "{key}: {error}");
            }
        }
    }

    #[test]
    fn missing_file_means_off() {
        let file = ProfileFile::new(PathBuf::from("/nonexistent/deckfg/profile.toml"));
        assert_eq!(file.current().mode, Mode::Off);
    }

    #[test]
    fn reloads_when_file_changes() {
        let path = std::env::temp_dir().join(format!("deckfg-profile-{}.toml", std::process::id()));
        std::fs::write(&path, "mode = present\n").unwrap();
        let mut file = ProfileFile::new(path.clone());
        assert_eq!(file.current().mode, Mode::Present);
        assert!(!file.refresh());
        std::thread::sleep(std::time::Duration::from_millis(20));
        std::fs::write(&path, "mode = present\nhud_threshold = 0.1\n").unwrap();
        assert!(file.refresh());
        assert_eq!(file.current().mode, Mode::Present);
        std::fs::write(&path, "garbage").unwrap();
        std::thread::sleep(std::time::Duration::from_millis(20));
        std::fs::write(&path, "garbage here").unwrap();
        file.refresh();
        assert_eq!(file.current().mode, Mode::Off);
        std::fs::remove_file(&path).unwrap();
    }

    #[test]
    fn parse_error_is_reported_once_and_a_missing_file_is_not_an_error() {
        let missing = ProfileFile::new(PathBuf::from("/nonexistent/deckfg/profile.toml"));
        assert!(missing.error.is_none());
        let path = std::env::temp_dir().join(format!("deckfg-profile-error-{}.toml", std::process::id()));
        std::fs::write(&path, "no_such_key = 1\n").unwrap();
        let mut file = ProfileFile::new(path.clone());
        let error = file.take_error().expect("unknown key is reported");
        assert!(error.contains("no_such_key"));
        assert!(file.take_error().is_none());
        std::fs::remove_file(&path).unwrap();
    }

    #[test]
    fn logging_and_recorder_default_to_production_values() {
        let profile = Profile::default();
        assert_eq!(profile.logging, Logging::Basic);
        assert!(!profile.recorder && !profile.telemetry && !profile.generated_marker);
        assert_eq!(Profile::parse("logging = off").unwrap().logging, Logging::Off);
        assert_eq!(
            Profile::parse("logging = full\nrecorder = true").unwrap().logging,
            Logging::Full
        );
        assert!(Profile::parse("recorder = true").unwrap().recorder);
        assert!(Profile::parse("logging = loud").is_err());
    }

    #[test]
    fn generated_frames_defaults_to_one_and_is_limited() {
        assert_eq!(Profile::parse("").unwrap().factor(), crate::pacing::Factor::SINGLE);
        assert_eq!(Profile::parse("generated_frames = 2").unwrap().factor().generated(), 2);
        assert_eq!(Profile::parse("generated_frames = 3").unwrap().factor().generated(), 3);
        assert_eq!(Profile::parse("generated_frames = 4").unwrap().factor().generated(), 4);
        assert_eq!(Profile::parse("generated_frames = 9").unwrap().factor().generated(), 4);
        assert_eq!(Profile::parse("generated_frames = 0").unwrap().factor().generated(), 1);
    }

    #[test]
    fn fill_even_parses_and_raises_the_factor_with_exact_fill() {
        assert!(!Profile::parse("").unwrap().fill_even);
        let even = Profile::parse("auto = true\nexact_fill = true\nfill_even = true").unwrap();
        assert!(even.fill_even);
        assert_eq!(even.factor().generated(), 3);
        assert_eq!(
            Profile::parse("auto = true\nfill_even = true")
                .unwrap()
                .factor()
                .generated(),
            2
        );
        assert!(Profile::parse("fill_even = 1").is_err());
    }

    #[test]
    fn fill_cap_raises_the_factor_only_for_exact_fill() {
        assert_eq!(Profile::parse("").unwrap().fill_cap, 0);
        assert_eq!(Profile::parse("fill_cap = 500").unwrap().fill_cap, 90);
        assert_eq!(
            Profile::parse("auto = true\nfill_cap = 30")
                .unwrap()
                .factor()
                .generated(),
            2
        );
        assert_eq!(
            Profile::parse("auto = true\nexact_fill = true")
                .unwrap()
                .factor()
                .generated(),
            2
        );
        let capped = Profile::parse("auto = true\nexact_fill = true\nfill_cap = 30").unwrap();
        assert_eq!(capped.factor().generated(), 3);
        assert!(Profile::parse("fill_cap = many").is_err());
    }

    #[test]
    fn auto_target_and_exact_fill_parse_strictly() {
        let defaults = Profile::parse("").unwrap();
        assert!(!defaults.auto && !defaults.exact_fill);
        assert_eq!(defaults.target_fps, 90);
        let profile = Profile::parse("auto = true\ntarget_fps = 45\nexact_fill = true").unwrap();
        assert!(profile.auto && profile.exact_fill);
        assert_eq!(profile.target_fps, 45);
        assert_eq!(profile.factor().generated(), 2);
        assert_eq!(Profile::parse("target_fps = 5").unwrap().target_fps, 30);
        assert_eq!(Profile::parse("target_fps = 500").unwrap().target_fps, 90);
        assert!(Profile::parse("auto = yes").is_err());
        assert!(Profile::parse("generated_frames = auto").is_err());
    }
}
