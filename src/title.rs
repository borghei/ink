//! The terminal's window (tab) title while ink owns the screen.
//!
//! The title names the document on screen, `README.md — ink`, so a tab full
//! of ink sessions can be told apart. On entering the TUI the terminal's own
//! title is pushed on its title stack (XTWINOPS 22), and leaving pops it
//! back (23): the shell's title returns on exit and while `$EDITOR` runs.
//! Terminals without a title stack ignore both, and keep ink's title until
//! the shell sets its own.

use crossterm::Command;
use std::fmt;
use std::sync::Mutex;

/// The title last sent, so a frame that shows the same document sends
/// nothing. Cleared when the terminal is handed back, so the next frame
/// after re-entering sends it again.
static SENT: Mutex<Option<String>> = Mutex::new(None);

/// Show `title` (built by [`for_document`] or [`for_directory`]), unless it
/// is already showing.
pub fn set(title: &str) {
    let mut sent = SENT.lock().unwrap_or_else(|e| e.into_inner());
    if sent.as_deref() == Some(title) {
        return;
    }
    if crossterm::execute!(std::io::stdout(), crossterm::terminal::SetTitle(title)).is_ok() {
        *sent = Some(title.to_string());
    }
}

/// Save the terminal's title on its title stack. Part of entering the TUI.
pub(crate) fn push() -> impl Command {
    TitleStack(true)
}

/// Put back the title [`push`] saved, and forget what ink last sent. Part of
/// restoring the terminal.
pub(crate) fn pop() -> impl Command {
    *SENT.lock().unwrap_or_else(|e| e.into_inner()) = None;
    TitleStack(false)
}

/// `CSI 22 ; 0 t` saves the icon and window titles, `CSI 23 ; 0 t` restores
/// them.
struct TitleStack(bool);

impl Command for TitleStack {
    fn write_ansi(&self, f: &mut impl fmt::Write) -> fmt::Result {
        f.write_str(if self.0 { "\x1b[22;0t" } else { "\x1b[23;0t" })
    }

    /// The legacy console has no title stack; `SetTitle` there goes through
    /// the console API and is not undone on exit.
    #[cfg(windows)]
    fn execute_winapi(&self) -> std::io::Result<()> {
        Ok(())
    }
}

/// The title for a document: its file name, or for a URL the last segment
/// of its path (the host when there is none). Standard input is just `ink`.
pub fn for_document(input: &str) -> String {
    if input == "stdin" || input == "-" {
        return "ink".to_string();
    }
    let name = if let Some(rest) = input
        .strip_prefix("https://")
        .or_else(|| input.strip_prefix("http://"))
    {
        let rest = rest.split(['?', '#']).next().unwrap_or(rest);
        let rest = rest.trim_end_matches('/');
        rest.rsplit('/').next().unwrap_or(rest)
    } else {
        std::path::Path::new(input)
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or(input)
    };
    with_suffix(name)
}

/// The title for the file browser: the directory's name.
pub fn for_directory(dir: &std::path::Path) -> String {
    let name = std::fs::canonicalize(dir)
        .ok()
        .and_then(|d| d.file_name().map(|n| n.to_string_lossy().into_owned()))
        .unwrap_or_else(|| dir.display().to_string());
    with_suffix(&format!("{name}/"))
}

/// `name — ink` (`name - ink` in ASCII mode), with every control character
/// removed: a file name can hold ESC or BEL, which would end the title
/// sequence early and let the rest of the name drive the terminal.
fn with_suffix(name: &str) -> String {
    join(name, crate::glyphs::current().ascii)
}

fn join(name: &str, ascii: bool) -> String {
    let name = crate::sanitize::sanitize_text(name);
    let name = name.trim();
    if name.is_empty() || name == "/" {
        "ink".to_string()
    } else if ascii {
        format!("{name} - ink")
    } else {
        format!("{name} — ink")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_file_shows_its_name() {
        assert_eq!(for_document("docs/guide/README.md"), "README.md — ink");
        assert_eq!(for_document("notes.md"), "notes.md — ink");
    }

    #[test]
    fn stdin_is_just_ink() {
        assert_eq!(for_document("stdin"), "ink");
        assert_eq!(for_document("-"), "ink");
    }

    #[test]
    fn a_url_shows_the_last_path_segment_or_the_host() {
        assert_eq!(
            for_document("https://github.com/o/r/blob/main/CHANGELOG.md?plain=1#top"),
            "CHANGELOG.md — ink"
        );
        assert_eq!(for_document("http://example.com/"), "example.com — ink");
        assert_eq!(for_document("https://example.com"), "example.com — ink");
    }

    #[test]
    fn control_characters_never_reach_the_terminal() {
        let t = for_document("evil\x07\x1b]0;pwned\x1b\\.md");
        assert!(!t.chars().any(|c| c.is_control()), "{t:?}");
        assert_eq!(t, "evil]0;pwned\\.md — ink");
        assert_eq!(for_document("\u{202E}dm.txt"), "dm.txt — ink");
    }

    #[test]
    fn a_directory_shows_its_name() {
        let dir = std::env::temp_dir().join("ink-title-dir");
        std::fs::create_dir_all(&dir).unwrap();
        assert_eq!(for_directory(&dir), "ink-title-dir/ — ink");
    }

    #[test]
    fn ascii_mode_joins_with_a_hyphen() {
        assert_eq!(join("a.md", true), "a.md - ink");
        assert_eq!(join("a.md", false), "a.md — ink");
    }

    #[test]
    fn the_title_stack_sequences() {
        let mut s = String::new();
        TitleStack(true).write_ansi(&mut s).unwrap();
        TitleStack(false).write_ansi(&mut s).unwrap();
        assert_eq!(s, "\x1b[22;0t\x1b[23;0t");
    }
}
