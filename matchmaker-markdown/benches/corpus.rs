//! Deterministic synthetic markdown corpora for the render benchmark.

use std::{fmt::Write as _, fs};

pub struct Doc {
    pub name: String,
    pub markdown: String,
}

struct Lcg(u64);

impl Lcg {
    fn new(seed: u64) -> Self {
        Self(seed)
    }

    fn next(&mut self) -> u64 {
        self.0 = self
            .0
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        self.0
    }

    fn below(&mut self, n: usize) -> usize {
        (self.next() >> 33) as usize % n
    }
}

const WORDS: &[&str] = &[
    "alpha", "bravo", "charlie", "delta", "echo", "foxtrot", "golf", "hotel", "india", "juliet",
    "kilo", "lima", "mike", "november", "oscar", "papa", "quebec", "romeo", "sierra", "tango",
    "uniform", "victor", "whiskey", "xray", "yankee", "zulu",
];

fn word(rng: &mut Lcg) -> &'static str {
    WORDS[rng.below(WORDS.len())]
}

fn words(rng: &mut Lcg, count: usize) -> String {
    let mut out = String::new();
    for i in 0..count {
        if i > 0 {
            out.push(' ');
        }
        out.push_str(word(rng));
    }
    out
}

fn prose_paragraph(rng: &mut Lcg) -> String {
    let mut p = String::new();
    let sentences = 3 + rng.below(5);
    for _ in 0..sentences {
        let w0 = word(rng);
        let w1 = word(rng);
        let w2 = word(rng);
        let w3 = word(rng);
        match rng.below(8) {
            0 => write!(
                p,
                "The **{w0}** path coordinates {w1} with *{w2}* state before `{w3}` runs. "
            )
            .unwrap(),
            1 => write!(
                p,
                "Each [{w0}](https://example.com/{w1}/{w2}) keeps {w3} stable across retries. "
            )
            .unwrap(),
            2 => write!(
                p,
                "Inline `{w0}_{w1}` values feed the *{w2}* buffer and **{w3}** queue. "
            )
            .unwrap(),
            3 => write!(
                p,
                "This sentence deliberately runs longer to exercise line wrapping across the configured terminal width while carrying **{w0}** and `{w1}` spans. "
            )
            .unwrap(),
            4 => write!(
                p,
                "See [{w0} docs](https://docs.example.com/{w1}) for {w2} notes and {w3} examples. "
            )
            .unwrap(),
            5 => write!(p, "Short {w0} {w1}. ").unwrap(),
            6 => write!(
                p,
                "Strike ~~{w0}~~ remains while *{w1}* and **{w2}** dominate the {w3} paragraph. "
            )
            .unwrap(),
            _ => write!(
                p,
                "A plain sentence about {w0}, {w1}, {w2}, and {w3} stays unstyled for comparison. "
            )
            .unwrap(),
        }
    }
    p.push_str("\n\n");
    p
}

fn gen_prose(target: usize) -> String {
    let mut rng = Lcg::new(0x0050_524f_5345);
    let mut out = String::new();
    let mut n = 0usize;
    while out.len() < target {
        match n % 7 {
            0 => {
                let title = words(&mut rng, 3);
                writeln!(out, "## Section {n}: {title}\n").unwrap();
            }
            3 => {
                let title = words(&mut rng, 2);
                writeln!(out, "### {title}\n").unwrap();
            }
            _ => {}
        }
        out.push_str(&prose_paragraph(&mut rng));
        n += 1;
    }
    out
}

fn nested_chunk(rng: &mut Lcg, n: usize) -> String {
    let a = words(rng, 3);
    let b = words(rng, 2);
    let c = words(rng, 4);
    let d = words(rng, 2);
    let e = words(rng, 3);
    match n % 5 {
        0 => format!(
            "> - {a}\n>   - {b}\n>     - [x] {c} `code_{n}`\n>     - [ ] {d}\n>   - {e}\n\n"
        ),
        1 => format!("> 1. {a}\n>    2. {b}\n>       3. [ ] {c}\n>    - {d}\n\n"),
        2 => format!(
            "- {a}\n\n  {b} paragraph in a loose item with **bold** and *italic*.\n\n  - {c}\n\n    {d}\n\n- {e}\n\n"
        ),
        3 => format!(
            "> > > {a} with **bold** and [{b}](https://example.com/{e})\n>\n> > {c}\n>\n> {d}\n\n"
        ),
        _ => format!("> - {a}\n>\n>   {b}\n>\n>   - [x] {c}\n>   - [ ] {d}\n>\n> - {e}\n\n"),
    }
}

fn gen_nested(target: usize) -> String {
    let mut rng = Lcg::new(0x4e45_5354_4544);
    let mut out = String::new();
    let mut n = 0usize;
    while out.len() < target {
        if n.is_multiple_of(6) {
            let title = words(&mut rng, 2);
            writeln!(out, "### Nested {n}: {title}\n").unwrap();
        }
        out.push_str(&nested_chunk(&mut rng, n));
        n += 1;
    }
    out
}

fn code_fence(rng: &mut Lcg, lang: &str) -> String {
    let mut out = String::new();
    writeln!(out, "```{lang}").unwrap();
    let line_count = 3 + rng.below(14);
    for line_idx in 0..line_count {
        if rng.below(10) == 0 {
            out.push('\n');
            continue;
        }
        let prefixes = ["let ", "fn ", "    ", "if ", "  return ", "# ", ""];
        let mut line = String::from(prefixes[rng.below(prefixes.len())]);
        let target_len = 16 + rng.below(96);
        let seps = [" ", "_", "(", ")", ".", ", ", " = ", " + "];
        while line.len() < target_len {
            let w = word(rng);
            line.push_str(w);
            if rng.below(8) == 0 {
                write!(line, "{w}_{line_idx}").unwrap();
            }
            line.push_str(seps[rng.below(seps.len())]);
        }
        writeln!(out, "{line}").unwrap();
    }
    out.push_str("```\n");
    out
}

fn prefix_lines(block: &str, prefix: &str) -> String {
    let mut out = String::new();
    for line in block.lines() {
        if line.is_empty() {
            out.push_str(prefix.trim_end());
        } else {
            out.push_str(prefix);
            out.push_str(line);
        }
        out.push('\n');
    }
    out
}

fn gen_code(target: usize) -> String {
    const LANGS: &[&str] = &[
        "rust",
        "python",
        "javascript",
        "typescript",
        "c",
        "go",
        "json",
        "bash",
        "toml",
        "sql",
    ];
    let mut rng = Lcg::new(0x434f_4445_424c);
    let mut out = String::new();
    let mut n = 0usize;
    while out.len() < target {
        let lang = LANGS[n % LANGS.len()];
        let intro = words(&mut rng, 4);
        match n % 5 {
            0 => {
                writeln!(
                    out,
                    "Intro paragraph {n} with `inline_{n}` and **code** focus: {intro}\n"
                )
                .unwrap();
                out.push_str(&code_fence(&mut rng, lang));
                out.push('\n');
            }
            1 => {
                let item = words(&mut rng, 2);
                writeln!(out, "- {item} step\n").unwrap();
                let block = code_fence(&mut rng, lang);
                out.push_str(&prefix_lines(&block, "    "));
                out.push('\n');
            }
            2 => {
                writeln!(out, "> {intro} example\n>").unwrap();
                let block = code_fence(&mut rng, lang);
                out.push_str(&prefix_lines(&block, "> "));
                out.push('\n');
            }
            _ => {
                out.push_str(&code_fence(&mut rng, lang));
                out.push('\n');
            }
        }
        n += 1;
    }
    out
}

fn table(rng: &mut Lcg, idx: usize, cols: usize, rows: usize) -> String {
    const ALIGNS: &[&str] = &["---", ":---", ":---:", "---:"];
    let mut out = String::new();
    out.push('|');
    for _ in 0..cols {
        let count = 1 + rng.below(2);
        let h = words(rng, count);
        write!(out, " {h} |").unwrap();
    }
    out.push('\n');
    out.push('|');
    for c in 0..cols {
        write!(out, " {} |", ALIGNS[(idx + c) % ALIGNS.len()]).unwrap();
    }
    out.push('\n');
    for _ in 0..rows {
        out.push('|');
        for _ in 0..cols {
            let cell = match rng.below(10) {
                0 => format!("`{}`", word(rng)),
                1 => format!("**{}**", words(rng, 2)),
                2 => format!("*{}*", word(rng)),
                _ => {
                    let count = 1 + rng.below(5);
                    words(rng, count)
                }
            };
            write!(out, " {cell} |").unwrap();
        }
        out.push('\n');
    }
    out.push('\n');
    out
}

fn gen_tables(target: usize) -> String {
    let mut rng = Lcg::new(0x5441_424c_4553);
    let mut out = String::new();
    let mut n = 0usize;
    while out.len() < target {
        if n.is_multiple_of(4) {
            let title = words(&mut rng, 3);
            writeln!(out, "### Table group {n}: {title}\n").unwrap();
        }
        let cols = 5 + rng.below(4);
        let rows = 20 + rng.below(31);
        out.push_str(&table(&mut rng, n, cols, rows));
        n += 1;
    }
    out
}

fn long_cell(rng: &mut Lcg, target: usize) -> String {
    let mut cell = String::new();
    while cell.len() < target {
        if !cell.is_empty() {
            cell.push(' ');
        }
        let w = word(rng);
        match rng.below(15) {
            0 => write!(cell, "**{w}**").unwrap(),
            1 => write!(cell, "`{w}`").unwrap(),
            _ => cell.push_str(w),
        }
    }
    cell
}

fn gen_wide_table(target: usize) -> String {
    let mut rng = Lcg::new(0x5749_4445_5442);
    let mut out = String::new();
    for t in 0..3 {
        let title = words(&mut rng, 3);
        writeln!(out, "## Wide table {t}: {title}\n").unwrap();
        out.push_str("Paragraph before a table with very long cells so column budgeting and wrapping are exercised.\n\n");
        let cols = 4;
        let rows = 3;
        out.push('|');
        for c in 0..cols {
            write!(out, " Column {c} heading |").unwrap();
        }
        out.push('\n');
        out.push_str("| :--- | :---: | ---: | --- |\n");
        for _ in 0..rows {
            out.push('|');
            for _ in 0..cols {
                let len = 1200 + rng.below(1400);
                let cell = long_cell(&mut rng, len);
                write!(out, " {cell} |").unwrap();
            }
            out.push('\n');
        }
        out.push('\n');
        if out.len() >= target {
            break;
        }
    }
    out
}

fn image_chunk(rng: &mut Lcg, n: usize) -> String {
    match n % 6 {
        0 => {
            let alt = words(rng, 2);
            let file = word(rng);
            let w = 20 + rng.below(60);
            let h = 5 + rng.below(20);
            format!("![{alt}](assets/{file}_{n}.png \"{w}x{h}\")\n\n")
        }
        1 => {
            let before = words(rng, 2);
            let first = word(rng);
            let between = words(rng, 5);
            let second = word(rng);
            let alt = words(rng, 2);
            let w = 30 + rng.below(30);
            let h = 10 + rng.below(10);
            format!(
                "Text before ![{before}](images/{first}.png) and more words {between} between ![{alt}](images/{second}.png \"{w}x{h}\") after.\n\n"
            )
        }
        2 => {
            let alt = words(rng, 2);
            let w = 20 + rng.below(70);
            let h = 8 + rng.below(20);
            format!(
                "<img src=\"hero_{n}.png\" alt=\"{alt} {n}\" width=\"{w}%\" height=\"{h}\">\n\n"
            )
        }
        3 => {
            let a = words(rng, 3);
            let b = words(rng, 2);
            let alt = words(rng, 2);
            let c = word(rng);
            let link_alt = words(rng, 2);
            let g = word(rng);
            let h = word(rng);
            format!(
                "- {a} ![{alt}](thumbs/{c}.webp) {b}\n- [![{link_alt}](badges/{g}.svg)](https://example.com/{h})\n\n"
            )
        }
        4 => {
            let lead = words(rng, 4);
            let alt = words(rng, 2);
            let file = word(rng);
            format!("> {lead} ![{alt}](quoted/{file}.png \"width=50% height=8\")\n\n")
        }
        _ => {
            let alt = words(rng, 2);
            let h = 6 + rng.below(15);
            let tail = words(rng, 4);
            format!(
                "Paragraph with <img src=\"inline_{n}.png\" alt=\"{alt}\" height=\"{h}\"> embedded and {tail} trailing.\n\n"
            )
        }
    }
}

fn gen_images(target: usize) -> String {
    let mut rng = Lcg::new(0x494d_4147_4553);
    let mut out = String::new();
    let mut n = 0usize;
    while out.len() < target {
        out.push_str(&image_chunk(&mut rng, n));
        n += 1;
    }
    out
}

fn gen_mixed(target: usize) -> String {
    let mut rng = Lcg::new(0x4d49_5845_4443);
    let mut out = String::new();
    let mut n = 0usize;
    while out.len() < target {
        match n % 7 {
            0 => {
                let title = words(&mut rng, 3);
                writeln!(out, "## Mixed section {n}: {title}\n").unwrap();
                out.push_str(&prose_paragraph(&mut rng));
            }
            1 => out.push_str(&prose_paragraph(&mut rng)),
            2 => out.push_str(&nested_chunk(&mut rng, n)),
            3 => {
                let lang = ["rust", "python", "json", "bash"][n % 4];
                out.push_str(&code_fence(&mut rng, lang));
                out.push('\n');
            }
            4 => {
                let cols = 4 + rng.below(3);
                let rows = 3 + rng.below(6);
                out.push_str(&table(&mut rng, n, cols, rows));
            }
            5 => out.push_str(&image_chunk(&mut rng, n)),
            _ => {
                let a = words(&mut rng, 4);
                let b = words(&mut rng, 3);
                writeln!(
                    out,
                    "> {a} with **bold** and `code`, followed by [{b}](https://example.com/{n}).\n\n"
                )
                .unwrap();
            }
        }
        n += 1;
    }
    out
}

fn gen_mermaid() -> String {
    let mut out = String::new();
    out.push_str("# Diagram gallery\n\n");
    out.push_str("The diagrams below exercise the external mermaid renderer.\n\n");
    out.push_str("```mermaid\ngraph LR; A[Start] --> B{Check}; B -->|yes| C[Render]; B -->|no| D[Skip]; C --> E[Finish]; D --> E;\n```\n\n");
    out.push_str("```mermaid\nsequenceDiagram\n    participant U as User\n    participant S as Service\n    U->>S: Request markdown\n    S-->>U: Rendered output\n```\n\n");
    out.push_str("```mermaid\nflowchart TD\n    A[Parse] --> B{Table?}\n    B -->|yes| C[Budget columns]\n    B -->|no| D[Wrap prose]\n    C --> E[Serialize]\n    D --> E\n```\n\n");
    out.push_str("Closing paragraph with **bold** text and a final note.\n");
    out
}

fn real_docs() -> Vec<Doc> {
    let root = concat!(env!("CARGO_MANIFEST_DIR"), "/..");
    [
        ("real_readme", "README.md"),
        ("real_changelog", "CHANGELOG.md"),
    ]
    .into_iter()
    .filter_map(|(name, file)| {
        let path = format!("{root}/{file}");
        fs::read_to_string(path).ok().map(|markdown| Doc {
            name: name.to_string(),
            markdown,
        })
    })
    .collect()
}

pub fn docs() -> Vec<Doc> {
    let mut docs = vec![
        Doc {
            name: "prose".to_string(),
            markdown: gen_prose(120_000),
        },
        Doc {
            name: "nested".to_string(),
            markdown: gen_nested(100_000),
        },
        Doc {
            name: "code".to_string(),
            markdown: gen_code(120_000),
        },
        Doc {
            name: "tables".to_string(),
            markdown: gen_tables(110_000),
        },
        Doc {
            name: "wide_table".to_string(),
            markdown: gen_wide_table(90_000),
        },
        Doc {
            name: "images".to_string(),
            markdown: gen_images(110_000),
        },
        Doc {
            name: "mixed".to_string(),
            markdown: gen_mixed(130_000),
        },
        Doc {
            name: "mermaid".to_string(),
            markdown: gen_mermaid(),
        },
    ];
    docs.extend(real_docs());
    docs
}
