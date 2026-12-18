pub mod plain;

use crate::layout::StyledLine;
use crate::search::SearchState;
use crate::selection::Selection;
use crate::theme;
use ratatui::prelude::*;
use ratatui::widgets::{Block, Borders, Clear, Paragraph};

/// Border symbols for popups: rounded box-drawing, or `+ - |` in ASCII mode.
fn popup_border() -> ratatui::symbols::border::Set<'static> {
    if crate::glyphs::current().ascii {
        ASCII_BORDER
    } else {
        ratatui::symbols::border::ROUNDED
    }
}

/// Border symbols for plain rules (the TOC divider).
fn plain_border() -> ratatui::symbols::border::Set<'static> {
    if crate::glyphs::current().ascii {
        ASCII_BORDER
    } else {
        ratatui::symbols::border::PLAIN
    }
}

const ASCII_BORDER: ratatui::symbols::border::Set<'static> = ratatui::symbols::border::Set {
    top_left: "+",
    top_right: "+",
    bottom_left: "+",
    bottom_right: "+",
    vertical_left: "|",
    vertical_right: "|",
    horizontal_top: "-",
    horizontal_bottom: "-",
};

/// Convert our StyledLine list into ratatui Lines for display.
pub fn styled_lines_to_ratatui(lines: &[StyledLine], theme_name: &str) -> Vec<Line<'static>> {
    styled_lines_to_ratatui_in(lines, &theme::resolve_theme(theme_name))
}

/// [`styled_lines_to_ratatui`] with the theme already resolved.
pub fn styled_lines_to_ratatui_in(lines: &[StyledLine], t: &theme::Theme) -> Vec<Line<'static>> {
    lines
        .iter()
        .map(|line| {
            let spans: Vec<Span<'static>> =
                line.spans.iter().map(|s| span_to_ratatui(s, t)).collect();
            Line::from(spans)
        })
        .collect()
}

fn span_to_ratatui(span: &crate::layout::StyledSpan, t: &theme::Theme) -> Span<'static> {
    let mut style = Style::default();

    // Always set fg from span or theme default
    style = style.fg(match span.style.fg {
        Some(fg) => theme::spec_to_color(fg),
        None => theme::hex_to_color(&t.colors.fg),
    });

    // Always set bg from span or theme default
    if let Some(bg) = span.style.bg {
        style = style.bg(theme::spec_to_color(bg));
    } else if let Some(ref theme_bg) = t.colors.bg {
        style = style.bg(theme::hex_to_color(theme_bg));
    }

    if span.style.bold {
        style = style.add_modifier(Modifier::BOLD);
    }
    if span.style.italic {
        style = style.add_modifier(Modifier::ITALIC);
    }
    if span.style.underline {
        style = style.add_modifier(Modifier::UNDERLINED);
    }
    if span.style.strikethrough {
        style = style.add_modifier(Modifier::CROSSED_OUT);
    }
    // No DIM — broken on light themes, inconsistent across terminals
    Span::styled(span.text.clone(), style)
}

/// Top bar: progress bar only (thin colored line)
#[allow(clippy::too_many_arguments)]
pub fn render_top_bar(
    frame: &mut Frame,
    area: Rect,
    _filename: &str,
    scroll_offset: usize,
    total_lines: usize,
    viewport_height: usize,
    t: &theme::Theme,
    _tab_info: Option<(usize, usize)>,
) {
    let accent = theme::hex_to_color(&t.colors.heading2);
    let bg = theme::hex_to_color(&t.colors.status_bar_bg);
    let line = progress_line(
        area.width as usize,
        scroll_offset,
        total_lines,
        viewport_height,
        accent,
        bg,
        crate::glyphs::current(),
    );
    frame.render_widget(Paragraph::new(vec![line]), area);
}

/// The top bar's progress line, `width` columns wide. The remainder is drawn
/// in the bar's own background colour, which hides it; when the fill colour
/// cannot be told apart from that (no colour at all, or a 16-colour palette
/// that maps both to one entry) and the glyphs are the same too, the
/// remainder is blank instead — otherwise the bar would read 100% always.
fn progress_line(
    width: usize,
    scroll_offset: usize,
    total_lines: usize,
    viewport_height: usize,
    accent: Color,
    bg: Color,
    glyphs: &crate::glyphs::Glyphs,
) -> Line<'static> {
    if total_lines == 0 || total_lines <= viewport_height {
        return Line::from(Span::styled(
            glyphs.progress.repeat(width),
            Style::default().fg(accent).bg(bg),
        ));
    }

    let progress = (scroll_offset as f64 / (total_lines - viewport_height) as f64).min(1.0);
    let filled = ((progress * width as f64) as usize).max(1);
    let empty = width.saturating_sub(filled);
    // A `default` bar background (Reset) cannot hide the remainder either:
    // drawn in Reset it shows in the terminal's foreground.
    let rest = if (accent == bg || bg == Color::Reset) && glyphs.progress == glyphs.progress_rest {
        " "
    } else {
        glyphs.progress_rest
    };

    Line::from(vec![
        Span::styled(
            glyphs.progress.repeat(filled),
            Style::default().fg(accent).bg(bg),
        ),
        Span::styled(rest.repeat(empty), Style::default().fg(bg).bg(bg)),
    ])
}

/// Bottom bar: keybindings (left) + filename + stats (right)
#[allow(clippy::too_many_arguments)]
pub fn render_bottom_bar(
    frame: &mut Frame,
    area: Rect,
    t: &theme::Theme,
    filename: &str,
    word_count: usize,
    reading_time: usize,
    multi_tab: bool,
    tab_info: Option<(usize, usize)>,
    file_missing: bool,
) {
    let bg = theme::hex_to_color(&t.colors.status_bar_bg);
    let fg = theme::hex_to_color(&t.colors.status_bar_fg);
    let dim_fg = theme::hex_to_color(&t.colors.link_url);

    let mut keys: Vec<(&str, &str)> = vec![
        (crate::glyphs::current().scroll_keys, "scroll"),
        ("/", "search"),
        ("f", "links"),
        ("t", "toc"),
        ("?", "help"),
    ];
    if multi_tab {
        keys.push(("Tab", "next"));
    }
    keys.push(("q", "quit"));

    let mut spans: Vec<Span<'static>> = Vec::new();
    for (i, (key, desc)) in keys.iter().enumerate() {
        spans.push(Span::styled(
            format!(" {key} "),
            Style::default().fg(fg).bg(bg).add_modifier(Modifier::BOLD),
        ));
        spans.push(Span::styled(
            desc.to_string(),
            Style::default().fg(dim_fg).bg(bg),
        ));
        if i < keys.len() - 1 {
            spans.push(Span::styled(
                format!(" {} ", crate::glyphs::current().dot),
                Style::default().fg(dim_fg).bg(bg),
            ));
        }
    }

    // Right side: filename + stats
    let short_name = std::path::Path::new(filename)
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or(filename);

    let tab_part = if let Some((current, total)) = tab_info {
        format!(" [{}/{}]", current + 1, total)
    } else {
        String::new()
    };

    let right_name = format!("{short_name}{tab_part}");
    let right_stats = format!(
        "  {word_count} words {} ~{reading_time} min  ",
        crate::glyphs::current().dot
    );
    let missing_label = if file_missing { " [file missing] " } else { "" };
    let right_total_len = unicode_width::UnicodeWidthStr::width(right_name.as_str())
        + unicode_width::UnicodeWidthStr::width(right_stats.as_str())
        + unicode_width::UnicodeWidthStr::width(missing_label);

    let left_len: usize = spans
        .iter()
        .map(|s| unicode_width::UnicodeWidthStr::width(s.content.as_ref()))
        .sum();
    let total_width = area.width as usize;
    let padding_len = total_width.saturating_sub(left_len + right_total_len);
    let bar_style = Style::default().fg(fg).bg(bg);

    spans.push(Span::styled(" ".repeat(padding_len), bar_style));
    if file_missing {
        let warn_fg = theme::hex_to_color(&t.colors.heading2);
        spans.push(Span::styled(
            missing_label,
            Style::default()
                .fg(warn_fg)
                .bg(bg)
                .add_modifier(Modifier::BOLD),
        ));
    }
    spans.push(Span::styled(
        right_name,
        bar_style.add_modifier(Modifier::BOLD),
    ));
    spans.push(Span::styled(
        right_stats,
        Style::default().fg(dim_fg).bg(bg),
    ));

    frame.render_widget(Paragraph::new(vec![Line::from(spans)]), area);
}

/// Render document with search match highlighting (inline text only, not full lines).
///
/// Only the lines currently on screen are materialized: layout produces one
/// display line per `Line` (the document `Paragraph` never wraps), so the
/// slice `[scroll_offset .. scroll_offset + height]` is exactly the viewport.
/// This bounds per-frame work to the viewport instead of the whole document.
#[allow(clippy::too_many_arguments)]
pub fn render_document_with_search(
    frame: &mut Frame,
    area: Rect,
    lines: &[Line<'static>],
    scroll_offset: usize,
    _total_lines: usize,
    search: &SearchState,
    selection: Option<&Selection>,
    plain: &[String],
    t: &theme::Theme,
) {
    let offset = scroll_offset.min(lines.len());
    let end = (offset + area.height as usize).min(lines.len());
    let visible = lines[offset..end].to_vec();
    render_visible(frame, area, visible, offset, search, selection, plain, t);
}

/// [`render_document_with_search`] for the laid-out document itself: only
/// the lines on screen are converted for drawing, so a reader keeps one copy
/// of the document rather than two.
#[allow(clippy::too_many_arguments)]
pub fn render_styled_document_with_search(
    frame: &mut Frame,
    area: Rect,
    lines: &[StyledLine],
    scroll_offset: usize,
    search: &SearchState,
    selection: Option<&Selection>,
    plain: &[String],
    t: &theme::Theme,
) {
    let offset = scroll_offset.min(lines.len());
    let end = (offset + area.height as usize).min(lines.len());
    let visible = styled_lines_to_ratatui_in(&lines[offset..end], t);
    render_visible(frame, area, visible, offset, search, selection, plain, t);
}

/// Draw the viewport's lines (`visible`, the first of them document line
/// `offset`) with search matches and the selection painted over them.
#[allow(clippy::too_many_arguments)]
fn render_visible(
    frame: &mut Frame,
    area: Rect,
    visible: Vec<Line<'static>>,
    offset: usize,
    search: &SearchState,
    selection: Option<&Selection>,
    plain: &[String],
    t: &theme::Theme,
) {
    let searching = !search.query.is_empty() && !search.matches.is_empty();
    let rendered: Vec<Line<'static>> = if searching {
        let match_color = theme::hex_to_color(&t.colors.search_match);
        let current_color = theme::hex_to_color(&t.colors.search_current);
        visible
            .into_iter()
            .enumerate()
            .map(|(i, line)| {
                let abs = offset + i;
                let is_current = search.is_current_match_line(abs);
                let is_match = search.is_match_line(abs);
                if !is_match && !is_current {
                    return line;
                }
                let hi_color = if is_current {
                    current_color
                } else {
                    match_color
                };
                highlight_query_in_line(&line, &search.query, hi_color, is_current)
            })
            .collect()
    } else {
        visible
    };

    // Selection paints last: it is the thing the user is actively pointing at,
    // so it wins over a search highlight underneath it.
    let rendered = match selection {
        Some(sel) => rendered
            .into_iter()
            .enumerate()
            .map(|(i, line)| {
                let abs = offset + i;
                let width = plain.get(abs).map(|p| crate::selection::line_width(p));
                match (width, sel.highlight_span(abs, width.unwrap_or(0))) {
                    (Some(_), Some((from, to))) => {
                        let style = if theme::colorless() {
                            // No colours to paint with: reverse video.
                            Style::default().add_modifier(Modifier::REVERSED)
                        } else {
                            let (bg, fg) = t.colors.selection();
                            Style::default()
                                .bg(theme::hex_to_color(&bg))
                                .fg(theme::hex_to_color(&fg))
                        };
                        restyle_columns(&line, from, to, style)
                    }
                    _ => line,
                }
            })
            .collect(),
        None => rendered,
    };

    // The slice already starts at the viewport top, so no Paragraph scroll.
    frame.render_widget(Paragraph::new(rendered), area);
}

/// Re-style the part of `line` covering display columns `[from, to)`.
///
/// Works in terminal cells rather than bytes, so a wide glyph is restyled whole
/// or not at all — a selection edge can never split one in half.
fn restyle_columns(line: &Line<'static>, from: usize, to: usize, style: Style) -> Line<'static> {
    use unicode_segmentation::UnicodeSegmentation;
    use unicode_width::UnicodeWidthStr;

    let mut out: Vec<Span<'static>> = Vec::with_capacity(line.spans.len() + 2);
    let mut col = 0usize;
    for span in &line.spans {
        let text = span.content.to_string();
        // Fast path: the span lies entirely inside or entirely outside.
        let span_w = text.width();
        if col >= to || col + span_w <= from {
            out.push(Span::styled(text, span.style));
            col += span_w;
            continue;
        }

        let mut pending = String::new();
        let mut pending_selected = false;
        for g in text.graphemes(true) {
            let w = g.width().max(1);
            let selected = col + w > from && col < to;
            if !pending.is_empty() && selected != pending_selected {
                let st = if pending_selected {
                    span.style.patch(style)
                } else {
                    span.style
                };
                out.push(Span::styled(std::mem::take(&mut pending), st));
            }
            pending_selected = selected;
            pending.push_str(g);
            col += w;
        }
        if !pending.is_empty() {
            let st = if pending_selected {
                span.style.patch(style)
            } else {
                span.style
            };
            out.push(Span::styled(pending, st));
        }
    }

    // A selection that runs past the end of the text (the newline a multi-line
    // selection swallows) shows as one trailing cell, so the user can see the
    // line break is included.
    if to > col {
        let pad = (to - col).min(1);
        out.push(Span::styled(" ".repeat(pad), style));
    }
    Line::from(out)
}

/// A count as a terminal dimension: `as u16` would wrap a note or line
/// longer than 65,535 into a tiny popup.
fn saturating_u16(n: usize) -> u16 {
    u16::try_from(n).unwrap_or(u16::MAX)
}

/// Lowercase `s`, and map every byte of the result back to the byte offset in
/// `s` it came from.
///
/// Case folding is not length-preserving — `İ` (U+0130) is two bytes but
/// lowercases to three — so an offset found in the lowered copy cannot be used
/// to slice the original. `offsets[i]` is the byte offset in `s` of the
/// character that produced byte `i` of the lowered string, plus one trailing
/// entry equal to `s.len()` so a match's end offset always resolves.
fn lowercase_with_offsets(s: &str) -> (String, Vec<usize>) {
    let mut lowered = String::with_capacity(s.len());
    let mut offsets = Vec::with_capacity(s.len() + 1);
    for (idx, ch) in s.char_indices() {
        for lc in ch.to_lowercase() {
            lowered.push(lc);
        }
        // Every byte this character expanded into maps back to its offset.
        offsets.resize(lowered.len(), idx);
    }
    offsets.push(s.len());
    (lowered, offsets)
}

/// Split spans in a line to highlight only the matched query text.
/// Uses underline + color (not background) so text stays readable.
fn highlight_query_in_line(
    line: &Line<'static>,
    query: &str,
    hi_color: Color,
    is_current: bool,
) -> Line<'static> {
    // Char by char, as the search itself and the lowered text are: the
    // string form turns a final `Σ` into `ς`, so `ΟΔΟΣ` found its line but
    // highlighted nothing there.
    let query_lower: String = query.chars().flat_map(char::to_lowercase).collect();
    // An empty query matches at every position — it would never advance.
    if query_lower.is_empty() {
        return line.clone();
    }
    let mut result_spans: Vec<Span<'static>> = Vec::new();

    for span in &line.spans {
        let text = span.content.to_string();
        let (text_lower, offsets) = lowercase_with_offsets(&text);
        let original_style = span.style;

        // `lpos` walks the lowercased copy (where matches are found); `opos`
        // is the corresponding position in `text` (where slices are taken).
        // Every slice of `text` goes through `offsets`, never through a
        // lowercase index, so a multi-byte case mapping can't split a char.
        let mut lpos = 0;
        let mut opos = 0;
        loop {
            match text_lower[lpos..].find(&query_lower) {
                Some(found) => {
                    let lstart = lpos + found;
                    let lend = lstart + query_lower.len();
                    let ostart = offsets[lstart];
                    let oend = offsets[lend];

                    // Text before match
                    if ostart > opos {
                        result_spans
                            .push(Span::styled(text[opos..ostart].to_string(), original_style));
                    }

                    // The matched text — color + underline + bold, keep original bg
                    let mut hi_style = original_style
                        .fg(hi_color)
                        .add_modifier(Modifier::UNDERLINED)
                        .add_modifier(Modifier::BOLD);
                    if is_current {
                        hi_style = hi_style.add_modifier(Modifier::REVERSED);
                    }
                    // A match landing inside one source character's expansion
                    // (searching "i" against "İ") covers no original bytes.
                    if oend > ostart {
                        result_spans.push(Span::styled(text[ostart..oend].to_string(), hi_style));
                    }

                    lpos = lend;
                    opos = oend;
                }
                None => {
                    // Remaining text after last match
                    if opos < text.len() {
                        result_spans.push(Span::styled(text[opos..].to_string(), original_style));
                    }
                    break;
                }
            }
        }
    }

    Line::from(result_spans)
}

/// Render the search input bar.
pub fn render_search_bar(frame: &mut Frame, area: Rect, search: &SearchState, t: &theme::Theme) {
    let bg = theme::hex_to_color(&t.colors.status_bar_bg);
    let fg = theme::hex_to_color(&t.colors.status_bar_fg);
    let accent = theme::hex_to_color(&t.colors.heading2);
    let dim_fg = theme::hex_to_color(&t.colors.link_url);

    let match_info = if search.query.is_empty() {
        String::new()
    } else if search.matches.is_empty() {
        " (no matches)".to_string()
    } else {
        format!(" [{}/{}]", search.current_match + 1, search.match_count())
    };

    let line = Line::from(vec![
        Span::styled(
            "  / ",
            Style::default()
                .fg(accent)
                .bg(bg)
                .add_modifier(Modifier::BOLD),
        ),
        Span::styled(search.query.clone(), Style::default().fg(fg).bg(bg)),
        Span::styled(
            crate::glyphs::current().block,
            Style::default().fg(accent).bg(bg),
        ),
        Span::styled(match_info, Style::default().fg(dim_fg).bg(bg)),
        Span::styled(" ".repeat(area.width as usize), Style::default().bg(bg)),
    ]);

    frame.render_widget(Paragraph::new(vec![line]), area);
}

/// The part of the TOC sidebar that lists headings: under the title row,
/// left of the divider. Mouse rows are measured from its top.
pub fn toc_list_area(area: Rect) -> Rect {
    toc_block(Style::default(), Style::default(), String::new(), None).inner(area)
}

fn toc_block(
    border: Style,
    title_style: Style,
    title: String,
    bg: Option<Color>,
) -> Block<'static> {
    let mut block = Block::default()
        .borders(Borders::RIGHT)
        .border_set(plain_border())
        .border_style(border)
        .title(title)
        .title_style(title_style);
    if let Some(bg) = bg {
        block = block.style(Style::default().bg(bg));
    }
    block
}

/// Render the table of contents sidebar.
///
/// Unfocused, it marks the heading the document is scrolled to. Focused
/// (`o`), the cursor row is drawn in reverse video across the full width,
/// every heading with subheadings shows a fold marker, and the title is
/// inverted too — so the state reads without colour and in ASCII mode.
pub fn render_toc(frame: &mut Frame, area: Rect, toc: &crate::toc::TocState, t: &theme::Theme) {
    use crate::toc::Fold;
    let g = crate::glyphs::current();
    let active_color = theme::hex_to_color(&t.colors.toc_active);
    let inactive_color = theme::hex_to_color(&t.colors.toc_inactive);
    let border_color = theme::hex_to_color(&t.colors.table_border);
    let toc_bg = t.colors.bg.as_ref().map(|bg| theme::hex_to_color(bg));
    let focused = toc.nav.focused;

    let list = toc_list_area(area);
    let rows = toc.rows();
    let highlight = toc.anchor_row();
    let lines: Vec<Line<'static>> = rows
        .iter()
        .enumerate()
        .skip(toc.nav.top)
        .take(list.height as usize)
        .map(|(row, &i)| {
            let entry = &toc.headings[i];
            let indent = "  ".repeat((entry.level as usize).saturating_sub(1));
            let current = Some(row) == highlight;
            let fold = toc.fold(i);
            let text = if focused {
                let marker = match (fold, g.ascii) {
                    (Fold::Leaf, _) => "  ",
                    (Fold::Open, false) => "▾ ",
                    (Fold::Closed, false) => "▸ ",
                    (Fold::Open, true) => "- ",
                    (Fold::Closed, true) => "+ ",
                };
                format!("{indent}{marker}{}", entry.text)
            } else {
                let marker = if current {
                    format!("{} ", g.pointer)
                } else {
                    "  ".to_string()
                };
                // Unfocused, only a folded subtree is marked: the sidebar
                // otherwise looks exactly as it always has.
                let more = if fold == Fold::Closed {
                    format!(" {}", g.ellipsis)
                } else {
                    String::new()
                };
                format!("{indent}{marker}{}{more}", entry.text)
            };
            let color = if current {
                active_color
            } else {
                inactive_color
            };
            let mut style = Style::default().fg(color);
            if let Some(bg) = toc_bg {
                style = style.bg(bg);
            }
            if current {
                style = style.add_modifier(Modifier::BOLD);
            }
            if current && focused {
                // A full-width bar, so the cursor is unmistakable.
                let width = unicode_width::UnicodeWidthStr::width(text.as_str());
                let pad = (list.width as usize).saturating_sub(width);
                let text = format!("{text}{}", " ".repeat(pad));
                return Line::from(Span::styled(text, style.add_modifier(Modifier::REVERSED)));
            }
            Line::from(Span::styled(text, style))
        })
        .collect();
    let lines = if lines.is_empty() && toc.nav.filter.is_some() {
        vec![Line::from(Span::styled(
            "  no matching headings",
            Style::default().fg(inactive_color),
        ))]
    } else {
        lines
    };

    let mut title_style = Style::default()
        .fg(active_color)
        .add_modifier(Modifier::BOLD);
    let mut border_style = Style::default().fg(border_color);
    let title = match &toc.nav.filter {
        Some(q) => format!(" /{q}{} ", g.block),
        None => " Contents ".to_string(),
    };
    if focused {
        title_style = title_style.add_modifier(Modifier::REVERSED);
        border_style = Style::default().fg(active_color);
    }
    let block = toc_block(border_style, title_style, title, toc_bg);
    frame.render_widget(Paragraph::new(lines).block(block), area);
}

/// The key reminder that replaces the bottom bar while the table of contents
/// has focus.
pub fn render_toc_bar(frame: &mut Frame, area: Rect, filtering: bool, t: &theme::Theme) {
    let bg = theme::hex_to_color(&t.colors.status_bar_bg);
    let fg = theme::hex_to_color(&t.colors.status_bar_fg);
    let dim_fg = theme::hex_to_color(&t.colors.link_url);
    let dot = crate::glyphs::current().dot;
    let keys: &[(&str, &str)] = if filtering {
        &[
            ("type", "to filter"),
            ("up/down", "move"),
            ("Enter", "jump"),
            ("Esc", "clear"),
        ]
    } else {
        &[
            ("j/k", "move"),
            ("Enter", "jump"),
            ("h/l", "fold"),
            ("/", "filter"),
            ("Esc", "back"),
        ]
    };
    let mut spans: Vec<Span<'static>> = Vec::new();
    for (i, (key, desc)) in keys.iter().enumerate() {
        if i > 0 {
            spans.push(Span::styled(
                format!(" {dot} "),
                Style::default().fg(dim_fg).bg(bg),
            ));
        }
        spans.push(Span::styled(
            format!(" {key} "),
            Style::default().fg(fg).bg(bg).add_modifier(Modifier::BOLD),
        ));
        spans.push(Span::styled(
            desc.to_string(),
            Style::default().fg(dim_fg).bg(bg),
        ));
    }
    frame.render_widget(
        Paragraph::new(vec![Line::from(spans)]).style(Style::default().bg(bg)),
        area,
    );
}

/// Render the help overlay: a centered popup of keybindings.
pub fn render_help(frame: &mut Frame, area: Rect, t: &theme::Theme) {
    let entries = crate::input::keymap_summary();
    let title_color = theme::hex_to_color(&t.colors.heading1);
    let key_color = theme::hex_to_color(&t.colors.heading2);
    let desc_color = theme::hex_to_color(&t.colors.status_bar_fg);
    let bg = theme::hex_to_color(&t.colors.code_block_bg);
    let border_color = theme::hex_to_color(&t.colors.table_border);

    let label_w = entries.iter().map(|(l, _)| l.len()).max().unwrap_or(10);
    let lines: Vec<Line<'static>> = entries
        .iter()
        .map(|(label, keys)| {
            Line::from(vec![
                Span::styled(
                    format!("  {label:label_w$}  "),
                    Style::default().fg(desc_color).bg(bg),
                ),
                Span::styled(keys.join(", "), Style::default().fg(key_color).bg(bg)),
            ])
        })
        .collect();

    let popup_width = 48u16.min(area.width.saturating_sub(2));
    let popup_height = saturating_u16(lines.len())
        .saturating_add(4)
        .min(area.height.saturating_sub(2));
    let x = area.x + (area.width.saturating_sub(popup_width)) / 2;
    let y = area.y + (area.height.saturating_sub(popup_height)) / 2;
    let popup_area = Rect::new(x, y, popup_width, popup_height);
    frame.render_widget(Clear, popup_area);

    let block = Block::default()
        .borders(Borders::ALL)
        .border_style(Style::default().fg(border_color))
        .border_set(popup_border())
        .title(format!(
            " Keys {} press any key to close ",
            crate::glyphs::current().dash
        ))
        .title_style(
            Style::default()
                .fg(title_color)
                .add_modifier(Modifier::BOLD),
        )
        .style(Style::default().bg(bg));
    frame.render_widget(Paragraph::new(lines).block(block), popup_area);
}

/// Paint code-block hint labels directly onto the blocks' top borders.
///
/// Unlike the link overlay, these are not listed in a popup: a code block *is*
/// its own label site, and putting `[a]` on the border keeps the block itself
/// visible while you choose.
pub fn render_code_hints(
    frame: &mut Frame,
    area: Rect,
    hints: &[(char, u16, u16)],
    t: &theme::Theme,
) {
    let bg = theme::hex_to_color(&t.colors.search_current);
    let fg = t
        .colors
        .bg
        .as_ref()
        .map(|b| theme::hex_to_color(b))
        .unwrap_or_else(|| theme::hex_to_color(&t.colors.fg));
    let mut style = Style::default().fg(fg).bg(bg).add_modifier(Modifier::BOLD);
    if theme::colorless() {
        style = style.add_modifier(Modifier::REVERSED);
    }

    for (label, row, col) in hints {
        if *row >= area.height {
            continue;
        }
        let text = format!("[{label}]");
        let x = (area.x + col).min(area.x + area.width.saturating_sub(text.len() as u16));
        frame.buffer_mut().set_string(x, area.y + row, &text, style);
    }
}

/// Render a transient message (a copy result) in place of the bottom bar.
pub fn render_flash_bar(frame: &mut Frame, area: Rect, message: &str, t: &theme::Theme) {
    let bg = theme::hex_to_color(&t.colors.status_bar_bg);
    let accent = theme::hex_to_color(&t.colors.heading2);
    let line = Line::from(vec![
        Span::styled(
            format!(" {} ", crate::glyphs::current().check),
            Style::default()
                .fg(accent)
                .bg(bg)
                .add_modifier(Modifier::BOLD),
        ),
        Span::styled(message.to_string(), Style::default().fg(accent).bg(bg)),
    ]);
    frame.render_widget(
        Paragraph::new(vec![line]).style(Style::default().bg(bg)),
        area,
    );
}

/// Render the "what's new" notice in the status bar: the text, then the
/// release notes' URL underlined in the link colour.
pub fn render_notice_bar(
    frame: &mut Frame,
    area: Rect,
    notice: &crate::whats_new::Notice,
    t: &theme::Theme,
) {
    let bg = theme::hex_to_color(&t.colors.status_bar_bg);
    let accent = theme::hex_to_color(&t.colors.heading2);
    let link = theme::hex_to_color(&t.colors.link_url);
    let (text, url) = notice.fit(
        area.width.saturating_sub(2) as usize,
        crate::glyphs::current().ascii,
    );
    let line = Line::from(vec![
        Span::styled(format!(" {text}"), Style::default().fg(accent).bg(bg)),
        Span::styled(
            url.to_string(),
            Style::default()
                .fg(link)
                .bg(bg)
                .add_modifier(Modifier::UNDERLINED),
        ),
    ]);
    frame.render_widget(
        Paragraph::new(vec![line]).style(Style::default().bg(bg)),
        area,
    );
}

/// Render the link-hint overlay: a centered popup listing labeled links.
pub fn render_link_hints(
    frame: &mut Frame,
    area: Rect,
    hints: &[(char, String, String)],
    title: &str,
    t: &theme::Theme,
) {
    use unicode_width::UnicodeWidthStr;

    let title_color = theme::hex_to_color(&t.colors.heading1);
    let label_color = theme::hex_to_color(&t.colors.heading2);
    let caption_color = theme::hex_to_color(&t.colors.link);
    let url_color = theme::hex_to_color(&t.colors.link_url);
    let bg = theme::hex_to_color(&t.colors.code_block_bg);
    let border_color = theme::hex_to_color(&t.colors.table_border);

    // A row is `  a  ` (5 cols), the caption, two spaces, then the URL. Grow
    // the popup to fit the longest row, between 60 and 100 columns.
    let longest = hints
        .iter()
        .map(|(_, caption, url)| {
            let text = if caption.is_empty() {
                url.width()
            } else {
                caption.width() + 2 + url.width()
            };
            5 + text
        })
        .max()
        .unwrap_or(0);
    let wanted = (longest + 6).clamp(60, 100) as u16;
    let popup_width = wanted.min(area.width.saturating_sub(2));
    let budget = popup_width.saturating_sub(8) as usize;
    let lines: Vec<Line<'static>> = hints
        .iter()
        .map(|(label, caption, url)| {
            let (caption, url) = fit_hint_row(caption, url, budget);
            let mut spans = vec![Span::styled(
                format!("  {label}  "),
                Style::default()
                    .fg(label_color)
                    .bg(bg)
                    .add_modifier(Modifier::BOLD),
            )];
            if !caption.is_empty() {
                spans.push(Span::styled(
                    caption,
                    Style::default().fg(caption_color).bg(bg),
                ));
                spans.push(Span::styled("  ", Style::default().bg(bg)));
            }
            spans.push(Span::styled(url, Style::default().fg(url_color).bg(bg)));
            Line::from(spans)
        })
        .collect();

    let popup_height = saturating_u16(lines.len())
        .saturating_add(4)
        .min(area.height.saturating_sub(2));
    let x = area.x + (area.width.saturating_sub(popup_width)) / 2;
    let y = area.y + (area.height.saturating_sub(popup_height)) / 2;
    let popup_area = Rect::new(x, y, popup_width, popup_height);
    frame.render_widget(Clear, popup_area);

    let block = Block::default()
        .borders(Borders::ALL)
        .border_style(Style::default().fg(border_color))
        .border_set(popup_border())
        .title(format!(" {title} "))
        .title_style(
            Style::default()
                .fg(title_color)
                .add_modifier(Modifier::BOLD),
        )
        .style(Style::default().bg(bg));
    frame.render_widget(Paragraph::new(lines).block(block), popup_area);
}

/// Where the footnote popup goes in `area` (the document pane): along the
/// bottom, as wide as the note (`width` columns) plus its border and a space
/// each side, at most the pane; as tall as its `lines` plus the border, at
/// most two fifths of the pane but never under five rows.
pub fn footnote_rect(area: Rect, width: usize, lines: usize) -> Rect {
    let w = saturating_u16((width + 4).max(30)).min(area.width);
    let most = (area.height * 2 / 5).max(5);
    let h = saturating_u16(lines + 2).min(most).min(area.height);
    let x = area.x + (area.width - w) / 2;
    let y = area.y + area.height - h;
    Rect::new(x, y, w, h)
}

/// A footnote's text in a box along the bottom of the document pane,
/// scrolled `scroll` rows; the title says how far, when it doesn't all fit.
pub fn render_footnote(
    frame: &mut Frame,
    area: Rect,
    title: &str,
    lines: &[Line<'static>],
    width: usize,
    scroll: usize,
    t: &theme::Theme,
) {
    let rect = footnote_rect(area, width, lines.len());
    let rows = rect.height.saturating_sub(2) as usize;
    // A resize can leave the scroll past the end until the next key.
    let scroll = scroll.min(lines.len().saturating_sub(rows));
    let title = if lines.len() > rows {
        let last = (scroll + rows).min(lines.len());
        format!(" {title}  {}-{last} of {} ", scroll + 1, lines.len())
    } else {
        format!(" {title} ")
    };
    let block = Block::default()
        .borders(Borders::ALL)
        .border_style(Style::default().fg(theme::hex_to_color(&t.colors.table_border)))
        .border_set(popup_border())
        .title(title)
        .title_style(
            Style::default()
                .fg(theme::hex_to_color(&t.colors.link))
                .add_modifier(Modifier::BOLD),
        )
        .style(Style::default().bg(theme::hex_to_color(&t.colors.code_block_bg)));
    let inner = block.inner(rect);
    frame.render_widget(Clear, rect);
    frame.render_widget(block, rect);
    let mut shown: Vec<Line<'static>> = lines.iter().skip(scroll).take(rows).cloned().collect();
    // A `default` background (inline code in the `terminal` theme) would
    // punch a hole in the box: let the box's own show through.
    for span in shown.iter_mut().flat_map(|l| &mut l.spans) {
        if span.style.bg == Some(Color::Reset) {
            span.style.bg = None;
        }
    }
    let pad = Rect::new(
        inner.x + 1,
        inner.y,
        inner.width.saturating_sub(2),
        inner.height,
    );
    frame.render_widget(Paragraph::new(shown), pad);
}

/// Fit a link-hint row's caption and URL into `budget` display columns
/// (the caption, two spaces, the URL). The caption gives way first, down to
/// about 40% of the budget; the URL is then cut to whatever is left. An empty
/// caption leaves the whole budget to the URL.
fn fit_hint_row(caption: &str, url: &str, budget: usize) -> (String, String) {
    use unicode_width::UnicodeWidthStr;

    if caption.is_empty() {
        return (String::new(), truncate_to_width(url, budget));
    }
    let (cw, uw) = (caption.width(), url.width());
    if cw + 2 + uw <= budget {
        return (caption.to_string(), url.to_string());
    }
    let caption_room = (budget * 2 / 5).max(budget.saturating_sub(2 + uw));
    let caption = truncate_to_width(caption, caption_room);
    let url_room = budget.saturating_sub(caption.width() + 2);
    (caption, truncate_to_width(url, url_room))
}

/// Cut `s` to at most `max` display columns, ending in `…` when shortened.
fn truncate_to_width(s: &str, max: usize) -> String {
    use unicode_width::{UnicodeWidthChar, UnicodeWidthStr};

    if s.width() <= max {
        return s.to_string();
    }
    if max == 0 {
        return String::new();
    }
    let ellipsis = crate::glyphs::current().ellipsis;
    let ellipsis = if ellipsis.width() < max { ellipsis } else { "" };
    let mut out = String::new();
    let mut used = 0;
    for c in s.chars() {
        let w = c.width().unwrap_or(0);
        if used + w > max - ellipsis.width() {
            break;
        }
        out.push(c);
        used += w;
    }
    out.push_str(ellipsis);
    out
}

/// Render the theme picker overlay.
pub fn render_theme_picker(
    frame: &mut Frame,
    area: Rect,
    themes: &[&str],
    selected: usize,
    current_theme: &str,
    t: &theme::Theme,
) {
    let active_color = theme::hex_to_color(&t.colors.heading1);
    let inactive_color = theme::hex_to_color(&t.colors.status_bar_fg);
    let bg = theme::hex_to_color(&t.colors.code_block_bg);
    let border_color = theme::hex_to_color(&t.colors.table_border);

    let popup_width = 26u16;
    // On a short terminal the list scrolls to keep the selection in view.
    let popup_height = saturating_u16(themes.len())
        .saturating_add(4)
        .min(area.height);
    let rows = usize::from(popup_height.saturating_sub(2)).max(1);
    let scroll = selected.saturating_sub(rows - 1) as u16;
    let x = area.x + (area.width.saturating_sub(popup_width)) / 2;
    let y = area.y + (area.height.saturating_sub(popup_height)) / 2;
    let popup_area = Rect::new(x, y, popup_width, popup_height);

    frame.render_widget(Clear, popup_area);

    let lines: Vec<Line<'static>> = themes
        .iter()
        .enumerate()
        .map(|(i, name)| {
            let g = crate::glyphs::current();
            let marker = if i == selected {
                format!(" {} ", g.pointer)
            } else {
                "   ".to_string()
            };
            let check = if *name == current_theme {
                format!(" {}", g.check)
            } else {
                String::new()
            };
            let text = format!("{marker}{name}{check}");
            let color = if i == selected {
                active_color
            } else {
                inactive_color
            };
            let mut style = Style::default().fg(color).bg(bg);
            if i == selected {
                style = style.add_modifier(Modifier::BOLD);
            }
            Line::from(Span::styled(text, style))
        })
        .collect();

    let block = Block::default()
        .borders(Borders::ALL)
        .border_style(Style::default().fg(border_color))
        .border_set(popup_border())
        .title(" Theme ")
        .title_style(
            Style::default()
                .fg(active_color)
                .add_modifier(Modifier::BOLD),
        )
        .style(Style::default().bg(bg));

    frame.render_widget(
        Paragraph::new(lines).block(block).scroll((scroll, 0)),
        popup_area,
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Inline code in the `terminal` theme has a `default` background; in a
    /// footnote it takes the box's, not the page's.
    #[test]
    fn a_default_background_does_not_cut_through_a_footnote() {
        let mut t = theme::resolve_theme("terminal");
        t.colors.code_block_bg = "ansi:blue".into();
        let line = Line::from(vec![
            Span::raw("run "),
            Span::styled("code", Style::default().bg(Color::Reset)),
        ]);
        let mut terminal =
            ratatui::Terminal::new(ratatui::backend::TestBackend::new(30, 6)).unwrap();
        terminal
            .draw(|f| render_footnote(f, f.area(), "[^1]", &[line], 8, 0, &t))
            .unwrap();
        let buffer = terminal.backend().buffer();
        let code: Vec<_> = buffer
            .content
            .iter()
            .filter(|c| c.symbol() == "c")
            .collect();
        assert_eq!(code.len(), 1);
        assert_eq!(code[0].bg, theme::hex_to_color("ansi:blue"));
    }

    fn spans_of(line: &Line<'static>) -> Vec<String> {
        line.spans.iter().map(|s| s.content.to_string()).collect()
    }

    fn highlight(text: &str, query: &str) -> Line<'static> {
        let line = Line::from(vec![Span::raw(text.to_string())]);
        highlight_query_in_line(&line, query, Color::Red, false)
    }

    /// The top bar drawn on a 20-column `TestBackend`, as text.
    fn drawn_bar(
        scroll: usize,
        accent: Color,
        bg: Color,
        glyphs: &crate::glyphs::Glyphs,
    ) -> String {
        let mut terminal = Terminal::new(ratatui::backend::TestBackend::new(20, 1)).unwrap();
        terminal
            .draw(|f| {
                let line = progress_line(20, scroll, 110, 10, accent, bg, glyphs);
                f.render_widget(Paragraph::new(vec![line]), f.area());
            })
            .unwrap();
        let buf = terminal.backend().buffer();
        (0..20).map(|x| buf[(x, 0)].symbol().to_string()).collect()
    }

    #[test]
    fn progress_bar_moves_with_colour_off() {
        let g = &crate::glyphs::UNICODE;
        // Colour off: both colours are the terminal default.
        let (a, b) = (Color::Reset, Color::Reset);
        assert_eq!(drawn_bar(0, a, b, g), format!("▔{}", " ".repeat(19)));
        assert_eq!(
            drawn_bar(50, a, b, g),
            format!("{}{}", "▔".repeat(10), " ".repeat(10))
        );
        assert_eq!(drawn_bar(100, a, b, g), "▔".repeat(20));
        // 16 colours that differ keep the hidden remainder glyph.
        let rest = drawn_bar(50, Color::Cyan, Color::Black, g);
        assert_eq!(rest, "▔".repeat(20));
        // A `default` bar background (the terminal theme) cannot hide the
        // remainder by colour, so it is blank even though the accent differs.
        assert_eq!(
            drawn_bar(50, Color::Cyan, Color::Reset, g),
            format!("{}{}", "▔".repeat(10), " ".repeat(10))
        );
        // ASCII glyphs already differ: `=` filled, `-` remainder.
        let ascii = drawn_bar(50, a, b, &crate::glyphs::ASCII);
        assert_eq!(ascii, format!("{}{}", "=".repeat(10), "-".repeat(10)));
    }

    #[test]
    fn offsets_map_lowercase_bytes_back_to_source() {
        // 'İ' is 2 bytes and lowercases to 3, so the map must not be identity.
        let (lowered, offsets) = lowercase_with_offsets("İa");
        assert_eq!(lowered, "i\u{307}a");
        // All 3 bytes of the expansion point at the source char (offset 0),
        // 'a' starts at source offset 2, and the trailing entry is the length.
        assert_eq!(offsets, vec![0, 0, 0, 2, 3]);
    }

    #[test]
    fn highlights_plain_ascii_match() {
        let out = highlight("Hello World", "world");
        assert_eq!(spans_of(&out), vec!["Hello ", "World"]);
    }

    #[test]
    fn a_query_ending_in_capital_sigma_is_highlighted() {
        let out = highlight("ΟΔΟΣ ΑΘΗΝΑΣ", "οδοΣ");
        assert_eq!(spans_of(&out), vec!["ΟΔΟΣ", " ΑΘΗΝΑΣ"]);
        let out = highlight("ΟΔΟΣ ΑΘΗΝΑΣ", "ΟΔΟΣ");
        assert_eq!(spans_of(&out), vec!["ΟΔΟΣ", " ΑΘΗΝΑΣ"]);
    }

    #[test]
    fn highlights_every_occurrence() {
        let out = highlight("aXaXa", "x");
        assert_eq!(spans_of(&out), vec!["a", "X", "a", "X", "a"]);
    }

    /// Regression: case folding is not length-preserving, so byte offsets from
    /// the lowercased copy used to be applied to the original string — which
    /// panicked on a char boundary and killed the process inside raw mode.
    #[test]
    fn length_changing_case_folding_does_not_panic() {
        // Turkish dotted capital I: 2 bytes in, 3 bytes lowercased.
        assert!(!spans_of(&highlight("İstanbul", "i")).is_empty());
        // Capital sharp s: 3 bytes in, 2 bytes lowercased.
        assert!(!spans_of(&highlight("MASSE ẞ", "masse")).is_empty());
        // The whole document text is preserved even when a match maps to no
        // original bytes.
        assert_eq!(spans_of(&highlight("İstanbul", "i")).concat(), "İstanbul");
        assert_eq!(spans_of(&highlight("aİb", "i")).concat(), "aİb");
    }

    #[test]
    fn empty_query_returns_line_unchanged() {
        let out = highlight("anything", "");
        assert_eq!(spans_of(&out), vec!["anything"]);
    }
}

#[cfg(test)]
mod hint_rows {
    use super::*;
    use unicode_width::UnicodeWidthStr;

    fn row_width(caption: &str, url: &str) -> usize {
        if caption.is_empty() {
            url.width()
        } else {
            caption.width() + 2 + url.width()
        }
    }

    #[test]
    fn short_rows_are_untouched() {
        let (c, u) = fit_hint_row("ink docs", "https://example.com/docs", 52);
        assert_eq!(c, "ink docs");
        assert_eq!(u, "https://example.com/docs");
    }

    #[test]
    fn missing_caption_gives_the_url_the_whole_budget() {
        let url = "https://example.com/a/very/long/path/that/keeps/going/on/and/on";
        let (c, u) = fit_hint_row("", url, 30);
        assert_eq!(c, "");
        assert_eq!(u.width(), 30);
        assert!(u.ends_with('…'));
    }

    #[test]
    fn caption_gives_way_first_then_the_url() {
        let caption = "A rather long link caption that describes the target at length";
        let url = "https://example.com/some/deep/path/to/a/page";
        let budget = 60;
        let (c, u) = fit_hint_row(caption, url, budget);
        assert!(c.ends_with('…'));
        assert_eq!(c.width(), budget * 2 / 5);
        assert!(u.ends_with('…'));
        assert_eq!(row_width(&c, &u), budget);

        // A short URL lets the caption keep more than its 40% share.
        let (c, u) = fit_hint_row(caption, "https://x.y", budget);
        assert_eq!(u, "https://x.y");
        assert_eq!(row_width(&c, &u), budget);
    }

    #[test]
    fn rows_never_exceed_the_budget() {
        let caption = "写真 🖼 wide glyphs everywhere in this caption text";
        let url = "https://example.com/日本語/パス/とても/長い/URL/です";
        for budget in 0..80 {
            let (c, u) = fit_hint_row(caption, url, budget);
            assert!(row_width(&c, &u) <= budget, "budget {budget}: {c:?} {u:?}");
        }
    }
}

#[cfg(test)]
mod selection_paint {
    use super::*;

    fn text_of(line: &Line<'static>) -> Vec<(String, bool)> {
        line.spans
            .iter()
            .map(|s| (s.content.to_string(), s.style.bg.is_some()))
            .collect()
    }

    #[test]
    fn restyle_splits_a_span_at_the_selection_edges() {
        let line = Line::from(vec![Span::raw("hello world")]);
        let sel = Style::default().bg(Color::Blue);
        let out = restyle_columns(&line, 6, 11, sel);
        assert_eq!(
            text_of(&out),
            vec![("hello ".to_string(), false), ("world".to_string(), true)]
        );
    }

    #[test]
    fn restyle_spans_a_selection_across_several_spans() {
        let line = Line::from(vec![
            Span::raw("ab"),
            Span::styled("cd", Style::default().fg(Color::Red)),
            Span::raw("ef"),
        ]);
        let out = restyle_columns(&line, 1, 5, Style::default().bg(Color::Blue));
        let selected: String = out
            .spans
            .iter()
            .filter(|s| s.style.bg.is_some())
            .map(|s| s.content.to_string())
            .collect();
        assert_eq!(selected, "bcde");
    }

    #[test]
    fn restyle_never_splits_a_wide_glyph() {
        // 世 occupies columns 0-1; a selection starting at column 1 must take
        // the whole character rather than emit half of it.
        let line = Line::from(vec![Span::raw("世界")]);
        let out = restyle_columns(&line, 1, 4, Style::default().bg(Color::Blue));
        let selected: String = out
            .spans
            .iter()
            .filter(|s| s.style.bg.is_some())
            .map(|s| s.content.to_string())
            .collect();
        assert_eq!(selected, "世界");
    }

    #[test]
    fn restyle_marks_the_swallowed_newline_with_one_trailing_cell() {
        let line = Line::from(vec![Span::raw("short")]);
        let out = restyle_columns(&line, 0, 6, Style::default().bg(Color::Blue));
        let last = out.spans.last().unwrap();
        assert_eq!(last.content.as_ref(), " ");
        assert!(last.style.bg.is_some());
    }

    #[test]
    fn restyle_leaves_a_line_outside_the_range_untouched() {
        let line = Line::from(vec![Span::raw("hello")]);
        let out = restyle_columns(&line, 8, 12, Style::default().bg(Color::Blue));
        assert_eq!(text_of(&out)[0], ("hello".to_string(), false));
    }
}
