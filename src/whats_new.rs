//! The one-line "what's new" notice the reader shows after an update.
//!
//! ink remembers the last version it ran as in a small file in its config
//! directory. When the running version is newer (or the file is missing), the
//! reader's status bar says what changed, from this version's section of the
//! changelog compiled into the binary, and where the release notes are. No
//! network access; one small file read at startup.

use std::cmp::Ordering;
use std::path::Path;
use unicode_width::UnicodeWidthStr;

/// The running version.
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

/// The changelog as it was when this binary was built.
const CHANGELOG: &str = include_str!("../CHANGELOG.md");

/// The file in the config directory holding the last version seen.
pub const STATE_FILE: &str = "last-version";

/// How many changelog headlines the notice names at most.
const MAX_HEADLINES: usize = 3;

/// A notice due to be shown: the version, its headlines and its release notes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Notice {
    pub version: String,
    pub headlines: Vec<String>,
    pub url: String,
}

impl Notice {
    /// The notice for `version`, with headlines from `changelog`.
    pub fn new(version: &str, changelog: &str) -> Self {
        Notice {
            version: version.to_string(),
            headlines: headlines(changelog, version),
            url: release_url(version),
        }
    }

    /// The notice as one line at most `width` columns wide, split into the
    /// text and the URL that ends it. Headlines are dropped from the end
    /// until the line fits; the URL is always kept (the bar cuts it off on
    /// a window too narrow even for that).
    pub fn fit(&self, width: usize, ascii: bool) -> (String, &str) {
        let (dot, dash) = if ascii {
            (" | ", " - ")
        } else {
            (" \u{b7} ", " \u{2014} ")
        };
        let url_w = self.url.width();
        let fits = |text: &str| text.width() + url_w <= width;
        for n in (1..=self.headlines.len()).rev() {
            let text = format!(
                "ink {}: {}{dash}learn more: ",
                self.version,
                self.headlines[..n].join(dot)
            );
            if fits(&text) {
                return (text, &self.url);
            }
        }
        let text = format!("ink {}{dash}see what's new: ", self.version);
        if fits(&text) {
            return (text, &self.url);
        }
        let text = "what's new: ".to_string();
        if fits(&text) {
            return (text, &self.url);
        }
        (String::new(), &self.url)
    }
}

/// The release notes for `version` on the website's changelog page, from
/// the crate's `homepage`. The page has an anchor per version, `v0.16.0`.
pub fn release_url(version: &str) -> String {
    let site = env!("CARGO_PKG_HOMEPAGE").trim_end_matches('/');
    format!("{site}/changelog.html#v{version}")
}

/// Whether to show the notice, given the version stored last time and the
/// running one: when nothing (or nothing readable) was stored, or the stored
/// version is older. Never after a downgrade.
pub fn should_show(stored: Option<&str>, current: &str) -> bool {
    match stored.and_then(parse_version) {
        None => true,
        Some(old) => parse_version(current).is_some_and(|new| compare(&old, &new).is_lt()),
    }
}

/// Decide for the config directory `dir`, recording `current` there when the
/// notice is due. IO failures are silent, and a notice that cannot be
/// recorded is not shown: on a read-only config directory it would otherwise
/// come back on every start.
pub fn check_at(dir: &Path, current: &str) -> bool {
    let path = dir.join(STATE_FILE);
    let stored = std::fs::read_to_string(&path).ok();
    if !should_show(stored.as_deref().map(str::trim), current) {
        return false;
    }
    let _ = std::fs::create_dir_all(dir);
    std::fs::write(&path, format!("{current}\n")).is_ok()
}

/// The notice for this run of the reader, if one is due. `enabled` is the
/// `[behavior] update_notice` setting.
pub fn take(enabled: bool) -> Option<Notice> {
    if !enabled {
        return None;
    }
    let dir = crate::config::config_dir()?;
    check_at(&dir, VERSION).then(|| Notice::new(VERSION, CHANGELOG))
}

/// A version as (major, minor, patch, pre-release).
type Version<'a> = (u64, u64, u64, Option<&'a str>);

fn parse_version(s: &str) -> Option<Version<'_>> {
    let s = s.trim().trim_start_matches('v');
    let s = s.split('+').next()?; // build metadata never orders
    let (core, pre) = match s.split_once('-') {
        Some((core, pre)) => (core, Some(pre)),
        None => (s, None),
    };
    let mut parts = core.split('.').map(|p| p.parse::<u64>().ok());
    let v = (parts.next()??, parts.next()??, parts.next()??, pre);
    parts.next().is_none().then_some(v)
}

/// Semver order, except that pre-releases compare as plain strings.
fn compare(a: &Version, b: &Version) -> Ordering {
    (a.0, a.1, a.2)
        .cmp(&(b.0, b.1, b.2))
        .then(match (a.3, b.3) {
            (None, None) => Ordering::Equal,
            (Some(_), None) => Ordering::Less,
            (None, Some(_)) => Ordering::Greater,
            (Some(x), Some(y)) => x.cmp(y),
        })
}

/// The bold leads of `version`'s changelog entries, `### Added` first, then
/// `### Changed`, then `### Fixed`; at most [`MAX_HEADLINES`]. Empty when the
/// changelog has no section for that version (a build from between releases,
/// whose entries are still under `## Unreleased`).
pub fn headlines(changelog: &str, version: &str) -> Vec<String> {
    const ORDER: [&str; 3] = ["Added", "Changed", "Fixed"];
    let mut found: [Vec<String>; 3] = Default::default();
    let mut in_section = false;
    let mut kind: Option<usize> = None;
    for line in changelog.lines() {
        if let Some(heading) = line.strip_prefix("## ") {
            if in_section {
                break;
            }
            in_section = heading_version(heading) == Some(version);
            kind = None;
        } else if !in_section {
            continue;
        } else if let Some(sub) = line.strip_prefix("### ") {
            kind = ORDER.iter().position(|k| sub.trim() == *k);
        } else if let Some(k) = kind {
            if let Some(lead) = entry_lead(line) {
                found[k].push(lead);
            }
        }
    }
    found.into_iter().flatten().take(MAX_HEADLINES).collect()
}

/// The version a `## ` heading names: `0.15.0 — 2026-11-08` → `0.15.0`;
/// `[0.15.0]` and `v0.15.0` too. `[Unreleased]` names none that parses.
fn heading_version(heading: &str) -> Option<&str> {
    let first = heading.split_whitespace().next()?;
    let v = first.trim_matches(['[', ']']).trim_start_matches('v');
    parse_version(v).map(|_| v)
}

/// The bold lead of a top-level entry (`- **Footnotes open in a popup.** …`)
/// as a short phrase: sanitized, without its closing period or colon. Entries
/// for library users (`**Library API:** …`) are not news for the reader.
fn entry_lead(line: &str) -> Option<String> {
    let rest = line.strip_prefix("- **")?;
    let lead = &rest[..rest.find("**")?];
    let lead = crate::sanitize::sanitize_text(lead);
    let lead = lead.trim().trim_end_matches(['.', ':']).trim_end();
    if lead.is_empty() || lead.starts_with("Library API") {
        return None;
    }
    Some(lead.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    const LOG: &str = "# Changelog

## [Unreleased]

### Added
- **Next thing.** Not out yet.

## 0.15.0 — 2026-11-08

### Fixed
- **The last sections of a document can be current.** Near the end, …
- **Each `f` starts out following links.** Pressing `Y` …

### Added
- **Footnotes open in a popup.** A footnote reference …
  - **a nested bullet** is not an entry
- **Library API:** `SpanStyle` has a `footnote` field.

### Security
- **Bidi override characters are stripped.** …

### Changed
- **Wide tables can use the whole window.** The reader …

## 0.14.0 — 2026-11-08

### Added
- **`gg` goes to the top.** Like `Home`.
";

    #[test]
    fn headlines_come_added_then_changed_then_fixed() {
        assert_eq!(
            headlines(LOG, "0.15.0"),
            [
                "Footnotes open in a popup",
                "Wide tables can use the whole window",
                "The last sections of a document can be current",
            ]
        );
        assert_eq!(headlines(LOG, "0.14.0"), ["`gg` goes to the top"]);
    }

    #[test]
    fn the_real_changelog_parses() {
        let old = headlines(CHANGELOG, "0.15.0");
        assert_eq!(
            old,
            [
                "Footnotes open in a popup",
                "Wide tables can use the whole window",
                "The last sections of a document can be current",
            ]
        );
        // This build's own section, or none between releases.
        let this = headlines(CHANGELOG, VERSION);
        assert!(this.len() <= MAX_HEADLINES);
        assert!(this
            .iter()
            .all(|h| !h.is_empty() && !h.ends_with('.') && !h.contains("**")));
    }

    #[test]
    fn a_missing_section_or_an_unreleased_build_has_no_headlines() {
        assert!(headlines(LOG, "9.9.9").is_empty());
        assert!(headlines(LOG, "Unreleased").is_empty());
        assert!(headlines(LOG, "0.16.0-dev").is_empty());
        let n = Notice::new("9.9.9", LOG);
        let (text, url) = n.fit(200, false);
        assert_eq!(text, "ink 9.9.9 \u{2014} see what's new: ");
        assert_eq!(url, "https://borghei.github.io/ink/changelog.html#v9.9.9");
    }

    #[test]
    fn the_line_fits_the_width_and_keeps_the_url() {
        let n = Notice::new("0.15.0", LOG);
        let url = "https://borghei.github.io/ink/changelog.html#v0.15.0";
        let (text, u) = n.fit(400, false);
        assert_eq!(u, url);
        assert_eq!(
            text,
            "ink 0.15.0: Footnotes open in a popup \u{b7} Wide tables can use the whole window \
             \u{b7} The last sections of a document can be current \u{2014} learn more: "
        );
        for width in [64, 81, 100, 120, 150, 200] {
            let (text, u) = n.fit(width, false);
            assert_eq!(u, url);
            assert!(text.width() + u.width() <= width, "{width}: {text}{u}");
        }
        let (text, _) = n.fit(105, false);
        assert_eq!(
            text,
            "ink 0.15.0: Footnotes open in a popup \u{2014} learn more: "
        );
        let (text, _) = n.fit(81, false);
        assert_eq!(text, "ink 0.15.0 \u{2014} see what's new: ");
        let (text, _) = n.fit(64, false);
        assert_eq!(text, "what's new: ");
        let (text, _) = n.fit(10, false);
        assert_eq!(text, "");
        let (text, _) = n.fit(105, true);
        assert_eq!(text, "ink 0.15.0: Footnotes open in a popup - learn more: ");
    }

    #[test]
    fn wide_characters_count_as_two_columns() {
        let log = "## 1.0.0\n\n### Added\n- **表の改善** だ\n- **Ünïcödé ok.** x\n";
        let n = Notice::new("1.0.0", log);
        assert_eq!(n.headlines, ["表の改善", "Ünïcödé ok"]);
        let (all, url) = n.fit(400, false);
        let need = all.width() + url.width();
        // "表の改善" is 4 characters but 8 columns.
        assert_eq!(all.chars().count() + url.chars().count() + 4, need);
        let (text, _) = n.fit(need - 1, false);
        assert_eq!(text, "ink 1.0.0: 表の改善 \u{2014} learn more: ");
        assert!(text.width() + url.width() < need);
    }

    #[test]
    fn headlines_are_sanitized() {
        let log = "## 1.0.0\n### Added\n- **Evil \u{1b}]0;x\u{7}\u{202e}lead.** x\n";
        assert_eq!(headlines(log, "1.0.0"), ["Evil ]0;xlead"]);
    }

    #[test]
    fn crlf_changelogs_parse() {
        let log = "## 1.0.0 — 2026-01-01\r\n\r\n### Added\r\n- **One.** x\r\n";
        assert_eq!(headlines(log, "1.0.0"), ["One"]);
    }

    #[test]
    fn show_only_after_an_upgrade_or_on_a_first_run() {
        assert!(should_show(None, "0.16.0"));
        assert!(should_show(Some(""), "0.16.0"));
        assert!(should_show(Some("garbage"), "0.16.0"));
        assert!(should_show(Some("0.15.0"), "0.16.0"));
        assert!(should_show(Some("0.9.9"), "0.10.0"));
        assert!(should_show(Some("0.16.0-rc.1"), "0.16.0"));
        assert!(!should_show(Some("0.16.0"), "0.16.0"));
        assert!(!should_show(Some("v0.16.0"), "0.16.0"));
        // A downgrade: say nothing.
        assert!(!should_show(Some("0.17.0"), "0.16.0"));
        assert!(!should_show(Some("0.16.0"), "0.16.0-rc.1"));
    }

    #[test]
    fn the_state_file_records_the_version_once() {
        let home = tempfile::tempdir().unwrap();
        let dir = home.path().join("ink");
        // No directory yet: shown, and the directory is made.
        assert!(check_at(&dir, "0.16.0"));
        assert_eq!(
            std::fs::read_to_string(dir.join(STATE_FILE)).unwrap(),
            "0.16.0\n"
        );
        assert!(!check_at(&dir, "0.16.0"));
        assert!(check_at(&dir, "0.17.0"));
        // Downgraded: not shown, and the newer version stays recorded.
        assert!(!check_at(&dir, "0.16.0"));
        assert_eq!(
            std::fs::read_to_string(dir.join(STATE_FILE)).unwrap(),
            "0.17.0\n"
        );
    }

    #[test]
    fn an_unwritable_config_dir_shows_nothing() {
        let home = tempfile::tempdir().unwrap();
        // A file where the directory should be: nothing can be created.
        let dir = home.path().join("ink");
        std::fs::write(&dir, "").unwrap();
        assert!(!check_at(&dir, "0.16.0"));
    }

    #[test]
    fn the_url_names_the_version_on_the_changelog_page() {
        assert_eq!(
            release_url("0.16.0"),
            "https://borghei.github.io/ink/changelog.html#v0.16.0"
        );
    }
}
