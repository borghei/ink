use crate::layout;
use crate::parser;
use crate::parser::frontmatter;
use crate::theme;
use crate::Args;
use anyhow::Result;
use comrak::{parse_document, Arena};

/// Render markdown to ANSI-styled plain text (no TUI, pipe-friendly).
///
/// Styled unless `NO_COLOR` is set; the CLI decides with
/// [`render_plain_with_color`] instead, which also honors `--color` and
/// whether stdout is a terminal.
pub fn render_plain(source: &str, args: &Args) -> Result<String> {
    render_plain_with_color(source, args, !theme::caps::caps().no_color)
}

/// Render markdown to plain text. With `color` false the output contains no
/// escape sequences at all — no SGR color or attributes, no OSC 8 links —
/// so it is safe for files, pipes, and `git` textconv.
pub fn render_plain_with_color(source: &str, args: &Args, color: bool) -> Result<String> {
    // Frontmatter is stripped, or with `--frontmatter` turned into a block
    // the layout draws as a metadata box.
    let content = parser::display_math::fence(&frontmatter::prepare(source, args.frontmatter));

    // The first definition of a footnote wins, as on GitHub.
    let content = parser::footnotes::keep_first(&content);
    // Pre-process wikilinks
    let content = crate::wikilink::process_wikilinks(&content);

    let arena = Arena::new();
    let options = parser::options_for(&content);
    let root = parse_document(&arena, &content, &options);
    let t = theme::resolve_theme(&args.theme);
    // `width` is the total output width; reserve the left margin from it so the
    // rendered lines (margin + content) never exceed the requested width.
    let margin: usize = 2;
    let width = args.width.columns().unwrap_or(80);
    let content_width = width.saturating_sub(margin as u16).max(8);
    // Without colour there is nothing to highlight code with.
    let styled_lines = layout::layout_document_opts(
        root,
        None,
        &t,
        content_width,
        args.spacing,
        margin,
        None,
        args.images,
        None, // plain output never uses graphics protocols
        None,
        color,
    )
    .lines;

    let depth = theme::caps::caps().depth;
    let mut output = String::new();
    for line in &styled_lines {
        if !color {
            for span in &line.spans {
                output.push_str(&span.text);
            }
            output.push('\n');
            continue;
        }
        for span in &line.spans {
            let mut codes = Vec::new();
            if span.style.bold {
                codes.push("1");
            }
            if span.style.italic {
                codes.push("3");
            }
            if span.style.underline {
                codes.push("4");
            }
            if span.style.strikethrough {
                codes.push("9");
            }
            if span.style.dim {
                codes.push("2");
            }
            if span.style.fg.is_some() || span.style.bg.is_some() {
                if let Some(ref fg) = span.style.fg {
                    output.push_str(&theme::sgr_color(fg, true, depth));
                }
                if let Some(ref bg) = span.style.bg {
                    output.push_str(&theme::sgr_color(bg, false, depth));
                }
            }
            if !codes.is_empty() {
                output.push_str(&format!("\x1b[{}m", codes.join(";")));
            }

            // OSC 8 hyperlink. Layout already sanitizes URLs; re-check here
            // so this sink stays safe even if a future code path skips it.
            let link_url = span
                .style
                .link_url
                .as_deref()
                .and_then(crate::sanitize::sanitize_url);
            if let Some(ref url) = link_url {
                output.push_str(&format!("\x1b]8;;{url}\x1b\\"));
            }

            output.push_str(&span.text);

            if link_url.is_some() {
                output.push_str("\x1b]8;;\x1b\\");
            }

            let emitted_color = span.style.fg.is_some() || span.style.bg.is_some();
            if emitted_color
                || span.style.bold
                || span.style.italic
                || span.style.underline
                || span.style.strikethrough
                || span.style.dim
            {
                output.push_str("\x1b[0m");
            }
        }
        output.push('\n');
    }

    Ok(output)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Code in several languages, lines long enough to wrap (one with wide
    /// characters), tabs, blank lines, `\r\n`, and code inside a list, a quote
    /// and a footnote.
    const CODE_HEAVY: &str = "# Code\n\n\
```rust\nfn main() {\n\tlet v: Vec<u32> = (0..10).map(|x| x * 2).collect(); // a comment long enough to wrap the box at forty columns\n\n    println!(\"{v:?} ✓ 日本語のテキストはここで折り返します日本語のテキスト\");\n}\n```\n\n\
```python\r\ndef f(x):\r\n    \"\"\"doc\"\"\"\r\n    return [y**2 for y in range(x) if y % 2 == 0]\r\n```\n\n\
- item\n\n  ```sh\n  echo \"$HOME\" | tr a-z A-Z  # and a long trailing comment that wraps\n  ```\n\n\
> ```json\n> {\"key\": [1, 2, 3], \"other\": {\"nested\": true}}\n> ```\n\n\
```\nno language at all\n```\n\n\
```nosuchlang\nunknown language\n```\n\n\
Text with a note.[^n]\n\n[^n]: ```c\n    int main(void) { return 0; }\n    ```\n";

    /// Colourless output skips highlighting; its text must be exactly what
    /// the highlighted layout shows, colours removed.
    #[test]
    fn colourless_output_matches_highlighted_text() {
        let args = Args {
            width: crate::Width::Columns(40),
            images: crate::image::ImageMode::Off,
            ..Default::default()
        };
        let out = render_plain_with_color(CODE_HEAVY, &args, false).unwrap();

        let content = frontmatter::prepare(CODE_HEAVY, false);
        let content = crate::wikilink::process_wikilinks(&content);
        let arena = Arena::new();
        let root = parse_document(&arena, &content, &parser::options_for(&content));
        let highlighted = layout::layout_document(
            root,
            &theme::resolve_theme(&args.theme),
            38,
            args.spacing,
            2,
            None,
            args.images,
            None,
        );
        let mut expected = String::new();
        for line in &highlighted.lines {
            for span in &line.spans {
                expected.push_str(&span.text);
            }
            expected.push('\n');
        }
        // The highlighted layout really did split code into tokens.
        let rust_line = highlighted
            .lines
            .iter()
            .find(|l| {
                l.spans
                    .iter()
                    .map(|s| s.text.as_str())
                    .collect::<String>()
                    .contains("fn main")
            })
            .unwrap();
        assert!(rust_line.spans.len() > 4, "{rust_line:?}");
        assert_eq!(out, expected);
    }
}
