//! Duplicate footnote definitions: the first one wins, as on GitHub.
//!
//! comrak gathers definitions into a map keyed by label and lets each later
//! one replace the one before, so `[^1]` showed the last definition of `1`
//! and the first was silently lost. `keep_first` renames every later
//! definition of a label to a label nothing references, which comrak then
//! drops like any unused note. Only the label changes, so every line keeps
//! its number and source line mapping holds.
//!
//! A definition is recognised the way comrak's block parser does: `[^label]:`
//! at most three spaces in, the label free of `]`, spaces, tabs and line
//! breaks, outside fenced code, optionally inside block quotes. A definition
//! this pass can't see (deep inside a list item, say) is left alone, which
//! only keeps the old behaviour for it; text that is not a definition is
//! never touched.

use std::borrow::Cow;
use std::collections::HashSet;

/// `source` with the second and later definitions of each footnote label
/// renamed out of the way. Borrowed when there is nothing to rename.
pub fn keep_first(source: &str) -> Cow<'_, str> {
    if !source.contains("[^") {
        return Cow::Borrowed(source);
    }
    let mut seen: HashSet<String> = HashSet::new();
    // Byte ranges of the labels to rename, in order.
    let mut dups: Vec<(usize, usize)> = Vec::new();
    // Open code fence: (char, run length).
    let mut code: Option<(char, usize)> = None;
    let mut at = 0;
    for line in source.split_inclusive('\n') {
        let start = at;
        at += line.len();
        let body = line.trim_end_matches(['\n', '\r']);
        let quoted = quote_prefix_len(body);
        let rest = &body[quoted..];
        let indent = rest.len() - rest.trim_start_matches(' ').len();
        let text = &rest[indent..];
        if let Some((ch, len)) = code {
            let run = text.chars().take_while(|&c| c == ch).count();
            if indent <= 3 && run >= len && text[run..].trim().is_empty() {
                code = None;
            }
            continue;
        }
        if indent > 3 {
            continue;
        }
        if let Some(f) = super::display_math::code_fence_open(text) {
            code = Some(f);
            continue;
        }
        if let Some(label) = definition_label(text) {
            // comrak folds case when it matches labels.
            if !seen.insert(label.to_lowercase()) {
                let from = start + quoted + indent + 2;
                dups.push((from, from + label.len()));
            }
        }
    }
    if dups.is_empty() {
        return Cow::Borrowed(source);
    }
    let mut out = String::with_capacity(source.len() + dups.len() * 16);
    let mut copied = 0;
    let mut n = 0;
    for (from, to) in dups {
        out.push_str(&source[copied..to]);
        // A label of the same text plus a suffix no reference in the
        // document names.
        let label = &source[from..to];
        let unused = loop {
            n += 1;
            let candidate = format!("{label}~unused-duplicate-{n}");
            if !source.contains(&format!("[^{candidate}]")) {
                break candidate;
            }
        };
        out.push_str(&unused[label.len()..]);
        copied = to;
    }
    out.push_str(&source[copied..]);
    Cow::Owned(out)
}

/// The label of a footnote definition that `text` (a line with its indent
/// removed) opens, as comrak's scanner reads it: `[^`, one or more characters
/// other than `]`, space, tab, CR, LF and NUL, then `]:`.
fn definition_label(text: &str) -> Option<&str> {
    let inner = text.strip_prefix("[^")?;
    let end = inner.find([']', ' ', '\t', '\r', '\n', '\0'])?;
    (end > 0 && inner[end..].starts_with("]:")).then(|| &inner[..end])
}

/// Bytes of block-quote markers (`>`, each with up to three spaces before
/// and one after) at the start of `line`.
fn quote_prefix_len(line: &str) -> usize {
    let mut at = 0;
    loop {
        let rest = &line[at..];
        let indent = rest.len() - rest.trim_start_matches(' ').len();
        if indent > 3 || !rest[indent..].starts_with('>') {
            return at;
        }
        at += indent + 1;
        if line[at..].starts_with(' ') {
            at += 1;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn later_definitions_of_a_label_are_renamed() {
        let src = "x[^d]\n\n[^d]: first\n\n[^D]: second\n\n[^d]: third\n";
        let out = keep_first(src);
        assert_eq!(
            out,
            "x[^d]\n\n[^d]: first\n\n[^D~unused-duplicate-1]: second\n\n\
             [^d~unused-duplicate-2]: third\n"
        );
        assert_eq!(out.lines().count(), src.lines().count());
    }

    #[test]
    fn nothing_to_do_borrows() {
        for src in ["no notes", "x[^a]\n\n[^a]: one\n\n[^b]: two\n"] {
            assert!(matches!(keep_first(src), Cow::Borrowed(_)), "{src}");
        }
    }

    #[test]
    fn code_and_indented_lines_are_not_definitions() {
        let src = "[^a]: one\n\n```\n[^a]: in code\n```\n\n    [^a]: indented code\n";
        assert_eq!(keep_first(src), src);
        let src = "[^a]: one\n\n~~~~\n[^a]: in code\n~~~\n~~~~\n[^a]: two\n";
        assert!(keep_first(src).ends_with("[^a~unused-duplicate-1]: two\n"));
    }

    #[test]
    fn quoted_definitions_count() {
        let src = "[^a]: one\n\n> [^a]: quoted\n";
        assert_eq!(
            keep_first(src),
            "[^a]: one\n\n> [^a~unused-duplicate-1]: quoted\n"
        );
    }

    #[test]
    fn only_real_definition_openers_match() {
        assert_eq!(definition_label("[^a]: x"), Some("a"));
        assert_eq!(definition_label("[^a]:"), Some("a"));
        assert_eq!(definition_label("[^a b]: x"), None);
        assert_eq!(definition_label("[^]: x"), None);
        assert_eq!(definition_label("[^a] x"), None);
        assert_eq!(definition_label("x [^a]: y"), None);
        assert_eq!(definition_label("[^ünï]: y"), Some("ünï"));
    }

    #[test]
    fn a_new_label_never_collides_with_one_in_use() {
        let src = "x[^a~unused-duplicate-1]\n\n[^a]: one\n\n[^a]: two\n\n\
                   [^a~unused-duplicate-1]: real\n";
        let out = keep_first(src);
        assert!(out.contains("[^a~unused-duplicate-2]: two"), "{out}");
        assert!(out.contains("[^a~unused-duplicate-1]: real"), "{out}");
    }
}
