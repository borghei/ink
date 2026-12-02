//! Shared syntect assets.
//!
//! `SyntaxSet::load_defaults_newlines()` and `ThemeSet::load_defaults()`
//! deserialize syntect's bundled binary dumps — tens of milliseconds and a
//! large allocation each. They used to run inside `layout_document`, i.e. on
//! every startup, resize, theme-picker keystroke, and watch reload. Loading
//! them once behind a `OnceLock` removes that cost from every rebuild.

use std::str::FromStr;
use std::sync::OnceLock;
use syntect::highlighting::{
    Color, FontStyle, ScopeSelectors, StyleModifier, Theme, ThemeItem, ThemeSet, ThemeSettings,
};
use syntect::parsing::SyntaxSet;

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
