//! `mm pager`: the standalone command-line surface of the pager.
//!
//! ```text
//! mm pager [OPTIONS] [+OFFSET] [--] [PATHS...]
//! ```
//!
//! Each path is dispatched in order: directory (a two-level tree, or the
//! `display_directory` command from `pager.toml`), image, markdown, then text;
//! with no paths, reads stdin.

use std::io::IsTerminal;
use std::{
    ffi::OsString,
    path::{Path, PathBuf},
    process::exit,
};

use std::env;
#[cfg(any(feature = "image", feature = "markdown"))]
use std::io::Write;
#[cfg(feature = "tail")]
use std::sync::{Arc, atomic::AtomicBool};

use crate::{config::pager_cfg, core::PagerOpts};

/// Printed by `-h` / `--help`.
const HELP: &str = "\
Page a file, directory, markdown document, image, or stdin.

Usage: mm pager [-C [NUM]] [+OFFSET] [--] [PATHS...]

Arguments:
  +OFFSET              Where to open
                         +N    Scroll to line N (1-based)
                         +Np   Scroll to N% of total lines
                         +F    Feed the whole file, scroll to the end, follow growth
                         +NF   Feed the last N lines, then follow growth
  [PATHS...]           Reads stdin if omitted

Options:
  -C [NUM]             Lines of context around the target line (defaults to 0)
  -h, --help           Print help
  --                   Disambiguate options from PATHS\n";

/// A parsed `mm pager` command line.
#[derive(Debug, Default, PartialEq)]
struct Args {
    /// `+N`, `+Np`, `+F`, or `+NF`.
    offset: Option<String>,
    /// `-C [NUM]`: lines of context around the `+OFFSET` target line.
    context: Option<usize>,
    paths: Vec<PathBuf>,
}

impl Args {
    /// Parse the pager arguments. `-h` / `--help` prints the usage and exits 0;
    /// the caller reports a returned error with exit status 2.
    fn parse(args: &[OsString]) -> Result<Self, String> {
        // Everything after the first `--` is a positional argument.
        let (options, tail) = match args.iter().position(|arg| arg == "--") {
            Some(split) => (&args[..split], &args[split + 1..]),
            None => (args, &[][..]),
        };

        let mut parsed = Self::default();
        let mut positional: Vec<OsString> = Vec::new();
        let mut i = 0;
        while i < options.len() {
            let arg = &options[i];
            let s = arg.to_string_lossy();
            match s.as_ref() {
                "-h" | "--help" => {
                    print!("{HELP}");
                    exit(0);
                }
                "-C" => {
                    // A bare `-C` means no context lines. A following `+OFFSET`
                    // is the offset argument, not the context count.
                    let next = options
                        .get(i + 1)
                        .map(|next| next.to_string_lossy())
                        .filter(|next| !next.starts_with('+'))
                        .and_then(|next| next.parse().ok());
                    match next {
                        Some(value) => {
                            parsed.context = Some(value);
                            i += 1;
                        }
                        None => parsed.context = Some(0),
                    }
                }
                _ => {
                    if let Some(value) = s.strip_prefix("-C=") {
                        parsed.context =
                            Some(value.parse().map_err(|_| {
                                format!("mm pager: invalid value for -C=: '{value}'")
                            })?);
                    } else if s.starts_with('+') {
                        parsed.offset = Some(s.into_owned());
                    } else {
                        positional.push(arg.clone());
                    }
                }
            }
            i += 1;
        }
        positional.extend_from_slice(tail);
        parsed.paths = positional.into_iter().map(PathBuf::from).collect();
        Ok(parsed)
    }
}

/// Parse `mm pager` arguments and run them to completion.
pub fn run(args: &[OsString]) -> ! {
    let args = match Args::parse(args) {
        Ok(args) => args,
        Err(message) => {
            eprintln!("{message}");
            exit(2);
        }
    };
    if let Some(offset) = &args.offset
        && let Err(message) = parse_offset(offset, None)
    {
        eprintln!("{message}");
        exit(2);
    }
    let cfg = pager_cfg();

    if args.paths.is_empty() {
        exit(text_dispatch(None, &args));
    }

    let mut exit_code = 0;
    for path in &args.paths {
        if dispatch_path(path, &args, cfg) != 0 {
            exit_code = 1;
        }
    }
    exit(exit_code)
}

fn dispatch_path(path: &Path, args: &Args, cfg: &crate::config::PagerConfig) -> i32 {
    if path.is_dir() {
        // A caller that probes `mm pager` with a directory (a preview script
        // falling back to its own rules) turns directory dispatch off and reads
        // the exit code, so refuse quietly.
        if env_var("PG_DIRECTORY").as_deref() == Some("false") {
            return 1;
        }
        return crate::directory::display_directory(path, cfg.display_directory.as_deref());
    }
    #[cfg(feature = "image")]
    if let Some(code) = image_dispatch(path, cfg) {
        return code;
    }
    #[cfg(feature = "markdown")]
    if markdown_candidate(path, args) {
        return markdown_path(path);
    }
    text_dispatch(Some(path), args)
}

/// Show `path` as an image when it looks like one and rendering was not
/// redirected elsewhere: `PG_IMAGE=false`, `PG_MARKDOWN=true`, or `PG_RAW=true`.
/// Returns the exit code when the path was handled, `None` to fall through.
#[cfg(feature = "image")]
fn image_dispatch(path: &Path, cfg: &crate::config::PagerConfig) -> Option<i32> {
    if env_var("PG_IMAGE").as_deref() == Some("false")
        || env_var("PG_MARKDOWN").as_deref() == Some("true")
        || wants_raw_stream()
    {
        return None;
    }
    matchmaker::preview::image::PreviewFormat::from_path(path)?;

    if is_interactive() {
        if let Some(code) = check_forced_tty(interactive_env()) {
            return Some(code);
        }
        // A decode failure falls through to the text pipeline.
        #[cfg(feature = "minus")]
        match crate::image::try_show_image(path, &[], cfg.image_protocol, cfg) {
            Ok(true) => return Some(0),
            Ok(false) => {
                eprintln!("mm pager: failed to open interactive pager on TTY");
                return Some(1);
            }
            Err(()) => {}
        }
        #[cfg(not(feature = "minus"))]
        let _ = cfg;
        None
    } else {
        // Captured output (a matchmaker preview) or PG_INTERACTIVE=false: emit
        // the header the preview parser understands instead of drawing anything.
        let header = matchmaker::preview::image::path_header(path, None)?;
        let mut stdout = std::io::stdout();
        let _ = write!(stdout, "{header}");
        let _ = stdout.flush();
        Some(0)
    }
}

/// Whether `path` should be rendered as markdown.
#[cfg(feature = "markdown")]
fn markdown_candidate(path: &Path, args: &Args) -> bool {
    if args.offset.is_some() || wants_raw_stream() || wants_text_env() {
        return false;
    }
    match env_var("PG_MARKDOWN").as_deref() {
        Some("false") => false,
        Some("true") => true,
        _ => is_markdown_path(path),
    }
}

#[cfg(feature = "markdown")]
fn is_markdown_path(path: &Path) -> bool {
    path.extension()
        .and_then(|ext| ext.to_str())
        .is_some_and(is_markdown_language)
}

#[cfg(feature = "markdown")]
fn is_markdown_language(language: &str) -> bool {
    language.eq_ignore_ascii_case("md") || language.eq_ignore_ascii_case("markdown")
}

/// Read and render a markdown file, paging it or printing its ANSI form.
#[cfg(feature = "markdown")]
fn markdown_path(path: &Path) -> i32 {
    let content = match std::fs::read_to_string(path) {
        Ok(content) => content,
        Err(e) => {
            eprintln!("mm pager: cannot read {}: {e}", path.display());
            return 1;
        }
    };
    page_markdown_text(&content, path.parent())
}

/// Render markdown and page it on a terminal, or print the rendered ANSI when
/// non-interactive.
#[cfg(feature = "markdown")]
fn page_markdown_text(markdown: &str, base_dir: Option<&Path>) -> i32 {
    let cfg = pager_cfg();
    let interactive = is_interactive();
    let paged = interactive
        || env_var("FS_PAGED").is_some_and(|v| v.eq_ignore_ascii_case("true") || v == "1");
    let overflow = env_var("PG_TABLE_OVERFLOW")
        .as_deref()
        .and_then(crate::config::TableOverflowSetting::parse)
        .unwrap_or(cfg.markdown.table_overflow)
        .resolve(paged);
    let doc = cfg
        .markdown
        .render_with_overflow(markdown, markdown_width(interactive), overflow);
    if interactive {
        if let Some(code) = check_forced_tty(interactive_env()) {
            return code;
        }
        #[cfg(feature = "image")]
        let protocol = cfg.image_protocol;
        #[cfg(not(feature = "image"))]
        let protocol = matchmaker::config::ImageProtocol::Auto;
        if crate::markdown::page_markdown(&doc.ansi, doc.images, base_dir, protocol, cfg) {
            0
        } else {
            eprintln!("mm pager: failed to open interactive pager on TTY");
            1
        }
    } else {
        let mut stdout = std::io::stdout();
        let _ = stdout.write_all(doc.ansi.as_bytes());
        let _ = stdout.flush();
        0
    }
}

/// Terminal width when interactive; `COLUMNS` when non-interactive (set by
/// matchmaker for preview panes), otherwise the renderer's default.
#[cfg(feature = "markdown")]
fn markdown_width(interactive: bool) -> Option<usize> {
    if interactive {
        Some(crossterm::terminal::size().map_or(80, |(width, _)| width as usize))
    } else {
        env_var("COLUMNS")
            .and_then(|columns| columns.parse().ok())
            .filter(|columns| *columns > 0)
    }
}

/// Page the input as text: colorized by bat when requested and installed,
/// windowed by `+N` / `-C` when stdout is not a terminal.
fn text_dispatch(path: Option<&Path>, args: &Args) -> i32 {
    let cfg = pager_cfg();

    // Piped stdin carries no name, so its bat opts are taken before the
    // file-oriented mutations below and gated on an explicit content hint.
    #[cfg(feature = "bat")]
    let stdin_bat = crate::bat::env_bat_opts_for_stream(cfg);
    #[cfg(not(feature = "bat"))]
    let stdin_bat: Option<Vec<String>> = None;
    #[cfg(feature = "bat")]
    let mut bat = crate::bat::env_bat_opts(cfg);
    #[cfg(not(feature = "bat"))]
    let mut bat: Option<Vec<String>> = None;

    let (follow, follow_tail, target_line) = match &args.offset {
        Some(offset) => match parse_offset(offset, path) {
            Ok(parsed) => parsed,
            Err(message) => {
                eprintln!("{message}");
                return 2;
            }
        },
        None => (false, None, None),
    };

    // smart_changes: add --style=+changes or --style=-changes based on whether
    // the file has git changes. Skipped for follow mode.
    if !follow
        && cfg.smart_changes
        && let Some(path) = path
    {
        let style = if has_git_changes(path) {
            "--style=+changes"
        } else {
            "--style=-changes"
        };
        add_bat_args(&mut bat, [style.to_string()]);
    }

    let interactive = interactive_env();
    let is_tty = interactive.unwrap_or_else(|| std::io::stdout().is_terminal());

    if follow {
        return follow_mode(path, follow_tail, stdin_bat, bat, cfg, interactive);
    }

    // Non-follow: bat line-range / highlight args and the pager scroll.
    let (scroll_to, fallback_range) = match target_line {
        Some(line) if is_tty => {
            // The pager always receives the whole document; +N only controls
            // the initial scroll, and -C highlights the target line.
            match args.context {
                None => (Some(line.saturating_sub(1)), None),
                Some(context) => {
                    add_bat_args(&mut bat, ["--highlight-line".to_string(), line.to_string()]);
                    let start = line.saturating_sub(context).max(1);
                    (Some(start.saturating_sub(1)), None)
                }
            }
        }
        Some(line) => {
            // Windowed output for a redirected stdout.
            match args.context {
                None => {
                    add_bat_args(&mut bat, ["--line-range".to_string(), format!("{line}:")]);
                    (None, Some((line, None)))
                }
                Some(0) => {
                    add_bat_args(&mut bat, ["--highlight-line".to_string(), line.to_string()]);
                    (None, None)
                }
                Some(context) => {
                    let start = line.saturating_sub(context).max(1);
                    let end = line + context;
                    add_bat_args(
                        &mut bat,
                        [
                            "--highlight-line".to_string(),
                            line.to_string(),
                            "--line-range".to_string(),
                            format!("{start}:{end}"),
                        ],
                    );
                    (None, Some((start, Some(end))))
                }
            }
        }
        None => (None, None),
    };

    let opts = PagerOpts {
        scroll_to,
        fallback_range,
        interactive,
        ..Default::default()
    };
    match path {
        None => {
            // Markdown on stdin: PG_MARKDOWN=true, or a PG_LANG hint naming markdown.
            #[cfg(feature = "markdown")]
            if target_line.is_none() && stdin_is_markdown() {
                let mut markdown = String::new();
                if let Err(e) = std::io::Read::read_to_string(&mut std::io::stdin(), &mut markdown)
                {
                    eprintln!("mm pager: cannot read stdin: {e}");
                    return 1;
                }
                return page_markdown_text(&markdown, None);
            }
            if let Some(code) = check_forced_tty(interactive) {
                return code;
            }
            match crate::core::page_reader(std::io::stdin(), false, cfg, stdin_bat, opts) {
                Ok(_) => 0,
                Err(e) => {
                    eprintln!("mm pager: {e}");
                    1
                }
            }
        }
        Some(path) => {
            if let Some(code) = check_forced_tty(interactive) {
                return code;
            }
            match crate::core::page_file(path, cfg, bat, opts) {
                Ok(true) => 0,
                Ok(false) => 1,
                Err(e) => {
                    eprintln!("mm pager: cannot open {}: {e}", path.display());
                    1
                }
            }
        }
    }
}

/// Whether piped stdin should be rendered as markdown: `PG_MARKDOWN=true`, or a
/// `PG_LANG` hint naming markdown, unless `PG_MARKDOWN=false` was requested.
#[cfg(feature = "markdown")]
fn stdin_is_markdown() -> bool {
    match env_var("PG_MARKDOWN").as_deref() {
        Some("false") => false,
        Some("true") => true,
        _ => env_var("PG_LANG").is_some_and(|lang| is_markdown_language(&lang)),
    }
}

/// Page a live stream: replay the file (or its last `N` lines, then tail it) and
/// auto-scroll to the end.
fn follow_mode(
    path: Option<&Path>,
    tail: Option<usize>,
    stdin_bat: Option<Vec<String>>,
    bat: Option<Vec<String>>,
    cfg: &crate::config::PagerConfig,
    interactive: Option<bool>,
) -> i32 {
    if let Some(code) = check_forced_tty(interactive) {
        return code;
    }
    let opts = PagerOpts {
        follow: true,
        interactive,
        ..Default::default()
    };
    let Some(path) = path else {
        // Follow stdin: no file to replay or watch; auto-scroll only.
        return match crate::core::page_reader(std::io::stdin(), false, cfg, stdin_bat, opts) {
            Ok(_) => 0,
            Err(_) => 1,
        };
    };

    #[cfg(feature = "tail")]
    {
        let mut bat = bat;
        let name = path.to_string_lossy().into_owned();
        add_bat_args(&mut bat, ["--file-name".to_string(), name]);
        let stop = Arc::new(AtomicBool::new(false));
        let tailer = match crate::tail::FileTailer::new(path, stop.clone(), tail) {
            Ok(tailer) => tailer,
            Err(e) => {
                eprintln!("mm pager: cannot open {}: {e}", path.display());
                return 1;
            }
        };
        let opts = PagerOpts {
            follow: true,
            stop: Some(stop),
            interactive,
            ..Default::default()
        };
        match crate::core::page_reader(tailer, false, cfg, bat, opts) {
            Ok(_) => 0,
            Err(_) => 1,
        }
    }
    #[cfg(not(feature = "tail"))]
    {
        // Without live tailing the file is paged as-is.
        let _ = tail;
        match crate::core::page_file(path, cfg, bat, opts) {
            Ok(true) => 0,
            Ok(false) => 1,
            Err(e) => {
                eprintln!("mm pager: cannot open {}: {e}", path.display());
                1
            }
        }
    }
}

/// Interpret `+N`, `+Np`, `+F`, or `+NF` as
/// `(follow, last-N-lines, target-line)`.
fn parse_offset(
    offset: &str,
    path: Option<&Path>,
) -> Result<(bool, Option<usize>, Option<usize>), String> {
    let s = offset.trim_start_matches('+');
    if let Some(n_str) = s.strip_suffix(['f', 'F']) {
        let tail = if n_str.is_empty() {
            None
        } else {
            Some(n_str.parse().map_err(|_| invalid_offset(offset))?)
        };
        return Ok((true, tail, None));
    }
    if let Some(pct_str) = s.strip_suffix(['p', 'P']) {
        let pct: usize = pct_str.parse().map_err(|_| invalid_offset(offset))?;
        // A percentage needs a file to measure.
        let target = path.and_then(|path| {
            let total = line_count(path);
            (total > 0).then(|| (total * pct / 100).max(1))
        });
        return Ok((false, None, target));
    }
    let line = s.parse().map_err(|_| invalid_offset(offset))?;
    Ok((false, None, Some(line)))
}

fn invalid_offset(offset: &str) -> String {
    format!("mm pager: invalid offset '{offset}' (expected +N, +Np, +F or +NF)")
}

/// Total lines in `path`, or 0 when they cannot be counted.
fn line_count(path: &Path) -> usize {
    #[cfg(feature = "bat")]
    return crate::bat::count_lines(path).unwrap_or(0);
    #[cfg(not(feature = "bat"))]
    {
        let _ = path;
        0
    }
}

/// Whether `path` has unstaged git changes; `false` when git cannot say.
fn has_git_changes(path: &Path) -> bool {
    #[cfg(feature = "bat")]
    return crate::bat::has_git_changes(path);
    #[cfg(not(feature = "bat"))]
    {
        let _ = path;
        false
    }
}

/// Append bat args, if bat is going to run at all.
fn add_bat_args(bat: &mut Option<Vec<String>>, extra: impl IntoIterator<Item = String>) {
    if let Some(opts) = bat {
        opts.extend(extra);
    }
}

/// Env var value, ignoring unset and empty.
fn env_var(name: &str) -> Option<String> {
    env::var(name).ok().filter(|value| !value.is_empty())
}

fn parse_interactive(value: Option<&str>) -> Option<bool> {
    match value {
        Some("true") => Some(true),
        Some("false") => Some(false),
        _ => None,
    }
}

/// `PG_INTERACTIVE` override: `Some(true)` forces interactive paging via
/// `/dev/tty` (or stderr), `Some(false)` forces dumping to stdout, and `None`
/// probes whether stdout is a terminal.
fn interactive_env() -> Option<bool> {
    parse_interactive(env_var("PG_INTERACTIVE").as_deref())
}

fn is_interactive() -> bool {
    interactive_env().unwrap_or_else(|| std::io::stdout().is_terminal())
}

fn check_forced_tty(interactive: Option<bool>) -> Option<i32> {
    if interactive == Some(true) && !crate::core::minus_available() {
        let msg = if cfg!(feature = "minus") {
            "mm pager: PG_INTERACTIVE=true requested, but no TTY is available"
        } else {
            "mm pager: PG_INTERACTIVE=true requires the minus feature"
        };
        log::error!("{msg}");
        eprintln!("{msg}");
        return Some(1);
    }
    None
}

/// `PG_RAW=true`: page the bytes as they are, without rendering.
#[cfg(any(feature = "image", feature = "markdown"))]
fn wants_raw_stream() -> bool {
    env_var("PG_RAW").as_deref() == Some("true")
}

/// Whether the caller asked for text through the hints bat consumes
/// (`HIGHLIGHT_LINE`, `PG_LANG`, `PG_FLAGS`). Markdown renders as plain text so
/// a line-addressed request keeps its target.
#[cfg(feature = "markdown")]
fn wants_text_env() -> bool {
    env_var("HIGHLIGHT_LINE").is_some_and(|line| line.chars().all(|c| c.is_ascii_digit()))
        || env_var("PG_LANG").is_some()
        || env_var("PG_FLAGS").is_some()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(args: &[&str]) -> Result<Args, String> {
        Args::parse(&args.iter().map(OsString::from).collect::<Vec<_>>())
    }

    #[test]
    fn parses_scroll_and_context_around_a_separator() {
        let args = parse(&["-C", "5", "+120", "--", "file.rs"]).unwrap();
        assert_eq!(args.offset.as_deref(), Some("+120"));
        assert_eq!(args.context, Some(5));
        assert_eq!(args.paths, vec![PathBuf::from("file.rs")]);
    }

    #[test]
    fn bare_context_means_zero_lines() {
        let args = parse(&["+3", "-C"]).unwrap();
        assert_eq!(args.context, Some(0));
        assert_eq!(args.offset.as_deref(), Some("+3"));
    }

    #[test]
    fn context_does_not_swallow_the_offset() {
        let args = parse(&["-C", "+3"]).unwrap();
        assert_eq!(args.context, Some(0));
        assert_eq!(args.offset.as_deref(), Some("+3"));
    }

    #[test]
    fn options_after_the_separator_are_paths() {
        let args = parse(&["--", "-C"]).unwrap();
        assert_eq!(args.context, None);
        assert_eq!(args.paths, vec![PathBuf::from("-C")]);
    }

    #[test]
    fn accepts_multiple_paths() {
        let args = parse(&["+3", "--", "a.rs", "b.md"]).unwrap();
        assert_eq!(args.offset.as_deref(), Some("+3"));
        assert_eq!(
            args.paths,
            vec![PathBuf::from("a.rs"), PathBuf::from("b.md")]
        );
    }

    #[test]
    fn offsets_parse_into_follow_and_line_targets() {
        assert_eq!(parse_offset("+12", None), Ok((false, None, Some(12))));
        assert_eq!(parse_offset("+F", None), Ok((true, None, None)));
        assert_eq!(parse_offset("+20f", None), Ok((true, Some(20), None)));
        assert_eq!(parse_offset("+50p", None), Ok((false, None, None)));
        assert!(parse_offset("+x", None).is_err());
        assert!(parse_offset("+xp", None).is_err());
    }

    #[test]
    fn parse_interactive_honors_explicit_booleans() {
        assert_eq!(parse_interactive(Some("true")), Some(true));
        assert_eq!(parse_interactive(Some("false")), Some(false));
        assert_eq!(parse_interactive(Some("")), None);
        assert_eq!(parse_interactive(None), None);
    }
}
