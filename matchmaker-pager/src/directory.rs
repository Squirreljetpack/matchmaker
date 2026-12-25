//! Directory listing for `mm pager`: the `display_directory` command from
//! `pager.toml`, or a built-in two-level tree when it is unset.

use std::io::IsTerminal;
use std::{
    fs::{DirEntry, read_dir},
    io::{self, Write},
    path::Path,
    process::Command,
};

/// Tree glyphs for an entry with following siblings and for the last one.
const BRANCH: &str = "├── ";
const LAST: &str = "└── ";

/// How many levels below the directory the tree descends.
const DEPTH: usize = 2;

/// List `path` and return its exit code. `command` overrides the built-in
/// two-level tree; an empty command is an error, since the text pipeline has
/// nothing useful to show for a directory.
pub fn display_directory(path: &Path, command: Option<&[String]>) -> i32 {
    let Some(command) = command else {
        return match list_tree(path) {
            Ok(()) => 0,
            Err(e) => {
                eprintln!("mm pager: failed to list {}: {e}", path.display());
                1
            }
        };
    };
    let Some((program, command_args)) = command.split_first() else {
        // A caller (e.g. the shipped preview script) probes `mm pager` with a
        // directory and falls back on the exit code, so stay quiet when stdout
        // is captured.
        if std::io::stdout().is_terminal() {
            eprintln!(
                "mm pager: {} is a directory and display_directory is empty",
                path.display()
            );
        }
        return 1;
    };
    let status = Command::new(program).args(command_args).arg(path).status();
    match status {
        Ok(status) => status.code().unwrap_or(1),
        Err(e) => {
            eprintln!("mm pager: failed to run {program}: {e}");
            1
        }
    }
}

/// Print `path` and the two levels below it as a tree.
fn list_tree(root: &Path) -> io::Result<()> {
    let stdout = io::stdout();
    let mut out = stdout.lock();
    writeln!(out, "{}", root.display())?;
    write_children(&mut out, &read_dir_sorted(root), "", 1)
}

/// Print one level of entries under `stem`, descending into directories until
/// `level` reaches [`DEPTH`]. Each entry takes a hook, while a directory with
/// following siblings continues its children's stem with a vertical line.
fn write_children(
    out: &mut impl Write,
    entries: &[DirEntry],
    stem: &str,
    level: usize,
) -> io::Result<()> {
    for (i, entry) in entries.iter().enumerate() {
        let last = i + 1 == entries.len();
        writeln!(
            out,
            "{stem}{}{}",
            if last { LAST } else { BRANCH },
            entry.file_name().to_string_lossy()
        )?;
        if level < DEPTH && entry.file_type().map(|t| t.is_dir()).unwrap_or(false) {
            let continuation = if last { "    " } else { "│   " };
            write_children(
                out,
                &read_dir_sorted(&entry.path()),
                &format!("{stem}{continuation}"),
                level + 1,
            )?;
        }
    }
    Ok(())
}

/// Directory entries sorted by name; an unreadable directory lists as empty.
fn read_dir_sorted(dir: &Path) -> Vec<DirEntry> {
    let mut entries = read_dir(dir)
        .map(|entries| entries.flatten().collect::<Vec<_>>())
        .unwrap_or_default();
    entries.sort_by_key(|entry| entry.file_name());
    entries
}
