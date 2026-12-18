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
        for theme in [github(false), github(true), vscode(true), vscode(false)] {
            if let Some(name) = theme.name.clone() {
                set.themes.insert(name, theme);
            }
        }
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

/// The theme colour for a highlighted token: a palette slot, `None` for the
/// default colour (the caller falls back to the theme's text colour), or RGB.
pub fn token_color(c: Color) -> Option<crate::theme::ColorSpec> {
    use crate::theme::ColorSpec;
    match c.a {
        0 => Some(ColorSpec::Ansi(c.r & 15)),
        1 => None,
        _ => Some(ColorSpec::Rgb(c.r, c.g, c.b)),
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
    rules_theme(ANSI_CODE_THEME, DEFAULT, rules)
}

/// A code theme from a table of `(scope selectors, colour, italic)` rules
/// over a default text colour. As in TextMate, the most specific matching
/// selector wins, not the first. A selector that fails to parse is skipped
/// in release builds and fails debug builds (and so the tests).
fn rules_theme(name: &str, fg: Color, rules: &[(&str, Color, bool)]) -> Theme {
    Theme {
        name: Some(name.to_string()),
        author: None,
        settings: ThemeSettings {
            foreground: Some(fg),
            ..ThemeSettings::default()
        },
        scopes: rules
            .iter()
            .filter_map(|&(scope, color, italic)| {
                let selectors = ScopeSelectors::from_str(scope);
                debug_assert!(selectors.is_ok(), "bad scope selector in {name}: {scope}");
                Some(ThemeItem {
                    scope: selectors.ok()?,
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

/// Code theme names of the GitHub and VS Code themes.
pub const GITHUB_LIGHT_CODE_THEME: &str = "github-light";
pub const GITHUB_DARK_CODE_THEME: &str = "github-dark";
pub const VSCODE_DARK_CODE_THEME: &str = "vscode-dark";
pub const VSCODE_LIGHT_CODE_THEME: &str = "vscode-light";

/// An opaque RGB colour from `0xRRGGBB`.
const fn rgb(hex: u32) -> Color {
    Color {
        r: (hex >> 16) as u8,
        g: (hex >> 8) as u8,
        b: hex as u8,
        a: 0xff,
    }
}

/// Code as github.com highlights it: the Primer "prettylights" token colours.
/// ink draws no token backgrounds, so diff lines get the alert colours GitHub
/// prints over its red and green fills.
fn github(dark: bool) -> Theme {
    let c = |light: u32, dark_: u32| rgb(if dark { dark_ } else { light });
    let fg = c(0x1f2328, 0xf0f6fc);
    let red = c(0xcf222e, 0xff7b72);
    let blue = c(0x0550ae, 0x79c0ff);
    let navy = c(0x0a3069, 0xa5d6ff);
    let orange = c(0x953800, 0xffa657);
    let purple = c(0x8250df, 0xd2a8ff);
    let green = c(0x116329, 0x7ee787);
    let deleted = c(0x82071e, 0xffa198);
    let rules = [
        (
            "comment, punctuation.definition.comment, string.comment",
            c(0x59636e, 0x9198a1),
            false,
        ),
        ("constant.other.placeholder, constant.character", red, false),
        (
            "constant, entity.name.constant, variable.other.constant, variable.other.enummember, variable.language, entity",
            blue,
            false,
        ),
        (
            "entity.name, meta.export.default, meta.definition.variable",
            orange,
            false,
        ),
        ("variable.parameter.function", fg, false),
        ("entity.name.function, variable.function", purple, false),
        ("entity.name.tag, support.class.component", green, false),
        ("keyword, storage, storage.type", red, false),
        (
            "storage.modifier.package, storage.modifier.import, storage.type.java",
            fg,
            false,
        ),
        (
            "string, punctuation.definition.string, string punctuation.section.embedded source, string.regexp",
            navy,
            false,
        ),
        ("string.regexp constant.character.escape", green, false),
        (
            "support, meta.property-name, support.constant, support.variable, meta.module-reference, meta.diff.header",
            blue,
            false,
        ),
        ("variable", orange, false),
        ("variable.other", fg, false),
        ("invalid", deleted, false),
        ("punctuation.definition.list.begin.markdown", orange, false),
        (
            "markup.heading, markup.heading entity.name",
            c(0x0550ae, 0x1f6feb),
            false,
        ),
        ("markup.quote", green, false),
        ("markup.raw", blue, false),
        (
            "markup.deleted, meta.diff.header.from-file, punctuation.definition.deleted",
            deleted,
            false,
        ),
        (
            "markup.inserted, meta.diff.header.to-file, punctuation.definition.inserted",
            green,
            false,
        ),
        ("markup.changed, punctuation.definition.changed", orange, false),
        ("meta.diff.range", purple, false),
    ];
    let name = if dark {
        GITHUB_DARK_CODE_THEME
    } else {
        GITHUB_LIGHT_CODE_THEME
    };
    rules_theme(name, fg, &rules)
}

/// Code as VS Code highlights it by default: the Dark+ / Light+ token colours
/// that Dark Modern and Light Modern inherit, over their editor foreground.
fn vscode(dark: bool) -> Theme {
    let c = |dark_: u32, light: u32| rgb(if dark { dark_ } else { light });
    let keyword = c(0x569cd6, 0x0000ff);
    let string = c(0xce9178, 0xa31515);
    let rules = [
        (
            "comment, punctuation.definition.comment",
            c(0x6a9955, 0x008000),
            false,
        ),
        ("string, punctuation.definition.string", string, false),
        ("string.regexp", c(0xd16969, 0x811f3f), false),
        ("constant.character.escape", c(0xd7ba7d, 0xee0000), false),
        (
            "constant.numeric, keyword.other.unit",
            c(0xb5cea8, 0x098658),
            false,
        ),
        (
            "constant.language, constant.character, variable.language, keyword, storage, storage.type, storage.modifier, meta.preprocessor, entity.name.function.preprocessor",
            keyword,
            false,
        ),
        (
            "keyword.control, keyword.other.using, keyword.other.operator",
            c(0xc586c0, 0xaf00db),
            false,
        ),
        ("keyword.operator", c(0xd4d4d4, 0x000000), false),
        (
            "keyword.operator.new, keyword.operator.expression, keyword.operator.word",
            keyword,
            false,
        ),
        (
            "entity.name.function, support.function, variable.function, support.macro, entity.name.function.macro",
            c(0xdcdcaa, 0x795e26),
            false,
        ),
        (
            "entity.name.type, entity.name.class, entity.name.struct, entity.name.enum, entity.name.trait, entity.name.namespace, entity.other.inherited-class, support.class, support.type",
            c(0x4ec9b0, 0x267f99),
            false,
        ),
        (
            "variable, variable.parameter, meta.definition.variable.name, support.variable, entity.name.variable",
            c(0x9cdcfe, 0x001080),
            false,
        ),
        (
            "variable.other.constant, variable.other.enummember",
            c(0x4fc1ff, 0x0070c1),
            false,
        ),
        (
            "support.type.property-name, meta.object-literal.key, meta.mapping.key string, meta.structure.dictionary.key string",
            c(0x9cdcfe, 0x0451a5),
            false,
        ),
        ("entity.name.tag", c(0x569cd6, 0x800000), false),
        ("punctuation.definition.tag", c(0x808080, 0x800000), false),
        ("entity.other.attribute-name", c(0x9cdcfe, 0xe50000), false),
        (
            "support.constant.property-value, constant.other.color",
            c(0xce9178, 0x0451a5),
            false,
        ),
        ("markup.heading", c(0x569cd6, 0x800000), false),
        ("markup.bold", c(0x569cd6, 0x000080), false),
        ("markup.inline.raw", c(0xce9178, 0x800000), false),
        ("markup.quote", c(0x6a9955, 0x0451a5), false),
        (
            "punctuation.definition.list.begin.markdown",
            c(0x6796e6, 0x0451a5),
            false,
        ),
        ("markup.inserted", c(0xb5cea8, 0x098658), false),
        ("markup.deleted", string, false),
        ("markup.changed, meta.diff.header", c(0x569cd6, 0x0451a5), false),
        ("invalid", c(0xf44747, 0xcd3131), false),
    ];
    let (name, fg) = if dark {
        (VSCODE_DARK_CODE_THEME, rgb(0xcccccc))
    } else {
        (VSCODE_LIGHT_CODE_THEME, rgb(0x3b3b3b))
    };
    rules_theme(name, fg, &rules)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every built-in code theme is registered under its own name. Building
    /// them also checks every selector parses (the `debug_assert!` in
    /// [`rules_theme`]).
    #[test]
    fn built_in_code_themes_are_registered() {
        let set = theme_set();
        for name in [
            ANSI_CODE_THEME,
            GITHUB_LIGHT_CODE_THEME,
            GITHUB_DARK_CODE_THEME,
            VSCODE_DARK_CODE_THEME,
            VSCODE_LIGHT_CODE_THEME,
        ] {
            let theme = set.themes.get(name);
            assert!(theme.is_some(), "{name} not registered");
            assert_eq!(theme.unwrap().name.as_deref(), Some(name));
        }
    }

    /// Tokens get the source theme's colours: a Rust keyword, string and
    /// comment through each new code theme.
    #[test]
    fn code_themes_colour_tokens_like_their_source() {
        use syntect::easy::HighlightLines;
        let ss = syntax_set();
        let rust = ss.find_syntax_by_token("rust").unwrap();
        let colour_of = |theme: &str, line: &str, token: &str| {
            let theme = &theme_set().themes[theme];
            let mut h = HighlightLines::new(rust, theme);
            h.highlight_line(line, ss)
                .unwrap()
                .into_iter()
                .find(|(_, t)| t.trim() == token)
                .and_then(|(s, _)| token_color(s.foreground))
                .map(|c| match c {
                    crate::theme::ColorSpec::Rgb(r, g, b) => format!("#{r:02x}{g:02x}{b:02x}"),
                    other => format!("{other:?}"),
                })
                .unwrap_or_else(|| panic!("{token} not found"))
        };
        let line = "let s = \"hi\"; // note\n";
        for (theme, kw, string, comment) in [
            (GITHUB_LIGHT_CODE_THEME, "#cf222e", "#0a3069", "#59636e"),
            (GITHUB_DARK_CODE_THEME, "#ff7b72", "#a5d6ff", "#9198a1"),
            (VSCODE_DARK_CODE_THEME, "#569cd6", "#ce9178", "#6a9955"),
            (VSCODE_LIGHT_CODE_THEME, "#0000ff", "#a31515", "#008000"),
        ] {
            assert_eq!(colour_of(theme, line, "let"), kw, "{theme} keyword");
            assert_eq!(colour_of(theme, line, "hi"), string, "{theme} string");
            assert_eq!(colour_of(theme, line, "note"), comment, "{theme} comment");
        }
        assert_eq!(
            colour_of(VSCODE_DARK_CODE_THEME, "fn main() {}\n", "main"),
            "#dcdcaa"
        );
        assert_eq!(
            colour_of(GITHUB_LIGHT_CODE_THEME, "fn main() {}\n", "main"),
            "#8250df"
        );
    }
}
