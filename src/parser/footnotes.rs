//! Duplicate footnote definitions: the first one wins, as on GitHub.
//!
//! comrak gathers definitions into a map keyed by label and lets each later
//! one replace the one before, so `[^1]` showed the last definition of `1`
//! and the first was silently lost. `keep_first` renames every later
//! definition of a label to a label nothing references, which comrak then
//! drops like any unused note. Only the label changes, so every line keeps
//! its number and source line mapping holds.
//!
//! Which lines are definitions is comrak's call, not a guess: a cheap scan
//! finds lines that look like one (`[^label]:` after any quote or list
//! markers), and only when two share a label does comrak parse the document
//! to say which of them sit inside a paragraph, code, raw HTML, a heading or
//! a table. Those are text, and are never touched; the rest are the
//! definitions comrak took out of the tree. Counting happens after that, so
//! a look-alike in a code block can't make a real definition the "second".

use comrak::nodes::{AstNode, NodeValue};
use std::borrow::Cow;
use std::collections::HashSet;

/// A line that looks like a footnote definition: its 1-based number, and the
/// byte range of its label in the source.
struct Candidate {
    line: usize,
    label: (usize, usize),
}

/// `source` with the second and later definitions of each footnote label
/// renamed out of the way. Borrowed when there is nothing to rename.
pub fn keep_first(source: &str) -> Cow<'_, str> {
    if !source.contains("[^") {
        return Cow::Borrowed(source);
    }
    let candidates = candidates(source);
    // Without two look-alikes sharing a label there is nothing to decide,
    // and no reason to parse.
    let mut labels = HashSet::new();
    let repeats = candidates
        .iter()
        .any(|c| !labels.insert(source[c.label.0..c.label.1].to_lowercase()));
    if !repeats {
        return Cow::Borrowed(source);
    }
    let held = lines_held_by_text_blocks(source);
    let mut seen: HashSet<String> = HashSet::new();
    let dups: Vec<(usize, usize)> = candidates
        .into_iter()
        .filter(|c| !held.get(c.line).copied().unwrap_or(false))
        // comrak folds case when it matches labels.
        .filter(|c| !seen.insert(source[c.label.0..c.label.1].to_lowercase()))
        .map(|c| c.label)
        .collect();
    if dups.is_empty() {
        return Cow::Borrowed(source);
    }
    let mut out = String::with_capacity(source.len() + dups.len() * 24);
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

/// Every line that opens like a footnote definition once quote and list
/// markers are set aside, at most three spaces further in.
fn candidates(source: &str) -> Vec<Candidate> {
    let mut found = Vec::new();
    let mut at = 0;
    for (i, line) in source.split_inclusive('\n').enumerate() {
        let start = at;
        at += line.len();
        let body = line.trim_end_matches(['\n', '\r']);
        let skip = container_prefix_len(body);
        let rest = &body[skip..];
        let indent = rest.len() - rest.trim_start_matches(' ').len();
        if indent > 3 {
            continue;
        }
        if let Some(label) = definition_label(&rest[indent..]) {
            let from = start + skip + indent + 2;
            found.push(Candidate {
                line: i + 1,
                label: (from, from + label.len()),
            });
        }
    }
    found
}

/// Per 1-based line number, whether comrak put that line in a paragraph,
/// code block, raw HTML block, heading, table, rule or frontmatter: text,
/// whatever it looks like. Footnote definitions are left out (comrak takes
/// them out of the tree, and hangs the notes it keeps back at the end).
fn lines_held_by_text_blocks(source: &str) -> Vec<bool> {
    let arena = comrak::Arena::new();
    let root = comrak::parse_document(&arena, source, &super::options_for(source));
    let mut held = vec![false; source.lines().count() + 2];
    let mut stack: Vec<&AstNode> = vec![root];
    while let Some(node) = stack.pop() {
        let data = node.data.borrow();
        let text_block = match data.value {
            NodeValue::FootnoteDefinition(_) => continue,
            NodeValue::Paragraph
            | NodeValue::CodeBlock(_)
            | NodeValue::HtmlBlock(_)
            | NodeValue::Heading(_)
            | NodeValue::Table(_)
            | NodeValue::ThematicBreak
            | NodeValue::FrontMatter(_) => true,
            _ => false,
        };
        if text_block {
            let (a, b) = (data.sourcepos.start.line, data.sourcepos.end.line);
            for line in a..=b.min(held.len() - 1) {
                held[line] = true;
            }
        } else {
            stack.extend(node.children());
        }
    }
    held
}

/// The label of a footnote definition that `text` (a line with its indent
/// removed) opens, as comrak's scanner reads it: `[^`, one or more characters
/// other than `]`, space, tab, CR, LF and NUL, then `]:`.
fn definition_label(text: &str) -> Option<&str> {
    let inner = text.strip_prefix("[^")?;
    let end = inner.find([']', ' ', '\t', '\r', '\n', '\0'])?;
    (end > 0 && inner[end..].starts_with("]:")).then(|| &inner[..end])
}

/// Bytes of block-quote markers (`>` and one space) and list markers
/// (`-`, `+`, `*`, or `1.`/`1)` and the spaces after them), each with up to
/// three spaces before it, at the start of `line`.
fn container_prefix_len(line: &str) -> usize {
    let mut at = 0;
    loop {
        let rest = &line[at..];
        let indent = rest.len() - rest.trim_start_matches(' ').len();
        if indent > 3 {
            return at;
        }
        let after = &rest[indent..];
        let marker = if after.starts_with(['>', '-', '+', '*']) {
            1
        } else {
            let digits = after.bytes().take_while(u8::is_ascii_digit).count();
            if (1..=9).contains(&digits) && after[digits..].starts_with(['.', ')']) {
                digits + 1
            } else {
                return at;
            }
        };
        let tail = &after[marker..];
        let quote = after.starts_with('>');
        // A list marker needs a space after it (`-x` is text).
        if !quote && !tail.starts_with(' ') {
            return at;
        }
        let spaces = tail.len() - tail.trim_start_matches(' ').len();
        at += indent + marker + if quote { spaces.min(1) } else { spaces.min(4) };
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

    /// Look-alikes inside code (in a list item, or a fence with a `> ```
    /// line in it) or raw HTML are text, and stay exactly as written.
    #[test]
    fn look_alikes_comrak_reads_as_text_are_left_alone() {
        for src in [
            "[^a]: one\n\n```\ntext\n> ```\n[^a]: in code\n```\n",
            "[^a]: one\n\n- ```\n  [^a]: code in list\n  ```\n",
            "[^a]: one\n\n1. ```\n   [^a]: code in list\n   ```\n",
            "[^a]: one\n\n<pre>\n[^a]: pre\n</pre>\n",
            "[^a]: one\n\n<div>\n[^a]: in html\n</div>\n",
            "x[^a]\n\nsome text\n    [^a]: lazy continuation\n\n[^a]: one\n",
        ] {
            let out = keep_first(src);
            assert!(!out.contains("unused-duplicate"), "{src:?} -> {out:?}");
        }
    }

    /// A look-alike before the real first definition must not count as the
    /// first: the real second one is still the one renamed.
    #[test]
    fn a_look_alike_in_code_does_not_take_first_place() {
        let src = "x[^a]\n\n```\n[^a]: code\n```\n\n[^a]: one\n\n[^a]: two\n";
        let out = keep_first(src);
        assert!(out.contains("```\n[^a]: code\n```"), "{out}");
        assert!(out.contains("\n[^a]: one\n"), "{out}");
        assert!(out.contains("[^a~unused-duplicate-1]: two"), "{out}");
    }

    #[test]
    fn definitions_in_list_items_count() {
        let src = "x[^a]\n\n[^a]: one\n\n- [^a]: in a list\n";
        assert!(keep_first(src).contains("- [^a~unused-duplicate-1]: in a list"));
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
