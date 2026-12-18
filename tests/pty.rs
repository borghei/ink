//! End-to-end checks that need a real terminal: ink runs on the slave side
//! of a pseudo-terminal while the test plays the terminal on the master side
//! (answering queries, typing keys, and recording every byte ink writes).
#![cfg(unix)]

use std::io::{Read, Write};
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
use std::os::unix::process::CommandExt;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

/// A scripted terminal: `respond` sees everything ink has written so far and
/// returns bytes to "type" back (query answers or keys), or nothing.
struct Session {
    output: Vec<u8>,
    /// The web links ink handed to the OS to open (see `INK_OPEN_LOG`).
    opened: Vec<String>,
}

/// What the scripted terminal does next: type bytes, or change its size
/// (the kernel then sends ink SIGWINCH).
enum Reply {
    Type(Vec<u8>),
    Resize(u16, u16),
}

fn run_in_pty(
    args: &[&str],
    envs: &[(&str, &str)],
    mut respond: impl FnMut(&[u8], Duration) -> Option<Vec<u8>>,
) -> Session {
    run_in_pty_ctl(args, envs, 100, move |out, t| {
        respond(out, t).map(Reply::Type)
    })
}

fn run_in_pty_ctl(
    args: &[&str],
    envs: &[(&str, &str)],
    width: u16,
    respond: impl FnMut(&[u8], Duration) -> Option<Reply>,
) -> Session {
    run_program_in_pty(env!("CARGO_BIN_EXE_ink"), args, envs, width, respond)
}

fn run_program_in_pty(
    program: &str,
    args: &[&str],
    envs: &[(&str, &str)],
    width: u16,
    mut respond: impl FnMut(&[u8], Duration) -> Option<Reply>,
) -> Session {
    let (mut master, slave) = open_pty(width);
    // An `ink/` directory makes ink use this config instead of the
    // developer's real one.
    let config_home = config_home(QUIET);
    // Links a test follows are written here, never opened in a browser.
    let opened = config_home.path().join("opened-urls");

    let mut cmd = Command::new(program);
    cmd.args(args)
        .env("TERM", "xterm-256color")
        .env("XDG_CONFIG_HOME", config_home.path())
        .env("INK_OPEN_LOG", &opened)
        .env_remove("COLORFGBG")
        .env_remove("TMUX")
        .env_remove("STY")
        .env_remove("NO_COLOR")
        .env_remove("COLORTERM")
        .env_remove("TERM_PROGRAM")
        .env_remove("LC_TERMINAL")
        .env_remove("ITERM_SESSION_ID")
        .env_remove("WT_SESSION")
        .stdin(Stdio::from(slave.try_clone().unwrap()))
        .stdout(Stdio::from(slave.try_clone().unwrap()))
        .stderr(Stdio::from(slave.try_clone().unwrap()));
    for (k, v) in envs {
        cmd.env(k, v);
    }
    // SAFETY: only async-signal-safe libc calls between fork and exec. Gives
    // ink a session whose controlling terminal is the pty, like a shell would.
    unsafe {
        cmd.pre_exec(|| {
            libc::setsid();
            libc::ioctl(0, libc::TIOCSCTTY as _, 0);
            Ok(())
        });
    }
    let mut child = cmd.spawn().expect("spawn ink");
    drop(slave);
    drop(cmd);

    let fd = master.as_raw_fd();
    let start = Instant::now();
    let mut output = Vec::new();
    let mut buf = [0u8; 8192];
    while start.elapsed() < Duration::from_secs(15) {
        match respond(&output, start.elapsed()) {
            Some(Reply::Type(bytes)) => master.write_all(&bytes).unwrap(),
            Some(Reply::Resize(cols, rows)) => {
                let size = libc::winsize {
                    ws_row: rows,
                    ws_col: cols,
                    ws_xpixel: 0,
                    ws_ypixel: 0,
                };
                // SAFETY: a valid fd and a pointer to a live winsize.
                let rc = unsafe { libc::ioctl(fd, libc::TIOCSWINSZ, &size) };
                assert_eq!(rc, 0, "TIOCSWINSZ failed");
            }
            None => {}
        }
        let mut pfd = libc::pollfd {
            fd,
            events: libc::POLLIN,
            revents: 0,
        };
        // SAFETY: one valid pollfd.
        let ready = unsafe { libc::poll(&mut pfd, 1, 50) };
        if ready > 0 {
            match master.read(&mut buf) {
                Ok(0) | Err(_) => break, // EOF / EIO: the slave side closed
                Ok(n) => output.extend_from_slice(&buf[..n]),
            }
        } else if let Ok(Some(_)) = child.try_wait() {
            break;
        }
    }
    let _ = child.kill();
    let _ = child.wait();
    let opened = std::fs::read_to_string(&opened)
        .unwrap_or_default()
        .lines()
        .map(str::to_string)
        .collect();
    Session { output, opened }
}

/// The config every test starts from: no "what's new" notice, which a fresh
/// config directory would otherwise show in the status bar of the first run.
const QUIET: &str = "[behavior]\nupdate_notice = false\n";

/// A config directory for `XDG_CONFIG_HOME`: `<dir>/ink/config.toml` holds
/// `config`.
fn config_home(config: &str) -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir(dir.path().join("ink")).unwrap();
    std::fs::write(dir.path().join("ink/config.toml"), config).unwrap();
    dir
}

fn open_pty(width: u16) -> (std::fs::File, OwnedFd) {
    let (mut m, mut s) = (0, 0);
    let mut size = libc::winsize {
        ws_row: 30,
        ws_col: width,
        ws_xpixel: 0,
        ws_ypixel: 0,
    };
    // SAFETY: out-pointers to two ints and a winsize; null name/termios.
    let rc = unsafe {
        libc::openpty(
            &mut m,
            &mut s,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            &mut size,
        )
    };
    assert_eq!(rc, 0, "openpty failed");
    // SAFETY: openpty returned two fresh descriptors we now own.
    unsafe { (std::fs::File::from_raw_fd(m), OwnedFd::from_raw_fd(s)) }
}

fn contains(hay: &[u8], needle: &[u8]) -> bool {
    hay.windows(needle.len()).any(|w| w == needle)
}

/// Answers the OSC 11 background query (once) with `reply`, as a terminal
/// whose background is that colour would.
fn answer_osc11(reply: &'static [u8]) -> impl FnMut(&[u8], Duration) -> Option<Vec<u8>> {
    let mut answered = false;
    move |out, _| {
        if !answered && contains(out, b"\x1b]11;?") {
            answered = true;
            Some(reply.to_vec())
        } else {
            None
        }
    }
}

#[test]
fn doctor_reports_a_light_background_from_osc_11() {
    let s = run_in_pty(
        &["doctor"],
        &[],
        answer_osc11(b"\x1b]11;rgb:ffff/ffff/ffff\x07\x1b[?62;22c"),
    );
    let text = String::from_utf8_lossy(&s.output);
    assert!(
        text.contains("auto -> light") && text.contains("via OSC 11"),
        "doctor did not report the light background:\n{text}"
    );
}

#[test]
fn doctor_reports_a_dark_background_from_osc_11() {
    let s = run_in_pty(
        &["doctor"],
        &[],
        answer_osc11(b"\x1b]11;#1e1e2e\x1b\\\x1b[?62;22c"),
    );
    let text = String::from_utf8_lossy(&s.output);
    assert!(text.contains("auto -> dark"), "{text}");
}

/// `--theme github` asks the terminal for its background like `auto` does,
/// and picks github-light on a light one.
#[test]
fn the_github_theme_follows_a_light_background() {
    let s = run_in_pty(
        &["--theme", "github", "doctor"],
        &[],
        answer_osc11(b"\x1b]11;rgb:ffff/ffff/ffff\x07\x1b[?62;22c"),
    );
    let text = String::from_utf8_lossy(&s.output);
    assert!(
        text.contains("github -> github-light (from --theme; ") && text.contains("via OSC 11"),
        "{text}"
    );
}

#[test]
fn an_explicit_theme_never_queries_the_terminal() {
    let s = run_in_pty(&["--theme", "dracula", "doctor"], &[], |_, _| None);
    assert!(!contains(&s.output, b"\x1b]11;?"));
    assert!(String::from_utf8_lossy(&s.output).contains("dracula (from --theme)"));
}

/// A background job must not touch the terminal's mode: the kernel would
/// stop it (SIGTTOU) before it printed anything.
#[test]
fn a_background_job_prints_without_querying_the_terminal() {
    let fixture = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/tests/fixtures/terminal_theme.md"
    );
    let s = run_program_in_pty(
        "sh",
        &[
            "-c",
            "set -m; \"$0\" --plain --theme terminal \"$1\" & wait; echo finished",
            env!("CARGO_BIN_EXE_ink"),
            fixture,
        ],
        &[],
        100,
        |_, _| None,
    );
    let text = String::from_utf8_lossy(&s.output);
    assert!(
        text.contains("Terminal theme") && text.contains("finished"),
        "{text}"
    );
    assert!(!contains(&s.output, b"\x1b]11;?"), "{text}");
}

/// Types `start` into an interactive bash, then `fg`, and quits ink once it
/// is up (`$INK` and `$DOC` name the binary and a document).
fn start_in_background_then_fg(start: &str) -> Session {
    let fixture = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/test.md");
    let start = format!("{start}\n");
    let mut osc = answer_osc11(b"\x1b]11;rgb:ffff/ffff/ffff\x07\x1b[?62;22c");
    let mut quit = quit_when_up();
    let mut step = 0;
    run_program_in_pty(
        "bash",
        &["--norc", "--noprofile", "-i"],
        &[
            ("INK", env!("CARGO_BIN_EXE_ink")),
            ("DOC", fixture),
            ("BASH_SILENCE_DEPRECATION_WARNING", "1"),
        ],
        100,
        move |out, t| {
            // ink is gone when it has left the alternate screen, or failed.
            let left = contains(out, b"\x1b[?1049l") || contains(out, b"ink: ");
            let line: &[u8] = match step {
                0 if t > Duration::from_millis(500) => start.as_bytes(),
                1 if t > Duration::from_millis(2500) => b"fg\n",
                2 if left => b"echo rc=$?; exit\n",
                2 => return osc(out, t).or_else(|| quit(out, t)).map(Reply::Type),
                _ => return None,
            };
            step += 1;
            Some(Reply::Type(line.to_vec()))
        },
    )
}

/// `ink README.md &`, then `fg`: the reader waits for the foreground before
/// it touches the terminal, then asks for the background and opens.
#[test]
fn a_reader_started_in_the_background_opens_after_fg() {
    let s = start_in_background_then_fg("\"$INK\" --image-protocol halfblocks \"$DOC\" &");
    let text = String::from_utf8_lossy(&s.output);
    assert!(text.contains("rc=0"), "{text}");
    let query = find(&s.output, b"\x1b]11;?").expect("no background query");
    let up = find(&s.output, b"\x1b[?1049h").expect("reader did not start");
    assert!(query < up);
}

/// Runs the reader in truecolor, sends each of `keys` in turn, a second
/// apart, and answers the nth background query with the nth of `replies`
/// (then not at all). Returns the output and the number of queries.
fn with_background_replies(
    args: &[&str],
    keys: &[&'static [u8]],
    replies: &[&'static [u8]],
) -> (Session, usize) {
    const QUERY: &[u8] = b"\x1b]11;?";
    let count = |out: &[u8]| out.windows(QUERY.len()).filter(|w| *w == QUERY).count();
    let fixture = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/tests/fixtures/terminal_theme.md"
    );
    let mut args = args.to_vec();
    args.extend(["--image-protocol", "halfblocks", fixture]);
    let mut keys = keys.iter();
    let mut replies = replies.iter();
    let mut answered = 0;
    let mut up_at = None;
    let mut sent = 0;
    let s = run_in_pty(&args, &[("COLORTERM", "truecolor")], |out, t| {
        if count(out) > answered {
            answered += 1;
            if let Some(reply) = replies.next() {
                return Some(reply.to_vec());
            }
        }
        if up_at.is_none() && contains(out, b"\x1b[?1049h") {
            up_at = Some(t);
        }
        if t > up_at? + Duration::from_secs(1) * (sent + 1) {
            sent += 1;
            return Some(keys.next().copied().unwrap_or(b"q").to_vec());
        }
        None
    });
    assert!(contains(&s.output, b"\x1b[?1049l"), "reader did not exit");
    let queries = count(&s.output);
    (s, queries)
}

const DARK_REPLY: &[u8] = b"\x1b]11;rgb:1e1e/1e1e/2e2e\x07\x1b[?62;22c";
const LIGHT_REPLY: &[u8] = b"\x1b]11;rgb:efef/f1f1/f5f5\x07\x1b[?62;22c";
const FOCUS_IN: &[u8] = b"\x1b[I";
const FOCUS_OUT: &[u8] = b"\x1b[O";
/// The `terminal` theme's row stripe on those two backgrounds.
const DARK_STRIPE: &[u8] = b"48;2;44;44;59m";
const LIGHT_STRIPE: &[u8] = b"48;2;225;227;230m";

/// The terminal switched from dark to light while ink was open: back in the
/// window, ink asks again and redraws.
#[test]
fn coming_back_to_the_window_picks_up_a_new_background() {
    let (s, queries) = with_background_replies(
        &["--theme", "terminal"],
        &[FOCUS_OUT, FOCUS_IN],
        &[DARK_REPLY, LIGHT_REPLY],
    );
    assert_eq!(queries, 2);
    let focus_off = find(&s.output, b"\x1b[?1004l").expect("focus reporting left on");
    assert!(find(&s.output, b"\x1b[?1004h").expect("no focus reporting") < focus_off);
    let dark = find(&s.output, DARK_STRIPE).expect("no dark stripe");
    let light = find(&s.output, LIGHT_STRIPE).expect("no light stripe");
    assert!(dark < light);
}

/// Quitting right after coming back to the window: the answer is still on
/// its way, and must not end up on the shell's command line.
#[test]
fn an_answer_after_quitting_is_not_typed_into_the_shell() {
    const QUERY: &[u8] = b"\x1b]11;?";
    let fixture = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/test.md");
    let mut first = answer_osc11(DARK_REPLY);
    let (mut back, mut asked, mut replied) = (false, None, false);
    let s = run_program_in_pty(
        "sh",
        &[
            "-c",
            "\"$0\" --theme terminal --image-protocol halfblocks \"$1\"; echo left; sleep 1",
            env!("CARGO_BIN_EXE_ink"),
            fixture,
        ],
        &[],
        100,
        |out, t| {
            if let Some(reply) = first(out, t) {
                return Some(Reply::Type(reply));
            }
            if !back && t > Duration::from_millis(1500) && contains(out, b"\x1b[?1049h") {
                back = true;
                return Some(Reply::Type([FOCUS_IN, b"q"].concat()));
            }
            let queries = out.windows(QUERY.len()).filter(|w| *w == QUERY).count();
            if queries == 2 && asked.is_none() {
                asked = Some(t);
            }
            if !replied && t > asked? + Duration::from_millis(200) {
                replied = true;
                return Some(Reply::Type(LIGHT_REPLY.to_vec()));
            }
            None
        },
    );
    let text = String::from_utf8_lossy(&s.output);
    assert!(replied && text.contains("left"), "{text}");
    assert!(!text.contains("rgb:"), "{text}");
}

/// A theme with fixed colours has no use for the background, and a terminal
/// that did not answer is not made to time out again on every focus.
#[test]
fn coming_back_to_the_window_asks_only_when_it_can_help() {
    let (_, queries) = with_background_replies(&["--theme", "dracula"], &[FOCUS_IN], &[]);
    assert_eq!(queries, 0);
    let twice = [FOCUS_IN, FOCUS_IN];
    let (_, queries) = with_background_replies(&["--theme", "terminal"], &twice, &[]);
    assert_eq!(queries, 1);
    // Answered at startup, then went quiet: one more question, not one each.
    let (_, queries) = with_background_replies(&["--theme", "terminal"], &twice, &[DARK_REPLY]);
    assert_eq!(queries, 2);
}

/// `solarized` never asks; moving on to `terminal` in the picker does.
#[test]
fn the_theme_picker_asks_for_the_background_when_a_theme_needs_it() {
    let (s, queries) = with_background_replies(
        &["--theme", "solarized"],
        &[b"T", b"j", b"\r"],
        &[LIGHT_REPLY],
    );
    assert_eq!(queries, 1);
    assert!(contains(&s.output, LIGHT_STRIPE), "no stripe");
}

/// `cat README.md | ink`: the document is on stdin, the keys come from the
/// terminal. On macOS they never arrived, and `q` did nothing.
#[test]
fn a_piped_document_still_takes_keys() {
    for start in [
        "cat \"$1\" | \"$0\" --image-protocol halfblocks",
        "\"$0\" --image-protocol halfblocks \"$1\" < /dev/null",
        "\"$0\" \"${1%/*}\" < /dev/null", // the file browser
    ] {
        let fixture = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/test.md");
        let mut quit = quit_when_up();
        let s = run_program_in_pty(
            "sh",
            &[
                "-c",
                &format!("{start}; echo rc=$?"),
                env!("CARGO_BIN_EXE_ink"),
                fixture,
            ],
            &[],
            100,
            |out, t| quit(out, t).map(Reply::Type),
        );
        let text = String::from_utf8_lossy(&s.output);
        assert!(text.contains("rc=0"), "{start}: did not quit: {text}");
    }
}

/// The same, started in the background. The command writing the document
/// gets to finish there.
#[test]
fn a_piped_reader_started_in_the_background_opens_after_fg() {
    let s = start_in_background_then_fg(concat!(
        "{ sleep 1; cat \"$DOC\"; printf 'pro%s\\n' duced > /dev/tty; }",
        " | \"$INK\" --image-protocol halfblocks &"
    ));
    let text = String::from_utf8_lossy(&s.output);
    assert!(text.contains("rc=0"), "{text}");
    assert!(contains(&s.output, b"\x1b[?1049h"), "{text}");
    // Waiting for `fg` did not hold up the command writing the document.
    let produced = text.find("produced").expect("the pipe was stopped");
    assert!(produced < text.find("fg\r\n").unwrap(), "{text}");
}

#[test]
fn the_reader_uses_the_light_theme_and_leaves_no_reply_on_screen() {
    let mut osc = answer_osc11(b"\x1b]11;rgb:ffff/ffff/ffff\x07\x1b[?62;22c");
    let mut last_q = Duration::ZERO;
    let s = run_in_pty(
        &[
            "--image-protocol",
            "halfblocks",
            concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/test.md"),
        ],
        &[("COLORTERM", "truecolor")],
        |out, t| {
            if let Some(r) = osc(out, t) {
                return Some(r);
            }
            // Quit once the reader is up; repeat in case a slow start lost it.
            if contains(out, b"\x1b[?1049h") && t > last_q + Duration::from_millis(500) {
                last_q = t;
                return Some(b"q".to_vec());
            }
            None
        },
    );
    // The light theme's white background is painted…
    assert!(contains(&s.output, b"48;2;255;255;255"));
    // …and the reply was consumed, never echoed or drawn.
    assert!(!contains(&s.output, b"rgb:ffff"));
    // The terminal is handed back: alternate screen left.
    let tail =
        String::from_utf8_lossy(&s.output[s.output.len().saturating_sub(400)..]).into_owned();
    assert!(contains(&s.output, b"\x1b[?1049l"), "{tail:?}");
}

#[test]
fn a_reply_that_arrives_after_300_ms_is_still_consumed() {
    // A slow link nobody flags as SSH (docker exec, mosh, serial): the
    // answer comes 300 ms after the query. The query must still read it —
    // the light theme proves it was parsed — so it is never drawn or typed.
    let fixture = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/test.md");
    let mut asked_at: Option<Duration> = None;
    let mut answered = false;
    let mut quit = quit_when_up();
    let s = run_in_pty(
        &["--image-protocol", "halfblocks", fixture],
        &[("COLORTERM", "truecolor")],
        |out, t| {
            if asked_at.is_none() && contains(out, b"\x1b]11;?") {
                asked_at = Some(t);
            }
            match asked_at {
                Some(at) if !answered && t >= at + Duration::from_millis(300) => {
                    answered = true;
                    Some(b"\x1b]11;rgb:ffff/ffff/ffff\x07\x1b[?62;22c".to_vec())
                }
                _ => quit(out, t),
            }
        },
    );
    assert!(answered, "ink never asked");
    assert!(contains(&s.output, b"48;2;255;255;255"), "reply not used");
    assert!(!contains(&s.output, b"rgb:ffff"), "reply echoed");
    assert!(contains(&s.output, b"\x1b[?1049l"), "reader did not exit");
}

#[test]
fn list_themes_never_queries_the_terminal() {
    let s = run_in_pty(&["--list-themes"], &[], |_, _| None);
    assert!(String::from_utf8_lossy(&s.output).contains("dracula"));
    assert!(!contains(&s.output, b"\x1b]11;?"), "OSC 11 query written");
    assert!(!contains(&s.output, b"\x1b[c"), "DA1 query written");
}

/// Quits the reader (`q`) once it has entered the alternate screen, retrying
/// in case a slow start swallowed the key.
fn quit_when_up() -> impl FnMut(&[u8], Duration) -> Option<Vec<u8>> {
    let mut last = Duration::ZERO;
    move |out, t| {
        if contains(out, b"\x1b[?1049h") && t > last + Duration::from_millis(500) {
            last = t;
            Some(b"q".to_vec())
        } else {
            None
        }
    }
}

const MOUSE_ON: [&[u8]; 3] = [b"\x1b[?1000h", b"\x1b[?1002h", b"\x1b[?1006h"];

#[test]
fn no_mouse_never_enables_mouse_reporting() {
    let fixture = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/test.md");
    // Control: by default the reader does capture the mouse.
    let s = run_in_pty(
        &["--theme", "dark", "--image-protocol", "halfblocks", fixture],
        &[],
        quit_when_up(),
    );
    assert!(MOUSE_ON.iter().all(|seq| contains(&s.output, seq)));

    let s = run_in_pty(
        &[
            "--no-mouse",
            "--theme",
            "dark",
            "--image-protocol",
            "halfblocks",
            fixture,
        ],
        &[],
        quit_when_up(),
    );
    assert!(contains(&s.output, b"\x1b[?1049l"), "reader did not exit");
    for seq in MOUSE_ON {
        assert!(
            !contains(&s.output, seq),
            "{:?} was written",
            String::from_utf8_lossy(seq)
        );
    }
}

#[test]
fn no_mouse_also_applies_to_the_file_browser() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("a.md"), "# a\n").unwrap();
    let path = dir.path().to_str().unwrap();
    let s = run_in_pty(
        &["--no-mouse", "--theme", "dark", path],
        &[],
        quit_when_up(),
    );
    assert!(contains(&s.output, b"\x1b[?1049l"), "browser did not exit");
    for seq in MOUSE_ON {
        assert!(!contains(&s.output, seq));
    }
}

/// Where `needle` first starts in `hay`.
fn find(hay: &[u8], needle: &[u8]) -> Option<usize> {
    hay.windows(needle.len()).position(|w| w == needle)
}

const TITLE_PUSH: &[u8] = b"\x1b[22;0t";
const TITLE_POP: &[u8] = b"\x1b[23;0t";

/// The reader names the file in the terminal's title, between saving the
/// terminal's own title and putting it back on exit.
#[test]
fn the_reader_puts_the_file_name_in_the_title() {
    let fixture = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/test.md");
    let s = run_in_pty(
        &["--theme", "dark", "--image-protocol", "halfblocks", fixture],
        &[],
        quit_when_up(),
    );
    let push = find(&s.output, TITLE_PUSH).expect("title not saved");
    let title = find(&s.output, "\x1b]0;test.md — ink\x07".as_bytes()).expect("no title");
    let pop = find(&s.output, TITLE_POP).expect("title not restored");
    assert!(push < title && title < pop, "{push} {title} {pop}");
}

#[test]
fn the_file_browser_puts_the_directory_in_the_title() {
    let dir = tempfile::tempdir().unwrap();
    let docs = dir.path().join("my-notes");
    std::fs::create_dir(&docs).unwrap();
    std::fs::write(docs.join("a.md"), "# a\n").unwrap();
    let s = run_in_pty(
        &["--theme", "dark", docs.to_str().unwrap()],
        &[],
        quit_when_up(),
    );
    assert!(contains(&s.output, "\x1b]0;my-notes/ — ink\x07".as_bytes()));
    assert!(contains(&s.output, TITLE_POP));
}

/// Any extended (256 / 24-bit) colour selection in the output?
/// The parameter lists of every SGR (`CSI … m`) sequence in the output.
fn sgr_params(out: &[u8]) -> Vec<Vec<u16>> {
    let text = String::from_utf8_lossy(out);
    text.split("\x1b[")
        .skip(1)
        .filter_map(|seq| {
            let end = seq.find(|c: char| !(c.is_ascii_digit() || c == ';'))?;
            if !seq[end..].starts_with('m') {
                return None;
            }
            Some(
                seq[..end]
                    .split(';')
                    .filter_map(|p| p.parse().ok())
                    .collect(),
            )
        })
        .collect()
}

/// Any 24-bit colour, or a 256-palette colour beyond the 16 ANSI ones?
/// (crossterm writes even the named colours as `38;5;0`–`38;5;15`, which
/// select the terminal's own ANSI palette entries.)
fn has_extended_colour(out: &[u8]) -> bool {
    sgr_params(out).iter().any(|p| {
        p.windows(3)
            .any(|w| matches!(w[0], 38 | 48) && (w[1] == 2 || (w[1] == 5 && w[2] >= 16)))
    })
}

/// Any SGR foreground/background colour at all (other than the 39/49
/// "default colour" resets)?
fn has_any_colour(out: &[u8]) -> bool {
    sgr_params(out)
        .iter()
        .flatten()
        .any(|p| matches!(p, 30..=38 | 40..=48 | 90..=97 | 100..=107))
}

#[test]
fn colour_never_draws_the_reader_with_attributes_only() {
    let fixture = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/test.md");
    let mut step = 0;
    let s = run_in_pty(
        &[
            "--color=never",
            "--theme",
            "dark",
            "--image-protocol",
            "halfblocks",
            fixture,
        ],
        &[("COLORTERM", "truecolor")],
        |out, t| {
            // Once up: select the current line (V), then leave (Esc, q).
            let up = contains(out, b"\x1b[?1049h");
            let keys: &[u8] = match step {
                0 if up => b"V",
                1 if t > Duration::from_millis(1200) => b"j",
                2 if t > Duration::from_millis(1600) => b"\x1b",
                3 if t > Duration::from_millis(2000) => b"q",
                _ => return None,
            };
            step += 1;
            Some(keys.to_vec())
        },
    );
    assert!(contains(&s.output, b"\x1b[?1049l"), "reader did not exit");
    assert!(!has_any_colour(&s.output), "colour escapes were written");
    // The selection is still visible: reverse video.
    assert!(
        contains(&s.output, b"\x1b[7m"),
        "no reverse-video selection"
    );
}

#[test]
fn a_16_colour_terminal_gets_only_ansi_colours() {
    let fixture = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/test.md");
    let s = run_in_pty(
        &["--theme", "dark", "--image-protocol", "halfblocks", fixture],
        &[("TERM", "xterm")],
        quit_when_up(),
    );
    assert!(
        contains(&s.output, b"\x1b[?1049l"),
        "reader did not exit: {:?}",
        String::from_utf8_lossy(&s.output[s.output.len().saturating_sub(600)..])
    );
    assert!(has_any_colour(&s.output), "expected ANSI colours");
    assert!(
        !has_extended_colour(&s.output),
        "256/24-bit colour on TERM=xterm"
    );
}

/// Time from launch until the reader enters the alternate screen, on a
/// terminal that answers no queries at all.
fn startup_time(envs: &[(&str, &str)]) -> Duration {
    let fixture = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/test.md");
    let mut up_at = None;
    let mut quit = quit_when_up();
    run_in_pty(&["--theme", "dark", fixture], envs, |out, t| {
        if up_at.is_none() && contains(out, b"\x1b[?1049h") {
            up_at = Some(t);
        }
        quit(out, t)
    });
    up_at.expect("reader never started")
}

#[test]
fn terminals_without_graphics_skip_the_image_query() {
    // Terminal.app never answers the graphics probe; asking would stall
    // startup for the probe's full ~2 s timeout.
    let t = startup_time(&[("TERM_PROGRAM", "Apple_Terminal")]);
    assert!(t < Duration::from_millis(1500), "startup took {t:?}");
    let t = startup_time(&[("TERM", "linux")]);
    assert!(t < Duration::from_millis(1500), "startup took {t:?}");
}

#[test]
fn ascii_mode_reader_and_overlays_write_only_7_bit_bytes() {
    let fixture = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/ascii.md");
    let mut step = 0;
    let s = run_in_pty(
        &[
            "--ascii",
            "--color=never",
            "--theme",
            "dark",
            "--image-protocol",
            "halfblocks",
            fixture,
        ],
        &[],
        |out, t| {
            // Once up: table of contents, help overlay, close help, quit.
            let up = contains(out, b"\x1b[?1049h");
            let keys: &[u8] = match step {
                0 if up => b"t",
                1 if t > Duration::from_millis(1200) => b"?",
                2 if t > Duration::from_millis(1600) => b"x",
                // Close the TOC, then quit (repeated until it takes).
                n if n >= 3 && t > Duration::from_millis(2000 + 400 * (n as u64 - 3)) => {
                    if n == 3 {
                        b"t"
                    } else {
                        b"q"
                    }
                }
                _ => return None,
            };
            step += 1;
            Some(keys.to_vec())
        },
    );
    let text = String::from_utf8_lossy(&s.output);
    assert!(text.contains("Contents") && text.contains("Keys"), "{text}");
    assert!(contains(&s.output, b"\x1b[?1049l"), "reader did not exit");
    assert!(s.output.is_ascii(), "non-ASCII output: {text}");
}

type Marks = std::rc::Rc<std::cell::RefCell<Vec<usize>>>;

/// Once the reader is up, types each step 400 ms apart, then quits (`q`,
/// repeated until it takes). `marks` records how much output there was when
/// each step went out, so a test can tell what was drawn before and after.
fn type_steps(steps: Vec<Vec<u8>>, marks: Marks) -> impl FnMut(&[u8], Duration) -> Option<Vec<u8>> {
    let steps = steps.into_iter().map(Reply::Type).collect();
    let mut ctl = control_steps(steps, marks);
    move |out, t| match ctl(out, t)? {
        Reply::Type(bytes) => Some(bytes),
        Reply::Resize(..) => unreachable!(),
    }
}

/// [`type_steps`] with resizes among the steps.
fn control_steps(steps: Vec<Reply>, marks: Marks) -> impl FnMut(&[u8], Duration) -> Option<Reply> {
    let mut steps = steps.into_iter().map(Some).collect::<Vec<_>>();
    let mut up_at = None;
    let mut sent = 0;
    let mut last_q = Duration::ZERO;
    move |out, t| {
        if up_at.is_none() && contains(out, b"\x1b[?1049h") {
            up_at = Some(t);
        }
        let due = up_at? + Duration::from_millis(700 + 400 * sent as u64);
        if t < due {
            return None;
        }
        if sent < steps.len() {
            sent += 1;
            marks.borrow_mut().push(out.len());
            return steps[sent - 1].take();
        }
        if t > last_q + Duration::from_millis(500) {
            last_q = t;
            return Some(Reply::Type(b"q".to_vec()));
        }
        None
    }
}

/// A document whose first line links to a heading far below the first
/// screen. On the 100x30 test terminal the link text "go to target" is drawn
/// on row 2, columns 15-26 (1-based).
fn long_doc_with_anchor_link() -> tempfile::NamedTempFile {
    let mut doc = String::from("Start here: [go to target](#target-heading) then more.\n\n");
    for i in 0..60 {
        doc.push_str(&format!("filler {i}\n\n"));
    }
    doc.push_str("## Target heading\n\nXYZZY ARRIVED\n");
    let file = tempfile::Builder::new().suffix(".md").tempfile().unwrap();
    std::fs::write(file.path(), doc).unwrap();
    file
}

fn reader_args(path: &std::path::Path) -> Vec<String> {
    [
        "--color=never",
        "--theme",
        "dark",
        "--image-protocol",
        "halfblocks",
        "--no-images",
        path.to_str().unwrap(),
    ]
    .iter()
    .map(|s| s.to_string())
    .collect()
}

#[test]
fn explicit_width_is_honored_on_a_wide_terminal() {
    let doc = tempfile::Builder::new().suffix(".md").tempfile().unwrap();
    std::fs::write(doc.path(), "x".repeat(600)).unwrap();
    for (width, expected) in [
        (None, 120),
        (Some("full"), 196),
        (Some("120"), 120),
        (Some("140"), 140),
        (Some("1000"), 196),
    ] {
        let mut args = reader_args(doc.path());
        if let Some(width) = width {
            args.extend(["-w".into(), width.into()]);
        }
        let args: Vec<&str> = args.iter().map(String::as_str).collect();
        let s = run_in_pty_ctl(&args, &[], 200, control_steps(Vec::new(), Marks::default()));
        assert!(contains(&s.output, b"\x1b[?1049l"), "reader did not exit");
        assert!(
            contains(&s.output, "x".repeat(expected).as_bytes()),
            "{width:?}"
        );
        assert!(
            !contains(&s.output, "x".repeat(expected + 1).as_bytes()),
            "{width:?}"
        );
    }
}

#[test]
fn the_toc_takes_focus_filters_and_jumps() {
    let doc = long_doc_with_anchor_link();
    let marks = Marks::default();
    let steps = vec![b"o".to_vec(), b"/targ".to_vec(), b"\r".to_vec()];
    let args = reader_args(doc.path());
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    let s = run_in_pty(&args, &[], type_steps(steps, Marks::clone(&marks)));
    let marks = marks.borrow();
    assert_eq!(marks.len(), 3, "steps not all sent");
    let before = &s.output[..marks[2]];
    let after = &s.output[marks[2]..];
    // Focused: the sidebar opened and its key reminder (the filtering one,
    // after `/`) replaced the status bar.
    let text = String::from_utf8_lossy(before);
    assert!(
        shown_between(&s.output, marks[0], marks[2], "Contents"),
        "sidebar did not open"
    );
    assert!(
        shown_between(&s.output, marks[1], marks[2], "type to filter"),
        "no TOC key reminder: {text}"
    );
    // The cursor is reverse video, which reads without colour.
    assert!(contains(before, b"7m"), "no reverse-video cursor");
    assert!(!contains(before, b"ARRIVED"));
    // Enter jumped to the heading.
    assert!(contains(after, b"ARRIVED"), "did not jump");
    assert!(contains(&s.output, b"\x1b[?1049l"), "reader did not exit");
}

// Regression: focusing the TOC and then shrinking the window to 40 columns
// or fewer hid the sidebar but left it focused, so keys drove an invisible
// cursor and the status bar kept the TOC's key reminder.
#[test]
fn shrinking_the_window_gives_focus_back_to_the_document() {
    let doc = long_doc_with_anchor_link();
    let marks = Marks::default();
    let steps = vec![
        Reply::Type(b"o".to_vec()),
        Reply::Resize(38, 30),
        Reply::Type(b"j".to_vec()),
    ];
    let args = reader_args(doc.path());
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    let s = run_in_pty_ctl(&args, &[], 100, control_steps(steps, Marks::clone(&marks)));
    let marks = marks.borrow();
    assert_eq!(marks.len(), 3, "steps not all sent");
    let focused = String::from_utf8_lossy(&s.output[marks[0]..marks[1]]);
    assert!(focused.contains("j/k"), "TOC never took focus");
    // After the resize the sidebar is gone and so is its key reminder.
    let resized = String::from_utf8_lossy(&s.output[marks[1]..marks[2]]);
    assert!(resized.contains("filler"), "no redraw after the resize");
    assert!(!resized.contains("j/k"), "TOC hints survived: {resized}");
    assert!(resized.contains("search"), "no document key reminder");
    // `j` scrolls the document (its lines are redrawn one row up) instead
    // of moving a hidden TOC cursor (which redraws nothing).
    let after = String::from_utf8_lossy(&s.output[marks[2]..]);
    assert!(after.contains("filler"), "j did not scroll the document");
    assert!(contains(&s.output, b"\x1b[?1049l"), "reader did not exit");
}

#[test]
fn the_focused_toc_writes_only_7_bit_bytes_in_ascii_mode() {
    let fixture = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/ascii.md");
    let mut args = reader_args(std::path::Path::new(fixture));
    args.insert(0, "--ascii".into());
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    // Focus, fold the first heading, filter, clear the filter.
    let steps = vec![
        b"o".to_vec(),
        b"h".to_vec(),
        b"/a".to_vec(),
        b"\x1b".to_vec(),
    ];
    let s = run_in_pty(&args, &[], type_steps(steps, Marks::default()));
    let text = String::from_utf8_lossy(&s.output);
    assert!(text.contains("Contents") && text.contains("fold"), "{text}");
    assert!(contains(&s.output, b"\x1b[?1049l"), "reader did not exit");
    assert!(s.output.is_ascii(), "non-ASCII output: {text}");
}

/// An SGR mouse report: `btn` 0 = left press, 32 = left drag; `press`
/// false = release. Columns and rows are 1-based.
fn mouse(btn: u8, col: u16, row: u16, press: bool) -> Vec<u8> {
    let end = if press { 'M' } else { 'm' };
    format!("\x1b[<{btn};{col};{row}{end}").into_bytes()
}

/// A config directory whose clipboard route is OSC 52 only, so a test that
/// copies never touches the machine's real clipboard.
fn osc52_only_config() -> tempfile::TempDir {
    config_home(&format!("{QUIET}clipboard = \"osc52\"\n"))
}

/// Runs the reader on the long anchor-link document with mouse capture on,
/// sends `gesture` once it is up, and returns the output from before and
/// after it.
fn after_gesture(gesture: Vec<u8>) -> (Vec<u8>, Vec<u8>) {
    let doc = long_doc_with_anchor_link();
    let config = osc52_only_config();
    let marks = Marks::default();
    let args = reader_args(doc.path());
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    let s = run_in_pty(
        &args,
        &[("XDG_CONFIG_HOME", config.path().to_str().unwrap())],
        type_steps(vec![gesture], Marks::clone(&marks)),
    );
    assert!(contains(&s.output, b"\x1b[?1049l"), "reader did not exit");
    let at = *marks.borrow().first().expect("gesture not sent");
    (s.output[..at].to_vec(), s.output[at..].to_vec())
}

#[test]
fn a_click_on_an_anchor_link_follows_it() {
    // "go to target" is on row 2, columns 15-26.
    let mut click = mouse(0, 18, 2, true);
    click.extend(mouse(0, 18, 2, false));
    let (before, after) = after_gesture(click);
    assert!(!contains(&before, b"ARRIVED"));
    assert!(
        contains(&after, b"ARRIVED"),
        "the click did not follow the link"
    );
    assert!(!contains(&after, b"\x1b]52;"), "a click copied something");
}

#[test]
fn a_drag_across_a_link_selects_and_copies_instead_of_following() {
    let mut drag = mouse(0, 15, 2, true);
    drag.extend(mouse(32, 20, 2, true));
    drag.extend(mouse(32, 26, 2, true));
    drag.extend(mouse(0, 26, 2, false));
    let (_, after) = after_gesture(drag);
    // "go to target" as OSC 52 base64.
    assert!(
        contains(&after, b"\x1b]52;c;Z28gdG8gdGFyZ2V0\x07"),
        "no OSC 52 copy of the selection: {:?}",
        String::from_utf8_lossy(&after)
    );
    assert!(!contains(&after, b"ARRIVED"), "the drag followed the link");
}

/// Moving the pointer (no button held) while the link hints are up leaves
/// them up: the hint letter typed next still follows its link.
#[test]
fn a_mouse_move_does_not_close_the_link_hints() {
    let doc = long_doc_with_anchor_link();
    let config = osc52_only_config();
    let marks = Marks::default();
    let args = reader_args(doc.path());
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    let mut moves = Vec::new();
    for col in 40..46 {
        moves.extend(mouse(35, col, 10, true));
    }
    let s = run_in_pty(
        &args,
        &[("XDG_CONFIG_HOME", config.path().to_str().unwrap())],
        type_steps(
            vec![b"f".to_vec(), moves, b"a".to_vec()],
            Marks::clone(&marks),
        ),
    );
    assert!(contains(&s.output, b"\x1b[?1049l"), "reader did not exit");
    let at = *marks.borrow().first().expect("f not sent");
    assert!(!contains(&s.output[..at], b"ARRIVED"));
    assert!(
        contains(&s.output[at..], b"ARRIVED"),
        "the hint letter after a mouse move did not follow the link"
    );
}

/// A click that arrives together with the key that hides the sidebar lands
/// where the document is drawn after the sidebar has gone: queued input is
/// handled before drawing, but not a mouse action after the layout moved.
#[test]
fn a_click_queued_behind_closing_the_sidebar_hits_the_moved_document() {
    let doc = long_doc_with_anchor_link();
    let config = osc52_only_config();
    // "go to target" is on row 2, columns 15-26, once the sidebar is gone.
    let mut keys = b"t".to_vec();
    keys.extend(mouse(0, 18, 2, true));
    keys.extend(mouse(0, 18, 2, false));
    let (out, m) = run_steps(
        &["--toc"],
        &[doc.path()],
        &[("XDG_CONFIG_HOME", config.path().to_str().unwrap())],
        vec![Reply::Type(keys)],
    );
    assert!(!contains(&out[..m[0]], b"ARRIVED"));
    assert!(
        contains(&out[m[0]..], b"ARRIVED"),
        "the click was read against the layout with the sidebar"
    );
}

#[test]
fn a_click_off_any_link_does_nothing() {
    let mut click = mouse(0, 6, 2, true);
    click.extend(mouse(0, 6, 2, false));
    let (_, after) = after_gesture(click);
    assert!(!contains(&after, b"ARRIVED"));
    assert!(!contains(&after, b"\x1b]52;"));
}

// Issue #35: a link inside a table cell had no destination, so the `f`
// overlay never offered it.
#[test]
fn the_link_hint_overlay_lists_a_link_inside_a_table() {
    let doc = tempfile::Builder::new().suffix(".md").tempfile().unwrap();
    std::fs::write(
        doc.path(),
        "| Doc | What |\n|-----|------|\n\
         | [Install](https://e.com/table-only-target) | Every install route |\n",
    )
    .unwrap();
    let marks = Marks::default();
    let args = reader_args(doc.path());
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    let s = run_in_pty(
        &args,
        &[],
        type_steps(vec![b"f".to_vec()], Marks::clone(&marks)),
    );
    assert!(contains(&s.output, b"\x1b[?1049l"), "reader did not exit");
    let at = *marks.borrow().first().expect("f not sent");
    assert!(!contains(&s.output[..at], b"table-only-target"));
    let after = String::from_utf8_lossy(&s.output[at..]);
    assert!(
        shown_between(&s.output, at, s.output.len(), "Follow link"),
        "no hint overlay: {after}"
    );
    assert!(
        shown_between(
            &s.output,
            at,
            s.output.len(),
            "https://e.com/table-only-target"
        ),
        "table link missing from the overlay: {after}"
    );
}

// Issue #65: a click follows any link on screen, but only 26 letters exist,
// so the 27th distinct link on a tall screen was silently left out of `f`.
// The reader now says how many have no letter.
#[test]
fn the_link_hint_overlay_says_when_links_are_left_without_a_letter() {
    let mut body = String::new();
    for i in 0..40 {
        body.push_str(&format!("- [item {i}](https://e.com/{i})\n"));
    }
    let doc = md_file(&body);
    // Esc closes the hints: the `q` that ends the run would otherwise pick
    // the link lettered `q`.
    let marks = Marks::default();
    let args = reader_args(doc.path());
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    let s = run_in_pty(
        &args,
        &[],
        type_steps(vec![b"f".to_vec(), b"\x1b".to_vec()], Marks::clone(&marks)),
    );
    let m = marks.borrow();
    assert_eq!(m.len(), 2, "steps not all sent");
    let after = String::from_utf8_lossy(&s.output[m[0]..m[1]]);
    assert!(
        shown_between(&s.output, m[0], m[1], "Follow link"),
        "no hint overlay: {after}"
    );
    assert!(
        shown_between(&s.output, m[0], m[1], "has no letter"),
        "nothing said about the unlabeled links: {after}"
    );
    assert_eq!(s.opened, Vec::<String>::new(), "a link was followed");
}

/// Whether `needle` was on the screen at the end of any frame drawn between
/// output offsets `from` and `to`. ratatui writes only the cells that
/// changed, skipping the rest with cursor moves, so text on the terminal is
/// not always one run of bytes in the output ("to filter" can be written as
/// "to", a move, "filter" when the cell between held a space already).
/// The output is replayed onto a grid (cursor moves, erases and text;
/// styles ignored) and each frame, which ratatui ends by hiding the cursor,
/// is checked as the screen shows it.
fn shown_between(out: &[u8], from: usize, to: usize, needle: &str) -> bool {
    let text = String::from_utf8_lossy(&out[..to.min(out.len())]);
    let (rows, cols) = (80, 400);
    let mut grid = vec![vec![' '; cols]; rows];
    let (mut r, mut c) = (0usize, 0usize);
    let shows = |grid: &Vec<Vec<char>>| {
        grid.iter()
            .any(|row| row.iter().collect::<String>().contains(needle))
    };
    let mut chars = text.char_indices().peekable();
    while let Some((at, ch)) = chars.next() {
        match ch {
            '\x1b' => match chars.next() {
                Some((_, '[')) => {
                    let mut params = String::new();
                    let mut fin = ' ';
                    for (_, p) in chars.by_ref() {
                        if ('\x40'..='\x7e').contains(&p) {
                            fin = p;
                            break;
                        }
                        params.push(p);
                    }
                    let nums: Vec<usize> = params
                        .trim_start_matches(['?', '<', '>', '='])
                        .split(';')
                        .map(|n| n.parse().unwrap_or(0))
                        .collect();
                    let n = |i: usize| nums.get(i).copied().filter(|&v| v > 0).unwrap_or(1);
                    match fin {
                        'H' | 'f' => (r, c) = ((n(0) - 1).min(rows - 1), (n(1) - 1).min(cols - 1)),
                        'C' => c = (c + n(0)).min(cols - 1),
                        'D' => c = c.saturating_sub(n(0)),
                        'A' => r = r.saturating_sub(n(0)),
                        'B' => r = (r + n(0)).min(rows - 1),
                        'G' => c = (n(0) - 1).min(cols - 1),
                        'J' => grid.iter_mut().for_each(|row| row.fill(' ')),
                        'K' => grid[r][c..].fill(' '),
                        'l' if params == "?25" && at >= from && shows(&grid) => return true,
                        _ => {}
                    }
                }
                // OSC (title, hyperlink, clipboard): up to BEL or ST.
                Some((_, ']')) => {
                    while let Some((_, p)) = chars.next() {
                        if p == '\x07' || (p == '\x1b' && chars.next().is_some()) {
                            break;
                        }
                    }
                }
                Some((_, '(' | ')')) => {
                    chars.next();
                }
                _ => {}
            },
            '\r' => c = 0,
            '\n' => r = (r + 1).min(rows - 1),
            ch if ch < ' ' => {}
            ch => {
                grid[r][c] = ch;
                c = (c + 1).min(cols - 1);
            }
        }
    }
    false
}

#[test]
fn the_screen_replay_reads_text_a_redraw_wrote_in_pieces() {
    // A frame shows "to-filter"; the next writes only the changed cell. The
    // screen reads "to filter", the bytes never do.
    let first = b"\x1b[2J\x1b[5;1Hto-filter\x1b[?25l".to_vec();
    let mut out = first.clone();
    out.extend_from_slice(b"\x1b[5;3H \x1b[?25l");
    assert!(!contains(&out, b"to filter"));
    assert!(shown_between(&out, first.len(), out.len(), "to filter"));
    assert!(!shown_between(&out, 0, first.len(), "to filter"));
    // OSC sequences and styles are not text.
    let osc = b"\x1b]8;;https://x\x1b\\\x1b[1mlink\x1b[0m\x1b]8;;\x1b\\\x1b[?25l";
    assert!(shown_between(osc, 0, osc.len(), "link"));
    assert!(!shown_between(osc, 0, osc.len(), "https"));
}

/// Index of the first `needle` at or after `from`.
fn find_from(hay: &[u8], needle: &[u8], from: usize) -> Option<usize> {
    hay.get(from..)?
        .windows(needle.len())
        .position(|w| w == needle)
        .map(|i| i + from)
}

/// Runs the reader on a short document with `editor` as `$EDITOR`, presses
/// `e`, and returns the output from the key press on, plus the document.
fn after_edit(editor: &str) -> (Vec<u8>, String) {
    let dir = tempfile::tempdir().unwrap();
    let doc = dir.path().join("doc.md");
    std::fs::write(&doc, "# Notes\n\nfirst line\n").unwrap();
    let marks = Marks::default();
    let args = reader_args(&doc);
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    let s = run_in_pty(
        &args,
        &[("EDITOR", editor), ("VISUAL", "")],
        type_steps(vec![b"e".to_vec()], Marks::clone(&marks)),
    );
    assert!(contains(&s.output, b"\x1b[?1049l"), "reader did not exit");
    let at = *marks.borrow().first().expect("e not sent");
    (
        s.output[at..].to_vec(),
        std::fs::read_to_string(&doc).unwrap(),
    )
}

#[test]
fn e_suspends_for_the_editor_and_reloads_the_file() {
    let dir = tempfile::tempdir().unwrap();
    let script = dir.path().join("fake-editor.sh");
    // Appends a line to its last argument (the file) and records its argv.
    std::fs::write(
        &script,
        format!(
            "#!/bin/sh\necho \"$@\" > '{}'\nfor last; do :; done\nprintf 'EDITEDBYSCRIPT\\n' >> \"$last\"\n",
            dir.path().join("argv").display()
        ),
    )
    .unwrap();
    std::fs::set_permissions(&script, std::os::unix::fs::PermissionsExt::from_mode(0o755)).unwrap();
    let (after, doc) = after_edit(script.to_str().unwrap());
    assert!(doc.ends_with("first line\nEDITEDBYSCRIPT\n"), "{doc:?}");
    // An unknown editor gets just the file, no line argument.
    let argv = std::fs::read_to_string(dir.path().join("argv")).unwrap();
    assert!(argv.trim_end().ends_with("doc.md"), "{argv:?}");
    assert!(!argv.contains('+'), "{argv:?}");
    // The alternate screen was left for the editor and entered again…
    let left = find_from(&after, b"\x1b[?1049l", 0).expect("never left the alternate screen");
    let back = find_from(&after, b"\x1b[?1049h", left).expect("never came back");
    // …with the mouse captured again, and the new content drawn.
    assert!(
        find_from(&after, b"\x1b[?1006h", left).is_some(),
        "mouse not re-enabled"
    );
    assert!(
        find_from(&after, b"EDITEDBYSCRIPT", back).is_some(),
        "not reloaded"
    );
    assert!(
        find_from(&after, b"reloaded", back).is_some(),
        "no reload message"
    );
}

#[test]
fn an_editor_that_cannot_start_leaves_the_reader_usable() {
    let (after, doc) = after_edit("/nonexistent/editor --flag");
    assert_eq!(doc, "# Notes\n\nfirst line\n");
    let left = find_from(&after, b"\x1b[?1049l", 0).expect("never left the alternate screen");
    let back = find_from(&after, b"\x1b[?1049h", left).expect("never came back");
    assert!(
        find_from(&after, b"/nonexistent/editor:", back).is_some(),
        "{:?}",
        String::from_utf8_lossy(&after)
    );
}

// Characterization tests for the reader's main loop: they pin how the
// interactive flows behave today so the loop can be restructured safely.

/// Writes `body` to a fresh `.md` file.
fn md_file(body: &str) -> tempfile::NamedTempFile {
    let file = tempfile::Builder::new().suffix(".md").tempfile().unwrap();
    std::fs::write(file.path(), body).unwrap();
    file
}

/// Runs the reader on `paths` (plus `extra` flags) through `steps`, and
/// returns the whole output with the offset at which each step went out.
fn run_steps(
    extra: &[&str],
    paths: &[&std::path::Path],
    envs: &[(&str, &str)],
    steps: Vec<Reply>,
) -> (Vec<u8>, Vec<usize>) {
    let mut args: Vec<String> = extra.iter().map(|s| s.to_string()).collect();
    args.extend(reader_args(paths[0]));
    for p in &paths[1..] {
        args.push(p.to_str().unwrap().to_string());
    }
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    let marks = Marks::default();
    let n = steps.len();
    let s = run_in_pty_ctl(&args, envs, 100, control_steps(steps, Marks::clone(&marks)));
    let marks = marks.borrow().clone();
    assert_eq!(marks.len(), n, "steps not all sent");
    assert!(contains(&s.output, b"\x1b[?1049l"), "reader did not exit");
    (s.output, marks)
}

fn keys(steps: &[&[u8]]) -> Vec<Reply> {
    steps.iter().map(|k| Reply::Type(k.to_vec())).collect()
}

/// A long document: `filler 0` … `filler 59` (two display lines each) with a
/// search needle on the second and fifth screens and a last line far below.
fn long_doc_with_needles() -> tempfile::NamedTempFile {
    let mut doc = String::from("Top of the document.\n\n");
    for i in 0..60 {
        doc.push_str(&format!("filler {i}\n\n"));
        if i == 20 {
            doc.push_str("needle first-hit-marker\n\n");
        }
        if i == 45 {
            doc.push_str("needle second-hit-marker\n\n");
        }
    }
    doc.push_str("the-very-last-line\n");
    md_file(&doc)
}

#[test]
fn search_jumps_cycles_and_the_first_q_only_dismisses_it() {
    let doc = long_doc_with_needles();
    let steps = keys(&[b"/needle", b"\r", b"n", b"q", b"G"]);
    let (out, m) = run_steps(&[], &[doc.path()], &[], steps);
    assert!(!contains(&out[..m[0]], b"first-hit-marker"));
    // Typing the query jumps to the first match.
    let typed = &out[m[0]..m[1]];
    assert!(contains(typed, b"first-hit-marker"), "no jump to match 1");
    assert!(!contains(typed, b"second-hit-marker"));
    // After Enter, `n` cycles to the next match instead of the next heading.
    assert!(
        contains(&out[m[2]..m[3]], b"second-hit-marker"),
        "n did not go to match 2"
    );
    // The first `q` dismisses the highlights; the reader is still running
    // and `G` draws the end of the document.
    assert!(
        contains(&out[m[4]..], b"the-very-last-line"),
        "the first q quit instead of dismissing the search"
    );
}

#[test]
fn escape_closes_the_search_input_without_quitting() {
    let doc = long_doc_with_needles();
    let steps = keys(&[b"/zzz-no-such-text", b"\x1b", b"G"]);
    let (out, m) = run_steps(&[], &[doc.path()], &[], steps);
    let typed = String::from_utf8_lossy(&out[m[0]..m[1]]);
    // "(no matches)": only changed cells are written, so the space between
    // the words, blank before, may be skipped with a cursor move.
    assert!(
        typed.contains("(no") && typed.contains("matches)"),
        "{typed}"
    );
    assert!(contains(&out[m[2]..], b"the-very-last-line"));
}

// The bodies differ in every cell: only changed cells are redrawn, so a
// shared prefix or suffix would never show up again in the output.
#[test]
fn tab_cycles_through_the_files_and_wraps() {
    let a = md_file("# Alpha\n\nqqqqqqqq\n");
    let b = md_file("# Beta\n\nwwwwwwww\n");
    let steps = keys(&[b"\t", b"\t"]);
    let (out, m) = run_steps(&[], &[a.path(), b.path()], &[], steps);
    assert!(contains(&out[..m[0]], b"qqqqqqqq"));
    assert!(!contains(&out[..m[0]], b"wwwwwwww"));
    assert!(contains(&out[m[0]..m[1]], b"wwwwwwww"), "Tab");
    assert!(contains(&out[m[1]..], b"qqqqqqqq"), "Tab did not wrap");
}

// Shift+Tab arrives as `ESC [ Z`, which crossterm reports as BackTab with
// SHIFT set. It used to match no binding, so nothing happened.
#[test]
fn shift_tab_goes_back_a_file_and_wraps() {
    let a = md_file("# Alpha\n\nqqqqqqqq\n");
    let b = md_file("# Beta\n\nwwwwwwww\n");
    let steps = keys(&[b"\x1b[Z", b"\x1b[Z"]);
    let (out, m) = run_steps(&[], &[a.path(), b.path()], &[], steps);
    assert!(contains(&out[..m[0]], b"qqqqqqqq"));
    assert!(
        contains(&out[m[0]..m[1]], b"wwwwwwww"),
        "Shift+Tab did not wrap"
    );
    assert!(contains(&out[m[1]..], b"qqqqqqqq"), "Shift+Tab");
}

#[test]
fn slides_step_forward_and_back() {
    let deck = md_file(
        "---\ntitle: hidden-frontmatter\n---\n\n# One\n\nqqqqqqqq\n\n---\n\n\
         # Two\n\nwwwwwwww\n\n---\n\n# Three\n\nrrrrrrrr\n",
    );
    let steps = keys(&[b"\x1b[C", b" ", b"\x1b[D"]);
    let (out, m) = run_steps(&["--slides"], &[deck.path()], &[], steps);
    assert!(contains(&out[..m[0]], b"qqqqqqqq"));
    assert!(contains(&out[m[0]..m[1]], b"wwwwwwww"), "Right");
    assert!(contains(&out[m[1]..m[2]], b"rrrrrrrr"), "Space");
    assert!(contains(&out[m[2]..], b"wwwwwwww"), "Left");
    assert!(!contains(&out, b"hidden-frontmatter"), "frontmatter shown");
}

#[test]
fn watch_reloads_the_file_and_keeps_the_scroll_position() {
    let mut doc = String::from("Start.\n\n");
    for i in 0..60 {
        doc.push_str(&format!("filler {i}\n\n"));
    }
    let file = md_file(&doc);
    let path = file.path().to_path_buf();
    // Two page-downs (25 lines each) put `filler 24` at the top; then the
    // file is rewritten with the same line count and new text.
    let steps = keys(&[b" ", b" ", b""]);
    let mut args: Vec<String> = vec!["--watch".into()];
    args.extend(reader_args(&path));
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    let marks = Marks::default();
    let mut ctl = control_steps(steps, Marks::clone(&marks));
    let mut written = false;
    let s = run_in_pty_ctl(&args, &[], 100, |out, t| {
        let r = ctl(out, t);
        if !written && marks.borrow().len() == 3 {
            written = true;
            let mut new = String::from("Start.\n\n");
            for i in 0..60 {
                new.push_str(&format!("Z{i}Z\n\n"));
            }
            std::fs::write(&path, new).unwrap();
        }
        r
    });
    assert!(contains(&s.output, b"\x1b[?1049l"), "reader did not exit");
    let m = marks.borrow();
    let after = &s.output[m[2]..];
    assert!(contains(after, b"Z30Z"), "not reloaded in place");
    assert!(!contains(after, b"Z0Z"), "scrolled back to the top");
    assert!(!contains(after, b"Z10Z"), "scrolled back up");
}

#[test]
fn the_help_overlay_swallows_the_key_that_closes_it() {
    let doc = long_doc_with_anchor_link();
    let steps = keys(&[b"?", b"q", b"G"]);
    let (out, m) = run_steps(&[], &[doc.path()], &[], steps);
    assert!(contains(&out[m[0]..m[1]], b"Keys"), "no help overlay");
    // `q` only closed the overlay: `G` then reaches the end.
    assert!(contains(&out[m[2]..], b"ARRIVED"), "q quit from the help");
}

// Pins today's behaviour: the help overlay takes the resize event as the key
// that closes it, and the frame is redrawn without it.
#[test]
fn a_resize_while_the_help_is_open_closes_it_and_redraws() {
    let doc = long_doc_with_anchor_link();
    let steps = vec![
        Reply::Type(b"?".to_vec()),
        Reply::Resize(80, 30),
        Reply::Type(b"G".to_vec()),
    ];
    let (out, m) = run_steps(&[], &[doc.path()], &[], steps);
    assert!(contains(&out[m[0]..m[1]], b"Keys"), "no help overlay");
    let resized = &out[m[1]..m[2]];
    assert!(contains(resized, b"filler"), "no redraw after the resize");
    assert!(!contains(resized, b"Keys"), "help survived the resize");
    assert!(contains(&out[m[2]..], b"ARRIVED"));
}

// A resize while an overlay is open used to leave the document laid out for
// the old width until the next resize. Words are 8 columns apart after a
// 2-column margin, below the top border: at 100 columns (96 of text)
// "08alpha" sits mid-line at row 2, column 59; at 60 (56 of text) it starts
// row 3. Words differ in their first cell because ratatui only rewrites the
// cells that changed, so the relaid row begins with `ESC[3;3H08`.
#[test]
fn a_resize_under_an_overlay_relays_out_the_document() {
    let words: Vec<String> = (1..=40).map(|i| format!("{i:02}alpha")).collect();
    let doc = md_file(&format!(
        "{}\n\n[a link](https://example.com)\n",
        words.join(" ")
    ));
    for overlay in [&b"?"[..], b"f", b"T"] {
        let steps = vec![
            Reply::Type(overlay.to_vec()),
            Reply::Resize(60, 30),
            Reply::Type(Vec::new()),
        ];
        let (out, m) = run_steps(&[], &[doc.path()], &[], steps);
        let what = String::from_utf8_lossy(overlay);
        assert!(
            contains(&out[..m[0]], b"\x1b[2;59H08alpha"),
            "{what}: not wide at first"
        );
        assert!(
            contains(&out[m[1]..], b"\x1b[3;3H08"),
            "{what}: still laid out for 100 columns"
        );
    }
}

#[test]
fn the_theme_picker_previews_and_saves_the_choice() {
    let doc = long_doc_with_anchor_link();
    let config = config_home(QUIET);
    let steps = keys(&[b"T", b"j", b"\r"]);
    let (out, m) = run_steps(
        &[],
        &[doc.path()],
        &[("XDG_CONFIG_HOME", config.path().to_str().unwrap())],
        steps,
    );
    let picker = String::from_utf8_lossy(&out[m[0]..m[1]]);
    assert!(picker.contains("dracula"), "no theme picker: {picker}");
    let saved = std::fs::read_to_string(config.path().join("ink/config.toml")).unwrap();
    assert!(saved.contains("theme = \"light\""), "{saved}");
}

#[test]
fn c_labels_code_blocks_and_a_letter_copies_one() {
    let doc = md_file("# Code\n\n```bash\necho CODE-COPIED\n```\n\nafter\n");
    let config = osc52_only_config();
    let steps = keys(&[b"c", b"a"]);
    let (out, m) = run_steps(
        &[],
        &[doc.path()],
        &[("XDG_CONFIG_HOME", config.path().to_str().unwrap())],
        steps,
    );
    assert!(!contains(&out[..m[1]], b"\x1b]52;"));
    let after = &out[m[1]..];
    assert!(
        contains(after, b"\x1b]52;c;ZWNobyBDT0RFLUNPUElFRA==\x07"),
        "no OSC 52 copy of the block"
    );
    assert!(shown_between(
        &out,
        m[1],
        out.len(),
        "copied code block (bash)"
    ));
}

#[test]
fn a_flash_message_clears_itself_after_two_seconds() {
    let doc = md_file("# No code here\n\njust prose\n");
    // `c` with no code block on screen flashes; the waits let it expire.
    let mut steps = keys(&[b"c"]);
    steps.extend(keys(&[b"", b"", b"", b"", b"", b"", b""]));
    let (out, m) = run_steps(&[], &[doc.path()], &[], steps);
    let flash = find_from(&out, b"on screen", m[0]).expect("no flash");
    assert!(
        find_from(&out, b"words", flash).is_some(),
        "the status bar never came back"
    );
}

#[test]
fn the_link_hint_overlay_copies_a_url_after_y() {
    let doc = long_doc_with_anchor_link();
    let config = osc52_only_config();
    let steps = keys(&[b"f", b"Y", b"a"]);
    let (out, m) = run_steps(
        &[],
        &[doc.path()],
        &[("XDG_CONFIG_HOME", config.path().to_str().unwrap())],
        steps,
    );
    assert!(shown_between(&out, m[0], m[1], "Follow link"));
    assert!(shown_between(&out, m[1], m[2], "link URL"));
    let after = &out[m[2]..];
    assert!(contains(after, b"\x1b]52;c;I3RhcmdldC1oZWFkaW5n\x07"));
    assert!(!contains(after, b"ARRIVED"), "copying followed the link");
}

// At the end of a document, short last sections never reach the top of the
// view, so `Y` used to copy the section at the top (here, all of "Top")
// while "## Last" was on screen.
#[test]
fn y_at_the_end_copies_the_last_section_on_screen() {
    let mut doc = String::from("# Top\n\n");
    for i in 0..60 {
        doc.push_str(&format!("filler {i}\n\n"));
    }
    doc.push_str("## Penultimate\n\nshort\n\n## Last\n\nLAST BODY\n");
    let doc = md_file(&doc);
    let config = osc52_only_config();
    let (out, m) = run_steps(
        &[],
        &[doc.path()],
        &[("XDG_CONFIG_HOME", config.path().to_str().unwrap())],
        keys(&[b"G", b"Y"]),
    );
    let after = &out[m[1]..];
    assert!(
        contains(after, b"\x1b]52;c;IyMgTGFzdAoKTEFTVCBCT0RZ\x07"),
        "Y did not copy the Last section: {}",
        String::from_utf8_lossy(after)
    );
}

// `Y` switched the link hints to copying and the switch outlived the
// overlay, so every later `f` copied instead of following.
#[test]
fn each_link_hint_overlay_starts_out_following_links() {
    let doc = long_doc_with_anchor_link();
    let steps = keys(&[b"f", b"Y", b"\x1b", b"f"]);
    let (out, m) = run_steps(&[], &[doc.path()], &[], steps);
    assert!(shown_between(&out, m[1], m[2], "link URL"));
    let again = String::from_utf8_lossy(&out[m[3]..]);
    assert!(
        shown_between(&out, m[3], out.len(), "Follow link"),
        "second f: {again}"
    );
    assert!(
        !again.contains("Copy link URL"),
        "second f still copies: {again}"
    );
}

/// A document whose first line has two footnote references; the notes are
/// far below the first screen. On the 100x30 test terminal "[^n]" is drawn
/// on row 2, columns 20-23.
fn doc_with_footnotes() -> tempfile::NamedTempFile {
    let mut doc = String::from("Intro with a note[^n] and another[^long].\n\n");
    for i in 0..60 {
        doc.push_str(&format!("filler {i}\n\n"));
    }
    doc.push_str("[^n]: NOTEONE text.\n\n[^long]: NOTETWO part.\n\n    - LISTITEM in it\n");
    md_file(&doc)
}

#[test]
fn f_labels_footnotes_and_a_label_opens_the_note() {
    let doc = doc_with_footnotes();
    let (out, m) = run_steps(&[], &[doc.path()], &[], keys(&[b"f", b"b", b"\x1b"]));
    let hints = String::from_utf8_lossy(&out[m[0]..m[1]]);
    assert!(
        hints.contains("[^n]") && hints.contains("NOTEONE"),
        "{hints}"
    );
    assert!(hints.contains("[^long]"), "{hints}");
    let popup = String::from_utf8_lossy(&out[m[1]..m[2]]);
    assert!(popup.contains("NOTETWO"), "no popup: {popup}");
    assert!(popup.contains("LISTITEM"), "list missing: {popup}");
    assert!(
        !popup.contains("filler 59"),
        "the document scrolled: {popup}"
    );
}

#[test]
fn y_then_a_footnote_letter_copies_the_note() {
    let doc = doc_with_footnotes();
    let config = osc52_only_config();
    let (out, m) = run_steps(
        &[],
        &[doc.path()],
        &[("XDG_CONFIG_HOME", config.path().to_str().unwrap())],
        keys(&[b"f", b"Y", b"a"]),
    );
    let after = &out[m[2]..];
    // "NOTEONE text." as OSC 52 base64.
    assert!(contains(after, b"\x1b]52;c;Tk9URU9ORSB0ZXh0Lg==\x07"));
    // The clipboard payload is base64, so the note's text on screen would
    // mean the popup opened instead.
    assert!(
        !String::from_utf8_lossy(after).contains("NOTEONE"),
        "the note opened"
    );
}

#[test]
fn a_click_on_a_footnote_reference_opens_the_note() {
    let doc = doc_with_footnotes();
    let mut click = mouse(0, 21, 2, true);
    click.extend(mouse(0, 21, 2, false));
    let (out, m) = run_steps(&[], &[doc.path()], &[], vec![Reply::Type(click)]);
    let after = String::from_utf8_lossy(&out[m[0]..]);
    assert!(after.contains("NOTEONE"), "no popup: {after}");
    assert!(after.contains("[^n]"));
}

#[test]
fn y_in_a_footnote_copies_the_note() {
    let doc = doc_with_footnotes();
    let config = osc52_only_config();
    let (out, m) = run_steps(
        &[],
        &[doc.path()],
        &[("XDG_CONFIG_HOME", config.path().to_str().unwrap())],
        keys(&[b"f", b"a", b"Y"]),
    );
    // "NOTEONE text." as OSC 52 base64.
    assert!(
        contains(&out[m[2]..], b"\x1b]52;c;Tk9URU9ORSB0ZXh0Lg==\x07"),
        "{}",
        String::from_utf8_lossy(&out[m[2]..])
    );
}

#[test]
fn enter_follows_a_link_and_brackets_walk_the_history() {
    let doc = long_doc_with_anchor_link();
    let steps = keys(&[b"\r", b"[", b"]"]);
    let (out, m) = run_steps(&[], &[doc.path()], &[], steps);
    assert!(
        contains(&out[m[0]..m[1]], b"ARRIVED"),
        "Enter did not follow"
    );
    assert!(contains(&out[m[1]..m[2]], b"Start"), "[ did not go back");
    assert!(contains(&out[m[2]..], b"ARRIVED"), "] did not go forward");
}

#[test]
fn visual_line_mode_yanks_to_the_clipboard() {
    let doc = long_doc_with_anchor_link();
    let config = osc52_only_config();
    let steps = keys(&[b"V", b"j", b"y"]);
    let (out, m) = run_steps(
        &[],
        &[doc.path()],
        &[("XDG_CONFIG_HOME", config.path().to_str().unwrap())],
        steps,
    );
    assert!(!contains(&out[..m[2]], b"\x1b]52;"));
    let after = &out[m[2]..];
    assert!(contains(after, b"\x1b]52;c;"), "no OSC 52 copy");
    assert!(String::from_utf8_lossy(after).contains("copied"));
}

#[test]
fn shift_b_returns_to_the_file_browser() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("a.md"), "# A\n\nbrowser-doc-body\n").unwrap();
    let marks = Marks::default();
    // Open the file, go back to the browser, open it again.
    let steps = keys(&[b"\r", b"B", b"\r"]);
    let s = run_in_pty_ctl(
        &[
            "--color=never",
            "--theme",
            "dark",
            "--image-protocol",
            "halfblocks",
            "--no-images",
            dir.path().to_str().unwrap(),
        ],
        &[],
        100,
        control_steps(steps, Marks::clone(&marks)),
    );
    let m = marks.borrow();
    assert_eq!(m.len(), 3, "steps not all sent");
    assert!(contains(&s.output[m[0]..m[1]], b"browser-doc-body"));
    assert!(contains(&s.output[m[1]..m[2]], b"a.md"), "no browser");
    assert!(
        contains(&s.output[m[2]..], b"browser-doc-body"),
        "not reopened"
    );
}

/// Runs the reader on a short document with `XDG_CONFIG_HOME` at `home`,
/// presses `j` after about three seconds, and returns the output with the
/// offset at which it went out.
fn run_with_config_home(home: &std::path::Path) -> (Vec<u8>, usize) {
    let doc = md_file("# Notes\n\nshort body\n");
    // Six empty steps: about three seconds before the key.
    let steps = keys(&[b"", b"", b"", b"", b"", b"", b"j"]);
    let (out, m) = run_steps(
        &[],
        &[doc.path()],
        &[("XDG_CONFIG_HOME", home.to_str().unwrap())],
        steps,
    );
    (out, m[6])
}

#[test]
fn an_update_is_announced_once_and_the_first_key_takes_it_down() {
    let version = env!("CARGO_PKG_VERSION");
    let url = format!("changelog.html#v{version}");
    // A first run after an update: no record of the last version yet.
    let home = tempfile::tempdir().unwrap();
    std::fs::create_dir(home.path().join("ink")).unwrap();
    let (out, key) = run_with_config_home(home.path());
    assert!(
        contains(&out[..key], url.as_bytes()),
        "no notice: {}",
        String::from_utf8_lossy(&out)
    );
    assert!(
        find_from(&out, b"words", key).is_some(),
        "the usual status bar did not come back"
    );
    let recorded = std::fs::read_to_string(home.path().join("ink/last-version")).unwrap();
    assert_eq!(recorded.trim(), version);

    // The next run has seen this version: nothing to say.
    let (out, _) = run_with_config_home(home.path());
    assert!(!contains(&out, url.as_bytes()), "notice shown twice");
}

#[test]
fn update_notice_false_in_the_config_turns_the_notice_off() {
    let home = config_home(QUIET);
    let (out, _) = run_with_config_home(home.path());
    assert!(!contains(&out, b"changelog.html#v"), "notice shown");
    assert!(!home.path().join("ink/last-version").exists());
}
