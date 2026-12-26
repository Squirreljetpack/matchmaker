use std::io::IsTerminal;
use std::{
    cell::Cell,
    collections::{HashMap, VecDeque},
    io::Read,
    path::Path,
    process::{Command, Stdio, exit},
    str::FromStr,
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

use crate::execute::{self, CommandStrategy};
use crate::{
    action::{ActionContext, MMAction, MMState, action_handler},
    clap::Cli,
    config::{Config, MatcherConfig, MouseConfig, PartialConfig, StartConfig},
    formatter::format_cli,
    paths::{canonicalize, default_config_path, last_key_path},
    register::MMExt,
    sort::init_mm_sort,
    utils::guess_editor_cmd,
};

use cba::{
    _wbog,
    bait::{OptionExt, ResultExt, TransformExt},
    bo::{
        MapReaderError, load_type_or_default, map_chunks, map_reader_lines, read_to_chunks,
        write_str,
    },
    bog::BogOkExt,
    ebog, ibog, prints, wbog,
};
use cba::{
    bo::load_type,
    broc::{CommandExt, EnvVars},
};
use log::debug;
use matchmaker::{
    Action, Color, Either, MatchError, Matchmaker, PickOptions, SSS, Style, bindmap,
    binds::{BindMap, BindMapExt, Trigger},
    config::{CommandSetting, EnvValue, PreviewConfig},
    config_mm::{ConfigInjector, ConfigPreprocessedData, OddEnds},
    event::{EventLoop, RenderSender},
    make_previewer,
    message::{BindDirective, Event, Interrupt},
    nucleo::{Column, ColumnData, Line, Span, injector::Injector},
    preview::AppendOnly,
    render::ClickTarget,
    ui::toast,
};
use matchmaker_partial::Apply;

pub fn enter(cli: Cli, partial: Option<PartialConfig>) -> anyhow::Result<Config> {
    if cli.test_keys {
        crate::crokey::main();
        exit(0);
    }

    let dump_config = cli.dump_config;

    let cfg_path = if let Some(p) = &cli.config {
        Path::new(p)
    } else {
        default_config_path()
    };

    if dump_config && std::io::stdout().is_terminal() {
        // if stdout: dump the default cfg with comments if not existing
        if !cfg_path.exists() {
            write_str(cfg_path, crate::config::DEFAULT_CONFIG)?;
            ibog!("Config written to {cfg_path:?}");
        }
        let pager_path = matchmaker_pager::pager_config_path();
        if !pager_path.exists() {
            write_str(&pager_path, include_str!("../assets/pager.toml"))?;
            ibog!("Pager config written to {pager_path:?}");
        }
        exit(0)
    }

    #[cfg(debug_assertions)]
    if cli.config.is_none() {
        #[cfg(target_os = "windows")]
        write_str(cfg_path, include_str!("../assets/win.dev.toml")).unwrap();

        #[cfg(not(target_os = "windows"))]
        write_str(cfg_path, include_str!("../assets/dev.toml")).unwrap();
    }

    let mut config: Config = if cli.config.is_some() {
        load_type(cfg_path, |s| toml::from_str(s))._ebog().or_exit()
    } else {
        load_type_or_default(cfg_path, None, |s| toml::from_str(s))
    };
    // check config
    if config.base.is_some() {
        wbog!("'base' field is not supported in the main config.");
    }

    #[cfg(not(debug_assertions))]
    log::trace!("Initial cfg: {config:?}");

    // Resolve `-o` paths: a preset name (`ps`, `zellij/session`, `man`) resolves
    // to its platform's `main.toml` first, then to its platform-prefixed file,
    // then to the literal path.
    let mut overrides = Vec::with_capacity(cli.r#override.len());
    for mut p in cli.r#override {
        if p.is_relative() && p.extension().is_none() {
            p = crate::paths::preset_file(&p);
        }
        // no recursion because tail bad
        let o: PartialConfig = load_type(&p, |s| toml::from_str(s))?;
        overrides.push((p, o));
    }

    // An override with an empty `base` is a patch that layers onto whatever
    // config is loaded, so it leaves the default preset alone.
    let patch_first = overrides
        .first()
        .is_some_and(|(_, o)| o.base.as_ref().is_some_and(|s| s.as_os_str().is_empty()));

    // Apply the default file-picker preset when running without `--config`, with
    // no `-o` overrides, or with a leading patch, so presets and `--config` files
    // never inherit its columns, start command, abort_empty, or file previewer.
    if cli.config.is_none() && (overrides.is_empty() || patch_first) {
        let preset: PartialConfig = toml::from_str(crate::config::DEFAULT_PRESET)
            .expect("embedded default preset must parse");
        config.apply(preset);
    }

    // apply overrides
    for (p, o) in overrides {
        // MM_OVERRIDE must always reflect the current override path: force it so a
        // stale MM_OVERRIDE inherited from the parent environment cannot shadow it,
        // and canonicalize so `dirname "$MM_OVERRIDE"` in preset commands is always
        // absolute regardless of how the override path was given.
        let mut override_env = EnvValue::new(
            canonicalize(&p)
                .unwrap_or_else(|_| p.clone())
                .to_string_lossy()
                .to_string(),
        );
        override_env.force = true;
        // `-o` is repeatable and applied in order, so the last override is the
        // one commands are relative to.
        config.envs.insert("MM_OVERRIDE".to_string(), override_env);

        if let Some(q) = &o.base
            && !q.as_os_str().is_empty()
        {
            let base =
                crate::paths::resolve_platform_file(&p.parent().unwrap_or(Path::new("")).join(q));
            let o: PartialConfig = load_type(base, |s| toml::from_str(s))?;
            if o.base.is_some() {
                _wbog!("Ignoring 'base' field in nested override.");
            }
            #[cfg(not(debug_assertions))]
            log::trace!("base: {o:?}");
            config.apply(o);
        }

        #[cfg(not(debug_assertions))]
        log::trace!("override: {o:?}");
        config.apply(o);
    }

    #[cfg(debug_assertions)]
    {
        config.tui.clear_on_exit = false;
    }
    if let Some(partial) = partial {
        log::trace!("Applying cli overrides: {partial:?}");
        config.apply(partial); // resolve config.exit first
    }

    if cli.last_key {
        let path = config
            .exit
            .last_key_path
            .as_deref()
            .unwrap_or(last_key_path());

        match std::fs::read_to_string(path)
            .ok()
            .map(|s| s.trim().to_string())
        {
            Some(s) if !s.is_empty() => {
                prints!(s);
                exit(0);
            }
            _ => exit(1),
        }
    }

    if !cli.args.is_empty() {
        if !std::io::stdin().is_terminal() && !cli.no_read {
            eprintln!(
                "warning: trailing arguments provided but input is piped. ignoring trailing arguments."
            );
        }
        *COMMAND_ARGS.lock().unwrap() = cli.args;
    }

    if cli.fullscreen {
        config.tui.layout = None;
    }

    if dump_config {
        let contents = toml::to_string_pretty(&config).expect("failed to serialize to TOML");

        // if piped: dump the current cfg
        std::io::Write::write_all(&mut std::io::stdout(), contents.as_bytes())?;

        exit(0);
    }

    // check binds
    // `@next`/`@prev` get their defaults only when there are reload commands to
    // cycle through; the config or a preset may still override them.
    let mut defaults: BindMap<MMAction> = BindMap::default_binds().with_extras();
    // `@help` pages the first applied override's README (or its leading comment
    // block), falling back to the built-in help. Resolved from `MM_OVERRIDE`
    // when the bind fires.
    defaults.extend(bindmap!(
        Trigger::from_str("@help").unwrap() => Action::Custom(MMAction::PresetHelp),
    ));
    if !config.start.additional_commands.is_empty() {
        defaults.extend(bindmap!(
            Trigger::from_str("@next").unwrap() => [
                Action::Custom(MMAction::ReloadNext(None)),
                Action::ClearQuery,
            ],
            Trigger::from_str("@prev").unwrap() => [
                Action::Custom(MMAction::ReloadPrev),
                Action::ClearQuery,
            ],
        ));
    }
    config.binds = defaults.modify(|x| x.extend(config.binds));
    config.binds.check_cycles().map_err(anyhow::Error::msg)?;
    config.binds.retain(|_, actions| !actions.is_empty()); // enables disabling a bind via override
    // column-gated binds (`{name}^^trigger`) resolve against the merged
    // columns here instead of through mode tags
    let col_limit = if matches!(config.columns.split, matchmaker::config::Split::None) {
        1
    } else {
        config.columns.max_cols()
    };
    config.binds.filter_column_gated(
        config
            .columns
            .names
            .iter()
            .take(col_limit)
            .map(|c| c.name.as_str()),
    );
    // there is an additional step of resolve_semantics:

    for actions in config.binds.values() {
        for a in actions {
            if let Action::Custom(mm) = &a {
                mm.validate()?;
            }
        }
    }

    #[cfg(not(debug_assertions))]
    debug!("Config computed: {config:?}");

    check_preview_layouts(&config.render.preview);

    Ok(config)
}

/// Warn about preview layouts whose size bounds cannot both hold. Negative
/// bounds are relative to the axis length, so only same-sign pairs compare here.
fn check_preview_layouts(preview: &PreviewConfig) {
    for (i, setting) in preview.layout.iter().enumerate() {
        let (min, max) = (setting.layout.min, setting.layout.max);
        if max != 0 && (min < 0) == (max < 0) && min > max {
            wbog!("Preview layout {i}: min ({min}) exceeds max ({max}); ignoring min.");
        }
    }
}

/// Spawns a tokio task mapping f to reader segments.
/// Read aborts on error. Read errors are logged.
///
/// With `context > 0`, each item passed to `f` is a rolling window of
/// `2*context+1` consecutive lines joined with newlines; a stream with
/// fewer lines than the window forwards them as one item.
pub fn map_reader<E: SSS + std::fmt::Display>(
    reader: impl Read + SSS,
    f: impl FnMut(String) -> Result<(), E> + SSS,
    input_separator: Option<char>,
    context: usize,
    render_tx: RenderSender<MMAction>,
    abort_empty: bool,
    skip_invalid_lines: bool,
) -> tokio::task::JoinHandle<Result<usize, MapReaderError<E>>> {
    tokio::task::spawn_blocking(move || {
        let mut window = RollingWindow::new(f, context);
        // The adapter closure borrows `window`, so the read happens inside a
        // scope; after it, the window is free for the end-of-stream flush.
        let ret = {
            let mut push = |line: String| window.push(line);
            if let Some(delim) = input_separator {
                map_chunks::<E>(read_to_chunks(reader, delim), &mut push, skip_invalid_lines)
            } else {
                map_reader_lines::<E>(reader, &mut push, skip_invalid_lines)
            }
        }
        .elog();
        let ret = match ret {
            Ok(count) => window
                .finish()
                .map(|_| count)
                .map_err(MapReaderError::Custom)
                .elog(),
            ret => ret,
        };

        match &ret {
            Ok(0) => {
                if abort_empty {
                    let _ = render_tx.send(matchmaker::message::RenderCommand::NoMatch);
                }
            }
            Err(MapReaderError::ChunkError(_, _)) => {
                if let Ok(mut g) = CHUNK_ERROR.lock() {
                    *g = ret.as_ref().unwrap_err().to_string();
                }
                let _ = render_tx.send(matchmaker::message::RenderCommand::NoMatch);
            }
            _ => {}
        }

        log::trace!("All items pushed");
        ret
    })
}

/// Spawns a tokio task executing a Lua command strategy and injecting its rows.
#[cfg_attr(not(feature = "mlua"), allow(unused_variables))]
pub fn map_lua<E: SSS + std::fmt::Display>(
    strategy: CommandStrategy,
    envs: EnvVars,
    state: Option<&MMState<'_>>,
    push_fn: impl FnMut(String) -> Result<(), E> + SSS,
    context: usize,
    render_tx: RenderSender<MMAction>,
    abort_empty: bool,
) -> tokio::task::JoinHandle<Result<usize, MapReaderError<E>>> {
    #[cfg(feature = "mlua")]
    let lua_state = state
        .map(crate::lua::LuaState::from_mm)
        .unwrap_or_else(crate::lua::LuaState::empty);

    tokio::task::spawn_blocking(move || {
        let window = std::rc::Rc::new(std::cell::RefCell::new(RollingWindow::new(
            push_fn, context,
        )));
        let win = window.clone();
        let count = std::rc::Rc::new(std::cell::Cell::new(0usize));
        let cnt = count.clone();

        #[cfg(feature = "mlua")]
        let res = {
            crate::execute::run_lua_inject(&strategy, &envs, &lua_state, move |line| {
                cnt.set(cnt.get() + 1);
                win.borrow_mut().push(line).map_err(|e| e.to_string())
            })
        };
        #[cfg(not(feature = "mlua"))]
        let res: Result<i32, String> = Err("mlua feature is disabled".into());

        if let Err(e) = &res {
            ebog!("lua inject command failed: {e}");
        }

        if res.is_ok()
            && let Err(e) = window.borrow_mut().finish()
        {
            ebog!("failed to flush window: {e}");
        }

        let total = count.get();
        if total == 0 && abort_empty {
            let _ = render_tx.send(matchmaker::message::RenderCommand::NoMatch);
        }

        log::trace!("All items pushed");
        Ok(total)
    })
}

/// Rolling line window used by [`map_reader`]: lines are buffered until the
/// window is full (`2*context+1` lines, its preallocated capacity), then the
/// window is joined with newlines and forwarded to `f`; each further line
/// dequeues the first line so the window slides forward by one.
struct RollingWindow<F> {
    f: F,
    buffer: VecDeque<String>,
    context: usize,
}

impl<F: FnMut(String) -> Result<(), E>, E> RollingWindow<F> {
    fn new(f: F, context: usize) -> Self {
        Self {
            f,
            buffer: VecDeque::with_capacity(context * 2 + 1),
            context,
        }
    }

    fn push(&mut self, line: String) -> Result<(), E> {
        if self.context == 0 {
            return (self.f)(line);
        }
        if self.buffer.len() == self.buffer.capacity() {
            self.buffer.pop_front();
        }
        self.buffer.push_back(line);
        if self.buffer.len() == self.buffer.capacity() {
            let item = self.join();
            (self.f)(item)?;
        }
        Ok(())
    }

    /// Forwards the buffered lines as a single item when the stream ended
    /// before the window filled.
    fn finish(&mut self) -> Result<(), E> {
        if !self.buffer.is_empty() && self.buffer.len() < self.buffer.capacity() {
            let item = self.join();
            self.buffer.clear();
            (self.f)(item)?;
        }
        Ok(())
    }

    /// Joins the buffered lines into a single newline-separated item.
    fn join(&self) -> String {
        let mut item = String::with_capacity(
            self.buffer.iter().map(String::len).sum::<usize>()
                + self.buffer.len().saturating_sub(1),
        );
        for (i, line) in self.buffer.iter().enumerate() {
            if i > 0 {
                item.push('\n');
            }
            item.push_str(line);
        }
        item
    }
}

pub static COMMAND_ARGS: Mutex<Vec<std::ffi::OsString>> = Mutex::new(Vec::new());

/// Holds the most recent chunk-read error so the top-level handler in
/// `main` can distinguish a chunk-error exit (144) from a plain
/// no-match exit (148). Drained via `mem::take` on the consumer side.
pub static CHUNK_ERROR: Mutex<String> = Mutex::new(String::new());

pub fn process_envs(mut envs: HashMap<String, EnvValue>) -> HashMap<String, String> {
    let mut processed_envs = HashMap::new();

    // todo: lowpri: should we provision this what is the cost of setting more env vars
    // if envs.get("CLIPcmd").is_none() {
    //     if let Some(v) = std::env::var("CLIPcmd").ok()
    //         && !v.is_empty()
    //     {
    //         envs.insert("CLIPcmd".to_string(), EnvValue::new(v));
    //     } else {
    //         if let Some((clip, paste)) = guess_clip_cmd() {
    //             envs.insert("CLIPcmd".to_string(), EnvValue::new(clip));

    //             if envs.get("PASTEcmd").is_none()
    //                 && std::env::var("PASTEcmd").ok().is_none_or(|x| x.is_empty())
    //             {
    //                 envs.insert("PASTEcmd".to_string(), EnvValue::new(paste));
    //             }
    //         }
    //     }
    // }

    if !envs.contains_key("EDITOR") && std::env::var("EDITOR").ok().is_none_or(|x| x.is_empty()) {
        let ev = EnvValue::new(guess_editor_cmd());
        envs.insert("EDITOR".to_string(), ev);
    }

    // First pass: static envs
    for (k, v) in &envs {
        if !v.value.is_empty() && !v.exec && (v.force || std::env::var_os(k).is_none()) {
            processed_envs.insert(k.clone(), v.value.to_string());
        }
    }

    // Second pass: dynamic envs
    for (k, v) in &envs {
        if !v.value.is_empty() && v.exec && (v.force || std::env::var_os(k).is_none()) {
            let envs = EnvVars::from(
                processed_envs
                    .iter()
                    .map(|(a, b)| (a.clone(), b.clone()))
                    .collect::<Vec<_>>(),
            );
            #[cfg(feature = "mlua")]
            let lua_state = crate::lua::LuaState::empty();
            if let Some(strategy) = execute::classify(&v.value).resolve_relative(&envs)._elog()
                && let Some(output) = crate::execute::run_capture(
                    &strategy,
                    &envs,
                    #[cfg(feature = "mlua")]
                    &lua_state,
                    #[cfg(feature = "mlua")]
                    None,
                )
            {
                processed_envs.insert(k.clone(), output.trim().to_string());
            } else {
                _wbog!("Failed to execute env command for {}: {}", k, v.value);
            }
        }
    }

    processed_envs
}

const START_ERROR: Result<(), MatchError> = Err(MatchError::Abort(11));

pub async fn start(config: Config, no_read: bool, context: usize) -> Result<(), MatchError> {
    let Config {
        render,
        mut tui,
        clipboard:
            matchmaker::config::ClipboardConfig {
                osc52,
                copy_trailing_newline,
            },
        previewer,
        matcher:
            MatcherConfig {
                matcher,
                sort,
                preprocess,
                ..
            },
        columns,
        binds,
        start:
            StartConfig {
                input_separator,
                command: CommandSetting { separator, command },
                directory,
                sync,
                output_separator,
                output_template,
                mut additional_commands,
                mode,
                shell,
                save_orphans,
                skip_invalid_lines,
                on_accept,
            },
        mouse: MouseConfig {
            double_click_ms,
            double_click_action,
        },
        mut exit,
        mut envs,
        base: _,
    } = config;

    tui.preserve_tty_mode = true;

    // -------- determine command ------------
    if let Some(first) = additional_commands.first_mut()
        && first.is_empty()
    {
        *first = command.clone();
    }
    let additional_commands = additional_commands;

    let mut initial_index = 0;
    if additional_commands.len() > 1
        && let Ok(index_str) = std::env::var("_MM_INDEX")
        && let Ok(index) = index_str.parse::<usize>()
        && index < additional_commands.len()
    {
        initial_index = index;
    }

    let command = if initial_index > 0 {
        additional_commands[initial_index].clone()
    } else {
        command
    };

    let initial_cmd = if !command.is_empty() && std::io::stdin().is_terminal() || no_read {
        command.clone()
    } else {
        String::new()
    };

    // -------- set envs/directory -----------
    if !additional_commands.is_empty() {
        envs.insert(
            "MM_INDEX".to_string(),
            EnvValue::new(initial_index.to_string()),
        );
    }
    let envs = process_envs(envs);

    if !directory.value.is_empty()
        && let Err(e) = execute::apply_directory(&directory, &envs)
    {
        if directory.force {
            ebog!("{e}");
            return START_ERROR;
        }
        wbog!("{e}");
    }

    // ---------------------------------

    let abort_empty = exit.abort_empty;
    let header_lines = render.header.header_lines;
    let print_handle = AppendOnly::new();
    let output_separator = output_separator.clone().unwrap_or("\n".into());

    if exit.last_key_path.is_none() {
        exit.last_key_path = Some(last_key_path().into())
    }

    // set event loop mode; feature tags gate `lua^^…` / `win^^…` binds
    #[allow(unused_mut)]
    let mut mode = mode.unwrap_or_else(|| {
        match (!initial_cmd.is_empty(), std::io::stdout().is_terminal()) {
            (true, true) => "0,1",
            (true, false) => "0",
            (false, true) => "1",
            (false, false) => "",
        }
        .into()
    });

    #[cfg(windows)]
    mode.push_str(",win");
    #[cfg(feature = "mlua")]
    mode.push_str(",lua");
    if !additional_commands.is_empty() {
        mode.push_str(&format!(",#{initial_index}"));
    }

    matchmaker::event::set_mode(&mode);

    let event_loop = EventLoop::with_binds(binds)
        .with_tick_rate(render.ui.tick_rate)
        .with_mouse_events(render.ui.mouse_events)
        .with_scroll_debounce(render.ui.mouse_scroll_debounce_ms);

    // make matcher and matchmaker with matchmaker-and-matcher-maker
    let show_preview_image_options = render.preview.image.clone();
    let (
        mut mm,
        injector,
        OddEnds {
            has_error,
            ranges_fn,
        },
    ) = Matchmaker::new_from_config(render, tui, columns, exit, preprocess);

    if has_error {
        return START_ERROR;
    }

    // apply the configured sort settings (reverse/threshold/mode+column) to the worker.
    init_mm_sort(&mut mm, &ranges_fn, sort.clone());
    // apply the configured matcher config to the worker and scoring matcher.
    mm.config_matcher(matcher);

    // make previewer
    if !event_loop.original_binds().check_traces() {
        // maybe abort with error
    }
    let cli_formatter = Either::Right(
        crate::formatter::format_cli
            as for<'a, 'b> fn(&'a MMState<'b>, &'a str, Option<&dyn Fn(String)>) -> String,
    );
    let binds_ptr = event_loop.get_binds_ptr();
    let binds_ptr_preview = binds_ptr.clone();
    let binds_ptr_exec = binds_ptr.clone();
    let binds_ptr_help = binds_ptr.clone();
    let previewer_help_config = previewer.help.clone();
    // the preview command shell, used by ShowPreview to run the preview command
    let preview_command_shell = previewer.shell.clone();
    let mut previewer = make_previewer(
        &mut mm,
        previewer,
        cli_formatter.clone(),
        Box::new(move |config| matchmaker::binds::display_help(&binds_ptr_preview.load(), config)),
    );
    previewer.connect_controller(event_loop.controller());

    // ---------------------- build options ---------------------------

    let bind_tx = event_loop.bind_controller();

    let envs_ = envs.clone();
    let mut options = PickOptions::new()
        .event_loop(event_loop)
        .previewer(previewer)
        .initializer(move |s| {
            s.envs.extend(envs_);
        });

    let render_tx = options.render_tx();
    let push_fn = inject_line(
        header_lines,
        render_tx.clone(),
        injector,
        mm.worker.columns.clone(),
        mm.worker.data.clone(),
    );

    // ----------- read -----------------------
    let mut last_child = None;
    let handle = if !std::io::stdin().is_terminal() && !no_read {
        let stdin = std::io::stdin();
        map_reader(
            stdin,
            push_fn,
            input_separator,
            context,
            render_tx.clone(),
            abort_empty,
            skip_invalid_lines,
        )
    } else if !command.is_empty() {
        let vars = EnvVars::from(
            envs.iter()
                .map(|(a, b)| (a.clone(), b.clone()))
                .collect::<Vec<_>>(),
        );
        let Some(strategy) = execute::classify(&command).resolve_relative(&vars)._ebog() else {
            return START_ERROR;
        };
        if strategy.is_lua() {
            map_lua(
                strategy,
                vars,
                None,
                push_fn,
                context,
                render_tx.clone(),
                abort_empty,
            )
        } else {
            let mut cmd = match execute::build_command(&strategy, &shell) {
                Some(cmd) => cmd,
                None => {
                    ebog!("no input detected.");
                    return START_ERROR;
                }
            };
            cmd.stdin(Stdio::null())
                .envs(vars.as_strs())
                .args(&*COMMAND_ARGS.lock().unwrap());
            match cmd.spawn_piped()._elog() {
                Some((child, stdout)) => {
                    last_child = Some(child);
                    map_reader(
                        stdout,
                        push_fn,
                        separator.or(input_separator),
                        context,
                        render_tx.clone(),
                        abort_empty,
                        skip_invalid_lines,
                    )
                }
                None => {
                    ebog!("no input detected.");
                    return START_ERROR;
                }
            }
        }
    } else {
        ebog!("no input detected.");
        return START_ERROR;
    };

    // ---------------------- register handlers ---------------------------
    // the user moving on dismisses the messages left over from the last state
    mm.register_event_handler(Event::QueryChange | Event::CursorChange, |_, _| {
        toast::clear();
    });

    // a second left click on the same results row within the configured
    // interval triggers the configured semantic bind (0 or None disables)
    if double_click_ms > 0
        && let Some(action) = double_click_action
    {
        let bind_tx = bind_tx.clone();
        let interval = Duration::from_millis(double_click_ms);
        let last_click = Cell::new(None::<(u16, Instant)>);
        mm.register_event_handler(Event::Clicked, move |state, _| {
            let Some(click) = state.click() else {
                return;
            };
            let row = match (&click.button, &click.target) {
                (crossterm::event::MouseButton::Left, ClickTarget::Results { row }) => *row,
                _ => {
                    last_click.set(None);
                    return;
                }
            };
            let now = Instant::now();
            let double = last_click
                .get()
                .is_some_and(|(last_row, at)| last_row == row && now.duration_since(at) < interval);
            if double {
                last_click.set(None);
                let _ = bind_tx.send(BindDirective::Action(Action::Semantic(action.clone())));
            } else {
                last_click.set(Some((row, now)));
            }
        });
    }

    mm.register_event_handler(Event::PreviewDisabled, |state, _| {
        let Some(vertical) = state.preview_ui.as_ref().map(|p| p.is_vertical()) else {
            return;
        };
        let axis = if vertical { "width" } else { "height" };
        let dim = Style::default().fg(Color::DarkGray);
        toast::Scoped(0).replace(
            Span::styled("preview", dim),
            Line::from(format!("insufficient {axis}")).style(dim),
            true,
        );
    });
    // print handler (no quoting)
    mm._register_print_handler(
        print_handle.clone(),
        output_separator.clone(),
        cli_formatter.clone(),
    );

    // execute handlers
    mm.register_show_preview_handler(
        preview_command_shell.clone(),
        Box::new(move |config| matchmaker::binds::display_help(&binds_ptr_exec.load(), config)),
        previewer_help_config.clone(),
        show_preview_image_options,
    );
    mm.register_preset_help_handler(
        Box::new(move |config| matchmaker::binds::display_help(&binds_ptr_help.load(), config)),
        previewer_help_config,
    );
    mm.register_execute_handler(
        shell.clone(),
        preview_command_shell.clone(),
        render_tx.clone(),
    );
    mm.register_execute_async_handler(shell.clone(), render_tx.clone());
    mm.register_copy(
        copy_trailing_newline,
        Some(render_tx.clone()),
        shell.clone(),
    );
    mm.register_become_handler(shell.clone());

    // reload handler
    let reload_render_tx = render_tx.clone();
    let reload_columns = mm.worker.columns.clone();
    let reload_data = mm.worker.data.clone();
    let reload_shell = shell.clone();
    let mut cmd = initial_cmd;
    let mut cmd_templated = false;
    mm.register_interrupt_handler(Interrupt::Reload, move |state| {
        let injector = state.injector();

        #[allow(unused_mut)]
        let mut push_fn = inject_line(
            state.picker_ui.header.config.header_lines,
            reload_render_tx.clone(),
            injector,
            reload_columns.clone(),
            reload_data.clone(),
        );

        if !state.payload().is_empty() {
            cmd = state.payload().to_owned();
            cmd_templated = true;
        }

        if !cmd.is_empty() {
            let vars = state.make_env_vars();
            debug!("Reloading: {cmd}");
            state.clear_selections();

            if let Some(mut child) = last_child.take()
                && !save_orphans
            {
                child.kill()._elog();
            }

            let strategy = if cmd_templated {
                execute::classify_template(state, &cmd)
            } else {
                Some(execute::classify(&cmd))
            };
            let Some(strategy) = strategy.and_then(|s| s.resolve_relative(&vars)._elog()) else {
                return;
            };

            if strategy.is_lua() {
                map_lua(
                    strategy,
                    vars,
                    Some(state),
                    push_fn,
                    context,
                    reload_render_tx.clone(),
                    abort_empty,
                );
            } else if let Some(mut cmd) = execute::build_command(&strategy, &reload_shell) {
                cmd.stdin(Stdio::null())
                    .envs(vars.as_strs())
                    .args(&*COMMAND_ARGS.lock().unwrap());
                if let Some((child, stdout)) = cmd.spawn_piped()._elog() {
                    map_reader(
                        stdout,
                        push_fn,
                        separator.or(input_separator),
                        context,
                        reload_render_tx.clone(),
                        abort_empty,
                        skip_invalid_lines,
                    );
                    last_child = Some(child);
                }
            }
        }
    });

    // debug!("{mm:?}");

    let mut action_context = ActionContext {
        bind_tx,
        render_tx: render_tx.clone(),
        additional_commands: (additional_commands, initial_index),
        ranges_fn,
        sort,
        osc52,
    };

    let _output_separator = output_separator.clone();
    let _print_handle = print_handle.clone();

    options = options.ext_handler(move |x, y| action_handler(x, y, &mut action_context));

    mm.output = Box::new(move |state: &mut MMState<'_>| {
        if !on_accept.is_empty() {
            let cmd = format_cli(state, &on_accept, None);
            if cmd.is_empty() {
                ebog!("Invalid command template");
                return vec![];
            } else {
                let vars = state.make_env_vars();
                Command::from_script(&cmd, &shell).envs(vars)._exec()
            }
        }

        let repeat = |s: String| {
            if std::io::stdout().is_terminal() {
                _print_handle.push(s);
            } else {
                print!("{}{}", s, _output_separator);
            }
        };

        if let Some(template) = &output_template {
            format_cli(state, template, Some(&repeat));
        } else {
            state.map_selected_to_vec(|_, x| repeat(x.as_str().to_string()));
        };

        vec![]
    });

    if sync {
        handle.await._wbog(); // warn the mapreader error (?)
    }

    let ret = mm.pick(options).await;

    log::trace!("dumping print handle: {} items", print_handle.len()); // this apparently helps with a race condition that erases output?
    print_handle.map_to_vec(|s| {
        // log::trace!("{s}");
        print!("{}{}", s, output_separator);
    });

    log::trace!("Print complete");

    ret.map(|_| {})
}

/// Remove trailing empty `Line`s from a row (lines whose spans are all empty).
/// This collapses columns that the user did not fill in the source row.
fn trim_trailing_empty(mut row: Vec<Line<'static>>) -> Vec<Line<'static>> {
    while matches!(row.last(), Some(line) if line.iter().all(|x| x.content.is_empty())) {
        row.pop();
    }
    row
}

fn inject_line(
    header_lines: usize,
    render_tx: RenderSender<MMAction>,
    injector: ConfigInjector,
    columns: Arc<[Column<String, ConfigPreprocessedData>]>,
    data: ColumnData<String, ConfigPreprocessedData>,
) -> impl FnMut(String) -> Result<(), matchmaker::nucleo::WorkerError> + Send {
    let mut header_buf: Vec<String> = Vec::with_capacity(header_lines);
    let mut remaining = header_lines;
    let injector = injector;

    // For each header row, reuse the worker's column preprocessor + column formatters to
    // segment the line into columns, then take the first line of each column's Text.
    // Result shape: one Vec<Line<'static>> per row (one Line per column).
    move |line: String| {
        if remaining > 0 {
            header_buf.push(line);
            remaining -= 1;

            if remaining == 0 {
                let rows: Vec<Vec<Line<'static>>> = header_buf
                    .drain(..)
                    .map(|item| {
                        let d = data.text(&item);
                        trim_trailing_empty(
                            columns
                                .iter()
                                .map(|col| {
                                    // get the first line with static spans
                                    Line::from(
                                        col.format(&item, &d)
                                            .lines
                                            .first()
                                            .map(|line| {
                                                line.spans
                                                    .iter()
                                                    .map(|s| {
                                                        Span::styled(
                                                            s.content.clone().into_owned(),
                                                            s.style,
                                                        )
                                                    })
                                                    .collect::<Vec<_>>()
                                            })
                                            .unwrap_or_default(),
                                    )
                                })
                                .collect(),
                        )
                    })
                    .collect();

                let _ = render_tx.send(matchmaker::message::RenderCommand::HeaderTable(rows));
            }

            Ok(())
        } else {
            injector.push(line)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run_window(lines: &[&str], context: usize) -> Vec<String> {
        let mut injected = Vec::new();
        let mut window = RollingWindow::new(
            |item: String| {
                injected.push(item);
                Ok::<(), std::convert::Infallible>(())
            },
            context,
        );
        for line in lines {
            window.push(line.to_string()).unwrap();
        }
        window.finish().unwrap();
        injected
    }

    #[test]
    fn context_1_injects_full_three_line_windows() {
        assert_eq!(
            run_window(&["a", "b", "c", "d", "e"], 1),
            ["a\nb\nc", "b\nc\nd", "c\nd\ne"]
        );
    }

    #[test]
    fn context_2_injects_full_five_line_windows() {
        assert_eq!(
            run_window(&["a", "b", "c", "d", "e", "f"], 2),
            ["a\nb\nc\nd\ne", "b\nc\nd\ne\nf"]
        );
    }

    #[test]
    fn stream_shorter_than_window_is_flushed_once_on_finish() {
        assert_eq!(run_window(&["a"], 1), ["a"]);
        assert_eq!(run_window(&["a", "b"], 1), ["a\nb"]);
        assert_eq!(run_window(&["a", "b"], 2), ["a\nb"]);
        assert_eq!(run_window(&["a", "b", "c"], 2), ["a\nb\nc"]);
    }

    #[test]
    fn full_windows_inject_once_each_without_tail_flush() {
        assert_eq!(run_window(&["1", "2", "3", "4"], 1), ["1\n2\n3", "2\n3\n4"]);
        assert_eq!(run_window(&["a", "b", "c"], 1), ["a\nb\nc"]);
    }

    #[test]
    fn empty_stream_injects_nothing() {
        assert!(run_window(&[], 3).is_empty());
    }

    #[test]
    fn context_0_forwards_each_line_as_is() {
        assert_eq!(run_window(&["a", "b", "c"], 0), ["a", "b", "c"]);
    }

    #[test]
    fn error_propagates_from_injection() {
        let mut window = RollingWindow::new(|_: String| Err::<(), &str>("nope"), 1);
        window.push("a".into()).unwrap(); // buffered
        window.push("b".into()).unwrap(); // window not full yet
        assert_eq!(window.push("c".into()), Err("nope")); // full window injected
    }
}
