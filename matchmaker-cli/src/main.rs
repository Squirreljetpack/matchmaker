mod action;
mod clap;
mod config;
mod crokey;
mod execute;
pub mod formatter;
mod list;
mod logger;
#[cfg(feature = "mlua")]
mod lua;
mod parse;
mod paths;
mod register;
mod sort;
mod start;
mod utils;

use clap::*;
use config::PartialConfig;
use logger::*;
use paths::*;
use start::*;
use std::io::IsTerminal;
use utils::*;

use std::{
    io::{self, Write},
    process::{Command as ProcessCommand, Stdio, exit},
    sync::{Arc, OnceLock},
};

use cba::{
    _dbg,
    bait::ResultExt,
    bo::{load_type, load_type_or_default, write_str},
    bog::BogOkExt,
    bring::split::split_on_delimiter_with_doubled_escape,
    broc::CommandExt,
    ebog, ibog,
};

use matchmaker::MatchError;
use matchmaker_partial::Set;

use crate::parse::{get_pairs, try_split_kv};

use mimalloc::MiMalloc;

#[global_allocator]
static GLOBAL: MiMalloc = MiMalloc;

static PAGER_CLIPBOARD: OnceLock<matchmaker::config::ClipboardConfig> = OnceLock::new();

pub(crate) fn set_clipboard_config(cfg: matchmaker::config::ClipboardConfig) {
    let _ = PAGER_CLIPBOARD.set(cfg);
}

fn pager_clipboard_config() -> &'static matchmaker::config::ClipboardConfig {
    PAGER_CLIPBOARD.get_or_init(|| {
        let cfg: crate::config::Config =
            load_type_or_default(default_config_path(), None, |s| toml::from_str(s));
        cfg.clipboard
    })
}

fn write_pager_clipboard(raw: &str) {
    if raw.is_empty() {
        return;
    }
    let cfg = pager_clipboard_config();
    let mut text = raw.to_string();
    if !cfg.copy_trailing_newline && text.ends_with('\n') {
        text.pop();
        if text.ends_with('\r') {
            text.pop();
        }
    }
    if cfg.osc52 {
        if let Err(e) = matchmaker_pager::osc52::set_host_clipboard_universal(&text) {
            log::warn!("Pager OSC 52 clipboard write failed: {e}");
        }
        return;
    }
    let cmd = std::env::var("CLIPcmd")
        .ok()
        .filter(|s| !s.trim().is_empty())
        .or_else(|| guess_clip_cmd().map(|(copy, _)| copy));
    let Some(cmd) = cmd else {
        log::warn!("Pager clipboard copy failed: no clipboard command available");
        return;
    };
    match ProcessCommand::from_script(&cmd, &[])
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
    {
        Ok(mut child) => {
            if let Some(mut stdin) = child.stdin.take() {
                let _ = stdin.write_all(text.as_bytes());
                let _ = stdin.flush();
            }
            let _ = child.wait();
        }
        Err(e) => log::warn!("Pager clipboard command '{cmd}' failed: {e}"),
    }
}

fn handle_config_cmd(cmd: Option<ConfigCmd>) -> ! {
    match cmd.unwrap_or(ConfigCmd::Paths) {
        ConfigCmd::Paths => {
            println!("config: {}", default_config_path().display());
            println!("pager: {}", matchmaker_pager::pager_config_path().display());
            println!("presets: {}", presets_path().display());
            println!("state: {}", state_dir().display());
            println!(
                "env overrides: {prefix}_CONFIG_DIR, {prefix}_STATE_DIR",
                prefix = LIBRARY_FULL.to_uppercase().replace('-', "_"),
            );
            exit(0);
        }
        ConfigCmd::Dump => {
            let cfg_path = default_config_path();
            if io::stdout().is_terminal() {
                if !cfg_path.exists() {
                    if let Err(e) = write_str(cfg_path, crate::config::DEFAULT_CONFIG) {
                        ebog!("Failed to write {cfg_path:?}: {e}");
                        exit(1);
                    }
                    ibog!("Config written to {cfg_path:?}");
                }
                let pager_path = matchmaker_pager::pager_config_path();
                if !pager_path.exists() {
                    if let Err(e) = write_str(&pager_path, include_str!("../assets/pager.toml")) {
                        ebog!("Failed to write {pager_path:?}: {e}");
                        exit(1);
                    }
                    ibog!("Pager config written to {pager_path:?}");
                }
            } else {
                let config: crate::config::Config =
                    load_type_or_default(cfg_path, None, |s| toml::from_str(s));
                let contents =
                    toml::to_string_pretty(&config).expect("failed to serialize to TOML");
                let _ = io::stdout().write_all(contents.as_bytes());
            }
            exit(0);
        }
        ConfigCmd::Check => {
            let mut ok = true;
            let cfg_path = default_config_path();
            if cfg_path.is_file()
                && let Err(e) = load_type(cfg_path, |s| toml::from_str::<crate::config::Config>(s))
            {
                eprintln!("{}: {e}", cfg_path.display());
                ok = false;
            }
            let pager_path = matchmaker_pager::pager_config_path();
            if pager_path.is_file()
                && let Err(e) = load_type(&pager_path, |s| {
                    toml::from_str::<matchmaker_pager::PagerConfig>(s)
                })
            {
                eprintln!("{}: {e}", pager_path.display());
                ok = false;
            }
            if ok {
                println!("ok");
                exit(0);
            }
            exit(1);
        }
    }
}

fn main() {
    // Classic Unix behavior: die with SIGPIPE when a downstream reader
    // (`mm ... | head`) closes the pipe, instead of surfacing EPIPE errors
    // from subsequent writes. Rust ignores the signal by default.
    #[cfg(unix)]
    unsafe {
        libc::signal(libc::SIGPIPE, libc::SIG_DFL)
    };

    #[cfg(feature = "pager")]
    matchmaker_pager::set_default_copy_fn(Arc::new(write_pager_clipboard));

    let (cli, rest_os) = Cli::get_partitioned_args();

    init_logger(
        [cli.quiet, cli.verbose],
        &state_dir().join(format!("{BINARY_SHORT}.log")),
    );
    log::debug!("{cli:?}, {rest_os:?}");

    if let Some(doc) = cli.doc {
        display_doc(doc);
    }

    match cli.command {
        Some(Command::Config { ref cmd }) => handle_config_cmd(cmd.clone()),
        // `pager` owns the rest of the command line and runs before the config
        // is loaded: a fast path that does not touch the TUI.
        Some(Command::Pager { .. }) => matchmaker_pager::display::run(&rest_os),
        Some(Command::Image {
            ref path,
            ref options,
        }) => handle_image(path, options),
        Some(Command::Preset {
            ref name,
            list,
            ref download,
        }) => {
            if let Some(folder) = download {
                // Empty string here means "download all"; a non-empty value is
                // a folder name or a file preset (with or without `.toml`).
                handle_download(folder, &["jpg", "png", "gif", "gitignore", "gitattributes"]);
            }

            if list {
                let presets_dir = presets_path();
                match preset_paths() {
                    Ok(paths) => {
                        let stdout = io::stdout();
                        let mut stdout = stdout.lock();
                        for path in paths {
                            if writeln!(stdout, "{}", path.display()).is_err() {
                                break;
                            }
                        }
                        exit(0);
                    }
                    Err(error) => {
                        eprintln!(
                            "failed to list presets in {}: {error}",
                            presets_dir.display()
                        );
                        exit(1);
                    }
                }
            }

            if let Some(name) = name {
                let path = preset_file(name);
                if !path.is_file() {
                    exit(1);
                }
                // Quiet probes only need the exit code.
                if cli.quiet == 0 {
                    println!("{}", path.display());
                }
                exit(0);
            }
        }
        None => {}
    }

    let config_args: Vec<String> = rest_os
        .into_iter()
        .map(|s| s.to_string_lossy().into_owned())
        .collect();

    // get config overrides
    let partial = if config_args.is_empty() {
        None
    } else {
        Some(get_partial(config_args).__ebog())
    };

    let no_read = cli.no_read;
    let list = cli.list.clone();
    let context = cli.context as usize;
    // get config
    let config = enter(cli, partial).__ebog();

    // `--list`: output the command's output without starting the matcher
    if let Some(l) = &list {
        if l.is_empty() {
            crate::list::list(config)
        } else {
            crate::list::list_arg(config, l)
        }
    }

    // begin
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .expect("tokio runtime");
    match runtime.block_on(start(config, no_read, context)) {
        Ok(_) => {
            log::debug!("Execution Complete");
        }
        Err(err) => match err {
            MatchError::Abort(i) => {
                exit(i);
            }
            MatchError::Become(code) => {
                exit(code as i32);
            }
            MatchError::EventLoopClosed => {
                exit(125);
            }
            MatchError::TUIError(e) => {
                ebog!("TUI"; "{e}");
                // Hard failure; 2 keeps it disjoint from user aborts
                // (`Quit`) and the no-match codes.
                exit(2)
            }
            MatchError::NoMatch => {
                let e = std::mem::take(&mut *CHUNK_ERROR.lock().unwrap());
                if e.is_empty() {
                    ebog!("NoMatch");
                    exit(148);
                } else {
                    ebog!("ChunkError"; "{e}");
                    exit(144);
                }
            }
            _ => unreachable!(),
        },
    };
}

fn get_partial(config_args: Vec<String>) -> anyhow::Result<PartialConfig> {
    let split = get_pairs(config_args)?;
    log::trace!("{split:?}");
    let mut partial = PartialConfig::default();
    for (path, val) in split {
        if !path.is_empty() && (path[0] == "env" || path[0] == "envs") {
            cba::wbog!(
                "Ignoring manual override of environment variables via CLI: {}",
                path.join(".")
            );
            continue;
        }

        let parts = {
            let mut parts = split_on_delimiter_with_doubled_escape(&val, ',');
            let is_binds = path.len() == 1 && ["binds", "b"].contains(&path[0].as_ref());
            try_split_kv(&mut parts, is_binds)?;
            parts
        };

        _dbg!(&path; &parts);
        partial
            .set(path.as_slice(), &parts)
            .prefix(format!("Invalid value for {}", path.join(".")))?;
    }

    Ok(partial)
}

/// Render the built-in documentation selected by `--doc` through the `pager.toml`
/// markdown skin, paging it when stdout is a terminal.
fn display_doc(doc: Doc) -> ! {
    let md = doc.text();

    // a broken pager.toml falls back to the built-in palette
    let width = std::io::stdout()
        .is_terminal()
        .then(|| crossterm::terminal::size().map_or(80, |(w, _)| w as usize));
    let pager_cfg = matchmaker_pager::pager_cfg();
    let doc = pager_cfg.markdown.render(md, width);
    if cfg!(feature = "pager") && std::io::stdout().is_terminal() {
        #[cfg(feature = "image")]
        let protocol = pager_cfg.image_protocol;
        #[cfg(not(feature = "image"))]
        let protocol = matchmaker::config::ImageProtocol::Auto;
        matchmaker_pager::page_markdown(&doc.ansi, doc.images, None, protocol, pager_cfg);
        exit(0);
    }
    print!("{}", doc.ansi);
    exit(0)
}
