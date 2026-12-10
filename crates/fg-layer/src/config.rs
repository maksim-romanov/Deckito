//! Per-game profile read from a small `key = value` file (a TOML subset), reloaded when the
//! file changes.

use std::path::PathBuf;
use std::time::SystemTime;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    Off,
    Dry,
    Present,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Profile {
    pub mode: Mode,
    pub consistency_low: f32,
    pub consistency_high: f32,
    pub hud_threshold: f32,
    pub occlusion_low: f32,
    pub occlusion_high: f32,
    pub shortest_interval_ms: u64,
    pub longest_interval_ms: u64,
    pub real_fps_limit: u32,
    pub overlay: bool,
    pub debug_flash: bool,
    pub debug_flash_real: bool,
    pub debug_generated_late: bool,
    pub generated_marker: bool,
    pub force_fifo: bool,
    pub immediate_present: bool,
    pub synthetic: bool,
    pub synthetic_red_only: bool,
    pub synthetic_red_last: bool,
    pub synthetic_paint_real: bool,
    pub synthetic_threaded: bool,
    pub present_via_top: bool,
    pub real_delay_micros: u32,
    pub min_present_gap_micros: u32,
    pub synthetic_gap_micros: u32,
    pub acquire_wait_micros: u32,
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
            shortest_interval_ms: 8,
            longest_interval_ms: 100,
            real_fps_limit: 0,
            overlay: false,
            debug_flash: false,
            debug_flash_real: false,
            debug_generated_late: false,
            generated_marker: true,
            force_fifo: true,
            immediate_present: false,
            synthetic: false,
            synthetic_red_only: false,
            synthetic_red_last: false,
            synthetic_paint_real: false,
            synthetic_threaded: false,
            present_via_top: false,
            real_delay_micros: 0,
            min_present_gap_micros: 0,
            synthetic_gap_micros: 0,
            acquire_wait_micros: 12000,
        }
    }
}

/// `explicit` (DECKFG_PROFILE) wins; otherwise the profile is named after the running executable,
/// so a process without its own profile file runs with the layer off.
pub fn profile_path(explicit: Option<String>, home: &str, process_name: &str) -> PathBuf {
    if let Some(path) = explicit {
        return PathBuf::from(path);
    }
    let stem = process_name.trim().rsplit_once('.').map_or(process_name.trim(), |(stem, _)| stem).to_lowercase();
    let stem = if stem.is_empty() { "unknown".to_string() } else { stem };
    PathBuf::from(format!("{home}/.config/deck-framegen/profiles/{stem}.toml"))
}

impl Profile {
    pub fn parse(text: &str) -> Result<Profile, String> {
        let mut profile = Profile::default();
        for (number, line) in text.lines().enumerate() {
            let line = line.split('#').next().unwrap_or("").trim();
            if line.is_empty() {
                continue;
            }
            let (key, value) = line
                .split_once('=')
                .ok_or_else(|| format!("line {}: expected key = value", number + 1))?;
            let (key, value) = (key.trim(), value.trim().trim_matches('"'));
            let float = || value.parse::<f32>().map_err(|_| format!("line {}: bad number for {key}", number + 1));
            let integer = || value.parse::<u64>().map_err(|_| format!("line {}: bad integer for {key}", number + 1));
            match key {
                "mode" => {
                    profile.mode = match value {
                        "off" => Mode::Off,
                        "dry" => Mode::Dry,
                        "present" => Mode::Present,
                        _ => return Err(format!("line {}: mode must be off, dry or present", number + 1)),
                    }
                }
                "consistency_low" => profile.consistency_low = float()?,
                "consistency_high" => profile.consistency_high = float()?,
                "hud_threshold" => profile.hud_threshold = float()?,
                "occlusion_low" => profile.occlusion_low = float()?,
                "occlusion_high" => profile.occlusion_high = float()?,
                "shortest_interval_ms" => profile.shortest_interval_ms = integer()?,
                "longest_interval_ms" => profile.longest_interval_ms = integer()?,
                "overlay" => profile.overlay = value == "true",
                "debug_flash" => profile.debug_flash = value == "true",
                "debug_flash_real" => profile.debug_flash_real = value == "true",
                "debug_generated_late" => profile.debug_generated_late = value == "true",
                "generated_marker" => profile.generated_marker = value == "true",
                "force_fifo" => profile.force_fifo = value == "true",
                "immediate_present" => profile.immediate_present = value == "true",
                "synthetic" => profile.synthetic = value == "true",
                "min_present_gap_micros" => profile.min_present_gap_micros = integer()?.min(50_000) as u32,
                "real_delay_micros" => profile.real_delay_micros = integer()?.min(100_000) as u32,
                "present_via_top" => profile.present_via_top = value == "true",
                "synthetic_threaded" => profile.synthetic_threaded = value == "true",
                "synthetic_paint_real" => profile.synthetic_paint_real = value == "true",
                "synthetic_red_last" => profile.synthetic_red_last = value == "true",
                "synthetic_red_only" => profile.synthetic_red_only = value == "true",
                "synthetic_gap_micros" => profile.synthetic_gap_micros = integer()?.min(100_000) as u32,
                "acquire_wait_micros" => profile.acquire_wait_micros = integer()?.min(50_000) as u32,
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
        let mut file = ProfileFile { path, modified: None, current: Profile::default(), error: None };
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
        let modified = std::fs::metadata(&self.path).and_then(|metadata| metadata.modified()).ok();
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
            super::profile_path(explicit.map(String::from), "/home/deck", name).to_string_lossy().into_owned()
        };
        assert_eq!(path(None, "RDR2.exe"), "/home/deck/.config/deck-framegen/profiles/rdr2.toml");
        assert_eq!(path(None, "HogwartsLegacy.exe\n"), "/home/deck/.config/deck-framegen/profiles/hogwartslegacy.toml");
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
    fn parses_real_fps_limit() {
        assert_eq!(Profile::parse("real_fps_limit = 30").unwrap().real_fps_limit, 30);
        assert_eq!(Profile::parse("").unwrap().real_fps_limit, 0);
    }

    #[test]
    fn parses_min_present_gap() {
        assert_eq!(Profile::parse("min_present_gap_micros = 11500").unwrap().min_present_gap_micros, 11500);
        assert_eq!(Profile::parse("").unwrap().min_present_gap_micros, 0);
    }

    #[test]
    fn parses_real_delay() {
        assert_eq!(Profile::parse("real_delay_micros = 16000").unwrap().real_delay_micros, 16000);
        assert_eq!(Profile::parse("").unwrap().real_delay_micros, 0);
    }

    #[test]
    fn present_via_top_is_off_by_default() {
        assert!(!Profile::parse("").unwrap().present_via_top);
        assert!(Profile::parse("present_via_top = true").unwrap().present_via_top);
    }

    #[test]
    fn parses_synthetic_options() {
        let profile = Profile::parse("synthetic_red_only = true\nsynthetic_gap_micros = 8000").unwrap();
        assert!(profile.synthetic_red_only);
        assert_eq!(profile.synthetic_gap_micros, 8000);
    }

    #[test]
    fn synthetic_test_bed_is_off_by_default() {
        assert!(!Profile::parse("").unwrap().synthetic);
        assert!(Profile::parse("synthetic = true").unwrap().synthetic);
    }

    #[test]
    fn immediate_present_is_off_by_default() {
        assert!(!Profile::parse("").unwrap().immediate_present);
        assert!(Profile::parse("immediate_present = true").unwrap().immediate_present);
    }

    #[test]
    fn fifo_is_forced_by_default_and_can_be_switched_off() {
        assert!(Profile::parse("").unwrap().force_fifo);
        assert!(!Profile::parse("force_fifo = false").unwrap().force_fifo);
    }

    #[test]
    fn marker_is_on_by_default_and_can_be_switched_off() {
        assert!(Profile::parse("").unwrap().generated_marker);
        assert!(!Profile::parse("generated_marker = false").unwrap().generated_marker);
    }

    #[test]
    fn parses_debug_switches() {
        let profile = Profile::parse("debug_flash = true\ndebug_flash_real = true\ndebug_generated_late = true").unwrap();
        assert!(profile.debug_flash && profile.debug_flash_real && profile.debug_generated_late);
        let defaults = Profile::parse("").unwrap();
        assert!(!defaults.debug_flash && !defaults.debug_flash_real && !defaults.debug_generated_late);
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
    fn missing_file_means_off() {
        let file = ProfileFile::new(PathBuf::from("/nonexistent/deckfg/profile.toml"));
        assert_eq!(file.current().mode, Mode::Off);
    }

    #[test]
    fn reloads_when_file_changes() {
        let path = std::env::temp_dir().join(format!("deckfg-profile-{}.toml", std::process::id()));
        std::fs::write(&path, "mode = dry\n").unwrap();
        let mut file = ProfileFile::new(path.clone());
        assert_eq!(file.current().mode, Mode::Dry);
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
}
