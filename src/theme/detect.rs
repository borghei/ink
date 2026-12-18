//! Light/dark background detection for `theme = "auto"`.
//!
//! Precedence (an explicit `--theme` or config theme never reaches this
//! module):
//!
//! 1. the terminal's own answer to an OSC 11 background-colour query;
//! 2. `COLORFGBG` (set by rxvt, Konsole and a few others);
//! 3. dark.
//!
//! The query runs before the TUI owns the terminal, through
//! [`init_background`]; [`is_dark_background`] reads the cached answer. The
//! reader asks again with [`request_refresh`] when the answer may have
//! changed, or was never needed before; that answer arrives as input, and
//! [`accept_reply`] takes it.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::RwLock;
use std::time::{Duration, Instant};

/// Where the light/dark decision came from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BackgroundSource {
    /// The terminal answered OSC 11 with this colour.
    Osc11 { rgb: (u8, u8, u8), raw: String },
    /// `COLORFGBG` named this palette index as the background.
    Colorfgbg(String),
    /// Nothing to go on.
    Default,
}

/// The detected background, plus why the OSC 11 query did or did not answer
/// (for `ink doctor`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Background {
    pub dark: bool,
    pub source: BackgroundSource,
    /// What happened to the OSC 11 query: "answered", "no reply", or why it
    /// was skipped.
    pub query: String,
}

/// The latest answer. Leaked, so callers can hold on to it: there is one per
/// change of background, not one per query.
static BACKGROUND: RwLock<Option<&'static Background>> = RwLock::new(None);

/// Has the terminal been asked (or found not worth asking)?
static ASKED: AtomicBool = AtomicBool::new(false);

fn cached() -> Option<&'static Background> {
    *BACKGROUND.read().unwrap_or_else(|e| e.into_inner())
}

/// Detect the background once, querying the terminal only when `allow_query`
/// is true (the caller has checked that stdin and stdout are terminals).
/// Later calls return the first result.
pub fn init_background(allow_query: bool) -> &'static Background {
    if let Some(bg) = cached() {
        return bg;
    }
    let mut slot = BACKGROUND.write().unwrap_or_else(|e| e.into_inner());
    if let Some(bg) = *slot {
        return bg;
    }
    if allow_query {
        ASKED.store(true, Ordering::Relaxed);
    }
    let bg: &'static Background = Box::leak(Box::new(detect(allow_query)));
    *slot = Some(bg);
    bg
}

/// Has nothing asked the terminal yet (ink started in a theme with fixed
/// colours)?
pub(crate) fn never_asked() -> bool {
    !ASKED.load(Ordering::Relaxed)
}

/// When [`request_refresh`] asked the question that has had no answer yet.
static AWAITING: RwLock<Option<Instant>> = RwLock::new(None);

fn set_awaiting(since: Option<Instant>) {
    *AWAITING.write().unwrap_or_else(|e| e.into_inner()) = since;
}

/// An answer later than this is not coming, and the next question may be
/// asked.
const REPLY_LOST: Duration = Duration::from_secs(10);

fn awaiting_since() -> Option<Instant> {
    AWAITING
        .read()
        .unwrap_or_else(|e| e.into_inner())
        .filter(|since| since.elapsed() < REPLY_LOST)
}

/// The answer was cut short, or went to another program.
pub(crate) fn forget_reply() {
    set_awaiting(None);
}

/// Ask the terminal again, without waiting: the reader goes on, and the
/// answer turns up among the key presses, however late (see
/// `input::poll_input`). One question at a time, and none to a terminal
/// that did not answer at startup.
pub(crate) fn request_refresh() {
    use std::io::Write;

    let answered = matches!(background().source, BackgroundSource::Osc11 { .. });
    if !(answered || never_asked()) || awaiting_reply() || query_skip_reason().is_some() {
        return;
    }
    ASKED.store(true, Ordering::Relaxed);
    set_awaiting(Some(Instant::now()));
    let mut out = std::io::stdout();
    let _ = out
        .write_all(OSC11_QUERY.as_bytes())
        .and_then(|_| out.flush());
}

/// Is an answer to [`request_refresh`] still to come?
pub(crate) fn awaiting_reply() -> bool {
    awaiting_since().is_some()
}

/// How much longer an answer is worth waiting for before the terminal goes
/// back to the shell, which would take it for typing.
pub(crate) fn reply_due() -> Option<Duration> {
    const WORTH_WAITING: Duration = Duration::from_millis(500);
    WORTH_WAITING
        .checked_sub(awaiting_since()?.elapsed())
        .filter(|left| !left.is_zero())
}

/// Take the answer (`ESC ] 11 ; … BEL`); true when the background is not
/// what it was.
pub(crate) fn accept_reply(reply: &str) -> bool {
    set_awaiting(None);
    let Some(now) = from_reply(reply) else {
        return false;
    };
    if now.source == background().source {
        return false;
    }
    *BACKGROUND.write().unwrap_or_else(|e| e.into_inner()) = Some(Box::leak(Box::new(now)));
    true
}

/// The background an OSC 11 answer names.
fn from_reply(reply: &str) -> Option<Background> {
    let rgb = parse_osc11_reply(reply)?;
    Some(Background {
        dark: !is_light(rgb),
        source: BackgroundSource::Osc11 {
            rgb,
            raw: osc11_payload(reply).unwrap_or_default(),
        },
        query: "answered".to_string(),
    })
}

/// The cached background, detecting it without a terminal query if nothing
/// has run [`init_background`] yet (tests, `--plain` into a pipe).
pub fn background() -> &'static Background {
    init_background(false)
}

/// Is the terminal background dark?
pub fn is_dark_background() -> bool {
    background().dark
}

/// True when the OSC 11 query went out and nothing at all came back before
/// the timeout: a terminal on a very slow link may still deliver the reply
/// later, as input. The reader then discards it (`input::discard_late_reply`).
pub fn reply_may_arrive_late() -> bool {
    cached().is_some_and(|b| b.query == NO_REPLY)
}

const NO_REPLY: &str = "no reply";

fn detect(allow_query: bool) -> Background {
    let query = if allow_query {
        match query_skip_reason() {
            Some(reason) => Err(reason.to_string()),
            None => query_background(),
        }
    } else {
        Err("skipped (not a terminal, or a background job)".to_string())
    };
    let query_note = match &query {
        Ok(_) => "answered".to_string(),
        Err(why) => why.clone(),
    };
    if let Ok(reply) = &query {
        if let Some(bg) = from_reply(reply) {
            return bg;
        }
    }
    let query_note = match &query {
        Ok(reply) if osc11_payload(reply).is_none() => {
            "not supported (terminal answered only DA1)".to_string()
        }
        Ok(_) => "unparseable reply".to_string(),
        Err(_) => query_note,
    };
    if let Ok(v) = std::env::var("COLORFGBG") {
        if let Some(dark) = colorfgbg_is_dark(&v) {
            return Background {
                dark,
                source: BackgroundSource::Colorfgbg(v),
                query: query_note,
            };
        }
    }
    Background {
        dark: true,
        source: BackgroundSource::Default,
        query: query_note,
    }
}

/// Environment-based reasons not to ask the terminal at all.
fn query_skip_reason() -> Option<&'static str> {
    let term = std::env::var("TERM").unwrap_or_default();
    skip_reason_for(
        &term,
        std::env::var_os("WT_SESSION").is_some(),
        cfg!(windows),
    )
}

/// Pure form of [`query_skip_reason`].
fn skip_reason_for(term: &str, wt_session: bool, windows: bool) -> Option<&'static str> {
    if term == "dumb" || term == "linux" {
        return Some("skipped (TERM cannot answer)");
    }
    // Legacy conhost ignores OSC 11 and would make us wait out the timeout;
    // Windows Terminal answers it.
    if windows && !wt_session {
        return Some("skipped (not Windows Terminal)");
    }
    None
}

/// How long to wait for the replies. Every real terminal answers the DA1
/// request that follows the query, and the read loop stops the moment that
/// answer is in, so on a normal terminal this costs milliseconds; the full
/// second is only spent on a terminal that answers nothing. It is long so
/// that slow links nobody flags as remote (`docker exec`, `kubectl exec`,
/// mosh, serial consoles) still get their reply read here rather than
/// leaking into the shell or the reader afterwards.
const QUERY_TIMEOUT: Duration = Duration::from_secs(1);

/// Extra time granted, once, when the deadline passes in the middle of the
/// replies (something arrived, the DA1 answer has not): the rest is in
/// flight, and leaving it unread would leak it.
const QUERY_GRACE: Duration = Duration::from_millis(500);

/// Should the read loop stop now? `buf` is everything read so far.
fn query_done(buf: &[u8], past_deadline: bool, extended: &mut bool) -> bool {
    if contains_da1_reply(buf) {
        return true;
    }
    if !past_deadline {
        return false;
    }
    if buf.is_empty() || *extended {
        return true;
    }
    *extended = true;
    false
}

/// The background query, followed by a primary device attributes request
/// (DA1). Nearly every terminal answers DA1, and answers in order, so the
/// DA1 reply marks the point where an OSC 11 answer would already have come.
const QUERY: &str = "\x1b]11;?\x07\x1b[c";

/// The background query alone, for when nothing waits for the answer.
const OSC11_QUERY: &str = "\x1b]11;?\x07";

/// Is this process a background job of the terminal on stdin (`ink … &`)?
/// The kernel stops one that changes the terminal's mode (SIGTTOU), as the
/// query does. No foreground group (-1, or 0 from another pid namespace)
/// means the terminal does no job control on this process.
#[cfg(unix)]
pub fn is_background_job() -> bool {
    // SAFETY: both only read process and terminal state.
    let (foreground, own) = unsafe { (libc::tcgetpgrp(libc::STDIN_FILENO), libc::getpgrp()) };
    foreground > 0 && foreground != own
}

#[cfg(not(unix))]
pub fn is_background_job() -> bool {
    false
}

/// Stop until the shell brings this job to the foreground (`ink … &`, then
/// `fg`), as full-screen programs do before they touch the terminal. Left
/// to itself, the first change of terminal mode stops the process halfway
/// through the call, and on macOS that call then fails with EINTR.
///
/// Looks at the controlling terminal rather than stdin, which may be a pipe.
#[cfg(unix)]
pub(crate) fn wait_for_foreground() {
    use std::os::fd::AsRawFd;

    let Ok(tty) = std::fs::File::open("/dev/tty") else {
        return;
    };
    // Each pass stops here until a SIGCONT; `bg` continues the job without
    // the terminal, so look again. Bounded, because the signal does nothing
    // when it is ignored or the process group is orphaned.
    for _ in 0..100 {
        // SAFETY: reads process and terminal state, then signals this
        // process's own group, the way a shell waits for its terminal.
        unsafe {
            let foreground = libc::tcgetpgrp(tty.as_raw_fd());
            if foreground <= 0 || foreground == libc::getpgrp() {
                return;
            }
            libc::kill(0, libc::SIGTTIN);
        }
        std::thread::sleep(Duration::from_millis(10));
    }
}

#[cfg(not(unix))]
pub(crate) fn wait_for_foreground() {}

/// Ask the terminal for its background colour; returns everything it sent
/// back (the OSC 11 reply, if any, and the DA1 reply).
#[cfg(unix)]
fn query_background() -> Result<String, String> {
    use std::io::Write;
    use std::os::fd::AsRawFd;

    let stdin = std::io::stdin();
    let fd = stdin.as_raw_fd();

    // Raw mode (no echo, no line buffering) for the duration of the query, so
    // the reply is neither printed nor held back until Enter. The guard puts
    // the original mode back on every path out of this function.
    struct Restore {
        fd: i32,
        orig: libc::termios,
    }
    impl Drop for Restore {
        fn drop(&mut self) {
            // SAFETY: restoring attributes previously read from the same fd.
            unsafe {
                libc::tcsetattr(self.fd, libc::TCSANOW, &self.orig);
            }
        }
    }
    // SAFETY: termios is plain data; tcgetattr fills it or fails.
    let mut orig: libc::termios = unsafe { std::mem::zeroed() };
    if unsafe { libc::tcgetattr(fd, &mut orig) } != 0 {
        return Err("skipped (cannot read terminal mode)".into());
    }
    let mut raw = orig;
    // SAFETY: cfmakeraw only edits the struct it is given.
    unsafe { libc::cfmakeraw(&mut raw) };
    if unsafe { libc::tcsetattr(fd, libc::TCSANOW, &raw) } != 0 {
        return Err("skipped (cannot set raw mode)".into());
    }
    let _restore = Restore { fd, orig };

    let mut out = std::io::stdout();
    if out
        .write_all(QUERY.as_bytes())
        .and_then(|_| out.flush())
        .is_err()
    {
        return Err("skipped (cannot write to terminal)".into());
    }

    let mut deadline = Instant::now() + QUERY_TIMEOUT;
    let mut extended = false;
    let mut buf: Vec<u8> = Vec::new();
    let mut chunk = [0u8; 256];
    loop {
        let mut left = deadline.saturating_duration_since(Instant::now());
        if left.is_zero() {
            if query_done(&buf, true, &mut extended) {
                break;
            }
            deadline = Instant::now() + QUERY_GRACE;
            left = QUERY_GRACE;
        }
        let mut pfd = libc::pollfd {
            fd,
            events: libc::POLLIN,
            revents: 0,
        };
        // SAFETY: one valid pollfd, bounded timeout.
        let n = unsafe { libc::poll(&mut pfd, 1, left.as_millis().max(1) as libc::c_int) };
        if n < 0 {
            if std::io::Error::last_os_error().kind() == std::io::ErrorKind::Interrupted {
                continue;
            }
            break;
        }
        if n == 0 {
            continue; // timed out: the deadline check above decides
        }
        // SAFETY: reading into a stack buffer of the stated length.
        let got = unsafe { libc::read(fd, chunk.as_mut_ptr().cast(), chunk.len()) };
        if got <= 0 {
            break;
        }
        buf.extend_from_slice(&chunk[..got as usize]);
        if query_done(&buf, false, &mut extended) {
            break;
        }
    }
    if buf.is_empty() {
        return Err(NO_REPLY.into());
    }
    Ok(String::from_utf8_lossy(&buf).into_owned())
}

/// Windows Terminal: the reply arrives as console input, which crossterm
/// surfaces as key presses. Reassemble them into the byte stream.
#[cfg(windows)]
fn query_background() -> Result<String, String> {
    use crossterm::event::{self, Event, KeyCode, KeyEventKind, KeyModifiers};
    use std::io::Write;

    if crossterm::terminal::enable_raw_mode().is_err() {
        return Err("skipped (cannot set raw mode)".into());
    }
    struct Restore;
    impl Drop for Restore {
        fn drop(&mut self) {
            let _ = crossterm::terminal::disable_raw_mode();
        }
    }
    let _restore = Restore;

    let mut out = std::io::stdout();
    if out
        .write_all(QUERY.as_bytes())
        .and_then(|_| out.flush())
        .is_err()
    {
        return Err("skipped (cannot write to terminal)".into());
    }
    let mut deadline = Instant::now() + QUERY_TIMEOUT;
    let mut extended = false;
    let mut text = String::new();
    loop {
        let mut left = deadline.saturating_duration_since(Instant::now());
        if left.is_zero() {
            if query_done(text.as_bytes(), true, &mut extended) {
                break;
            }
            deadline = Instant::now() + QUERY_GRACE;
            left = QUERY_GRACE;
        }
        if !event::poll(left).unwrap_or(false) {
            continue; // timed out: the deadline check above decides
        }
        let Ok(Event::Key(k)) = event::read() else {
            continue;
        };
        if k.kind == KeyEventKind::Release {
            continue;
        }
        match k.code {
            KeyCode::Esc => text.push('\x1b'),
            KeyCode::Char('g') if k.modifiers.contains(KeyModifiers::CONTROL) => text.push('\x07'),
            KeyCode::Char(c) => text.push(c),
            _ => {}
        }
        if query_done(text.as_bytes(), false, &mut extended) {
            break;
        }
    }
    if text.is_empty() {
        return Err(NO_REPLY.into());
    }
    Ok(text)
}

#[cfg(not(any(unix, windows)))]
fn query_background() -> Result<String, String> {
    Err("skipped (unsupported platform)".into())
}

/// Does `buf` hold a complete DA1 reply (`ESC [ ? … c`)?
fn contains_da1_reply(buf: &[u8]) -> bool {
    let mut i = 0;
    while i + 2 < buf.len() {
        if buf[i] == 0x1b && buf[i + 1] == b'[' && buf[i + 2] == b'?' {
            let rest = &buf[i + 3..];
            if let Some(end) = rest
                .iter()
                .position(|b| !(b.is_ascii_digit() || *b == b';'))
            {
                if rest[end] == b'c' {
                    return true;
                }
            }
        }
        i += 1;
    }
    false
}

/// The colour spec inside an OSC 11 reply (`rgb:…` or `#…`), without the
/// introducer or terminator. `None` when there is no complete reply.
fn osc11_payload(reply: &str) -> Option<String> {
    let start = reply.find("\x1b]11;")? + "\x1b]11;".len();
    let rest = &reply[start..];
    // BEL or ST (ESC \) ends it; a reply cut off before either is truncated.
    let end = rest.find(['\x07', '\x1b'])?;
    Some(rest[..end].to_string())
}

/// Parse a terminal's OSC 11 reply into 8-bit RGB. Accepts the X11 forms
/// terminals actually send: `rgb:R/G/B` with 1–4 hex digits per channel (and
/// `rgba:R/G/B/A`), and `#RGB`, `#RRGGBB`, `#RRRGGGBBB`, `#RRRRGGGGBBBB`.
pub fn parse_osc11_reply(reply: &str) -> Option<(u8, u8, u8)> {
    parse_color_spec(&osc11_payload(reply)?)
}

/// Parse an X11 colour spec (see [`parse_osc11_reply`]).
pub fn parse_color_spec(spec: &str) -> Option<(u8, u8, u8)> {
    let spec = spec.trim();
    if let Some(body) = spec
        .strip_prefix("rgb:")
        .or_else(|| spec.strip_prefix("rgba:"))
    {
        let mut parts = body.split('/');
        let r = scale_hex(parts.next()?)?;
        let g = scale_hex(parts.next()?)?;
        let b = scale_hex(parts.next()?)?;
        return Some((r, g, b));
    }
    if let Some(hex) = spec.strip_prefix('#') {
        if hex.is_empty() || hex.len() % 3 != 0 || hex.len() > 12 {
            return None;
        }
        let n = hex.len() / 3;
        return Some((
            scale_hex(&hex[..n])?,
            scale_hex(&hex[n..2 * n])?,
            scale_hex(&hex[2 * n..])?,
        ));
    }
    None
}

/// Scale a 1–4 digit hex channel to 0..=255 (`f` → 255, `ffff` → 255,
/// `80` → 128).
fn scale_hex(digits: &str) -> Option<u8> {
    if digits.is_empty() || digits.len() > 4 || !digits.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let v = u32::from_str_radix(digits, 16).ok()?;
    let max = (1u32 << (4 * digits.len())) - 1;
    Some(((v * 255 + max / 2) / max) as u8)
}

/// Perceived luminance (Rec. 709 weights on the encoded values), 0.0–1.0.
pub fn luminance((r, g, b): (u8, u8, u8)) -> f64 {
    (0.2126 * r as f64 + 0.7152 * g as f64 + 0.0722 * b as f64) / 255.0
}

/// A background is light when its luminance is above one half.
pub fn is_light(rgb: (u8, u8, u8)) -> bool {
    luminance(rgb) > 0.5
}

/// `COLORFGBG` is `fg;bg` (sometimes `fg;default;bg`); the last field is the
/// background palette index. Indices 7 and 9–15 are the light ones.
fn colorfgbg_is_dark(value: &str) -> Option<bool> {
    let bg = value.split(';').next_back()?.trim().parse::<u8>().ok()?;
    Some(!matches!(bg, 7 | 9..=15))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_reply_names_the_background() {
        let bg = from_reply("\x1b]11;rgb:efef/f1f1/f5f5\x07").unwrap();
        assert!(!bg.dark);
        assert!(matches!(
            bg.source,
            BackgroundSource::Osc11 {
                rgb: (0xef, 0xf1, 0xf5),
                ..
            }
        ));
        assert_eq!(from_reply("\x1b]11;nonsense\x07"), None);
    }

    #[test]
    fn parses_rgb_replies_with_either_terminator() {
        let white = "\x1b]11;rgb:ffff/ffff/ffff\x07";
        assert_eq!(parse_osc11_reply(white), Some((255, 255, 255)));
        let st = "\x1b]11;rgb:1e1e/1e1e/2e2e\x1b\\";
        assert_eq!(parse_osc11_reply(st), Some((30, 30, 46)));
        // Followed by the DA1 reply, as the real query produces.
        let both = "\x1b]11;rgb:0000/0000/0000\x07\x1b[?62;22c";
        assert_eq!(parse_osc11_reply(both), Some((0, 0, 0)));
    }

    #[test]
    fn rgb_channels_of_one_to_four_digits_scale_to_8_bit() {
        assert_eq!(parse_color_spec("rgb:f/0/8"), Some((255, 0, 136)));
        assert_eq!(parse_color_spec("rgb:ff/00/80"), Some((255, 0, 128)));
        assert_eq!(parse_color_spec("rgb:fff/000/800"), Some((255, 0, 128)));
        assert_eq!(parse_color_spec("rgb:ffff/0000/8000"), Some((255, 0, 128)));
        assert_eq!(
            parse_color_spec("rgba:ffff/ffff/ffff/ffff"),
            Some((255, 255, 255))
        );
    }

    #[test]
    fn parses_hash_forms() {
        assert_eq!(parse_color_spec("#ffffff"), Some((255, 255, 255)));
        assert_eq!(parse_color_spec("#1E1E2E"), Some((30, 30, 46)));
        assert_eq!(parse_color_spec("#fff"), Some((255, 255, 255)));
        assert_eq!(parse_color_spec("#ffff00000000"), Some((255, 0, 0)));
        assert_eq!(
            parse_osc11_reply("\x1b]11;#fdf6e3\x07"),
            Some((253, 246, 227))
        );
    }

    #[test]
    fn garbage_and_truncated_replies_are_rejected() {
        for bad in [
            "",
            "\x1b[?62;c",                     // DA1 only: terminal ignored OSC 11
            "\x1b]11;rgb:ffff/ffff",          // truncated, no terminator
            "\x1b]11;rgb:ffff/ffff\x07",      // two channels
            "\x1b]11;rgb:fffff/0/0\x07",      // five digits
            "\x1b]11;rgb:zz/00/00\x07",       // not hex
            "\x1b]11;#ffff\x07",              // not a multiple of three
            "\x1b]11;?\x07",                  // our own query echoed back
            "\x1b]11;white\x07",              // named colour
            "\x1b]10;rgb:ffff/ffff/ffff\x07", // foreground, not background
        ] {
            assert_eq!(parse_osc11_reply(bad), None, "{bad:?}");
        }
    }

    #[test]
    fn luminance_threshold() {
        assert!(is_light((255, 255, 255)));
        assert!(is_light((253, 246, 227)), "solarized light");
        assert!(is_light((200, 200, 200)));
        assert!(!is_light((0, 0, 0)));
        assert!(!is_light((30, 30, 46)), "catppuccin mocha");
        assert!(!is_light((0, 43, 54)), "solarized dark");
        // Mid grey sits on the line and stays dark (strictly greater).
        assert!(!is_light((127, 127, 127)));
        assert!(is_light((129, 129, 129)));
        // Pure blue is dark, pure yellow is light.
        assert!(!is_light((0, 0, 255)));
        assert!(is_light((255, 255, 0)));
    }

    #[test]
    fn da1_reply_detection() {
        assert!(contains_da1_reply(b"\x1b[?62;22c"));
        assert!(contains_da1_reply(b"\x1b]11;rgb:0/0/0\x07\x1b[?1;2c"));
        assert!(!contains_da1_reply(b"\x1b[?62;22"));
        assert!(!contains_da1_reply(b"\x1b]11;rgb:0/0/0\x07"));
    }

    #[test]
    fn the_read_loop_stops_on_da1_and_extends_once_for_a_partial_reply() {
        let mut ext = false;
        // DA1 in: done at once, deadline or not.
        assert!(query_done(
            b"\x1b]11;rgb:0/0/0\x07\x1b[?62c",
            false,
            &mut ext
        ));
        // Before the deadline, a partial reply keeps reading.
        assert!(!query_done(b"\x1b]11;rgb:00", false, &mut ext));
        // Nothing at all by the deadline: give up.
        assert!(query_done(b"", true, &mut ext));
        assert!(!ext);
        // Partial at the deadline: one extension…
        assert!(!query_done(b"\x1b]11;rgb:00", true, &mut ext));
        assert!(ext);
        // …and the partial OSC 11 is not mistaken for an answer.
        assert_eq!(parse_osc11_reply("\x1b]11;rgb:00"), None);
        // …then stop even if still incomplete.
        assert!(query_done(
            b"\x1b]11;rgb:0000/0000/0000\x07\x1b[?6",
            true,
            &mut ext
        ));
    }

    #[test]
    fn colorfgbg_light_and_dark_indices() {
        assert_eq!(colorfgbg_is_dark("15;0"), Some(true));
        assert_eq!(colorfgbg_is_dark("0;15"), Some(false));
        assert_eq!(colorfgbg_is_dark("0;7"), Some(false));
        assert_eq!(colorfgbg_is_dark("15;default;0"), Some(true));
        assert_eq!(colorfgbg_is_dark("15;default"), None);
    }

    #[test]
    fn query_skipped_where_it_cannot_be_answered() {
        assert!(skip_reason_for("linux", false, false).is_some());
        assert!(skip_reason_for("dumb", false, false).is_some());
        assert!(skip_reason_for("xterm-256color", false, false).is_none());
        assert!(skip_reason_for("", false, true).is_some(), "conhost");
        assert!(
            skip_reason_for("", true, true).is_none(),
            "Windows Terminal"
        );
    }
}
