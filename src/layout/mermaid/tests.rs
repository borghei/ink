//! Rendering tests: exact output for small diagrams (so a layout change
//! shows up as a readable diff) and properties every diagram in the corpus
//! under `tests/fixtures/mermaid/` must keep.

use super::*;
use std::time::{Duration, Instant};

fn theme() -> Theme {
    crate::theme::resolve_theme("dark")
}

/// The rendered lines as plain text, trailing blanks trimmed.
fn render(src: &str, width: usize) -> String {
    render_opts(src, width, false)
}

fn render_opts(src: &str, width: usize, ascii: bool) -> String {
    let lines = render_mermaid_with(src, &theme(), width, 0, ascii);
    let mut out: Vec<String> = lines
        .iter()
        .map(|l| {
            l.spans
                .iter()
                .map(|s| s.text.as_str())
                .collect::<String>()
                .trim_end()
                .to_string()
        })
        .collect();
    while out.last().is_some_and(|l| l.is_empty()) {
        out.pop();
    }
    out.join("\n")
}

/// Compare with an expected block written with a leading newline.
fn expect(src: &str, width: usize, expected: &str) {
    let got = render(src, width);
    let want = expected.strip_prefix('\n').unwrap_or(expected).trim_end();
    assert_eq!(got, want, "\n--- got ---\n{got}\n--- want ---\n{want}\n");
}

fn corpus() -> Vec<(String, String)> {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/mermaid");
    let mut files: Vec<_> = std::fs::read_dir(&dir)
        .expect("fixture dir")
        .filter_map(Result::ok)
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|x| x == "mmd"))
        .collect();
    files.sort();
    files
        .into_iter()
        .map(|p| {
            let name = p.file_name().unwrap().to_string_lossy().to_string();
            (name, std::fs::read_to_string(&p).unwrap())
        })
        .collect()
}

fn parsed(src: &str) -> Option<Graph> {
    parse_graph(&split_source(&text::clean_source(src))).map(|(g, _)| g)
}

// ── Flowcharts: exact output ──

#[test]
fn two_nodes_top_down() {
    expect(
        "graph TD\nA-->B",
        40,
        r"
╭─ flowchart ──────╮
│      ┌───┐       │
│      │ A │       │
│      └─┬─┘       │
│        ▼         │
│      ┌───┐       │
│      │ B │       │
│      └───┘       │
╰──────────────────╯",
    );
}

#[test]
fn shared_nodes_are_drawn_once_and_fan_out_on_one_track() {
    expect(
        "flowchart TD\nA[Start] --> B{Check}\nB -->|ok| C[Done]\nB -->|retry| A",
        50,
        r"
╭─ flowchart ──────╮
│   ┌───────┐      │
│   │ Start │      │
│   └──┬────┘      │
│      │ ▲         │
│     ┌┘ └─┐       │
│     │  retry     │
│     └─┐ ┌┘       │
│       ▼ │        │
│    ╱────┴──╲     │
│    < Check >     │
│    ╲───┬───╱     │
│        │         │
│        ok        │
│        ▼         │
│     ┌──────┐     │
│     │ Done │     │
│     └──────┘     │
╰──────────────────╯",
    );
}

#[test]
fn bottom_up_fan_in_shares_a_track() {
    expect(
        "graph BT\nA --> B & C",
        40,
        r"
╭─ flowchart ──────╮
│   ┌───┐  ┌───┐   │
│   │ B │  │ C │   │
│   └───┘  └───┘   │
│     ▲      ▲     │
│     └───┬──┘     │
│         │        │
│       ┌─┴─┐      │
│       │ A │      │
│       └───┘      │
╰──────────────────╯",
    );
}

#[test]
fn subgraph_is_a_titled_frame() {
    expect(
        "flowchart TB\nsubgraph S [Inside]\nA --> B\nend\nC --> A",
        40,
        r"
╭─ flowchart ──────╮
│     ┌───┐        │
│     │ C │        │
│     └─┬─┘        │
│   ┌───┼──────┐   │
│   │   ▼      │   │
│   │ ┌───┐    │   │
│   │ │ A │    │   │
│   │ └─┬─┘    │   │
│   │   ▼      │   │
│   │ ┌───┐    │   │
│   │ │ B │    │   │
│   │ └───┘    │   │
│   └─ Inside ─┘   │
╰──────────────────╯",
    );
}

#[test]
fn left_to_right_with_labels_shapes_and_styles() {
    expect(
        "graph LR\nA[Start] --> B{Ok?}\nB -->|yes| C[Done]\nB -.-> D((Retry))",
        60,
        r"
╭─ flowchart ─────────────────────────╮
│                           ┌──────┐  │
│            ╱─────╲      ┌▶│ Done │  │
│ ┌───────┐  │     ├─ yes ┘ └──────┘  │
│ │ Start ├─▶< Ok? >                  │
│ └───────┘  │     ├┐       ╭───────╮ │
│            ╲─────╱└┄┄┄┄┄┄▶( Retry ) │
│                           ╰───────╯ │
╰─────────────────────────────────────╯",
    );
}

#[test]
fn left_to_right_too_wide_is_drawn_top_down() {
    expect(
        "graph LR\nA[A long first label] --> B[Another long label] --> C[Third label here]",
        30,
        r"
╭─ flowchart ────────────╮
│ ┌────────────────────┐ │
│ │ A long first label │ │
│ └─────────┬──────────┘ │
│           ▼            │
│ ┌────────────────────┐ │
│ │ Another long label │ │
│ └─────────┬──────────┘ │
│           ▼            │
│  ┌──────────────────┐  │
│  │ Third label here │  │
│  └──────────────────┘  │
╰────────────────────────╯",
    );
}

#[test]
fn self_loops_and_markers() {
    expect(
        "graph TD\nA -->|again| A\nA --o B\nB <--> C\nC --x D",
        40,
        r"
╭─ flowchart ──────╮
│  ┌───┐           │
│  │ A ├─┐ again   │
│  │   │◀┘         │
│  └─┬─┘           │
│    ○             │
│  ┌───┐           │
│  │ B │           │
│  └───┘           │
│    ▲             │
│    ▼             │
│  ┌───┐           │
│  │ C │           │
│  └─┬─┘           │
│    ×             │
│  ┌───┐           │
│  │ D │           │
│  └───┘           │
╰──────────────────╯",
    );
}

#[test]
fn too_wide_even_top_down_falls_back_to_a_list() {
    let src = format!(
        "graph TD\n{}",
        (0..12)
            .map(|i| format!("Hub --> N{i}[Node number {i}]"))
            .collect::<Vec<_>>()
            .join("\n")
    );
    let out = render(&src, 40);
    assert!(out.contains("│ Hub "), "{out}");
    assert!(out.contains("──▶ Node number 0"), "{out}");
    for line in out.lines() {
        assert!(text::width(line) <= 40, "{line}");
    }
}

#[test]
fn ascii_mode_is_seven_bit() {
    let out = render_opts(
        "graph LR\nA[Start] --> B{Ok?}\nB -->|yes| C[(Done)]\nB -.-> D((Retry))\nD ==> E[[Sub]]\nsubgraph S\nE\nend\nE --o A",
        60,
        true,
    );
    assert!(out.is_ascii(), "{out}");
    assert!(out.contains("Start"));
}

#[test]
fn control_bytes_in_labels_never_reach_the_output() {
    for src in [
        "graph TD\nA[\u{1b}]2;pwned\u{7}evil] --> B[\u{1b}[31mred]",
        "graph TD\nA -->|\u{1b}[2J| B",
        "graph TD\nsubgraph \u{9b}31m title\nA\nend",
    ] {
        let lines = render_mermaid_with(src, &theme(), 60, 0, false);
        for l in &lines {
            for s in &l.spans {
                assert!(
                    !s.text
                        .chars()
                        .any(|c| c.is_control() || ('\u{80}'..='\u{9f}').contains(&c)),
                    "{:?}",
                    s.text
                );
            }
        }
        let out = render(src, 60);
        assert!(
            out.contains("evil") || out.contains("[2J") || out.contains("title"),
            "{out}"
        );
    }
}

// ── State diagrams ──

#[test]
fn state_diagram_start_end_fork_and_back_edge() {
    expect(
        "stateDiagram-v2\n[*] --> Still\nStill --> Moving : push\nMoving --> Still\nMoving --> [*]\nstate fork <<fork>>\nStill --> fork",
        40,
        r"
╭─ state diagram ───╮
│        ●          │
│        │          │
│        ▼          │
│    ┌───────┐      │
│    │ Still │      │
│    └──┬────┘      │
│       │ ▲         │
│    ┌──┴─┼─────┐   │
│   push  │     │   │
│    │ ┌──┘     │   │
│    ▼ │        ▼   │
│ ┌────┴───┐  ━━━━━ │
│ │ Moving │        │
│ └───┬────┘        │
│     │             │
│     ▼             │
│     ◉             │
╰───────────────────╯",
    );
}

// Regression: when composite-state frames cannot be drawn, the note listing
// each state's members included the unlabelled `[*]` pseudo-states, giving
// `Running: , A, B, `.
#[test]
fn undrawable_state_frames_list_only_named_members() {
    let src = "stateDiagram-v2\n[*] --> Idle\nIdle --> Running\nstate Running {\n[*] --> A\nA --> B\nB --> [*]\n}\nstate Paused {\n[*] --> C\nC --> D\n}\nRunning --> Paused\nPaused --> Running\nRunning --> Idle\nRunning --> [*]";
    for width in [40, 60, 100] {
        let out = render(src, width);
        let flat = out.split_whitespace().collect::<Vec<_>>().join(" ");
        assert!(flat.contains("Running: A, B "), "{width}:\n{out}");
        assert!(flat.contains("Paused: C, D "), "{width}:\n{out}");
        assert!(
            !flat.contains(": ,") && !flat.contains(", ,") && !flat.contains(", │"),
            "{width}:\n{out}"
        );
    }
}

// ── Class and ER diagrams ──

#[test]
fn class_diagram_compartments_and_relationship_glyphs() {
    expect(
        "classDiagram\nclass Animal {\n  <<interface>>\n  +String name\n  +eat() void\n}\nAnimal <|-- Dog\nDog *-- Tail\nDog \"1\" --> \"*\" Bone : chews",
        50,
        r"
╭─ class diagram ───────────────────────────────╮
│              ┌───────────────┐                │
│              │ <<interface>> │                │
│              │    Animal     │                │
│              ├───────────────┤                │
│              │ +String name  │                │
│              ├───────────────┤                │
│              │ +eat() void   │                │
│              └───────────────┘                │
│                      △                        │
│                      │                        │
│                      │                        │
│                   ┌──┴──┐                     │
│                   │ Dog │                     │
│                   └───┬─┘                     │
│                     ◆ │                       │
│                  ┌──┘ └────┐                  │
│                  │         1                  │
│                  │       chews                │
│                  │         *                  │
│                  │         ▼                  │
│               ┌──┴───┐  ┌──────┐              │
│               │ Tail │  │ Bone │              │
│               └──────┘  └──────┘              │
│                                               │
│ △ inheritance · ◆ composition · ▶ association │
╰───────────────────────────────────────────────╯",
    );
}

#[test]
fn er_diagram_attributes_and_cardinalities() {
    expect(
        "erDiagram\nCUSTOMER ||--o{ ORDER : places\nCUSTOMER {\n  string name PK\n}",
        50,
        r"
╭─ ER diagram ───────╮
│ ┌────────────────┐ │
│ │    CUSTOMER    │ │
│ ├────────────────┤ │
│ │ string name PK │ │
│ └───────┬────────┘ │
│         │          │
│         1          │
│       places       │
│        0..*        │
│         │          │
│     ┌───┴───┐      │
│     │ ORDER │      │
│     └───────┘      │
╰────────────────────╯",
    );
}

// ── Gantt charts ──

#[test]
fn gantt_bars_on_a_scaled_axis() {
    expect(
        "gantt\ntitle Release\ndateFormat YYYY-MM-DD\nsection Build\nDesign :done, d1, 2024-03-04, 5d\nCode :active, c1, after d1, 10d\nReview :crit, after c1, 3d\nShip :milestone, after c1, 0d",
        50,
        r"
╭─ Release ──────────────────────────────────────╮
│           03-04         03-11         03-18    │
│           ├─────────────┼─────────────┼──────┤ │
│ Build                                          │
│   Design  ██████████                           │
│   Code              ▓▓▓▓▓▓▓▓▓▓▓▓▓▓▓▓▓▓▓▓       │
│   Review                                ░░░░░░ │
│   Ship                                  ◆      │
╰────────────────────────────────────────────────╯",
    );
}

// ── Everything else ──

#[test]
fn unsupported_types_show_their_source_in_a_titled_box() {
    expect(
        "quadrantChart\n    title Reach\n    x-axis Low --> High",
        50,
        r"
╭─ mermaid: quadrantChart (not rendered) ─╮
│ quadrantChart                           │
│     title Reach                         │
│     x-axis Low --> High                 │
╰─────────────────────────────────────────╯",
    );
    let out = render("somethingNew\nfoo --> bar", 40);
    assert!(
        out.starts_with("╭─ mermaid: somethingNew (not render"),
        "{out}"
    );
}

#[test]
fn mindmaps_are_trees() {
    expect(
        "mindmap\n  root((Plan))\n    Goals\n      Ship\n    Risks",
        40,
        r"
╭─ mindmap ────────╮
│ Plan             │
│ ├─ Goals         │
│ │  └─ Ship       │
│ └─ Risks         │
╰──────────────────╯",
    );
}

#[test]
fn sequence_and_pie_wrap_when_narrow_and_keep_their_form_when_not() {
    let seq = "sequenceDiagram\n    Alice->>John: Hello John, how are you?";
    expect(
        seq,
        60,
        r"
╭─ sequence diagram ──────────────────╮
│ ┌───────┐                  ┌──────┐ │
│ │ Alice │                  │ John │ │
│ └───┬───┘                  └───┬──┘ │
│     │                          │    │
│     │ Hello John, how are you? │    │
│     │─────────────────────────▶│    │
│     │                          │    │
│ ┌───┴───┐                  ┌───┴──┐ │
│ │ Alice │                  │ John │ │
│ └───────┘                  └──────┘ │
╰─────────────────────────────────────╯",
    );
    // Narrower, the label wraps between the lifelines; narrower still the
    // diagram is listed. Every line fits either way.
    let out = render(seq, 24);
    assert!(out.contains("│ how are │"), "{out}");
    let out = render(seq, 18);
    assert!(out.contains("Alice ──▶ John"), "{out}");
    for w in [24, 18, 12] {
        for line in render(seq, w).lines() {
            assert!(text::width(line) <= w, "{line}");
        }
    }
    let pie = "pie title Pets\n    \"Dogs\" : 3\n    \"Cats\" : 1";
    expect(
        pie,
        60,
        r"
╭─ Pets ────────────────────────────────────╮
│         Dogs ██████████████████████ 75.0% │
│         Cats ███████ 25.0%                │
╰───────────────────────────────────────────╯",
    );
}

// ── Sequence diagrams ──

/// The rows of a drawn sequence diagram that hold `needle`.
fn rows_with<'a>(out: &'a str, needle: &str) -> Vec<&'a str> {
    out.lines().filter(|l| l.contains(needle)).collect()
}

/// The row under the first row holding `label` (a message's arrow).
fn arrow_under<'a>(out: &'a str, label: &str) -> &'a str {
    let lines: Vec<&str> = out.lines().collect();
    let i = lines
        .iter()
        .position(|l| l.contains(label))
        .unwrap_or_else(|| panic!("{label:?} not in\n{out}"));
    lines[i + 1]
}

#[test]
fn sequence_diagram_with_a_loop_a_note_and_a_dotted_reply() {
    expect(
        "sequenceDiagram\n    participant C as Client\n    participant S as Server\n    participant D as Database\n    C->>S: GET /items\n    loop each page\n        S->>D: query\n        D-->>S: rows\n    end\n    Note right of D: indexed\n    S-->>C: 200 OK",
        72,
        r"
╭─ sequence diagram ───────────────────────────────╮
│ ┌────────┐   ┌────────┐      ┌──────────┐        │
│ │ Client │   │ Server │      │ Database │        │
│ └────┬───┘   └────┬───┘      └─────┬────┘        │
│      │            │                │             │
│      │ GET /items │                │             │
│      │───────────▶│                │             │
│      │          ┌─ loop [each page] ─┐           │
│      │          │ │     query      │ │           │
│      │          │ │───────────────▶│ │           │
│      │          │ │      rows      │ │           │
│      │          │ │◀┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄│ │           │
│      │          └─┼────────────────┼─┘           │
│      │            │                │ ┌─────────┐ │
│      │            │                │ │ indexed │ │
│      │            │                │ └─────────┘ │
│      │   200 OK   │                │             │
│      │◀┄┄┄┄┄┄┄┄┄┄┄│                │             │
│      │            │                │             │
│ ┌────┴───┐   ┌────┴───┐      ┌─────┴────┐        │
│ │ Client │   │ Server │      │ Database │        │
│ └────────┘   └────────┘      └──────────┘        │
╰──────────────────────────────────────────────────╯",
    );
}

#[test]
fn sequence_arrows_are_told_apart() {
    let out = render(
        "sequenceDiagram\nA->B: solid\nA-->B: dotted\nA->>B: head\nA-->>B: dhead\nA-xB: cross\nA--xB: dcross\nA-)B: open\nA--)B: dopen\nB->>A: back\nA<<->>B: both",
        60,
    );
    assert!(arrow_under(&out, "solid").contains("│────────│"), "{out}");
    assert!(arrow_under(&out, "dotted").contains("│┄┄┄┄┄┄┄┄│"), "{out}");
    assert!(arrow_under(&out, "head").contains("│───────▶│"), "{out}");
    assert!(arrow_under(&out, "dhead").contains("│┄┄┄┄┄┄┄▶│"), "{out}");
    assert!(arrow_under(&out, "cross").contains("─×│"), "{out}");
    assert!(arrow_under(&out, "dcross").contains("┄×│"), "{out}");
    assert!(arrow_under(&out, "open").contains("─▷│"), "{out}");
    assert!(arrow_under(&out, "dopen").contains("┄▷│"), "{out}");
    assert!(arrow_under(&out, "back").contains("│◀─"), "{out}");
    let both = arrow_under(&out, "both");
    assert!(both.contains("│◀─") && both.contains("─▶│"), "{out}");
    // In ASCII, solid and dotted still differ.
    let ascii = render_opts("sequenceDiagram\nA->>B: s\nA-->>B: d", 60, true);
    assert!(ascii.contains("|----->|"), "{ascii}");
    assert!(ascii.contains("|.....>|"), "{ascii}");
}

#[test]
fn sequence_self_message_is_a_loop_on_the_right() {
    expect(
        "sequenceDiagram\nA->>A: think\nA-->>A: dream",
        40,
        r"
╭─ sequence diagram ─╮
│     ┌───┐          │
│     │ A │          │
│     └─┬─┘          │
│       │            │
│       │ think      │
│       │──┐         │
│       │◀─┘         │
│       │ dream      │
│       │┄┄┐         │
│       │◀┄┘         │
│       │            │
│     ┌─┴─┐          │
│     │ A │          │
│     └───┘          │
╰────────────────────╯",
    );
}

#[test]
fn sequence_autonumber_prefixes_labels() {
    let out = render(
        "sequenceDiagram\nautonumber\nA->>B: one\nB-->>A: two\nA->>B",
        60,
    );
    assert!(out.contains("1. one"), "{out}");
    assert!(out.contains("2. two"), "{out}");
    assert_eq!(rows_with(&out, " 3 ").len(), 1, "{out}");
}

#[test]
fn sequence_notes_sit_left_right_over_and_across() {
    expect(
        "sequenceDiagram\nparticipant A\nparticipant B\nNote left of A: left\nNote right of B: right\nNote over A: over\nNote over A,B: across both",
        60,
        r"
╭─ sequence diagram ─────────────╮
│        ┌───┐     ┌───┐         │
│        │ A │     │ B │         │
│        └─┬─┘     └─┬─┘         │
│          │         │           │
│ ┌──────┐ │         │           │
│ │ left │ │         │           │
│ └──────┘ │         │           │
│          │         │ ┌───────┐ │
│          │         │ │ right │ │
│          │         │ └───────┘ │
│      ┌──────┐      │           │
│      │ over │      │           │
│      └──────┘      │           │
│        ┌─────────────┐         │
│        │ across both │         │
│        └─────────────┘         │
│          │         │           │
│        ┌─┴─┐     ┌─┴─┐         │
│        │ A │     │ B │         │
│        └───┘     └───┘         │
╰────────────────────────────────╯",
    );
}

#[test]
fn sequence_activation_thickens_the_lifeline() {
    let out = render(
        "sequenceDiagram\nA->>+B: start\nB-->>-A: done\nA->>B: idle\nactivate A\nA->>B: busy\ndeactivate A",
        60,
    );
    assert!(arrow_under(&out, "start").contains("▶┃"), "{out}");
    assert!(arrow_under(&out, "done").contains("│◀┄"), "{out}");
    assert!(arrow_under(&out, "done").contains('┃'), "{out}");
    assert!(!arrow_under(&out, "idle").contains('┃'), "{out}");
    assert!(arrow_under(&out, "busy").contains("┃──"), "{out}");
}

#[test]
fn sequence_blocks_are_frames_and_nest() {
    expect(
        "sequenceDiagram\nloop every minute\nA->>B: ping\nend\nalt ok\nB-->>A: pong\nelse failed\nopt retry\nA->>B: again\nend\nend",
        60,
        r"
╭─ sequence diagram ────────────╮
│   ┌───┐               ┌───┐   │
│   │ A │               │ B │   │
│   └─┬─┘               └─┬─┘   │
│     │                   │     │
│   ┌─ loop [every minute] ─┐   │
│   │ │       ping        │ │   │
│   │ │──────────────────▶│ │   │
│   └─┼───────────────────┼─┘   │
│ ┌─ alt [ok] ────────────┼───┐ │
│ │   │       pong        │   │ │
│ │   │◀┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄│   │ │
│ ├┄ else [failed] ┄┄┄┄┄┄┄┼┄┄┄┤ │
│ │ ┌─ opt [retry] ───────┼─┐ │ │
│ │ │ │       again       │ │ │ │
│ │ │ │──────────────────▶│ │ │ │
│ │ └─┼───────────────────┼─┘ │ │
│ └───┼───────────────────┼───┘ │
│     │                   │     │
│   ┌─┴─┐               ┌─┴─┐   │
│   │ A │               │ B │   │
│   └───┘               └───┘   │
╰───────────────────────────────╯",
    );
    // Every block keyword draws a titled frame.
    for kind in ["loop", "alt", "opt", "par", "critical", "break", "rect"] {
        let out = render(&format!("sequenceDiagram\n{kind} x\nA->>B: m\nend"), 60);
        assert!(out.contains(&format!("┌─ {kind} [x] ")), "{out}");
    }
    let out = render(
        "sequenceDiagram\npar a\nA->>B: m\nand b\nA->>C: n\nend\ncritical c\nA->>B: o\noption d\nA->>B: p\nend",
        60,
    );
    assert!(out.contains("├┄ and [b] ┄"), "{out}");
    assert!(out.contains("├┄ option [d] ┄"), "{out}");
}

#[test]
fn sequence_too_wide_falls_back_to_a_list() {
    let src = "sequenceDiagram\nparticipant A as Alpha Service\nparticipant B as Beta Service\nparticipant C as Gamma Service\nparticipant D as Delta Service\nA->>B: a fairly long request label\nloop again\nC-->>D: reply\nend\nNote over A,B: shared";
    let out = render(src, 40);
    assert!(!out.contains('┬'), "drawn, not listed:\n{out}");
    for want in [
        "Alpha Service ──▶ Beta Service: a",
        "loop [again]",
        "  Gamma Service ┄┄▶ Delta Service:",
        "end",
        "📝 over Alpha Service, Beta",
    ] {
        assert!(out.contains(want), "{want:?} missing:\n{out}");
    }
    for line in out.lines() {
        assert!(text::width(line) <= 40, "{line}");
    }
    // Wide enough, the same diagram is drawn.
    assert!(render(src, 120).contains('┬'));
}

#[test]
fn sequence_ascii_mode_is_seven_bit() {
    let out = render_opts(
        "sequenceDiagram\nactor U as User\nU->>+S: hi\nloop again\nS-xU: no\nS-)U: later\nend\nNote over U,S: done\nS-->>-U: bye",
        60,
        true,
    );
    assert!(out.is_ascii(), "{out}");
    assert!(out.contains("| User |"), "{out}");
    assert!(out.contains("+- loop [again] -"), "{out}");
}

#[test]
fn sequence_robustness() {
    // Empty: a frame with nothing in it.
    let out = render("sequenceDiagram", 40);
    assert!(out.starts_with("╭─ sequence diagram"), "{out}");
    // Unknown lines, comments, a stray `end` and `else`, an unclosed block:
    // skipped or closed, never a panic.
    let out = render(
        "sequenceDiagram\n%% comment\nthis is not mermaid\nend\nelse x\nA->>B: ok\n:::\n->>\nA->>: half\nloop open",
        60,
    );
    assert!(out.contains("ok"), "{out}");
    assert!(out.contains("loop"), "{out}");
    // A note or activation naming an undeclared participant creates it.
    let out = render(
        "sequenceDiagram\nparticipant A\nNote right of Z: hello\nactivate Q",
        60,
    );
    assert!(out.contains("│ Z │") && out.contains("│ Q │"), "{out}");
    // Names and labels are measured in columns: CJK boxes close.
    let out = render(
        "sequenceDiagram\n参加者->>サーバー: こんにちは世界\nサーバー-->>参加者: ✓ 完了",
        60,
    );
    assert_eq!(rows_with(&out, "参加者").len(), 2, "{out}");
    let w = text::width(out.lines().next().unwrap());
    for line in out.lines() {
        assert_eq!(text::width(line), w, "ragged line {line:?}\n{out}");
    }
    assert!(out.contains("こんにちは世界"), "{out}");
}

/// True for a list row with nothing but the left border.
fn blank_row(line: &str) -> bool {
    line.trim() == "│" || line.trim() == "|"
}

// A word that just fit used to carry its trailing space one column past the
// edge, and `fit_lines` wrapped that space onto a row of its own.
#[test]
fn sequence_list_wraps_at_the_edge_without_blank_rows() {
    let words = [
        "alpha", "beta", "gamma", "delta", "epsilon", "zeta", "eta", "theta", "iota", "kappa",
    ];
    let mut src = String::from("sequenceDiagram\n");
    for i in 0..40 {
        let label: Vec<&str> = (0..2 + i % 5)
            .map(|j| words[(i * 7 + j * 3) % 10])
            .collect();
        src.push_str(&format!("Alexandrina->>Bartholomew: {}\n", label.join(" ")));
    }
    for w in 18..=32 {
        let out = render(&src, w);
        assert!(!out.contains('┬'), "width {w} drew instead of listing");
        for line in out.lines() {
            assert!(text::width(line) <= w, "width {w}: {line:?}");
            assert!(!blank_row(line), "width {w}: blank row\n{out}");
        }
    }
}

// Nesting indent is capped, so a deep block keeps room for its keyword and
// the output grows linearly with the depth.
#[test]
fn sequence_list_caps_the_nesting_indent() {
    let nested = |depth: usize| {
        let mut s = String::from("sequenceDiagram\n");
        for i in 0..depth {
            s.push_str(&format!("loop L{i}\n"));
        }
        s.push_str("Alice->>Bob: deep message here\n");
        s.push_str(&"end\n".repeat(depth));
        s
    };
    let out = render(&nested(25), 40);
    for line in out.lines().skip(1) {
        assert!(text::width(line) <= 40, "{line:?}");
        assert!(!blank_row(line), "blank row\n{out}");
    }
    for i in 0..25 {
        assert_eq!(
            rows_with(&out, &format!("loop [L{i}]")).len(),
            1,
            "L{i} split\n{out}"
        );
    }
    assert_eq!(rows_with(&out, "end").len(), 25, "{out}");
    // 3000 levels: one row per statement, give or take a wrap.
    let lines = render_mermaid_with(&nested(3000), &theme(), 40, 2, false);
    assert!(lines.len() < 6100, "{} rows", lines.len());
    assert!(lines.iter().all(|l| l.width() <= 42));
}

#[test]
fn sequence_autonumber_continues_after_off() {
    let out = render(
        "sequenceDiagram\nautonumber\nA->>B: one\nA->>B: two\nautonumber off\nA->>B: three\nautonumber\nA->>B: four",
        60,
    );
    assert!(out.contains("1. one") && out.contains("2. two"), "{out}");
    assert!(!out.contains(". three"), "{out}");
    assert!(out.contains("4. four"), "{out}");
}

#[test]
fn sequence_list_names_a_note_once_in_ascii() {
    let src = "sequenceDiagram\nparticipant A as Alpha Service\nparticipant B as Beta Service\nparticipant C as Gamma Service\nA->>C: a long message label\nNote right of C: busy";
    let out = render_opts(src, 30, true);
    assert!(out.contains("note: right of Gamma"), "{out}");
    assert!(!out.contains("note: Note"), "{out}");
    assert!(render(src, 30).contains("📝 right of Gamma"));
}

#[test]
fn sequence_hostile_input_returns_quickly() {
    let limit = Duration::from_secs(5);
    let mut s = String::from("sequenceDiagram\n");
    for i in 0..5000 {
        s.push_str(&format!("P{}->>P{}: message {i}\n", i % 7, (i * 3 + 1) % 7));
    }
    assert_quick(&s, limit);
    let mut s = String::from("sequenceDiagram\n");
    for i in 0..300 {
        s.push_str(&format!("loop L{i}\nA{i}->>B: x\n"));
    }
    assert_quick(&s, limit);
    let mut s = String::from("sequenceDiagram\n");
    for i in 0..500 {
        s.push_str(&format!("participant N{i}\n"));
    }
    s.push_str("N0->>N499: across");
    assert_quick(&s, limit);
}

// Issue #30: a label wider than 12 columns ("Documentation") pushed its bar
// one column right of the others.
#[test]
fn pie_bars_share_a_start_column_whatever_the_label_length() {
    let pie = "pie\n    title Weekly Time Allocation\n    \"Coding\" : 40\n    \"Code Review\" : 15\n    \"Meetings\" : 15\n    \"Planning\" : 10\n    \"Documentation\" : 10\n    \"Learning\" : 10";
    for w in [40, 60, 150] {
        let out = render(pie, w);
        let starts: Vec<usize> = out
            .lines()
            .filter(|l| l.contains('█'))
            .map(|l| text::width(&l[..l.find('█').unwrap()]))
            .collect();
        assert_eq!(starts.len(), 6, "{out}");
        assert!(starts.iter().all(|&s| s == starts[0]), "width {w}:\n{out}");
        assert!(out.contains("Documentation"), "width {w}:\n{out}");
    }
    // Too narrow for the full label: cut with an ellipsis, still aligned.
    let out = render(pie, 24);
    for line in out.lines() {
        assert!(text::width(line) <= 24, "{line}");
    }
}

#[test]
fn corpus_is_big_enough() {
    assert!(corpus().len() >= 20, "{} diagrams", corpus().len());
}

// ── Properties over the corpus ──

const WIDTHS: [usize; 5] = [24, 40, 60, 80, 120];

#[test]
fn no_line_is_wider_than_the_width() {
    for (name, src) in corpus() {
        for w in WIDTHS {
            for ascii in [false, true] {
                for line in render_mermaid_with(&src, &theme(), w, 2, ascii) {
                    let lw = line.width();
                    assert!(
                        lw <= w + 2,
                        "{name} at {w}: {lw} columns\n{}",
                        render(&src, w)
                    );
                }
            }
        }
    }
}

#[test]
fn output_is_deterministic() {
    for (name, src) in corpus() {
        for w in [40, 100] {
            assert_eq!(render(&src, w), render(&src, w), "{name}");
        }
    }
}

#[test]
fn ascii_output_is_pure_ascii() {
    for (name, src) in corpus() {
        if !src.is_ascii() {
            continue;
        }
        for w in [40, 100] {
            let out = render_opts(&src, w, true);
            assert!(out.is_ascii(), "{name}:\n{out}");
        }
    }
}

/// Every node label that is not part of some other text is drawn exactly
/// once when the diagram is laid out (not listed).
#[test]
fn every_node_is_drawn_exactly_once() {
    let word_count = |hay: &str, needle: &str| -> usize {
        let mut n = 0;
        let mut from = 0;
        while let Some(i) = hay[from..].find(needle) {
            let at = from + i;
            let before = hay[..at].chars().next_back();
            let after = hay[at + needle.len()..].chars().next();
            let edge = |c: Option<char>| !c.is_some_and(|c| c.is_alphanumeric() || c == '_');
            if edge(before) && edge(after) {
                n += 1;
            }
            from = at + needle.len();
        }
        n
    };
    let mut checked = 0;
    for (name, src) in corpus() {
        let Some(g) = parsed(&src) else { continue };
        // Only the drawing: frames that could not be drawn are listed as
        // notes, which name their members again.
        let Some(drawn) = lay_out(&g, 200) else {
            continue;
        };
        let out: String = drawn
            .rows
            .iter()
            .map(|r| r.iter().map(|(t, _)| t.as_str()).collect::<String>() + "\n")
            .collect();
        let others: Vec<String> = g
            .edges
            .iter()
            .map(|e| e.label.clone())
            .chain(g.clusters.iter().map(|c| c.title.clone()))
            .chain(g.notes.iter().cloned())
            .chain(
                g.nodes
                    .iter()
                    .flat_map(|n| n.sections.iter().flatten().cloned()),
            )
            .collect();
        for (i, node) in g.nodes.iter().enumerate() {
            let label = &node.label;
            if node.shape.is_glyph()
                || label.contains('\n')
                || text::width(label) > 20
                || label.is_empty()
            {
                continue;
            }
            let elsewhere = others.iter().any(|o| word_count(o, label) > 0)
                || g.nodes
                    .iter()
                    .enumerate()
                    .any(|(j, n)| j != i && word_count(&n.label, label) > 0);
            if elsewhere {
                continue;
            }
            assert_eq!(word_count(&out, label), 1, "{name}: {label:?}\n{out}");
            checked += 1;
        }
    }
    assert!(checked > 50, "only {checked} labels checked");
}

// ── Hostile input: bounded work ──

fn assert_quick(src: &str, limit: Duration) {
    let t = Instant::now();
    let lines = render_mermaid_with(src, &theme(), 100, 2, false);
    let took = t.elapsed();
    assert!(took < limit, "took {took:?}");
    for l in &lines {
        assert!(l.width() <= 102);
    }
}

#[test]
fn hostile_flowcharts_return_quickly() {
    let limit = Duration::from_secs(5);
    // 800 edges among 150 nodes: over the edge cap, listed.
    let mut s = String::from("graph TD\n");
    for i in 0..800 {
        s.push_str(&format!(
            "N{} --> N{}\n",
            (i * 37) % 150,
            (i * 91 + 7) % 150
        ));
    }
    assert_quick(&s, limit);
    // A 5000-node chain.
    let mut s = String::from("graph LR\n");
    for i in 0..5000 {
        s.push_str(&format!("C{i} --> C{}\n", i + 1));
    }
    assert_quick(&s, limit);
    // At the caps: 200 nodes, 400 labelled edges, with cycles.
    let mut s = String::from("graph TD\n");
    for i in 0..400 {
        s.push_str(&format!(
            "E{} -->|x| E{}\n",
            (i * 13) % 200,
            (i * 7 + 3) % 200
        ));
    }
    assert_quick(&s, limit);
    // A labelled chain of 199 with a back edge over all of it.
    let mut s = String::from("graph TD\n");
    for i in 0..198 {
        s.push_str(&format!("D{i} -->|l{i}| D{}\n", i + 1));
    }
    s.push_str("D198 --> D0\n");
    assert_quick(&s, limit);
    // Self-loops, a node named like its subgraph, a subgraph in itself.
    assert_quick(
        "graph TD\nsubgraph A\nA --> A\nend\nsubgraph S\nsubgraph S\nX-->X\nend\nend\nS-->S",
        limit,
    );
    // 120 nested subgraphs.
    let mut s = String::from("graph TD\n");
    for i in 0..120 {
        s.push_str(&format!("subgraph G{i}\nK{i} --> K{}\n", i + 1));
    }
    for _ in 0..120 {
        s.push_str("end\n");
    }
    assert_quick(&s, limit);
    // Unbalanced brackets and quotes, stray links.
    assert_quick(
        "graph TD\nA[[[(((\"\nB --> --> -->\n-->\n|||\nC{{{{ --> D",
        limit,
    );
}

#[test]
fn a_pie_chart_has_both_side_borders() {
    let pie = "pie title Pets\n  \"Dogs\" : 386\n  \"Cats\" : 85\n";
    for w in [30, 60, 100] {
        let out = render(pie, w);
        let rows: Vec<&str> = out.lines().skip(1).take(2).collect();
        assert_eq!(rows.len(), 2, "{out}");
        for row in rows {
            assert!(
                row.starts_with('│') && row.ends_with('│'),
                "width {w}: {row:?}"
            );
        }
        let widths: Vec<usize> = out.lines().map(text::width).collect();
        assert!(widths.iter().all(|&x| x == widths[0]), "width {w}:\n{out}");
    }
}

#[test]
fn pie_slices_take_distinct_colours_until_the_palette_runs_out() {
    let mut pie = String::from("pie\n");
    for i in 0..8 {
        pie.push_str(&format!("  \"s{i}\" : 1\n"));
    }
    for name in [
        "dark",
        "light",
        "github-dark",
        "github-light",
        "vscode-dark",
        "vscode-light",
        "dracula",
        "catppuccin",
        "nord",
        "gruvbox",
        "solarized",
    ] {
        let theme = crate::theme::resolve_theme(name);
        let lines = render_mermaid_with(&pie, &theme, 60, 0, false);
        let bar_colour = |line: &StyledLine| {
            line.spans
                .iter()
                .find(|s| s.text.contains('█'))
                .and_then(|s| s.style.fg.clone())
        };
        let colours: Vec<String> = lines.iter().filter_map(bar_colour).collect();
        assert_eq!(colours.len(), 8, "{name}");
        let first: std::collections::HashSet<_> = colours[..6].iter().collect();
        assert_eq!(first.len(), 6, "{name}: {colours:?}");
        assert_eq!(colours[6], colours[0], "{name}: the palette wraps after 6");
    }
}

#[test]
fn a_keyword_line_may_end_in_a_colon() {
    for header in ["gitGraph:", "gitGraph LR:", "gitGraph"] {
        let src = split_source(&format!("{header}\n  commit\n"));
        assert_eq!(src.keyword, "gitGraph", "{header}");
    }
}

#[test]
fn keyword_matches_a_whole_word_only() {
    assert_eq!(text::keyword("title Foo bar", "title"), Some("Foo bar"));
    assert_eq!(text::keyword("title", "title"), Some(""));
    assert_eq!(text::keyword("title\tX", "title"), Some("X"));
    assert_eq!(text::keyword("titled", "title"), None);
    assert_eq!(text::keyword("subtitle", "title"), None);
    assert_eq!(text::keyword("Title Foo", "title"), Some("Foo"));
    assert_eq!(text::keyword("SECTION A", "section"), Some("A"));
    assert_eq!(text::keyword("tïtle", "title"), None);
}

#[test]
fn pie_slices_that_are_not_positive_numbers_are_dropped() {
    let pie = "pie title N\n  \"A\" : 10\n  \"B\" : -5\n  \"C\" : NaN\n  \"D\" : inf\n  \"E\" : 0\n  \"F\" : 10\n";
    for w in [20, 40, 80] {
        let out = render(pie, w);
        assert!(out.contains("50.0%"), "width {w}:\n{out}");
        for name in ["B", "C", "D", "E"] {
            assert!(
                !out.lines().any(|l| l.contains(&format!(" {name} "))),
                "width {w}:\n{out}"
            );
        }
        for line in out.lines() {
            assert!(
                line.ends_with('│') || line.ends_with('╮') || line.ends_with('╯'),
                "width {w}: {line:?}"
            );
        }
    }
}

#[test]
fn a_lone_colon_is_not_taken_for_an_empty_keyword() {
    assert_eq!(split_source(":\nflowchart TD\n  A-->B\n").keyword, ":");
}
