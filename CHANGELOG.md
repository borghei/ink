# Changelog

## 0.17.2 — 2026-12-19

### Changed
- **Large documents take less memory.** What ink keeps of a document once it is laid out is 25 to 42% smaller: 27 MB instead of 46 MB for a table of 20,000 rows, 13 MB instead of 20 MB for a list of 15,000 links. Colours are stored as values instead of text, and a link that spans several pieces of text is stored once.
- **For Rust code that uses `ink-md` as a library:** `SpanStyle::fg` and `bg` are now `Option<ColorSpec>`, and `link_url` and `footnote` are `Option<Arc<str>>`; all four were `Option<String>`. `highlight::token_color` returns `Option<ColorSpec>`. `theme::parse_color` turns a colour string into a `ColorSpec`.

### Fixed
- **A custom theme may spell `default` in any case for inline code in tables.** `code_bg = "Default"` left a hole in striped rows.

## 0.17.1 — 2026-12-18

### Fixed
- **`cat README.md | ink` takes keys on macOS.** The document showed, but every key was ignored, `q` included, and ink used a full CPU core until it was killed. The same went for any run with something other than the terminal on standard input.
- **`ink README.md &` followed by `fg` opens the reader.** On macOS it exited with `Interrupted system call`. The reader and the file browser now wait for the foreground before they touch the terminal.
- **Themes that follow the terminal notice a switch between light and dark.** `auto`, `github` and the row stripes of `terminal` kept the background ink found at startup. ink now asks again when you come back to its window, in terminals that report focus.
- **Picking `github` or `terminal` in the theme picker uses the real background.** Started in a theme with fixed colours, ink had never asked the terminal, and took it for dark.
- **ink no longer spins when the terminal cannot be read.** It retries for about a second, then exits and says why.

## 0.17.0 — 2026-12-18

### Added
- **The terminal's tab title names the document.** It read `ink` whatever was open. It now reads `README.md — ink` for the open tab and follows `Tab` / `Shift+Tab`, and the file browser shows its folder. A URL shows the last part of its path; standard input stays `ink`. Control characters in a file name never reach the terminal. The terminal's own title is saved on start and put back on exit and while `$EDITOR` runs.

### Changed
- **The `terminal` theme shades alternate table rows and popups.** They had no background, so rows ran together and popups blended into the page. ink now asks the terminal for its background colour and uses a shade slightly lighter on a dark background, slightly darker on a light one. Terminals with 256 colours get the nearest grey, and those with 16 get the palette's black or white. When nothing reports the background, there is no shade, as before. Restart ink after switching the terminal between light and dark. Thanks to @elementalvoid. (#71)

### Fixed
- **`ink --plain README.md &` prints instead of being suspended.** Asking the terminal for its background colour changes the terminal's mode, and the shell stops a background job that does that. ink no longer asks from the background.

### Security
- **serde_json 1.0.157** fixes RUSTSEC-2026-0649, RUSTSEC-2026-0650 and RUSTSEC-2026-0659.

## 0.16.0 — 2026-12-03

### Added
- **GitHub and VS Code themes.** `github-light` and `github-dark` draw markdown the way github.com does: Primer colours, headings in the text colour rather than one colour per level, GitHub's alert colours for `> [!NOTE]` and friends, and code highlighted with GitHub's own token colours. `github` follows the terminal background like `auto` does, picking `github-dark` or `github-light`; the picker shows and saves it as `github`, and `ink doctor` reports which one it chose. `vscode-dark` and `vscode-light` are VS Code's default Dark Modern and Light Modern, with headings and code in the Dark+ and Light+ token colours. The new code colours are also available to custom themes as `code_theme = "github-dark"` and the like. A custom theme file named after one of the new themes (`github.toml`, `vscode-dark.toml`, …) is now hidden by the built-in; rename it to keep using it.
- **Display math is laid out in two dimensions.** In `$$…$$` and ```` ```math ```` blocks, `\frac` stacks its numerator over a `─` bar over its denominator, `\sqrt` of more than one token is drawn as a radical (`╲╱`) with a bar over the radicand, `\sum`, `\prod`, `\lim`, `\max` and the other big operators take their limits above and below, `\binom` stacks in tall parentheses, and `\underbrace` / `\overbrace` draw a brace with their label. Cells of `aligned`, `cases` and matrices line up on their fraction bars. Inline math, scripts and `\tfrac` stay on one line; `\binom` inline reads `C(n,k)`. Thanks to @Oseenix. (#66)
- **A Nix flake.** `nix run github:borghei/ink -- README.md` tries ink without installing it, `nix profile add github:borghei/ink` installs it, and the flake's package and overlay work in NixOS and Home Manager configurations. See the [install guide](docs/install.md#nix). Thanks to @xuoe. (#64)
- **ink says what's new after an update.** The first time the reader opens after ink was updated, the status bar names the release's main changes, taken from this changelog, and links to its release notes on the changelog page of the website. A click on it opens them; any key, or ten seconds, puts the usual status bar back, and every key still does its usual job. It never blocks the reader, never touches the network, and stays quiet in `--plain` output, pipes, slides and subcommands. ink remembers the last version it ran as in a `last-version` file next to the config. `[behavior] update_notice = false` turns it off.
- **Library API:** `render::render_styled_document_with_search` draws straight from laid-out lines, converting only the ones on screen, and `render::styled_lines_to_ratatui_in` converts lines with a theme that is already resolved.

### Changed
- **Code-heavy documents open, resize and change theme much faster.** Every resize, sidebar toggle, theme-picker step and reload highlighted every code block again. Highlighted code is now kept between layouts, and on first load the blocks are highlighted on all cores. On a 700 KB document of code blocks a resize takes a tenth of the time (1.1 s to 0.1 s) and the first screen comes up four times sooner. A held key or a fast wheel also draws once for all the input waiting, not once per event.
- **Piping a document is up to 25× faster, and the reader uses about 30% less memory.** Output without colour no longer syntax-highlights code it prints uncoloured: a code-heavy document pipes in 40 ms instead of a second, a 2 MB mixed one in 0.18 s instead of 0.48 s. The reader no longer keeps a converted copy of the whole document for drawing, and builds the copy it searches only when you search, so a 9 MB document takes 950 MB instead of 1.36 GB.
- **`\mathbf`, `\boldsymbol` and `\bm` use mathematical bold letters** (`\mathbf{F}` → 𝐅) instead of dropping the bold. (#66)
- **`\partial` and `\nabla` bind to their operand:** `\partial N` reads `∂N`, not `∂ N`. (#66)
- **Wide mermaid diagrams can use the whole window**, as wide tables already could. A sequence diagram with many participants or long names needed more than the 120-column text column, so on a wide terminal it was listed message by message while the rest of the window sat empty. A top-level diagram that needs more room now takes it, up to the window's width, centred. Diagrams that fit the text column, an explicit `-w`/`--width`, slides, diagrams inside lists and quotes, and `--plain` output are unchanged. Thanks to @Oseenix. (#67)
- **The theme picker scrolls on a short terminal.** It now lists 14 themes, and on a window too short to show them all the selection could move out of sight.
- **Charts keep distinct colours when headings share one.** Mermaid pie slices and git-graph branches are coloured with the six heading colours. A theme that draws several heading levels in one colour, as the GitHub themes and some custom themes do, now gets its five alert colours and its h1 colour instead, so slices and branches stay apart.

### Fixed
- **Multi-line `$$ … $$` blocks whose lines start with `+`, `-` or `*` render as math.** Such lines were read as list items, so the formula broke into a bullet list and `\!` lost its backslash. A `$$` block spanning several lines is now treated as a block, as GitHub does; inside code blocks it is left alone. (#66)
- **Link hints say when a link has no letter.** Only `a` to `z` can label a link, so when more than 26 different links and footnotes were on screen, `f` silently left the rest out while a click still followed them. `f` now tells you how many have no letter, and you can click them or scroll so fewer are in view. (#65)
- **Large SVGs are scaled down to fit instead of cropped.** An SVG over 4096 units on a side was drawn at its natural size, so only its top-left corner showed, and a filter over the whole canvas could take half a minute and gigabytes of memory: a 100000-unit blur took 31 s and 5.2 GB, now 1.4 s and 370 MB.
- **Search highlights a Greek word ending in a capital sigma.** A query like `ΟΔΟΣ` found its line, but nothing on the line was highlighted, because the highlighter lowercased the final `Σ` to `ς` while the search lowercased it to `σ`.
- **The first definition of a footnote wins, as on GitHub.** When a document defined the same footnote twice, ink showed the last definition, in the text and in the popup, and the first was lost without a word.
- **Moving the mouse no longer closes the link hints.** With the hints up after `f`, nudging the mouse closed them. A move with no button held is now ignored, so it no longer redraws the screen either. Dragging to select works as before.

### Security
- **Remote images can't be pointed at your network by DNS.** With `--remote-images`, a host was checked for a private address, then resolved again to connect, so a DNS server could answer with a public address for the check and `127.0.0.1` for the connection. The client now refuses any private answer at the connection itself, on every redirect hop. NAT64, 6to4 and IPv4-compatible addresses are checked against the IPv4 address they carry, and benchmarking, multicast, site-local and other reserved ranges are refused too. Through a proxy, which resolves the host itself, images load as before.
- **Dependencies updated past two advisories:** `url` 2.5.9 (RUSTSEC-2026-0592, a stack overflow in `Url::origin` on nested `blob:` URLs, which ink never calls) and `quinn-udp` 0.5.16 (RUSTSEC-2026-0538). (#68)

### Docs
- **The website has a changelog page.** [borghei.github.io/ink/changelog.html](https://borghei.github.io/ink/changelog.html) lists every release, newest first, with a link to each one's GitHub release and its downloads. Every version has its own anchor (`#v0.16.0`), which is where the "what's new" notice points. The page is built from this file each time the site deploys, so it never falls behind.

## 0.15.0 — 2026-11-08

### Added
- **Footnotes open in a popup.** A footnote reference like `[^1]` was plain text that did nothing. Click it, or press `f` (footnotes get letters after the links, each with the start of its note), and the note opens in a box along the bottom of the window, without moving the document. `j`/`k`, the page keys and the wheel scroll a long note, `Y` copies it, any other key closes it. Code blocks and lists in a note keep their layout.
- **Library API:** `SpanStyle` has a `footnote` field naming the note a reference points to, and `LayoutResult` a `footnotes` list with each note laid out on its own.

### Changed
- **Wide tables can use the whole window.** The reader keeps text to 120 columns by default, and tables were held to that too, so on a wide terminal a table that needed 150 columns wrapped while 80 columns sat empty. A top-level table now takes the room it needs, up to the window's width, centred, and the text around it keeps its width. An explicit `-w`/`--width`, slides, tables inside lists and quotes, tables that would be shown as records anyway, and `--plain` output are unchanged.
- **Library API: `layout_document_with_source` takes a `wide_tables: Option<WideTables>`** argument at the end. Pass `None` for the old behaviour.

### Fixed
- **The last sections of a document can be current.** Near the end, short last sections can't scroll to the top of the window, and the section at the top was always taken as the one being read. So after `G`, `Y` copied an earlier section (often the whole document) while the last heading was on screen, and jumping to one of the last headings from the table of contents highlighted a different one. At the end of a document the last heading on screen now counts, and a heading you jump to (table of contents, `n`/`N`) stays current until you scroll.
- **Each `f` starts out following links.** Pressing `Y` in the link hints switched them to copying URLs, and the switch stuck: every later `f` copied instead of following until ink was restarted.
- **The mouse wheel no longer scrolls the sidebar under the link or code hints.** With hints showing, the wheel over the table of contents scrolled it underneath them. It now closes the hints, as the wheel over the document already did.

### Security
- **Bidi override characters are stripped.** A right-to-left override or a bidi isolate (U+202A–202E, U+2066–2069) in a document, written directly or as an entity like `&#8238;`, could make a line display in a different order than it reads, so a code block could look like one command and copy as another. They are removed from the screen and from everything copied to the clipboard, which also loses any terminal control bytes. Direction marks and zero-width joiners, which right-to-left scripts and emoji need, are kept.

### Internal
- Which popup is open is one value instead of a flag per popup, so the key handling, the wheel and the drawing can't disagree about it.

## 0.14.0 — 2026-11-08

### Added
- **`gg` goes to the top.** Like `Home`, it jumps to the top of the document, as in vim. Thanks to @marcelmanz. (#46)
- **Mermaid git graphs are drawn.** `gitGraph` blocks used to show their source. Commits run top to bottom with a lane per branch, like `git log --graph`: `├─┐ develop` where a branch starts, `●─┘ merge develop` where it comes back, with commit messages, ids and tags beside them and highlight and reverse commits marked. A finished branch's lane is reused. When there are too many branches for the width, the history is listed instead. Mermaid's random commit ids are not shown.
- **Mermaid user journeys are drawn.** `journey` blocks used to show their source. Each task is a row under its section with its score as a bar and a number (`Make tea  █████ 5  Me`), coloured from bad to good, and the actors beside it. When the actors don't fit they are listed once at the end, and when a task's name has no room it goes on its own line.
- **Mermaid timelines are drawn.** `timeline` blocks used to show their source. Each period is listed with its events beside it (`2004 ┬─ Facebook` / `└─ Google`), under its section's name. Long events wrap under their own text, and when a period's name is too long for a column the events hang below it instead. `<br>` in a label starts a new line.

### Changed
- **Wide tables wrap where there is room.** A table too wide for the window used to shrink every column by the same share, so short columns broke mid-word (`timeo`/`ut`) and numbers split into what looked like two (`1,204` over `.50`). Now each column keeps at least its longest word, numeric columns keep their full width, and the spare room goes to the long columns. A table that can't fit even that way is shown one row at a time as `Header  value` lines, as very narrow tables already were. Long URLs and paths in cells break after a `/ ? & = _ - .` instead of anywhere. Every line of a header that wraps is bold, not just the first.

### Fixed
- **Pie charts have a right border.** The frame was open on the right, and slices 7 and 8 reused the colours of slices 1 and 4 in most themes. Slices now take the six heading colours in turn, which stay distinct in 16-colour terminals too, and the frame fits the chart.

## 0.13.0 — 2026-10-23

### Added
- **Sequence diagrams are drawn, not listed.** Mermaid `sequenceDiagram` blocks now render as a diagram: participant boxes and lifelines, solid and dotted messages with every arrow head mermaid has, messages to self, `autonumber`, notes beside or over participants, activations, and `loop`, `alt`/`else`, `opt`, `par`, `critical`, `break` and `rect` drawn as frames that nest. When a diagram is too wide for the terminal it falls back to a list, which now shows dotted replies and every arrow type instead of drawing them all the same. (#42)

### Fixed
- **Shift+Tab switches to the previous tab.** It did nothing in real terminals. A `shift-tab` binding in the config file works now too. (#43)
- **Resizing the window while help, link hints or the theme picker is open** lays the document out for the new width. It used to keep the old width until the next resize. (#43)

### Internal
- The reader's main loop was split up: its state lives in one struct and each part (input, drawing, resizing, file watching) has its own method. Nothing changes for users; 14 new end-to-end tests pin the reader's behaviour. (#41)

## 0.12.0 — 2026-10-23

### Added
- **`width = "full"` in the config file.** The config file's `width` takes the same keywords as `--width` (`narrow`, `wide`, `full`) as well as a column count. Before, only a number worked.

### Changed
- **Wide terminals use the width you ask for.** In the reader, `-w full` and column counts above 120 were still held to 120 columns. Now `-w N` is honoured up to the width of the document pane, and `-w full` fills the pane with a 2-column margin. With no width set, text still stops at 120 columns, and `--plain` output is unchanged. A config `width` above 120 widens the reader too. Thanks to @narma. (#34)
- **Richer code highlighting in the `terminal` theme.** Only a function's name is coloured now, not the whole call. Parameters, shell flags, JSON and YAML keys, CSS colours and values, Rust macros and diff headers get their own palette colours. Thanks to @feraxhp. (#33)
- **Library API: `Args.width` is now `ink_md::Width`** (`Auto`, `Columns(n)` or `Full`) instead of `Option<u16>`, and `Args` implements `Default`. Build it with `Args { width: Width::Columns(80), ..Default::default() }` so fields added later don't break your code. (#37)

### Fixed
- **Links and inline styles work inside table cells.** Cells were flattened to plain text, so a link in a table (like the docs table in ink's own README) wasn't clickable, the `f` link hints skipped it, and bold, italic, strikethrough and inline code lost their styling. Cells now render inline markup as paragraphs do: links are clickable, show up in `f` and keep their target when wrapped. Emoji shortcodes, footnote references, inline images and inline HTML in a cell render too, instead of being dropped. Cells without markup look the same as before. (#35)
- **The table of contents stays as you left it when you follow a link.** Following a link, or going back and forward, reopened a sidebar you had closed (or closed one you had opened) and laid the text out for the wrong width. (#38)

## 0.11.2 — 2026-10-23

### Security
- **TLS and HTTP dependencies updated** (rustls 0.23.46, rustls-webpki 0.103.16, webpki-roots 1.0.11): fixes RUSTSEC-2026-0346 to 0349, 0381 and 0382, including acceptance of distrusted certificate intermediates. These only matter when ink fetches remote images or a URL. quinn-proto (RUSTSEC-2026-0338 to 0342) is updated in the lockfile too, though ink never compiles it, and the lru unsoundness warning and a yanked chacha20 release are cleared.

## 0.11.1 — 2026-10-04

### Fixed
- **Inline code in table cells no longer shows its backticks.** `` `GET /sync` `` in a cell printed with the markdown backticks around it; it now shows just the code, as inline code does everywhere else.

### Changed
- **Shorter README, fuller docs.** The README is now a quick tour: the main features, install, a quick start and links. The detail moved to focused pages under `docs/`: install, features, themes and color, configuration and keybindings, command line, and troubleshooting. The themes page adds a complete custom-theme template, and the configuration page lists every keybinding action name.
- **New website.** [borghei.github.io/ink](https://borghei.github.io/ink/) is redesigned around fresh recordings of the current release: a demo you can pause, install commands with copy buttons, screenshots of diagrams, the table of contents, the theme picker and the terminal theme on light and dark terminals, and links into the docs. It also gets a favicon, a 404 page and a new social preview image.

## 0.11.0 — 2026-10-03

### Added
- **`terminal` theme: use your terminal's colours.** A new built-in theme drawn only with the terminal's 16 palette colours and its default foreground, with no background of its own and code highlighted from the palette as well — so ink matches your terminal scheme on light and dark backgrounds without switching themes. Custom themes can do the same: any color may be `ansi:<name>` (`ansi:blue`, `ansi:bright-black`, `ansi:0`–`ansi:15`) or `default`, and `code_theme = "ansi"` highlights code with the palette. (#29)

### Fixed
- **Pie chart labels longer than 12 columns no longer push their bar out of line.** The label column now fits the widest label, measured in display columns, and long labels are cut with `…` only when the chart is too narrow. (#30)

## 0.10.0 — 2026-10-01

### Added
- **Mermaid diagrams are laid out, not listed.** Flowcharts used to print as a list of edges; they now draw each node once as a box, with routed edges, arrowheads, edge labels, node shapes and subgraph frames, in every direction (TD, BT, LR, RL). State, class and ER diagrams, which printed as raw source, use the same layout. Gantt charts get a scaled time axis, mindmaps draw as a tree, and unsupported diagram types show their source in a titled box. (#26)
- **Interactive table of contents.** `o` moves focus into the sidebar: move with `j`/`k`, jump with Enter, fold subtrees with `h`/`l`, filter headings with `/`. A click on a row jumps to it. (#24)
- **Clickable links.** With mouse capture on, clicking a link follows it; dragging still selects. (#24)
- **Open in your editor.** `e` opens the current file in `$VISUAL`/`$EDITOR` at the section you are reading and reloads it when the editor exits. On Windows, editors installed as `.cmd` shims (VS Code, Cursor) are found. (#24, #27)
- **Math renders as Unicode.** `$…$`, `$$…$$` and ```` ```math ```` blocks show Greek letters, operators, fractions, roots, sub/superscripts, matrices and `cases` instead of raw LaTeX. Prices like "$5 and $10" are left alone. (#25)
- **Table column alignment.** `:--`, `--:` and `:-:` are honoured. (#25)
- **More markdown.** Definition lists, callouts with custom titles (`> [!NOTE] Title`, including Obsidian types), and `<sub>`/`<sup>` as real sub/superscripts for short plain text (`H<sub>2</sub>O` → H₂O). (#25, #27)
- **Frontmatter box.** With `--frontmatter`, YAML, TOML and JSON frontmatter render as a key/value box instead of being parsed as markdown. A leading JSON object is only treated as frontmatter in that mode and when markdown follows it; otherwise it is shown as written. (#25, #27)
- **`--line-range START:END`** renders only those source lines in `--plain`, `bat`-style, keeping code fences intact when a range cuts through one. (#25, #27)

### Changed
- Enter follows the first followable link anywhere on screen, web and mail links included; it used to look only at the top few lines and only at local links. (#24)
- A paragraph followed by a line starting `: ` is now a definition list, and ```` ```math ```` blocks render as math rather than a code box. (#25)
- The table of contents highlights the heading `n`/`N` jumped to and scrolls to keep it visible. (#24)

### Fixed
- **A hung-up terminal no longer leaves ink spinning at 100% CPU.** Closing an SSH session or killing tmux left the process running forever; it now exits. (#24)
- crates.io and the Homebrew tap are published by the release workflow again, through crates.io Trusted Publishing and a tap-scoped deploy key, instead of by hand. (#23)

## 0.9.0 — 2026-10-01

### Added
- **More platforms.** Static musl builds for x86_64, ARM64 and ARMv7 — Alpine, Debian 11, Ubuntu 20.04, RHEL 8, NixOS, containers and 32-bit Raspberry Pi — and a native Windows ARM64 build. The Windows binaries no longer need the Visual C++ runtime. (#19)
- **Smarter installers.** `install.sh` picks the right binary for your libc and CPU, supports `INK_VERSION` pinning, works with `wget`, and no longer depends on the rate-limited GitHub API. New `install.ps1` for Windows. (#19)
- **Man page and shell completions** ship in the `.deb`/`.rpm` and in new `.tar.gz`/`.zip` release archives. Release assets carry a build-provenance attestation (`gh attestation verify`). (#19)
- **`--color auto|always|never`.** Piped `--plain` output is clean text by default, `ink file.md | cat` prints the document instead of failing, and `ink -` reads stdin. Previews that want colour in a pipe (fzf, `less -R`) pass `--color=always`. (#17)
- **Anchor links.** `#heading` and `file.md#heading` jump to the heading, as do `[[page#section]]` and `[[#section]]` wikilinks, and every followed link goes into back/forward history with its scroll position. A link that cannot be followed now says so. (#16, #21)
- **Light/dark auto-detection** by asking the terminal for its background colour, so light-profile terminals get a light theme without configuration. (#20)
- **`--ascii` mode and a 16-colour tier** for the Linux console, legacy console fonts and screen readers; both switch on automatically where needed. With `--color=never` or `NO_COLOR` the reader uses no colour at all. (#20)
- **`--no-mouse`** leaves the mouse to the terminal for one session, and the file browser now honours `mouse_capture`. (#20)
- **`ink doctor` reports the whole environment** — colour, theme, clipboard, input, config and multiplexer facts, with home paths and session values redacted. (#20)

### Fixed
- **Every key acted twice on Windows.** Key-release events are now ignored. (#16)
- **Hard line breaks glued words together** (`hard⏎break` rendered as `hardbreak`); they now start a new line, in tables too. (#18)
- **HTML blocks no longer lose text or print raw tags.** Headings, links, images, `<details>`, `<kbd>`, `<br>` and entities render; comments are dropped. A GitHub-style centered README header now reads as a title. (#18)
- **Wikilinks inside code are left untouched**, and targets with spaces or parentheses work. (#18)
- **The terminal is restored after SIGTERM, SIGHUP and SIGINT** instead of being left in raw mode. (#16)
- **The file browser no longer hangs on symlink loops.** (#16)
- **Config and flag errors are reported.** A bad line in `config.toml` prints a warning and the rest still applies; invalid `--width`, `--spacing` and `--image-protocol` values are errors. (#17)
- **Copying non-ASCII text works on Windows and WSL**; Termux and GNU screen clipboards are supported. (#20)
- **No startup stall** in Apple Terminal or on the Linux console, where the image-protocol probe is now skipped. (#20)

### Security
- **Deeply nested documents can no longer crash ink** with a stack overflow; a 20 KB file used to. (#18)
- **Image decode limits** stop decompression bombs: a document with six hostile inline images went from 2.2 GB of memory to 34 MB. Tall screenshots and large photos still decode. (#17, #21)
- **`ink outline` and `ink diff` no longer pass escape sequences** from the document to the terminal. (#17)

### Changed
- `NO_COLOR` now also drops bold and underline in `--plain`.
- The unused C regex dependency (oniguruma) is gone; syntax highlighting runs on the pure-Rust engine.
- The minimum supported Rust version is declared as 1.90.

## 0.8.0 — 2026-10-01

### Added
- **Link-hint mode shows each link's text next to its URL.** The `f` popup used to list bare URLs, which made it hard to tell which letter belonged to which link in the document. Each row now reads letter, link text, URL. Text that wraps across lines is joined back together; autolinks and `mailto:` addresses still show the URL once. The popup grows up to 100 columns to fit, and shortens the text before the URL when a row is too long. `Y` (copy URL) uses the same rows. (#8, #13)
- **`$XDG_CONFIG_HOME` is honored on every platform.** When it is set to an absolute path, ink reads `$XDG_CONFIG_HOME/ink/config.toml` and loads custom themes from `$XDG_CONFIG_HOME/ink/themes/` — so macOS users who keep dotfiles under `~/.config` no longer need `~/Library/Application Support`. Unset, empty, or relative values fall back to the platform default, exactly as before, and an existing config in the platform folder stays in use until `$XDG_CONFIG_HOME/ink` exists, so upgrading never orphans it. `ink config path` prints whichever location is in effect. (#5, #11)
- **Conda and Pixi install instructions**, for the community-maintained conda-forge package: `conda install -c conda-forge ink-md` or `pixi global install ink-md`. Thanks to @mariusrueve. (#9)

### Fixed
- **Linux binaries run on Ubuntu 22.04 LTS again.** Release builds had moved to a runner with glibc 2.39, so the binary, the `.deb`/`.rpm`, and Homebrew on Linux all failed on 22.04 with `GLIBC_2.39 not found`. Linux builds are now pinned to a glibc 2.35 baseline (Ubuntu 22.04, Debian 12 and newer), and the release fails if a binary ever needs a newer glibc. (#6, #10)

### Security
- **rustls 0.23.45** (RUSTSEC-2026-0285): the previous version accepted TLS 1.3 handshake messages across encryption-level boundaries. Affects remote fetching only. (#14)

### Docs
- README gained a Contributors section. (#12)

## 0.7.0 — 2026-08-14

### Added
- **Text selection and clipboard copy.** ink captures the mouse for wheel-scroll, which meant the terminal's own selection was unavailable; it now does the job itself:
  - `v` starts a character-wise selection, `V` a line-wise one. `h j k l`/arrows, `w`/`b`, `0`/`$`, `g`/`G`, and `Ctrl+d`/`Ctrl+u` move the cursor end, the view follows it, `y` copies, `Esc` cancels. Selection edges are measured in terminal cells and snap to grapheme boundaries, so a wide CJK glyph or a ZWJ emoji is never cut in half.
  - Mouse drag selects and copies on release; double-click takes the word under the pointer, triple-click the line.
  - `c` labels every code block on screen and copies the one you pick — the block's raw source, with none of the box borders, syntax escapes, or margin that surround it on screen.
  - `Y` copies the markdown source of the section you are reading, down to the next heading of the same or higher level. Inside link-hint mode (`f`), `Y` flips the labels from "open this link" to "copy this URL".
  - Copies go out over **OSC 52** (works across SSH, wrapped for tmux) *and* through a native helper (`pbcopy`, `wl-copy`, `xclip`, `xsel`, `clip.exe`) when one is on `PATH`. No new dependencies. `[behavior] clipboard = "auto" | "osc52" | "native" | "off"` narrows or disables it.
  - New action IDs `select_mode`, `select_line_mode`, `copy_code`, and `copy_section` are rebindable like any other; visual-mode motions themselves are a fixed table, as with search and slides.
  - Themes gained `selection_bg` / `selection_fg`. Both are optional — a theme file written before this release still loads and derives a legible selection from its existing colors.

### Fixed
- **Heading text is stripped of terminal control bytes where it is recorded**, not only where it is drawn as a line. A heading carrying an ESC byte reached the TOC sidebar unfiltered before; it now goes through the same sanitizer as body text, which also covers the new "copied section" status line. Fence info strings get the same treatment.

## 0.6.7 — 2026-07-26

### Added
- **`ink doctor`** — an image-rendering diagnostic report: ink version, platform, terminal identity (session IDs redacted), the live graphics-protocol negotiation (what the terminal claimed vs. what ink will use, with overrides called out), and SVG/PNG decoder self-tests. `ink doctor --save ink-doctor.txt` writes the report to a file. Terminal graphics support varies wildly between emulators; when images misbehave, this output usually pinpoints the cause immediately.
- **"Image rendering problem" GitHub issue form** that asks for the `ink doctor` output, the terminal + version, and the `--image-protocol halfblocks` result — the three facts that diagnose nearly every image report.
- **README "Troubleshooting images" section** with the 4-step ladder: half-blocks test → protocol override → `ink doctor` → file the issue.

### Removed
- Stale in-repo `packaging/scoop/ink.json` seed (pinned at 0.2.1 with a placeholder hash); the live Scoop manifest is the `borghei/scoop-bucket` repo.

## 0.6.6 — 2026-07-26

### Fixed
- **Images render on iTerm2 again.** iTerm2 3.5+ answers the kitty graphics query, so protocol auto-detection picked kitty — but iTerm2's kitty implementation lacks the unicode-placeholder mechanism the renderer relies on, so every image painted as a silent blank block (found by verifying pixels on a real desktop, not in CI). When running under iTerm (`TERM_PROGRAM`/`LC_TERMINAL`), auto-detection now prefers iTerm2's native inline-image protocol, which works. An explicit `--image-protocol kitty` still forces kitty. Also added `examples/probe_graphics.rs` to print what the terminal negotiation picks.
- **`.svgz` gets `currentColor` theming too** — the gzip layer is now decompressed (with a decompression-bomb cap) before the theme color is injected, so gzipped monochrome icons follow the theme like plain `.svg`.
- **A broken or unknown `--theme` warns on stderr** ("falling back to 'dark'") instead of silently ignoring the request.
- **Percent-encoded binary `data:` URIs decode** — the payload decoder is byte-level now, so a percent-encoded PNG works, not just UTF-8 SVG text.

### Docs
- README documents the security model (untrusted-input handling, why local image paths are safe to read, remote images opt-in) and warns Windows authors that markdown eats `\.` in paths like `C:\pics\.cache\x.png` — use forward slashes.

## 0.6.5 — 2026-07-26

A systematic bug hunt across the whole codebase: five parallel audits (Unicode/width, hand-rolled scanners, image pipeline, app state, CLI/plain) followed by fixes for everything found. 30+ fixes; every one carries a regression test.

### Fixed — crashes and data loss
- **`ink --plain … | head` no longer panics on the closed pipe.** It exits 0 quietly — fzf previews and `git` textconv (the workflows the README recommends) got a broken-pipe panic and exit 101 before.
- **A document starting with a `---` thematic break no longer loses its first section.** The frontmatter stripper matched any later `---` (even mid-`-----`); it now requires a real `---` opener, a `---`/`...` closer on its own line, and at least one YAML-ish `key:` line in between.
- **Stale scroll offsets can no longer blank the viewport or crash link-mode.** After any re-layout (resize, nav-back into a shrunk file) the restored offset is clamped; previously widening the window after `G` left an out-of-range offset that blanked the screen, made upward scrolling appear dead, and made `f` panic on an inverted slice.
- **Documents beyond 65,535 rendered lines are fully reachable.** Scroll state was `u16` and wrapped: `G` landed ~6% in, the rest was unreachable, and a watch reload yanked the reader to the wrong position. All line arithmetic is `usize` now.

### Fixed — rendering
- **Emoji and ZWJ clusters no longer blow the line width.** Width accounting was per-`char` while rendering is per-cluster: a row of `⚠️` rendered 76 columns into a 40-column budget, and code-block borders jutted past the box. Wrapping, code blocks, and table labels now measure grapheme clusters (`unicode-segmentation`), and clusters are never split.
- **Tab characters in code blocks.** Tabs expand at 4-column stops; previously `--plain` counted them 1 wide (blown borders) and the TUI dropped them entirely (tab-indented Go/Makefile code lost all indentation).
- **Transposed-table labels** with emoji fit their column exactly instead of overflowing by up to 14 columns; table cell hard-breaking had the same per-char bug.
- **Mermaid box borders** are sized by display width, not byte length (CJK titles skewed the top border).
- **Bare-URL trailing punctuation** stays in the text ("see https://x.test/foo." kept its period as prose instead of deleting it).
- **Transparent image regions no longer render as black boxes.** Half-block cells are opaque, so transparency is composited over the theme background; on light themes every transparent SVG/logo sat in a black rectangle.
- **SVG `currentColor` follows the theme.** Monochrome icons resolved to SVG's black default — invisible on dark terminals. An SVG that sets its own `color` keeps it; theme switches re-rasterize.
- **Graphics-mode images are no longer squeezed** by subtracting the centering margin twice — `--width narrow` on a wide terminal rendered screenshots as a 1×1-cell dot.
- **A failed graphics encode shows a notice** in the reserved rows instead of a silent 30-row blank hole.

### Fixed — scanners
- **Wikilink fence tracking no longer inverts.** A ``` shown inside a `~~~` block flipped the scanner's state: it rewrote wikilinks *inside* code samples and skipped real ones after. Fences now track their char and length per CommonMark. Double-backtick code spans (` ``…`` `) are also respected, and output no longer gains a trailing newline.
- **HTML attribute scanning is quote-aware.** `<img alt="pass src=here …" src="diagram.png">` loaded `here`; a `>` inside a quoted value truncated the tag (dropping the image entirely) and could corrupt SVG `currentColor` injection. A real per-character attribute scanner replaces the substring matching.
- **`--slides` no longer shows YAML frontmatter as slide 1**, and a setext `---` heading underline no longer splits the deck mid-heading.
- **`--slides --watch`: saving the file re-splits the deck.** Previously the whole document replaced the current slide and the deck never regained its shape.

### Fixed — behavior
- **Opening the TOC re-lays out the document** for the narrower area instead of truncating ~30 columns off every line until the next resize.
- **Search state stays consistent.** Matches recompute on tab switches and re-layouts (highlights previously pointed at another tab's line numbers; the first `q` got swallowed by a phantom search). Match counting and highlighting now use the same per-span scan and the same lowercasing, so `[1/1]` always corresponds to something visibly highlighted.
- **Resize is debounced (80 ms).** Dragging the terminal edge fired a full re-layout — including a deep copy and re-encode of every graphics image — per event.
- **The image cache checks the cache before doing I/O.** Every re-layout re-read every image file from disk, and with `--remote-images` re-downloaded every remote image synchronously per resize tick. Failures are cached too (no more repeating 10s network stalls), and the cache is bounded (64 entries) instead of growing without limit across theme switches and watch reloads.
- **`ink --plain a.md b.md` renders every file**, not silently just the first.
- **`ink --plain docs/` fails with a clear error** instead of launching the interactive browser into the pipe.
- **Config keys `spacing`, `toc`, and `frontmatter` now apply.** They were parsed — and written by `ink config init` — but never read.
- **CJK-aware word counts.** A Chinese document reported "Words: 1, ~1 min"; Han and kana characters now count individually.
- `sanitize_url` no longer lets a leading-space `" javascript:…"` URL through as scheme-less.

## 0.6.4 — 2026-07-26

Packaging only — the renderer is byte-for-byte 0.6.3.

### Packaging ([#4](https://github.com/borghei/ink/issues/4))
- **`.deb` and `.rpm` packages** (amd64 + arm64) are now built and attached to every release, covered by `SHA256SUMS` — `sudo apt install ./ink-md_*.deb` / `sudo dnf install ./ink-md-*.rpm`. They install `ink` to `/usr/bin` and uninstall cleanly.
- **crates.io is published automatically on release** (it had been stale at 0.2.1 while binaries reached 0.6.x), so `cargo install ink-md` and `mise use cargo:ink-md` track releases again.
- **`cargo binstall ink-md`** now fetches the prebuilt binary instead of compiling.
- **`install.sh` accepts `INK_INSTALL_DIR`** — set `INK_INSTALL_DIR="$HOME/.local/bin"` to install without `sudo`.
- README documents all install paths, including `mise` (`cargo:` and `ubi:` backends).

## 0.6.3 — 2026-07-26

Also carries the 0.6.2 robustness fixes below: 0.6.2 was tagged in the source
tree but never published, so this is the first build to ship them.

### Fixed
- **Images referenced by absolute path now render** ([#3](https://github.com/borghei/ink/issues/3) follow-up). The 0.6.1 SVG fix never got a chance to run for the reported document: `![](/tmp/sample.svg)` is an absolute path, and the image loader rejected every absolute path (and every relative path escaping the document's directory) before reading a single byte — which is also why a PNG referenced the same way didn't show. Local images now load from any readable path, like kitty's `icat`. This is display-only and safe: image bytes must decode and only ever reach the screen as pixels, never as text, and remote fetching stays opt-in via `--remote-images`.
- **The same root cause, fixed everywhere it appeared:**
  - Percent-encoded destinations resolve: `![](my%20pic.png)` finds `my pic.png` (the encoding Obsidian/Notion exports and standard markdown produce). Applies to images and followed links; a file literally named with `%` still wins.
  - `file://` image URLs load as local paths instead of silently failing.
  - Following a `.md` link works for absolute and out-of-tree paths, matching the image policy.
- **Failed images now say why.** A missing file shows `🖼 … (image not found)`, an undecodable one `(cannot decode image)`, instead of a bare placeholder indistinguishable from a rendering bug — the reason #3 took two rounds to diagnose.

### Added
- **Linked images render.** `[![alt](shot.png)](https://…)` — the badge/linked-screenshot pattern — now renders the image as a block; the caption carries the link so hint-mode and open still reach it.
- **Image galleries render.** A paragraph holding several images in a row renders each one, instead of degrading all of them to inline placeholders.
- **Raw HTML `<img>` renders.** `<p align="center"><img src="logo.png" …></p>` — the README way to size/center a logo — now shows the image (alt text as caption) instead of dim raw markup. A mid-sentence inline `<img>` shows the standard `🖼` placeholder instead of vanishing.
- **`data:` URI images render.** Base64 or percent-encoded payloads, as produced by notebook and HTML exports.
- **`~/pics/x.png` resolves** to the home directory, for images and followed links.
- **`pic.png?raw=true` / `pic.png#gh-light-mode-only` resolve.** GitHub-habit query/fragment suffixes are stripped as a fallback; a file literally named with the suffix still wins.
- **EXIF orientation is honored.** Phone photos no longer render sideways.
- **SVGs with embedded raster images render** (resvg's `raster-images` feature was off, leaving `<image href="…">` elements blank; relative hrefs now resolve against the SVG's own directory).

## 0.6.2 — 2026-07-24

### Fixed (robustness)
- **Searching no longer crashes on text whose case mapping changes length.** Match highlighting located matches in a lowercased copy of each line but applied those byte offsets to the original text. Unicode lowercasing isn't length-preserving — `İ` (U+0130) is two bytes and lowercases to three — so the offsets drifted and could land mid-character. Searching `i` in a document containing `İstanbul` aborted the process. Because release builds use `panic = "abort"`, the terminal-restore path was skipped too, leaving the shell in raw mode inside the alternate screen. Offsets are now mapped back to the source string explicitly.
- **A panic can no longer leave the terminal unusable.** Raw mode and the alternate screen are now torn down from a panic hook before the message is printed, so an unexpected failure produces a readable error instead of a wrecked terminal. Applies to both the document viewer and the file browser.
- **Malformed theme colors fall back instead of panicking.** The hex-color guard measured byte length, so a six-byte string of multi-byte characters (`€€`) passed the check and then split a character while slicing. Non-ASCII color values now fall back to the default gray.

## 0.6.1 — 2026-07-24

### Fixed
- **SVG images now render** ([#3](https://github.com/borghei/ink/issues/3)). SVGs are vector documents the raster decoder can't read, so they silently fell back to a placeholder. They're now rasterized with resvg (SVG text and gzipped `.svgz` included) and flow through the same pipeline as every other image — graphics protocols and half-blocks alike. SVGs are detected by extension or content sniffing, so an SVG served without an extension works too.

### Added
- **More raster formats.** Inline images now also decode TIFF, ICO, TGA, QOI, PNM (PBM/PGM/PPM/PAM), Radiance HDR, OpenEXR, and farbfeld, alongside the existing PNG, JPEG, GIF, WebP, and BMP.

## 0.6.0 — 2026-07-21

### Added
- **True inline images via terminal graphics protocols.** On terminals that support them, images now render as real pixels using the Kitty graphics protocol, iTerm2 inline images, or Sixel — auto-detected at startup. Terminals without a graphics protocol keep the universal Unicode half-block rendering, so nothing changes there.
  - Images scroll with the document and clip cleanly at the viewport edges.
  - New `--image-protocol <auto|kitty|iterm2|sixel|halfblocks>` flag (default `auto`). Force `halfblocks` for the previous behavior everywhere, or pin a specific protocol.
  - Detection is skipped for `--plain`, `--no-images`, and when `halfblocks` is forced; it never runs off a TTY and falls back safely on any non-graphics terminal.

## 0.5.2 — 2026-07-21

### CI
- The release workflow's Homebrew tap bump is now non-blocking: if the tap token is missing or expired, the bump fails on its own but no longer marks the whole release run as failed (the binaries and checksums have already published). No user-facing changes to `ink` itself.

## 0.5.1 — 2026-07-21

### Fixed (rendering)
- **Nothing overflows the render width anymore.** Long code lines, long headings, and long unbreakable tokens (URLs, long identifiers) now wrap or hard-break to fit instead of spilling past the edge (and, in the TUI, being silently clipped). Every block type is verified to stay within the width from 40 columns up.
- **Code blocks are now a proper closed box.** Long lines wrap inside the frame and a right border is drawn on every row (previously the box had top and bottom borders but no right side, and long lines shot past it). Code blocks also match the paragraph width instead of being capped at 80.
- **The left margin is now reserved from the width budget.** `ink --plain --width N` produces exactly N columns (was N+2), and an explicit `--width` wider than the terminal no longer overflows.
- **Inline code spacing.** `` `code` `` no longer renders with a doubled leading space and a stray space before following punctuation.
- **Footnote definitions** render the label and text on one line (`[^1]: text`) instead of splitting them across two lines.
- Removed stray blank/indented lines after nested list items and the trailing empty bar line after blockquotes and admonitions; consecutive admonitions and a following block now have proper spacing.
- Raw HTML blocks (e.g. centered `<img>` headers) wrap to the width instead of overflowing.

### Added
- **Responsive tables.** A table too wide to fit the terminal — even after shrinking columns — now falls back to a stacked key/value layout (like `psql -x`): each row becomes a record of `Header  value` lines with wrapped values, separated by a thin rule. This always fits any width and stays readable, instead of a grid that overflows and gets clipped. Tables that fit still render as the usual bordered grid.

### Internal
- `--plain` output coalesces adjacent same-styled spans, so multi-word runs stay contiguous (greppable) and emit far fewer escape sequences.
- Added a width-compliance regression test asserting no laid-out line exceeds the target width across widths 40–100.

## 0.5.0 — 2026-07-21

A large release focused on security hardening, a performance overhaul, and closing the feature gap with other terminal markdown tools.

### Security
- **Terminal escape-sequence injection fixed.** Untrusted markdown could embed raw ANSI/OSC escape bytes (in text or code blocks) that reached the terminal verbatim — able to rewrite the window title, move the cursor, or spoof hyperlinks. This mattered most in `--plain`, which the docs promote as an fzf preview and git diff pager for arbitrary files. All rendered text is now stripped of control bytes (ESC, C0, C1, DEL) as a final layout pass covering both the TUI and `--plain` outputs.
- **OSC 8 hyperlink injection fixed.** Link destinations are validated: only `http`, `https`, `mailto`, and relative paths are emitted; `javascript:`, `file:`, `data:`, and any URL containing control bytes are dropped.
- **Remote images are now opt-in.** By default a remote image shows a placeholder; pass `--remote-images` to load them. Auto-fetching images from untrusted documents was an SSRF and tracking-pixel vector. When enabled, requests to loopback / private / link-local / cloud-metadata addresses are refused (re-checked on every redirect hop) and capped at 20 MB.
- **URL document fetches** now enforce a 10s timeout, connection timeout, redirect limit, and a 10 MB size cap (previously unbounded — a slow or huge URL could hang or OOM ink).
- **Path traversal fixed.** Relative image and link targets are resolved with symlink canonicalization and contained to the document's directory tree; absolute paths are rejected. Local image reads are size-capped.
- **Supply chain:** `install.sh` now verifies the downloaded binary against a published `SHA256SUMS` manifest before installing; the release workflow generates and uploads it. CI runs `cargo audit` on every push, and all advisory-affected transitive dependencies were updated to patched versions.

### Performance
- Syntax-highlighting assets (syntect syntax + theme sets) load once for the process instead of on every render rebuild — cuts a large constant off startup, window resize, theme switching, and `--watch` reloads.
- The reader is now event-driven: it redraws only when something changes. An idle document consumes effectively no CPU (previously it redrew ~20×/second).
- Large-document scrolling is now virtualized — only the on-screen lines are processed per frame, instead of cloning the entire document every frame. A 5,000-line document scrolls without lag.
- The theme is resolved once per frame rather than several times; the table of contents is built from exact heading positions recorded during layout (also fixing duplicate headings jumping to the wrong place); search caches lowercased line text; decoded images are cached; and only the visible tab rebuilds on resize/theme change.

### Added
- **Presentation mode (`--slides`) is now implemented.** Splits the document on top-level `---` rules (ignoring `---` inside code fences) into slides; navigate with ←/→/Space, with a slide counter in the status bar. Previously the flag was accepted but did nothing.
- **Help overlay.** Press `?` in the viewer for a popup of the active keybindings.
- **Open links from the keyboard.** Press `f` to label every link on screen; press its letter to open web/mail links in your browser or follow a relative `.md` link in place. (Previously `Enter` only guessed the first visible link.)
- **Search result cycling.** After running a search and pressing Enter, `n`/`N` cycle forward/backward through matches; the first `Esc`/`q` clears the highlights, the next exits.
- **Math and emoji.** `$inline$` and `$$block$$` math render in code style (kept literal — terminals can't typeset LaTeX); `:emoji:` shortcodes resolve to their glyph (`:rocket:` → 🚀). `<br>` and other inline HTML tags are handled instead of swallowing surrounding text.
- **Pager mode.** `ink --plain` on an interactive terminal pages long output through `$PAGER` (default `less -R`), like `bat`. Piped/redirected output and `--no-pager` print directly.
- **`NO_COLOR` support** and automatic color downgrade: honors the `NO_COLOR` convention in `--plain`, and quantizes 24-bit colors to the 256-color palette on terminals that don't advertise truecolor.
- **Theme persistence.** Picking a theme in the theme picker (`T`) now saves it to your config, preserving existing comments.
- **New subcommands and flags:** `ink completions <shell>` (bash/zsh/fish/PowerShell/elvish), `ink man` (man page), `ink --list-themes`, and `--no-pager`.
- **`mouse_capture` config option** (`[behavior]`) — set to `false` to let your terminal's own click-to-open links and text selection work instead of ink capturing the mouse.
- Friendly error messages (`ink: cannot read 'x.md'`) instead of raw OS errors; non-UTF-8 files render with replacement characters and a warning instead of failing; a "terminal too small" message instead of a broken layout on tiny terminals.

### Changed
- **`ink diff` now uses a real Myers line diff** (via `similar`) instead of a positional line-by-line compare, so a single inserted or deleted line no longer marks everything after it as changed.

### Internal
- Split into a library target (`ink_md`) plus a thin binary, enabling integration tests. Added CLI tests, `--plain` snapshot tests, layout/heading tests, adversarial security tests, and a virtualized-render test.

## 0.2.2 — 2026-06-22

### Fixed
- Inline text no longer loses the space before a styled span. `word **bold**` (and the same with code/links/italics) rendered as `wordbold` because the word-wrapper dropped a span's trailing space at the boundary. Spacing is now preserved across span boundaries.

## 0.2.1 — 2026-04-19

### Added
- Two-key chord bindings (e.g. `ctrl-x ctrl-c`). The Emacs preset now binds `Ctrl+X Ctrl+C` to `exit_app` alongside the existing single-key shortcuts.
- `ink config init` writes a commented starter config to `~/.config/ink/config.toml`. `--force` to overwrite an existing file.
- `ink config path` prints the resolved config file location.
- `[file missing]` indicator in the status bar when `--watch` detects the watched file has been deleted or renamed away. The doc keeps showing the last good content.

### Internal
- `build_keymap` now returns a `ResolvedKeymap { singles, chord_prefixes }` to support two-key chord dispatch.
- Input dispatcher tracks pending chord prefix; on miss it dispatches the new key normally so users aren't trapped after a stray prefix press.

## 0.2.0 — 2026-04-19

### Fixed
- `--watch` flag now actually watches the file and re-renders on change. Scroll position is preserved across rebuilds. Watches the parent directory so editors that save by replacing the inode (vim, IntelliJ) keep working. ([#2])

### Added
- Customizable keybindings via `~/.config/ink/config.toml` under `[keybindings]`. Pick a preset (`default`, `vim`, `emacs`) and override individual actions under `[keybindings.bindings]`. ([#1])
- Emacs preset: `Ctrl+N`/`Ctrl+P` for line nav, `Ctrl+V`/`Alt+V` for page nav, `Ctrl+A`/`Ctrl+E` for home/end, `Ctrl+S` for search.
- New `ink keybindings` subcommand prints the resolved key map.
- New `Shift+B` binding in the doc viewer reopens the file browser (only meaningful when ink was launched via the browser).

### Changed
- **BREAKING UX:** `q` / `Esc` now exits ink entirely, even when a file was opened via the file browser. Previously, closing a file looped back to the browser.
  - To restore the old behavior, set `browser_loop = true` under `[behavior]` in your config.
  - To return to the browser from inside a doc on demand, press `Shift+B`.

### Internal
- Added `notify = "8"` for cross-platform file watching (FSEvents on macOS, inotify on Linux, ReadDirectoryChangesW on Windows).
- `Action` enum split: `Quit` is now `ExitApp`, with new `CloseDoc` and `OpenBrowser` variants.
- `app::run` now returns an `AppExit` enum (`Quit` | `BackToBrowser`) so the browser loop can distinguish.

[#1]: https://github.com/borghei/ink/issues/1
[#2]: https://github.com/borghei/ink/issues/2

## 0.1.0 — 2026-04-17

Initial release.
