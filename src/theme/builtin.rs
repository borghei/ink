use super::caps::ColorLevel;
use super::{Theme, ThemeColors};

// Design system notes:
// - search_match/search_current are used as FG colors (underline+bold style, not bg)
//   so they must be high-contrast against the theme bg
// - blockquote_bar is a structural element — needs to be clearly visible
// - code_block_bg should have noticeable contrast from main bg
// - status_bar_bg should be distinctly different from main bg
// - bold should be brighter/whiter than regular fg on dark themes

pub fn dark() -> Theme {
    Theme {
        name: "dark".to_string(),
        code_theme: "base16-ocean.dark".to_string(),
        colors: ThemeColors {
            bg: Some("#1a1b26".to_string()),
            fg: "#c0caf5".to_string(),
            heading1: "#7aa2f7".to_string(),
            heading2: "#7dcfff".to_string(),
            heading3: "#bb9af7".to_string(),
            heading4: "#9ece6a".to_string(),
            heading5: "#e0af68".to_string(),
            heading6: "#f7768e".to_string(),
            bold: "#e6e8f0".to_string(),
            italic: "#c0caf5".to_string(),
            strikethrough: "#565f89".to_string(),
            code_fg: "#a9b1d6".to_string(),
            code_bg: "#24283b".to_string(),
            code_block_bg: "#24283b".to_string(),
            link: "#7aa2f7".to_string(),
            link_url: "#565f89".to_string(),
            blockquote_bar: "#565f89".to_string(),
            blockquote_text: "#a9b1d6".to_string(),
            list_bullet: "#7aa2f7".to_string(),
            list_number: "#7aa2f7".to_string(),
            table_border: "#3b4261".to_string(),
            table_header: "#7dcfff".to_string(),
            hr: "#3b4261".to_string(),
            task_done: "#9ece6a".to_string(),
            task_pending: "#565f89".to_string(),
            search_match: "#e0af68".to_string(),
            search_current: "#ff9e64".to_string(),
            selection_bg: Some("#33467c".to_string()),
            selection_fg: Some("#c0caf5".to_string()),
            status_bar_bg: "#16161e".to_string(),
            status_bar_fg: "#a9b1d6".to_string(),
            toc_active: "#7aa2f7".to_string(),
            toc_inactive: "#565f89".to_string(),
            admonition_note: "#7aa2f7".to_string(),
            admonition_warning: "#e0af68".to_string(),
            admonition_tip: "#9ece6a".to_string(),
            admonition_important: "#bb9af7".to_string(),
            admonition_caution: "#f7768e".to_string(),
        },
    }
}

pub fn light() -> Theme {
    Theme {
        name: "light".to_string(),
        code_theme: "InspiredGitHub".to_string(),
        colors: ThemeColors {
            bg: Some("#ffffff".to_string()),
            fg: "#24292f".to_string(),
            heading1: "#0550ae".to_string(),
            heading2: "#0969da".to_string(),
            heading3: "#8250df".to_string(),
            heading4: "#116329".to_string(),
            heading5: "#953800".to_string(),
            heading6: "#cf222e".to_string(),
            bold: "#1a1a1a".to_string(),
            italic: "#24292f".to_string(),
            strikethrough: "#6e7781".to_string(),
            code_fg: "#24292f".to_string(),
            code_bg: "#eef1f5".to_string(),
            code_block_bg: "#f6f8fa".to_string(),
            link: "#0969da".to_string(),
            link_url: "#57606a".to_string(),
            blockquote_bar: "#0969da".to_string(),
            blockquote_text: "#57606a".to_string(),
            list_bullet: "#0550ae".to_string(),
            list_number: "#0550ae".to_string(),
            table_border: "#d0d7de".to_string(),
            table_header: "#0550ae".to_string(),
            hr: "#d0d7de".to_string(),
            task_done: "#116329".to_string(),
            task_pending: "#6e7781".to_string(),
            // Search: must be visible as FG on white — use warm dark tones
            search_match: "#b35000".to_string(), // burnt orange — visible on white
            search_current: "#cf222e".to_string(), // red — unmistakable current match
            selection_bg: Some("#cfe4ff".to_string()),
            selection_fg: Some("#24292f".to_string()),
            status_bar_bg: "#d0d7de".to_string(),
            status_bar_fg: "#24292f".to_string(),
            toc_active: "#0550ae".to_string(),
            toc_inactive: "#6e7781".to_string(),
            admonition_note: "#0969da".to_string(),
            admonition_warning: "#9a6700".to_string(),
            admonition_tip: "#116329".to_string(),
            admonition_important: "#8250df".to_string(),
            admonition_caution: "#cf222e".to_string(),
        },
    }
}

/// Markdown as github.com renders it (Primer, light). GitHub draws every
/// heading in the text colour and tells levels apart by size; ink keeps h1–h3
/// in the text colour too (their markers differ), softens h4–h5 a little and
/// gives h6 GitHub's own muted grey. Unlike `light`, nothing is rainbow.
pub fn github_light() -> Theme {
    let c = |s: &str| s.to_string();
    Theme {
        name: c("github-light"),
        code_theme: c(crate::highlight::GITHUB_LIGHT_CODE_THEME),
        colors: ThemeColors {
            bg: Some(c("#ffffff")),
            fg: c("#1f2328"),
            heading1: c("#1f2328"),
            heading2: c("#1f2328"),
            heading3: c("#1f2328"),
            heading4: c("#424a53"),
            heading5: c("#424a53"),
            heading6: c("#59636e"),
            bold: c("#1f2328"),
            italic: c("#1f2328"),
            strikethrough: c("#59636e"),
            code_fg: c("#1f2328"),
            code_bg: c("#eff1f3"), // GitHub's 12% grey tint, flattened onto white
            code_block_bg: c("#f6f8fa"),
            link: c("#0969da"),
            link_url: c("#59636e"),
            // GitHub's quote bar is a thick #d1d9e0 stripe; a one-cell line
            // needs the stronger border grey to stay visible.
            blockquote_bar: c("#818b98"),
            blockquote_text: c("#59636e"),
            list_bullet: c("#1f2328"),
            list_number: c("#1f2328"),
            table_border: c("#d1d9e0"),
            table_header: c("#1f2328"),
            hr: c("#d1d9e0"),
            task_done: c("#0969da"),
            task_pending: c("#59636e"),
            search_match: c("#9a6700"),
            search_current: c("#d1242f"),
            selection_bg: Some(c("#b6e3ff")),
            selection_fg: Some(c("#1f2328")),
            status_bar_bg: c("#e6eaef"),
            status_bar_fg: c("#59636e"),
            toc_active: c("#0969da"),
            toc_inactive: c("#59636e"),
            admonition_note: c("#0969da"),
            admonition_warning: c("#9a6700"),
            admonition_tip: c("#1a7f37"),
            admonition_important: c("#8250df"),
            admonition_caution: c("#d1242f"),
        },
    }
}

/// Markdown as github.com renders it in dark mode. Headings as in
/// [`github_light`]; bold is pure white so it stands out from the text.
pub fn github_dark() -> Theme {
    let c = |s: &str| s.to_string();
    Theme {
        name: c("github-dark"),
        code_theme: c(crate::highlight::GITHUB_DARK_CODE_THEME),
        colors: ThemeColors {
            bg: Some(c("#0d1117")),
            fg: c("#f0f6fc"),
            heading1: c("#f0f6fc"),
            heading2: c("#f0f6fc"),
            heading3: c("#f0f6fc"),
            heading4: c("#d1d7e0"),
            heading5: c("#d1d7e0"),
            heading6: c("#9198a1"),
            bold: c("#ffffff"),
            italic: c("#f0f6fc"),
            strikethrough: c("#9198a1"),
            code_fg: c("#f0f6fc"),
            code_bg: c("#1f232a"), // GitHub's 20% grey tint, flattened onto the page
            code_block_bg: c("#151b23"),
            link: c("#4493f8"),
            link_url: c("#9198a1"),
            blockquote_bar: c("#656c76"),
            blockquote_text: c("#9198a1"),
            list_bullet: c("#f0f6fc"),
            list_number: c("#f0f6fc"),
            table_border: c("#3d444d"),
            table_header: c("#f0f6fc"),
            hr: c("#3d444d"),
            task_done: c("#4493f8"),
            task_pending: c("#9198a1"),
            search_match: c("#d29922"),
            search_current: c("#f85149"),
            selection_bg: Some(c("#1f4a85")),
            selection_fg: Some(c("#f0f6fc")),
            status_bar_bg: c("#212830"),
            status_bar_fg: c("#9198a1"),
            toc_active: c("#4493f8"),
            toc_inactive: c("#9198a1"),
            admonition_note: c("#4493f8"),
            admonition_warning: c("#d29922"),
            admonition_tip: c("#3fb950"),
            admonition_important: c("#ab7df8"),
            admonition_caution: c("#f85149"),
        },
    }
}

/// VS Code's default dark theme, Dark Modern: its editor, status bar, link
/// and selection colours. Headings and inline code take the colours VS Code
/// gives them while you edit markdown (Dark+ tokens), one per level.
pub fn vscode_dark() -> Theme {
    let c = |s: &str| s.to_string();
    Theme {
        name: c("vscode-dark"),
        code_theme: c(crate::highlight::VSCODE_DARK_CODE_THEME),
        colors: ThemeColors {
            bg: Some(c("#1f1f1f")),
            fg: c("#cccccc"),
            heading1: c("#569cd6"),
            heading2: c("#4ec9b0"),
            heading3: c("#c586c0"),
            heading4: c("#dcdcaa"),
            heading5: c("#ce9178"),
            heading6: c("#b5cea8"),
            bold: c("#ffffff"),
            italic: c("#cccccc"),
            strikethrough: c("#6e7681"),
            code_fg: c("#ce9178"),
            code_bg: c("#2b2b2b"),
            code_block_bg: c("#2b2b2b"),
            link: c("#4daafc"),
            link_url: c("#9d9d9d"),
            blockquote_bar: c("#616161"),
            blockquote_text: c("#9d9d9d"),
            list_bullet: c("#6796e6"),
            list_number: c("#6796e6"),
            table_border: c("#454545"),
            table_header: c("#569cd6"),
            hr: c("#454545"),
            task_done: c("#89d185"),
            task_pending: c("#6e7681"),
            search_match: c("#cca700"),
            search_current: c("#f48771"),
            selection_bg: Some(c("#264f78")),
            selection_fg: Some(c("#ffffff")),
            status_bar_bg: c("#181818"),
            status_bar_fg: c("#cccccc"),
            toc_active: c("#4daafc"),
            toc_inactive: c("#9d9d9d"),
            admonition_note: c("#3794ff"),
            admonition_warning: c("#cca700"),
            admonition_tip: c("#89d185"),
            admonition_important: c("#b180d7"),
            admonition_caution: c("#f14c4c"),
        },
    }
}

/// VS Code's default light theme, Light Modern, with Light+ token colours
/// for headings and inline code.
pub fn vscode_light() -> Theme {
    let c = |s: &str| s.to_string();
    Theme {
        name: c("vscode-light"),
        code_theme: c(crate::highlight::VSCODE_LIGHT_CODE_THEME),
        colors: ThemeColors {
            bg: Some(c("#ffffff")),
            fg: c("#3b3b3b"),
            heading1: c("#800000"),
            heading2: c("#267f99"),
            heading3: c("#af00db"),
            heading4: c("#795e26"),
            heading5: c("#0000ff"),
            heading6: c("#098658"),
            bold: c("#1f1f1f"),
            italic: c("#3b3b3b"),
            strikethrough: c("#6e7681"),
            code_fg: c("#a31515"),
            code_bg: c("#e0e0e0"), // textPreformat's 12% black, flattened onto white
            code_block_bg: c("#f8f8f8"),
            link: c("#005fb8"),
            link_url: c("#767676"),
            // Light Modern's quote border (#e5e5e5) vanishes as a one-cell line.
            blockquote_bar: c("#6e7681"),
            blockquote_text: c("#616161"),
            list_bullet: c("#0451a5"),
            list_number: c("#0451a5"),
            table_border: c("#cecece"),
            table_header: c("#0000ff"),
            hr: c("#cecece"),
            task_done: c("#388a34"),
            task_pending: c("#6e7681"),
            search_match: c("#bf8803"),
            search_current: c("#e51400"),
            selection_bg: Some(c("#add6ff")),
            selection_fg: Some(c("#3b3b3b")),
            status_bar_bg: c("#f8f8f8"),
            status_bar_fg: c("#3b3b3b"),
            toc_active: c("#005fb8"),
            toc_inactive: c("#767676"),
            admonition_note: c("#1a85ff"),
            admonition_warning: c("#bf8803"),
            admonition_tip: c("#388a34"),
            admonition_important: c("#652d90"),
            admonition_caution: c("#e51400"),
        },
    }
}

pub fn dracula() -> Theme {
    Theme {
        name: "dracula".to_string(),
        code_theme: "base16-ocean.dark".to_string(),
        colors: ThemeColors {
            bg: Some("#282a36".to_string()),
            fg: "#f8f8f2".to_string(),
            heading1: "#bd93f9".to_string(),
            heading2: "#8be9fd".to_string(),
            heading3: "#ff79c6".to_string(),
            heading4: "#50fa7b".to_string(),
            heading5: "#f1fa8c".to_string(),
            heading6: "#ffb86c".to_string(),
            bold: "#ffffff".to_string(),
            italic: "#f8f8f2".to_string(),
            strikethrough: "#6272a4".to_string(),
            code_fg: "#f8f8f2".to_string(),
            code_bg: "#21222c".to_string(),
            code_block_bg: "#21222c".to_string(),
            link: "#8be9fd".to_string(),
            link_url: "#6272a4".to_string(),
            blockquote_bar: "#6272a4".to_string(),
            blockquote_text: "#f8f8f2".to_string(),
            list_bullet: "#bd93f9".to_string(),
            list_number: "#bd93f9".to_string(),
            table_border: "#44475a".to_string(),
            table_header: "#8be9fd".to_string(),
            hr: "#44475a".to_string(),
            task_done: "#50fa7b".to_string(),
            task_pending: "#6272a4".to_string(),
            search_match: "#f1fa8c".to_string(), // yellow — pops on dark dracula bg
            search_current: "#ffb86c".to_string(), // orange
            selection_bg: Some("#44475a".to_string()),
            selection_fg: Some("#f8f8f2".to_string()),
            status_bar_bg: "#21222c".to_string(),
            status_bar_fg: "#f8f8f2".to_string(),
            toc_active: "#bd93f9".to_string(),
            toc_inactive: "#6272a4".to_string(),
            admonition_note: "#8be9fd".to_string(),
            admonition_warning: "#f1fa8c".to_string(),
            admonition_tip: "#50fa7b".to_string(),
            admonition_important: "#bd93f9".to_string(),
            admonition_caution: "#ff5555".to_string(),
        },
    }
}

pub fn catppuccin() -> Theme {
    Theme {
        name: "catppuccin".to_string(),
        code_theme: "base16-ocean.dark".to_string(),
        colors: ThemeColors {
            bg: Some("#1e1e2e".to_string()),
            fg: "#cdd6f4".to_string(),
            heading1: "#89b4fa".to_string(),
            heading2: "#74c7ec".to_string(),
            heading3: "#cba6f7".to_string(),
            heading4: "#a6e3a1".to_string(),
            heading5: "#f9e2af".to_string(),
            heading6: "#f38ba8".to_string(),
            bold: "#e4e8f4".to_string(),
            italic: "#cdd6f4".to_string(),
            strikethrough: "#585b70".to_string(),
            code_fg: "#cdd6f4".to_string(),
            code_bg: "#181825".to_string(),
            code_block_bg: "#181825".to_string(),
            link: "#89b4fa".to_string(),
            link_url: "#585b70".to_string(),
            blockquote_bar: "#585b70".to_string(),
            blockquote_text: "#bac2de".to_string(),
            list_bullet: "#89b4fa".to_string(),
            list_number: "#89b4fa".to_string(),
            table_border: "#45475a".to_string(),
            table_header: "#74c7ec".to_string(),
            hr: "#45475a".to_string(),
            task_done: "#a6e3a1".to_string(),
            task_pending: "#585b70".to_string(),
            search_match: "#f9e2af".to_string(), // peach — warm accent
            search_current: "#fab387".to_string(), // orange
            selection_bg: Some("#45475a".to_string()),
            selection_fg: Some("#cdd6f4".to_string()),
            status_bar_bg: "#11111b".to_string(),
            status_bar_fg: "#bac2de".to_string(),
            toc_active: "#89b4fa".to_string(),
            toc_inactive: "#585b70".to_string(),
            admonition_note: "#89b4fa".to_string(),
            admonition_warning: "#f9e2af".to_string(),
            admonition_tip: "#a6e3a1".to_string(),
            admonition_important: "#cba6f7".to_string(),
            admonition_caution: "#f38ba8".to_string(),
        },
    }
}

pub fn nord() -> Theme {
    Theme {
        name: "nord".to_string(),
        code_theme: "base16-ocean.dark".to_string(),
        colors: ThemeColors {
            bg: Some("#2e3440".to_string()),
            fg: "#d8dee9".to_string(),
            heading1: "#88c0d0".to_string(),
            heading2: "#81a1c1".to_string(),
            heading3: "#b48ead".to_string(),
            heading4: "#a3be8c".to_string(),
            heading5: "#ebcb8b".to_string(),
            heading6: "#bf616a".to_string(),
            bold: "#eceff4".to_string(),
            italic: "#d8dee9".to_string(),
            strikethrough: "#4c566a".to_string(),
            code_fg: "#d8dee9".to_string(),
            code_bg: "#3b4252".to_string(),
            code_block_bg: "#3b4252".to_string(),
            link: "#88c0d0".to_string(),
            link_url: "#4c566a".to_string(),
            blockquote_bar: "#616e88".to_string(),
            blockquote_text: "#d8dee9".to_string(),
            list_bullet: "#88c0d0".to_string(),
            list_number: "#88c0d0".to_string(),
            table_border: "#4c566a".to_string(),
            table_header: "#88c0d0".to_string(),
            hr: "#4c566a".to_string(),
            task_done: "#a3be8c".to_string(),
            task_pending: "#4c566a".to_string(),
            search_match: "#ebcb8b".to_string(),   // warm yellow
            search_current: "#d08770".to_string(), // aurora orange
            selection_bg: Some("#434c5e".to_string()),
            selection_fg: Some("#eceff4".to_string()),
            status_bar_bg: "#3b4252".to_string(),
            status_bar_fg: "#d8dee9".to_string(),
            toc_active: "#88c0d0".to_string(),
            toc_inactive: "#4c566a".to_string(),
            admonition_note: "#88c0d0".to_string(),
            admonition_warning: "#ebcb8b".to_string(),
            admonition_tip: "#a3be8c".to_string(),
            admonition_important: "#b48ead".to_string(),
            admonition_caution: "#bf616a".to_string(),
        },
    }
}

pub fn tokyo_night() -> Theme {
    dark()
}

pub fn gruvbox() -> Theme {
    Theme {
        name: "gruvbox".to_string(),
        code_theme: "base16-ocean.dark".to_string(),
        colors: ThemeColors {
            bg: Some("#282828".to_string()),
            fg: "#ebdbb2".to_string(),
            heading1: "#83a598".to_string(),
            heading2: "#8ec07c".to_string(),
            heading3: "#d3869b".to_string(),
            heading4: "#b8bb26".to_string(),
            heading5: "#fabd2f".to_string(),
            heading6: "#fb4934".to_string(),
            bold: "#fbf1c7".to_string(),
            italic: "#ebdbb2".to_string(),
            strikethrough: "#665c54".to_string(),
            code_fg: "#ebdbb2".to_string(),
            code_bg: "#1d2021".to_string(),
            code_block_bg: "#1d2021".to_string(),
            link: "#83a598".to_string(),
            link_url: "#665c54".to_string(),
            blockquote_bar: "#7c6f64".to_string(),
            blockquote_text: "#d5c4a1".to_string(),
            list_bullet: "#83a598".to_string(),
            list_number: "#83a598".to_string(),
            table_border: "#504945".to_string(),
            table_header: "#83a598".to_string(),
            hr: "#504945".to_string(),
            task_done: "#b8bb26".to_string(),
            task_pending: "#665c54".to_string(),
            search_match: "#fabd2f".to_string(), // gruvbox yellow
            search_current: "#fe8019".to_string(), // gruvbox orange
            selection_bg: Some("#504945".to_string()),
            selection_fg: Some("#ebdbb2".to_string()),
            status_bar_bg: "#1d2021".to_string(),
            status_bar_fg: "#ebdbb2".to_string(),
            toc_active: "#83a598".to_string(),
            toc_inactive: "#665c54".to_string(),
            admonition_note: "#83a598".to_string(),
            admonition_warning: "#fabd2f".to_string(),
            admonition_tip: "#b8bb26".to_string(),
            admonition_important: "#d3869b".to_string(),
            admonition_caution: "#fb4934".to_string(),
        },
    }
}

pub fn solarized() -> Theme {
    Theme {
        name: "solarized".to_string(),
        code_theme: "Solarized (dark)".to_string(),
        colors: ThemeColors {
            bg: Some("#002b36".to_string()),
            fg: "#839496".to_string(),
            heading1: "#268bd2".to_string(),
            heading2: "#2aa198".to_string(),
            heading3: "#6c71c4".to_string(),
            heading4: "#859900".to_string(),
            heading5: "#b58900".to_string(),
            heading6: "#dc322f".to_string(),
            bold: "#93a1a1".to_string(),
            italic: "#839496".to_string(),
            strikethrough: "#586e75".to_string(),
            code_fg: "#839496".to_string(),
            code_bg: "#073642".to_string(),
            code_block_bg: "#073642".to_string(),
            link: "#268bd2".to_string(),
            link_url: "#586e75".to_string(),
            blockquote_bar: "#657b83".to_string(),
            blockquote_text: "#839496".to_string(),
            list_bullet: "#268bd2".to_string(),
            list_number: "#268bd2".to_string(),
            table_border: "#586e75".to_string(),
            table_header: "#2aa198".to_string(),
            hr: "#586e75".to_string(),
            task_done: "#859900".to_string(),
            task_pending: "#586e75".to_string(),
            search_match: "#b58900".to_string(), // solarized yellow
            search_current: "#cb4b16".to_string(), // solarized orange
            selection_bg: Some("#135b68".to_string()),
            selection_fg: Some("#eee8d5".to_string()),
            status_bar_bg: "#073642".to_string(),
            status_bar_fg: "#839496".to_string(),
            toc_active: "#268bd2".to_string(),
            toc_inactive: "#586e75".to_string(),
            admonition_note: "#268bd2".to_string(),
            admonition_warning: "#b58900".to_string(),
            admonition_tip: "#859900".to_string(),
            admonition_important: "#6c71c4".to_string(),
            admonition_caution: "#dc322f".to_string(),
        },
    }
}

/// Follows the terminal's own colour scheme: every colour is one of the 16
/// palette slots or the terminal default (except the row stripe, see
/// [`stripe`]), there is no background, and code
/// is highlighted with the palette too (`code_theme = "ansi"`). One theme for
/// light and dark terminals alike, like `bat --theme=ansi`.
pub fn terminal() -> Theme {
    let c = |s: &str| s.to_string();
    Theme {
        name: c("terminal"),
        code_theme: c(crate::highlight::ANSI_CODE_THEME),
        colors: ThemeColors {
            bg: None,
            fg: c("default"),
            heading1: c("ansi:blue"),
            heading2: c("ansi:cyan"),
            heading3: c("ansi:magenta"),
            heading4: c("ansi:green"),
            heading5: c("ansi:yellow"),
            heading6: c("ansi:red"),
            bold: c("default"),
            italic: c("default"),
            strikethrough: c("ansi:bright-black"),
            code_fg: c("ansi:yellow"),
            code_bg: c("default"),
            code_block_bg: stripe(super::detect::background(), super::caps::caps().depth),
            link: c("ansi:blue"),
            link_url: c("ansi:bright-black"),
            blockquote_bar: c("ansi:bright-black"),
            blockquote_text: c("default"),
            list_bullet: c("ansi:cyan"),
            list_number: c("ansi:cyan"),
            table_border: c("ansi:bright-black"),
            table_header: c("ansi:cyan"),
            hr: c("ansi:bright-black"),
            task_done: c("ansi:green"),
            task_pending: c("ansi:bright-black"),
            search_match: c("ansi:yellow"),
            search_current: c("ansi:red"),
            selection_bg: Some(c("ansi:blue")),
            selection_fg: Some(c("ansi:bright-white")),
            status_bar_bg: c("default"),
            status_bar_fg: c("default"),
            toc_active: c("ansi:blue"),
            toc_inactive: c("ansi:bright-black"),
            admonition_note: c("ansi:blue"),
            admonition_warning: c("ansi:yellow"),
            admonition_tip: c("ansi:green"),
            admonition_important: c("ansi:magenta"),
            admonition_caution: c("ansi:red"),
        },
    }
}

/// Alternate table rows and popups in the `terminal` theme: the reported
/// background moved 6% toward white (dark) or black (light). No palette slot
/// sits near the background in every scheme (light schemes disagree on
/// black and white).
///
/// At 256 colours that shade becomes the nearest step of the grey ramp: the
/// colour cube is too coarse for it, and turns a dark blue-green into teal.
/// At 16, or when only `COLORFGBG` named the background, it is the palette
/// slot most schemes keep near the background. With nothing known about the
/// background there is no stripe: a guess of "dark" would put dark text on
/// black in a light terminal.
fn stripe(bg: &super::detect::Background, depth: ColorLevel) -> String {
    use super::detect::BackgroundSource;
    let slot = if bg.dark { "ansi:black" } else { "ansi:white" };
    let (r, g, b) = match bg.source {
        BackgroundSource::Osc11 { rgb, .. } => rgb,
        BackgroundSource::Colorfgbg(_) => return slot.to_string(),
        BackgroundSource::Default => return "default".to_string(),
    };
    let target = if bg.dark { 255.0 } else { 0.0 };
    let mix = |v: u8| f32::from(v) + (target - f32::from(v)) * 0.06;
    let (r, g, b) = (mix(r), mix(g), mix(b));
    match depth {
        ColorLevel::TrueColor => {
            let hex = |v: f32| v.round() as u8;
            format!("#{:02x}{:02x}{:02x}", hex(r), hex(g), hex(b))
        }
        ColorLevel::Ansi256 => {
            let grey = super::caps::grey_ramp(0.2126 * r + 0.7152 * g + 0.0722 * b);
            format!("#{grey:02x}{grey:02x}{grey:02x}")
        }
        ColorLevel::Ansi16 | ColorLevel::None => slot.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::super::caps::rgb_to_256;
    use super::super::detect::{Background, BackgroundSource};
    use super::{stripe, ColorLevel};

    fn bg(dark: bool, source: BackgroundSource) -> Background {
        Background {
            dark,
            source,
            query: String::new(),
        }
    }

    fn osc(dark: bool, rgb: (u8, u8, u8)) -> Background {
        bg(
            dark,
            BackgroundSource::Osc11 {
                rgb,
                raw: String::new(),
            },
        )
    }

    #[test]
    fn stripe_follows_the_reported_background() {
        let at = |dark, rgb| stripe(&osc(dark, rgb), ColorLevel::TrueColor);
        assert_eq!(at(true, (0x2e, 0x34, 0x40)), "#3b404b");
        assert_eq!(at(false, (0xec, 0xef, 0xf4)), "#dee1e5");
    }

    /// Only a background something reported gets a stripe: "dark" is also
    /// the answer when nothing is known.
    #[test]
    fn stripe_without_a_reported_colour() {
        for depth in [
            ColorLevel::TrueColor,
            ColorLevel::Ansi256,
            ColorLevel::Ansi16,
        ] {
            let of = |dark, source| stripe(&bg(dark, source), depth);
            let env = |v: &str| BackgroundSource::Colorfgbg(v.into());
            assert_eq!(of(true, BackgroundSource::Default), "default");
            assert_eq!(of(false, env("0;15")), "ansi:white");
            assert_eq!(of(true, env("15;0")), "ansi:black");
        }
    }

    /// Below truecolor the stripe stays a neutral shade next to the
    /// background, never a hue from the colour cube or the border colour.
    #[test]
    fn stripe_stays_subtle_below_truecolor() {
        for (dark, rgb, index) in [
            (true, (0x00, 0x2b, 0x36), 236),  // Solarized Dark
            (true, (0x1e, 0x1e, 0x2e), 236),  // Catppuccin Mocha
            (true, (0x00, 0x00, 0x00), 233),  // black
            (false, (0xef, 0xf1, 0xf5), 254), // Catppuccin Latte
            (false, (0xff, 0xff, 0xff), 255), // white
        ] {
            let bg = osc(dark, rgb);
            let (r, g, b) = crate::theme::hex_to_rgb(&stripe(&bg, ColorLevel::Ansi256));
            assert_eq!(rgb_to_256(r, g, b), index, "{rgb:?}");
            let slot = if dark { "ansi:black" } else { "ansi:white" };
            assert_eq!(stripe(&bg, ColorLevel::Ansi16), slot);
        }
    }
}
