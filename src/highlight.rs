//! Shared syntect assets.
//!
//! `SyntaxSet::load_defaults_newlines()` and `ThemeSet::load_defaults()`
//! deserialize syntect's bundled binary dumps — tens of milliseconds and a
//! large allocation each. They used to run inside `layout_document`, i.e. on
//! every startup, resize, theme-picker keystroke, and watch reload. Loading
//! them once behind a `OnceLock` removes that cost from every rebuild.

use std::collections::HashMap;
use std::ops::Range;
use std::str::FromStr;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use syntect::easy::HighlightLines;
use syntect::highlighting::{
    Color, FontStyle, ScopeSelectors, StyleModifier, Theme, ThemeItem, ThemeSet, ThemeSettings,
};
use syntect::parsing::SyntaxSet;
use syntect::util::LinesWithEndings;

/// Name of the code theme drawn in the terminal's own 16-colour palette.
pub const ANSI_CODE_THEME: &str = "ansi";

pub fn syntax_set() -> &'static SyntaxSet {
    static SYNTAX_SET: OnceLock<SyntaxSet> = OnceLock::new();
    SYNTAX_SET.get_or_init(SyntaxSet::load_defaults_newlines)
}

pub fn theme_set() -> &'static ThemeSet {
    static THEME_SET: OnceLock<ThemeSet> = OnceLock::new();
    THEME_SET.get_or_init(|| {
        let mut set = ThemeSet::load_defaults();
        set.themes.insert(ANSI_CODE_THEME.to_string(), ansi_theme());
        set
    })
}

/// A syntect colour that stands for ANSI palette slot `idx` rather than an
/// RGB value (the encoding bat uses): alpha 0, the index in `r`.
const fn ansi(idx: u8) -> Color {
    Color {
        r: idx,
        g: 0,
        b: 0,
        a: 0,
    }
}

/// Alpha 1 marks "the terminal's default colour".
const DEFAULT: Color = Color {
    r: 0,
    g: 0,
    b: 0,
    a: 1,
};

/// The theme-colour string for a highlighted token: `ansi:N`, `None` for the
/// default colour (the caller falls back to the theme's text colour), or hex.
pub fn token_color(c: Color) -> Option<String> {
    match c.a {
        0 => Some(format!("ansi:{}", c.r & 15)),
        1 => None,
        _ => Some(format!("#{:02x}{:02x}{:02x}", c.r, c.g, c.b)),
    }
}

fn ansi_theme() -> Theme {
    // (scopes, palette slot, italic)
    let rules: &[(&str, Color, bool)] = &[
        ("comment, punctuation.definition.comment", ansi(8), true),
        (
            "meta.structure.dictionary.key, meta.structure.dictionary.key string, meta.structure.dictionary.key punctuation.definition.string, meta.mapping.key, meta.mapping.key string, meta.mapping.key punctuation.definition.string, support.type.property-name",
            ansi(4),
            false,
        ),
        ("string, punctuation.definition.string", ansi(2), false),
        ("constant.character.escape", ansi(6), false),
        (
            "constant.numeric, constant.language, constant.character",
            ansi(3),
            false,
        ),
        (
            "constant.other.color, punctuation.definition.constant.css",
            ansi(5),
            false,
        ),
        (
            "keyword, storage.modifier, storage.type.function",
            ansi(5),
            false,
        ),
        ("keyword.operator", DEFAULT, false),
        (
            "storage.type, support.type, entity.name.type, entity.name.class",
            ansi(6),
            false,
        ),
        (
            "entity.name.function, support.function, variable.function, support.macro, entity.name.function.macro, entity.name.macro, punctuation.definition.macro",
            ansi(4),
            false,
        ),
        ("variable.parameter", ansi(6), false),
        ("entity.name.tag", ansi(4), false),
        ("entity.other.attribute-name", ansi(3), false),
        ("support.constant.property-value", ansi(3), false),
        ("variable.language, support.constant", ansi(1), false),
        ("markup.heading", ansi(4), false),
        ("meta.diff.header.from-file", ansi(1), false),
        ("meta.diff.header.to-file", ansi(2), false),
        (
            "punctuation.definition.from-file, punctuation.definition.to-file, punctuation.definition.inserted, punctuation.definition.deleted",
            ansi(5),
            false,
        ),
        (
            "meta.diff.range, punctuation.definition.range.diff",
            ansi(6),
            false,
        ),
        ("markup.inserted", ansi(2), false),
        ("markup.deleted", ansi(1), false),
        ("invalid", ansi(1), false),
    ];
    Theme {
        name: Some(ANSI_CODE_THEME.to_string()),
        author: None,
        settings: ThemeSettings {
            foreground: Some(DEFAULT),
            ..ThemeSettings::default()
        },
        scopes: rules
            .iter()
            .filter_map(|&(scope, color, italic)| {
                Some(ThemeItem {
                    scope: ScopeSelectors::from_str(scope).ok()?,
                    style: StyleModifier {
                        foreground: Some(color),
                        background: None,
                        font_style: italic.then_some(FontStyle::ITALIC),
                    },
                })
            })
            .collect(),
    }
}

/// One line of a highlighted code block: each token's colour and its byte
/// range in the line (trailing newline left out, empty tokens dropped), or
/// `None` where syntect failed on the line and it is shown uncoloured.
pub(crate) type HighlightedLine = Option<Vec<(Color, Range<u32>)>>;

/// A code block highlighted once, with what it was highlighted for, so a
/// lookup compares the whole key rather than trusting a hash.
pub(crate) struct Highlighted {
    lang: String,
    code_theme: String,
    literal: String,
    /// One entry per line of `literal`, as `LinesWithEndings` splits it.
    pub(crate) lines: Vec<HighlightedLine>,
}

impl Highlighted {
    /// Bytes the entry holds, for the cache's bound.
    fn bytes(&self) -> usize {
        let token = std::mem::size_of::<(Color, Range<u32>)>();
        std::mem::size_of::<Self>()
            + self.lang.len()
            + self.code_theme.len()
            + self.literal.len()
            + self.lines.len() * std::mem::size_of::<HighlightedLine>()
            + self
                .lines
                .iter()
                .map(|l| l.as_ref().map_or(0, |t| t.len() * token))
                .sum::<usize>()
    }

    fn is(&self, lang: &str, code_theme: &str, literal: &str) -> bool {
        self.lang == lang && self.code_theme == code_theme && self.literal == literal
    }
}

/// Bound on the bytes the highlight cache holds. A code block is laid out
/// again on every resize, theme change, sidebar toggle and reload, and
/// highlighting is most of that work; the cache keeps the result. An insert
/// that would pass the bound clears the cache first, like the image cache:
/// crude, but a document whose code needs more than this only loses the
/// cache's help, never correctness.
const HIGHLIGHT_CACHE_MAX_BYTES: usize = 32 * 1024 * 1024;

#[derive(Default)]
struct HighlightCache {
    /// Keyed by a hash of (language, code theme, text); entries that share
    /// a hash share the bucket and are told apart by comparing the text.
    map: HashMap<u64, Vec<Arc<Highlighted>>>,
    bytes: usize,
}

fn highlight_cache() -> &'static Mutex<HighlightCache> {
    static CACHE: OnceLock<Mutex<HighlightCache>> = OnceLock::new();
    CACHE.get_or_init(Default::default)
}

fn cache_key(lang: &str, code_theme: &str, literal: &str) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    (lang, code_theme, literal).hash(&mut h);
    h.finish()
}

fn cache_get(key: u64, lang: &str, code_theme: &str, literal: &str) -> Option<Arc<Highlighted>> {
    let cache = highlight_cache().lock().ok()?;
    cache
        .map
        .get(&key)?
        .iter()
        .find(|e| e.is(lang, code_theme, literal))
        .cloned()
}

fn cache_put(key: u64, entry: Arc<Highlighted>) {
    let Ok(mut cache) = highlight_cache().lock() else {
        return;
    };
    let known = cache.map.get(&key).is_some_and(|bucket| {
        bucket
            .iter()
            .any(|e| e.is(&entry.lang, &entry.code_theme, &entry.literal))
    });
    if known {
        return; // another thread got there first
    }
    let incoming = entry.bytes();
    if cache.bytes + incoming > HIGHLIGHT_CACHE_MAX_BYTES {
        cache.map.clear();
        cache.bytes = 0;
    }
    cache.bytes += incoming;
    cache.map.entry(key).or_default().push(entry);
}

/// Highlight `literal` (tabs already expanded) as `lang` in code theme
/// `code_theme`, line by line with one highlighter, so a construct spanning
/// lines (a block comment, a string) colours every line it covers.
fn highlight_uncached(lang: &str, code_theme: &str, literal: &str) -> Highlighted {
    let ss = syntax_set();
    let ts = theme_set();
    let syntax = ss
        .find_syntax_by_token(lang)
        .unwrap_or_else(|| ss.find_syntax_plain_text());
    let theme = ts
        .themes
        .get(code_theme)
        .or_else(|| ts.themes.get("base16-ocean.dark"))
        .unwrap_or_else(|| ts.themes.values().next().unwrap());
    let mut highlighter = HighlightLines::new(syntax, theme);
    let lines = LinesWithEndings::from(literal)
        .map(|line| {
            // Token offsets are u32; a longer line is shown uncoloured.
            u32::try_from(line.len()).ok()?;
            let ranges = highlighter.highlight_line(line, ss).ok()?;
            let mut tokens = Vec::with_capacity(ranges.len());
            let mut at = 0u32;
            for (style, text) in ranges {
                let start = at;
                at += text.len() as u32;
                let len = text.trim_end_matches('\n').len() as u32;
                if len > 0 {
                    tokens.push((style.foreground, start..start + len));
                }
            }
            Some(tokens)
        })
        .collect();
    Highlighted {
        lang: lang.to_string(),
        code_theme: code_theme.to_string(),
        literal: literal.to_string(),
        lines,
    }
}

/// Highlight a code block through a process-wide cache: laying the same
/// code out again (a resize, the sidebar, a theme picked twice, a reload
/// that left the block alone) costs a lookup instead of a parse. `literal`
/// has its tabs expanded.
pub(crate) fn highlight_code(lang: &str, code_theme: &str, literal: &str) -> Arc<Highlighted> {
    #[cfg(test)]
    if BYPASS_CACHE.get() {
        return Arc::new(highlight_uncached(lang, code_theme, literal));
    }
    let key = cache_key(lang, code_theme, literal);
    if let Some(hit) = cache_get(key, lang, code_theme, literal) {
        return hit;
    }
    let entry = Arc::new(highlight_uncached(lang, code_theme, literal));
    cache_put(key, Arc::clone(&entry));
    entry
}

#[cfg(test)]
thread_local! {
    /// Tests that need a reference layout set this to highlight from scratch
    /// on their own thread, never touching the cache.
    pub(crate) static BYPASS_CACHE: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Below this much code in all a document is highlighted on the calling
/// thread: starting workers would cost more than it saves.
pub(crate) const PARALLEL_MIN_BYTES: usize = 16 * 1024;

/// Highlight the code blocks a layout is about to need, `(lang, literal)`
/// each, on worker threads, so the layout finds them in the cache. Blocks
/// already cached are skipped; each block is highlighted start to end by one
/// highlighter, as [`highlight_code`] would.
pub(crate) fn prewarm(blocks: Vec<(&str, &str)>, code_theme: &str) {
    #[cfg(test)]
    if BYPASS_CACHE.get() {
        return;
    }
    let mut jobs: Vec<(u64, &str, &str)> = blocks
        .into_iter()
        .map(|(lang, literal)| (cache_key(lang, code_theme, literal), lang, literal))
        .filter(|(key, lang, literal)| cache_get(*key, lang, code_theme, literal).is_none())
        .collect();
    // The same block twice (a snippet repeated, a block in a footnote) is
    // one job.
    jobs.sort_unstable();
    jobs.dedup();
    let total: usize = jobs.iter().map(|(_, _, l)| l.len()).sum();
    // An entry runs a few times the size of its text: past a quarter of the
    // bound the cache would clear under the workers, and the layout would
    // highlight everything again anyway.
    if jobs.len() < 2 || !(PARALLEL_MIN_BYTES..=HIGHLIGHT_CACHE_MAX_BYTES / 4).contains(&total) {
        return;
    }
    let workers = std::thread::available_parallelism()
        .map_or(1, |n| n.get())
        .min(jobs.len());
    if workers < 2 {
        return;
    }
    // Longest first, so no worker is left with one big block at the end.
    jobs.sort_by_key(|(_, _, l)| std::cmp::Reverse(l.len()));
    let next = AtomicUsize::new(0);
    std::thread::scope(|s| {
        for _ in 0..workers {
            s.spawn(|| {
                while let Some((key, lang, literal)) =
                    jobs.get(next.fetch_add(1, Ordering::Relaxed))
                {
                    if cache_get(*key, lang, code_theme, literal).is_none() {
                        let entry = highlight_uncached(lang, code_theme, literal);
                        cache_put(*key, Arc::new(entry));
                    }
                }
            });
        }
    });
}
