use crate::clipboard::{self, ClipboardMode, CopyOutcome};
use crate::input::{self, Action};
use crate::layout;
use crate::parser::frontmatter;
use crate::render;
use crate::search::SearchState;
use crate::selection::{self, Pos, SelMode, Selection};
use crate::stats;
use crate::theme;
use crate::toc::TocState;
use crate::{Args, Width};
use anyhow::Result;
use comrak::{parse_document, Arena};
use crossterm::event::{
    DisableFocusChange, DisableMouseCapture, EnableFocusChange, EnableMouseCapture,
};
use crossterm::execute;
use crossterm::terminal::{
    disable_raw_mode, enable_raw_mode, EnterAlternateScreen, LeaveAlternateScreen,
};
use ratatui::prelude::*;
use ratatui::widgets::Paragraph;
use std::io;
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime};

struct Tab {
    filename: String,
    /// The document as loaded. Shared, not copied, with every history entry
    /// made from this tab: an in-page jump records a pointer.
    source: Arc<str>,
    /// Modification time of `filename` when `source` was read from it; `None`
    /// for stdin and URL documents. Going back to a file that has changed
    /// since re-reads it.
    mtime: Option<SystemTime>,
    /// The markdown actually parsed: frontmatter stripped, wikilinks expanded.
    /// Heading `source_line`s index into this, so `Y` slices sections from it.
    content: String,
    /// Lines of `source` above `content` (a stripped frontmatter block), so a
    /// `content` line maps back to a line of the file; `None` when that
    /// mapping is not known to hold.
    line_offset: Option<usize>,
    /// The laid-out document. Drawing converts only the lines on screen.
    styled_lines: Vec<crate::layout::StyledLine>,
    /// Per-line rendered text. Selection columns, clipboard extraction, and
    /// hint placement all measure against these.
    plain: Vec<String>,
    /// Fenced code blocks and their raw source, for `c` (copy code block).
    code_blocks: Vec<crate::layout::CodeBlockSpec>,
    /// Every footnote's text, for the footnote popup.
    footnotes: Vec<crate::layout::FootnoteSpec>,
    /// Per-line text, lowercased once, for allocation-free search scans.
    /// Built on the first search, not for every tab and layout.
    lowered: std::cell::OnceCell<Vec<String>>,
    scroll_offset: usize,
    toc: TocState,
    /// Every top-level heading's anchor text (`LayoutHeading::anchor`) and
    /// display line, in order, for `#fragment` links. Unlike the TOC this
    /// keeps headings whose display text is empty (``## `--width` ``).
    anchors: Vec<(String, usize)>,
    word_count: usize,
    reading_time: usize,
    /// Terminal width + theme generation this tab was laid out for. Used to
    /// rebuild a tab lazily (only when it becomes visible under new conditions)
    /// instead of rebuilding every tab on every resize / theme change.
    built_width: u16,
    built_gen: u32,
    /// Graphics-protocol images placed in the text flow (empty in half-block
    /// mode). Painted over their reserved blank rows by the draw loop.
    images: Vec<ImagePlacement>,
}

/// A decoded image positioned in the document for graphics-protocol rendering.
struct ImagePlacement {
    /// First document line the image occupies (its reserved blank rows).
    line_index: usize,
    /// Left column offset (content margin) within the document area.
    col_offset: u16,
    /// Reserved height in rows.
    rows: u16,
    /// `None` when the protocol encode failed — the draw loop then writes a
    /// visible notice into the reserved rows instead of leaving a silent gap.
    protocol: Option<ratatui_image::sliced::SlicedProtocol>,
}

/// A place to return to with `[` / `]`.
///
/// Carries the source that was on screen (shared with the tab, not copied),
/// so going back to stdin or a URL document (or a file that has since moved)
/// rebuilds what was shown instead of trying to re-read the name as a local
/// path. A local file that has changed since is re-read instead.
#[derive(Debug, Clone, PartialEq)]
struct NavEntry {
    filename: String,
    source: Arc<str>,
    mtime: Option<SystemTime>,
    scroll_offset: usize,
}

impl Tab {
    /// Per-line text, lowercased, for search: built the first time it is
    /// asked for. Per span, joined with a separator no typed query can
    /// contain, and lowercased char by char — the same algorithm the
    /// highlighter uses. A query that straddled a span boundary used to
    /// count as a match that nothing highlighted; now count and highlight
    /// agree by construction.
    fn lowered(&self) -> &[String] {
        self.lowered.get_or_init(|| {
            self.styled_lines
                .iter()
                .map(|line| {
                    let mut joined = String::new();
                    for (i, span) in line.spans.iter().enumerate() {
                        if i > 0 {
                            joined.push('\u{1}');
                        }
                        joined.extend(span.text.chars().flat_map(char::to_lowercase));
                    }
                    joined
                })
                .collect()
        })
    }
}

/// Find the search query in `tab` again (a key typed, the tab rebuilt or
/// switched to). Without a query there is nothing to find, and the search
/// index is not built.
fn rescan(search: &mut SearchState, tab: &Tab) {
    if search.query.is_empty() {
        search.matches.clear();
    } else {
        search.update_matches(tab.lowered());
    }
}

impl NavEntry {
    fn of(tab: &Tab) -> Self {
        Self {
            filename: tab.filename.clone(),
            source: Arc::clone(&tab.source),
            mtime: tab.mtime,
            scroll_offset: tab.scroll_offset,
        }
    }
}

/// How many places `[` can go back to; the oldest are dropped beyond it.
const NAV_HISTORY_CAP: usize = 256;

/// Back/forward stacks shared by every way of following a link.
#[derive(Debug, Default)]
struct NavHistory {
    back: Vec<NavEntry>,
    forward: Vec<NavEntry>,
}

impl NavHistory {
    /// Remember `here` before moving somewhere new; a new branch drops the
    /// forward stack, as in a browser.
    fn record(&mut self, here: NavEntry) {
        self.push_back(here);
        self.forward.clear();
    }

    /// Step back from `here`, returning where to go.
    fn go_back(&mut self, here: NavEntry) -> Option<NavEntry> {
        let to = self.back.pop()?;
        self.forward.push(here);
        Some(to)
    }

    /// Step forward from `here`, returning where to go.
    fn go_forward(&mut self, here: NavEntry) -> Option<NavEntry> {
        let to = self.forward.pop()?;
        self.push_back(here);
        Some(to)
    }

    fn push_back(&mut self, here: NavEntry) {
        if self.back.len() >= NAV_HISTORY_CAP {
            self.back.remove(0);
        }
        self.back.push(here);
    }
}

/// A labeled link in the current viewport for hint-mode selection.
struct LinkHint {
    label: char,
    /// What the hint goes to: a link destination, or `[^name]` for a
    /// footnote reference (see `footnote`).
    url: String,
    /// A footnote reference's name: the hint opens that note instead of
    /// following a link.
    footnote: Option<String>,
    /// The link's visible text, whitespace-collapsed. Empty when it would
    /// only repeat the URL (autolinks, bare URLs).
    caption: String,
}

/// What the letters in the link-hint overlay do.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum HintKind {
    /// Open the link (the `f` default).
    Open,
    /// Copy the URL to the clipboard (`Y` inside the overlay).
    CopyUrl,
}

/// A labeled code block in the current viewport, for `c` (copy code block).
struct CodeHint {
    label: char,
    /// Screen row (relative to the document area) to paint the label on.
    row: u16,
    /// Column to paint it at — the right end of the block's top border.
    col: u16,
    lang: String,
    source: String,
}

/// Available themes for the theme picker: the built-ins, in display order.
/// `github` is listed, previewed and saved by that name; it picks its light
/// or dark variant from the terminal background, like `auto`.
const THEME_LIST: &[&str] = theme::BUILTIN_THEMES;

/// How the document viewer exited.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AppExit {
    /// User wants to terminate ink entirely.
    Quit,
    /// User wants to return to the file browser to pick another file.
    BackToBrowser,
}

/// Put the terminal back the way the shell expects it: cooked mode, main
/// screen, no mouse reporting, visible cursor.
///
/// The single restore sequence shared by normal exit, the panic hook and the
/// signal path, in both the reader and the file browser. Every step is
/// attempted even if an earlier one fails; the first error is returned.
pub(crate) fn restore_terminal() -> io::Result<()> {
    let raw = disable_raw_mode();
    let screen = execute!(
        io::stdout(),
        DisableMouseCapture,
        DisableFocusChange,
        LeaveAlternateScreen,
        crate::title::pop(),
        crossterm::cursor::Show
    );
    raw.and(screen)
}

/// Take the terminal over for the TUI: raw mode, alternate screen, focus
/// reporting, and mouse reporting when `mouse_capture` is on. The counterpart of
/// [`restore_terminal`], shared by startup (reader and file browser) and the
/// return from `$EDITOR`.
pub(crate) fn enter_tui(mouse_capture: bool) -> io::Result<()> {
    #[cfg(target_os = "macos")]
    terminal_on_stdin();
    enable_raw_mode()?;
    execute!(
        io::stdout(),
        crate::title::push(),
        EnterAlternateScreen,
        EnableFocusChange
    )?;
    if mouse_capture {
        execute!(io::stdout(), EnableMouseCapture)?;
    }
    Ok(())
}

/// Put the terminal on stdin when something else is there (`cat a.md | ink`,
/// already read to its end by now).
///
/// crossterm reads keys from stdin, or from `/dev/tty` when stdin is not a
/// terminal. On macOS kqueue refuses `/dev/tty`, so every poll failed at once:
/// no key ever arrived and the loop spun. It does take the terminal's own
/// device (`/dev/ttys003`), which stdout names. If that fails, stdin stays as
/// it was.
#[cfg(target_os = "macos")]
fn terminal_on_stdin() {
    use std::io::IsTerminal;
    use std::os::fd::AsRawFd;
    use std::os::unix::ffi::OsStrExt;

    if io::stdin().is_terminal() {
        return;
    }
    let mut name = [0u8; 1024];
    // SAFETY: the buffer is valid for the length given; ttyname_r fills it
    // with a NUL-terminated path or returns an error.
    let rc = unsafe { libc::ttyname_r(libc::STDOUT_FILENO, name.as_mut_ptr().cast(), name.len()) };
    let Ok(path) = std::ffi::CStr::from_bytes_until_nul(&name) else {
        return;
    };
    if rc != 0 {
        return;
    }
    let path = std::ffi::OsStr::from_bytes(path.to_bytes());
    if let Ok(tty) = std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .open(path)
    {
        // SAFETY: both descriptors are open; stdin now refers to the terminal
        // and outlives `tty`, which closes its own descriptor here.
        unsafe { libc::dup2(tty.as_raw_fd(), libc::STDIN_FILENO) };
    }
}

/// Restore the terminal before a panic reaches the default handler.
///
/// The normal restore path runs after `run_inner` returns, which a panic skips
/// entirely — and release builds set `panic = "abort"`, so nothing unwinds.
/// Without this hook, any panic in the render loop would leave the user in raw
/// mode inside the alternate screen, with the panic message itself unreadable.
pub(crate) fn install_panic_hook() {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| {
        let default_hook = std::panic::take_hook();
        std::panic::set_hook(Box::new(move |info| {
            let _ = restore_terminal();
            default_hook(info);
        }));
    });
    install_signal_handlers();
}

/// Termination signals (SIGTERM, SIGHUP from a closed SSH session, a SIGINT
/// sent with `kill` — raw mode turns Ctrl-C into a key) only set a flag. The
/// event loops poll every 50ms, see it via `termination_requested`, and return
/// through the normal restore path; `exit_if_signalled` then exits with the
/// conventional 128+signal status. The default action would kill the process
/// mid-frame and leave the shell raw inside the alternate screen.
#[cfg(unix)]
mod term_signal {
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
    use std::sync::{Arc, OnceLock};

    use signal_hook::SigId;
    use std::sync::Mutex;

    struct Flags {
        which: Arc<AtomicUsize>,
        any: Arc<AtomicBool>,
        /// The SIGINT registrations, so they can be paused while an
        /// external editor owns the terminal.
        interrupt: Mutex<Vec<SigId>>,
    }

    static FLAGS: OnceLock<Flags> = OnceLock::new();

    fn register(sig: i32, flags: &Flags) -> Vec<SigId> {
        // A second signal while the first is still pending (the loop is
        // stuck) terminates at once instead of being swallowed.
        [
            signal_hook::flag::register_conditional_shutdown(
                sig,
                128 + sig,
                Arc::clone(&flags.any),
            ),
            signal_hook::flag::register(sig, Arc::clone(&flags.any)),
            signal_hook::flag::register_usize(sig, Arc::clone(&flags.which), sig as usize),
        ]
        .into_iter()
        .flatten()
        .collect()
    }

    pub fn install() {
        FLAGS.get_or_init(|| {
            use signal_hook::consts::{SIGHUP, SIGINT, SIGTERM};
            let flags = Flags {
                which: Arc::new(AtomicUsize::new(0)),
                any: Arc::new(AtomicBool::new(false)),
                interrupt: Mutex::new(Vec::new()),
            };
            for sig in [SIGTERM, SIGHUP] {
                register(sig, &flags);
            }
            let ids = register(SIGINT, &flags);
            if let Ok(mut held) = flags.interrupt.lock() {
                *held = ids;
            }
            let _ = std::thread::Builder::new()
                .name("ink-signal-watchdog".into())
                .spawn(watchdog);
            flags
        });
    }

    /// Set while an external editor owns the terminal.
    static SUSPENDED: AtomicBool = AtomicBool::new(false);

    /// How long a signal may stay pending before the watchdog gives up on
    /// the event loop.
    const GRACE: std::time::Duration = std::time::Duration::from_secs(1);

    /// The event loop notices a signal within one 50 ms poll — unless it is
    /// stuck where it cannot look. crossterm's event reader spins forever on
    /// a terminal that has hung up (a closed SSH session, a killed tmux):
    /// its read loop never sees `WouldBlock` again. The SIGHUP that came
    /// with the hangup then sat unread and ink burned a core indefinitely.
    /// If a signal is still pending after `GRACE`, restore what can be
    /// restored and exit with the status the loop would have used.
    fn watchdog() {
        let tick = std::time::Duration::from_millis(100);
        let mut pending_for = std::time::Duration::ZERO;
        loop {
            std::thread::sleep(tick);
            if pending().is_none() || SUSPENDED.load(Ordering::Relaxed) {
                pending_for = std::time::Duration::ZERO;
                continue;
            }
            pending_for += tick;
            if pending_for >= GRACE {
                // The restore writes to stdout, whose lock the stuck thread
                // might hold: give it a moment, never wait on it.
                let (done, wait) = std::sync::mpsc::channel();
                std::thread::spawn(move || {
                    let _ = super::restore_terminal();
                    let _ = done.send(());
                });
                let _ = wait.recv_timeout(std::time::Duration::from_millis(300));
                std::process::exit(128 + pending().unwrap_or(0));
            }
        }
    }

    /// While an external editor runs in cooked mode, Ctrl-C sends SIGINT to
    /// the whole foreground process group — ink included. It is meant for
    /// the editor: ignore it until `resume`. SIGTERM and SIGHUP still end
    /// ink, but only once the editor has returned (the watchdog waits too),
    /// so ink never exits underneath a running editor.
    pub fn suspend() {
        SUSPENDED.store(true, Ordering::Relaxed);
        if let Some(flags) = FLAGS.get() {
            if let Ok(mut held) = flags.interrupt.lock() {
                for id in held.drain(..) {
                    signal_hook::low_level::unregister(id);
                }
            }
        }
    }

    pub fn resume() {
        if let Some(flags) = FLAGS.get() {
            let ids = register(signal_hook::consts::SIGINT, flags);
            if let Ok(mut held) = flags.interrupt.lock() {
                held.extend(ids);
            }
        }
        SUSPENDED.store(false, Ordering::Relaxed);
    }

    pub fn pending() -> Option<i32> {
        let flags = FLAGS.get()?;
        if !flags.any.load(Ordering::Relaxed) {
            return None;
        }
        match flags.which.load(Ordering::Relaxed) {
            0 => None,
            sig => Some(sig as i32),
        }
    }
}

fn install_signal_handlers() {
    #[cfg(unix)]
    term_signal::install();
}

/// A termination signal arrived; event loops should return so the terminal
/// gets restored. Always false on Windows.
pub(crate) fn termination_requested() -> bool {
    #[cfg(unix)]
    {
        term_signal::pending().is_some()
    }
    #[cfg(not(unix))]
    {
        false
    }
}

/// After the terminal is restored: if a termination signal ended the event
/// loop, exit with 128+signal like the default action would have.
pub(crate) fn exit_if_signalled() {
    #[cfg(unix)]
    if let Some(sig) = term_signal::pending() {
        std::process::exit(128 + sig);
    }
}

pub fn run(source: String, args: Args) -> Result<AppExit> {
    run_with_notice(source, args, None)
}

/// [`run`], showing `notice` in the status bar for the first few seconds.
pub(crate) fn run_with_notice(
    source: String,
    args: Args,
    notice: Option<crate::whats_new::Notice>,
) -> Result<AppExit> {
    let mouse_capture = args.mouse_capture;

    // A piped document is read by now, so stopping here does not stall
    // whatever was writing it.
    theme::detect::wait_for_foreground();

    // Probe the terminal for a graphics protocol (Kitty/iTerm2/Sixel) BEFORE
    // entering the alternate screen — the query talks over stdio. Falls back to
    // half-blocks on any non-graphics terminal or when images are disabled.
    let graphics = if args.images == crate::image::ImageMode::Off {
        crate::graphics::Graphics::halfblocks()
    } else {
        crate::graphics::Graphics::detect(args.image_protocol)
    };

    install_panic_hook();
    enter_tui(mouse_capture)?;
    // A background-colour reply that missed the startup query must not be
    // read as key presses.
    if theme::detect::reply_may_arrive_late() {
        input::discard_late_reply();
    }
    let backend = CrosstermBackend::new(io::stdout());
    let mut terminal = Terminal::new(backend)?;

    let result = run_inner(&mut terminal, source, args, &graphics, notice);

    input::settle_reply();
    restore_terminal()?;
    exit_if_signalled();

    result
}

/// The modal overlays drawn over the document. At most one takes input at a
/// time; see [`Reader::input_mode`].
struct Overlays {
    /// The popup over the document, if any.
    open: Overlay,
    /// The theme the picker points at; kept between openings.
    theme_picker_index: usize,
}

/// The popup over the document. Only one is ever open, so this is one value
/// rather than a flag per popup: whatever reads keys, takes the wheel or
/// draws on top asks this, and a new popup is one more variant.
#[derive(Default)]
enum Overlay {
    #[default]
    None,
    Help,
    ThemePicker,
    /// Labeled links on screen, and what a label does: follow or copy.
    LinkHints {
        hints: Vec<LinkHint>,
        kind: HintKind,
    },
    /// Labeled code blocks on screen; a label copies that block.
    CodeHints(Vec<CodeHint>),
    /// A footnote's text in a box over the document, scrolled `scroll` rows.
    Footnote {
        name: String,
        scroll: usize,
    },
}

impl Overlay {
    fn is_open(&self) -> bool {
        !matches!(self, Overlay::None)
    }
}

/// Text selection, from visual mode or the mouse.
struct SelectionState {
    // Active text selection (visual mode or an in-progress mouse drag).
    sel: Option<Selection>,
    visual_mode: bool,
    // A left button is down and the pointer has moved since it went down.
    dragging: bool,
    drag_moved: bool,
    // (when, column, row, consecutive clicks) — crossterm reports no click
    // count, so double/triple clicks are timed here.
    last_click: Option<(Instant, u16, u16, u8)>,
}

/// Everything the interactive reader keeps between two turns of its loop.
struct Reader<'g> {
    args: Args,
    graphics: &'g crate::graphics::Graphics,
    tabs: Vec<Tab>,
    active_tab: usize,
    search: SearchState,
    nav: NavHistory,
    overlays: Overlays,
    selection: SelectionState,
    // Transient status message ("copied 84 chars") and when it was set.
    flash: Option<(String, Instant)>,
    // What's new in this version, and when it went up. Stays in the status
    // bar (behind any flash) until a key, a click or the wheel, or until it
    // times out.
    notice: Option<(crate::whats_new::Notice, Instant)>,
    // Where the status bar was last drawn: a click on the notice opens it.
    bar_rect: Rect,
    // Where the document was last drawn, for translating mouse coordinates.
    doc_rect: Rect,
    // Where the TOC's heading list was last drawn (empty when hidden), for
    // clicks and wheel scrolls over the sidebar.
    toc_rect: Rect,
    // Bumped on every theme change so tabs know their cached layout is stale.
    theme_gen: u32,
    watcher: Option<crate::watch::FileWatcher>,
    // True when --watch is active and the latest read of the watched file failed
    // (file was deleted / renamed away). The doc keeps showing the last good content
    // and the bottom bar gets a "[file missing]" indicator.
    file_missing: bool,
    // Redraw only when something changed. An idle reader with no input pending
    // does no per-frame work at all (previously it redrew ~20×/second).
    dirty: bool,
    // Set on every Resize event; the rebuild runs once events stop for 80ms.
    resize_pending: Option<std::time::Instant>,
    /// The theme frames are drawn with; see [`Reader::theme`].
    theme: DrawTheme,
}

/// A theme resolved for drawing, with the name and generation it was
/// resolved for. Resolving builds every colour string again (and reads a
/// custom theme's file), which a frame need not pay for.
struct DrawTheme {
    name: String,
    gen: u32,
    theme: std::rc::Rc<theme::Theme>,
}

impl DrawTheme {
    fn resolve(name: &str, gen: u32) -> Self {
        Self {
            name: name.to_string(),
            gen,
            theme: std::rc::Rc::new(theme::resolve_theme(name)),
        }
    }
}

impl<'g> Reader<'g> {
    /// Lay out the starting document(s) for a terminal `width` columns wide
    /// and start the `--watch` watcher.
    fn new(
        source: String,
        args: Args,
        graphics: &'g crate::graphics::Graphics,
        width: u16,
    ) -> Self {
        let mut tabs: Vec<Tab> = Vec::new();
        let theme_gen: u32 = 0;
        let mut theme_picker_index: usize = 0;

        let filename = args.inputs.first().map(|s| s.as_str()).unwrap_or("stdin");
        let init_width = effective_width(width, args.toc);
        if args.slides {
            // Presentation mode: one tab per slide, navigated with ←/→/Space.
            // Frontmatter is stripped from the whole deck first — otherwise the
            // YAML header becomes slide 1.
            let deck = if args.frontmatter {
                source.clone()
            } else {
                crate::parser::frontmatter::strip_frontmatter(&source).1
            };
            for slide in crate::slides::split_slides(&deck) {
                tabs.push(build_tab(
                    slide, filename, &args, init_width, theme_gen, graphics,
                ));
            }
        } else {
            tabs.push(build_tab(
                source, filename, &args, init_width, theme_gen, graphics,
            ));
            for input in args.inputs.iter().skip(1) {
                if let Ok(src) = std::fs::read_to_string(input) {
                    tabs.push(build_tab(
                        src, input, &args, init_width, theme_gen, graphics,
                    ));
                }
            }
        }

        // --watch: spawn a file watcher for the current document if a real path is in play.
        let watcher: Option<crate::watch::FileWatcher> = if args.watch {
            match args.inputs.first() {
                Some(input) if is_local_file(input) => {
                    let path = std::path::PathBuf::from(input);
                    match crate::watch::FileWatcher::new(&path) {
                        Ok(w) => Some(w),
                        Err(e) => {
                            eprintln!("ink: failed to start file watcher: {e}");
                            None
                        }
                    }
                }
                _ => {
                    eprintln!("ink: --watch requires a local file path, ignoring");
                    None
                }
            }
        } else {
            None
        };

        // Find current theme index
        for (i, t) in THEME_LIST.iter().enumerate() {
            if *t == args.theme {
                theme_picker_index = i;
                break;
            }
        }

        let args_theme = args.theme.clone();
        Self {
            args,
            graphics,
            tabs,
            active_tab: 0,
            search: SearchState::new(),
            nav: NavHistory::default(),
            overlays: Overlays {
                open: Overlay::None,
                theme_picker_index,
            },
            selection: SelectionState {
                sel: None,
                visual_mode: false,
                dragging: false,
                drag_moved: false,
                last_click: None,
            },
            flash: None,
            notice: None,
            bar_rect: Rect::new(0, 0, 0, 0),
            doc_rect: Rect::new(0, 0, 0, 0),
            toc_rect: Rect::new(0, 0, 0, 0),
            theme_gen,
            watcher,
            file_missing: false,
            dirty: true,
            resize_pending: None,
            theme: DrawTheme::resolve(&args_theme, theme_gen),
        }
    }

    /// The theme to draw with, resolved again only when the theme's name or
    /// generation has changed since.
    fn theme(&mut self) -> std::rc::Rc<theme::Theme> {
        if self.theme.name != self.args.theme || self.theme.gen != self.theme_gen {
            self.theme = DrawTheme::resolve(&self.args.theme, self.theme_gen);
        }
        std::rc::Rc::clone(&self.theme.theme)
    }

    /// How the next key is read: by the open overlay, visual mode, the
    /// focused sidebar, slides, or ordinary reading.
    fn input_mode(&self) -> input::InputMode {
        let open = &self.overlays.open;
        let modal_popup = matches!(
            open,
            Overlay::Help | Overlay::ThemePicker | Overlay::Footnote { .. }
        );
        if self.search.active {
            input::InputMode::Search
        } else if matches!(open, Overlay::LinkHints { .. } | Overlay::CodeHints(_)) {
            input::InputMode::LinkHint
        } else if self.selection.visual_mode {
            input::InputMode::Visual
        } else if self.tabs[self.active_tab].toc.nav.focused && !modal_popup {
            if self.tabs[self.active_tab].toc.nav.filter.is_some() {
                input::InputMode::TocFilter
            } else {
                input::InputMode::Toc
            }
        } else if self.args.slides && !modal_popup {
            input::InputMode::Slides
        } else {
            input::InputMode::Normal
        }
    }

    /// Act on one input action: the open overlay or mode takes it first,
    /// anything left is an ordinary reader action. `Some` ends the reader.
    fn handle_action(
        &mut self,
        action: Action,
        terminal: &mut Tui,
        view: View,
    ) -> Result<Option<AppExit>> {
        // Any recognized action changes state → redraw on the next iteration.
        // An unbound key changes nothing, except that it closes the hints.
        let closes_hints = matches!(
            self.overlays.open,
            Overlay::LinkHints { .. } | Overlay::CodeHints(_)
        );
        if action != Action::None || closes_hints {
            self.dirty = true;
        }

        // The first key, click or wheel turn takes the update notice down,
        // and still does what it does: `q` quits at once, as always. A click
        // on the notice opens the release notes.
        if self.notice.is_some() {
            match action {
                Action::None | Action::Resize(..) => {}
                Action::MouseDrag(..) | Action::MouseUp(..) => {}
                Action::MouseDown(col, row) if self.bar_rect.contains(Position::new(col, row)) => {
                    if let Some((notice, _)) = self.notice.take() {
                        if let Some(url) = web_target(&notice.url) {
                            open_external(&url);
                        }
                    }
                    return Ok(None);
                }
                _ => self.notice = None,
            }
        }

        // The wheel scrolls what is under the pointer: the sidebar, or
        // (as an ordinary scroll) the document. With a popup open it goes to
        // the popup as a scroll, never to the sidebar underneath.
        let action = match action {
            Action::WheelUp(col, row) | Action::WheelDown(col, row)
                if self.toc_rect.contains(Position::new(col, row))
                    && !self.overlays.open.is_open() =>
            {
                let delta = if matches!(action, Action::WheelUp(..)) {
                    -3
                } else {
                    3
                };
                self.tabs[self.active_tab]
                    .toc
                    .scroll_by(delta, view.toc_rows);
                return Ok(None);
            }
            Action::WheelUp(..) => Action::ScrollUp(3),
            Action::WheelDown(..) => Action::ScrollDown(3),
            other => other,
        };

        // A resize re-lays out the document whatever is open on top of it.
        // The overlays below take the event as a key (or ignore it), so
        // schedule the rebuild here, before any of them returns. Debounced:
        // dragging a terminal edge fires dozens of resize events, and every
        // rebuild re-encodes all images, so `update` rebuilds once they stop.
        if matches!(action, Action::Resize(..)) {
            self.resize_pending = Some(Instant::now());
        }

        // An open popup is modal: it takes the action, whatever it is.
        match self.overlays.open {
            Overlay::None => {}
            // Any key closes help.
            Overlay::Help => {
                if action != Action::None {
                    self.overlays.open = Overlay::None;
                }
                return Ok(None);
            }
            // A label copies that block.
            Overlay::CodeHints(_) => {
                self.pick_code_hint(action);
                return Ok(None);
            }
            // A label opens (or copies) that link, Y switches between the
            // two, Esc cancels.
            Overlay::LinkHints { .. } => {
                self.pick_link_hint(action, terminal);
                return Ok(None);
            }
            Overlay::ThemePicker => {
                self.theme_picker_action(action, terminal, view)?;
                return Ok(None);
            }
            // A note a reload took away closes, and the key does what it
            // would have done without it.
            Overlay::Footnote { ref name, .. }
                if !self.tabs[self.active_tab]
                    .footnotes
                    .iter()
                    .any(|f| &f.name == name) =>
            {
                self.overlays.open = Overlay::None;
            }
            Overlay::Footnote { .. } => {
                self.footnote_action(action);
                return Ok(None);
            }
        }

        // Visual mode is modal: motions move the cursor end of the
        // selection, `y` copies it, Esc/q leaves without copying.
        if self.selection.visual_mode {
            self.visual_action(action, view);
            return Ok(None);
        }

        // The focused sidebar takes its own keys; anything else (mouse,
        // resize, wheel) falls through to the ordinary handling below.
        if let Action::Toc(key) = action {
            let tab = &mut self.tabs[self.active_tab];
            if let Some(i) = tab.toc.handle(key, view.toc_rows) {
                jump_to_heading(tab, &mut self.nav, i, view.viewport_height as usize);
            }
            return Ok(None);
        }

        // A confirmed search shows highlighted matches; the first Esc/q
        // dismisses them (vim/less convention) rather than quitting.
        if action == Action::ExitApp && !self.search.matches.is_empty() {
            self.search.deactivate();
            let current_offset = self.tabs[self.active_tab].scroll_offset;
            self.tabs[self.active_tab]
                .toc
                .update_selection(current_offset);
            return Ok(None);
        }

        if let Some(exit) = self.reader_action(action, terminal, view)? {
            return Ok(Some(exit));
        }

        let tab = &mut self.tabs[self.active_tab];
        tab.toc.update_selection_in(
            tab.scroll_offset,
            view.viewport_height as usize,
            tab.styled_lines.len(),
        );
        Ok(None)
    }

    /// A key in the footnote popup: scroll it, copy the note (`Y`), or close
    /// it with anything else.
    fn footnote_action(&mut self, action: Action) {
        let Overlay::Footnote { name, scroll } = &mut self.overlays.open else {
            return;
        };
        let tab = &self.tabs[self.active_tab];
        let Some(note) = tab.footnotes.iter().find(|f| &f.name == name) else {
            self.overlays.open = Overlay::None;
            return;
        };
        let rows = render::footnote_rect(self.doc_rect, note_width(note), note.lines.len())
            .height
            .saturating_sub(2) as usize;
        let max_scroll = note.lines.len().saturating_sub(rows);
        // A resize may have shrunk the note since the last key.
        *scroll = (*scroll).min(max_scroll);
        let page = rows.max(1);
        match action {
            Action::ScrollDown(n) => *scroll = (*scroll + n as usize).min(max_scroll),
            Action::ScrollUp(n) => *scroll = scroll.saturating_sub(n as usize),
            Action::PageDown => *scroll = (*scroll + page).min(max_scroll),
            Action::PageUp => *scroll = scroll.saturating_sub(page),
            Action::Home => *scroll = 0,
            Action::End => *scroll = max_scroll,
            Action::CopySection => {
                let text = note_text(note);
                let what = format!("footnote [^{name}]");
                self.flash = Some((copy_text(&text, self.args.clipboard, &what), Instant::now()));
                self.overlays.open = Overlay::None;
            }
            // Resizing re-lays out the note; keep it open.
            Action::Resize(..) | Action::None => {}
            _ => self.overlays.open = Overlay::None,
        }
    }

    /// Open the popup for footnote `name`, if the document has that note.
    fn open_footnote(&mut self, name: &str) {
        if self.tabs[self.active_tab]
            .footnotes
            .iter()
            .any(|f| f.name == name)
        {
            self.overlays.open = Overlay::Footnote {
                name: name.to_string(),
                scroll: 0,
            };
        }
    }

    /// A key in the code-block hint overlay. Any key closes it.
    fn pick_code_hint(&mut self, action: Action) {
        let Overlay::CodeHints(hints) = std::mem::take(&mut self.overlays.open) else {
            return;
        };
        if let Action::LinkHint(c) = action {
            if let Some(hint) = hints.iter().find(|h| h.label == c) {
                let what = if hint.lang.is_empty() {
                    "code block".to_string()
                } else {
                    format!("code block ({})", hint.lang)
                };
                self.flash = Some((
                    copy_text(&hint.source, self.args.clipboard, &what),
                    Instant::now(),
                ));
            }
        }
    }

    /// A key in the link-hint overlay. Anything but `Y` closes it.
    fn pick_link_hint(&mut self, action: Action, terminal: &mut Tui) {
        // Taken out, so it is closed unless put back below.
        let Overlay::LinkHints { hints, kind } = std::mem::take(&mut self.overlays.open) else {
            return;
        };
        match action {
            Action::HintCopyToggle => {
                self.overlays.open = Overlay::LinkHints {
                    hints,
                    kind: HintKind::CopyUrl,
                };
            }
            Action::LinkHint(c) => {
                if let Some(name) = hints
                    .iter()
                    .find(|h| h.label == c)
                    .and_then(|h| h.footnote.clone())
                {
                    // `Y` means copy: a footnote's letter then copies its note.
                    let note = self.tabs[self.active_tab]
                        .footnotes
                        .iter()
                        .find(|f| f.name == name);
                    match (kind, note) {
                        (HintKind::CopyUrl, Some(note)) => {
                            let what = format!("footnote [^{name}]");
                            self.flash = Some((
                                copy_text(&note_text(note), self.args.clipboard, &what),
                                Instant::now(),
                            ));
                        }
                        _ => self.open_footnote(&name),
                    }
                    return;
                }
                if let Some(hint) = hints.iter().find(|h| h.label == c) {
                    match kind {
                        HintKind::Open => {
                            if let Some(msg) = open_link(
                                &hint.url,
                                &mut self.tabs,
                                self.active_tab,
                                &mut self.nav,
                                &self.args,
                                terminal,
                                self.theme_gen,
                                self.graphics,
                            ) {
                                self.flash = Some((msg, Instant::now()));
                            }
                        }
                        HintKind::CopyUrl => {
                            self.flash = Some((
                                copy_text(&hint.url, self.args.clipboard, "link"),
                                Instant::now(),
                            ));
                        }
                    }
                }
            }
            _ => {}
        }
    }

    /// A key in the theme picker: move through the themes with a live
    /// preview, or close it and save the choice.
    fn theme_picker_action(
        &mut self,
        action: Action,
        terminal: &mut Tui,
        view: View,
    ) -> Result<()> {
        let current = self.overlays.theme_picker_index;
        let rows = view.viewport_height as usize;
        match action {
            Action::ExitApp | Action::CloseSearch => {
                // Closing keeps the previewed theme — persist it.
                self.overlays.open = Overlay::None;
                let _ = crate::config::set_theme(THEME_LIST[current]);
            }
            Action::ScrollDown(_) => {
                let next = (current + 1) % THEME_LIST.len();
                self.preview_theme(next, terminal.size()?.width, rows);
            }
            Action::ScrollUp(_) => {
                let previous = current.checked_sub(1).unwrap_or(THEME_LIST.len() - 1);
                self.preview_theme(previous, terminal.size()?.width, rows);
            }
            Action::SearchConfirm => {
                // Confirm theme selection and persist it to config.
                self.overlays.open = Overlay::None;
                let _ = crate::config::set_theme(THEME_LIST[current]);
            }
            _ => {}
        }
        Ok(())
    }

    /// A key in visual mode: move the cursor end of the selection, copy it
    /// (`y`), or leave without copying (Esc/q).
    fn visual_action(&mut self, action: Action, view: View) {
        let plain = &self.tabs[self.active_tab].plain;
        let Some(mut cursel) = self.selection.sel else {
            self.selection.visual_mode = false;
            return;
        };
        let cur = cursel.cursor;
        let line_text = plain.get(cur.line).map(|t| t.as_str()).unwrap_or("");
        let vh = view.viewport_height as usize;
        let mut moved = true;
        match action {
            Action::Yank => {
                let text = cursel.extract(plain);
                let what = format!("{} chars", text.chars().count());
                self.flash = Some((copy_text(&text, self.args.clipboard, &what), Instant::now()));
                self.selection.visual_mode = false;
                self.selection.sel = None;
                return;
            }
            Action::SelCancel | Action::ExitApp => {
                self.selection.visual_mode = false;
                self.selection.sel = None;
                return;
            }
            Action::SelectMode => cursel.mode = SelMode::Char,
            Action::SelectLineMode => {
                cursel.mode = if cursel.mode == SelMode::Line {
                    SelMode::Char
                } else {
                    SelMode::Line
                }
            }
            Action::SelDown(n) => cursel.cursor.line = cur.line.saturating_add(n as usize),
            Action::SelUp(n) => cursel.cursor.line = cur.line.saturating_sub(n as usize),
            Action::SelLeft(n) => cursel.cursor.col = cur.col.saturating_sub(n as usize),
            Action::SelRight(n) => cursel.cursor.col = cur.col.saturating_add(n as usize),
            Action::SelWordNext => cursel.cursor.col = selection::next_word_col(line_text, cur.col),
            Action::SelWordPrev => cursel.cursor.col = selection::prev_word_col(line_text, cur.col),
            Action::SelLineStart => cursel.cursor.col = 0,
            Action::SelLineEnd => {
                cursel.cursor.col = selection::line_width(line_text).saturating_sub(1)
            }
            Action::SelDocStart => cursel.cursor = Pos::new(0, 0),
            Action::SelDocEnd => {
                cursel.cursor = Pos::new(plain.len().saturating_sub(1), 0);
            }
            Action::SelPageDown => cursel.cursor.line = cur.line.saturating_add(vh.max(1) - 1),
            Action::SelPageUp => cursel.cursor.line = cur.line.saturating_sub(vh.max(1) - 1),
            _ => moved = false,
        }
        if moved {
            cursel.cursor = selection::clamp(cursel.cursor, plain);
            // Keep the moving end of the selection on screen.
            let scroll = &mut self.tabs[self.active_tab].scroll_offset;
            if cursel.cursor.line < *scroll {
                *scroll = cursel.cursor.line;
            } else if cursel.cursor.line >= *scroll + vh {
                *scroll = cursel.cursor.line + 1 - vh;
            }
            *scroll = (*scroll).min(view.max_scroll);
        }
        self.selection.sel = Some(cursel);
    }

    /// An action in ordinary reading, with no overlay or mode in the way.
    /// `Some` ends the reader.
    fn reader_action(
        &mut self,
        action: Action,
        terminal: &mut Tui,
        view: View,
    ) -> Result<Option<AppExit>> {
        let viewport_height = view.viewport_height;
        let max_scroll = view.max_scroll;
        match action {
            Action::ExitApp => return Ok(Some(AppExit::Quit)),
            Action::OpenBrowser => return Ok(Some(AppExit::BackToBrowser)),
            Action::CloseDoc => return Ok(Some(AppExit::BackToBrowser)),

            // Search
            Action::Search => {
                self.search.activate();
            }
            Action::CloseSearch => {
                self.search.deactivate();
            }
            Action::SearchConfirm => {
                // Keep matches visible but exit search input mode
                self.search.active = false;
            }
            Action::SearchInput(c) => {
                self.search.push_char(c);
                rescan(&mut self.search, &self.tabs[self.active_tab]);
                // Auto-jump to first match
                if let Some(line) = self.search.current_line() {
                    self.tabs[self.active_tab].scroll_offset = line.min(max_scroll);
                }
            }
            Action::SearchBackspace => {
                self.search.pop_char();
                rescan(&mut self.search, &self.tabs[self.active_tab]);
                if let Some(line) = self.search.current_line() {
                    self.tabs[self.active_tab].scroll_offset = line.min(max_scroll);
                }
            }
            Action::SearchNext => {
                self.search.next_match();
                if let Some(line) = self.search.current_line() {
                    self.tabs[self.active_tab].scroll_offset = line.min(max_scroll);
                }
            }
            Action::SearchPrev => {
                self.search.prev_match();
                if let Some(line) = self.search.current_line() {
                    self.tabs[self.active_tab].scroll_offset = line.min(max_scroll);
                }
            }

            // Scrolling
            Action::ScrollDown(n) => {
                let tab = &mut self.tabs[self.active_tab];
                tab.scroll_offset = tab.scroll_offset.saturating_add(n as usize).min(max_scroll);
            }
            Action::ScrollUp(n) => {
                // Clamp before subtracting: a stale offset past the end
                // (post-resize) must recover on the first upward scroll.
                let tab = &mut self.tabs[self.active_tab];
                tab.scroll_offset = tab.scroll_offset.min(max_scroll).saturating_sub(n as usize);
            }
            Action::PageDown => {
                let jump = (viewport_height as usize).saturating_sub(2); // keep 2 lines overlap
                let tab = &mut self.tabs[self.active_tab];
                tab.scroll_offset = tab.scroll_offset.saturating_add(jump).min(max_scroll);
            }
            Action::PageUp => {
                let jump = (viewport_height as usize).saturating_sub(2);
                let tab = &mut self.tabs[self.active_tab];
                tab.scroll_offset = tab.scroll_offset.min(max_scroll).saturating_sub(jump);
            }
            Action::Home => self.tabs[self.active_tab].scroll_offset = 0,
            Action::End => self.tabs[self.active_tab].scroll_offset = max_scroll,

            // Slides
            Action::SlideNext => {
                if self.active_tab + 1 < self.tabs.len() {
                    self.active_tab += 1;
                    self.show_active_tab(terminal, viewport_height)?;
                }
            }
            Action::SlidePrev => {
                if self.active_tab > 0 {
                    self.active_tab -= 1;
                    self.show_active_tab(terminal, viewport_height)?;
                }
            }

            // TOC
            Action::TocFocus => self.focus_toc(terminal, viewport_height)?,
            Action::ToggleToc => {
                self.tabs[self.active_tab].toc.toggle();
                rebuild_tab(
                    &mut self.tabs[self.active_tab],
                    &self.args,
                    terminal.size()?.width,
                    viewport_height as usize,
                    self.theme_gen,
                    self.graphics,
                );
                rescan(&mut self.search, &self.tabs[self.active_tab]);
            }

            // Help overlay
            Action::Help => {
                self.overlays.open = Overlay::Help;
            }

            // Theme picker
            Action::ThemePicker => {
                self.overlays.open = Overlay::ThemePicker;
            }

            // Link-hint mode: label every link in the viewport.
            Action::LinkMode => {
                let tab = &self.tabs[self.active_tab];
                let len = tab.styled_lines.len();
                let offset = tab.scroll_offset.min(len);
                let end = (offset + viewport_height as usize).min(len);
                let (mut hints, links_left) = collect_link_hints(&tab.styled_lines[offset..end]);
                let notes_left =
                    add_footnote_hints(&mut hints, &tab.styled_lines[offset..end], &tab.footnotes);
                // A click follows any link or footnote on screen; a letter
                // can only reach 26 of them. Say so, and point at the way out.
                let unlabeled = links_left + notes_left;
                if unlabeled > 0 {
                    let msg = if unlabeled == 1 {
                        "1 more link on screen has no letter; scroll or click it".to_string()
                    } else {
                        format!(
                            "{unlabeled} more links on screen have no letter; scroll or click them"
                        )
                    };
                    self.flash = Some((msg, Instant::now()));
                }
                // Each `f` starts out following links, whatever the last
                // one switched to with `Y`.
                if !hints.is_empty() {
                    self.overlays.open = Overlay::LinkHints {
                        hints,
                        kind: HintKind::Open,
                    };
                }
            }

            // After a confirmed search, n/N cycle matches (less/vim
            // convention); otherwise they jump between headings.
            Action::NextHeading => {
                if !self.search.matches.is_empty() {
                    self.search.next_match();
                    if let Some(line) = self.search.current_line() {
                        self.tabs[self.active_tab].scroll_offset = line.min(max_scroll);
                    }
                } else {
                    let tab = &mut self.tabs[self.active_tab];
                    let current = tab.scroll_offset;
                    if let Some(next) = tab
                        .toc
                        .headings
                        .iter()
                        .position(|h| h.line_index > current + 1)
                    {
                        let line = tab.toc.headings[next].line_index.saturating_sub(1);
                        tab.scroll_offset = line.min(max_scroll);
                        tab.toc.pinned = Some((next, tab.scroll_offset));
                    }
                }
            }
            Action::PrevHeading => {
                if !self.search.matches.is_empty() {
                    self.search.prev_match();
                    if let Some(line) = self.search.current_line() {
                        self.tabs[self.active_tab].scroll_offset = line.min(max_scroll);
                    }
                } else {
                    let tab = &mut self.tabs[self.active_tab];
                    let current = tab.scroll_offset;
                    if let Some(prev) = tab
                        .toc
                        .headings
                        .iter()
                        .rposition(|h| h.line_index + 1 < current)
                    {
                        let line = tab.toc.headings[prev].line_index.saturating_sub(1);
                        tab.scroll_offset = line.min(max_scroll);
                        tab.toc.pinned = Some((prev, tab.scroll_offset));
                    }
                }
            }

            // Links are handled via OSC 8 hyperlinks (Cmd+Click / Ctrl+Click)

            // Tabs — refresh the newly-active tab if it was laid out for a
            // stale width/theme (lazy rebuild).
            Action::NextTab if self.tabs.len() > 1 => {
                self.active_tab = (self.active_tab + 1) % self.tabs.len();
                self.show_active_tab(terminal, viewport_height)?;
            }
            Action::PrevTab if self.tabs.len() > 1 => {
                self.active_tab = if self.active_tab == 0 {
                    self.tabs.len() - 1
                } else {
                    self.active_tab - 1
                };
                self.show_active_tab(terminal, viewport_height)?;
            }

            // Follow the first link on screen that can be followed (web,
            // mail, a .md file or a #heading anchor), through the same
            // path as link-hint mode.
            Action::FollowLink => self.follow_first_link(terminal, viewport_height),

            // Navigation history
            Action::NavBack => {
                if let Some(entry) = self.nav.go_back(NavEntry::of(&self.tabs[self.active_tab])) {
                    restore_nav_entry(
                        &mut self.tabs[self.active_tab],
                        entry,
                        &self.args,
                        terminal.size()?.width,
                        self.theme_gen,
                        self.graphics,
                    );
                }
            }
            Action::NavForward => {
                if let Some(entry) = self
                    .nav
                    .go_forward(NavEntry::of(&self.tabs[self.active_tab]))
                {
                    restore_nav_entry(
                        &mut self.tabs[self.active_tab],
                        entry,
                        &self.args,
                        terminal.size()?.width,
                        self.theme_gen,
                        self.graphics,
                    );
                }
            }

            // Selection & clipboard
            Action::SelectMode | Action::SelectLineMode => {
                self.start_selection(action, viewport_height);
            }

            // Code-block hints: label every block touching the viewport.
            Action::CopyCode => self.label_code_blocks(viewport_height),

            // Open the file in $VISUAL/$EDITOR at the line on screen,
            // then reload it.
            Action::Edit => {
                let width = terminal.size()?.width;
                let msg = edit_in_editor(
                    terminal,
                    &mut self.tabs[self.active_tab],
                    &self.args,
                    viewport_height as usize,
                    width,
                    self.theme_gen,
                    self.graphics,
                );
                rescan(&mut self.search, &self.tabs[self.active_tab]);
                self.flash = msg.map(|m| (m, Instant::now()));
            }

            // Copy the section the viewport starts in, as markdown source.
            Action::CopySection => {
                let tab = &self.tabs[self.active_tab];
                let (text, what) = section_source(tab, viewport_height as usize);
                self.flash = Some((copy_text(&text, self.args.clipboard, &what), Instant::now()));
            }

            // Mouse selection. Only reachable when ink holds the mouse;
            // with `mouse_capture = false` these events never arrive and
            // the terminal's own selection keeps working.
            // A click on a sidebar row jumps to that heading.
            Action::MouseDown(col, row) if self.toc_rect.contains(Position::new(col, row)) => {
                let tab = &mut self.tabs[self.active_tab];
                tab.toc.leave();
                if let Some(i) = tab.toc.heading_at((row - self.toc_rect.y) as usize) {
                    jump_to_heading(tab, &mut self.nav, i, viewport_height as usize);
                }
            }
            Action::MouseDown(col, row) => self.mouse_down(col, row),
            Action::MouseDrag(col, row) => self.mouse_drag(col, row),
            Action::MouseUp(col, row) => self.mouse_up(col, row, terminal),

            _ => {}
        }
        Ok(None)
    }

    /// The active tab changed: refresh it if it was laid out for a stale
    /// width/theme (lazy rebuild), and search it.
    fn show_active_tab(&mut self, terminal: &mut Tui, viewport_height: u16) -> Result<()> {
        ensure_tab_current(
            &mut self.tabs[self.active_tab],
            &self.args,
            terminal.size()?.width,
            viewport_height as usize,
            self.theme_gen,
            self.graphics,
        );
        rescan(&mut self.search, &self.tabs[self.active_tab]);
        Ok(())
    }

    /// `o`: give the sidebar the keys, opening it first if it is closed.
    fn focus_toc(&mut self, terminal: &mut Tui, viewport_height: u16) -> Result<()> {
        let width = terminal.size()?.width;
        let tab = &mut self.tabs[self.active_tab];
        if tab.toc.headings.is_empty() {
            self.flash = Some(("no headings in this document".into(), Instant::now()));
        } else if !sidebar_shown(true, width) {
            self.flash = Some((
                "window too narrow for the table of contents".into(),
                Instant::now(),
            ));
        } else {
            if !tab.toc.visible {
                tab.toc.toggle();
                rebuild_tab(
                    tab,
                    &self.args,
                    width,
                    viewport_height as usize,
                    self.theme_gen,
                    self.graphics,
                );
                rescan(&mut self.search, tab);
            }
            tab.toc.update_selection(tab.scroll_offset);
            tab.toc.focus();
        }
        Ok(())
    }

    /// `Enter`: follow the first followable link on screen.
    fn follow_first_link(&mut self, terminal: &mut Tui, viewport_height: u16) {
        let tab = &self.tabs[self.active_tab];
        let found_link =
            first_followable_link(&tab.styled_lines, tab.scroll_offset, viewport_height)
                .map(str::to_string);
        match found_link {
            Some(link) => {
                if let Some(msg) = open_link(
                    &link,
                    &mut self.tabs,
                    self.active_tab,
                    &mut self.nav,
                    &self.args,
                    terminal,
                    self.theme_gen,
                    self.graphics,
                ) {
                    self.flash = Some((msg, Instant::now()));
                }
            }
            None => {
                self.flash = Some(("no links on screen".into(), Instant::now()));
            }
        }
    }

    /// `v` / `V`: enter visual mode with a fresh selection.
    fn start_selection(&mut self, action: Action, viewport_height: u16) {
        let mode = if action == Action::SelectLineMode {
            SelMode::Line
        } else {
            SelMode::Char
        };
        // Normal mode has no caret to inherit, so the selection
        // starts on the first line of the viewport that has text —
        // anchoring on the blank spacing above a heading looks
        // broken.
        let tab = &self.tabs[self.active_tab];
        let start = tab.scroll_offset.min(tab.plain.len().saturating_sub(1));
        let end = (start + viewport_height as usize).min(tab.plain.len());
        let line = (start..end)
            .find(|i| !tab.plain[*i].trim().is_empty())
            .unwrap_or(start);
        let col = tab
            .plain
            .get(line)
            .map_or(0, |t| selection::content_start_col(t));
        self.selection.sel = Some(Selection::new(Pos::new(line, col), mode));
        self.selection.visual_mode = true;
    }

    /// `c`: label every code block touching the viewport.
    fn label_code_blocks(&mut self, viewport_height: u16) {
        let tab = &self.tabs[self.active_tab];
        let top = tab.scroll_offset;
        let bottom = top + viewport_height as usize;
        let hints: Vec<CodeHint> = tab
            .code_blocks
            .iter()
            .filter(|b| b.line_index < bottom && b.line_index + b.rows > top)
            .zip('a'..='z')
            .map(|(b, label)| {
                // A block scrolled off the top keeps its label on
                // the first visible row.
                let row = b.line_index.max(top) - top;
                let width = tab
                    .plain
                    .get(b.line_index)
                    .map_or(0, |t| selection::line_width(t));
                CodeHint {
                    label,
                    row: row as u16,
                    col: width.saturating_sub(4) as u16,
                    lang: b.lang.clone(),
                    source: b.source.clone(),
                }
            })
            .collect();
        if hints.is_empty() {
            self.flash = Some(("no code blocks on screen".to_string(), Instant::now()));
        } else {
            self.overlays.open = Overlay::CodeHints(hints);
        }
    }

    /// A left press in the document: start a selection, by word or line on
    /// a double or triple click.
    fn mouse_down(&mut self, col: u16, row: u16) {
        self.tabs[self.active_tab].toc.leave();
        let sel = &mut self.selection;
        if let Some(pos) = screen_to_doc(self.doc_rect, &self.tabs[self.active_tab], col, row) {
            let clicks = match sel.last_click {
                Some((at, c, r, n))
                    if c == col && r == row && at.elapsed() < Duration::from_millis(400) =>
                {
                    n % 3 + 1
                }
                _ => 1,
            };
            sel.last_click = Some((Instant::now(), col, row, clicks));
            let plain = &self.tabs[self.active_tab].plain;
            let line_text = plain.get(pos.line).map(|t| t.as_str()).unwrap_or("");
            sel.sel = Some(match clicks {
                2 => {
                    let (from, to) = selection::word_bounds(line_text, pos.col);
                    Selection {
                        anchor: Pos::new(pos.line, from),
                        cursor: Pos::new(pos.line, to),
                        mode: SelMode::Char,
                    }
                }
                3 => Selection::new(pos, SelMode::Line),
                _ => Selection::new(pos, SelMode::Char),
            });
            // A double/triple click has already selected something;
            // release copies it without any drag.
            sel.drag_moved = clicks > 1;
            sel.dragging = true;
            sel.visual_mode = false;
        }
    }

    /// The pointer moved with the left button down: extend the selection.
    fn mouse_drag(&mut self, col: u16, row: u16) {
        let sel = &mut self.selection;
        if sel.dragging {
            if let Some(pos) = screen_to_doc(self.doc_rect, &self.tabs[self.active_tab], col, row) {
                if let Some(ref mut cursel) = sel.sel {
                    if pos != cursel.cursor {
                        sel.drag_moved = true;
                    }
                    cursel.cursor = pos;
                }
            }
        }
    }

    /// The left button came up: copy what a drag selected, or follow the
    /// link under a plain click.
    fn mouse_up(&mut self, col: u16, row: u16, terminal: &mut Tui) {
        let sel = &mut self.selection;
        // Pressed and released on one cell with no drag, and not
        // the second press of a double click.
        let clicked = sel.dragging
            && !sel.drag_moved
            && matches!(sel.last_click, Some((_, c, r, 1)) if c == col && r == row);
        sel.dragging = false;
        match sel.sel {
            // A plain click with no drag is a dismiss, not a copy.
            Some(_) if !sel.drag_moved => sel.sel = None,
            Some(cursel) => {
                let text = cursel.extract(&self.tabs[self.active_tab].plain);
                let what = format!("{} chars", text.chars().count());
                self.flash = Some((copy_text(&text, self.args.clipboard, &what), Instant::now()));
            }
            None => {}
        }
        self.selection.drag_moved = false;
        // A click on a footnote reference opens its note.
        let note = screen_to_doc(self.doc_rect, &self.tabs[self.active_tab], col, row)
            .filter(|_| clicked)
            .and_then(|pos| footnote_at(&self.tabs[self.active_tab], pos))
            .map(str::to_string);
        if let Some(name) = note {
            self.selection.last_click = None;
            self.open_footnote(&name);
            return;
        }
        // A click on a link follows it, the way `f` would.
        let link = screen_to_doc(self.doc_rect, &self.tabs[self.active_tab], col, row)
            .filter(|_| clicked)
            .and_then(|pos| link_at(&self.tabs[self.active_tab], pos))
            .map(str::to_string);
        if let Some(url) = link {
            // The page under the pointer changes: the next press
            // is a fresh click, not the second of a double.
            self.selection.last_click = None;
            if let Some(msg) = open_link(
                &url,
                &mut self.tabs,
                self.active_tab,
                &mut self.nav,
                &self.args,
                terminal,
                self.theme_gen,
                self.graphics,
            ) {
                self.flash = Some((msg, Instant::now()));
            }
        }
    }

    /// Catch up on what changed outside the input queue since the last
    /// turn (the watched file, a settled resize, the sidebar going away,
    /// an expired flash), and measure this turn's view. `size` is the
    /// terminal's, read once for the turn.
    fn update(&mut self, size: Size) -> View {
        // Top bar, separator and bottom bar.
        let viewport_height = size.height.saturating_sub(3);
        self.reload_watched_file(size.width, viewport_height);
        self.settle_resize(size.width, viewport_height);
        self.drop_hidden_toc_focus(size.width);
        self.expire_flash();
        self.expire_notice();

        // The heading list sits under the sidebar's title row.
        let toc_rows = viewport_height.saturating_sub(1) as usize;
        if self.tabs[self.active_tab].toc.visible {
            self.tabs[self.active_tab].toc.follow(toc_rows);
        }

        let tab = &self.tabs[self.active_tab];
        let total_lines = tab.styled_lines.len();
        let max_scroll = total_lines.saturating_sub(viewport_height as usize);
        View {
            viewport_height,
            toc_rows,
            total_lines,
            max_scroll,
        }
    }

    /// The terminal has another background than the one drawn for.
    fn background_changed(&mut self, width: u16, view: View) {
        if !theme::uses_background(&self.args.theme) {
            return;
        }
        self.theme_gen = self.theme_gen.wrapping_add(1);
        rebuild_tab(
            &mut self.tabs[self.active_tab],
            &self.args,
            width,
            view.viewport_height as usize,
            self.theme_gen,
            self.graphics,
        );
        self.dirty = true;
    }

    /// Switch the picker's preview to `index`. The first theme that looks at
    /// the terminal background has the terminal asked for it, if ink started
    /// in one that does not; the preview is redrawn when the answer is in.
    fn preview_theme(&mut self, index: usize, width: u16, viewport_height: usize) {
        self.overlays.theme_picker_index = index;
        self.args.theme = THEME_LIST[index].to_string();
        if theme::uses_background(&self.args.theme)
            && theme::detect::never_asked()
            && !theme::colorless()
        {
            theme::detect::request_refresh();
        }
        // Rebuild the visible tab now; others refresh lazily when switched
        // to (theme_gen marks them stale).
        self.theme_gen = self.theme_gen.wrapping_add(1);
        rebuild_tab(
            &mut self.tabs[self.active_tab],
            &self.args,
            width,
            viewport_height,
            self.theme_gen,
            self.graphics,
        );
    }

    /// --watch: if the current doc is the watched file and it changed, rebuild it.
    fn reload_watched_file(&mut self, width: u16, viewport_height: u16) {
        let (Some(w), Some(input)) = (self.watcher.as_ref(), self.args.inputs.first()) else {
            return;
        };
        let path = std::path::Path::new(input);
        if self.tabs[self.active_tab].filename == *input && w.check(path) {
            match std::fs::read_to_string(path) {
                Ok(new_source) if self.args.slides => {
                    let deck = if self.args.frontmatter {
                        new_source
                    } else {
                        crate::parser::frontmatter::strip_frontmatter(&new_source).1
                    };
                    let toc_visible = self.tabs[self.active_tab].toc.visible;
                    let term_w = effective_width(width, toc_visible);
                    let slides = crate::slides::split_slides(&deck);
                    if !slides.is_empty() {
                        self.tabs = slides
                            .into_iter()
                            .map(|sl| {
                                build_tab(
                                    sl,
                                    input,
                                    &self.args,
                                    term_w,
                                    self.theme_gen,
                                    self.graphics,
                                )
                            })
                            .collect();
                        self.active_tab = self.active_tab.min(self.tabs.len() - 1);
                        self.tabs[self.active_tab].toc.visible = toc_visible;
                    }
                    rescan(&mut self.search, &self.tabs[self.active_tab]);
                    self.file_missing = false;
                    self.dirty = true;
                }
                Ok(new_source) => {
                    reload_tab(
                        &mut self.tabs[self.active_tab],
                        new_source.into(),
                        Anchor::KeepOffset,
                        &self.args,
                        width,
                        viewport_height as usize,
                        self.theme_gen,
                        self.graphics,
                    );
                    rescan(&mut self.search, &self.tabs[self.active_tab]);
                    if self.file_missing {
                        self.file_missing = false;
                    }
                    self.dirty = true;
                }
                Err(_) => {
                    // File was deleted or renamed away. Keep the last-rendered content
                    // and surface the state in the status bar.
                    if !self.file_missing {
                        self.file_missing = true;
                        self.dirty = true;
                    }
                }
            }
        }
    }

    /// Debounced resize: rebuild once the flurry of events has settled.
    fn settle_resize(&mut self, width: u16, viewport_height: u16) {
        if let Some(t0) = self.resize_pending {
            if t0.elapsed() >= Duration::from_millis(80) {
                self.resize_pending = None;
                rebuild_tab(
                    &mut self.tabs[self.active_tab],
                    &self.args,
                    width,
                    viewport_height as usize,
                    self.theme_gen,
                    self.graphics,
                );
                rescan(&mut self.search, &self.tabs[self.active_tab]);
                self.dirty = true;
            }
        }
    }

    /// The sidebar is not drawn (the window shrank, or it was hidden):
    /// a focused TOC would take keys for an invisible cursor and keep its
    /// key reminder in the status bar. Give focus back to the document.
    fn drop_hidden_toc_focus(&mut self, width: u16) {
        let toc = &mut self.tabs[self.active_tab].toc;
        if toc.nav.focused && !sidebar_shown(toc.visible, width) {
            toc.leave();
            self.dirty = true;
        }
    }

    /// A copy message is worth two seconds of the status bar, no longer.
    fn expire_flash(&mut self) {
        if let Some((_, at)) = self.flash {
            if at.elapsed() >= Duration::from_secs(2) {
                self.flash = None;
                self.dirty = true;
            }
        }
    }

    /// The update notice is worth ten seconds of the status bar.
    fn expire_notice(&mut self) {
        if let Some((_, at)) = self.notice {
            if at.elapsed() >= Duration::from_secs(10) {
                self.notice = None;
                self.dirty = true;
            }
        }
    }

    /// Draw the reader, and mark it clean.
    fn draw(&mut self, terminal: &mut Tui, view: View) -> Result<()> {
        crate::title::set(&crate::title::for_document(
            &self.tabs[self.active_tab].filename,
        ));
        terminal.draw(|frame| self.render(frame, view))?;
        self.dirty = false;
        Ok(())
    }

    /// Lay out and paint one frame: bars, sidebar, document, images and
    /// overlays. Records where the document and the sidebar's heading list
    /// were drawn, for the mouse.
    fn render(&mut self, frame: &mut Frame, view: View) {
        let size = frame.area();
        let t = self.theme();
        let tab = &self.tabs[self.active_tab];

        // Fill entire frame with theme background color
        if let Some(ref bg_hex) = t.colors.bg {
            let bg_color = theme::hex_to_color(bg_hex);
            let bg_block = ratatui::widgets::Block::default().style(Style::default().bg(bg_color));
            frame.render_widget(bg_block, size);
        }

        // Guard against a terminal too small to lay out safely.
        if size.width < 20 || size.height < 6 {
            let msg = Paragraph::new("terminal too small")
                .alignment(Alignment::Center)
                .style(Style::default().fg(theme::hex_to_color(&t.colors.fg)));
            frame.render_widget(msg, size);
            return;
        }

        let vertical = Layout::default()
            .direction(Direction::Vertical)
            .constraints([
                Constraint::Length(1), // top bar: progress
                Constraint::Min(1),    // main content
                Constraint::Length(2), // separator + bottom bar
            ])
            .split(size);

        let top_bar_area = vertical[0];
        let main_area = vertical[1];
        let bottom_area = vertical[2];

        // Split bottom into separator line + bar
        let bottom_split = Layout::default()
            .direction(Direction::Vertical)
            .constraints([Constraint::Length(1), Constraint::Length(1)])
            .split(bottom_area);
        let separator_area = bottom_split[0];
        let bottom_bar_area = bottom_split[1];

        // Separator: ▔ chars in bar-bg on content-bg = half-row visual gap
        let bar_bg = theme::hex_to_color(&t.colors.status_bar_bg);
        let content_bg = t.colors.bg.as_ref().map(|b| theme::hex_to_color(b));
        let sep_style = if let Some(cbg) = content_bg {
            Style::default().fg(bar_bg).bg(cbg)
        } else {
            Style::default().fg(bar_bg)
        };
        let sep_line = Line::from(Span::styled(
            crate::glyphs::current()
                .separator
                .repeat(separator_area.width as usize),
            sep_style,
        ));
        frame.render_widget(Paragraph::new(vec![sep_line]), separator_area);

        // Top bar: filename + progress
        let tab_info = if self.tabs.len() > 1 {
            Some((self.active_tab, self.tabs.len()))
        } else {
            None
        };
        render::render_top_bar(
            frame,
            top_bar_area,
            &tab.filename,
            tab.scroll_offset,
            view.total_lines,
            view.viewport_height as usize,
            &t,
            tab_info,
        );

        let (toc_area, doc_area) = if sidebar_shown(tab.toc.visible, main_area.width) {
            let horizontal = Layout::default()
                .direction(Direction::Horizontal)
                .constraints([Constraint::Length(tab.toc.width), Constraint::Min(1)])
                .split(main_area);
            (Some(horizontal[0]), horizontal[1])
        } else {
            (None, main_area)
        };

        if let Some(toc_area) = toc_area {
            render::render_toc(frame, toc_area, &tab.toc, &t);
        }
        self.toc_rect = toc_area.map_or(Rect::default(), render::toc_list_area);

        // Remembered for the next mouse event: screen coordinates only
        // mean something relative to where the document was drawn.
        self.doc_rect = doc_area;

        // Render document (with search highlights and selection)
        render::render_styled_document_with_search(
            frame,
            doc_area,
            &tab.styled_lines,
            tab.scroll_offset,
            &self.search,
            self.selection.sel.as_ref(),
            &tab.plain,
            &t,
        );

        render_images(frame, tab, doc_area, &t);
        self.render_overlays(frame, main_area, doc_area, &t);
        self.bar_rect = bottom_bar_area;
        self.render_bottom_bar(frame, bottom_bar_area, tab_info, &t);
    }

    /// The theme picker, link-hint, code-hint and help overlays, whichever
    /// are open.
    fn render_overlays(
        &self,
        frame: &mut Frame,
        main_area: Rect,
        doc_area: Rect,
        t: &theme::Theme,
    ) {
        match &self.overlays.open {
            Overlay::None => {}
            Overlay::ThemePicker => render::render_theme_picker(
                frame,
                main_area,
                THEME_LIST,
                self.overlays.theme_picker_index,
                &self.args.theme,
                t,
            ),
            Overlay::LinkHints { hints, kind } => {
                let hints: Vec<(char, String, String)> = hints
                    .iter()
                    .map(|h| (h.label, h.caption.clone(), h.url.clone()))
                    .collect();
                let dash = crate::glyphs::current().dash;
                let title = match kind {
                    HintKind::Open => {
                        format!(
                            "Follow link {dash} press a letter, Y to copy instead, Esc to cancel"
                        )
                    }
                    HintKind::CopyUrl => {
                        format!("Copy link URL {dash} press a letter, Esc to cancel")
                    }
                };
                render::render_link_hints(frame, main_area, &hints, &title, t);
            }
            // Code-block hint labels, painted on the blocks themselves.
            Overlay::CodeHints(hints) => {
                let labels: Vec<(char, u16, u16)> =
                    hints.iter().map(|h| (h.label, h.row, h.col)).collect();
                render::render_code_hints(frame, doc_area, &labels, t);
            }
            Overlay::Help => render::render_help(frame, main_area, t),
            Overlay::Footnote { name, scroll } => {
                let tab = &self.tabs[self.active_tab];
                if let Some(note) = tab.footnotes.iter().find(|f| &f.name == name) {
                    let lines = render::styled_lines_to_ratatui_in(&note.lines, t);
                    render::render_footnote(
                        frame,
                        doc_area,
                        &format!("[^{name}]"),
                        &lines,
                        note_width(note),
                        *scroll,
                        t,
                    );
                }
            }
        }
    }

    fn render_bottom_bar(
        &self,
        frame: &mut Frame,
        bottom_bar_area: Rect,
        tab_info: Option<(usize, usize)>,
        t: &theme::Theme,
    ) {
        let tab = &self.tabs[self.active_tab];
        // Bottom bar: copy result OR search input OR keybindings + stats
        if let Some((ref msg, _)) = self.flash {
            render::render_flash_bar(frame, bottom_bar_area, msg, t);
        } else if self.search.active {
            render::render_search_bar(frame, bottom_bar_area, &self.search, t);
        } else if tab.toc.nav.focused {
            render::render_toc_bar(frame, bottom_bar_area, tab.toc.nav.filter.is_some(), t);
        } else if let Some((ref notice, _)) = self.notice {
            render::render_notice_bar(frame, bottom_bar_area, notice, t);
        } else {
            render::render_bottom_bar(
                frame,
                bottom_bar_area,
                t,
                &tab.filename,
                tab.word_count,
                tab.reading_time,
                self.tabs.len() > 1,
                tab_info,
                self.file_missing,
            );
        }
    }
}

/// Paint graphics-protocol images over their reserved blank rows.
/// SlicedImage self-clips to doc_area, so partially-scrolled images
/// (position.y negative or past the bottom) render correctly.
fn render_images(frame: &mut Frame, tab: &Tab, doc_area: Rect, t: &theme::Theme) {
    for img in &tab.images {
        let y = img.line_index as i64 - tab.scroll_offset as i64;
        // Skip images fully above or below the viewport.
        if y + img.rows as i64 <= 0 || y >= doc_area.height as i64 {
            continue;
        }
        match &img.protocol {
            Some(proto) => {
                let pos =
                    ratatui_image::sliced::SignedPosition::from((img.col_offset as i16, y as i16));
                frame.render_widget(
                    ratatui_image::sliced::SlicedImage::new(proto, pos),
                    doc_area,
                );
            }
            None if (0..doc_area.height as i64).contains(&y) => {
                // Encode failed: say so in the reserved space — a
                // silent blank gap reads as a rendering bug.
                frame.buffer_mut().set_string(
                    doc_area.x + img.col_offset,
                    doc_area.y + y as u16,
                    format!(
                        "{} (image could not be encoded for this terminal)",
                        crate::glyphs::current().image
                    ),
                    Style::default()
                        .fg(theme::hex_to_color(&t.colors.link_url))
                        .add_modifier(Modifier::ITALIC),
                );
            }
            None => {}
        }
    }
}

/// The reader's terminal.
type Tui = Terminal<CrosstermBackend<io::Stdout>>;

/// Sizes measured once per turn of the loop, before drawing and input.
#[derive(Debug, Clone, Copy)]
struct View {
    /// Rows for the document: the terminal less the top bar, the separator
    /// and the bottom bar.
    viewport_height: u16,
    /// Rows for the sidebar's heading list, under its title row.
    toc_rows: usize,
    total_lines: usize,
    max_scroll: usize,
}

fn run_inner(
    terminal: &mut Terminal<CrosstermBackend<io::Stdout>>,
    source: String,
    args: Args,
    graphics: &crate::graphics::Graphics,
    notice: Option<crate::whats_new::Notice>,
) -> Result<AppExit> {
    let size = terminal.size()?;
    let mut reader = Reader::new(source, args, graphics, size.width);
    reader.notice = notice.map(|n| (n, Instant::now()));
    // Actions handled since the last frame was drawn (or found clean), and
    // when that was.
    let mut undrawn = 0usize;
    let mut drawn_at = Instant::now();
    // One of those actions may have moved what is on screen (the sidebar,
    // another document, a resize). Mouse positions are read against where
    // things were last drawn, so a mouse action waits for a frame.
    let mut moved_layout = false;
    let mut failures = input::ReadFailures::default();
    loop {
        if termination_requested() {
            return Ok(AppExit::Quit);
        }
        let view = reader.update(terminal.size()?);

        // Input that is already waiting is handled before the next frame:
        // a held key or a burst of wheel events costs one draw, not one
        // each. Each action still sees the view measured after the one
        // before it. Capped by count and by time, so neither a flood of
        // input nor a run of slow actions (a held theme-picker key rebuilds
        // the document each step) holds the screen still.
        let catching_up = undrawn > 0
            && undrawn < INPUT_BATCH
            && drawn_at.elapsed() < INPUT_BATCH_TIME
            && input::pending();
        if !catching_up {
            if reader.dirty {
                reader.draw(terminal, view)?;
            }
            undrawn = 0;
            drawn_at = Instant::now();
            moved_layout = false;
        }

        // Handle input
        let timeout = if catching_up {
            Duration::ZERO
        } else {
            Duration::from_millis(50)
        };
        let read = input::poll_input(timeout, reader.input_mode());
        if let Some(input) = failures.check(read)? {
            let action = match input {
                input::Input::Action(action) => action,
                // The terminal may have switched between light and dark
                // while another window was in front.
                input::Input::FocusGained => {
                    if theme::uses_background(&reader.args.theme) && !theme::colorless() {
                        theme::detect::request_refresh();
                    }
                    continue;
                }
                input::Input::Background(reply) => {
                    if theme::detect::accept_reply(&reply) {
                        reader.background_changed(terminal.size()?.width, view);
                    }
                    continue;
                }
            };
            if moved_layout && is_pointer(&action) {
                if reader.dirty {
                    reader.draw(terminal, view)?;
                }
                undrawn = 0;
                drawn_at = Instant::now();
                moved_layout = false;
            }
            moved_layout |= !keeps_layout(&action);
            if let Some(exit) = reader.handle_action(action, terminal, view)? {
                return Ok(exit);
            }
            undrawn += 1;
        }
    }
}

/// Most actions handled from already-queued input before a frame is drawn.
const INPUT_BATCH: usize = 64;

/// Longest a batch of queued input goes on before a frame is drawn: about
/// two frames at 60 Hz.
const INPUT_BATCH_TIME: Duration = Duration::from_millis(33);

/// An action whose meaning depends on where on the screen it happened.
fn is_pointer(action: &Action) -> bool {
    matches!(
        action,
        Action::MouseDown(..)
            | Action::MouseDrag(..)
            | Action::MouseUp(..)
            | Action::WheelUp(..)
            | Action::WheelDown(..)
    )
}

/// An action that leaves the sidebar and the document where they are on
/// screen, so a mouse action after it may be read against the last frame.
fn keeps_layout(action: &Action) -> bool {
    matches!(
        action,
        Action::None
            | Action::ScrollUp(_)
            | Action::ScrollDown(_)
            | Action::WheelUp(..)
            | Action::WheelDown(..)
            | Action::MouseDrag(..)
    )
}

/// Put `text` on the clipboard and return the message for the status bar.
///
/// `what` names the thing copied ("84 chars", "code block (bash)") so every
/// copy path reports itself the same way.
fn copy_text(text: &str, mode: ClipboardMode, what: &str) -> String {
    match clipboard::copy(&crate::sanitize::sanitize_copy(text), mode) {
        CopyOutcome::Copied => format!("copied {what}"),
        CopyOutcome::Disabled => "clipboard disabled in config".to_string(),
        CopyOutcome::Empty => "nothing to copy".to_string(),
        CopyOutcome::TooLarge => "selection too large for clipboard".to_string(),
        CopyOutcome::Failed => "clipboard unavailable".to_string(),
    }
}

/// Translate a screen cell to a document position, or `None` when the click
/// landed outside the document area (top bar, TOC sidebar, status bar).
fn screen_to_doc(area: Rect, tab: &Tab, col: u16, row: u16) -> Option<Pos> {
    if area.width == 0
        || col < area.x
        || row < area.y
        || col >= area.x + area.width
        || row >= area.y + area.height
    {
        return None;
    }
    let line = tab.scroll_offset + (row - area.y) as usize;
    if line >= tab.plain.len() {
        return None;
    }
    // Snap to the start of the grapheme under the pointer, so clicking the
    // right half of a wide character selects that character.
    let col = selection::snap_col(&tab.plain[line], (col - area.x) as usize);
    Some(Pos::new(line, col))
}

/// Why a document cannot be opened in an editor, or `None` when it can.
fn not_editable(tab: &Tab) -> Option<String> {
    if tab.filename == "stdin" || tab.filename == "-" {
        Some("nothing to edit: document came from stdin".into())
    } else if !is_local_file(&tab.filename) {
        Some("nothing to edit: document came from a URL".into())
    } else if tab.mtime.is_none() {
        Some(format!("nothing to edit: {} is not a file", tab.filename))
    } else {
        None
    }
}

/// The heading the viewport is in: the last one at or above its top (one
/// on the second row counts, as for the TOC), with its index.
fn viewport_heading(tab: &Tab) -> Option<(usize, &crate::toc::TocEntry)> {
    let i = tab.toc.current_heading(tab.scroll_offset)?;
    Some((i, &tab.toc.headings[i]))
}

/// The 1-based line of the file to open the editor at, for the top of the
/// viewport.
///
/// Layout records source positions for headings only, so this is the line
/// of the heading the viewport is in (line 1 at the very top of the
/// document), not the exact line on screen. The line is only trusted when
/// the file on disk (`file`) still has, at that line, what the document was
/// loaded from; otherwise there is no line.
fn editor_line(tab: &Tab, file: &str) -> Option<usize> {
    let content_line = match viewport_heading(tab) {
        Some((_, h)) => h.source_line,
        None if tab.scroll_offset == 0 => 1,
        None => return None,
    };
    let line = content_line.checked_add(tab.line_offset?)?;
    let loaded = tab.source.lines().nth(line.checked_sub(1)?)?;
    (file.lines().nth(line - 1) == Some(loaded)).then_some(line)
}

/// Suspend the TUI, run the editor on the current file, and restore the TUI
/// and reload the file. Returns the message for the status bar.
#[allow(clippy::too_many_arguments)]
fn edit_in_editor(
    terminal: &mut Terminal<CrosstermBackend<io::Stdout>>,
    tab: &mut Tab,
    args: &Args,
    viewport: usize,
    term_width: u16,
    gen: u32,
    graphics: &crate::graphics::Graphics,
) -> Option<String> {
    if let Some(why) = not_editable(tab) {
        return Some(why);
    }
    let on_disk = std::fs::read_to_string(&tab.filename).unwrap_or_default();
    let line = editor_line(tab, &on_disk);
    let command = crate::editor::editor_command(
        std::env::var("VISUAL").ok().as_deref(),
        std::env::var("EDITOR").ok().as_deref(),
    );
    let Some(argv) = crate::editor::editor_argv(&command, &tab.filename, line) else {
        return Some("no editor: set $VISUAL or $EDITOR".into());
    };
    let outcome = run_suspended(terminal, &argv, args.mouse_capture);
    let reload = reload_after_edit(tab, args, viewport, term_width, gen, graphics);
    match (outcome, reload) {
        (Err(e), _) | (_, Err(e)) => Some(e),
        (Ok(status), Ok(())) if !status.success() => Some(editor_failure(&argv[0], status)),
        (Ok(_), Ok(())) => Some(format!("reloaded {}", short_name(&tab.filename))),
    }
}

fn short_name(path: &str) -> &str {
    std::path::Path::new(path)
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or(path)
}

fn editor_failure(program: &str, status: std::process::ExitStatus) -> String {
    #[cfg(unix)]
    {
        use std::os::unix::process::ExitStatusExt;
        if let Some(sig) = status.signal() {
            return format!("{} was killed by signal {sig}", short_name(program));
        }
    }
    match status.code() {
        Some(code) => format!("{} exited with status {code}", short_name(program)),
        None => format!("{} failed", short_name(program)),
    }
}

/// Hand the terminal to `argv` and take it back: the same restore and setup
/// as exit and startup, so every path (the editor failing to start, exiting
/// non-zero, killed by a signal) ends with the TUI restored. Ctrl-C is the
/// editor's while it runs.
fn run_suspended(
    terminal: &mut Terminal<CrosstermBackend<io::Stdout>>,
    argv: &[String],
    mouse_capture: bool,
) -> Result<std::process::ExitStatus, String> {
    input::settle_reply();
    let _ = restore_terminal();
    #[cfg(unix)]
    term_signal::suspend();
    // Windows: std only tries `<name>.exe`, so find `code.cmd` and the like
    // on PATH ourselves (see `editor::resolve_program`).
    #[cfg(windows)]
    let program: std::ffi::OsString = crate::editor::resolve_program(
        &argv[0],
        std::env::var("PATH").ok().as_deref(),
        std::env::var("PATHEXT").ok().as_deref(),
        |p| p.is_file(),
    )
    .map_or_else(|| argv[0].clone().into(), Into::into);
    #[cfg(not(windows))]
    let program = &argv[0];
    // A `.bat`/`.cmd` argument std cannot quote safely is an error here
    // (shown in the status bar), never handed to cmd.exe unescaped.
    let status = std::process::Command::new(program)
        .args(&argv[1..])
        .status();
    #[cfg(unix)]
    term_signal::resume();
    // An answer later than that went to the editor.
    theme::detect::forget_reply();
    let back = enter_tui(mouse_capture).and_then(|()| {
        // Everything on screen is gone: a fresh terminal has no previous
        // frame to diff against, so the next draw repaints every cell.
        // (`Terminal::clear` would ask the terminal for its cursor position
        // and stall on one that does not answer.)
        execute!(
            io::stdout(),
            crossterm::terminal::Clear(crossterm::terminal::ClearType::All)
        )?;
        *terminal = Terminal::new(CrosstermBackend::new(io::stdout()))?;
        Ok(())
    });
    back.map_err(|e| format!("could not restore the terminal: {e}"))?;
    status.map_err(|e| format!("could not run {}: {e}", argv[0]))
}

/// Re-read an edited file and keep the reader where it was: on the same
/// heading (matched by text and occurrence, so lines added above it do not
/// matter) at the same distance below it, or at the same offset when there
/// is no such heading.
fn reload_after_edit(
    tab: &mut Tab,
    args: &Args,
    viewport: usize,
    term_width: u16,
    gen: u32,
    graphics: &crate::graphics::Graphics,
) -> Result<(), String> {
    let src = std::fs::read_to_string(&tab.filename)
        .map_err(|e| format!("cannot reload {}: {e}", short_name(&tab.filename)))?;
    reload_tab(
        tab,
        src.into(),
        Anchor::Heading,
        args,
        term_width,
        viewport,
        gen,
        graphics,
    );
    Ok(())
}

/// Where [`reload_tab`] puts the reader in the new layout.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Anchor {
    /// The same line offset (`--watch`, a re-layout of the same source).
    KeepOffset,
    /// The same heading (by text and occurrence) at the same distance below
    /// it, else the same offset (after `e`: lines may have been added above).
    Heading,
}

/// Lay `tab` out again from `source`: the one way a tab is rebuilt, for a
/// re-layout (`rebuild_tab`), `--watch` and a reload after `e`. Keeps the
/// sidebar's visibility and interaction state, places the reader by
/// `anchor`, clamps the offset like every scroll does (the last screen
/// full: `len - viewport`, not below 0), and re-selects the current heading.
/// The caller refreshes search matches, which live outside the tab.
#[allow(clippy::too_many_arguments)]
fn reload_tab(
    tab: &mut Tab,
    source: Arc<str>,
    anchor: Anchor,
    args: &Args,
    term_width: u16,
    viewport: usize,
    gen: u32,
    graphics: &crate::graphics::Graphics,
) {
    let heading = (anchor == Anchor::Heading)
        .then(|| viewport_heading(tab))
        .flatten()
        .map(|(i, h)| {
            let nth = tab.toc.headings[..i]
                .iter()
                .filter(|o| o.text == h.text)
                .count();
            (
                h.text.clone(),
                nth,
                tab.scroll_offset as isize - h.line_index as isize,
            )
        });
    let scroll = tab.scroll_offset;
    let toc_visible = tab.toc.visible;
    let toc_nav = std::mem::take(&mut tab.toc.nav);
    let filename = tab.filename.clone();
    *tab = build_tab(
        source,
        &filename,
        args,
        effective_width(term_width, toc_visible),
        gen,
        graphics,
    );
    tab.toc.visible = toc_visible;
    tab.toc.inherit(toc_nav);
    let same_heading = heading.and_then(|(text, nth, delta)| {
        let h = tab
            .toc
            .headings
            .iter()
            .filter(|h| h.text == text)
            .nth(nth)?;
        Some((h.line_index as isize + delta).max(0) as usize)
    });
    let max_scroll = tab.styled_lines.len().saturating_sub(viewport);
    tab.scroll_offset = same_heading.unwrap_or(scroll).min(max_scroll);
    tab.toc.update_selection(tab.scroll_offset);
}

/// The link under a document position, if any: the `link_url` of the span
/// covering that display column (wide characters count as two columns,
/// and the left margin is part of the line).
fn link_at(tab: &Tab, pos: Pos) -> Option<&str> {
    use unicode_width::UnicodeWidthStr;
    let mut start = 0;
    for span in &tab.styled_lines.get(pos.line)?.spans {
        let end = start + span.text.width();
        if pos.col < end {
            return span.style.link_url.as_deref();
        }
        start = end;
    }
    None
}

/// The footnote reference under a document position, if any.
fn footnote_at(tab: &Tab, pos: Pos) -> Option<&str> {
    use unicode_width::UnicodeWidthStr;
    let mut start = 0;
    for span in &tab.styled_lines.get(pos.line)?.spans {
        let end = start + span.text.width();
        if pos.col < end {
            return span.style.footnote.as_deref();
        }
        start = end;
    }
    None
}

/// The widest line of a laid-out footnote, in columns.
fn note_width(note: &crate::layout::FootnoteSpec) -> usize {
    note.lines.iter().map(|l| l.width()).max().unwrap_or(0)
}

/// A footnote's text as plain lines, for the clipboard.
fn note_text(note: &crate::layout::FootnoteSpec) -> String {
    note.lines
        .iter()
        .map(|l| {
            l.spans
                .iter()
                .map(|s| s.text.as_str())
                .collect::<String>()
                .trim_end()
                .to_string()
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// Label the footnote references on screen after the links, one hint per
/// note, with the start of the note as its caption. Returns how many notes
/// were left without a letter, as [`collect_link_hints`] does for links.
fn add_footnote_hints(
    hints: &mut Vec<LinkHint>,
    lines: &[crate::layout::StyledLine],
    notes: &[crate::layout::FootnoteSpec],
) -> usize {
    let mut label = hints.last().map_or(b'a', |h| h.label as u8 + 1);
    let mut unlabeled: Vec<&str> = Vec::new();
    for span in lines.iter().flat_map(|l| &l.spans) {
        let Some(name) = span.style.footnote.as_deref() else {
            continue;
        };
        if hints.iter().any(|h| h.footnote.as_deref() == Some(name)) {
            continue;
        }
        let Some(note) = notes.iter().find(|n| n.name == name) else {
            continue;
        };
        if label > b'z' {
            if !unlabeled.contains(&name) {
                unlabeled.push(name);
            }
            continue;
        }
        let text = note_text(note);
        let caption = text.split_whitespace().collect::<Vec<_>>().join(" ");
        hints.push(LinkHint {
            label: label as char,
            url: format!("[^{name}]"),
            footnote: Some(name.to_string()),
            caption,
        });
        label += 1;
    }
    unlabeled.len()
}

/// Scroll to heading `i` of the TOC, framed the way `n`/`N` frame a heading,
/// and record where the reader was so `[` comes back.
fn jump_to_heading(tab: &mut Tab, nav: &mut NavHistory, i: usize, viewport: usize) {
    let Some(h) = tab.toc.headings.get(i) else {
        return;
    };
    let max_scroll = tab.styled_lines.len().saturating_sub(viewport);
    let line = h.line_index.saturating_sub(1).min(max_scroll);
    if line != tab.scroll_offset {
        nav.record(NavEntry::of(tab));
        tab.scroll_offset = line;
    }
    // Near the end the view can't scroll this heading to the top; it is
    // still the one the reader asked for.
    tab.toc.pinned = Some((i, line));
    tab.toc
        .update_selection_in(line, viewport, tab.styled_lines.len());
}

/// The markdown source of the section the viewport currently starts in, plus a
/// label for the status bar.
///
/// A section runs from its heading to the next heading of the same or higher
/// level — a `##` copies its `###` subsections along with it. A document with
/// no headings copies whole.
fn section_source(tab: &Tab, viewport_height: usize) -> (String, String) {
    let headings = &tab.toc.headings;
    let lines: Vec<&str> = tab.content.lines().collect();
    let Some(current) = headings.get(tab.toc.selected) else {
        return (tab.content.clone(), "document".to_string());
    };
    // `toc.selected` is the last heading at or above the viewport top, and
    // falls back to the first heading when the reader is still above it. In
    // that case the section only counts if its heading is actually on screen;
    // otherwise there is no current section and the whole document is the
    // honest answer.
    if tab.toc.selected == 0
        && current.line_index > tab.scroll_offset
        && current.line_index >= tab.scroll_offset + viewport_height
    {
        return (tab.content.clone(), "document".to_string());
    }
    // sourcepos lines are 1-based.
    let start = current.source_line.saturating_sub(1);
    let end = headings
        .iter()
        .skip(tab.toc.selected + 1)
        .find(|h| h.level <= current.level)
        .map(|h| h.source_line.saturating_sub(1))
        .unwrap_or(lines.len());
    if start >= lines.len() {
        return (String::new(), "nothing".to_string());
    }
    let body = lines[start..end.min(lines.len())]
        .join("\n")
        .trim_end()
        .to_string();
    (body, format!("section \"{}\"", current.text))
}

fn is_local_file(input: &str) -> bool {
    !input.starts_with("http://") && !input.starts_with("https://") && input != "stdin"
}

/// Collect one hint per distinct link URL in the given (visible) lines,
/// labeled a, b, c… Adjacent spans sharing a URL collapse to one hint.
///
/// Each hint carries the link's caption: the text of its consecutive spans,
/// continued across a line wrap when the next line opens with the same link.
///
/// Only the letters `a`..`z` can label a link, so a screen with more
/// distinct links than that has some left over. The second value counts
/// them, so the reader can be told instead of finding a link they can click
/// but not select.
fn collect_link_hints(lines: &[crate::layout::StyledLine]) -> (Vec<LinkHint>, usize) {
    let mut hints: Vec<LinkHint> = Vec::new();
    let mut labels = b'a';
    // Distinct destinations that found no letter.
    let mut unlabeled: Vec<&str> = Vec::new();
    // The hint whose link ran to the end of the previous line, if any.
    let mut open_at_eol: Option<usize> = None;
    for line in lines {
        let carried = open_at_eol.take();
        // The hint the current run of link spans feeds, and its URL.
        let mut current: Option<(usize, &str)> = None;
        let mut at_line_start = true;
        // The hint fed by the last link on this line, while nothing but
        // blank padding has followed it.
        let mut tail: Option<usize> = None;
        for span in &line.spans {
            let blank = span.text.trim().is_empty();
            let Some(url) = span.style.link_url.as_deref() else {
                // Any unlinked span ends the run, so `[a](u) [b](u)` stays
                // two links rather than one caption reading "ab".
                current = None;
                if !blank {
                    at_line_start = false;
                    tail = None;
                }
                continue;
            };
            if let Some((i, _)) = current.filter(|&(_, u)| u == url) {
                hints[i].caption.push_str(&span.text);
                continue;
            }
            if let Some(i) = carried.filter(|&i| at_line_start && hints[i].url == url) {
                hints[i].caption.push(' ');
                hints[i].caption.push_str(&span.text);
                current = Some((i, url));
            } else if hints.iter().any(|h| h.url == url) {
                // Already labeled; this repeat contributes no caption.
                current = None;
            } else if labels > b'z' {
                // Out of letters: keep reading, only to count what is left.
                if !unlabeled.contains(&url) {
                    unlabeled.push(url);
                }
                current = None;
            } else {
                hints.push(LinkHint {
                    label: labels as char,
                    url: url.to_string(),
                    footnote: None,
                    caption: span.text.clone(),
                });
                labels += 1;
                current = Some((hints.len() - 1, url));
            }
            tail = current.map(|(i, _)| i);
            at_line_start = false;
        }
        open_at_eol = tail;
    }
    for hint in &mut hints {
        hint.caption = link_caption(&hint.caption, &hint.url);
    }
    (hints, unlabeled.len())
}

/// Collapse whitespace in a raw link caption, and drop it when it only
/// repeats the URL (an autolink, a bare URL, or a `mailto:` address).
fn link_caption(raw: &str, url: &str) -> String {
    let caption = raw.split_whitespace().collect::<Vec<_>>().join(" ");
    let squashed: String = caption.split(' ').collect();
    let bare_url = url.strip_prefix("mailto:").unwrap_or(url);
    if squashed == url || squashed == bare_url {
        String::new()
    } else {
        caption
    }
}

/// Act on a chosen link — the one path for link-hint mode and `Enter`.
///
/// Hands a web or mail URL to the OS. With `INK_OPEN_LOG` set, the URL is
/// appended to that file instead, so tests that follow links never start a
/// browser on the machine running them.
fn open_external(url: &str) {
    if let Some(log) = std::env::var_os("INK_OPEN_LOG") {
        use std::io::Write;
        if let Ok(mut f) = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(log)
        {
            let _ = writeln!(f, "{url}");
        }
        return;
    }
    let _ = open::that_detached(url);
}

/// Web/mail URLs open in the default handler. A local `.md` link replaces the
/// tab in place (any readable path, same trust model as images); a `#frag`
/// suffix then scrolls to that heading, and a bare `#frag` scrolls the
/// current document. Every in-ink move is recorded in `nav` first, scroll
/// position included, so `[` comes back to the exact spot.
///
/// Returns a status message to flash when the link leads nowhere.
#[allow(clippy::too_many_arguments)]
fn open_link(
    url: &str,
    tabs: &mut [Tab],
    active_tab: usize,
    nav: &mut NavHistory,
    args: &Args,
    terminal: &mut Terminal<CrosstermBackend<io::Stdout>>,
    gen: u32,
    graphics: &crate::graphics::Graphics,
) -> Option<String> {
    // Web / mail: hand off to the OS.
    if let Some(safe) = web_target(url) {
        open_external(&safe);
        return None;
    }
    if !is_followable_local(url) {
        return Some(format!("cannot follow {url}"));
    }
    let size = terminal.size().ok();
    let viewport = size.map(|s| s.height.saturating_sub(3)).unwrap_or(24) as usize;

    if let Some(fragment) = url.strip_prefix('#') {
        let tab = &mut tabs[active_tab];
        let Some(line) = heading_scroll(tab, fragment, viewport) else {
            return Some(format!("no heading #{fragment}"));
        };
        nav.record(NavEntry::of(tab));
        tab.scroll_offset = line;
        return None;
    }

    let base = std::path::Path::new(&tabs[active_tab].filename)
        .parent()
        .unwrap_or(std::path::Path::new("."))
        .to_path_buf();
    let Some((src, target, path, fragment)) = read_link_target(&base, url) else {
        let shown = link_targets(url).last().map_or(url, |(path, _)| *path);
        return Some(format!("cannot open {shown}"));
    };
    nav.record(NavEntry::of(&tabs[active_tab]));
    let tab = &mut tabs[active_tab];
    replace_tab_keeping_toc(
        tab,
        src,
        target.to_str().unwrap_or(path),
        args,
        size.map(|s| s.width).unwrap_or(80),
        gen,
        graphics,
    );
    let fragment = fragment.filter(|f| !f.is_empty())?;
    match heading_scroll(tab, fragment, viewport) {
        Some(line) => {
            tab.scroll_offset = line;
            None
        }
        None => Some(format!("no heading #{fragment}")),
    }
}

/// A web or mail link, as handed to the OS. (URLs are already
/// scheme-validated by sanitize_url during layout, but re-check
/// defensively.)
fn web_target(url: &str) -> Option<String> {
    let safe = crate::sanitize::sanitize_url(url)?;
    let lower = safe.to_ascii_lowercase();
    (lower.starts_with("http://") || lower.starts_with("https://") || lower.starts_with("mailto:"))
        .then_some(safe)
}

/// The first link `Enter` can follow among the `height` lines from
/// `offset`: a web or mail link, or one ink follows itself.
fn first_followable_link(
    lines: &[crate::layout::StyledLine],
    offset: usize,
    height: u16,
) -> Option<&str> {
    lines
        .iter()
        .skip(offset)
        .take(height as usize)
        .flat_map(|line| &line.spans)
        .filter_map(|span| span.style.link_url.as_deref())
        .find(|url| web_target(url).is_some() || is_followable_local(url))
}

/// Links ink follows itself: a local markdown file, optionally with a
/// `#heading` suffix, or a bare `#heading` in the current document.
fn is_followable_local(url: &str) -> bool {
    match url.strip_prefix('#') {
        Some(fragment) => !fragment.is_empty(),
        None => !link_targets(url).is_empty(),
    }
}

/// Read the file a local link points at, relative to `base`: the first of
/// [`link_targets`] whose file exists wins, so a `#` that is part of the
/// name (`c#-notes.md`) is not taken for a fragment. Returns the source, the
/// resolved path, the link's file part and its fragment.
fn read_link_target<'u>(
    base: &std::path::Path,
    url: &'u str,
) -> Option<(String, std::path::PathBuf, &'u str, Option<&'u str>)> {
    link_targets(url).into_iter().find_map(|(path, fragment)| {
        let target = crate::sanitize::resolve_local_exact(base, path)?;
        let src = std::fs::read_to_string(&target).ok()?;
        Some((src, target, path, fragment))
    })
}

/// The ways to read a local link as (markdown file, fragment), most literal
/// first: the whole link as a file name (`#` is legal in names, and `%23`
/// is decoded when resolving), then split at the last `#`, then at the
/// first. Readings whose file part is not markdown are dropped.
fn link_targets(url: &str) -> Vec<(&str, Option<&str>)> {
    let mut out = vec![(url, None)];
    for i in [url.rfind('#'), url.find('#')].into_iter().flatten() {
        let reading = (&url[..i], Some(&url[i + 1..]));
        if !out.contains(&reading) {
            out.push(reading);
        }
    }
    out.retain(|(path, _)| {
        let lower = path.to_ascii_lowercase();
        !lower.contains("://") && (lower.ends_with(".md") || lower.ends_with(".markdown"))
    });
    out
}

/// GitHub-style anchor for a heading: lowercased, whitespace to `-`, every
/// other character that is not alphanumeric, `-` or `_` dropped.
fn heading_slug(text: &str) -> String {
    text.trim()
        .to_lowercase()
        .chars()
        .filter_map(|c| {
            if c.is_alphanumeric() || c == '-' || c == '_' {
                Some(c)
            } else if c.is_whitespace() {
                Some('-')
            } else {
                None
            }
        })
        .collect()
}

/// Anchors for a document's headings in order. Repeats get `-1`, `-2`, …
/// suffixes the way GitHub numbers them, skipping any already taken.
fn heading_slugs<'a>(texts: impl IntoIterator<Item = &'a str>) -> Vec<String> {
    let mut taken = std::collections::HashSet::new();
    texts
        .into_iter()
        .map(|text| {
            let base = heading_slug(text);
            let mut slug = base.clone();
            let mut n = 0;
            while !taken.insert(slug.clone()) {
                n += 1;
                slug = format!("{base}-{n}");
            }
            slug
        })
        .collect()
}

/// Index of the heading a `#fragment` names. The fragment is percent-decoded
/// and normalized like a heading, so `#My%20Notes` finds "My Notes".
fn find_heading<'a>(texts: impl IntoIterator<Item = &'a str>, fragment: &str) -> Option<usize> {
    let decoded = crate::sanitize::percent_decode(fragment).unwrap_or_else(|| fragment.to_string());
    let wanted = heading_slug(&decoded);
    if wanted.is_empty() {
        return None;
    }
    heading_slugs(texts).iter().position(|slug| *slug == wanted)
}

/// Scroll offset that puts the heading named by `fragment` at the top of the
/// viewport, framed the way `n`/`N` heading jumps frame it.
fn heading_scroll(tab: &Tab, fragment: &str, viewport: usize) -> Option<usize> {
    let anchors = &tab.anchors;
    let i = find_heading(anchors.iter().map(|(text, _)| text.as_str()), fragment)?;
    let max_scroll = tab.styled_lines.len().saturating_sub(viewport);
    Some(anchors[i].1.saturating_sub(1).min(max_scroll))
}

/// Show a history entry: the same document just scrolls back; anything else
/// is rebuilt from the source the entry carries — or, for a local file that
/// has changed on disk since, from the file (as v0.8.0 always did).
fn restore_nav_entry(
    tab: &mut Tab,
    mut entry: NavEntry,
    args: &Args,
    term_width: u16,
    gen: u32,
    graphics: &crate::graphics::Graphics,
) {
    // A slide's source is one slide, not the file: never swap in the file.
    if !args.slides {
        let now = std::fs::metadata(&entry.filename)
            .and_then(|m| m.modified())
            .ok();
        if file_changed(entry.mtime, now) {
            if let Ok(fresh) = std::fs::read_to_string(&entry.filename) {
                entry.source = fresh.into();
                entry.mtime = now;
            }
        }
    }
    let same_source = Arc::ptr_eq(&tab.source, &entry.source) || tab.source == entry.source;
    if tab.filename != entry.filename || !same_source {
        replace_tab_keeping_toc(
            tab,
            Arc::clone(&entry.source),
            &entry.filename,
            args,
            term_width,
            gen,
            graphics,
        );
        tab.mtime = entry.mtime;
    }
    tab.scroll_offset = entry
        .scroll_offset
        .min(tab.styled_lines.len().saturating_sub(1));
}

/// Load another document into `tab`. The TOC stays open or closed as the
/// reader left it (`--toc` only sets the starting state), and the text is
/// laid out for the pane that leaves.
fn replace_tab_keeping_toc(
    tab: &mut Tab,
    source: impl Into<Arc<str>>,
    filename: &str,
    args: &Args,
    term_width: u16,
    gen: u32,
    graphics: &crate::graphics::Graphics,
) {
    let toc_visible = tab.toc.visible;
    *tab = build_tab(
        source,
        filename,
        args,
        effective_width(term_width, toc_visible),
        gen,
        graphics,
    );
    tab.toc.visible = toc_visible;
}

/// Whether the TOC sidebar is drawn at this terminal width: it must be
/// open and the window wider than 40 columns. The one rule for the draw,
/// the layout width, focusing it, and dropping focus on a resize.
fn sidebar_shown(toc_visible: bool, width: u16) -> bool {
    toc_visible && width > 40
}

/// The width the document is actually laid out in: the TOC pane (when open
/// on a wide-enough terminal, mirroring the draw-time gate) takes its columns
/// out of the budget. Toggling the TOC previously kept the full-width layout
/// and truncated every line at draw time.
fn effective_width(full: u16, toc_visible: bool) -> u16 {
    const TOC_PANE: u16 = 30;
    if sidebar_shown(toc_visible, full) {
        full.saturating_sub(TOC_PANE)
    } else {
        full
    }
}

/// Rebuild one tab for the current width/theme, preserving scroll and TOC
/// visibility. Only the tab the user is looking at is rebuilt eagerly; the
/// rest are refreshed lazily the next time they're switched to.
fn rebuild_tab(
    tab: &mut Tab,
    args: &Args,
    term_width: u16,
    viewport: usize,
    gen: u32,
    graphics: &crate::graphics::Graphics,
) {
    let mtime = tab.mtime;
    let source = Arc::clone(&tab.source);
    // Clamped: the new layout may have far fewer lines (e.g. after widening)
    // — an unclamped stale offset blanked the viewport and panicked
    // link-mode.
    reload_tab(
        tab,
        source,
        Anchor::KeepOffset,
        args,
        term_width,
        viewport,
        gen,
        graphics,
    );
    // Same source as before, so the same snapshot time.
    tab.mtime = mtime;
}

/// Refresh a tab only if it was laid out for a different width or theme.
fn ensure_tab_current(
    tab: &mut Tab,
    args: &Args,
    term_width: u16,
    viewport: usize,
    gen: u32,
    graphics: &crate::graphics::Graphics,
) {
    if tab.built_width != effective_width(term_width, tab.toc.visible) || tab.built_gen != gen {
        rebuild_tab(tab, args, term_width, viewport, gen, graphics);
    }
}

/// Has a file changed since a snapshot of it was taken? Only a local file
/// has a snapshot time (`Some`); a file that is gone (`now == None`) keeps
/// its snapshot.
fn file_changed(snapshot: Option<SystemTime>, now: Option<SystemTime>) -> bool {
    matches!((snapshot, now), (Some(then), Some(now)) if then != now)
}

fn build_tab(
    source: impl Into<Arc<str>>,
    filename: &str,
    args: &Args,
    term_width: u16,
    gen: u32,
    graphics: &crate::graphics::Graphics,
) -> Tab {
    let source: Arc<str> = source.into();
    let mtime = if is_local_file(filename) {
        std::fs::metadata(filename).and_then(|m| m.modified()).ok()
    } else {
        None
    };
    // Frontmatter is stripped, or (with --frontmatter) swapped for a fenced
    // block the layout draws as a metadata box.
    let stripped =
        crate::parser::display_math::fence(&frontmatter::prepare(&source, args.frontmatter));

    // Pre-process wikilinks before parsing; the first definition of a
    // footnote wins, as on GitHub (the line count is kept).
    let content =
        crate::wikilink::process_wikilinks(&crate::parser::footnotes::keep_first(&stripped));
    // Source line = content line + offset. Only the head of the document
    // changes: stripping removes whole lines, and the metadata box usually
    // keeps the line count. If the parsed text has MORE lines than the source
    // (JSON frontmatter gains fence lines), or wikilinks ever change the line
    // count, the mapping is unknown and no line is passed to the editor.
    let line_offset = source
        .matches('\n')
        .count()
        .checked_sub(stripped.matches('\n').count())
        .filter(|_| content.matches('\n').count() == stripped.matches('\n').count());

    let arena = Arena::new();
    let options = crate::parser::options_for(&content);
    let root = parse_document(&arena, &content, &options);

    // Content must fit within the terminal even after the left margin, so cap
    // it at term_width - 4 (a requested --width wider than the terminal would
    // otherwise overflow and be clipped at the right edge).
    let available_width = term_width.saturating_sub(4).max(8);
    let max_content_width = match args.width {
        Width::Full => available_width,
        Width::Columns(n) => n.clamp(8, available_width),
        Width::Auto => 120.min(available_width),
    };
    let center_margin = if term_width > max_content_width + 4 {
        ((term_width - max_content_width) / 2) as usize
    } else {
        2
    };

    // At the default width, prose stops at 120 columns but a table that
    // needs more may use the whole window. An explicit width is kept.
    // Slides keep tables in the text column: a deck is laid out on purpose.
    let wide_tables =
        (args.width == Width::Auto && !args.slides && available_width > max_content_width)
            .then_some(layout::WideTables {
                width: available_width as usize,
                left: 2,
            });

    // Resolve base directory for relative image paths
    let base_dir = std::path::Path::new(filename).parent();

    let layout::LayoutResult {
        lines: styled_lines,
        headings,
        images: image_specs,
        code_blocks,
        footnotes,
    } = layout::layout_document_with_source(
        root,
        Some(&content),
        &theme::resolve_theme(&args.theme),
        max_content_width,
        args.spacing,
        center_margin,
        base_dir,
        args.images,
        graphics.font_size(),
        wide_tables,
    );
    // Turn reserved image specs into renderable placements (graphics mode only).
    let images: Vec<ImagePlacement> = image_specs
        .into_iter()
        .map(|spec| {
            let proto = graphics.build((*spec.image).clone(), spec.cols, spec.rows);
            ImagePlacement {
                line_index: spec.line_index,
                col_offset: spec.col_offset,
                rows: spec.rows,
                protocol: proto,
            }
        })
        .collect();

    let (word_count, reading_time) = stats::document_stats(&content);

    let anchors: Vec<(String, usize)> = headings
        .iter()
        .map(|h| (h.anchor.clone(), h.line_index))
        .collect();

    // Headings carry their exact display-line index straight from layout —
    // no substring reverse-scan, and duplicate/split headings map correctly.
    let toc_entries: Vec<crate::toc::TocEntry> = headings
        .into_iter()
        .filter(|h| !h.text.is_empty())
        .map(|h| crate::toc::TocEntry {
            level: h.level,
            text: h.text,
            line_index: h.line_index,
            source_line: h.source_line,
        })
        .collect();

    let mut toc = TocState::empty();
    toc.headings = toc_entries;
    toc.visible = args.toc;

    let plain = crate::selection::plain_lines(&styled_lines);

    Tab {
        filename: filename.to_string(),
        source,
        mtime,
        content,
        line_offset,
        styled_lines,
        plain,
        code_blocks,
        footnotes,
        lowered: std::cell::OnceCell::new(),
        scroll_offset: 0,
        toc,
        anchors,
        word_count,
        reading_time,
        built_width: term_width,
        built_gen: gen,
        images,
    }
}

#[cfg(test)]
mod link_hint_tests {
    use super::*;
    use crate::layout::{SpanStyle, StyledLine, StyledSpan};

    fn text(t: &str) -> StyledSpan {
        StyledSpan {
            text: t.to_string(),
            style: SpanStyle::default(),
        }
    }

    fn link(t: &str, url: &str, bold: bool) -> StyledSpan {
        StyledSpan {
            text: t.to_string(),
            style: SpanStyle {
                underline: true,
                bold,
                link_url: Some(url.into()),
                ..Default::default()
            },
        }
    }

    fn line(spans: Vec<StyledSpan>) -> StyledLine {
        StyledLine { spans }
    }

    fn rows(hints: &[LinkHint]) -> Vec<(char, &str, &str)> {
        hints
            .iter()
            .map(|h| (h.label, h.caption.as_str(), h.url.as_str()))
            .collect()
    }

    #[test]
    fn caption_is_the_link_text() {
        let lines = vec![line(vec![
            text("See the "),
            link("ink docs", "https://example.com/docs", false),
            text(" for more."),
        ])];
        let (hints, _) = collect_link_hints(&lines);
        assert_eq!(
            rows(&hints),
            vec![('a', "ink docs", "https://example.com/docs")]
        );
    }

    #[test]
    fn multi_span_caption_is_joined() {
        let lines = vec![line(vec![
            link("the ", "https://e.com", false),
            link("bold", "https://e.com", true),
            link(" part", "https://e.com", false),
        ])];
        let (hints, _) = collect_link_hints(&lines);
        assert_eq!(rows(&hints), vec![('a', "the bold part", "https://e.com")]);
    }

    #[test]
    fn wrapped_caption_joins_with_one_space() {
        let lines = vec![
            line(vec![
                text("See the "),
                link("ink  ", "https://e.com/docs", false),
            ]),
            line(vec![
                text("  "),
                link("docs", "https://e.com/docs", false),
                text(" and more"),
            ]),
        ];
        let (hints, _) = collect_link_hints(&lines);
        assert_eq!(rows(&hints), vec![('a', "ink docs", "https://e.com/docs")]);
    }

    #[test]
    fn a_later_line_starting_with_other_text_does_not_continue() {
        let lines = vec![
            line(vec![link("first", "https://e.com", false)]),
            line(vec![text("x "), link("again", "https://e.com", false)]),
        ];
        let (hints, _) = collect_link_hints(&lines);
        assert_eq!(rows(&hints), vec![('a', "first", "https://e.com")]);
    }

    #[test]
    fn adjacent_links_to_one_url_do_not_merge() {
        let lines = vec![line(vec![
            link("a", "https://e.com", false),
            text(" "),
            link("b", "https://e.com", false),
        ])];
        let (hints, _) = collect_link_hints(&lines);
        assert_eq!(rows(&hints), vec![('a', "a", "https://e.com")]);
    }

    #[test]
    fn autolink_caption_is_suppressed() {
        let lines = vec![line(vec![
            link("https://x.y", "https://x.y", false),
            text(" and "),
            link("me@x.y", "mailto:me@x.y", false),
        ])];
        let (hints, _) = collect_link_hints(&lines);
        assert_eq!(
            rows(&hints),
            vec![('a', "", "https://x.y"), ('b', "", "mailto:me@x.y")]
        );
    }

    #[test]
    fn hints_dedupe_by_url_keeping_the_first_caption() {
        let lines = vec![
            line(vec![
                link("one", "https://a", false),
                text(" "),
                link("two", "https://b", false),
            ]),
            line(vec![link("uno", "https://a", false)]),
        ];
        let (hints, _) = collect_link_hints(&lines);
        assert_eq!(
            rows(&hints),
            vec![('a', "one", "https://a"), ('b', "two", "https://b")]
        );
    }

    #[test]
    fn labels_stop_at_z() {
        let lines: Vec<StyledLine> = (0..30)
            .map(|i| line(vec![link("x", &format!("https://e.com/{i}"), false)]))
            .collect();
        let (hints, unlabeled) = collect_link_hints(&lines);
        assert_eq!(hints.len(), 26);
        assert_eq!(hints.last().map(|h| h.label), Some('z'));
        // Issue #65: the other four are clickable but have no letter, and
        // the overlay must be able to say so.
        assert_eq!(unlabeled, 4);
    }

    #[test]
    fn footnotes_past_z_are_counted_once_per_note() {
        let mut lines: Vec<StyledLine> = (0..25)
            .map(|i| line(vec![link("x", &format!("https://e.com/{i}"), false)]))
            .collect();
        let note_ref = |name: &str| StyledSpan {
            text: "[1]".to_string(),
            style: SpanStyle {
                footnote: Some(name.into()),
                ..Default::default()
            },
        };
        // `n1` takes `z`; `n2` is shown twice and `n3` once, both past it.
        for name in ["n1", "n2", "n2", "n3"] {
            lines.push(line(vec![note_ref(name)]));
        }
        let notes: Vec<crate::layout::FootnoteSpec> = ["n1", "n2", "n3"]
            .iter()
            .map(|n| crate::layout::FootnoteSpec {
                name: n.to_string(),
                lines: vec![line(vec![text("a note")])],
            })
            .collect();
        let (mut hints, links_left) = collect_link_hints(&lines);
        let notes_left = add_footnote_hints(&mut hints, &lines, &notes);
        assert_eq!(links_left, 0);
        assert_eq!(hints.last().map(|h| h.label), Some('z'));
        assert_eq!(notes_left, 2);
    }

    #[test]
    fn links_past_z_are_counted_once_per_destination() {
        let mut lines: Vec<StyledLine> = (0..26)
            .map(|i| line(vec![link("x", &format!("https://e.com/{i}"), false)]))
            .collect();
        // Two links past `z`, one of them shown twice, and a repeat of a
        // labeled one, which needs no letter of its own.
        for url in [
            "https://e.com/a",
            "https://e.com/b",
            "https://e.com/a",
            "https://e.com/3",
        ] {
            lines.push(line(vec![link("y", url, false)]));
        }
        let (hints, unlabeled) = collect_link_hints(&lines);
        assert_eq!(hints.len(), 26);
        assert_eq!(unlabeled, 2);
    }

    #[test]
    fn laid_out_markdown_yields_wrapped_captions() {
        use comrak::{parse_document, Arena};
        let arena = Arena::new();
        let src = "See the [ink project documentation](https://example.com/docs) and <https://x.y>";
        let root = parse_document(&arena, src, &crate::parser::options());
        let theme = crate::theme::resolve_theme("dark");
        let lines = crate::layout::layout_document(
            root,
            &theme,
            24,
            crate::Spacing::Normal,
            0,
            None,
            crate::image::ImageMode::Off,
            None,
        )
        .lines;
        let (hints, _) = collect_link_hints(&lines);
        assert_eq!(
            rows(&hints),
            vec![
                ('a', "ink project documentation", "https://example.com/docs"),
                ('b', "", "https://x.y"),
            ]
        );
    }
}

#[cfg(test)]
mod section_tests {
    use super::*;

    /// A tab carrying just the fields the section/mouse helpers read.
    fn tab(content: &str, headings: &[(u8, &str, usize, usize)], scroll: usize) -> Tab {
        let plain: Vec<String> = content.lines().map(|l| l.to_string()).collect();
        let mut toc = TocState::empty();
        toc.headings = headings
            .iter()
            .map(
                |(level, text, line_index, source_line)| crate::toc::TocEntry {
                    level: *level,
                    text: (*text).to_string(),
                    line_index: *line_index,
                    source_line: *source_line,
                },
            )
            .collect();
        toc.update_selection(scroll);
        let anchors = headings
            .iter()
            .map(|(_, text, line_index, _)| ((*text).to_string(), *line_index))
            .collect();
        Tab {
            filename: "t.md".into(),
            source: content.into(),
            mtime: None,
            content: content.into(),
            line_offset: Some(0),
            styled_lines: Vec::new(),
            plain,
            code_blocks: Vec::new(),
            footnotes: Vec::new(),
            lowered: std::cell::OnceCell::new(),
            scroll_offset: scroll,
            toc,
            anchors,
            word_count: 0,
            reading_time: 0,
            built_width: 80,
            built_gen: 0,
            images: Vec::new(),
        }
    }

    const DOC: &str =
        "# Top\n\nintro\n\n## Alpha\n\na body\n\n### Alpha sub\n\nnested\n\n## Beta\n\nb body\n";
    // (level, text, display line, source line)
    const HEADINGS: &[(u8, &str, usize, usize)] = &[
        (1, "Top", 2, 1),
        (2, "Alpha", 8, 5),
        (3, "Alpha sub", 14, 9),
        (2, "Beta", 20, 13),
    ];

    #[test]
    fn a_section_runs_to_the_next_heading_of_the_same_level() {
        // Sitting inside Alpha: its subsection comes along, Beta does not.
        let t = tab(DOC, HEADINGS, 8);
        let (body, label) = section_source(&t, 20);
        assert_eq!(label, "section \"Alpha\"");
        assert!(body.starts_with("## Alpha"));
        assert!(
            body.contains("### Alpha sub"),
            "subsection must be included"
        );
        assert!(
            !body.contains("## Beta"),
            "must stop at the next same-level heading"
        );
    }

    #[test]
    fn a_subsection_stops_at_its_own_level() {
        let t = tab(DOC, HEADINGS, 14);
        let (body, label) = section_source(&t, 20);
        assert_eq!(label, "section \"Alpha sub\"");
        assert_eq!(body, "### Alpha sub\n\nnested");
    }

    #[test]
    fn the_last_section_runs_to_the_end_of_the_document() {
        let t = tab(DOC, HEADINGS, 20);
        let (body, _) = section_source(&t, 20);
        assert_eq!(body, "## Beta\n\nb body");
    }

    #[test]
    fn a_document_without_headings_copies_whole() {
        let t = tab("just prose\n\nmore prose\n", &[], 0);
        let (body, label) = section_source(&t, 20);
        assert_eq!(label, "document");
        assert_eq!(body, "just prose\n\nmore prose\n");
    }

    #[test]
    fn scrolled_past_every_heading_still_resolves_the_last_one() {
        let t = tab(DOC, HEADINGS, 99);
        let (_, label) = section_source(&t, 20);
        assert_eq!(label, "section \"Beta\"");
    }

    #[test]
    fn a_viewport_that_has_not_reached_the_first_heading_copies_the_document() {
        // Heading at display line 40, viewport is 20 rows from the top: the
        // reader is not in any section yet.
        let t = tab(DOC, &[(1, "Top", 40, 1)], 0);
        let (_, label) = section_source(&t, 20);
        assert_eq!(label, "document");
    }

    #[test]
    fn screen_to_doc_maps_only_inside_the_document_area() {
        // Ten lines, scrolled to line 5 — the doc must outlast the scroll
        // offset or every lookup is out of range for the wrong reason.
        let doc: String = (0..10).map(|i| format!("line {i}\n")).collect();
        let t = tab(&doc, &[], 5);
        let area = Rect::new(4, 2, 40, 10);
        // Top-left of the area is the first line of the current scroll window.
        assert_eq!(screen_to_doc(area, &t, 4, 2), Some(Pos::new(5, 0)));
        // Outside on every side.
        assert_eq!(screen_to_doc(area, &t, 3, 2), None);
        assert_eq!(screen_to_doc(area, &t, 4, 1), None);
        assert_eq!(screen_to_doc(area, &t, 44, 2), None);
        assert_eq!(screen_to_doc(area, &t, 4, 12), None);
        // Past the end of the document (scroll 5 + row 5 = line 10 of 10).
        assert_eq!(screen_to_doc(area, &t, 4, 7), None);
        // A never-drawn area cannot resolve anything.
        assert_eq!(screen_to_doc(Rect::new(0, 0, 0, 0), &t, 0, 0), None);
    }

    #[test]
    fn slugs_follow_github_rules() {
        assert_eq!(heading_slug("Getting Started"), "getting-started");
        assert_eq!(heading_slug("What's new in v0.8?"), "whats-new-in-v08");
        assert_eq!(heading_slug("C++ & Rust"), "c--rust");
        assert_eq!(heading_slug("snake_case and-kebab"), "snake_case-and-kebab");
        assert_eq!(heading_slug("  Trimmed  "), "trimmed");
        assert_eq!(heading_slug("Café Ünïcode"), "café-ünïcode");
        assert_eq!(heading_slug("`code` in **bold**"), "code-in-bold");
    }

    #[test]
    fn duplicate_headings_get_numbered_suffixes() {
        let slugs = heading_slugs(["Usage", "Notes", "Usage", "Usage", "Usage-1"]);
        assert_eq!(slugs, ["usage", "notes", "usage-1", "usage-2", "usage-1-1"]);
    }

    #[test]
    fn fragments_are_percent_decoded_and_matched_to_headings() {
        let texts = ["Intro", "My Notes", "Intro", "Ünïcode"];
        assert_eq!(find_heading(texts, "intro"), Some(0));
        assert_eq!(find_heading(texts, "intro-1"), Some(2));
        assert_eq!(find_heading(texts, "my-notes"), Some(1));
        assert_eq!(find_heading(texts, "My%20Notes"), Some(1));
        assert_eq!(find_heading(texts, "%C3%BCn%C3%AFcode"), Some(3));
        assert_eq!(find_heading(texts, "missing"), None);
        assert_eq!(find_heading(texts, ""), None);
    }

    #[test]
    fn fragment_splitting_and_followable_links() {
        assert_eq!(link_targets("doc.md#a"), [("doc.md", Some("a"))]);
        assert_eq!(link_targets("doc.md"), [("doc.md", None)]);
        // Literal name first, then the last `#`, then the first.
        assert_eq!(
            link_targets("c#-notes.md#intro"),
            [("c#-notes.md", Some("intro"))]
        );
        assert_eq!(link_targets("issue#12.md"), [("issue#12.md", None)]);
        assert_eq!(
            link_targets("a#b.md#c.md"),
            [("a#b.md#c.md", None), ("a#b.md", Some("c.md"))]
        );
        assert!(link_targets("image.png#frag").is_empty());
        assert!(is_followable_local("#section"));
        assert!(is_followable_local("c#-notes.md"));
        assert!(is_followable_local("issue#12.md"));
        assert!(is_followable_local("docs/x.md#section"));
        assert!(is_followable_local("x.MARKDOWN"));
        assert!(!is_followable_local("#"));
        assert!(!is_followable_local("https://e.com/x.md"));
        assert!(!is_followable_local("image.png#frag"));
    }

    /// Arguments for laying a document out the way the reader does.
    pub(super) fn test_args() -> Args {
        Args {
            inputs: Vec::new(),
            theme: "dark".into(),
            width: Width::Auto,
            slides: false,
            plain: false,
            watch: false,
            toc: false,
            images: crate::image::ImageMode::Off,
            image_protocol: crate::graphics::ProtocolChoice::HalfBlocks,
            frontmatter: false,
            spacing: crate::Spacing::Normal,
            mouse_capture: false,
            clipboard: crate::clipboard::ClipboardMode::Auto,
        }
    }

    /// A tab built through the real pipeline: wikilinks, parse, layout.
    pub(super) fn built(src: &str) -> Tab {
        let graphics = crate::graphics::Graphics::halfblocks();
        build_tab(src, "t.md", &test_args(), 80, 0, &graphics)
    }

    /// Frames reuse the resolved theme until its name or generation changes.
    #[test]
    fn the_drawing_theme_is_resolved_again_only_when_it_changes() {
        let graphics = crate::graphics::Graphics::halfblocks();
        let mut r = Reader::new("# Title\n".to_string(), test_args(), &graphics, 80);
        let dark = r.theme();
        assert_eq!(dark.name, "dark");
        assert!(std::rc::Rc::ptr_eq(&dark, &r.theme()), "nothing changed");
        r.args.theme = "light".to_string();
        r.theme_gen += 1;
        let light = r.theme();
        assert_eq!(light.name, "light");
        // Same name, new generation (the picker came back to it): resolved
        // again, so an edited theme file is read.
        r.theme_gen += 1;
        assert!(!std::rc::Rc::ptr_eq(&light, &r.theme()));
    }

    /// The search index is built by the first search, not with the tab,
    /// and finds what the document shows.
    #[test]
    fn the_search_index_is_built_on_the_first_search() {
        let t = built("# Title\n\nSome **Bold** text\n\nother line\n");
        let mut search = SearchState::new();
        rescan(&mut search, &t);
        assert!(t.lowered.get().is_none(), "built without a query");
        search.query = "bold text".to_string();
        rescan(&mut search, &t);
        assert!(t.lowered.get().is_some());
        // "Bold" and " text" are separate spans: no match across them.
        assert!(search.matches.is_empty());
        search.query = "some".to_string();
        rescan(&mut search, &t);
        assert_eq!(search.matches.len(), 1);
        assert!(t.plain[search.matches[0].line_index].contains("Some"));
    }

    /// The display line `#fragment` scrolls to, or `None`.
    fn anchor_line(t: &Tab, fragment: &str) -> Option<usize> {
        let i = find_heading(t.anchors.iter().map(|(a, _)| a.as_str()), fragment)?;
        Some(t.anchors[i].1)
    }

    #[test]
    fn anchors_see_inline_code_dashes_shortcodes_and_links() {
        let src = "# Install `ink` CLI\n\n### `--width`\n\n## a -- b\n\n\
                   ## :rocket: Launch\n\n## See [the docs](https://e.com) now\n\n\
                   ## Dash — literal\n\n## Usage\n\n## Usage\n\n## Usage\n";
        let t = built(src);
        let lines: Vec<usize> = t.anchors.iter().map(|(_, l)| *l).collect();
        assert_eq!(lines.len(), 9, "{:?}", t.anchors);
        for (fragment, i) in [
            ("install-ink-cli", 0),
            ("--width", 1),
            ("a----b", 2),
            ("rocket-launch", 3),
            ("see-the-docs-now", 4),
            ("dash--literal", 5),
            ("usage", 6),
            ("usage-1", 7),
            ("usage-2", 8),
        ] {
            assert_eq!(anchor_line(&t, fragment), Some(lines[i]), "#{fragment}");
        }
        // The old, display-text-derived slugs no longer match.
        assert_eq!(anchor_line(&t, "install--cli"), None);
        // The TOC still shows what it showed: no code, no empty entries.
        let toc: Vec<&str> = t.toc.headings.iter().map(|h| h.text.as_str()).collect();
        assert_eq!(toc[0], "Install  CLI");
        assert!(!toc.contains(&""));
        assert!(toc.contains(&"a – b"), "{toc:?}");
    }

    #[test]
    fn anchor_text_undoes_smart_dashes_without_the_source() {
        use comrak::{parse_document, Arena};
        let arena = Arena::new();
        let root = parse_document(&arena, "## a -- b --- c\n", &crate::parser::options());
        let theme = crate::theme::resolve_theme("dark");
        let headings = crate::layout::layout_document(
            root,
            &theme,
            80,
            crate::Spacing::Normal,
            0,
            None,
            crate::image::ImageMode::Off,
            None,
        )
        .headings;
        assert_eq!(headings[0].anchor, "a -- b --- c");
    }

    #[test]
    fn links_to_files_with_hash_in_the_name_resolve() {
        let dir = tempfile::tempdir().unwrap();
        let base = dir.path();
        std::fs::write(base.join("c#-notes.md"), "# C sharp\n").unwrap();
        std::fs::write(base.join("issue#12.md"), "# Twelve\n").unwrap();
        std::fs::write(base.join("other.md"), "# Other\n\n## Intro\n").unwrap();
        let read = |url| {
            read_link_target(base, url)
                .map(|(src, _, path, frag)| (src.lines().next().unwrap().to_string(), path, frag))
        };
        assert_eq!(
            read("c#-notes.md"),
            Some(("# C sharp".into(), "c#-notes.md", None))
        );
        assert_eq!(
            read("issue#12.md"),
            Some(("# Twelve".into(), "issue#12.md", None))
        );
        // `%23` is a `#` in the name.
        assert_eq!(
            read("issue%2312.md"),
            Some(("# Twelve".into(), "issue%2312.md", None))
        );
        // A `#` after the file name is still a fragment.
        assert_eq!(
            read("other.md#intro"),
            Some(("# Other".into(), "other.md", Some("intro")))
        );
        assert_eq!(
            read("c#-notes.md#top"),
            Some(("# C sharp".into(), "c#-notes.md", Some("top")))
        );
        assert_eq!(read("missing.md#x"), None);
    }

    #[test]
    fn wikilink_sections_jump_to_the_heading_text() {
        // `[[page#Section Name]]` → `page.md` + the heading text, matched by
        // slugging it like a heading; `[[#Section]]` stays in the document.
        let t = built("# Top\n\nSee [[#My Section]].\n\n## My Section\n\nbody\n");
        let urls: Vec<String> = t
            .styled_lines
            .iter()
            .flat_map(|l| &l.spans)
            .filter_map(|s| s.style.link_url.as_deref().map(str::to_string))
            .collect();
        assert_eq!(urls, ["#My Section"]);
        assert!(is_followable_local(&urls[0]));
        let i = find_heading(
            t.anchors.iter().map(|(a, _)| a.as_str()),
            urls[0].trim_start_matches('#'),
        );
        assert_eq!(i, Some(1));
        assert_eq!(
            crate::wikilink::resolve_target("notes#Install `ink` CLI"),
            "notes.md#Install `ink` CLI"
        );
    }

    #[test]
    fn anchor_scroll_lands_like_heading_jumps() {
        let mut t = tab(DOC, HEADINGS, 0);
        t.styled_lines = vec![crate::layout::StyledLine::empty(); 40];
        assert_eq!(heading_scroll(&t, "beta", 10), Some(19));
        assert_eq!(heading_scroll(&t, "alpha-sub", 10), Some(13));
        // Clamped so the last screen stays full.
        assert_eq!(heading_scroll(&t, "beta", 30), Some(10));
        assert_eq!(heading_scroll(&t, "gamma", 10), None);
    }

    #[test]
    fn enter_follows_the_first_followable_link_anywhere_on_screen() {
        let mut doc: String = (0..12).map(|i| format!("para {i}\n\n")).collect();
        doc.push_str("[bad](javascript:alert) [site](https://example.com) [doc](other.md)\n");
        let t = built(&doc);
        let line = t.plain.iter().position(|l| l.contains("site")).unwrap();
        // Far below the old six-line window, but on screen.
        assert!(line > 6);
        assert_eq!(
            first_followable_link(&t.styled_lines, 0, line as u16 + 1),
            Some("https://example.com")
        );
        // Not on screen: nothing.
        assert_eq!(first_followable_link(&t.styled_lines, 0, line as u16), None);
        assert_eq!(web_target("mailto:a@b.c").as_deref(), Some("mailto:a@b.c"));
        assert_eq!(web_target("javascript:alert(1)"), None);
        assert_eq!(web_target("other.md"), None);
    }

    #[test]
    fn link_at_counts_display_columns_past_wide_characters() {
        use unicode_width::UnicodeWidthStr;
        let t = built("漢字 [go](#x) after\n");
        let line = t.plain.iter().position(|l| l.contains("go")).unwrap();
        let text = &t.plain[line];
        let col = text[..text.find("go").unwrap()].width();
        assert_eq!(link_at(&t, Pos::new(line, col)), Some("#x"));
        assert_eq!(link_at(&t, Pos::new(line, col + 1)), Some("#x"));
        assert_eq!(link_at(&t, Pos::new(line, col + 2)), None);
        assert_eq!(link_at(&t, Pos::new(line, col - 1)), None);
        // The left margin is not a link either.
        assert_eq!(link_at(&t, Pos::new(line, 0)), None);
        assert_eq!(link_at(&t, Pos::new(999, 0)), None);
    }

    const FM_DOC: &str = "---\ntitle: x\n---\n# A\n\ntext\n\n## B\n\nmore\n";

    fn scrolled_to(mut t: Tab, heading: &str) -> Tab {
        let h = t.toc.headings.iter().find(|h| h.text == heading).unwrap();
        t.scroll_offset = h.line_index.saturating_sub(1);
        t
    }

    #[test]
    fn the_editor_line_is_the_viewport_heading_in_file_coordinates() {
        let t = built(FM_DOC);
        // Three frontmatter lines sit above the parsed content.
        assert_eq!(t.line_offset, Some(3));
        let t = scrolled_to(t, "B");
        assert_eq!(editor_line(&t, FM_DOC), Some(8));
        assert_eq!(FM_DOC.lines().nth(7), Some("## B"));
        // Scrolled a little past the heading: still that heading's line.
        let mut t = t;
        t.scroll_offset += 2;
        assert_eq!(editor_line(&t, FM_DOC), Some(8));
        // At the very top: the first heading.
        let t = built(FM_DOC);
        assert_eq!(editor_line(&t, FM_DOC), Some(4));
    }

    #[test]
    fn the_editor_line_is_dropped_when_it_cannot_be_trusted() {
        let t = scrolled_to(built(FM_DOC), "B");
        // The file changed on disk at that line since it was loaded.
        let edited = FM_DOC.replace("## B", "## Renamed");
        assert_eq!(editor_line(&t, &edited), None);
        // An unknown source-to-file mapping.
        let mut t = t;
        t.line_offset = None;
        assert_eq!(editor_line(&t, FM_DOC), None);
        // Scrolled into text above any heading.
        let mut t = built("intro\n\n\n\n\n\n\n\n# Late\n");
        t.scroll_offset = 2;
        assert_eq!(editor_line(&t, "intro\n\n\n\n\n\n\n\n# Late\n"), None);
    }

    #[test]
    fn only_local_files_are_editable() {
        let mut t = built("# x\n");
        t.filename = "stdin".into();
        assert!(not_editable(&t).unwrap().contains("stdin"));
        t.filename = "https://example.com/a.md".into();
        assert!(not_editable(&t).unwrap().contains("URL"));
        t.filename = "t.md".into();
        t.mtime = None;
        assert!(not_editable(&t).is_some());
        t.mtime = Some(SystemTime::now());
        assert_eq!(not_editable(&t), None);
    }

    #[test]
    fn full_width_uses_the_document_pane_with_small_margins() {
        let graphics = crate::graphics::Graphics::halfblocks();
        let source = "word ".repeat(300);
        for terminal_width in [80, 200, 320] {
            for toc_visible in [false, true] {
                let mut args = test_args();
                args.width = Width::Full;
                args.toc = toc_visible;
                let pane_width = effective_width(terminal_width, toc_visible);
                let tab = build_tab(source.as_str(), "t.md", &args, pane_width, 0, &graphics);
                let lines: Vec<_> = tab.plain.iter().filter(|line| !line.is_empty()).collect();
                assert!(lines.iter().all(|line| line.starts_with("  word")));
                assert!(lines
                    .iter()
                    .all(|line| line.len() <= pane_width as usize - 2));
                // Word wrapping may leave up to four unused columns.
                assert!(lines[0].len() >= pane_width as usize - 6);
            }
        }
    }

    #[test]
    fn requested_width_is_centered_and_clamped_to_the_document_pane() {
        let graphics = crate::graphics::Graphics::halfblocks();
        let source = "word ".repeat(300);
        for (requested, terminal_width, margin, content_width) in [
            (60, 200, 70, 60),
            (120, 200, 40, 120),
            (140, 200, 30, 140),
            (160, 240, 40, 160),
            (1000, 200, 2, 196),
            (140, 80, 2, 76),
        ] {
            let mut args = test_args();
            args.width = Width::Columns(requested);
            let tab = build_tab(source.as_str(), "t.md", &args, terminal_width, 0, &graphics);
            let first = tab.plain.iter().find(|line| !line.is_empty()).unwrap();
            assert_eq!(first.len() - first.trim_start().len(), margin);
            assert!(first.trim_start().len() <= content_width);
            assert!(first.trim_start().len() >= content_width - 4);
        }
    }

    #[test]
    fn automatic_width_keeps_the_existing_reading_width() {
        let graphics = crate::graphics::Graphics::halfblocks();
        let source = "word ".repeat(300);
        let tab = build_tab(source.as_str(), "t.md", &test_args(), 200, 0, &graphics);
        let first = tab.plain.iter().find(|line| !line.is_empty()).unwrap();
        assert_eq!(first.len() - first.trim_start().len(), 40);
        assert!(first.trim_start().len() <= 120);
        assert!(first.trim_start().len() >= 116);
    }

    // Following a link and going back or forward load another document
    // into the tab. They used to rebuild it from `--toc`, so a sidebar the
    // reader had closed by hand came back (and one opened by hand closed).
    #[test]
    fn loading_another_document_keeps_the_toc_as_the_reader_left_it() {
        let graphics = crate::graphics::Graphics::halfblocks();
        let source = format!("# A\n\n{}", "word ".repeat(200));
        for started_open in [true, false] {
            let mut args = test_args();
            args.toc = started_open;
            let pane = effective_width(120, started_open);
            let mut tab = build_tab(source.as_str(), "a.md", &args, pane, 0, &graphics);
            tab.toc.visible = !started_open; // the reader toggled it

            let entry = NavEntry {
                filename: "b.md".into(),
                source: Arc::from("# B\n\nbody"),
                mtime: None,
                scroll_offset: 0,
            };
            restore_nav_entry(&mut tab, entry, &args, 120, 0, &graphics);
            assert_eq!(tab.filename, "b.md");
            assert_eq!(tab.toc.visible, !started_open, "back/forward");

            replace_tab_keeping_toc(&mut tab, source.as_str(), "a.md", &args, 120, 0, &graphics);
            assert_eq!(tab.toc.visible, !started_open, "followed link");
            // Laid out for the pane the sidebar actually leaves.
            let pane = effective_width(120, !started_open);
            let expected = build_tab(source.as_str(), "a.md", &args, pane, 0, &graphics);
            assert_eq!(tab.plain, expected.plain);
        }
    }

    // The three ways a tab is rebuilt (re-layout, `--watch`, reload after
    // `e`) share `reload_tab`: the same state carried over and one clamp
    // rule. `rebuild_tab` used to clamp to `len - 1`, leaving a mostly
    // empty screen where every scroll stops at `len - viewport`.
    #[test]
    fn every_reload_keeps_the_sidebar_and_clamps_to_a_full_last_screen() {
        let graphics = crate::graphics::Graphics::halfblocks();
        let args = test_args();
        let doc: String = (0..30)
            .map(|i| format!("## H{i}\n\nbody {i}\n\n"))
            .collect();
        let short: String = (0..5).map(|i| format!("## H{i}\n\nbody {i}\n\n")).collect();
        let viewport = 10;
        for anchor in [Anchor::KeepOffset, Anchor::Heading] {
            let mut t = build_tab(doc.as_str(), "t.md", &args, 80, 0, &graphics);
            t.toc.visible = true;
            t.toc.focus();
            t.scroll_offset = 100;
            reload_tab(
                &mut t,
                short.as_str().into(),
                anchor,
                &args,
                120,
                viewport,
                0,
                &graphics,
            );
            assert!(t.toc.visible && t.toc.nav.focused, "{anchor:?}");
            assert_eq!(t.built_width, effective_width(120, true), "{anchor:?}");
            let len = t.styled_lines.len();
            assert!(len > viewport);
            assert_eq!(t.scroll_offset, len - viewport, "{anchor:?}");
            assert_eq!(
                t.toc.selected,
                t.toc.current_heading(t.scroll_offset).unwrap()
            );
        }
        // A re-layout of the same source keeps its snapshot time and clamps
        // the same way.
        let mut t = build_tab(doc.as_str(), "t.md", &args, 80, 0, &graphics);
        let mtime = Some(SystemTime::UNIX_EPOCH);
        t.mtime = mtime;
        t.scroll_offset = usize::MAX / 2;
        rebuild_tab(&mut t, &args, 200, viewport, 0, &graphics);
        assert_eq!(t.mtime, mtime);
        assert_eq!(t.scroll_offset, t.styled_lines.len() - viewport);
        // Keep-offset ignores headings moving; re-anchoring follows them.
        let shifted = format!("# New\n\nadded\n\n{doc}");
        let at_h20 = |t: Tab| scrolled_to(t, "H20");
        let mut keep = at_h20(build_tab(doc.as_str(), "t.md", &args, 80, 0, &graphics));
        let before = keep.scroll_offset;
        reload_tab(
            &mut keep,
            shifted.as_str().into(),
            Anchor::KeepOffset,
            &args,
            80,
            viewport,
            0,
            &graphics,
        );
        assert_eq!(keep.scroll_offset, before);
        let mut follow = at_h20(build_tab(doc.as_str(), "t.md", &args, 80, 0, &graphics));
        reload_tab(
            &mut follow,
            shifted.as_str().into(),
            Anchor::Heading,
            &args,
            80,
            viewport,
            0,
            &graphics,
        );
        let h20 = follow
            .toc
            .headings
            .iter()
            .find(|h| h.text == "H20")
            .unwrap();
        assert_eq!(follow.scroll_offset, h20.line_index - 1);
    }

    #[test]
    fn reloading_after_an_edit_stays_on_the_same_heading() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("doc.md");
        let doc: String = (0..30)
            .map(|i| format!("## H{i}\n\nbody {i}\n\n"))
            .collect();
        std::fs::write(&path, &doc).unwrap();
        let graphics = crate::graphics::Graphics::halfblocks();
        let args = test_args();
        let name = path.to_str().unwrap();
        let t = build_tab(doc.as_str(), name, &args, 80, 0, &graphics);
        let mut t = scrolled_to(t, "H20");
        t.scroll_offset += 1;
        // Lines added above the heading the reader is in.
        std::fs::write(&path, format!("# New\n\nadded\n\nlines\n\n{doc}")).unwrap();
        reload_after_edit(&mut t, &args, 10, 80, 0, &graphics).unwrap();
        let h20 = t.toc.headings.iter().find(|h| h.text == "H20").unwrap();
        assert_eq!(t.scroll_offset, h20.line_index);
        assert!(t.content.starts_with("# New"));
        // A file that is gone reports it.
        std::fs::remove_file(&path).unwrap();
        let err = reload_after_edit(&mut t, &args, 10, 80, 0, &graphics).unwrap_err();
        assert!(err.contains("cannot reload"), "{err}");
    }

    #[test]
    fn a_toc_jump_is_recorded_in_history_and_marks_the_heading() {
        let mut t = tab(DOC, HEADINGS, 0);
        t.styled_lines = vec![crate::layout::StyledLine::empty(); 40];
        let mut nav = NavHistory::default();
        jump_to_heading(&mut t, &mut nav, 3, 10);
        assert_eq!(t.scroll_offset, 19);
        assert_eq!(t.toc.selected, 3);
        assert_eq!(nav.back.last().map(|e| e.scroll_offset), Some(0));
        // Jumping to where the reader already is records nothing.
        jump_to_heading(&mut t, &mut nav, 3, 10);
        assert_eq!(nav.back.len(), 1);
    }

    fn entry(name: &str, scroll: usize) -> NavEntry {
        NavEntry {
            filename: name.into(),
            source: format!("# {name}").into(),
            mtime: None,
            scroll_offset: scroll,
        }
    }

    #[test]
    fn an_in_page_jump_records_a_pointer_not_a_copy() {
        let t = built(DOC);
        let mut nav = NavHistory::default();
        nav.record(NavEntry::of(&t));
        nav.record(NavEntry::of(&t));
        assert!(nav.back.iter().all(|e| Arc::ptr_eq(&e.source, &t.source)));
        // Back and forward hand the same allocation around too.
        let back = nav.go_back(NavEntry::of(&t)).unwrap();
        assert!(Arc::ptr_eq(&back.source, &t.source));
        assert!(Arc::ptr_eq(&nav.forward[0].source, &t.source));
    }

    #[test]
    fn history_is_capped_dropping_the_oldest() {
        let mut nav = NavHistory::default();
        for i in 0..NAV_HISTORY_CAP + 44 {
            nav.record(entry("a.md", i));
        }
        assert_eq!(nav.back.len(), NAV_HISTORY_CAP);
        assert_eq!(nav.back[0].scroll_offset, 44);
        // Forward steps that refill the back stack respect the cap too.
        let here = nav.go_back(entry("b.md", 0)).unwrap();
        nav.go_forward(here).unwrap();
        assert_eq!(nav.back.len(), NAV_HISTORY_CAP);
    }

    #[test]
    fn going_back_rereads_a_file_only_when_it_changed() {
        let t0 = SystemTime::UNIX_EPOCH + Duration::from_secs(1_000);
        let t1 = t0 + Duration::from_secs(5);
        assert!(file_changed(Some(t0), Some(t1)), "edited since");
        assert!(!file_changed(Some(t0), Some(t0)), "unchanged");
        assert!(!file_changed(Some(t0), None), "deleted: keep the snapshot");
        assert!(!file_changed(None, Some(t1)), "stdin / URL: no file");
        assert!(!file_changed(None, None));
    }

    #[test]
    fn local_files_carry_their_mtime_and_stdin_does_not() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("doc.md");
        std::fs::write(&path, "# Doc\n").unwrap();
        let graphics = crate::graphics::Graphics::halfblocks();
        let file = build_tab(
            "# Doc\n".to_string(),
            path.to_str().unwrap(),
            &test_args(),
            80,
            0,
            &graphics,
        );
        assert!(file.mtime.is_some());
        let stdin = build_tab(
            "# Doc\n".to_string(),
            "stdin",
            &test_args(),
            80,
            0,
            &graphics,
        );
        assert_eq!(stdin.mtime, None);
    }

    #[test]
    fn history_returns_to_the_recorded_position() {
        let mut nav = NavHistory::default();
        // a.md at line 12 -> #anchor jump to line 40 -> b.md
        nav.record(entry("a.md", 12));
        nav.record(entry("a.md", 40));
        let back = nav.go_back(entry("b.md", 0)).unwrap();
        assert_eq!(back, entry("a.md", 40));
        let back = nav.go_back(back).unwrap();
        assert_eq!(back, entry("a.md", 12));
        assert_eq!(nav.go_back(back.clone()), None);
        // Forward retraces the path.
        let fwd = nav.go_forward(back).unwrap();
        assert_eq!(fwd, entry("a.md", 40));
        assert_eq!(nav.go_forward(fwd).unwrap(), entry("b.md", 0));
    }

    #[test]
    fn following_a_new_link_drops_the_forward_stack() {
        let mut nav = NavHistory::default();
        nav.record(entry("a.md", 0));
        let back = nav.go_back(entry("b.md", 5)).unwrap();
        nav.record(back);
        assert_eq!(nav.go_forward(entry("c.md", 0)), None);
    }

    #[test]
    fn history_entries_carry_the_loaded_source() {
        let mut t = tab(DOC, HEADINGS, 7);
        t.filename = "stdin".into();
        let e = NavEntry::of(&t);
        assert_eq!(e.filename, "stdin");
        assert_eq!(&*e.source, DOC);
        assert_eq!(e.scroll_offset, 7);
    }
}
