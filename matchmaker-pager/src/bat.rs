//! `bat` passthrough and the environment hints that drive it.
//!
//! `mm pager` is spawned by callers (presets, `f:st`'s `lessfilter`) that
//! already decided how the content should be colored, so its `bat` arguments
//! come from the `PG_*` environment first and from `pager.toml` second.

use std::{
    env,
    fs::File,
    io::{self, BufRead, BufReader, Read},
    path::Path,
    process::{Child, ChildStdin, ChildStdout, Command, Stdio},
};

use crate::config::PagerConfig;

/// `bat` args derived from the process env and the pager config.
///
/// Returns `None` to skip bat entirely: `PG_RAW=true` (the caller colors the
/// stream itself) or a `pager.toml` with `bat_opts = []`.
///
/// Args: `PG_FLAGS` set → comma-split with doubled-escape (raw, caller-supplied
/// flags); otherwise the `pager.toml` `bat_opts`. Then `PG_LANG` → `-l`,
/// `PG_FILENAME` → `--file-name`, `HIGHLIGHT_LINE` → `--highlight-line` are
/// appended.
pub fn env_bat_opts(cfg: &PagerConfig) -> Option<Vec<String>> {
    if env_val("PG_RAW").is_some_and(|v| v == "true") {
        return None;
    }

    let mut args = match env_val("PG_FLAGS") {
        Some(flags) => cba::bring::split::split_on_delimiter_with_doubled_escape(&flags, ','),
        None if cfg.bat_opts.is_empty() => return None,
        None => cfg.bat_opts.clone(),
    };
    if let Some(lang) = env_val("PG_LANG") {
        args.push("-l".into());
        args.push(lang);
    }
    if let Some(name) = env_val("PG_FILENAME") {
        args.push("--file-name".into());
        args.push(name);
    }
    if let Some(line) = highlight_line() {
        args.push("--highlight-line".into());
        args.push(line);
    }
    Some(args)
}

/// [`env_bat_opts`] for a stream that has no file name, i.e. piped stdin.
///
/// bat needs a name to detect a language, so a nameless stream is paged raw
/// unless the environment identifies its content: `PG_LANG`/`PG_FILENAME`
/// (which name it) or `PG_FLAGS` alongside `PG_RAW=false` (which owns the
/// flags).
///
/// `PG_RAW=true` and an empty `bat_opts` config still skip bat entirely.
pub fn env_bat_opts_for_stream(cfg: &PagerConfig) -> Option<Vec<String>> {
    let flags_opt_in =
        env_val("PG_RAW").is_some_and(|v| v == "false") && env_val("PG_FLAGS").is_some();
    let hinted = env_val("PG_LANG").is_some() || env_val("PG_FILENAME").is_some() || flags_opt_in;
    if !hinted {
        return None;
    }
    env_bat_opts(cfg)
}

fn env_val(name: &str) -> Option<String> {
    env::var(name).ok().filter(|s| !s.is_empty())
}

/// `HIGHLIGHT_LINE` when it holds a line number.
pub fn highlight_line() -> Option<String> {
    env_val("HIGHLIGHT_LINE").filter(|s| s.chars().all(|c| c.is_ascii_digit()))
}

/// Spawn `bat <opts> [path]` with piped stdin/stdout. With a path, bat opens the
/// file itself (language detection works) and stdin stays unused; without one,
/// the caller feeds the content on a writer thread so a failed spawn can fall
/// back to the raw stream.
pub fn spawn_bat(
    opts: Vec<String>,
    path: Option<&Path>,
) -> io::Result<(Child, ChildStdin, ChildStdout)> {
    // `batcat` is the name Debian and Ubuntu ship.
    let program = cba::broc::has_any(&["batcat", "bat"])
        .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "bat/batcat not found on PATH"))?;
    let mut cmd = Command::new(program);
    cmd.args(&opts).stdin(Stdio::piped()).stdout(Stdio::piped());
    if let Some(path) = path {
        cmd.arg("--").arg(path);
    }
    let mut child = cmd.spawn()?;
    let stdin = child.stdin.take().expect("bat stdin is piped");
    let stdout = child.stdout.take().expect("bat stdout is piped");
    Ok((child, stdin, stdout))
}

/// Returns `true` when `path` has unstaged changes tracked by git.
/// Returns `false` on any error (git absent, not a git repo, etc.).
pub fn has_git_changes(path: &Path) -> bool {
    let dir = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    // git resolves pathspecs from the directory it runs in (`-C dir`), so the
    // pathspec must be relative to that directory (or absolute).
    let pathspec = path.strip_prefix(dir).unwrap_or(path);
    Command::new("git")
        .args(["-C"])
        .arg(dir)
        .args(["diff", "--name-only", "--"])
        .arg(pathspec)
        .output()
        .map(|o| o.status.success() && !o.stdout.is_empty())
        .unwrap_or(false)
}

/// Count the number of lines in `path` by reading through it once.
pub fn count_lines(path: &Path) -> io::Result<usize> {
    let file = File::open(path)?;
    let mut reader = BufReader::new(file);
    let mut count = 0usize;
    let mut buf = Vec::new();
    loop {
        buf.clear();
        match reader.read_until(b'\n', &mut buf) {
            Ok(0) => break,
            Ok(_) => count += 1,
            Err(e) => return Err(e),
        }
    }
    Ok(count)
}

/// A read adapter that yields only lines in the 1-based range `[start, end]`.
/// `end = None` yields everything from `start` onward.
///
/// This is the windowing fallback for a non-terminal stdout without `bat`: the
/// caller asked for `+N` / `-C`, but there is no pager to scroll.
pub struct LineWindowReader<R: BufRead> {
    inner: R,
    current_line: usize,
    start: usize,
    end: Option<usize>,
    pending: Vec<u8>,
}

impl<R: BufRead> LineWindowReader<R> {
    pub fn new(inner: R, start: usize, end: Option<usize>) -> Self {
        Self {
            inner,
            current_line: 1,
            start: start.max(1),
            end,
            pending: Vec::new(),
        }
    }
}

impl<R: BufRead> Read for LineWindowReader<R> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if buf.is_empty() {
            return Ok(0);
        }
        loop {
            // Flush pending bytes from the last accepted line.
            if !self.pending.is_empty() {
                let n = self.pending.len().min(buf.len());
                buf[..n].copy_from_slice(&self.pending[..n]);
                self.pending.drain(..n);
                return Ok(n);
            }
            // Signal EOF when the window is exhausted.
            if let Some(end) = self.end
                && self.current_line > end
            {
                return Ok(0);
            }
            // Read the next source line as raw bytes: the stream may not be UTF-8.
            let mut line = Vec::new();
            match self.inner.read_until(b'\n', &mut line) {
                Ok(0) => return Ok(0),
                Ok(_) => {
                    if self.current_line >= self.start {
                        self.pending = line;
                    }
                    self.current_line += 1;
                }
                Err(e) => return Err(e),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    fn read_window(input: &str, start: usize, end: Option<usize>) -> String {
        let mut window = LineWindowReader::new(BufReader::new(Cursor::new(input)), start, end);
        let mut out = String::new();
        window.read_to_string(&mut out).unwrap();
        out
    }

    #[test]
    fn line_window_reads_the_requested_range() {
        assert_eq!(
            read_window("one\ntwo\nthree\nfour\n", 2, Some(3)),
            "two\nthree\n"
        );
    }

    #[test]
    fn line_window_without_end_reads_to_eof() {
        assert_eq!(read_window("one\ntwo\nthree\n", 2, None), "two\nthree\n");
    }
}
