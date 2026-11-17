use std::{
    ffi::OsString,
    process::{Command, Stdio},
};

use crate::{
    config::PagerConfig,
    execute::{self, ExitDetails},
    formatter::format_cli,
    markdown::markdown_cfg,
    pager,
};
use cba::{bait::ResultExt, broc::CommandExt};
use matchmaker::{
    Action, Color, Line, Matchmaker, Span, Style, Text,
    action::ActionExt,
    config_mm::ConfigPreprocessedData,
    event::RenderSender,
    message::{Interrupt, RenderCommand},
    render::MMState,
    ui::toast,
};
use std::{
    env,
    fs::OpenOptions,
    io::{self, IsTerminal, Write},
    path::Path,
    process::Child,
    thread,
    time::{Duration, Instant},
};

#[easy_ext::ext(MMExt)]
impl<S> Matchmaker<String, S, ConfigPreprocessedData> {
    /// Causes [`MMAction::ShowPreview`] to page its own command, the preview command, or a
    /// static preview fullscreen.
    pub fn register_show_preview_handler(
        &mut self,
        preview_shell: Vec<OsString>,
        pager: PagerConfig,
        help_factory: matchmaker::HelpFactory,
        help_config: matchmaker::config::HelpDisplayConfig,
    ) {
        self.register_interrupt_handler(Interrupt::Execute, move |state| {
            if state.discriminant_payload != Some(4) {
                return;
            }
            state.discriminant_payload = None;
            // ShowPreview(cmd) carries what to page as the interrupt payload
            let payload = state.payload().clone();
            state.clear_interrupt(); // clear the payload pre-empting subsequent execute handler

            // ShowPreview with a static preview payload pages the text directly
            if payload.is_empty() {
                if let Some(Err(text)) = state.preview_set_payload() {
                    let resolved =
                        matchmaker::resolve_static_preview(&text, &help_factory, &help_config);
                    let ansi_text = matchmaker::utils::text_to_ansi(&resolved);
                    crate::pager::page_text(&ansi_text, &pager);
                    return;
                }
            }

            let vars = state.make_env_vars();
            let preview_template = if !payload.is_empty() {
                payload
            } else if let Some(Ok(s)) = state.preview_set_payload() {
                s
            } else {
                state.preview_payload().clone()
            };
            let preview_cmd = format_cli(state, &preview_template, None);
            let Some((child, stdout)) = Command::from_script(&preview_cmd, &preview_shell)
                .envs(vars)
                .spawn_piped()
                ._elog()
            else {
                return;
            };

            if pager::minus_available() {
                #[cfg(feature = "pager")]
                pager::minus_page(stdout, child, &pager)
            } else {
                pager::external_pager(stdout, child)
            }
        });
    }

    /// Causes [`MMAction::PresetHelp`] to page the preset docs fullscreen, followed
    /// by the bindings: the docs are the `README.md` beside the first applied
    /// override, otherwise that file's leading `#` comment block.
    pub fn register_preset_help_handler(
        &mut self,
        pager: PagerConfig,
        help_factory: matchmaker::HelpFactory,
        help_config: matchmaker::config::HelpDisplayConfig,
    ) {
        self.register_interrupt_handler(Interrupt::Execute, move |state| {
            if state.discriminant_payload != Some(6) {
                return;
            }
            state.discriminant_payload = None;
            state.clear_interrupt(); // clear the payload pre-empting subsequent execute handler

            let width = crossterm::terminal::size().map_or(80, |(w, _)| w as usize);
            let (mut ansi_text, images, base_dir) = state
                .envs
                .get("MM_OVERRIDE")
                .and_then(|path| preset_help_content(Path::new(path), width))
                .map_or_else(
                    || (String::new(), Vec::new(), None),
                    |(doc, base_dir)| (doc.ansi, doc.images, base_dir),
                );
            // A rendered document ends its last line with a newline; keep one
            // blank line between it and the generated help text.
            if !ansi_text.is_empty() {
                ansi_text.push('\n');
            }
            let help_text = help_factory(&help_config);
            ansi_text.push_str(&matchmaker::utils::text_to_ansi(&help_text));
            let image_protocol = state.preview_ui.as_ref().map_or(
                matchmaker::config::ImageProtocol::Auto,
                matchmaker::ui::PreviewUI::image_protocol,
            );
            crate::pager::page_markdown(
                &ansi_text,
                images,
                base_dir.as_deref(),
                image_protocol,
                &pager,
            );
        });
    }

    /// Causes [`Action::Execute`] and [`Action::ExecuteSilent`] to execute the command specified by their payload.
    pub fn register_execute_handler(&mut self, shell: Vec<OsString>, preview_shell: Vec<OsString>) {
        let execute_shell = shell.clone();
        let silent_shell = shell;

        // Foreground Execute handler
        self.register_interrupt_handler(Interrupt::Execute, move |state| {
            let discriminant = state.discriminant_payload.take();
            let template = state.payload();
            let vars = state.make_env_vars();

            let Some(strategy) = execute::classify_template(state, template)
                .and_then(|s| s.resolve_relative(&vars)._elog())
            else {
                return;
            };
            #[cfg(feature = "mlua")]
            let lua_state = crate::lua::LuaState::from_mm(state);

            let shell_to_use = match discriminant {
                Some(5) => &preview_shell,
                _ => &execute_shell,
            };

            let Some(exit) = execute::run_execute(
                &strategy,
                shell_to_use,
                &vars,
                #[cfg(feature = "mlua")]
                &lua_state,
            ) else {
                return;
            };

            handle_execute_exit(state, discriminant, exit);
        });

        // run by spawning in background
        self.register_interrupt_handler(Interrupt::ExecuteSilent, move |state| {
            let template = state.payload().clone();
            if !template.is_empty() && state.discriminant_payload.is_none() {
                let vars = state.make_env_vars();
                let Some(strategy) = execute::classify_template(state, &template)
                    .and_then(|s| s.resolve_relative(&vars)._elog())
                else {
                    return;
                };
                #[cfg(feature = "mlua")]
                let lua_state = crate::lua::LuaState::from_mm(state);

                execute::run_execute_silent(
                    strategy,
                    silent_shell.clone(),
                    vars,
                    #[cfg(feature = "mlua")]
                    lua_state,
                );
            };
        });
    }

    /// Causes [`Action::ExecuteAsync`] and [`Action::ExecuteThen`] to execute their payload without blocking, and for the remaining actions in the batch to depend on the execution result.
    pub fn register_execute_async_handler(&mut self, shell: Vec<OsString>) {
        self.register_interrupt_handler(Interrupt::ExecuteAsync, move |state| {
            if state.discriminant_payload.as_ref().is_some_and(|p| *p >= 2)
                && let payload = state.discriminant_payload.take().unwrap()
                && let template = state.payload()
                && !template.is_empty()
            {
                let vars = state.make_env_vars();
                let Some(strategy) = execute::classify_template(state, template)
                    .and_then(|s| s.resolve_relative(&vars)._elog())
                else {
                    return;
                };
                let id = payload / 2;
                let require_success = (payload % 2) == 1;

                // setup
                let closure_opt = state.take_actions(id);
                let shell = shell.clone();

                #[cfg(feature = "mlua")]
                if strategy.is_lua() {
                    let lua_state = crate::lua::LuaState::from_mm(state);
                    tokio::task::spawn_blocking(move || {
                        let exit = execute::run_lua_status(&strategy, &vars, &lua_state, false);
                        let success = exit.map(|e| e.success()).unwrap_or(false);

                        if (!require_success || success)
                            && let Some(closure) = closure_opt
                        {
                            closure();
                        }
                    });
                    return;
                }
                let Some(mut cmd) = execute::build_command(&strategy, &shell) else {
                    return;
                };
                cmd.envs(vars)
                    .stdin(Stdio::null())
                    .stdout(Stdio::null())
                    .stderr(Stdio::null());
                tokio::task::spawn_blocking(move || {
                    let exit = cmd.status()._elog().map(ExitDetails::of);
                    let success = exit.map(|e| e.success()).unwrap_or(false);

                    if (!require_success || success)
                        && let Some(closure) = closure_opt
                    {
                        closure();
                    }
                });
            }
        });
    }

    /// Causes [`Action::Become`] and [`Action::BecomeSilent`] to replace the process with their payload (or run a Lua payload and exit with its status), leaving `discriminant_payload` as `None` to resume the TUI if no command runs.
    pub fn register_become_handler(&mut self, shell: Vec<OsString>) {
        let shell_2 = shell.clone();
        self.register_interrupt_handler(Interrupt::Become, move |state| {
            run_become(state, &shell);
        });
        self.register_interrupt_handler(Interrupt::BecomeSilent, move |state| {
            run_become(state, &shell_2);
        });
    }

    /// Causes the Copy and CopyAsync actions to execute their payload, and copy the result to the clipboard.
    pub fn register_copy<A: ActionExt + Send + 'static>(
        &mut self,
        copy_trailing_newline: bool,
        render_tx: Option<RenderSender<A>>,
        _shell: Vec<OsString>,
    ) {
        let render_tx_1 = render_tx.clone();

        self.register_interrupt_handler(Interrupt::ExecuteAsync, move |state| {
            if state.discriminant_payload.as_ref().is_some_and(|p| *p <= 1)
                && let payload = state.discriminant_payload.take().unwrap()
                && let template = state.payload()
                && !template.is_empty()
            {
                let vars = state.make_env_vars();
                let Some(strategy) = execute::classify_template(state, template)
                    .and_then(|s| s.resolve_relative(&vars)._elog())
                else {
                    return;
                };
                let clip_cmd = vars.get("CLIPcmd").map(|x| x.to_string());
                let render_tx = render_tx_1.clone();
                #[cfg(feature = "mlua")]
                if strategy.is_lua() {
                    let lua_state = crate::lua::LuaState::from_mm(state);
                    tokio::task::spawn_blocking(move || {
                        let text = execute::run_lua_capture(&strategy, &vars, &lua_state)
                            .unwrap_or_default();
                        deliver_clipboard(
                            text,
                            payload,
                            clip_cmd.as_deref(),
                            copy_trailing_newline,
                            render_tx.as_ref(),
                        );
                    });
                    return;
                }
                let Some(mut cmd) = execute::build_command(&strategy, &[]) else {
                    return;
                };
                cmd.envs(vars.as_strs());
                tokio::task::spawn_blocking(move || {
                    let text = execute::run_command_capture(cmd).unwrap_or_default();
                    deliver_clipboard(
                        text,
                        payload,
                        clip_cmd.as_deref(),
                        copy_trailing_newline,
                        render_tx.as_ref(),
                    );
                });
            }
        });

        self.register_interrupt_handler(Interrupt::ExecuteSilent, move |state| {
            if state.discriminant_payload.as_ref().is_some_and(|p| *p <= 1)
                && let payload = state.discriminant_payload.take().unwrap()
                && let template = state.payload()
                && !template.is_empty()
            {
                let vars = state.make_env_vars();
                let Some(strategy) = execute::classify_template(state, template)
                    .and_then(|s| s.resolve_relative(&vars)._elog())
                else {
                    return;
                };

                let clip_cmd = vars.get("CLIPcmd").map(|x| x.to_string());
                #[cfg(feature = "mlua")]
                let lua_state = crate::lua::LuaState::from_mm(state);
                let contents = execute::run_capture(
                    &strategy,
                    &vars,
                    #[cfg(feature = "mlua")]
                    &lua_state,
                );

                if let Some(contents) = contents {
                    deliver_clipboard(
                        contents,
                        payload,
                        clip_cmd.as_deref(),
                        copy_trailing_newline,
                        render_tx.as_ref(),
                    );
                }
            }
        });
    }
}

fn deliver_clipboard<A: ActionExt + Send + 'static>(
    mut text: String,
    payload: u8,
    clip_cmd: Option<&str>,
    copy_trailing_newline: bool,
    render_tx: Option<&RenderSender<A>>,
) {
    let report = |message: String| {
        toast::Scoped(0).replace(
            Span::raw(""),
            Line::styled(message, Style::default().fg(Color::DarkGray)),
            false,
        );
    };
    let fail = |message: String| {
        toast::Scoped(0).replace(
            Span::styled("failed", Style::default().fg(Color::Red)),
            Line::raw(message),
            false,
        );
    };

    if !copy_trailing_newline && text.ends_with('\n') {
        text.pop();

        if text.ends_with('\r') {
            text.pop();
        }
    }

    if !text.is_empty() {
        if payload == 1 {
            if let Err(e) = set_host_clipboard_universal(&text) {
                fail(e.to_string());
                log::warn!("Failed to set host clipboard: {}", e);
                return;
            }

            if let Some(tx) = render_tx {
                let _ = tx.send(RenderCommand::Action(Action::Redraw));
            }
            report("Copied!".into());
        } else if let Some(clip_cmd) = clip_cmd
            && !clip_cmd.is_empty()
        {
            let Some(mut child) = Command::from_script(clip_cmd, &[])
                .stdin(Stdio::piped())
                ._spawn()
            else {
                fail("CLIPcmd did not start".into());
                return;
            };

            if let Some(mut stdin) = child.stdin.take() {
                let _ = stdin.write_all(text.as_bytes());
                let _ = stdin.flush();
            } else {
                fail("CLIPcmd had no stdin".into());
                log::error!("CLIPcmd had no stdin");
            }

            wait_with_timeout(child, std::time::Duration::from_millis(500));
            report("Copied!".into());
        }
    }
}

/// Run a `Become` / `BecomeSilent` payload: shell and `@file` commands replace
/// the process via `_exec`, Lua payloads run in-process and record their exit
/// code in `state.discriminant_payload`, and empty/unresolvable payloads leave
/// `discriminant_payload` unset so the render loop resumes the TUI.
fn run_become(state: &mut MMState<'_, String, ConfigPreprocessedData>, shell: &[OsString]) {
    state.discriminant_payload = None;
    let template = state.payload();
    if template.is_empty() {
        return;
    }

    let vars = state.make_env_vars();
    let Some(strategy) =
        execute::classify_template(state, template).and_then(|s| s.resolve_relative(&vars)._elog())
    else {
        return;
    };

    #[cfg(feature = "mlua")]
    if strategy.is_lua() {
        let lua_state = crate::lua::LuaState::from_mm(state);
        let code = execute::run_lua_status(&strategy, &vars, &lua_state, true)
            .and_then(|e| e.code)
            .unwrap_or(1);
        state.discriminant_payload = Some(u8::try_from(code).unwrap_or(1));
        return;
    }

    if let Some(mut cmd_builder) = execute::build_command(&strategy, shell) {
        cmd_builder.envs(vars)._exec();
    }
}

/// Apply the exit → quit/prompt policy shared by shell children and lua
/// scripts: `Some(0)` prompts on a non-zero exit, `Some(1)` quits on success,
/// `Some(2)` resumes on user termination, `Some(3)` quits on any abnormal exit.
fn handle_execute_exit(
    state: &mut MMState<'_, String, ConfigPreprocessedData>,
    discriminant: Option<u8>,
    exit: ExitDetails,
) {
    match discriminant {
        // signal termination don't prompt
        Some(0) if exit.code.is_some_and(|c| c != 0) => {
            prompt_to_continue();
        }
        Some(1) if exit.code == Some(0) => {
            state.should_quit = true;
        }
        Some(2) => {
            if exit.code == Some(0) {
                state.should_quit = true;
            } else if exit.interrupted == Some(true) {
                // resume on user termination signal or exit 100
            } else {
                prompt_to_continue();
            }
        }
        Some(3) => {
            if exit.code == Some(0) {
                state.should_quit = true;
            }

            // quit on **any abnormal** exit
            if exit.code.is_none() || exit.interrupted == Some(false) {
                #[cfg(windows)]
                if let Some(code) = exit.code
                    && code < 0
                {
                    log::error!(
                        "Child process suffered a system crash/abnormal exit: 0x{:X}",
                        code
                    );
                }
                state.should_quit_nomatch = true;
            }
        }
        _ => {}
    }
}

fn prompt_to_continue() {
    println!("\nPress enter to continue...");
    let mut input = String::new();
    let _ = std::io::stdin().read_line(&mut input);
}

/// Copy `text` to the host clipboard with an OSC 52 escape sequence.
///
/// The sequence goes to the first terminal device that accepts it: our
/// controlling terminal, then `$SSH_TTY`, then stdout when it is a terminal.
/// The first two are unreachable by a capturing stdout redirect, so a shell
/// widget cannot swallow the copy; when only a captured stdout is left the
/// copy fails instead of reporting a success that never reached a terminal.
pub fn set_host_clipboard_universal(text: &str) -> io::Result<()> {
    // A tmux passthrough is only understood on the way into a pane; a write
    // that bypasses the multiplexer must stay bare.
    let pane_seq = osc52_sequence(text, env::var("TMUX").is_ok());
    let bare_seq = osc52_sequence(text, false);

    let mut targets = vec![("/dev/tty", &pane_seq)];
    let ssh_tty = env::var("SSH_TTY").ok();
    if let Some(path) = ssh_tty.as_deref() {
        targets.push((path, &bare_seq));
    }

    let mut last_err = None;
    for (path, seq) in targets {
        match write_seq_to(path, seq) {
            Ok(()) => {
                log::debug!("OSC 52 clipboard write to {path}");
                return Ok(());
            }
            Err(e) => {
                log::debug!("OSC 52 clipboard write to {path} failed: {e}");
                last_err = Some(e);
            }
        }
    }

    if io::stdout().is_terminal() {
        return write_seq(io::stdout(), &pane_seq);
    }
    Err(last_err.unwrap_or_else(|| {
        io::Error::new(
            io::ErrorKind::NotFound,
            "no terminal accepted the OSC 52 sequence",
        )
    }))
}

/// Build the OSC 52 copy sequence for `text`, wrapped in a tmux passthrough
/// when `tmux` is true.
fn osc52_sequence(text: &str, tmux: bool) -> String {
    use base64::Engine;
    let encoded = base64::engine::general_purpose::STANDARD.encode(text);
    if tmux {
        format!("\x1bPtmux;\x1b\x1b]52;c;{encoded}\x07\x1b\\")
    } else {
        format!("\x1b]52;c;{encoded}\x07")
    }
}

fn write_seq_to(path: &str, seq: &str) -> io::Result<()> {
    write_seq(OpenOptions::new().write(true).open(path)?, seq)
}

fn write_seq(mut sink: impl Write, seq: &str) -> io::Result<()> {
    sink.write_all(seq.as_bytes())?;
    sink.flush()
}

pub(crate) fn wait_with_timeout(mut child: Child, timeout: Duration) {
    let start = Instant::now();
    let handle = thread::spawn(move || {
        let _ = child.wait();
    });

    while start.elapsed() < timeout {
        if handle.is_finished() {
            return;
        }

        thread::sleep(Duration::from_millis(10));
    }

    log::warn!("CLIPcmd timed out");

    // there is a crate for this but for simplicity just forget about it
    // let _ = child.kill();
}

/// `@help` text: rendered `README.md` beside the first applied override (or that
/// file's leading `#` comment block) and its base directory.
fn preset_help_content(
    override_path: &Path,
    width: usize,
) -> Option<(
    matchmaker_markdown::RenderedDocument,
    Option<std::path::PathBuf>,
)> {
    let markdown = markdown_cfg();
    let base_dir = override_path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .map(Path::to_path_buf);
    if let Some(readme) = base_dir.as_ref().map(|dir| dir.join("README.md"))
        && readme.is_file()
    {
        return std::fs::read_to_string(readme)
            .ok()
            .map(|md| (markdown.render(&md, Some(width)), base_dir));
    }
    comment_header(override_path).map(|md| (markdown.render(&md, Some(width)), base_dir))
}

/// The leading `#` comment block of a preset, with the marker and one following
/// space stripped. `None` when the header has no comment lines.
fn comment_header(path: &Path) -> Option<String> {
    let src = std::fs::read_to_string(path).ok()?;
    let mut lines: Vec<&str> = Vec::new();
    for line in src.lines() {
        let content = line.trim_start();
        if let Some(rest) = content.strip_prefix('#') {
            lines.push(rest.strip_prefix(' ').unwrap_or(rest));
        } else if content.is_empty() {
            if !lines.is_empty() {
                lines.push("");
            }
        } else {
            break;
        }
    }
    while lines.last().is_some_and(|line| line.is_empty()) {
        lines.pop();
    }
    (!lines.is_empty()).then(|| lines.join("\n"))
}

#[cfg(test)]
mod tests {
    #[test]
    fn test_resolve_static_preview_delegates_to_help_factory() {
        let help_config = matchmaker::config::HelpDisplayConfig::default();
        let help_factory = |_: &matchmaker::config::HelpDisplayConfig| {
            matchmaker::Text::from("Resolved Help Content")
        };

        // Empty text delegates to help_factory
        let empty = matchmaker::Text::raw("");
        let resolved = matchmaker::resolve_static_preview(&empty, &help_factory, &help_config);
        assert_eq!(resolved.to_string(), "Resolved Help Content");

        // Non-empty static text is preserved
        let custom = matchmaker::Text::from("Custom Static Text");
        let resolved_custom =
            matchmaker::resolve_static_preview(&custom, &help_factory, &help_config);
        assert_eq!(resolved_custom.to_string(), "Custom Static Text");
    }
}
