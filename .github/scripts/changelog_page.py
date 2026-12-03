#!/usr/bin/env python3
"""Build the website's changelog page from CHANGELOG.md.

    python3 .github/scripts/changelog_page.py CHANGELOG.md docs/changelog.html

The Pages workflow runs this before it uploads docs/, so the page is never
written by hand and never committed. Each `## <version> — <date>` section
becomes a section with `id="v<version>"`, which is what ink's "what's new"
notice links to. `## Unreleased` is left out.

Only the markdown CHANGELOG.md uses is understood: `###` headings,
paragraphs, `- ` lists (nested by indent), **bold**, *italic*, `code` with
any number of backticks, [links](url), reference links with their
`[label]: url` definitions, `(#NN)` issue and pull request numbers and
`@user` mentions. Everything else is shown as text, and all text is escaped.

Standard library only. Tests: python3 -m unittest discover -s .github/scripts
"""

import datetime
import html
import re
import sys

REPO = "https://github.com/borghei/ink"
SITE = "https://borghei.github.io/ink/"

VERSION_HEADING = re.compile(
    r"^##\s+\[?v?(\d+\.\d+\.\d+(?:-[0-9A-Za-z.]+)?)\]?"
    r"(?:\s+[—–-]\s+(\d{4}-\d{2}-\d{2}))?\s*$"
)
REF_DEF = re.compile(r"^\s{0,3}\[([^\]]+)\]:\s+(\S+)\s*$")
LIST_ITEM = re.compile(r"^(\s*)[-*+]\s+(.*)$")
PUNCT = set("!\"#$%&'()*+,-./:;<=>?@[\\]^_`{|}~")
USER = re.compile(r"@([A-Za-z0-9](?:[A-Za-z0-9]|-(?=[A-Za-z0-9])){0,38})")
ISSUE = re.compile(r"#(\d+)")
# Versions with a changelog section but no GitHub release to link to.
UNPUBLISHED = {"0.6.2": "Tagged but never published; it shipped in 0.6.3."}


def esc(text):
    """Escape for an attribute value."""
    return html.escape(text, quote=True)


def esc_text(text):
    """Escape for element content."""
    return html.escape(text, quote=False)


# ---------------------------------------------------------------- inline


def safe_url(url):
    """The URL to put in an href, or None if it shouldn't be a link."""
    url = url.strip().strip("<>")
    if any(ord(c) < 32 or ord(c) == 127 for c in url):
        return None
    scheme = re.match(r"^([A-Za-z][A-Za-z0-9+.-]*):", url)
    if scheme:
        return url if scheme.group(1).lower() in ("http", "https", "mailto") else None
    if url.startswith("#"):
        return url
    # A path relative to the repository, which this page isn't next to.
    return f"{REPO}/blob/main/{url.lstrip('./')}"


def code_span_end(s, i):
    """If a code span opens at s[i], return (content, end); else None."""
    n = len(s) - len(s[i:].lstrip("`"))
    run = n - i
    j = n
    while True:
        k = s.find("`", j)
        if k < 0:
            return None
        m = k
        while m < len(s) and s[m] == "`":
            m += 1
        if m - k == run:
            content = s[n:k].replace("\n", " ")
            if (len(content) > 2 and content[0] == " " and content[-1] == " "
                    and content.strip(" ")):
                content = content[1:-1]
            return content, m
        j = m


def find_closer(s, i, delim):
    """Index of the next `delim` at or after i, skipping code spans and escapes."""
    while i < len(s):
        if s[i] == "\\" and i + 1 < len(s) and s[i + 1] in PUNCT:
            i += 2
            continue
        if s[i] == "`":
            span = code_span_end(s, i)
            if span:
                i = span[1]
                continue
            while i < len(s) and s[i] == "`":
                i += 1
            continue
        if s.startswith(delim, i):
            return i
        i += 1
    return -1


def find_bracket_close(s, i):
    """Index of the `]` matching the `[` at s[i], or -1."""
    depth = 0
    j = i
    while j < len(s):
        c = s[j]
        if c == "\\" and j + 1 < len(s):
            j += 2
            continue
        if c == "`":
            span = code_span_end(s, j)
            if span:
                j = span[1]
                continue
        if c == "[":
            depth += 1
        elif c == "]":
            depth -= 1
            if depth == 0:
                return j
        j += 1
    return -1


def is_word(c):
    return c.isalnum() or c == "_"


def inline(s, refs, autolink=True):
    """Convert one block's inline markdown to HTML."""
    out = []
    text = []
    i = 0

    def flush():
        if text:
            out.append(esc_text("".join(text)))
            text.clear()

    while i < len(s):
        c = s[i]
        prev = s[i - 1] if i else " "

        if c == "\\" and i + 1 < len(s) and s[i + 1] in PUNCT:
            text.append(s[i + 1])
            i += 2
            continue

        if c == "`":
            span = code_span_end(s, i)
            if span:
                flush()
                out.append(f"<code>{esc_text(span[0])}</code>")
                i = span[1]
            else:
                run = len(s[i:]) - len(s[i:].lstrip("`"))
                text.append("`" * run)
                i += run
            continue

        if s.startswith("**", i) and i + 2 < len(s) and not s[i + 2].isspace():
            end = find_closer(s, i + 2, "**")
            if end > i + 2 and not s[end - 1].isspace():
                flush()
                out.append(f"<strong>{inline(s[i + 2:end], refs, autolink)}</strong>")
                i = end + 2
                continue

        if (c == "*" and not s.startswith("**", i) and i + 1 < len(s)
                and not s[i + 1].isspace() and not is_word(prev)):
            end = find_closer(s, i + 1, "*")
            while end > 0 and s.startswith("**", end):
                end = find_closer(s, end + 2, "*")
            if end > i + 1 and not s[end - 1].isspace():
                flush()
                out.append(f"<em>{inline(s[i + 1:end], refs, autolink)}</em>")
                i = end + 1
                continue

        if c == "[":
            close = find_bracket_close(s, i)
            if close > i:
                label = s[i + 1:close]
                url = None
                end = close + 1
                if s.startswith("(", end):
                    paren = s.find(")", end)
                    if paren > 0:
                        url = s[end + 1:paren].split()[0] if s[end + 1:paren].strip() else ""
                        end = paren + 1
                elif s.startswith("[", end):
                    ref_close = s.find("]", end)
                    if ref_close > 0:
                        key = s[end + 1:ref_close] or label
                        url = refs.get(key.lower())
                        if url is not None:
                            end = ref_close + 1
                if url is None and label.lower() in refs:
                    url = refs[label.lower()]
                    end = close + 1
                if url is not None:
                    href = safe_url(url)
                    flush()
                    inner = inline(label, refs, autolink=False)
                    out.append(f'<a href="{esc(href)}">{inner}</a>' if href else inner)
                    i = end
                    continue

        if autolink and c == "#" and not is_word(prev) and prev != "&":
            m = ISSUE.match(s, i)
            if m and not (m.end() < len(s) and is_word(s[m.end()])):
                flush()
                n = m.group(1)
                out.append(f'<a href="{REPO}/issues/{n}">#{n}</a>')
                i = m.end()
                continue

        if autolink and c == "@" and not (is_word(prev) or prev in ".-"):
            m = USER.match(s, i)
            if m and not (m.end() < len(s) and (is_word(s[m.end()]) or s[m.end()] == "@")):
                flush()
                user = m.group(1)
                out.append(f'<a href="https://github.com/{user}">@{user}</a>')
                i = m.end()
                continue

        text.append(c)
        i += 1

    flush()
    return "".join(out)


# ---------------------------------------------------------------- blocks


class Release:
    def __init__(self, version, date):
        self.version = version
        self.date = date
        self.lines = []


FENCE = re.compile(r"^\s{0,3}(`{3,}|~{3,})")


def fence_closes(line, opener):
    m = FENCE.match(line)
    return bool(m and m.group(1)[0] == opener[0] and len(m.group(1)) >= len(opener)
                and not line.strip().strip(opener[0]))


def parse(markdown):
    """Split CHANGELOG.md into (releases, reference definitions)."""
    refs = {}
    releases = []
    current = None
    fence = None
    for raw in markdown.splitlines():
        line = raw.rstrip()
        if fence:
            if fence_closes(line, fence):
                fence = None
        else:
            m = FENCE.match(line)
            if m and "`" not in line[m.end():]:
                fence = m.group(1)
            ref = REF_DEF.match(line)
            if ref:
                refs[ref.group(1).lower()] = ref.group(2)
                continue
            if line.startswith("## "):
                m = VERSION_HEADING.match(line)
                if m:
                    current = Release(m.group(1), m.group(2))
                    releases.append(current)
                else:
                    if line[3:].strip().lower() != "unreleased":
                        print(f"changelog_page: skipping section {line!r}", file=sys.stderr)
                    current = None
                continue
        if current is not None:
            current.lines.append(line)
    return releases, refs


def blocks(lines, refs):
    """HTML for the body of one release."""
    out = []
    para = []
    # Open lists, as a stack of (indent, items). An item holds its text lines
    # and the HTML of the lists nested in it.
    stack = []
    blank = False
    code = None  # (fence, lines) while inside a fenced code block

    def flush_para():
        if para:
            out.append(f"<p>{inline(' '.join(para), refs)}</p>")
            para.clear()

    def close_list(down_to=0):
        while len(stack) > down_to:
            _, items = stack.pop()
            html_list = "<ul>" + "".join(
                f"<li>{inline(' '.join(item['text']), refs)}{''.join(item['nested'])}</li>"
                for item in items) + "</ul>"
            if stack:
                stack[-1][1][-1]["nested"].append(html_list)
            else:
                out.append(html_list)

    for line in lines:
        if code:
            if fence_closes(line, code[0]):
                out.append(f"<pre><code>{esc_text(chr(10).join(code[1]))}</code></pre>")
                code = None
            else:
                code[1].append(line)
            continue
        if not line.strip():
            flush_para()
            blank = True
            continue
        fence = FENCE.match(line)
        if fence and "`" not in line[fence.end():]:
            flush_para()
            close_list()
            code = (fence.group(1), [])
            continue
        if line.startswith("### "):
            flush_para()
            close_list()
            out.append(f"<h3>{inline(line[4:].strip(), refs)}</h3>")
            blank = False
            continue
        item = LIST_ITEM.match(line)
        if item:
            flush_para()
            indent = len(item.group(1).expandtabs(4))
            while stack and indent < stack[-1][0]:
                close_list(len(stack) - 1)
            if not stack or indent > stack[-1][0]:
                stack.append((indent, []))
            stack[-1][1].append({"text": [item.group(2).strip()], "nested": []})
            blank = False
            continue
        if stack and not (blank and not line.startswith(" ")):
            # A continuation line of the last item.
            stack[-1][1][-1]["text"].append(line.strip())
            blank = False
            continue
        close_list()
        para.append(line.strip())
        blank = False

    if code:
        out.append(f"<pre><code>{esc_text(chr(10).join(code[1]))}</code></pre>")
    flush_para()
    close_list()
    return "\n".join(out)


# ---------------------------------------------------------------- page


def human_date(iso):
    d = datetime.date.fromisoformat(iso)
    return f"{d.day} {d:%B %Y}"


def release_html(r, refs):
    vid = f"v{r.version}"
    date = (f'<time datetime="{r.date}">{human_date(r.date)}</time>' if r.date else "")
    if r.version in UNPUBLISHED:
        link = f'<span class="rel-note">{esc_text(UNPUBLISHED[r.version])}</span>'
    else:
        link = f'<a class="rel-link" href="{REPO}/releases/tag/{vid}">Release and downloads</a>'
    return f"""  <section class="release" id="{vid}" aria-labelledby="{vid}-title">
    <header class="rel-head">
      <h2 id="{vid}-title"><a class="self" href="#{vid}" aria-label="ink {r.version}, link to this release"><span aria-hidden="true">#</span></a>{r.version}</h2>
      {date}
      {link}
    </header>
    <div class="rel-body">
{blocks(r.lines, refs)}
    </div>
  </section>"""


CSS = """
    :root {
      color-scheme: dark;
      --bg: #121110;
      --bg-raised: #191816;
      --line: #2a2825;
      --line-strong: #3a3733;
      --text: #ecebe6;
      --text-2: #b4b1a8;
      --text-3: #8a877e;
      --accent: #e2614a;
      --accent-soft: rgba(226, 97, 74, 0.14);
      --serif: "Instrument Serif", ui-serif, Georgia, serif;
      --sans: "Geist", ui-sans-serif, system-ui, -apple-system, "Segoe UI", sans-serif;
      --mono: "Geist Mono", ui-monospace, "SF Mono", Menlo, Consolas, monospace;
      --radius-sm: 6px;
      --ease: cubic-bezier(0.2, 0.7, 0.2, 1);
      --max: 1200px;
      --gutter: clamp(16px, 4vw, 40px);
    }
    *, *::before, *::after { box-sizing: border-box; }
    html { scroll-behavior: smooth; -webkit-text-size-adjust: 100%; }
    @media (prefers-reduced-motion: reduce) { html { scroll-behavior: auto; } }
    body {
      margin: 0;
      background: var(--bg);
      color: var(--text);
      font: 400 16px/1.6 var(--sans);
      -webkit-font-smoothing: antialiased;
      text-rendering: optimizeLegibility;
      overflow-x: hidden;
    }
    body::before {
      content: "";
      position: fixed;
      inset: 0;
      pointer-events: none;
      z-index: 50;
      opacity: 0.05;
      background-image: url("data:image/svg+xml,%3Csvg xmlns='http://www.w3.org/2000/svg' width='160' height='160'%3E%3Cfilter id='n'%3E%3CfeTurbulence type='fractalNoise' baseFrequency='.9' numOctaves='3' stitchTiles='stitch'/%3E%3C/filter%3E%3Crect width='100%25' height='100%25' filter='url(%23n)'/%3E%3C/svg%3E");
    }
    a { color: inherit; }
    code { font-family: var(--mono); }
    ::selection { background: var(--accent); color: #fff; }
    :focus-visible { outline: 2px solid var(--accent); outline-offset: 3px; border-radius: 4px; }
    .skip {
      position: absolute; left: 16px; top: -48px; z-index: 100;
      padding: 10px 14px; background: var(--text); color: var(--bg);
      border-radius: var(--radius-sm); font-weight: 500; text-decoration: none;
      transition: transform 0.2s var(--ease);
    }
    .skip:focus { transform: translateY(64px); }
    .wrap { width: 100%; max-width: var(--max); margin: 0 auto; padding: 0 var(--gutter); }

    .nav {
      position: sticky; top: 0; z-index: 40;
      background: rgba(18, 17, 16, 0.78);
      backdrop-filter: blur(12px) saturate(1.2);
      -webkit-backdrop-filter: blur(12px) saturate(1.2);
      border-bottom: 1px solid var(--line);
    }
    .nav .wrap { display: flex; align-items: center; justify-content: space-between; gap: 16px; height: 64px; }
    .brand {
      display: inline-flex; align-items: center; gap: 10px; text-decoration: none;
      font-family: var(--serif); font-size: 28px; line-height: 1; letter-spacing: -0.01em;
    }
    .brand svg { width: 26px; height: 26px; }
    .nav ul { display: flex; align-items: center; gap: 4px; list-style: none; margin: 0; padding: 0; }
    .nav li a {
      display: inline-flex; align-items: center; min-height: 40px; padding: 0 12px;
      border-radius: var(--radius-sm); color: var(--text-2); text-decoration: none;
      font-size: 14.5px; font-weight: 500;
      transition: color 0.2s var(--ease), background-color 0.2s var(--ease);
    }
    .nav li a:hover, .nav li a[aria-current] { color: var(--text); background: var(--bg-raised); }
    .nav .gh { gap: 8px; color: var(--text); border: 1px solid var(--line-strong); }
    .nav .gh small { font: 500 12px var(--mono); color: var(--text-3); }
    @media (max-width: 640px) { .nav .hide-sm { display: none; } }

    .intro { padding-top: clamp(48px, 8vw, 96px); padding-bottom: clamp(32px, 5vw, 56px); }
    .kicker { margin: 0 0 14px; font: 500 13px var(--mono); color: var(--accent); }
    h1 {
      margin: 0 0 20px;
      font: 400 clamp(44px, 5.4vw, 74px)/0.98 var(--serif);
      letter-spacing: -0.02em;
      text-wrap: balance;
    }
    .lede { margin: 0; max-width: 36em; font-size: clamp(17px, 1.5vw, 19px); color: var(--text-2); text-wrap: pretty; }
    .lede a, .rel-body a, .rel-link {
      color: var(--text-2);
      text-underline-offset: 3px;
      text-decoration-color: var(--line-strong);
      transition: color 0.2s var(--ease), text-decoration-color 0.2s var(--ease);
    }
    .lede a:hover, .rel-body a:hover, .rel-link:hover { color: var(--text); text-decoration-color: var(--accent); }
    .jump { display: flex; flex-wrap: wrap; gap: 6px; margin: 28px 0 0; padding: 0; list-style: none; }
    .jump a {
      display: inline-flex; align-items: center; min-height: 32px; padding: 0 10px;
      border: 1px solid var(--line); border-radius: var(--radius-sm);
      font: 500 13px var(--mono); color: var(--text-2); text-decoration: none;
      transition: color 0.2s var(--ease), border-color 0.2s var(--ease);
    }
    .jump a:hover { color: var(--text); border-color: var(--text-3); }
    .jump li:first-child a { color: var(--accent); border-color: rgba(226, 97, 74, 0.4); background: var(--accent-soft); }

    .release {
      display: grid;
      grid-template-columns: minmax(0, 3fr) minmax(0, 9fr);
      gap: clamp(16px, 4vw, 56px);
      padding: 40px 0 44px;
      border-top: 1px solid var(--line);
      scroll-margin-top: 64px;
    }
    @media (max-width: 860px) { .release { grid-template-columns: minmax(0, 1fr); } }
    .rel-head { align-self: start; position: sticky; top: 88px; display: grid; gap: 4px; justify-items: start; }
    @media (max-width: 860px) { .rel-head { position: static; } }
    .rel-head h2 {
      position: relative;
      margin: 0;
      font: 400 clamp(34px, 3.6vw, 44px)/1 var(--serif);
      letter-spacing: -0.015em;
      font-variant-numeric: tabular-nums;
    }
    .self {
      margin-right: 10px;
      color: var(--text-3);
      text-decoration: none;
      transition: color 0.2s var(--ease);
    }
    .self:hover, .release:target .self { color: var(--accent); }
    .rel-head time { font: 13px var(--mono); color: var(--text-3); }
    .rel-link, .rel-note { margin-top: 6px; font-size: 14px; }
    .rel-note { color: var(--text-3); max-width: 16em; }
    .rel-body { min-width: 0; color: var(--text-2); font-size: 16px; }
    .rel-body h3 { margin: 26px 0 10px; font: 500 13px var(--mono); color: var(--accent); }
    .rel-body h3:first-child { margin-top: 6px; }
    .rel-body p { margin: 0 0 14px; max-width: 46em; text-wrap: pretty; }
    .rel-body ul { margin: 0; padding: 0 0 0 20px; max-width: 46em; }
    .rel-body li { margin: 0 0 10px; padding-left: 4px; text-wrap: pretty; }
    .rel-body li::marker { color: var(--text-3); }
    .rel-body li ul { margin-top: 8px; }
    .rel-body li li { margin-bottom: 6px; }
    .rel-body strong { color: var(--text); font-weight: 600; }
    .rel-body pre {
      margin: 0 0 14px; padding: 14px 16px; overflow-x: auto;
      background: #0d0c0b; border: 1px solid var(--line); border-radius: var(--radius-sm);
      font-size: 14px; line-height: 1.6; color: var(--text);
    }
    .rel-body pre code { padding: 0; border: 0; background: none; overflow-wrap: normal; }
    .rel-body code {
      font-size: 0.88em;
      padding: 1px 5px;
      border-radius: 4px;
      background: var(--bg-raised);
      border: 1px solid var(--line);
      color: var(--text);
      overflow-wrap: anywhere;
    }

    footer { margin-top: 40px; padding: 28px 0 40px; border-top: 1px solid var(--line); color: var(--text-3); font-size: 14px; }
    footer .wrap { display: flex; flex-wrap: wrap; gap: 12px 28px; justify-content: space-between; }
    footer p { margin: 0; }
    footer ul { display: flex; flex-wrap: wrap; gap: 6px 20px; list-style: none; margin: 0; padding: 0; }
    footer a { color: var(--text-2); text-decoration: none; transition: color 0.2s var(--ease); }
    footer a:hover { color: var(--text); }
"""

DROP = ('<svg viewBox="0 0 64 64" aria-hidden="true"><path d="M32 8c-8 11.5-15 20-15 '
        '28.5a15 15 0 0 0 30 0C47 28 40 19.5 32 8z" fill="#e2614a"/></svg>')


def page(markdown):
    releases, refs = parse(markdown)
    if not releases:
        raise SystemExit("changelog_page: no released versions found")
    seen = set()
    for r in releases:
        if r.version in seen:
            raise SystemExit(f"changelog_page: version {r.version} appears twice")
        seen.add(r.version)

    latest = releases[0].version
    desc = (f"What changed in each release of ink, the terminal markdown reader, "
            f"from 0.1 to {latest}.")
    jump = "\n".join(f'      <li><a href="#v{r.version}">{r.version}</a></li>' for r in releases)
    body = "\n".join(release_html(r, refs) for r in releases)
    url = SITE + "changelog.html"
    return f"""<!DOCTYPE html>
<html lang="en">
<head>
  <meta charset="UTF-8">
  <meta name="viewport" content="width=device-width, initial-scale=1">
  <title>Changelog: ink, a terminal markdown reader</title>
  <meta name="description" content="{esc(desc)}">
  <meta name="theme-color" content="#121110">
  <link rel="canonical" href="{url}">
  <link rel="icon" href="favicon.svg" type="image/svg+xml">
  <meta property="og:title" content="Changelog: ink">
  <meta property="og:description" content="{esc(desc)}">
  <meta property="og:type" content="website">
  <meta property="og:url" content="{url}">
  <meta property="og:image" content="{SITE}assets/og-image.png">
  <meta name="twitter:card" content="summary_large_image">
  <meta name="twitter:title" content="Changelog: ink">
  <meta name="twitter:description" content="{esc(desc)}">
  <meta name="twitter:image" content="{SITE}assets/og-image.png">
  <link rel="preconnect" href="https://fonts.googleapis.com">
  <link rel="preconnect" href="https://fonts.gstatic.com" crossorigin>
  <link href="https://fonts.googleapis.com/css2?family=Geist:wght@400;500;600&family=Geist+Mono:wght@400;500&family=Instrument+Serif&display=swap" rel="stylesheet">
  <style>{CSS}  </style>
</head>
<body>
<a class="skip" href="#main">Skip to content</a>

<header class="nav">
  <div class="wrap">
    <a class="brand" href="./" aria-label="ink home">
      {DROP}
      ink
    </a>
    <nav aria-label="Main">
      <ul>
        <li class="hide-sm"><a href="./#features">Features</a></li>
        <li class="hide-sm"><a href="./#docs">Docs</a></li>
        <li class="hide-sm"><a href="changelog.html" aria-current="page">Changelog</a></li>
        <li><a class="gh" href="{REPO}">GitHub <small>v{latest}</small></a></li>
      </ul>
    </nav>
  </div>
</header>

<main id="main">
  <div class="wrap intro">
    <p class="kicker">Changelog</p>
    <h1>What changed, release by release.</h1>
    <p class="lede">Every release of ink, newest first. Each one links to its GitHub release, where the binaries and checksums are. This page is built from <a href="{REPO}/blob/main/CHANGELOG.md">CHANGELOG.md</a>.</p>
    <ol class="jump" aria-label="Versions">
{jump}
    </ol>
  </div>

  <div class="wrap">
{body}
  </div>
</main>

<footer>
  <div class="wrap">
    <p>Made by <a href="https://github.com/borghei">borghei</a>. Free to use, not for sale.</p>
    <ul>
      <li><a href="{REPO}">GitHub</a></li>
      <li><a href="{REPO}/releases">Releases</a></li>
      <li><a href="https://crates.io/crates/ink-md">crates.io</a></li>
      <li><a href="changelog.html" aria-current="page">Changelog</a></li>
      <li><a href="{REPO}/blob/main/LICENSE">License</a></li>
      <li><a href="llms.txt">llms.txt</a></li>
    </ul>
  </div>
</footer>
</body>
</html>
"""


def main(argv):
    if len(argv) != 3:
        raise SystemExit("usage: changelog_page.py CHANGELOG.md OUT.html")
    with open(argv[1], encoding="utf-8") as f:
        markdown = f.read()
    with open(argv[2], "w", encoding="utf-8") as f:
        f.write(page(markdown))


if __name__ == "__main__":
    main(sys.argv)
