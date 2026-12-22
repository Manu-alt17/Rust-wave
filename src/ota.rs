//! GitHub-release-based OTA update check, download and flash.
//!
//! The device compares its own [`crate::build_info::FIRMWARE_VERSION`]
//! against the GitHub release its [`UpdateChannel`] points at on
//! `build_info::OTA_REPO_OWNER`/`OTA_REPO_NAME`: the latest release on the
//! stable channel, the highest version among the recent ones, pre-releases
//! included, on the beta channel. A bootloader comes from the newest release
//! of the channel that carries one, which need not be the newest release. No
//! JSON crate is used: only the fields actually needed, `tag_name`, `draft`,
//! `prerelease`, the first `.bin` asset URL and the bootloader asset, are
//! pulled out of the response with a small quoted-string scanner. ESP-IDF
//! HTTPS wiring and flashing live below `cfg(target_os = "espidf")`.

use std::{cmp::Ordering, fs, io, path::Path};

use crate::bootloader_update::{BootloaderAsset, BOOTLOADER_ASSET_SUFFIX};

/// Upper bound on the buffered `releases/latest` JSON response. A release's
/// markdown description (`body` field) counts toward this even though it is
/// never read, so keep release notes on this repository reasonably short --
/// an oversized `body` can push `tag_name`/`assets` past this cap and make a
/// check fail safely (retried on the next interval) instead of parsing.
pub const MAX_RELEASE_RESPONSE_BYTES: usize = 16 * 1024;
/// Chunk size used both for downloading the update binary and for streaming
/// it straight into the inactive OTA partition -- large enough for decent
/// TLS throughput, small enough to keep worker stack/heap use tiny. Nothing
/// ever buffers a whole firmware image at once.
pub const OTA_DOWNLOAD_CHUNK_BYTES: usize = 4096;
/// Upper bound on the buffered release *list*: [`RELEASE_LIST_LENGTH`]
/// releases. Measured on the OTA repository: 10 releases take about 43 KB,
/// the newest ones (longer notes, three assets) about 5 KB each.
pub const MAX_RELEASE_LIST_BYTES: usize = 160 * 1024;
/// Releases read from GitHub's list, newest first. The beta channel offers
/// the highest version among them, so a stable release published after a
/// beta still reaches beta devices; and both channels look among them for
/// the newest release that carries a bootloader, which is not always the
/// newest release.
pub const RELEASE_LIST_LENGTH: usize = 20;
/// Where the channel chosen on the Software Update screen is kept.
pub const UPDATE_CONFIG_PATH: &str = "/sdcard/System/UPDATE.TXT";
/// The update a check found and nobody installed yet, so its label on the menu
/// survives a restart. Only the version: installing always starts from a
/// fresh check. FAT 8.3 name.
pub const FOUND_UPDATE_PATH: &str = "/sdcard/System/UPDFOUND.TXT";

/// The update kept in `path`, if it was found on `channel` and is still newer
/// than `installed`.
#[must_use]
pub fn load_found_update(
    path: impl AsRef<Path>,
    channel: UpdateChannel,
    installed: &str,
) -> Option<String> {
    let text = fs::read_to_string(path).ok()?;
    let version = text
        .lines()
        .filter_map(|line| line.split_once('='))
        .find_map(|(key, value)| (key.trim() == "version").then(|| value.trim().to_string()))?;
    (!version.is_empty()
        && UpdateChannel::parse(&text) == Some(channel)
        && is_update_available(installed, &version))
    .then_some(version)
}

/// Keep `version`, found on `channel`, for [`load_found_update`], or forget
/// what was kept.
pub fn save_found_update(
    path: impl AsRef<Path>,
    channel: UpdateChannel,
    version: Option<&str>,
) -> io::Result<()> {
    match version {
        Some(version) => fs::write(
            path,
            format!("channel={}\nversion={version}\n", channel.marker()),
        ),
        None => match fs::remove_file(path) {
            Err(error) if error.kind() != io::ErrorKind::NotFound => Err(error),
            _ => Ok(()),
        },
    }
}

/// Which releases the device updates from. Stable follows GitHub's latest
/// release, which is never a pre-release. Beta follows the highest version
/// among the recent releases, pre-releases included: beta builds, from the
/// `beta` branch, are published as GitHub pre-releases with a version such
/// as `1.5.0-beta.1`. Switching back to stable never downgrades: the device
/// waits for a stable release newer than the firmware it runs.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum UpdateChannel {
    #[default]
    Stable,
    Beta,
}

impl UpdateChannel {
    /// The channel a firmware version was published on: a pre-release
    /// (`1.5.0-beta.1`) came from the beta channel. Used until a choice has
    /// been saved.
    #[must_use]
    pub fn of_version(version: &str) -> Self {
        match parse_version(version) {
            Some(version) if !version.pre.is_empty() => Self::Beta,
            _ => Self::Stable,
        }
    }

    #[must_use]
    pub const fn marker(self) -> &'static str {
        match self {
            Self::Stable => "stable",
            Self::Beta => "beta",
        }
    }

    #[must_use]
    pub const fn toggled(self) -> Self {
        match self {
            Self::Stable => Self::Beta,
            Self::Beta => Self::Stable,
        }
    }

    /// GitHub API path, below the repository, of the releases this channel
    /// reads.
    #[must_use]
    pub fn releases_api_path(self) -> String {
        match self {
            Self::Stable => "releases/latest".into(),
            Self::Beta => release_list_api_path(),
        }
    }

    /// The release list to look through for a bootloader when the release
    /// offered carries none: only the stable channel needs a second request,
    /// the beta channel already read the list.
    #[must_use]
    pub fn bootloader_search_api_path(self) -> Option<String> {
        match self {
            Self::Stable => Some(release_list_api_path()),
            Self::Beta => None,
        }
    }

    /// The newest release carrying a bootloader in a release list, among
    /// the releases this channel follows: a stable device never takes the
    /// bootloader of a beta.
    #[must_use]
    pub fn newest_bootloader(self, list_json: &str) -> Option<ReleaseBootloader> {
        newest_bootloader(&parse_release_list(list_json), self)
    }

    /// Largest response the request for this channel may return.
    #[must_use]
    pub const fn response_limit_bytes(self) -> usize {
        match self {
            Self::Stable => MAX_RELEASE_RESPONSE_BYTES,
            Self::Beta => MAX_RELEASE_LIST_BYTES,
        }
    }

    /// The release this channel offers, from the response to
    /// [`Self::releases_api_path`].
    pub fn parse_response(self, json: &str) -> Result<ReleaseInfo, ReleaseCheckError> {
        match self {
            Self::Stable => parse_release_response(json),
            Self::Beta => {
                let releases = parse_release_list(json);
                let mut release = newest_release(&releases).ok_or_else(|| {
                    ReleaseCheckError::InvalidResponse(
                        "no published release has a .bin asset".into(),
                    )
                })?;
                release.bootloader = newest_bootloader(&releases, self);
                Ok(release)
            }
        }
    }

    /// The `channel=` value of an `UPDATE.TXT`.
    #[must_use]
    pub fn parse(text: &str) -> Option<Self> {
        text.lines()
            .filter_map(|line| line.split_once('='))
            .filter(|(key, _)| key.trim() == "channel")
            .find_map(
                |(_, value)| match value.trim().to_ascii_lowercase().as_str() {
                    "stable" => Some(Self::Stable),
                    "beta" => Some(Self::Beta),
                    _ => None,
                },
            )
    }

    #[must_use]
    pub fn serialized(self) -> String {
        format!(
            "# RustMix Wave update channel: stable or beta\nchannel={}\n",
            self.marker()
        )
    }

    /// The saved channel, or the one `running_version` was published on
    /// when nothing readable is saved (first boot, no card).
    #[must_use]
    pub fn load_from_path(path: impl AsRef<Path>, running_version: &str) -> Self {
        fs::read_to_string(path)
            .ok()
            .and_then(|text| Self::parse(&text))
            .unwrap_or_else(|| Self::of_version(running_version))
    }

    pub fn save_to_path(self, path: impl AsRef<Path>) -> io::Result<()> {
        fs::write(path, self.serialized())
    }
}

/// GitHub API path of the release list, newest first.
fn release_list_api_path() -> String {
    format!("releases?per_page={RELEASE_LIST_LENGTH}")
}

/// One parsed GitHub "latest release" response.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ReleaseInfo {
    pub tag_name: String,
    pub download_url: String,
    /// The newest bootloader published for the channel, if any (see
    /// [`crate::bootloader_update`]).
    pub bootloader: Option<ReleaseBootloader>,
}

/// A bootloader and the release it is attached to. Not necessarily the
/// release whose firmware is offered: releases often come without one, and
/// the newest release that carries one is the one that counts.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ReleaseBootloader {
    pub tag_name: String,
    pub asset: BootloaderAsset,
}

/// Release-check failure classified for logging.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum ReleaseCheckError {
    Transport(String),
    HttpStatus(u16),
    InvalidResponse(String),
}

impl core::fmt::Display for ReleaseCheckError {
    fn fmt(&self, formatter: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Self::Transport(message) => write!(formatter, "{message}"),
            Self::HttpStatus(status) => {
                write!(formatter, "GitHub API returned HTTP status {status}")
            }
            Self::InvalidResponse(message) => write!(formatter, "{message}"),
        }
    }
}

impl std::error::Error for ReleaseCheckError {}

/// How far the download of a firmware update has got, for the Update
/// screen.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct InstallProgress {
    pub received_bytes: usize,
    /// Size of the whole image, when the server said it.
    pub total_bytes: Option<usize>,
}

impl InstallProgress {
    /// Bytes between two redraws while the size of the image is unknown.
    const UNSIZED_STEP_BYTES: usize = 256 * 1024;
    /// Redraws over a download of known size: one every 10%. Each one
    /// costs an e-paper refresh during which nothing is downloaded.
    const SIZED_STEPS: usize = 10;

    /// `total_bytes` is kept only when it can be true: a size smaller than
    /// what already arrived is dropped.
    #[must_use]
    pub fn new(received_bytes: usize, total_bytes: Option<usize>) -> Self {
        Self {
            received_bytes,
            total_bytes: total_bytes.filter(|total| *total > 0 && *total >= received_bytes),
        }
    }

    #[must_use]
    pub fn percent(self) -> Option<u8> {
        let total = self.total_bytes?;
        Some((self.received_bytes.min(total) as u64 * 100 / total as u64) as u8)
    }

    /// Grows by one each time the screen is worth redrawing.
    #[must_use]
    pub fn step(self) -> usize {
        match self.total_bytes {
            Some(total) => {
                (self.received_bytes.min(total) as u64 * Self::SIZED_STEPS as u64 / total as u64)
                    as usize
            }
            None => self.received_bytes / Self::UNSIZED_STEP_BYTES,
        }
    }

    /// `1,2 MB`, with the decimal mark of the user's language.
    #[must_use]
    pub fn megabytes_label(bytes: usize, decimal_mark: char) -> String {
        let tenths = (bytes as u64 * 10 + 524_288) / 1_048_576;
        format!("{}{decimal_mark}{} MB", tenths / 10, tenths % 10)
    }
}

/// Product-facing OTA lifecycle, driven by the Settings > Software Update
/// screen and by the main loop's periodic background check.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub enum OtaCheckState {
    #[default]
    Idle,
    Checking,
    UpToDate,
    UpdateAvailable {
        version: String,
        download_url: String,
    },
    CheckFailed(String),
    Installing,
    InstallFailed(String),
    /// The firmware is up to date, and the release carries a bootloader
    /// that differs from the one in flash.
    BootloaderAvailable {
        release: String,
        /// The installed bootloader's own description, when it has one.
        installed: Option<String>,
        asset: BootloaderAsset,
    },
    /// Downloading and checking it.
    PreparingBootloader,
    /// Downloaded and checked, held in memory by the runtime owner: SELECT
    /// writes it.
    BootloaderReady {
        release: String,
        new: Option<String>,
    },
    InstallingBootloader,
    /// Written and read back; the device restarts into it.
    BootloaderInstalled,
    /// Not written: the old bootloader is intact.
    BootloaderFailed(String),
    /// The copy did not read back intact: the device may not start again,
    /// so it must stay on. SELECT writes the checked image once more.
    BootloaderDamaged(String),
}

impl OtaCheckState {
    #[must_use]
    pub const fn label(&self) -> &'static str {
        match self {
            Self::Idle => "IDLE",
            Self::Checking => "CHECKING",
            Self::UpToDate => "UP TO DATE",
            Self::UpdateAvailable { .. } => "UPDATE AVAILABLE",
            Self::CheckFailed(_) => "CHECK FAILED",
            Self::Installing => "INSTALLING",
            Self::InstallFailed(_) => "INSTALL FAILED",
            Self::BootloaderAvailable { .. } => "BOOTLOADER AVAILABLE",
            Self::PreparingBootloader => "PREPARING BOOTLOADER",
            Self::BootloaderReady { .. } => "BOOTLOADER READY",
            Self::InstallingBootloader => "INSTALLING BOOTLOADER",
            Self::BootloaderInstalled => "BOOTLOADER INSTALLED",
            Self::BootloaderFailed(_) => "BOOTLOADER FAILED",
            Self::BootloaderDamaged(_) => "BOOTLOADER DAMAGED",
        }
    }

    #[must_use]
    pub const fn is_update_available(&self) -> bool {
        matches!(self, Self::UpdateAvailable { .. })
    }

    /// Whether a check (manual or periodic) may currently be started.
    #[must_use]
    pub const fn can_check(&self) -> bool {
        !matches!(
            self,
            Self::Checking
                | Self::Installing
                | Self::PreparingBootloader
                | Self::InstallingBootloader
                | Self::BootloaderInstalled
        )
    }
}

/// One-shot UI action, drained by the main loop from `AppState`.
///
/// `InstallNow` carries its own `version`/`download_url` rather than making
/// the runtime owner re-read them from `AppState::ota` at drain time: the
/// button handler that queues this request also immediately flips `ota` to
/// `Installing` (for instant screen feedback), which would otherwise erase
/// the very data the install needs before the main loop ever gets to it.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum OtaUiRequest {
    CheckNow,
    InstallNow {
        version: String,
        download_url: String,
    },
    /// Download and check a release's bootloader, writing nothing yet.
    PrepareBootloader {
        release: String,
        asset: BootloaderAsset,
    },
    /// Write the bootloader the last `PrepareBootloader` checked.
    InstallBootloader,
}

/// Compare the running firmware version against a release tag, with
/// SemVer precedence when both sides parse: a leading `v`/`V` is ignored,
/// and a pre-release such as `1.5.0-beta.2` comes after `1.5.0-beta.1` and
/// before `1.5.0`. Otherwise falls back to a plain string inequality check,
/// which is good enough to flag "something changed" without pretending to
/// understand every possible tag format.
#[must_use]
pub fn is_update_available(current: &str, remote_tag: &str) -> bool {
    match (parse_version(current), parse_version(remote_tag)) {
        (Some(current), Some(remote)) => remote > current,
        _ => {
            let remote = remote_tag.trim_start_matches(['v', 'V']);
            !remote.is_empty() && remote != current
        }
    }
}

/// A release version: `major.minor.patch` and the dot-separated
/// pre-release identifiers after a `-` (`1.5.0-beta.2` has `beta`, `2`).
#[derive(Clone, Debug, Eq, PartialEq)]
struct Version {
    core: (u32, u32, u32),
    pre: Vec<String>,
}

impl Ord for Version {
    /// SemVer precedence: a pre-release comes before its release, and
    /// pre-release identifiers compare as numbers when both are numbers
    /// (`beta.2` before `beta.10`).
    fn cmp(&self, other: &Self) -> Ordering {
        self.core
            .cmp(&other.core)
            .then_with(|| match (self.pre.is_empty(), other.pre.is_empty()) {
                (true, true) => Ordering::Equal,
                (true, false) => Ordering::Greater,
                (false, true) => Ordering::Less,
                (false, false) => compare_pre_release(&self.pre, &other.pre),
            })
    }
}

impl PartialOrd for Version {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

fn compare_pre_release(left: &[String], right: &[String]) -> Ordering {
    for (left_id, right_id) in left.iter().zip(right) {
        let order = match (left_id.parse::<u64>(), right_id.parse::<u64>()) {
            (Ok(left_number), Ok(right_number)) => left_number.cmp(&right_number),
            (Ok(_), Err(_)) => Ordering::Less,
            (Err(_), Ok(_)) => Ordering::Greater,
            (Err(_), Err(_)) => left_id.cmp(right_id),
        };
        if order != Ordering::Equal {
            return order;
        }
    }
    left.len().cmp(&right.len())
}

/// Best-effort `major.minor.patch[-pre.release][+build]` parse: a missing
/// minor or patch reads as 0, build metadata is ignored, and a suffix glued
/// to the patch number (`1.2.4rc1`) counts as a pre-release.
fn parse_version(input: &str) -> Option<Version> {
    let input = input.trim().trim_start_matches(['v', 'V']);
    let input = input.split('+').next().unwrap_or_default();
    let (core, pre) = input.split_once('-').unwrap_or((input, ""));
    let mut parts = core.splitn(3, '.');
    let major = parts.next()?.parse().ok()?;
    let minor = parts.next().unwrap_or("0").parse().ok()?;
    let patch_field = parts.next().unwrap_or("0");
    let digits = patch_field.bytes().take_while(u8::is_ascii_digit).count();
    let patch = if digits == 0 {
        0
    } else {
        patch_field[..digits].parse().ok()?
    };
    let mut pre_release = Vec::new();
    if digits < patch_field.len() {
        pre_release.push(patch_field[digits..].to_string());
    }
    pre_release.extend(
        pre.split('.')
            .filter(|identifier| !identifier.is_empty())
            .map(str::to_string),
    );
    Some(Version {
        core: (major, minor, patch),
        pre: pre_release,
    })
}

/// Find `"key":"value"` in a JSON document and return `value`, decoding the
/// handful of escapes GitHub's API actually emits. Not a general JSON
/// parser: it trusts the document is well-formed and only looks for one
/// specific string-valued key.
fn extract_string_field(json: &str, key: &str) -> Option<String> {
    let pattern = format!("\"{key}\"");
    let key_pos = json.find(&pattern)?;
    let after_key = &json[key_pos + pattern.len()..];
    let colon_pos = after_key.find(':')?;
    let after_colon = after_key[colon_pos + 1..].trim_start();
    let after_quote = after_colon.strip_prefix('"')?;
    extract_until_unescaped_quote(after_quote)
}

/// Return the first `assets[].browser_download_url` whose value ends in
/// `.bin`, scanning past any earlier assets (checksums, source archives).
fn extract_first_bin_asset_url(json: &str) -> Option<String> {
    const KEY: &str = "\"browser_download_url\"";
    let mut search_from = 0;
    while let Some(relative) = json[search_from..].find(KEY) {
        let key_pos = search_from + relative;
        let after_key = &json[key_pos + KEY.len()..];
        let Some(colon_pos) = after_key.find(':') else {
            break;
        };
        let after_colon = after_key[colon_pos + 1..].trim_start();
        let Some(after_quote) = after_colon.strip_prefix('"') else {
            break;
        };
        let Some(value) = extract_until_unescaped_quote(after_quote) else {
            break;
        };
        if value.to_ascii_lowercase().ends_with(".bin") {
            return Some(value);
        }
        search_from = key_pos + KEY.len();
    }
    None
}

fn extract_until_unescaped_quote(input: &str) -> Option<String> {
    let mut result = String::new();
    let mut chars = input.chars();
    while let Some(character) = chars.next() {
        match character {
            '"' => return Some(result),
            '\\' => match chars.next()? {
                'n' => result.push('\n'),
                't' => result.push('\t'),
                other => result.push(other),
            },
            other => result.push(other),
        }
    }
    None
}

/// Parse a full GitHub "get latest release" response body into the two
/// fields the update flow needs.
fn parse_release_response(json: &str) -> Result<ReleaseInfo, ReleaseCheckError> {
    let tag_name = extract_string_field(json, "tag_name")
        .ok_or_else(|| ReleaseCheckError::InvalidResponse("response has no tag_name".into()))?;
    let download_url = extract_first_bin_asset_url(json)
        .ok_or_else(|| ReleaseCheckError::InvalidResponse("release has no .bin asset".into()))?;
    let bootloader = extract_bootloader_asset(json).map(|asset| ReleaseBootloader {
        tag_name: tag_name.clone(),
        asset,
    });
    Ok(ReleaseInfo {
        tag_name,
        download_url,
        bootloader,
    })
}

/// `"key": 123` in a JSON document, the first such key.
fn extract_number_field(json: &str, key: &str) -> Option<usize> {
    let pattern = format!("\"{key}\"");
    let after_key = &json[json.find(&pattern)? + pattern.len()..];
    let after_colon = after_key[after_key.find(':')? + 1..].trim_start();
    let digits = after_colon
        .find(|character: char| !character.is_ascii_digit())
        .unwrap_or(after_colon.len());
    after_colon[..digits].parse().ok()
}

/// The objects in the array under `key` (`"assets": [{..}, {..}]`), as
/// slices; brackets and braces inside strings do not count.
fn array_objects<'a>(json: &'a str, key: &str) -> Vec<&'a str> {
    let pattern = format!("\"{key}\"");
    let Some(key_pos) = json.find(&pattern) else {
        return Vec::new();
    };
    let after_key = &json[key_pos + pattern.len()..];
    let Some(open) = after_key.find('[') else {
        return Vec::new();
    };
    let array = &after_key[open..];
    let mut objects = Vec::new();
    let (mut depth, mut start) = (0_usize, 0_usize);
    let (mut in_string, mut escaped) = (false, false);
    for (index, byte) in array.bytes().enumerate() {
        if in_string {
            if escaped {
                escaped = false;
            } else if byte == b'\\' {
                escaped = true;
            } else if byte == b'"' {
                in_string = false;
            }
            continue;
        }
        match byte {
            b'"' => in_string = true,
            b'[' | b'{' => {
                if depth == 1 && byte == b'{' {
                    start = index;
                }
                depth += 1;
            }
            b']' | b'}' if depth > 0 => {
                depth -= 1;
                if depth == 0 {
                    break;
                }
                if depth == 1 && byte == b'}' {
                    objects.push(&array[start..=index]);
                }
            }
            _ => {}
        }
    }
    objects
}

/// The release's bootloader asset (`*-bootloader.img`), only when GitHub
/// published its SHA-256: without one it is never offered.
fn extract_bootloader_asset(release: &str) -> Option<BootloaderAsset> {
    array_objects(release, "assets")
        .into_iter()
        .find_map(|asset| {
            let name = extract_string_field(asset, "name")?;
            if !name.ends_with(BOOTLOADER_ASSET_SUFFIX) {
                return None;
            }
            let digest = extract_string_field(asset, "digest")?;
            Some(BootloaderAsset {
                download_url: extract_string_field(asset, "browser_download_url")?,
                sha256: crate::sha256::from_hex(digest.strip_prefix("sha256:")?)?,
                size: extract_number_field(asset, "size")?,
            })
        })
}

/// `"key": true|false` in a JSON document, the first such key.
fn extract_bool_field(json: &str, key: &str) -> Option<bool> {
    let pattern = format!("\"{key}\"");
    let after_key = &json[json.find(&pattern)? + pattern.len()..];
    let after_colon = after_key[after_key.find(':')? + 1..].trim_start();
    if after_colon.starts_with("true") {
        Some(true)
    } else if after_colon.starts_with("false") {
        Some(false)
    } else {
        None
    }
}

/// The objects of a top-level JSON array (`[{..}, {..}]`), as slices:
/// braces inside strings do not count.
fn top_level_objects(json: &str) -> Vec<&str> {
    let mut objects = Vec::new();
    let (mut depth, mut start) = (0_usize, 0_usize);
    let (mut in_string, mut escaped) = (false, false);
    for (index, byte) in json.bytes().enumerate() {
        if in_string {
            if escaped {
                escaped = false;
            } else if byte == b'\\' {
                escaped = true;
            } else if byte == b'"' {
                in_string = false;
            }
            continue;
        }
        match byte {
            b'"' => in_string = true,
            b'{' => {
                if depth == 0 {
                    start = index;
                }
                depth += 1;
            }
            b'}' if depth > 0 => {
                depth -= 1;
                if depth == 0 {
                    objects.push(&json[start..=index]);
                }
            }
            _ => {}
        }
    }
    objects
}

/// One release in GitHub's release list, as far as the update flow cares.
struct ReleaseEntry {
    tag_name: String,
    draft: bool,
    prerelease: bool,
    download_url: Option<String>,
    bootloader: Option<BootloaderAsset>,
}

/// Parse a GitHub "list releases" response: a JSON array of releases, each
/// read on its own, so the order of their fields does not matter.
fn parse_release_list(json: &str) -> Vec<ReleaseEntry> {
    top_level_objects(json)
        .into_iter()
        .filter_map(|release| {
            Some(ReleaseEntry {
                tag_name: extract_string_field(release, "tag_name")?,
                draft: extract_bool_field(release, "draft").unwrap_or(false),
                prerelease: extract_bool_field(release, "prerelease").unwrap_or(false),
                download_url: extract_first_bin_asset_url(release),
                bootloader: extract_bootloader_asset(release),
            })
        })
        .collect()
}

/// The highest version among the published releases in which `pick` finds
/// something, with what it found. Between equal versions, or tags that do
/// not parse, the first listed wins: GitHub lists the newest first.
fn newest_with<T>(
    releases: &[ReleaseEntry],
    pick: impl Fn(&ReleaseEntry) -> Option<T>,
) -> Option<(&ReleaseEntry, T)> {
    let mut newest: Option<(Option<Version>, &ReleaseEntry, T)> = None;
    for release in releases.iter().filter(|release| !release.draft) {
        let Some(found) = pick(release) else {
            continue;
        };
        let version = parse_version(&release.tag_name);
        if newest.as_ref().map_or(true, |(best, _, _)| version > *best) {
            newest = Some((version, release, found));
        }
    }
    newest.map(|(_, release, found)| (release, found))
}

/// The highest version among the published releases with a `.bin` asset,
/// without a bootloader yet: see [`newest_bootloader`].
fn newest_release(releases: &[ReleaseEntry]) -> Option<ReleaseInfo> {
    newest_with(releases, |release| release.download_url.clone()).map(|(release, download_url)| {
        ReleaseInfo {
            tag_name: release.tag_name.clone(),
            download_url,
            bootloader: None,
        }
    })
}

/// The newest release carrying a bootloader, among those `channel`
/// follows. Releases often come without one, so the newest release is not
/// the one to ask: a device that never installed the bootloader of an
/// older release would not be offered it again.
fn newest_bootloader(
    releases: &[ReleaseEntry],
    channel: UpdateChannel,
) -> Option<ReleaseBootloader> {
    newest_with(releases, |release| {
        if channel == UpdateChannel::Stable && release.prerelease {
            return None;
        }
        release.bootloader.clone()
    })
    .map(|(release, asset)| ReleaseBootloader {
        tag_name: release.tag_name.clone(),
        asset,
    })
}

#[cfg(target_os = "espidf")]
pub mod espidf {
    use std::{sync::mpsc::Receiver, time::Duration};

    use embedded_svc::{
        http::{client::Client as HttpClient, Method},
        utils::io,
    };
    use esp_idf_svc::{
        http::client::{Configuration as HttpConfiguration, EspHttpConnection},
        ota::EspOta,
        sys,
    };
    use log::{info, warn};

    use crate::{
        bootloader_update::{self, BootloaderAsset},
        build_info::{FIRMWARE_VERSION, OTA_REPO_NAME, OTA_REPO_OWNER},
        ota::{
            is_update_available, InstallProgress, OtaCheckState, ReleaseCheckError, ReleaseInfo,
            UpdateChannel, MAX_RELEASE_LIST_BYTES, OTA_DOWNLOAD_CHUNK_BYTES,
        },
        runtime_worker::{poll_named_worker, spawn_named_worker_in_psram, NamedWorkerError},
    };

    /// Stack budget for the short-lived version-check worker, dominated by
    /// the TLS handshake.
    pub const OTA_CHECK_WORKER_STACK_BYTES: usize = 64 * 1024;
    const GITHUB_HTTP_TIMEOUT_SECONDS: u64 = 15;
    /// Generous: the firmware binary is a few MB over Wi-Fi, not a small
    /// JSON payload.
    const OTA_INSTALL_HTTP_TIMEOUT_SECONDS: u64 = 60;
    const OTA_USER_AGENT: &str = "rustmix-wave-ota";

    /// Starts a GitHub release check on a short-lived PSRAM-backed worker and
    /// returns immediately with a [`Receiver`] instead of waiting for the
    /// result. Poll it with [`poll_latest_release_check`] from the main
    /// hardware loop so that loop keeps draining input and redrawing while
    /// the request (DNS + TLS handshake + HTTP GET) is in flight -- a
    /// synchronous wait here was observed to freeze button handling for a
    /// couple of seconds every time Wi-Fi finished connecting, since the
    /// automatic background check fires as soon as the main loop sees Wi-Fi
    /// go connected.
    ///
    /// PSRAM-backed, not the plain internal-stack spawn: on this hardware,
    /// being Wi-Fi-connected alone has been observed to fragment internal
    /// SRAM below one 64 KB worker stack's size (confirmed in the field:
    /// this 64 KB spawn failed with ENOMEM against a ~31 KB largest free
    /// block while connected), so this check could never succeed on
    /// internal RAM. Safe here specifically because `fetch_release` only
    /// does an HTTPS GET and a JSON scan -- it never touches flash/NVS/the
    /// OTA partition, unlike `install_update` below, which must keep the
    /// plain internal-RAM stack.
    pub fn spawn_latest_release_check(
        channel: UpdateChannel,
    ) -> Result<Receiver<Result<ReleaseInfo, ReleaseCheckError>>, NamedWorkerError<ReleaseCheckError>>
    {
        info!(
            "rustmix-wave=ota-check status=starting channel={}",
            channel.marker()
        );
        spawn_named_worker_in_psram("ota-check", OTA_CHECK_WORKER_STACK_BYTES, move || {
            fetch_release(channel)
        })
        .map_err(NamedWorkerError::Start)
    }

    /// Non-blocking poll for a check started with
    /// [`spawn_latest_release_check`]. Returns `None` while the request is
    /// still in flight -- call again on a later main-loop iteration. Never
    /// panics: every failure path resolves to `CheckFailed` instead.
    pub fn poll_latest_release_check(
        receiver: &Receiver<Result<ReleaseInfo, ReleaseCheckError>>,
    ) -> Option<OtaCheckState> {
        let result = poll_named_worker("ota-check", receiver)?;
        Some(match result {
            Ok(release) => {
                if is_update_available(FIRMWARE_VERSION, &release.tag_name) {
                    info!(
                        "rustmix-wave=ota-check status=update-available current={FIRMWARE_VERSION} latest={}",
                        release.tag_name
                    );
                    OtaCheckState::UpdateAvailable {
                        version: release.tag_name,
                        download_url: release.download_url,
                    }
                } else if let Some(bootloader) = release.bootloader {
                    bootloader_state(bootloader.tag_name, bootloader.asset)
                } else {
                    info!(
                        "rustmix-wave=ota-check status=up-to-date current={FIRMWARE_VERSION} latest={}",
                        release.tag_name
                    );
                    OtaCheckState::UpToDate
                }
            }
            Err(NamedWorkerError::Operation(error)) => {
                warn!("rustmix-wave=ota-check status=failed error={error}");
                OtaCheckState::CheckFailed(error.to_string())
            }
            Err(error) => {
                let message = format!("update-check worker {error}");
                warn!("rustmix-wave=ota-check status=boundary-failed error={message}");
                OtaCheckState::CheckFailed(message)
            }
        })
    }

    /// Up to date, with a bootloader published for the channel (in
    /// `release`, the newest release carrying one): offered when the one in
    /// flash differs from it. Reading flash takes a few milliseconds, on the
    /// main task like the rest of the poll.
    fn bootloader_state(release: String, asset: BootloaderAsset) -> OtaCheckState {
        match bootloader_update::espidf::read_installed() {
            Ok(region) if bootloader_update::is_installed(&region, &asset) => {
                info!(
                    "rustmix-wave=ota-check status=up-to-date bootloader=current bootloader-release={release}"
                );
                OtaCheckState::UpToDate
            }
            Ok(region) => {
                let installed =
                    bootloader_update::describe(&region).map(|description| description.label());
                info!(
                    "rustmix-wave=ota-check status=bootloader-available bootloader-release={release} installed={}",
                    installed.as_deref().unwrap_or("unknown")
                );
                OtaCheckState::BootloaderAvailable {
                    release,
                    installed,
                    asset,
                }
            }
            Err(error) => {
                warn!("rustmix-wave=ota-check status=bootloader-unreadable error={error}");
                OtaCheckState::UpToDate
            }
        }
    }

    fn fetch_release(channel: UpdateChannel) -> Result<ReleaseInfo, ReleaseCheckError> {
        let response = github_get(&channel.releases_api_path(), channel.response_limit_bytes())?;
        let mut release = channel.parse_response(&response)?;
        drop(response);
        // A bootloader is offered only once the firmware is up to date.
        let up_to_date = !is_update_available(FIRMWARE_VERSION, &release.tag_name);
        if release.bootloader.is_none() && up_to_date {
            if let Some(path) = channel.bootloader_search_api_path() {
                // The firmware check stands even when this search fails.
                match github_get(&path, MAX_RELEASE_LIST_BYTES) {
                    Ok(list) => release.bootloader = channel.newest_bootloader(&list),
                    Err(error) => warn!(
                        "rustmix-wave=ota-check status=bootloader-search-failed error={error}"
                    ),
                }
            }
        }
        Ok(release)
    }

    /// One GitHub API GET below the OTA repository, on a connection of its
    /// own, refused when it reaches `limit` bytes.
    fn github_get(path: &str, limit: usize) -> Result<String, ReleaseCheckError> {
        let http_config = HttpConfiguration {
            crt_bundle_attach: Some(sys::esp_crt_bundle_attach),
            timeout: Some(Duration::from_secs(GITHUB_HTTP_TIMEOUT_SECONDS)),
            ..Default::default()
        };
        let connection = EspHttpConnection::new(&http_config).map_err(|error| {
            ReleaseCheckError::Transport(format!("HTTP connection init failed: {error}"))
        })?;
        let mut client = HttpClient::wrap(connection);
        let url = format!("https://api.github.com/repos/{OTA_REPO_OWNER}/{OTA_REPO_NAME}/{path}");
        let headers = [
            ("accept", "application/vnd.github+json"),
            ("user-agent", OTA_USER_AGENT),
        ];
        let request = client
            .request(Method::Get, &url, &headers)
            .map_err(|error| {
                ReleaseCheckError::Transport(format!("request setup failed: {error}"))
            })?;
        let mut response = request
            .submit()
            .map_err(|error| ReleaseCheckError::Transport(format!("request failed: {error}")))?;
        let status = response.status();
        if status != 200 {
            return Err(ReleaseCheckError::HttpStatus(status));
        }
        let mut body = vec![0_u8; limit];
        let bytes_read = io::try_read_full(&mut response, &mut body).map_err(|error| {
            ReleaseCheckError::Transport(format!("response read failed: {}", error.0))
        })?;
        if bytes_read == body.len() {
            return Err(ReleaseCheckError::InvalidResponse(format!(
                "GitHub release response reached the {limit}-byte limit"
            )));
        }
        body.truncate(bytes_read);
        String::from_utf8(body).map_err(|error| {
            ReleaseCheckError::InvalidResponse(format!("response is not UTF-8: {error}"))
        })
    }

    /// Download one firmware binary and stream it straight into the
    /// inactive OTA slot. Never buffers the whole
    /// image: each chunk read from the HTTPS response is written directly
    /// to flash. Returns a display-ready error string on failure; the
    /// caller is responsible for staying on the previous slot, which is
    /// exactly what happens automatically since `EspOtaUpdate::complete()`
    /// (and therefore `esp_ota_set_boot_partition`) is only ever called
    /// after every byte has been written and accepted.
    ///
    /// Runs directly on the main task's own stack instead of spawning a
    /// short-lived worker thread, unlike every other operation in this
    /// module: this one writes flash, so (per `run_named_worker_in_psram`'s
    /// own doc comment) its stack cannot live in PSRAM, and by the time an
    /// install is actually requested, Wi-Fi, reader background warm-up and
    /// the OTA check's own TLS handshake have already fragmented internal
    /// SRAM below the 64 KiB a fresh worker thread's stack needs --
    /// confirmed in the field, spawning one here reliably failed with
    /// ENOMEM. `CONFIG_ESP_MAIN_TASK_STACK_SIZE` in `sdkconfig.defaults` is
    /// sized to already include this operation's budget, reserved once at
    /// boot before anything else can fragment it, instead of trying to
    /// find a fresh contiguous block for it under pressure later.
    ///
    /// `on_progress` is called as the download advances, with what arrived
    /// so far; it may take its time (it redraws the e-paper screen), the
    /// connection simply waits.
    pub fn install_update_on_main_task(
        download_url: String,
        on_progress: &mut dyn FnMut(InstallProgress),
    ) -> Result<(), String> {
        install_update(&download_url, on_progress)
    }

    fn install_update(
        download_url: &str,
        on_progress: &mut dyn FnMut(InstallProgress),
    ) -> Result<(), String> {
        let http_config = HttpConfiguration {
            crt_bundle_attach: Some(sys::esp_crt_bundle_attach),
            timeout: Some(Duration::from_secs(OTA_INSTALL_HTTP_TIMEOUT_SECONDS)),
            // GitHub's `browser_download_url` redirects to a signed
            // Azure Blob Storage URL carrying a SAS-token query string
            // (observed ~1KB long: sp=/sv=/sr=/se=/sig=/jwt=... params).
            // esp_http_client's default 512-byte header/request buffer is
            // nowhere near enough for that once the redirect is followed,
            // and fails with "HTTP_CLIENT: Out of buffer" (ESP_FAIL) before
            // a single byte of the actual firmware image is read.
            buffer_size: Some(4096),
            buffer_size_tx: Some(4096),
            ..Default::default()
        };
        let connection = EspHttpConnection::new(&http_config)
            .map_err(|error| format!("HTTP connection init failed: {error}"))?;
        let _fast = FastDownload::start();
        let started = std::time::Instant::now();
        let mut client = HttpClient::wrap(connection);
        let headers = [("user-agent", OTA_USER_AGENT)];
        let request = client
            .request(Method::Get, download_url, &headers)
            .map_err(|error| format!("download request setup failed: {error}"))?;
        let mut response = request
            .submit()
            .map_err(|error| format!("download request failed: {error}"))?;
        let status = response.status();
        if status != 200 {
            return Err(format!("download HTTP status {status}"));
        }
        let total_bytes = response
            .header("Content-Length")
            .and_then(|value| value.trim().parse::<usize>().ok());
        info!("rustmix-wave=ota-install status=downloading total-bytes={total_bytes:?}");

        let mut ota = EspOta::new().map_err(|error| format!("OTA handle unavailable: {error}"))?;
        // Dropping `update` on any early return below aborts the write via
        // `EspOtaUpdate`'s own `Drop` (calls `esp_ota_abort`), so the
        // previous slot is never at risk from a failed download.
        let mut update = ota
            .initiate_update()
            .map_err(|error| format!("failed to open update slot: {error}"))?;

        let mut chunk = [0_u8; OTA_DOWNLOAD_CHUNK_BYTES];
        let mut received_bytes = 0_usize;
        let mut reported_step = 0_usize;
        loop {
            let read = io::try_read_full(&mut response, &mut chunk)
                .map_err(|error| format!("download read failed: {}", error.0))?;
            if read > 0 {
                update
                    .write(&chunk[..read])
                    .map_err(|error| format!("flash write failed: {error}"))?;
                received_bytes += read;
                let progress = InstallProgress::new(received_bytes, total_bytes);
                if progress.step() != reported_step {
                    reported_step = progress.step();
                    on_progress(progress);
                }
            }
            if read < chunk.len() {
                break;
            }
        }
        if received_bytes == 0 {
            return Err("download produced no data".into());
        }
        update
            .complete()
            .map_err(|error| format!("failed to finalize update: {error}"))?;
        let millis = started.elapsed().as_millis().max(1);
        info!(
            "rustmix-wave=ota-install status=completed bytes={received_bytes} ms={millis} kbps={}",
            received_bytes as u128 * 1000 / 1024 / millis
        );
        Ok(())
    }

    /// Whether this is the first boot of a freshly installed update, still
    /// waiting for [`mark_running_slot_valid`]: a reset now returns to the
    /// previous firmware.
    #[must_use]
    pub fn running_slot_pending_verify() -> bool {
        unsafe {
            let running = sys::esp_ota_get_running_partition();
            if running.is_null() {
                return false;
            }
            let mut state: sys::esp_ota_img_states_t = 0;
            sys::esp_ota_get_state_partition(running, &mut state) == sys::ESP_OK
                && state == sys::esp_ota_img_states_t_ESP_OTA_IMG_PENDING_VERIFY
        }
    }

    /// Wi-Fi out of modem sleep and the CPU at its top clock while an
    /// update downloads: in modem sleep the radio answers only at each
    /// wake-up, which held downloads to about 50 KB/s. Undone on drop.
    struct FastDownload {
        cpu: sys::esp_pm_lock_handle_t,
    }

    impl FastDownload {
        fn start() -> Self {
            let mut cpu: sys::esp_pm_lock_handle_t = core::ptr::null_mut();
            unsafe {
                if sys::esp_pm_lock_create(
                    sys::esp_pm_lock_type_t_ESP_PM_CPU_FREQ_MAX,
                    0,
                    c"rustmix-ota".as_ptr(),
                    &mut cpu,
                ) == sys::ESP_OK
                {
                    sys::esp_pm_lock_acquire(cpu);
                } else {
                    cpu = core::ptr::null_mut();
                }
                let status = sys::esp_wifi_set_ps(sys::wifi_ps_type_t_WIFI_PS_NONE);
                if status != sys::ESP_OK {
                    warn!("rustmix-wave=ota-install wifi-ps=none-failed error-code={status}");
                }
            }
            Self { cpu }
        }
    }

    impl Drop for FastDownload {
        fn drop(&mut self) {
            unsafe {
                // The background default (network.rs): the page that turns
                // modem sleep off cannot be open while an update installs.
                sys::esp_wifi_set_ps(sys::wifi_ps_type_t_WIFI_PS_MAX_MODEM);
                if !self.cpu.is_null() {
                    sys::esp_pm_lock_release(self.cpu);
                    sys::esp_pm_lock_delete(self.cpu);
                }
            }
        }
    }

    /// Confirm the currently running app image is good, canceling any
    /// pending automatic rollback armed by
    /// `CONFIG_BOOTLOADER_APP_ROLLBACK_ENABLE`. Idempotent and cheap: safe
    /// to call once every boot, OTA or not (a factory/already-valid image
    /// simply gets a harmless no-op from ESP-IDF's own state machine).
    pub fn mark_running_slot_valid() {
        match EspOta::new().and_then(|mut ota| ota.mark_running_slot_valid()) {
            Ok(()) => info!("rustmix-wave=ota-self-test status=confirmed"),
            Err(error) => {
                warn!("rustmix-wave=ota-self-test status=mark-valid-failed error={error}");
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{
        extract_first_bin_asset_url, extract_string_field, is_update_available,
        parse_release_response, InstallProgress, OtaCheckState, ReleaseInfo, UpdateChannel,
    };

    #[test]
    fn install_progress_counts_tenths_of_a_sized_download() {
        let total = Some(2_000_000);
        assert_eq!(InstallProgress::new(0, total).step(), 0);
        assert_eq!(InstallProgress::new(199_999, total).step(), 0);
        assert_eq!(InstallProgress::new(200_000, total).step(), 1);
        assert_eq!(InstallProgress::new(1_000_000, total).percent(), Some(50));
        assert_eq!(InstallProgress::new(2_000_000, total).step(), 10);
        assert_eq!(InstallProgress::new(2_000_000, total).percent(), Some(100));
    }

    #[test]
    fn install_progress_without_a_believable_size_counts_bytes() {
        let unsized_download = InstallProgress::new(600_000, None);
        assert_eq!(unsized_download.percent(), None);
        assert_eq!(unsized_download.step(), 2);
        // A size the download already went past cannot be the real one.
        let stale = InstallProgress::new(600_000, Some(1_000));
        assert_eq!(stale.total_bytes, None);
        assert_eq!(stale.percent(), None);
        assert_eq!(InstallProgress::new(5, Some(0)).total_bytes, None);
        assert_eq!(InstallProgress::megabytes_label(1_258_291, ','), "1,2 MB");
        assert_eq!(InstallProgress::megabytes_label(0, '.'), "0.0 MB");
    }

    #[test]
    fn detects_newer_semver_tag_with_leading_v() {
        assert!(is_update_available("1.2.0", "v1.3.0"));
        assert!(is_update_available("1.2.0", "1.2.1"));
        assert!(!is_update_available("1.2.0", "v1.2.0"));
        assert!(!is_update_available("1.2.0", "1.1.9"));
    }

    #[test]
    fn falls_back_to_string_comparison_for_non_semver_tags() {
        assert!(is_update_available("1.2.0", "nightly-2026-08-29"));
        assert!(!is_update_available(
            "nightly-2026-08-29",
            "nightly-2026-08-29"
        ));
    }

    #[test]
    fn ignores_prerelease_suffix_on_patch_component() {
        assert!(is_update_available("1.2.0", "v1.2.1-beta"));
        assert!(!is_update_available("1.2.1", "v1.2.1-beta"));
    }

    #[test]
    fn extracts_tag_name_field() {
        let json = "{\"tag_name\":\"v1.3.0\",\"name\":\"Wave v1.3.0\"}";
        assert_eq!(
            extract_string_field(json, "tag_name").as_deref(),
            Some("v1.3.0")
        );
    }

    #[test]
    fn extracts_first_bin_asset_skipping_checksum_assets() {
        let json = concat!(
            "{\"assets\":[",
            "{\"name\":\"SHA256SUMS\",\"browser_download_url\":\"https://example.com/SHA256SUMS\"},",
            "{\"name\":\"firmware.bin\",\"browser_download_url\":\"https://example.com/firmware.bin\"},",
            "{\"name\":\"firmware.elf\",\"browser_download_url\":\"https://example.com/firmware.elf\"}",
            "]}",
        );
        assert_eq!(
            extract_first_bin_asset_url(json).as_deref(),
            Some("https://example.com/firmware.bin")
        );
    }

    #[test]
    fn parses_full_release_response() {
        let json = concat!(
            "{",
            "\"tag_name\": \"v1.3.0\",",
            "\"assets\": [",
            "{\"browser_download_url\": \"https://example.com/rustmix-wave-v1.3.0.bin\"}",
            "]",
            "}",
        );
        assert_eq!(
            parse_release_response(json).unwrap(),
            ReleaseInfo {
                tag_name: "v1.3.0".into(),
                download_url: "https://example.com/rustmix-wave-v1.3.0.bin".into(),
                bootloader: None,
            }
        );
    }

    #[test]
    fn parse_release_response_fails_without_bin_asset() {
        let json = "{\"tag_name\":\"v1.3.0\",\"assets\":[]}";
        assert!(parse_release_response(json).is_err());
    }

    #[test]
    fn pre_releases_follow_semver_precedence() {
        assert!(is_update_available("1.4.8", "v1.5.0-beta.1"));
        assert!(is_update_available("1.5.0-beta.1", "v1.5.0-beta.2"));
        assert!(is_update_available("1.5.0-beta.2", "v1.5.0-beta.10"));
        assert!(is_update_available("1.5.0-alpha.3", "v1.5.0-beta.1"));
        assert!(is_update_available("1.5.0-beta.3", "v1.5.0"));
        assert!(!is_update_available("1.5.0", "v1.5.0-beta.3"));
        assert!(!is_update_available("1.5.0-beta.2", "v1.5.0-beta.2"));
        // Back on stable, a beta device waits for a newer stable release.
        assert!(!is_update_available("1.5.0-beta.1", "v1.4.9"));
    }

    #[test]
    fn a_pre_release_version_belongs_to_the_beta_channel() {
        assert_eq!(UpdateChannel::of_version("1.4.8"), UpdateChannel::Stable);
        assert_eq!(
            UpdateChannel::of_version("1.5.0-beta.1"),
            UpdateChannel::Beta
        );
        assert_eq!(UpdateChannel::of_version("nightly"), UpdateChannel::Stable);
        assert_eq!(UpdateChannel::Stable.toggled(), UpdateChannel::Beta);
        assert_eq!(UpdateChannel::Beta.toggled(), UpdateChannel::Stable);
    }

    #[test]
    fn a_found_update_is_kept_for_its_channel_until_installed() {
        let dir = std::env::temp_dir().join(format!("found-update-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("UPDFOUND.TXT");
        let load = |channel, installed: &str| super::load_found_update(&path, channel, installed);
        let beta = UpdateChannel::Beta;

        assert_eq!(load(beta, "1.6.0-beta.6"), None);
        super::save_found_update(&path, beta, Some("v1.6.0-beta.7")).unwrap();
        assert_eq!(load(beta, "1.6.0-beta.6"), Some("v1.6.0-beta.7".into()));
        // Installed meanwhile, or found on the other channel.
        assert_eq!(load(beta, "1.6.0-beta.7"), None);
        assert_eq!(load(UpdateChannel::Stable, "1.6.0-beta.6"), None);
        super::save_found_update(&path, beta, None).unwrap();
        assert_eq!(load(beta, "1.6.0-beta.6"), None);
        // Forgetting twice is not an error.
        super::save_found_update(&path, beta, None).unwrap();
        std::fs::write(&path, "garbage").unwrap();
        assert_eq!(load(beta, "1.6.0-beta.6"), None);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn the_channel_survives_a_save_and_a_load() {
        let dir =
            std::env::temp_dir().join(format!("rustmix-update-channel-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("UPDATE.TXT");
        // Nothing saved yet: the channel of the running firmware.
        assert_eq!(
            UpdateChannel::load_from_path(&path, "1.4.8"),
            UpdateChannel::Stable
        );
        assert_eq!(
            UpdateChannel::load_from_path(&path, "1.5.0-beta.1"),
            UpdateChannel::Beta
        );
        UpdateChannel::Beta.save_to_path(&path).unwrap();
        assert_eq!(
            UpdateChannel::load_from_path(&path, "1.4.8"),
            UpdateChannel::Beta
        );
        UpdateChannel::Stable.save_to_path(&path).unwrap();
        assert_eq!(
            UpdateChannel::load_from_path(&path, "1.5.0-beta.1"),
            UpdateChannel::Stable
        );
        std::fs::write(&path, "channel=nightly\n").unwrap();
        assert_eq!(
            UpdateChannel::load_from_path(&path, "1.4.8"),
            UpdateChannel::Stable
        );
        assert_eq!(
            UpdateChannel::parse(" channel = Beta \n"),
            Some(UpdateChannel::Beta)
        );
        assert_eq!(
            UpdateChannel::parse("# comment\nchannel= BETA\n"),
            Some(UpdateChannel::Beta)
        );
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// Shaped like GitHub's list: nested author and uploader objects, a body
    /// with braces and escaped quotes, a draft, a release without a `.bin`,
    /// and one release with its fields in a different order.
    const RELEASE_LIST: &str = concat!(
        "[{\"url\":\"https://api.github.com/repos/o/r/releases/3\",",
        "\"author\":{\"login\":\"o\",\"type\":\"User\"},",
        "\"tag_name\":\"v1.5.0-beta.2\",\"draft\":false,\"prerelease\":true,",
        "\"assets\":[",
        "{\"name\":\"x.sha256\",\"uploader\":{\"login\":\"o\"},",
        "\"browser_download_url\":\"https://example.com/b2.sha256\"},",
        "{\"name\":\"x.bin\",\"uploader\":{\"login\":\"o\"},",
        "\"browser_download_url\":\"https://example.com/b2.bin\"}],",
        "\"body\":\"Fixes {braces}, \\\"quotes\\\" and \\\"tag_name\\\": \\\"v9.9.9\\\"\"},",
        "{\"prerelease\":false,\"draft\":false,\"tag_name\":\"v1.4.9\",",
        "\"assets\":[{\"browser_download_url\":\"https://example.com/s149.bin\"}],\"body\":\"\"},",
        "{\"tag_name\":\"v1.6.0-beta.1\",\"draft\":true,\"prerelease\":true,",
        "\"assets\":[{\"browser_download_url\":\"https://example.com/draft.bin\"}]},",
        "{\"tag_name\":\"v1.5.0-beta.10\",\"draft\":false,\"prerelease\":true,\"assets\":[]}]",
    );

    #[test]
    fn the_beta_channel_takes_the_highest_published_release_with_a_bin() {
        let release = UpdateChannel::Beta.parse_response(RELEASE_LIST).unwrap();
        // v1.6.0-beta.1 is a draft and v1.5.0-beta.10 has no .bin.
        assert_eq!(
            release,
            ReleaseInfo {
                tag_name: "v1.5.0-beta.2".into(),
                download_url: "https://example.com/b2.bin".into(),
                bootloader: None,
            }
        );
        let with_newer_stable = RELEASE_LIST.replace("v1.4.9", "v1.5.0");
        let release = UpdateChannel::Beta
            .parse_response(&with_newer_stable)
            .unwrap();
        assert_eq!(release.tag_name, "v1.5.0");
        assert!(UpdateChannel::Beta.parse_response("[]").is_err());
    }

    #[test]
    fn each_channel_reads_its_own_endpoint() {
        assert_eq!(UpdateChannel::Stable.releases_api_path(), "releases/latest");
        assert_eq!(
            UpdateChannel::Beta.releases_api_path(),
            "releases?per_page=20"
        );
        // Only the stable channel needs the list again to find a bootloader.
        assert_eq!(
            UpdateChannel::Stable
                .bootloader_search_api_path()
                .as_deref(),
            Some("releases?per_page=20")
        );
        assert_eq!(UpdateChannel::Beta.bootloader_search_api_path(), None);
        // The stable channel keeps reading the single-release response.
        let latest = "{\"tag_name\":\"v1.4.9\",\"assets\":[{\"browser_download_url\":\"https://example.com/s.bin\"}]}";
        assert_eq!(
            UpdateChannel::Stable
                .parse_response(latest)
                .unwrap()
                .tag_name,
            "v1.4.9"
        );
    }

    /// The live release list of the OTA repository, saved with
    /// `curl -s 'https://api.github.com/repos/<owner>/<repo>/releases?per_page=20'`.
    #[test]
    #[ignore = "needs RUSTMIX_RELEASES_JSON pointing at a saved GitHub release list"]
    fn real_release_list_smoke() {
        let path = std::env::var("RUSTMIX_RELEASES_JSON").unwrap();
        let json = std::fs::read_to_string(path).unwrap();
        let release = UpdateChannel::Beta.parse_response(&json).unwrap();
        println!("beta channel: {release:?}");
        println!(
            "stable bootloader: {:?}",
            UpdateChannel::Stable.newest_bootloader(&json)
        );
    }

    /// Shaped like GitHub's assets: an uploader object inside each, the
    /// digest GitHub computes, the bootloader listed before the app image.
    const RELEASE_WITH_BOOTLOADER: &str = concat!(
        "{\"tag_name\":\"v1.5.0-beta.2\",\"draft\":false,\"assets\":[",
        "{\"url\":\"https://api.github.com/x/1\",\"name\":\"w-v1.5.0-beta.2-bootloader.img\",",
        "\"uploader\":{\"login\":\"o\",\"type\":\"User\"},\"size\":19008,",
        "\"digest\":\"sha256:5412887c8bc25fe6097e8ef28275d9d9f6869ced4ce87d8e1a60f4d72c9b2b20\",",
        "\"browser_download_url\":\"https://example.com/w-bootloader.img\"},",
        "{\"url\":\"https://api.github.com/x/2\",\"name\":\"w-v1.5.0-beta.2-ota-update.bin\",",
        "\"uploader\":{\"login\":\"o\"},\"size\":2743488,",
        "\"digest\":\"sha256:3a1663f5a9c57c14c5192f918a1c43803c0630dfcc4ff64bd477580da4a3535c\",",
        "\"browser_download_url\":\"https://example.com/w-ota-update.bin\"}",
        "],\"body\":\"Bootloader {and} app\"}",
    );

    #[test]
    fn a_release_bootloader_is_read_with_its_digest_and_never_taken_for_the_app() {
        let release = parse_release_response(RELEASE_WITH_BOOTLOADER).unwrap();
        // The .img is skipped when looking for the app image, even listed first.
        assert_eq!(release.download_url, "https://example.com/w-ota-update.bin");
        let bootloader = release.bootloader.unwrap();
        assert_eq!(bootloader.tag_name, "v1.5.0-beta.2");
        let bootloader = bootloader.asset;
        assert_eq!(
            bootloader.download_url,
            "https://example.com/w-bootloader.img"
        );
        assert_eq!(bootloader.size, 19_008);
        assert_eq!(
            crate::sha256::to_hex(&bootloader.sha256),
            "5412887c8bc25fe6097e8ef28275d9d9f6869ced4ce87d8e1a60f4d72c9b2b20"
        );
        // The beta channel reads it from the list as well.
        let list = format!("[{RELEASE_WITH_BOOTLOADER}]");
        assert!(UpdateChannel::Beta
            .parse_response(&list)
            .unwrap()
            .bootloader
            .is_some());
        // Without a digest it is not offered at all.
        let without_digest = RELEASE_WITH_BOOTLOADER.replacen("\"digest\"", "\"checksum\"", 1);
        assert_eq!(
            parse_release_response(&without_digest).unwrap().bootloader,
            None
        );
    }

    /// One release of a GitHub list: its `.bin`, and a bootloader before it
    /// when `bootloader` is set.
    fn release_json(tag: &str, prerelease: bool, draft: bool, bootloader: bool) -> String {
        let mut assets = format!(
            "{{\"name\":\"w-{tag}.bin\",\"browser_download_url\":\"https://example.com/{tag}.bin\"}}"
        );
        if bootloader {
            assets = format!(
                "{{\"name\":\"w-{tag}-bootloader.img\",\"size\":19008,\"digest\":\"sha256:{}\",\
                 \"browser_download_url\":\"https://example.com/{tag}-bootloader.img\"}},{assets}",
                "ab".repeat(32)
            );
        }
        format!(
            "{{\"tag_name\":\"{tag}\",\"draft\":{draft},\"prerelease\":{prerelease},\"assets\":[{assets}]}}"
        )
    }

    #[test]
    fn the_bootloader_comes_from_the_newest_release_that_carries_one() {
        let list = format!(
            "[{}]",
            [
                release_json("v1.5.0-beta.5", true, false, false),
                release_json("v1.5.0-beta.4", true, false, false),
                release_json("v1.6.0-beta.1", true, true, true),
                release_json("v1.5.0-beta.2", true, false, true),
                release_json("v1.4.9", false, false, true),
            ]
            .join(",")
        );
        // The firmware of the newest release, the bootloader of the newest
        // one that has it; the draft does not count.
        let release = UpdateChannel::Beta.parse_response(&list).unwrap();
        assert_eq!(release.tag_name, "v1.5.0-beta.5");
        let bootloader = release.bootloader.unwrap();
        assert_eq!(bootloader.tag_name, "v1.5.0-beta.2");
        assert_eq!(
            bootloader.asset.download_url,
            "https://example.com/v1.5.0-beta.2-bootloader.img"
        );
        // A stable device never takes the bootloader of a beta.
        assert_eq!(
            UpdateChannel::Stable
                .newest_bootloader(&list)
                .unwrap()
                .tag_name,
            "v1.4.9"
        );
        let without = format!("[{}]", release_json("v1.5.0-beta.5", true, false, false));
        assert_eq!(
            UpdateChannel::Beta
                .parse_response(&without)
                .unwrap()
                .bootloader,
            None
        );
        assert_eq!(UpdateChannel::Stable.newest_bootloader(&without), None);
    }

    #[test]
    fn state_reports_update_availability() {
        let state = OtaCheckState::UpdateAvailable {
            version: "v1.3.0".into(),
            download_url: "https://example.com/x.bin".into(),
        };
        assert!(state.is_update_available());
        assert!(!OtaCheckState::UpToDate.is_update_available());
        assert!(!OtaCheckState::Checking.can_check());
        assert!(OtaCheckState::UpToDate.can_check());
    }
}
