//! Persistent global UI display preferences.
//!
//! Preferences are loaded from `/sdcard/System/DISPLAY.TXT` at boot. The UI
//! remains usable when the SD card or file is unavailable: Standard is
//! always the safe default. Changes are persisted best-effort by the runtime.

use std::{fs, path::Path};

use anyhow::{bail, Context, Result};

use crate::regional::Locale;

/// SD-backed global UI typography preference file.
pub const DISPLAY_CONFIG_PATH: &str = "/sdcard/System/DISPLAY.TXT";

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum UiFontSize {
    Compact,
    #[default]
    Standard,
    Large,
}

impl UiFontSize {
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Compact => "Compact",
            Self::Standard => "Standard",
            Self::Large => "Large",
        }
    }

    /// Locale-aware sibling of [`Self::label`]. `label` itself is left
    /// untouched so any English-only diagnostics that depend on it stay
    /// stable.
    #[must_use]
    pub const fn label_i18n(self, locale: Locale) -> &'static str {
        match locale {
            Locale::English => self.label(),
            Locale::Italian => match self {
                Self::Compact => "Compatta",
                Self::Standard => "Standard",
                Self::Large => "Grande",
            },
        }
    }

    #[must_use]
    pub const fn marker(self) -> &'static str {
        match self {
            Self::Compact => "compact",
            Self::Standard => "standard",
            Self::Large => "large",
        }
    }

    #[must_use]
    pub const fn next(self) -> Self {
        match self {
            Self::Compact => Self::Standard,
            Self::Standard => Self::Large,
            Self::Large => Self::Compact,
        }
    }

    fn parse(value: &str) -> Result<Self> {
        match value.trim().to_ascii_lowercase().as_str() {
            "compact" => Ok(Self::Compact),
            "standard" => Ok(Self::Standard),
            "large" => Ok(Self::Large),
            other => bail!("unsupported font_size value {other:?}"),
        }
    }
}

/// What the panel shows while the device is in deep sleep.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum SleepScreenMode {
    /// `/sdcard/Wallpapers` images in file-name order, one step per sleep,
    /// wrapping back to the first.
    #[default]
    Sequential,
    /// A random `/sdcard/Wallpapers` image, never the same one twice in a
    /// row.
    Random,
    /// Always the same `/sdcard/Wallpapers` image: the one chosen in
    /// Settings or from the Wi-Fi page, otherwise the last one shown.
    Fixed,
    /// Full-screen cover of the book being read, with a progress tab. Falls
    /// back to [`Self::Sequential`] when there is no book or no usable cover.
    BookCover,
}

impl SleepScreenMode {
    #[must_use]
    pub const fn label_i18n(self, locale: Locale) -> &'static str {
        match locale {
            Locale::English => match self {
                Self::Sequential => "In order",
                Self::Random => "Random",
                Self::Fixed => "Fixed",
                Self::BookCover => "Book cover",
            },
            Locale::Italian => match self {
                Self::Sequential => "In sequenza",
                Self::Random => "Casuale",
                Self::Fixed => "Fissa",
                Self::BookCover => "Copertina",
            },
        }
    }

    #[must_use]
    pub const fn marker(self) -> &'static str {
        match self {
            Self::Sequential => "sequential",
            Self::Random => "random",
            Self::Fixed => "fixed",
            Self::BookCover => "book-cover",
        }
    }

    #[must_use]
    pub const fn next(self) -> Self {
        match self {
            Self::Sequential => Self::Random,
            Self::Random => Self::Fixed,
            Self::Fixed => Self::BookCover,
            Self::BookCover => Self::Sequential,
        }
    }

    /// The mode a [`Self::marker`] names, as the Wi-Fi page sends it.
    #[must_use]
    pub fn from_marker(marker: &str) -> Option<Self> {
        [Self::Sequential, Self::Random, Self::Fixed, Self::BookCover]
            .into_iter()
            .find(|mode| mode.marker() == marker)
    }

    fn parse(value: &str) -> Result<Self> {
        match value.trim().to_ascii_lowercase().as_str() {
            "sequential" => Ok(Self::Sequential),
            "random" => Ok(Self::Random),
            "fixed" => Ok(Self::Fixed),
            "book-cover" | "book_cover" | "cover" => Ok(Self::BookCover),
            other => bail!("unsupported sleep_screen value {other:?}"),
        }
    }
}

/// How long without a key press before the device goes to standby on its
/// own. The Power key sleeps it at any time regardless.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum AutoSleep {
    Minutes5,
    #[default]
    Minutes10,
    Minutes15,
    Minutes30,
    Minutes60,
    Never,
}

impl AutoSleep {
    /// Idle seconds before standby, or `None` for [`Self::Never`].
    #[must_use]
    pub const fn idle_seconds(self) -> Option<u64> {
        match self {
            Self::Minutes5 => Some(5 * 60),
            Self::Minutes10 => Some(10 * 60),
            Self::Minutes15 => Some(15 * 60),
            Self::Minutes30 => Some(30 * 60),
            Self::Minutes60 => Some(60 * 60),
            Self::Never => None,
        }
    }

    #[must_use]
    pub const fn label_i18n(self, locale: Locale) -> &'static str {
        match self {
            Self::Minutes5 => "5 min",
            Self::Minutes10 => "10 min",
            Self::Minutes15 => "15 min",
            Self::Minutes30 => "30 min",
            Self::Minutes60 => "60 min",
            Self::Never => match locale {
                Locale::English => "Never",
                Locale::Italian => "Mai",
            },
        }
    }

    #[must_use]
    pub const fn marker(self) -> &'static str {
        match self {
            Self::Minutes5 => "5",
            Self::Minutes10 => "10",
            Self::Minutes15 => "15",
            Self::Minutes30 => "30",
            Self::Minutes60 => "60",
            Self::Never => "never",
        }
    }

    #[must_use]
    pub const fn next(self) -> Self {
        match self {
            Self::Minutes5 => Self::Minutes10,
            Self::Minutes10 => Self::Minutes15,
            Self::Minutes15 => Self::Minutes30,
            Self::Minutes30 => Self::Minutes60,
            Self::Minutes60 => Self::Never,
            Self::Never => Self::Minutes5,
        }
    }

    fn parse(value: &str) -> Result<Self> {
        match value.trim().to_ascii_lowercase().as_str() {
            "5" => Ok(Self::Minutes5),
            "10" => Ok(Self::Minutes10),
            "15" => Ok(Self::Minutes15),
            "30" => Ok(Self::Minutes30),
            "60" => Ok(Self::Minutes60),
            "never" | "0" => Ok(Self::Never),
            other => bail!("unsupported auto_sleep value {other:?}"),
        }
    }
}

/// How the device sleeps in standby on battery. On external power every mode
/// is a light sleep (see [`crate::standby`]).
///
/// - [`Self::Mixed`]: light sleep for a day, then power off: instant wakes in
///   everyday use, and a device left in a drawer does not run down.
/// - [`Self::PowerOff`]: the PMIC cuts every rail; the Power key turns the
///   board back on (a full boot). Draws almost nothing, but a wake with Back
///   (GPIO0, a strapping pin) held starts the ROM download mode.
/// - [`Self::DeepSleep`]: the ESP32-S3's own deep sleep, PMIC on. Only
///   SELECT wakes it: the Power key reaches the chip on GPIO38, outside the
///   RTC IO range deep sleep can listen to. Also a full boot.
/// - [`Self::LightSleep`]: the chip's light sleep, RAM and PSRAM kept. The
///   Power key wakes it through the PMIC interrupt line (GPIO38) and the
///   firmware carries on where it was: no boot, so Back cannot start the
///   download mode.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum StandbyMode {
    #[default]
    PowerOff,
    Mixed,
    LightSleep,
    DeepSleep,
}

impl StandbyMode {
    #[must_use]
    pub const fn label_i18n(self, locale: Locale) -> &'static str {
        match (self, locale) {
            (Self::PowerOff, Locale::English) => "Power off",
            (Self::PowerOff, Locale::Italian) => "Spegnimento",
            (Self::Mixed, Locale::English) => "Mixed",
            (Self::Mixed, Locale::Italian) => "Mista",
            (Self::DeepSleep, Locale::English) => "Deep sleep",
            (Self::DeepSleep, Locale::Italian) => "Sonno profondo",
            (Self::LightSleep, Locale::English) => "Light sleep",
            (Self::LightSleep, Locale::Italian) => "Sonno leggero",
        }
    }

    #[must_use]
    pub const fn marker(self) -> &'static str {
        match self {
            Self::PowerOff => "power-off",
            Self::Mixed => "mixed",
            Self::DeepSleep => "deep-sleep",
            Self::LightSleep => "light-sleep",
        }
    }

    #[must_use]
    pub const fn next(self) -> Self {
        match self {
            Self::PowerOff => Self::Mixed,
            Self::Mixed => Self::LightSleep,
            Self::LightSleep => Self::DeepSleep,
            Self::DeepSleep => Self::PowerOff,
        }
    }

    pub fn parse(value: &str) -> Result<Self> {
        match value.trim().to_ascii_lowercase().as_str() {
            "power-off" => Ok(Self::PowerOff),
            "mixed" => Ok(Self::Mixed),
            "deep-sleep" => Ok(Self::DeepSleep),
            "light-sleep" => Ok(Self::LightSleep),
            other => bail!("unsupported standby value {other:?}"),
        }
    }
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct DisplayPreferences {
    pub font_size: UiFontSize,
    pub sleep_screen: SleepScreenMode,
    pub auto_sleep: AutoSleep,
    pub standby: StandbyMode,
}

impl DisplayPreferences {
    pub fn cycle_font_size(&mut self) {
        self.font_size = self.font_size.next();
    }

    pub fn cycle_sleep_screen(&mut self) {
        self.sleep_screen = self.sleep_screen.next();
    }

    pub fn cycle_auto_sleep(&mut self) {
        self.auto_sleep = self.auto_sleep.next();
    }

    pub fn cycle_standby(&mut self) {
        self.standby = self.standby.next();
    }

    pub fn load_from_path(path: impl AsRef<Path>) -> Result<Self> {
        let path = path.as_ref();
        let text = fs::read_to_string(path)
            .with_context(|| format!("read display config {}", path.display()))?;
        Self::parse(&text)
    }

    pub fn parse(text: &str) -> Result<Self> {
        let mut preferences = Self::default();
        let mut saw_size = false;
        let mut saw_sleep_screen = false;
        let mut saw_auto_sleep = false;
        let mut saw_standby = false;
        for (line_number, raw_line) in text.lines().enumerate() {
            let line = raw_line.trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            let (key, value) = line
                .split_once('=')
                .ok_or_else(|| anyhow::anyhow!("line {} must contain '='", line_number + 1))?;
            match key.trim() {
                // Written by firmware that offered a second UI font; the UI
                // is Inter only now, so the saved choice is ignored.
                "font_family" => {}
                "font_size" => {
                    if saw_size {
                        bail!("duplicate font_size entry");
                    }
                    preferences.font_size = UiFontSize::parse(value)?;
                    saw_size = true;
                }
                "sleep_screen" => {
                    if saw_sleep_screen {
                        bail!("duplicate sleep_screen entry");
                    }
                    preferences.sleep_screen = SleepScreenMode::parse(value)?;
                    saw_sleep_screen = true;
                }
                "auto_sleep" => {
                    if saw_auto_sleep {
                        bail!("duplicate auto_sleep entry");
                    }
                    preferences.auto_sleep = AutoSleep::parse(value)?;
                    saw_auto_sleep = true;
                }
                "standby" => {
                    if saw_standby {
                        bail!("duplicate standby entry");
                    }
                    preferences.standby = StandbyMode::parse(value)?;
                    saw_standby = true;
                }
                other => bail!("unsupported display config key {other:?}"),
            }
        }
        Ok(preferences)
    }

    pub fn save_to_path(self, path: impl AsRef<Path>) -> Result<()> {
        let path = path.as_ref();
        fs::write(path, self.serialized())
            .with_context(|| format!("write display config {}", path.display()))
    }

    #[must_use]
    pub fn serialized(self) -> String {
        format!(
            "# RustMix Wave display and standby\nfont_size={}\nsleep_screen={}\nauto_sleep={}\nstandby={}\n",
            self.font_size.marker(),
            self.sleep_screen.marker(),
            self.auto_sleep.marker(),
            self.standby.marker()
        )
    }

    #[must_use]
    pub const fn persistence_label(self) -> &'static str {
        "SD FILE"
    }
}

#[cfg(test)]
mod tests {
    use std::{
        fs,
        time::{SystemTime, UNIX_EPOCH},
    };

    use super::{AutoSleep, DisplayPreferences, SleepScreenMode, StandbyMode, UiFontSize};

    #[test]
    fn defaults_to_standard() {
        let preferences = DisplayPreferences::default();
        assert_eq!(preferences.font_size, UiFontSize::Standard);
        assert_eq!(preferences.persistence_label(), "SD FILE");
    }

    #[test]
    fn parses_and_serializes_supported_preferences() {
        // `font_family` comes from firmware with a second UI font.
        let parsed =
            DisplayPreferences::parse("font_family=atkinson-hyperlegible\nfont_size=large\n")
                .unwrap();
        assert_eq!(parsed.font_size, UiFontSize::Large);
        assert!(!parsed.serialized().contains("font_family"));
        assert!(parsed.serialized().contains("font_size=large"));
    }

    #[test]
    fn saves_and_loads_display_file() {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let path = std::env::temp_dir().join(format!("rustmix-display-{nanos}.txt"));
        let preferences = DisplayPreferences {
            font_size: UiFontSize::Compact,
            sleep_screen: SleepScreenMode::BookCover,
            auto_sleep: AutoSleep::Never,
            standby: StandbyMode::LightSleep,
        };
        preferences.save_to_path(&path).unwrap();
        assert_eq!(
            DisplayPreferences::load_from_path(&path).unwrap(),
            preferences
        );
        let _ = fs::remove_file(path);
    }

    #[test]
    fn rejects_unknown_keys_and_values() {
        assert!(DisplayPreferences::parse("font_size=huge\n").is_err());
        assert!(DisplayPreferences::parse("other=value\n").is_err());
        assert!(DisplayPreferences::parse("sleep_screen=slideshow\n").is_err());
    }

    #[test]
    fn sleep_screen_defaults_to_sequential_and_round_trips() {
        assert_eq!(
            DisplayPreferences::parse("font_size=large\n")
                .unwrap()
                .sleep_screen,
            SleepScreenMode::Sequential
        );
        for mode in [
            SleepScreenMode::Sequential,
            SleepScreenMode::Random,
            SleepScreenMode::Fixed,
            SleepScreenMode::BookCover,
        ] {
            let preferences = DisplayPreferences {
                sleep_screen: mode,
                ..DisplayPreferences::default()
            };
            assert_eq!(
                DisplayPreferences::parse(&preferences.serialized()).unwrap(),
                preferences
            );
        }
        assert_eq!(SleepScreenMode::Random.next(), SleepScreenMode::Fixed);
        assert_eq!(
            SleepScreenMode::from_marker("book-cover"),
            Some(SleepScreenMode::BookCover)
        );
        assert_eq!(SleepScreenMode::from_marker("Fixed"), None);
        assert_eq!(SleepScreenMode::Fixed.next(), SleepScreenMode::BookCover);
        assert_eq!(
            SleepScreenMode::BookCover.next(),
            SleepScreenMode::Sequential
        );
    }

    #[test]
    fn auto_sleep_defaults_to_ten_minutes_and_round_trips() {
        // Files written before the setting existed keep the old timeout.
        let parsed = DisplayPreferences::parse("font_size=large\n").unwrap();
        assert_eq!(parsed.auto_sleep, AutoSleep::Minutes10);
        assert_eq!(parsed.auto_sleep.idle_seconds(), Some(600));
        let mut preferences = DisplayPreferences::default();
        for _ in 0..6 {
            preferences.cycle_auto_sleep();
            assert_eq!(
                DisplayPreferences::parse(&preferences.serialized()).unwrap(),
                preferences
            );
        }
        assert_eq!(preferences.auto_sleep, AutoSleep::Minutes10);
        assert_eq!(AutoSleep::Never.idle_seconds(), None);
        assert!(DisplayPreferences::parse("auto_sleep=7\n").is_err());
    }

    #[test]
    fn the_sd_card_example_parses() {
        let example = include_str!("../../examples/sd-card/System/DISPLAY.TXT.example");
        let parsed = DisplayPreferences::parse(example).unwrap();
        assert_eq!(parsed, DisplayPreferences::default());
    }

    #[test]
    fn standby_defaults_to_power_off_and_round_trips() {
        let parsed = DisplayPreferences::parse("font_size=standard\n").unwrap();
        assert_eq!(parsed.standby, StandbyMode::PowerOff);
        let mut preferences = DisplayPreferences::default();
        for expected in [
            StandbyMode::Mixed,
            StandbyMode::LightSleep,
            StandbyMode::DeepSleep,
            StandbyMode::PowerOff,
        ] {
            preferences.cycle_standby();
            assert_eq!(preferences.standby, expected);
            let reparsed = DisplayPreferences::parse(&preferences.serialized()).unwrap();
            assert_eq!(reparsed.standby, expected);
        }
        assert!(DisplayPreferences::parse("standby=hibernate\n").is_err());
    }
}
