"""Tests for changelog_page.py: python3 -m unittest discover -s .github/scripts"""

import os
import sys
import unittest

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))

import changelog_page as cp  # noqa: E402

SAMPLE = """# Changelog

## Unreleased

### Added
- **Not out yet.** Secret.

## 1.2.0 — 2026-12-03

A short intro
over two lines.

### Added
- **Bold headline.** Plain prose with `code`. Thanks to @someone. (#12, #13)
  - nested one
  - nested two
    - deeper
- Second item, ```` ```math ```` blocks and `` `ticks` ``.

### Fixed — crashes
- <script>alert(1)</script> & "quotes" in [a link](https://example.com/?a=1&b=2).

## 1.1.0 — 2026-11-01

### Fixed
- Watches the file. ([#2])
- [bad](javascript:alert(1)) and [rel](docs/install.md)

[#2]: https://github.com/borghei/ink/issues/2
"""


class PageTest(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.html = cp.page(SAMPLE)

    def test_anchor_per_version_with_self_link(self):
        self.assertIn('<section class="release" id="v1.2.0"', self.html)
        self.assertIn('<section class="release" id="v1.1.0"', self.html)
        self.assertIn('href="#v1.2.0"', self.html)
        self.assertIn('href="https://github.com/borghei/ink/releases/tag/v1.2.0"', self.html)
        self.assertIn('<time datetime="2026-12-03">3 December 2026</time>', self.html)

    def test_unreleased_is_skipped(self):
        self.assertNotIn("Secret", self.html)
        self.assertNotIn("Unreleased", self.html)
        self.assertNotIn('id="vUnreleased"', self.html)

    def test_newest_version_in_nav(self):
        self.assertIn("GitHub <small>v1.2.0</small>", self.html)

    def test_escaping(self):
        self.assertNotIn("<script>alert", self.html)
        self.assertIn("&lt;script&gt;alert(1)&lt;/script&gt; &amp; \"quotes\"", self.html)
        self.assertIn('href="https://example.com/?a=1&amp;b=2"', self.html)

    def test_unsafe_link_is_text(self):
        self.assertNotIn("javascript:", self.html)
        self.assertIn("bad", self.html)
        self.assertIn('href="https://github.com/borghei/ink/blob/main/docs/install.md"', self.html)

    def test_nested_bullets(self):
        self.assertIn(
            "<ul><li>nested one</li><li>nested two<ul><li>deeper</li></ul></li></ul></li>",
            self.html,
        )

    def test_multi_backtick_code(self):
        self.assertIn("<code>```math</code> blocks and <code>`ticks`</code>", self.html)

    def test_pr_and_user_links(self):
        self.assertIn('<a href="https://github.com/someone">@someone</a>', self.html)
        self.assertIn('(<a href="https://github.com/borghei/ink/issues/12">#12</a>, '
                      '<a href="https://github.com/borghei/ink/issues/13">#13</a>)', self.html)

    def test_reference_links(self):
        self.assertIn('(<a href="https://github.com/borghei/ink/issues/2">#2</a>)', self.html)
        self.assertNotIn("[#2]", self.html)

    def test_intro_paragraph_and_headings(self):
        self.assertIn("<p>A short intro over two lines.</p>", self.html)
        self.assertIn("<h3>Fixed — crashes</h3>", self.html)
        self.assertIn("<strong>Bold headline.</strong>", self.html)


class InlineTest(unittest.TestCase):
    def inline(self, s):
        return cp.inline(s, {})

    def test_code_is_literal(self):
        self.assertEqual(self.inline("`**not bold** #1 @x <b>`"),
                         "<code>**not bold** #1 @x &lt;b&gt;</code>")

    def test_unmatched_backticks_stay(self):
        self.assertEqual(self.inline("A ``` then `x`"), "A ``` then <code>x</code>")

    def test_no_links_inside_link_text(self):
        self.assertEqual(self.inline("[#4](https://x.test/4)"), '<a href="https://x.test/4">#4</a>')

    def test_not_issues_or_users(self):
        self.assertEqual(self.inline("a&#8238; x#1 me@example.com C#"),
                         "a&amp;#8238; x#1 me@example.com C#")

    def test_italic_and_word_stars(self):
        self.assertEqual(self.inline("*and* 2*3*4"), "<em>and</em> 2*3*4")


class ErrorsTest(unittest.TestCase):
    def test_no_versions_fails(self):
        with self.assertRaises(SystemExit):
            cp.page("# Changelog\n\n## Unreleased\n- x\n")

    def test_duplicate_version_fails(self):
        with self.assertRaises(SystemExit):
            cp.page("## 1.0.0 — 2026-01-01\n- a\n## 1.0.0 — 2026-01-02\n- b\n")


if __name__ == "__main__":
    unittest.main()
