//! Render benchmark harness for `matchmaker-markdown`.
//!
//! Run with:
//!   cargo bench -p matchmaker-markdown --bench render
//!   cargo bench -p matchmaker-markdown --bench render -- --dump /tmp/mdbench-dump
//!   cargo bench -p matchmaker-markdown --bench render -- tables

use std::{
    env,
    fmt::Write as _,
    fs,
    hint::black_box,
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

use matchmaker_markdown::{MermaidHandler, RenderOptions, Renderer, TableOverflow, Theme};
use pulldown_cmark::{Options, Parser};

mod corpus;

const DEFAULT_TARGET_MS: u64 = 350;

struct Case {
    name: String,
    markdown: String,
    opts: RenderOptions,
    mermaid: bool,
    separate: bool,
}

struct StageResult {
    stage: &'static str,
    iters: usize,
    stats: Stats,
}

struct Stats {
    median_us: f64,
    min_us: f64,
    p95_us: f64,
}

fn render_options(
    width: Option<usize>,
    wrap_prose: bool,
    table_overflow: TableOverflow,
) -> RenderOptions {
    RenderOptions {
        width,
        wrap_prose,
        table_overflow,
    }
}

fn build_cases() -> Vec<Case> {
    let mut cases = Vec::new();
    for doc in corpus::docs() {
        let corpus::Doc { name, markdown } = doc;
        match name.as_str() {
            "prose" => {
                for (case_name, wrap_prose) in [("prose_no_wrap", false), ("prose_wrap", true)] {
                    cases.push(Case {
                        name: case_name.to_string(),
                        markdown: markdown.clone(),
                        opts: render_options(Some(80), wrap_prose, TableOverflow::Wrap),
                        mermaid: false,
                        separate: false,
                    });
                }
            }
            "tables" => {
                for (case_name, overflow) in [
                    ("tables_wrap", TableOverflow::Wrap),
                    ("tables_truncate", TableOverflow::Truncate),
                    ("tables_overflow", TableOverflow::Overflow),
                ] {
                    cases.push(Case {
                        name: case_name.to_string(),
                        markdown: markdown.clone(),
                        opts: render_options(Some(80), false, overflow),
                        mermaid: false,
                        separate: false,
                    });
                }
            }
            "mermaid" => cases.push(Case {
                name: "mermaid".to_string(),
                markdown,
                opts: render_options(Some(80), false, TableOverflow::Wrap),
                mermaid: true,
                separate: true,
            }),
            _ => cases.push(Case {
                name,
                markdown,
                opts: render_options(Some(80), false, TableOverflow::Wrap),
                mermaid: false,
                separate: false,
            }),
        }
    }
    cases
}

fn measure_stage<P>(
    mut prepare: impl FnMut() -> P,
    mut run: impl FnMut(P),
    target: Duration,
) -> Vec<Duration> {
    // Warm up once, then calibrate on individually timed runs.
    run(prepare());
    let mut elapsed = Duration::ZERO;
    let mut cal_iters = 0u64;
    while elapsed < Duration::from_millis(5) && cal_iters < 1_000_000 {
        let arg = prepare();
        let started = Instant::now();
        run(arg);
        elapsed += started.elapsed();
        cal_iters += 1;
    }
    let per_run_ns = (elapsed.as_nanos() / u128::from(cal_iters.max(1))).max(1);
    let iters = (target.as_nanos() / per_run_ns).clamp(1, 10_000_000) as usize;

    let mut samples = Vec::with_capacity(iters);
    for _ in 0..iters {
        let arg = prepare();
        let started = Instant::now();
        run(arg);
        samples.push(started.elapsed());
    }
    samples
}

fn summarize(mut samples: Vec<Duration>) -> Stats {
    samples.sort_unstable();
    let n = samples.len();
    let median_us = samples[n / 2].as_secs_f64() * 1e6;
    let min_us = samples[0].as_secs_f64() * 1e6;
    let p95_us = samples[(n * 95 / 100).min(n - 1)].as_secs_f64() * 1e6;
    Stats {
        median_us,
        min_us,
        p95_us,
    }
}

fn run_case(case: &Case, target: Duration) -> Vec<StageResult> {
    let mermaid = MermaidHandler;
    let renderer = if case.mermaid {
        Renderer::new(Theme::default()).with_code_handler(&mermaid)
    } else {
        Renderer::new(Theme::default())
    };
    let md = case.markdown.as_str();
    let opts = &case.opts;
    let pm_opts =
        Options::ENABLE_TABLES | Options::ENABLE_STRIKETHROUGH | Options::ENABLE_TASKLISTS;

    let parse = measure_stage(
        || (),
        |()| {
            let mut events = 0usize;
            for event in Parser::new_ext(md, pm_opts) {
                black_box(event);
                events += 1;
            }
            black_box(events);
        },
        target,
    );

    let render_ir = measure_stage(
        || (),
        |()| {
            black_box(renderer.render_ir(md, opts));
        },
        target,
    );

    let ir = renderer.render_ir(md, opts);
    let into_rendered = measure_stage(
        || ir.clone(),
        |ir_clone| {
            black_box(ir_clone.into_rendered());
        },
        target,
    );

    let render = measure_stage(
        || (),
        |()| {
            black_box(renderer.render(md, opts));
        },
        target,
    );

    [
        ("parse", parse),
        ("render_ir", render_ir),
        ("into_rendered", into_rendered),
        ("render", render),
    ]
    .into_iter()
    .map(|(stage, samples)| StageResult {
        stage,
        iters: samples.len(),
        stats: summarize(samples),
    })
    .collect()
}

fn print_section(title: &str, cases: &[Case], target: Duration) {
    if cases.is_empty() {
        return;
    }
    println!("\n=== {title} ===");
    println!(
        "{:<16} {:>8} {:<13} {:>6} {:>11} {:>11} {:>11} {:>9}",
        "case", "bytes", "stage", "iters", "median_us", "min_us", "p95_us", "MB/s"
    );
    for case in cases {
        let bytes = case.markdown.len();
        for result in run_case(case, target) {
            let mb_s = if result.stats.median_us > 0.0 {
                bytes as f64 / result.stats.median_us
            } else {
                0.0
            };
            println!(
                "{:<16} {:>8} {:<13} {:>6} {:>11.1} {:>11.1} {:>11.1} {:>9.2}",
                case.name,
                bytes,
                result.stage,
                result.iters,
                result.stats.median_us,
                result.stats.min_us,
                result.stats.p95_us,
                mb_s
            );
        }
    }
}

fn dump_case(case: &Case, dir: &Path) -> std::io::Result<()> {
    let mermaid = MermaidHandler;
    let renderer = if case.mermaid {
        Renderer::new(Theme::default()).with_code_handler(&mermaid)
    } else {
        Renderer::new(Theme::default())
    };
    let rendered = renderer.render(&case.markdown, &case.opts);
    fs::write(dir.join(format!("{}.ansi", case.name)), &rendered.ansi)?;
    let mut images = String::new();
    for image in &rendered.images {
        writeln!(images, "{image:?}").unwrap();
    }
    fs::write(dir.join(format!("{}.images", case.name)), images)?;
    Ok(())
}

fn main() {
    let target_ms = env::var("MDBENCH_TIME_MS")
        .ok()
        .and_then(|v| v.parse::<u64>().ok())
        .filter(|&v| v > 0)
        .unwrap_or(DEFAULT_TARGET_MS);
    let target = Duration::from_millis(target_ms);

    let mut filter: Option<String> = None;
    let mut dump_dir: Option<PathBuf> = None;
    let mut args = env::args().skip(1);
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--bench" => {}
            "--dump" => match args.next() {
                Some(dir) => dump_dir = Some(PathBuf::from(dir)),
                None => {
                    eprintln!("--dump requires a directory argument");
                    std::process::exit(2);
                }
            },
            _ if arg.starts_with('-') => {}
            _ => filter = Some(arg),
        }
    }

    let cases: Vec<Case> = build_cases()
        .into_iter()
        .filter(|case| {
            filter
                .as_deref()
                .is_none_or(|needle| case.name.contains(needle))
        })
        .collect();
    if cases.is_empty() {
        eprintln!("no benchmark cases matched the filter");
        return;
    }

    if let Some(dir) = dump_dir {
        if let Err(err) = fs::create_dir_all(&dir) {
            eprintln!("failed to create {}: {err}", dir.display());
            std::process::exit(1);
        }
        for case in &cases {
            if let Err(err) = dump_case(case, &dir) {
                eprintln!("failed to dump {}: {err}", case.name);
                std::process::exit(1);
            }
        }
        println!("dumped {} case(s) to {}", cases.len(), dir.display());
        return;
    }

    let (separate, normal): (Vec<_>, Vec<_>) = cases.into_iter().partition(|case| case.separate);
    let title = format!("matchmaker-markdown render (width Some(80), target {target_ms} ms/stage)");
    print_section(&title, &normal, target);
    print_section(
        "mermaid handler (external mermaid-text crate)",
        &separate,
        target,
    );
}
