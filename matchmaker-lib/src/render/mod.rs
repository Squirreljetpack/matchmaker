mod dynamic;
mod state;

use cba::_info;
use cba::bait::ResultExt;
use crossterm::event::{MouseButton, MouseEventKind};
pub use dynamic::*;
pub use state::*;
// ------------------------------

use std::io::Write;

use log::{debug, info, warn};
use ratatui::Frame;
use ratatui::layout::{Position, Rect};
use tokio::sync::mpsc;

#[cfg(feature = "bracketed-paste")]
use crate::PasteHandler;
use crate::action::{Action, ActionExt};
use crate::config::{CursorSetting, ExitConfig, RowConnectionStyle};
use crate::event::{BindSender, EventSender};
use crate::matcher::matcher;
use crate::message::{BindDirective, Event, Interrupt, RenderCommand};
use crate::tui::Tui;
use crate::ui::{DisplayUI, OverlayUI, PickerUI, PreviewUI, QueryUI, ResultsUI, StatusUI, UI};
use crate::{AcceptHook, ActionAliaser, ActionExtHandler, Initializer, MatchError, SSS};

fn apply_aliases<T: SSS, D, A: ActionExt>(
    buffer: &mut Vec<RenderCommand<A>>,
    aliaser: &mut ActionAliaser<T, D, A>,
    dispatcher: &mut MMState<'_, T, D>,
) {
    let mut out = Vec::new();

    for cmd in buffer.drain(..) {
        match cmd {
            RenderCommand::Action(a) => out.extend(
                aliaser(a, dispatcher)
                    .into_iter()
                    .map(RenderCommand::Action),
            ),
            other => out.push(other),
        }
    }

    *buffer = out;
}

#[allow(clippy::too_many_arguments)]
pub(crate) async fn render_loop<W: Write, T: SSS, D: 'static, S, A: ActionExt>(
    mut ui: UI,
    mut picker_ui: PickerUI<T, D>,
    mut footer_ui: DisplayUI,
    mut preview_ui: Option<PreviewUI>,
    mut tui: Tui<W>,

    mut overlay_ui: Option<OverlayUI<A, T, D>>,
    mut exit_config: ExitConfig,

    mut render_rx: mpsc::UnboundedReceiver<RenderCommand<A>>,
    controller_tx: EventSender,
    bind_tx: BindSender<A>,

    accept_hook: AcceptHook<T, D, S>,
    mut dynamic_handlers: DynamicHandlers<T, D>,
    mut ext_handler: Option<ActionExtHandler<T, D, A>>,
    mut ext_aliaser: Option<ActionAliaser<T, D, A>>,
    initializer: Option<Initializer<T, D>>,
    #[cfg(feature = "bracketed-paste")] //
    mut paste_handler: Option<PasteHandler<T, D>>,
) -> Result<Vec<S>, MatchError> {
    let mut state = State::new();

    if let Some(handler) = initializer {
        handler(&mut state.dispatcher(
            &mut ui,
            &mut picker_ui,
            &mut footer_ui,
            &mut preview_ui,
            &controller_tx,
        ));
    }

    let mut click = Click::None;
    #[cfg(feature = "image")]
    let (mut image_cells, mut was_image_covered) = (Vec::new(), false);

    // place the initial command in the state where the preview listener can access
    if let Some(ref p) = preview_ui {
        state.update_preview_payload(p.get_initial_command());
    }

    let mut buffer = Vec::with_capacity(256);

    while render_rx.recv_many(&mut buffer, 256).await > 0 {
        if state.iteration == 0 {
            log::debug!("Render loop started");
        }

        // process (per-batch) exit conditions
        // exit_config.first — use get_current to seed selector with current idx, then accept.
        if exit_config.first && picker_ui.results.status.matched_count == 1 {
            picker_ui.selector.clear();
            picker_ui.results.cursor_jump(0);
            log::trace!("Exiting due to exit.first on iteration {}", state.iteration);

            tui.exit(None);
            let mut dispatcher = state.dispatcher(
                &mut ui,
                &mut picker_ui,
                &mut footer_ui,
                &mut preview_ui,
                &controller_tx,
            );
            let ret = accept_hook(&mut dispatcher);

            return Ok(ret);
        }

        let (mut did_pause, mut did_reload, mut did_exit, mut did_cursor_wrap, mut did_tick) = (
            false, false, None, false, //
            None,  // ticked(only_tick)
        );

        if let Some(aliaser) = &mut ext_aliaser {
            apply_aliases(
                &mut buffer,
                aliaser,
                &mut state.dispatcher(
                    &mut ui,
                    &mut picker_ui,
                    &mut footer_ui,
                    &mut preview_ui,
                    &controller_tx,
                ),
            )
        };

        let mut events = buffer.drain(..);
        while let Some(event) = events.next() {
            state.clear_interrupt();
            if state.should_quit {
                log::debug!("Exiting due to should_quit");
                tui.exit(None);
                let mut dispatcher = state.dispatcher(
                    &mut ui,
                    &mut picker_ui,
                    &mut footer_ui,
                    &mut preview_ui,
                    &controller_tx,
                );
                let ret = accept_hook(&mut dispatcher);
                return Ok(ret);
            } else if state.should_quit_nomatch {
                log::debug!("Exiting due to should_quit_nomatch");
                return Err(MatchError::NoMatch);
            }

            if !matches!(event, RenderCommand::Tick) {
                info!("Received {event:?}");
                did_tick = Some(false);
            } else if did_tick.is_none() {
                did_tick = Some(true);
                // log::trace!("Recieved {event:?}");
            }

            match event {
                #[cfg(feature = "bracketed-paste")]
                RenderCommand::Paste(content) => {
                    if let Some(handler) = &mut paste_handler {
                        let content = {
                            handler(
                                content,
                                &state.dispatcher(
                                    &mut ui,
                                    &mut picker_ui,
                                    &mut footer_ui,
                                    &mut preview_ui,
                                    &controller_tx,
                                ),
                            )
                        };
                        if !content.is_empty() {
                            if let Some(x) = overlay_ui.as_mut()
                                && x.index().is_some()
                            {
                                let mut dispatcher = state.dispatcher(
                                    &mut ui,
                                    &mut picker_ui,
                                    &mut footer_ui,
                                    &mut preview_ui,
                                    &controller_tx,
                                );
                                for c in content.chars() {
                                    x.handle_input(c, &mut dispatcher);
                                }
                            } else {
                                picker_ui.query.push_str(&content);
                            }
                        }
                    }
                }
                RenderCommand::Resize(area) => {
                    tui.resize(area);
                    ui.update_dimensions(area);
                }
                RenderCommand::Refresh => {
                    picker_ui.header.init();
                    footer_ui.init();
                    picker_ui.query.set_prompt(None);
                    picker_ui.status.set(None);
                    picker_ui.status.init();
                    picker_ui.results.set_dirty();
                }
                RenderCommand::Redraw => {
                    picker_ui.results.invalidate_widths();
                    tui.flush();
                }
                RenderCommand::HeaderTable(columns) => {
                    picker_ui.header.header_table(columns);
                }
                RenderCommand::Mouse(mouse) => {
                    use crate::config::Side;
                    // we could also impl this in the aliasing step
                    let pos = Position::from((mouse.column, mouse.row));
                    let layout = state.layout;
                    let allow_bg_mouse = overlay_ui
                        .as_ref()
                        .and_then(|x| x.current())
                        .is_none_or(|o| o.allow_mouse() == Some(true));

                    match mouse.kind {
                        MouseEventKind::Down(MouseButton::Left) if allow_bg_mouse => {
                            let results_inner =
                                picker_ui.results.config.frame.inner_of(layout.results);
                            if let Some(p) = preview_ui.as_mut()
                                && p.visible()
                                && let drag_width = p.drag_width()
                                && drag_width > 0
                                && let Some(side) = p.setting().map(|s| &s.layout.side)
                                && match side {
                                    Side::Right => {
                                        let drag_area = Rect {
                                            x: layout.preview.x,
                                            y: layout.preview.y,
                                            width: drag_width,
                                            height: layout.preview.height,
                                        };
                                        drag_area.contains(pos)
                                    }
                                    Side::Left => {
                                        let drag_area = Rect {
                                            x: layout.preview.x
                                                + layout.preview.width.saturating_sub(drag_width),
                                            y: layout.preview.y,
                                            width: drag_width,
                                            height: layout.preview.height,
                                        };
                                        drag_area.contains(pos)
                                    }
                                    Side::Bottom => {
                                        let drag_area = Rect {
                                            x: layout.preview.x,
                                            y: layout.preview.y,
                                            width: layout.preview.width,
                                            height: drag_width,
                                        };
                                        drag_area.contains(pos)
                                    }
                                    Side::Top => {
                                        let drag_area = Rect {
                                            x: layout.preview.x,
                                            y: layout.preview.y
                                                + layout.preview.height.saturating_sub(drag_width),
                                            width: layout.preview.width,
                                            height: drag_width,
                                        };
                                        drag_area.contains(pos)
                                    }
                                }
                            {
                                state.dragging = Some(Err(pos));
                                _info!(state.dragging);
                            } else if results_inner.contains(pos) {
                                let relative_x = pos.x.saturating_sub(results_inner.x);
                                if let Some(idx) = picker_ui.results.get_gutter_col_idx(relative_x)
                                {
                                    _info!(state.dragging);
                                    state.dragging = Some(Ok((pos, idx)));
                                } else {
                                    let y = mouse.row - results_inner.top();
                                    debug!("Results clicked at: {y}");
                                    click = Click::ResultPos(y);
                                    state.insert(Event::ResultsClicked);
                                }
                            } else if layout.input.contains(pos) {
                                state.insert(Event::QueryClicked);
                                // The X offset of the start of the visible text relative to the terminal
                                let text_start_x = layout.input.x + picker_ui.query.left();

                                if pos.x >= text_start_x {
                                    let visual_offset = pos.x - text_start_x;
                                    picker_ui.query.set_at_visual_offset(visual_offset);
                                } else {
                                    picker_ui.query.set(None, 0);
                                }
                            } else if layout.status.contains(pos) {
                                state.insert(Event::StatusClicked);
                                let x = pos.x.saturating_sub(layout.status.x);
                                debug!("Status clicked at x: {x}");
                                if let Some(action) =
                                    find_interaction(picker_ui.status.interactions(), x)
                                {
                                    click = Click::Semantic(action);
                                }
                            } else if layout.header.contains(pos) {
                                state.insert(Event::HeaderClicked);
                                let rel_x = pos.x.saturating_sub(layout.header.x);
                                let rel_y = pos.y.saturating_sub(layout.header.y);
                                debug!("Header clicked at x: {rel_x}, y: {rel_y}");

                                if let Some(action) = picker_ui.header.get_interaction(rel_x, rel_y)
                                {
                                    click = Click::Semantic(action);
                                }
                            } else if layout.footer.contains(pos) {
                                state.insert(Event::FooterClicked);
                                let rel_x = pos.x.saturating_sub(layout.footer.x);
                                let rel_y = pos.y.saturating_sub(layout.footer.y);
                                debug!("Footer clicked at x: {rel_x}, y: {rel_y}");

                                if let Some(action) = footer_ui.get_interaction(rel_x, rel_y) {
                                    click = Click::Semantic(action);
                                }
                            } else if layout.toast.contains(pos) {
                                state.insert(Event::ToastClicked);
                            } else if preview_ui.as_ref().is_some_and(|p| p.visible())
                                && layout.preview.contains(pos)
                            {
                                state.insert(Event::PreviewClicked);
                            }
                        }
                        MouseEventKind::ScrollDown
                        | MouseEventKind::ScrollUp
                        | MouseEventKind::ScrollLeft
                        | MouseEventKind::ScrollRight => {
                            let mut dispatcher = state.dispatcher(
                                &mut ui,
                                &mut picker_ui,
                                &mut footer_ui,
                                &mut preview_ui,
                                &controller_tx,
                            );
                            did_cursor_wrap = handle_mouse_scroll(
                                mouse.kind,
                                pos,
                                layout,
                                &mut dispatcher,
                                overlay_ui.as_mut(),
                            );
                        }
                        MouseEventKind::Drag(MouseButton::Left) if allow_bg_mouse => {
                            if let Some(Err(start_pos)) = &mut state.dragging
                                && let Some(p) = preview_ui.as_mut()
                            {
                                let side =
                                    p.setting().map(|s| &s.layout.side).unwrap_or(&Side::Right);
                                match side {
                                    Side::Right => {
                                        if pos.x < start_pos.x {
                                            p.expand(start_pos.x - pos.x);
                                        } else if pos.x > start_pos.x {
                                            p.shrink(pos.x - start_pos.x);
                                        }
                                    }
                                    Side::Left => {
                                        if pos.x > start_pos.x {
                                            p.expand(pos.x - start_pos.x);
                                        } else if pos.x < start_pos.x {
                                            p.shrink(start_pos.x - pos.x);
                                        }
                                    }
                                    Side::Bottom => {
                                        if pos.y < start_pos.y {
                                            p.expand(start_pos.y - pos.y);
                                        } else if pos.y > start_pos.y {
                                            p.shrink(pos.y - start_pos.y);
                                        }
                                    }
                                    Side::Top => {
                                        if pos.y > start_pos.y {
                                            p.expand(pos.y - start_pos.y);
                                        } else if pos.y < start_pos.y {
                                            p.shrink(start_pos.y - pos.y);
                                        }
                                    }
                                }
                                *start_pos = pos;
                            } else if let Some(Ok((start_pos, stored_column))) = &mut state.dragging
                            {
                                if pos.x > start_pos.x {
                                    picker_ui
                                        .results
                                        .resize_col((pos.x - start_pos.x) as i16, *stored_column);
                                } else if pos.x < start_pos.x {
                                    picker_ui.results.resize_col(
                                        -((start_pos.x - pos.x) as i16),
                                        *stored_column,
                                    );
                                }
                                *start_pos = pos;
                            }
                        }
                        MouseEventKind::Up(MouseButton::Left) => {
                            state.dragging = None;
                        }
                        _ => {}
                    }
                }
                RenderCommand::NoMatch => {
                    return Err(MatchError::NoMatch);
                }
                RenderCommand::Empty => {
                    return Ok(vec![]);
                }
                RenderCommand::Action(action) => 'action: {
                    // Handlers reached from this arm may request an interrupt
                    // (e.g. paging help from a prompt overlay), so early exits
                    // break out to the interrupt check below rather than
                    // continuing the event loop, which would clear it.
                    if let Some(x) = overlay_ui.as_mut()
                        && match action {
                            Action::Char(c) => x.handle_input(
                                c,
                                &mut state.dispatcher(
                                    &mut ui,
                                    &mut picker_ui,
                                    &mut footer_ui,
                                    &mut preview_ui,
                                    &controller_tx,
                                ),
                            ),
                            _ => x.handle_action(
                                &action,
                                &mut state.dispatcher(
                                    &mut ui,
                                    &mut picker_ui,
                                    &mut footer_ui,
                                    &mut preview_ui,
                                    &controller_tx,
                                ),
                            ),
                        }
                    {
                        break 'action;
                    }
                    let PickerUI {
                        query,
                        results,
                        worker,
                        selector,
                        filtering,
                        ..
                    } = &mut picker_ui;
                    match action {
                        Action::Select => {
                            if let Some((idx, _)) = worker.get_nth_indexed(results.index()) {
                                results.changed[0] = true;
                                selector.insert(idx);
                            }
                        }
                        Action::Deselect => {
                            if let Some((idx, _)) = worker.get_nth_indexed(results.index()) {
                                results.changed[0] = true;
                                selector.shift_remove(&idx);
                            }
                        }
                        Action::ToggleSelection => {
                            if let Some((idx, _)) = worker.get_nth_indexed(results.index()) {
                                results.changed[0] = true;
                                if selector.contains(&idx) {
                                    selector.shift_remove(&idx);
                                } else {
                                    selector.insert(idx);
                                }
                            }
                        }
                        Action::CycleSelections => {
                            results.changed[0] = true;
                            selector.cycle_all_bg(worker.matched_indices());
                        }
                        Action::ClearSelections => {
                            results.changed[0] = true;
                            selector.clear();
                        }
                        Action::Accept => {
                            if selector.is_empty()
                                && worker.get_nth(results.index()).is_none()
                                && !exit_config.allow_empty
                            {
                                break 'action;
                            };
                            tui.exit(None);
                            let mut dispatcher = state.dispatcher(
                                &mut ui,
                                &mut picker_ui,
                                &mut footer_ui,
                                &mut preview_ui,
                                &controller_tx,
                            );
                            let ret = accept_hook(&mut dispatcher);
                            return Ok(ret);
                        }
                        Action::Quit(code) => {
                            return Err(MatchError::Abort(code));
                        }

                        // Results
                        Action::ToggleWrap => {
                            results.wrap(!results.is_wrap());
                        }
                        Action::ToggleHeaderWrap => {
                            picker_ui.header.wrap(!picker_ui.header.is_wrap());
                        }
                        Action::Up(x) | Action::Down(x) => {
                            let next = matches!(action, Action::Down(_)) ^ results.reverse();
                            for _ in 0..x.into() {
                                did_cursor_wrap = if next {
                                    results.cursor_next()
                                } else {
                                    results.cursor_prev()
                                };
                            }
                        }
                        Action::Pos(pos) => {
                            let pos = if pos >= 0 {
                                pos as u32
                            } else {
                                results.status.matched_count.saturating_sub((-pos) as u32)
                            };
                            results.cursor_jump(pos);
                        }
                        Action::QueryPos(pos) => {
                            let pos = if pos >= 0 {
                                pos as u16
                            } else {
                                (query.len() as u16).saturating_sub((-pos) as u16)
                            };
                            query.set(None, pos);
                        }
                        Action::HScroll(n) | Action::VScroll(n) => {
                            if let Some(p) = &mut preview_ui
                                && !p.config.wrap
                                && false
                            // track mouse location?
                            {
                                p.scroll(true, n);
                            } else if !matches!(action, Action::HScroll(_))
                                || n >= 0
                                || results.hscroll > 0
                                || !query.is_empty()
                            {
                                results.current_scroll(n, matches!(action, Action::HScroll(_)));
                            }
                        }
                        Action::HalfPageDown | Action::HalfPageUp => {
                            let x = results.height().div_ceil(2);
                            let next = matches!(action, Action::HalfPageDown) ^ results.reverse();
                            for _ in 0..x.into() {
                                did_cursor_wrap = if next {
                                    results.cursor_next()
                                } else {
                                    results.cursor_prev()
                                };
                            }
                        }

                        // Preview Navigation
                        Action::PreviewUp(n) => {
                            if let Some(p) = preview_ui.as_mut() {
                                p.up(n)
                            }
                        }
                        Action::PreviewDown(n) => {
                            if let Some(p) = preview_ui.as_mut() {
                                p.down(n)
                            }
                        }
                        Action::ExpandPreview(n) => {
                            if let Some(p) = preview_ui.as_mut() {
                                p.expand(n)
                            }
                        }
                        Action::ShrinkPreview(n) => {
                            if let Some(p) = preview_ui.as_mut() {
                                p.shrink(n)
                            }
                        }
                        Action::PreviewHalfPageUp | Action::PreviewHalfPageDown => {
                            if let Some(p) = preview_ui.as_mut() {
                                let n = p.area.height.div_ceil(2);

                                if matches!(action, Action::PreviewHalfPageUp) {
                                    p.up(n)
                                } else {
                                    p.down(n)
                                }
                            }
                        }

                        Action::PreviewHScroll(x) | Action::PreviewScroll(x) => {
                            if let Some(p) = preview_ui.as_mut() {
                                let horizontal = matches!(action, Action::PreviewHScroll(_));

                                if !horizontal && p.zooms_on_scroll() {
                                    p.zoom(x);
                                } else {
                                    p.scroll(horizontal, x);
                                }
                            }
                        }
                        Action::PreviewJump => {
                            if let Some(p) = preview_ui.as_mut() {
                                p.jump()
                            }
                        }

                        // Preview
                        Action::NextPreview | Action::PrevPreview => {
                            if let Some(p) = preview_ui.as_mut() {
                                p.cycle_layout(matches!(action, Action::PrevPreview));
                                if !p.command().is_empty() {
                                    state.update_preview_payload(p.command());
                                }
                            }
                        }

                        Action::Preview(context) => {
                            if let Some(p) = preview_ui.as_mut() {
                                if !state.update_preview_payload(context.as_str()) {
                                    toggle_preview(p)
                                } else {
                                    open_preview(p);
                                }
                            };
                        }
                        Action::Help(context) => {
                            if let Some(p) = preview_ui.as_mut() {
                                // empty payload signifies help
                                if !state.update_preview_set(Err(context.into())) {
                                    state.update_preview_unset()
                                } else {
                                    open_preview(p);
                                }
                            };
                        }
                        Action::SetPreview(idx) => {
                            if let Some(p) = preview_ui.as_mut() {
                                if let Some(idx) = idx {
                                    p.set_layout(idx);
                                } else {
                                    state.update_preview_payload(p.command());
                                }
                            }
                        }
                        Action::SwitchPreview(idx) => {
                            if let Some(p) = preview_ui.as_mut() {
                                if let Some(idx) = idx {
                                    if !p.set_layout(idx)
                                        && !state.update_preview_payload(p.command())
                                    {
                                        toggle_preview(p);
                                    }
                                } else {
                                    toggle_preview(p)
                                }
                            }
                        }
                        Action::TogglePreviewWrap => {
                            if let Some(p) = preview_ui.as_mut() {
                                p.wrap(!p.is_wrap());
                            }
                        }

                        // Programmable
                        Action::Execute(payload) => {
                            state.set_interrupt(Interrupt::Execute, payload);
                        }
                        Action::ExecuteAsync(ref payload) | Action::ExecuteThen(ref payload) => {
                            let is_async = matches!(action, Action::ExecuteAsync(_));
                            let payload = payload.clone();

                            let mut remainder = crate::action::Actions::default();
                            for cmd in events.by_ref() {
                                if let RenderCommand::Action(a) = cmd {
                                    remainder.push(a);
                                }
                            }

                            if let Some(id) = state.stash_actions(remainder, bind_tx.clone()) {
                                state.set_interrupt(Interrupt::ExecuteAsync, payload);
                                state.discriminant_payload =
                                    Some(2 * id + (if is_async { 0 } else { 1 }));
                            } else {
                                log::error!("No free slots left: remaining actions dropped");
                            }
                        }
                        Action::ExecuteSilent(payload) => {
                            state.set_interrupt(Interrupt::ExecuteSilent, payload);
                        }
                        Action::Store(payload) => {
                            state.envs.set("MM_STORE", payload);
                        }
                        Action::Become(payload) => {
                            state.set_interrupt(Interrupt::Become, payload);
                        }
                        Action::BecomeSilent(payload) => {
                            state.set_interrupt(Interrupt::BecomeSilent, payload);
                        }
                        Action::Reload(payload) => {
                            state.set_interrupt(Interrupt::Reload, payload);
                        }
                        Action::Print(payload) => {
                            state.set_interrupt(Interrupt::Print, payload);
                        }

                        // Columns
                        Action::SwitchColumn(col_name) => {
                            if !*filtering {
                                break 'action;
                            }

                            if worker.query.active_column_name(query.str_at_cursor()) != col_name
                                && worker.columns.iter().any(|c| *c.name == col_name)
                            {
                                query.prepare_column_change();
                                query.push_str(&format!("%{} ", col_name));
                            } else {
                                log::warn!("Column {} not found in worker columns", col_name);
                            }
                        }
                        Action::NextColumn | Action::PrevColumn => {
                            if !picker_ui.filtering {
                                break 'action;
                            }
                            let active_idx = picker_ui.active_column_index_raw();

                            let columns = &picker_ui.worker.columns;
                            let num_columns = columns.len();
                            if num_columns > 0 {
                                picker_ui.query.prepare_column_change();

                                // Columns excluded from matching (`ignore`) are
                                // display-only: a query routed to one matches
                                // everything, so step over them like hidden ones.
                                let hidden = picker_ui.results.hidden_cols();
                                let mut next_idx = active_idx;
                                for _ in 0..num_columns {
                                    next_idx = match action {
                                        Action::NextColumn => {
                                            hidden.next_gap_wrapping(next_idx + 1)
                                        }
                                        Action::PrevColumn => {
                                            hidden.prev_gap_wrapping(next_idx).unwrap_or(next_idx)
                                        }
                                        _ => unreachable!(),
                                    };
                                    if columns[next_idx].filter() {
                                        break;
                                    }
                                }

                                let col_name = &columns[next_idx].name;
                                picker_ui.query.push_str(&format!("%{} ", col_name));
                            }
                        }
                        // todo: take (Option) strings for both hide/unhide/expand/shrink, check if string is int treat as int, otherwise search for name
                        // todo: instead of clearing preferred_width, simply
                        Action::HideColumn(col_name) => {
                            let idx = if let Some(name) = col_name {
                                let Some(idx) = worker.columns.iter().position(|c| *c.name == name)
                                else {
                                    break 'action;
                                };
                                idx
                            } else {
                                picker_ui.active_column_index()
                            };

                            if idx == picker_ui.worker.query.primary_column_index() {
                                log::error!("Cannot hide default column");
                                break 'action;
                            } else {
                                while picker_ui.active_column_index_raw() == idx {
                                    let last = picker_ui.query.input();
                                    picker_ui.query.prepare_column_change();
                                    if picker_ui.query.input() == last {
                                        picker_ui.query.clear();
                                        break;
                                    }
                                }
                            }

                            log::info!("Hiding col: {idx}");

                            picker_ui.results.hc_set(idx);
                        }

                        Action::UnhideColumn(col_name) => {
                            if let Some(name) = col_name {
                                let Some(idx) = worker.columns.iter().position(|c| *c.name == name)
                                else {
                                    break 'action;
                                };
                                results.hc_unset(idx);
                            } else {
                                results.hc_pop();
                            }
                        }
                        Action::ExpandColumn(ref col_idx) | Action::ShrinkColumn(ref col_idx) => {
                            let delta: i16 = if matches!(action, Action::ExpandColumn(_)) {
                                1
                            } else {
                                -1
                            };

                            // `col_idx` is already in the non-hidden columns
                            // space and applies directly. None means "act on
                            // the active column", which requires a lookup in
                            // the all-columns space and then translation.
                            let v_idx = if let Some(idx) = col_idx {
                                Some(*idx)
                            } else {
                                let idx = picker_ui.active_column_index();
                                picker_ui.results.shrink_idx(idx)
                            };

                            if let Some(v) = v_idx {
                                picker_ui.results.resize_col(delta, v);
                            }
                        }

                        // Edit
                        Action::SetQuery(context) => {
                            query.set(context, u16::MAX);
                        }
                        Action::InsertQuery(context) => {
                            query.insert_str(&context);
                        }
                        Action::ForwardChar => query.forward_char(),
                        Action::BackwardChar => query.backward_char(),
                        Action::ForwardWord => query.forward_word(),
                        Action::BackwardWord => query.backward_word(),
                        Action::DeleteChar => query.delete(),
                        Action::DeleteWord => query.delete_word(),
                        Action::DeleteLineStart => query.delete_line_start(),
                        Action::DeleteLineEnd => query.delete_line_end(),
                        Action::ClearQuery => query.clear(),
                        Action::ClearQueryRight => query.delete_line_end(),
                        Action::ClearQueryLeft => query.delete_line_start(),

                        // Other
                        Action::Redraw => {
                            tui.flush();
                        }
                        Action::ToggleExitFirst(x) => {
                            exit_config.first = match x {
                                None => !exit_config.first,
                                Some(x) => x,
                            }
                        }
                        Action::Overlay(index) => {
                            if let Some(x) = overlay_ui.as_mut() {
                                let area = ui.area();
                                x.enable(
                                    index,
                                    &area,
                                    &mut state.dispatcher(
                                        &mut ui,
                                        &mut picker_ui,
                                        &mut footer_ui,
                                        &mut preview_ui,
                                        &controller_tx,
                                    ),
                                );
                                tui.flush();
                            };
                        }
                        Action::Custom(e) => {
                            if let Some(handler) = &mut ext_handler {
                                handler(
                                    e,
                                    &mut state.dispatcher(
                                        &mut ui,
                                        &mut picker_ui,
                                        &mut footer_ui,
                                        &mut preview_ui,
                                        &controller_tx,
                                    ),
                                );
                            }
                        }
                        Action::Char(c) => picker_ui.query.push_char(c),

                        // unreachable
                        Action::PrintKey => {}
                        Action::Semantic(_) => {}
                        Action::Trace(_) => {}
                    }
                }
                _ => {}
            }

            let interrupt = state.interrupt();

            match interrupt {
                Interrupt::None => continue,
                Interrupt::Execute => {
                    // because of this, we don't want to send controller events until after resuming at batch end
                    if controller_tx.send(Event::Pause).is_err() {
                        break;
                    }
                    tui.enter_execute();
                    if did_exit.is_none() {
                        did_exit = Some(true);
                    }
                    did_pause = true;
                }
                Interrupt::Reload => {
                    picker_ui.restart();
                    state.synced = [false, false, true];
                    did_reload = true;
                }
                Interrupt::Become | Interrupt::BecomeSilent => {
                    if controller_tx.send(Event::Pause).is_err() {
                        break;
                    }
                    tui.exit(None);
                    did_pause = true;
                }
                _ => {}
            }
            // Apply interrupt effect
            {
                let mut dispatcher = state.dispatcher(
                    &mut ui,
                    &mut picker_ui,
                    &mut footer_ui,
                    &mut preview_ui,
                    &controller_tx,
                );
                for h in dynamic_handlers.1.get_mut(interrupt) {
                    h(&mut dispatcher);
                }

                if matches!(interrupt, Interrupt::Become | Interrupt::BecomeSilent) {
                    if let Some(code) = state.discriminant_payload.take() {
                        return Err(MatchError::Become(code));
                    }
                    if did_exit.is_none() {
                        did_exit = Some(true);
                    }
                }
            }
        }

        // debug!("{state:?}");

        // ------------- update state + render ------------------------
        picker_ui.update();
        if did_cursor_wrap {
            log::trace!("cursor wrapped"); // todo: event handler?
        }

        // resume tui
        if let Some(clear) = did_exit {
            tui.return_execute(clear)
                .map_err(|e| MatchError::TUIError(e.to_string()))?;
            tui.flush();
        }

        #[allow(unused)]
        let mut cursor_y_offset = 0;

        // 2. Compute layout geometry & update state outside the draw closure
        let layout = update_layout_and_state(
            tui.area,
            &mut state,
            &mut picker_ui,
            &mut footer_ui,
            preview_ui.as_mut(),
            &mut ui,
            overlay_ui.as_mut(),
        );

        if state.update_input(&picker_ui.query.input()) {
            picker_ui.results.set_dirty();
            if picker_ui.query.config.reset_cursor_on_query_change {
                let cursor_disabled = picker_ui.results.cursor_disabled();
                picker_ui.results.cursor_jump(0);
                if cursor_disabled {
                    picker_ui.results.disable_cursor(true);
                }
            }
            state.insert(Event::QueryChange)
        }

        picker_ui
            .results
            .update_table(&mut picker_ui.worker, &picker_ui.selector, &mut matcher());

        state.update(&mut picker_ui, &overlay_ui);

        if did_tick.is_some() {
            #[cfg(feature = "image")]
            if was_image_covered
                && overlay_ui.as_ref().is_none_or(|x| x.index().is_none())
                && preview_ui
                    .as_ref()
                    .is_some_and(|p| p.visible() && p.image_ready())
            {
                tui.flush();
            }

            // 3. Pure rendering phase
            tui.terminal
                .draw(|frame| {
                    let area = frame.area();

                    render_ui(frame, area, &ui);

                    picker_ui.results.render(frame, layout.results);
                    render_display(
                        frame,
                        layout.header,
                        &mut picker_ui.header,
                        &picker_ui.results,
                        picker_ui.results.reverse(),
                    );
                    render_display(
                        frame,
                        layout.footer,
                        &mut footer_ui,
                        &picker_ui.results,
                        !picker_ui.results.reverse(),
                    );

                    ui.toast
                        .render(frame, layout.toast, picker_ui.results.reverse());

                    if let Some(preview_ui) = preview_ui.as_mut()
                        && preview_ui.visible()
                    {
                        render_preview(frame, layout.preview, preview_ui);
                        #[cfg(feature = "image")]
                        collect_image_cells(frame.buffer_mut(), preview_ui.area, &mut image_cells);
                    } else {
                        #[cfg(feature = "image")]
                        image_cells.clear();
                    }

                    let inline_status_w =
                        if layout.status.y == layout.input.y + picker_ui.query.top() {
                            layout.status.width
                        } else {
                            0
                        };

                    cursor_y_offset =
                        render_input(frame, layout.input, &mut picker_ui.query, inline_status_w).y;

                    render_status(
                        frame,
                        layout.status,
                        &mut picker_ui.status,
                        &picker_ui.results,
                        ui.area().width,
                    );

                    if let Some(x) = overlay_ui.as_mut() {
                        x.draw(frame);
                    }

                    #[cfg(feature = "image")]
                    {
                        was_image_covered =
                            force_overwritten_image_cells(frame.buffer_mut(), &image_cells);
                    }
                })
                .map_err(|e| MatchError::TUIError(e.to_string()))?;
        }

        drop(events);
        buffer.clear();

        // note: the remainder could be scoped by a conditional on having run?
        // ====== Event handling ==========
        let events = state.events();

        // ---- Invoke handlers -------
        let mut dispatcher = state.dispatcher(
            &mut ui,
            &mut picker_ui,
            &mut footer_ui,
            &mut preview_ui,
            &controller_tx,
        );
        // if let Some((signal, handler)) = signal_handler &&
        // let s = signal.load(std::sync::atomic::Ordering::Acquire) &&
        // s > 0
        // {
        //     handler(s, &mut dispatcher);
        //     signal.store(0, std::sync::atomic::Ordering::Release);
        // };

        // ping handlers with events
        for h in dynamic_handlers.0.try_all(events) {
            h(&mut dispatcher, &events)
        }

        // send events into event loop controller
        if did_tick != Some(true) || !events.is_empty() {
            controller_tx.send(events)._elog();
        }

        state.reset();

        // =================================

        if did_pause {
            log::debug!("Waiting for ack response to pause");
            if controller_tx.send(Event::Resume).is_err() {
                break;
            };
            // due to control flow, this does nothing, but is anyhow a useful safeguard to guarantee the pause
            while let Some(msg) = render_rx.recv().await {
                if matches!(msg, RenderCommand::Ack) {
                    log::debug!("Received ack response to resume");
                    break;
                }
            }
        }
        if did_reload {
            controller_tx.send(Event::Reloaded)._elog();
        }

        click.process(&mut picker_ui.results, &mut buffer, &bind_tx);
    }

    Err(MatchError::EventLoopClosed)
}

// ------------------------- HELPERS ----------------------------

fn handle_mouse_scroll<T: SSS, D: 'static, A: ActionExt>(
    kind: MouseEventKind,
    pos: Position,
    layout: Layout,
    state: &mut MMState<'_, T, D>,
    overlay_ui: Option<&mut OverlayUI<A, T, D>>,
) -> bool {
    if let Some(overlay_ui) = overlay_ui
        && let Some(allow) = overlay_ui.current().map(|o| o.allow_mouse())
    {
        match allow {
            None => {
                let action = match kind {
                    MouseEventKind::ScrollUp => Action::Up(1),
                    MouseEventKind::ScrollDown => Action::Down(1),
                    _ => return false,
                };
                overlay_ui.handle_action(&action, state);
                return false;
            }
            Some(false) => return false,
            Some(true) => {}
        }
    }

    match kind {
        MouseEventKind::ScrollDown | MouseEventKind::ScrollUp => {
            if layout.toast.contains(pos) {
                state
                    .ui
                    .toast
                    .scroll(if matches!(kind, MouseEventKind::ScrollDown) {
                        1
                    } else {
                        -1
                    });
                state.insert(Event::ToastScrolled);
            } else if layout.preview.contains(pos) {
                if let Some(p) = state.preview_ui.as_mut() {
                    if matches!(kind, MouseEventKind::ScrollDown) {
                        p.down(1);
                    } else {
                        p.up(1);
                    }
                    state.insert(Event::PreviewScrolled);
                }
            } else {
                state.insert(Event::ResultsScrolled);
                let next =
                    matches!(kind, MouseEventKind::ScrollDown) ^ state.picker_ui.results.reverse();
                return if next {
                    state.picker_ui.results.cursor_next()
                } else {
                    state.picker_ui.results.cursor_prev()
                };
            }
        }
        MouseEventKind::ScrollLeft | MouseEventKind::ScrollRight => {
            let left = matches!(kind, MouseEventKind::ScrollLeft);
            if layout.toast.contains(pos) {
                // The toast only scrolls vertically.
            } else if layout.preview.contains(pos) {
                if let Some(p) = state.preview_ui.as_mut() {
                    p.scroll(true, if left { -1 } else { 1 });
                    state.insert(Event::PreviewScrolled);
                }
            } else if !left
                || state.picker_ui.results.hscroll > 0
                || !state.picker_ui.query.is_empty()
            {
                state
                    .picker_ui
                    .results
                    .current_scroll(if left { -1 } else { 1 }, true);
                state.insert(Event::ResultsScrolled);
            }
        }
        _ => {}
    }

    false
}

pub enum Click {
    None,
    ResultPos(u16),
    Semantic(String),
}

impl Click {
    fn process<A: ActionExt>(
        &mut self,
        results: &mut ResultsUI,
        _buffer: &mut Vec<RenderCommand<A>>,
        bind_tx: &BindSender<A>,
    ) {
        match self {
            Click::ResultPos(y) => {
                if let Some(idx) = results.get_index_of_row(*y) {
                    results.cursor_jump(idx);
                }
            }
            Click::Semantic(s) => {
                bind_tx
                    .send(BindDirective::Action(Action::Semantic(s.clone())))
                    ._elog();
                log::debug!("Click triggered: @{s}");
            }
            _ => {}
        }
        *self = Click::None
    }
}

pub(crate) fn find_interaction<T>(setting: &[(T, String)], x: u16) -> Option<String>
where
    T: Copy + Into<u16>,
{
    setting
        .iter()
        .rev()
        .find(|(start, _)| x >= (*start).into())
        .map(|(_, action)| action.clone())
        .filter(|action| !action.is_empty())
}

#[cfg(feature = "image")]
fn collect_image_cells(buf: &ratatui::buffer::Buffer, area: Rect, out: &mut Vec<(u16, u16)>) {
    use ratatui::buffer::CellDiffOption;

    out.clear();
    let clamped = area.intersection(*buf.area());
    for y in clamped.top()..clamped.bottom() {
        for x in clamped.left()..clamped.right() {
            if matches!(
                buf[(x, y)].diff_option,
                CellDiffOption::Skip | CellDiffOption::ForcedWidth(_)
            ) {
                out.push((x, y));
            }
        }
    }
}

/// Forces terminal overwrites on any image cell (`Skip` / `ForcedWidth`) replaced by a later
/// widget so `Clear`-ed cells matching `prev_buf` do not let graphics bleed through.
#[cfg(feature = "image")]
fn force_overwritten_image_cells(
    buf: &mut ratatui::buffer::Buffer,
    image_cells: &[(u16, u16)],
) -> bool {
    use ratatui::buffer::CellDiffOption;

    let mut covered = false;
    for &(x, y) in image_cells {
        let cell = &mut buf[(x, y)];
        if matches!(cell.diff_option, CellDiffOption::None) {
            cell.set_diff_option(CellDiffOption::AlwaysUpdate);
            covered = true;
        }
    }
    covered
}

/// Show the preview.
fn open_preview(p: &mut PreviewUI) {
    p.show(true);
}

/// Toggle the preview, opening it through [`open_preview`].
fn toggle_preview(p: &mut PreviewUI) {
    if p.visible() {
        p.show(false);
    } else {
        open_preview(p);
    }
}

fn render_preview(frame: &mut Frame, area: Rect, ui: &mut PreviewUI) {
    assert!(ui.visible()); // don't call if not visible.

    frame.render_widget(ui.frame().as_static_block(), area);

    // The text widget goes below the image widget
    #[allow(unused_mut)]
    let mut body = ui.area;
    #[cfg(feature = "image")]
    if let Some(image) = ui.image_widget(&mut body) {
        frame.render_widget(image, ui.area);
        if body.height == 0 {
            return;
        }
    }

    let widget = ui.make_preview(body.height);
    frame.render_widget(widget, body);
}

/// Returns the offset of the cursor against the drawing area
fn render_input(frame: &mut Frame, area: Rect, ui: &mut QueryUI, reserved_width: u16) -> Position {
    ui.update_width(area.width.saturating_sub(reserved_width));
    ui.scroll_to_cursor();
    let widget = ui.make_input();
    let p = ui.cursor_offset(&area);
    if let CursorSetting::Default = ui.config.cursor {
        frame.set_cursor_position(p)
    };

    frame.render_widget(widget, area);

    p
}

fn render_status(
    frame: &mut Frame,
    area: Rect,
    ui: &mut StatusUI,
    results_ui: &ResultsUI,
    full_width: u16,
) {
    if ui.status_config.show {
        let widget = ui.make_status(results_ui, full_width);
        frame.render_widget(widget, area);
    }
}

fn render_display(
    frame: &mut Frame,
    area: Rect,
    ui: &mut DisplayUI,
    results_ui: &ResultsUI,
    reverse: bool,
) {
    if !ui.show {
        return;
    }
    ui.set_reverse(reverse);
    let widths = results_ui.width_limits().to_vec();

    let (widget, full_width) = ui.make_display((
        results_ui.indentation() as u16 + results_ui.config.frame.left(),
        results_ui.config.column_spacing.0,
        widths,
    ));

    frame.render_widget(widget, area);

    if let Some(widget) = full_width {
        frame.render_widget(widget, area);
    }
}

fn render_ui(frame: &mut Frame, area: Rect, ui: &UI) {
    // outer container border, drawn over the whole terminal area
    frame.render_widget(ui.make_ui(), area);
    // picker pane border, drawn over the picker pane (including its border area)
    frame.render_widget(ui.frame().as_block(), ui.picker_area());
}

fn split(rect: &mut Rect, height: u16, cut_top: bool) -> Rect {
    let h = height.min(rect.height);

    if cut_top {
        let offshoot = Rect {
            x: rect.x,
            y: rect.y,
            width: rect.width,
            height: h,
        };

        rect.y += h;
        rect.height -= h;

        offshoot
    } else {
        let offshoot = Rect {
            x: rect.x,
            y: rect.y + rect.height - h,
            width: rect.width,
            height: h,
        };

        rect.height -= h;

        offshoot
    }
}

fn update_layout_and_state<T: SSS, D: 'static, A: ActionExt>(
    area: Rect,
    state: &mut State,
    picker_ui: &mut PickerUI<T, D>,
    footer_ui: &mut DisplayUI,
    mut preview_ui: Option<&mut PreviewUI>,
    ui: &mut UI,
    overlay_ui: Option<&mut OverlayUI<A, T, D>>,
) -> Layout {
    // Calculate layout areas
    let full_width_footer =
        footer_ui.is_single_column() && footer_ui.config.row_connection == RowConnectionStyle::Full;

    // The layout sits inside the outer border; the picker pane is additionally
    // inset by the picker border.
    let mut _area = ui.outer_frame().inner_of(area);

    // The toast spans full width at the outer edge, taking rows from both the
    // preview and picker panes and replacing footer rows before results height.
    let reserved = ui
        .frame()
        .height()
        .saturating_add(picker_ui.query.height())
        .saturating_add(crate::ui::RESULTS_MIN_H);
    let toast_height = ui
        .toast
        .height(_area.width)
        .min(_area.height.saturating_sub(reserved));
    let toast = split(&mut _area, toast_height, picker_ui.reverse());

    let footer_height = footer_ui.height().saturating_sub(toast.height);
    let mut footer = if full_width_footer || preview_ui.as_ref().is_none_or(|p| !p.visible()) {
        split(&mut _area, footer_height, picker_ui.reverse())
    } else {
        Rect::default()
    };

    let [preview, picker, picker_area] = if let Some(preview_ui) = preview_ui.as_mut()
        && preview_ui.visible()
    {
        let [preview, picker] = preview_ui.split(_area);
        let picker_area = ui.frame().inner_of(picker);

        let hide_preview = if preview_ui.current_dimension.is_some() {
            false
        } else if preview_ui.is_vertical() {
            picker_area.width <= crate::ui::RESULTS_MIN_W
        } else {
            picker_area.height <= crate::ui::RESULTS_MIN_H
        };

        let (preview, picker, mut picker_area) = if hide_preview {
            warn!("UI too small, hiding preview");
            preview_ui.show(false);
            // iteration 0 is the first pass: a preview that never fit stays silent
            if state.iteration != 0 {
                state.insert(Event::PreviewDisabled);
            }
            (Rect::default(), _area, ui.frame().inner_of(_area))
        } else {
            (preview, picker, picker_area)
        };
        if !full_width_footer {
            footer = split(&mut picker_area, footer_height, picker_ui.reverse());
        }
        [preview, picker, picker_area]
    } else {
        [Rect::default(), _area, ui.frame().inner_of(_area)]
    };

    let [input, mut status, mut header, mut results] = picker_ui.layout(picker_area);
    let mut footer = footer;

    if picker_ui.status.status_config.show
        && picker_ui.status.status_config.row_connection == RowConnectionStyle::Capped
    {
        let raw_status_w = picker_ui.status.content_width(&picker_ui.results);
        let max_status_w = results.width.saturating_sub(crate::ui::RESULTS_MIN_W);
        let status_w = raw_status_w.min(max_status_w);

        let status_h = input.height.saturating_sub(picker_ui.query.top()).min(1);
        status = Rect {
            x: input.x + input.width.saturating_sub(status_w),
            y: input.y + picker_ui.query.top(),
            width: status_w,
            height: status_h,
        };
    }

    if results.height <= crate::ui::RESULTS_MIN_H {
        let mut needed = crate::ui::RESULTS_MIN_H.saturating_sub(results.height);
        if needed > 0 && footer.height > 0 {
            let take = needed.min(footer.height);
            footer.height -= take;
            if !picker_ui.reverse() {
                footer.y += take;
            }
            results.height += take;
            needed -= take;
        }
        if needed > 0 && header.height > 0 {
            let take = needed.min(header.height);
            header.height -= take;
            if !picker_ui.reverse() {
                results.y -= take;
            } else {
                header.y += take;
            }
            results.height += take;
        }
    }

    let layout = Layout {
        preview,
        input,
        status,
        header,
        results,
        footer,
        toast,
    };

    ui.toast.update(toast);
    ui.update_picker_area(picker);

    // Update state layout
    if state.update_layout(layout) {
        picker_ui.results.update_dimensions(results);
        let inline_status_w = if status.y == input.y + picker_ui.query.top() {
            status.width
        } else {
            0
        };
        picker_ui
            .query
            .update_width(input.width.saturating_sub(inline_status_w));
        footer_ui.update_width(
            if footer_ui.config.row_connection == RowConnectionStyle::Capped {
                area.width
            } else {
                footer.width
            },
        );
        picker_ui.header.update_width(header.width);
        ui.update_dimensions(area);

        if let Some(x) = overlay_ui {
            x.update_dimensions(&area);
        }
        if let Some(preview_ui) = preview_ui.as_mut() {
            preview_ui.update_dimensions(&preview);
        }
    }

    if let Some(preview_ui) = preview_ui.as_mut() {
        state.update_preview_visible(preview_ui);
    }

    layout
}

// -----------------------------------------------------------------------------------

// Collects selected items in match order. Scans `snapshot.get_matched_item(n)`
// for each n and yields (nucleo_idx, &T) for matches present in the selector.
// pub fn get_selected<'a, T: SSS, D>(picker_ui: &'a PickerUI<'_, T, D>) -> Vec<(u32, &'a T)> {
//     let snapshot = picker_ui.worker.nucleo.snapshot();
//     let mc = snapshot.matched_item_count();
//     (0..mc)
//         .filter_map(|n| {
//             let item = snapshot.get_matched_item(n)?;
//             let idx = snapshot.matches().get(n as usize)?.idx;
//             picker_ui
//                 .selector
//                 .contains(&idx)
//                 .then_some((idx, item.data))
//         })
//         .collect()
// }

#[cfg(test)]
mod test {
    use super::*;
    use crate::{
        action::NullActionExt,
        config::{
            DisplayConfig, FrameSetting, PreviewConfig, PreviewLayout, PreviewSetting,
            RenderConfig, ShowCondition, Side, StringOrVec,
        },
        nucleo::Worker,
        preview::{AppendOnly, Override, Preview},
        utils::Percentage,
    };
    use ratatui::{Terminal, backend::TestBackend, text::Text, widgets::Borders};
    use std::sync::atomic::AtomicUsize;
    use std::sync::{Arc, Mutex};

    fn rect(width: u16, height: u16) -> Rect {
        Rect {
            x: 0,
            y: 0,
            width,
            height,
        }
    }

    fn setup(config: RenderConfig) -> (UI, PickerUI<&'static str, ()>, State, DisplayUI) {
        let worker = Worker::<&'static str, ()>::new_single_column();
        let (ui, picker) = UI::new_offline(config, worker);
        (ui, picker, State::new(), DisplayUI::default())
    }

    #[allow(clippy::too_many_arguments)]
    fn layout_of(
        ui: &mut UI,
        picker: &mut PickerUI<&'static str, ()>,
        state: &mut State,
        footer: &mut DisplayUI,
        preview: Option<&mut PreviewUI>,
        area: Rect,
    ) -> Layout {
        update_layout_and_state::<&'static str, (), NullActionExt>(
            area, state, picker, footer, preview, ui, None,
        );
        picker.results.update_dimensions(state.layout.results);
        state.layout
    }

    fn test_preview() -> PreviewUI {
        let override_ = Arc::new(Mutex::new(Override::Text(Text::raw("preview"))));
        let config = PreviewConfig {
            show: ShowCondition::Bool(true),
            layout: vec![PreviewSetting {
                layout: PreviewLayout {
                    side: Side::Right,
                    percentage: Percentage::new(60),
                    min: 15,
                    max: 50,
                },
                ..Default::default()
            }],
            ..Default::default()
        };
        PreviewUI::new(
            Preview::new(
                AppendOnly::new(),
                Default::default(),
                override_,
                Arc::new(AtomicUsize::new(0)),
            ),
            config,
            [80, 24],
        )
    }

    #[test]
    fn split_cut_top() {
        let mut rect = rect(80, 24);
        let offshoot = split(&mut rect, 5, true);
        assert_eq!(
            offshoot,
            Rect {
                x: 0,
                y: 0,
                width: 80,
                height: 5
            }
        );
        assert_eq!(
            rect,
            Rect {
                x: 0,
                y: 5,
                width: 80,
                height: 19
            }
        );
    }

    #[test]
    fn split_bottom() {
        let mut rect = rect(80, 24);
        let offshoot = split(&mut rect, 5, false);
        assert_eq!(
            offshoot,
            Rect {
                x: 0,
                y: 19,
                width: 80,
                height: 5
            }
        );
        assert_eq!(
            rect,
            Rect {
                x: 0,
                y: 0,
                width: 80,
                height: 19
            }
        );
    }

    #[test]
    fn split_height_capped_at_rect_height() {
        let mut rect = rect(80, 24);
        let offshoot = split(&mut rect, 100, false);
        assert_eq!(
            offshoot,
            Rect {
                x: 0,
                y: 0,
                width: 80,
                height: 24
            }
        );
        assert_eq!(rect.height, 0);
    }

    #[test]
    fn split_zero_height() {
        let mut rect = Rect {
            x: 5,
            y: 5,
            width: 80,
            height: 24,
        };
        let offshoot = split(&mut rect, 0, false);
        assert_eq!(
            offshoot,
            Rect {
                x: 5,
                y: 29,
                width: 80,
                height: 0
            }
        );
        assert_eq!(
            rect,
            Rect {
                x: 5,
                y: 5,
                width: 80,
                height: 24
            }
        );
    }

    #[test]
    fn layout_no_preview_default() {
        let (mut ui, mut picker, mut state, mut footer) = setup(RenderConfig::default());
        let area = rect(80, 24);

        let layout = layout_of(&mut ui, &mut picker, &mut state, &mut footer, None, area);

        // without borders the picker pane is the whole area
        assert_eq!(ui.picker_area(), area);
        // default DisplayUI has no content, so the footer is a zero-height bar
        // at the bottom edge
        assert_eq!(
            layout.footer,
            Rect {
                x: 0,
                y: 24,
                width: 80,
                height: 0
            }
        );

        assert_eq!(
            layout.input,
            Rect {
                x: 0,
                y: 0,
                width: 80,
                height: 1
            }
        );
        assert_eq!(
            layout.status,
            Rect {
                x: 0,
                y: 1,
                width: 80,
                height: 0
            }
        );
        assert_eq!(
            layout.header,
            Rect {
                x: 0,
                y: 1,
                width: 80,
                height: 0
            }
        );
        assert_eq!(
            layout.results,
            Rect {
                x: 0,
                y: 1,
                width: 80,
                height: 23
            }
        );
        assert_eq!(ui.area(), area);
    }

    #[test]
    fn layout_insets_by_outer_and_picker_borders() {
        let mut config = RenderConfig::default();
        config.ui.frame = FrameSetting {
            sides: Some(Borders::ALL),
            ..Default::default()
        };
        config.ui.outer_frame = FrameSetting {
            sides: Some(Borders::ALL),
            ..Default::default()
        };
        let (mut ui, mut picker, mut state, mut footer) = setup(config);
        let area = rect(80, 24);

        let layout = layout_of(&mut ui, &mut picker, &mut state, &mut footer, None, area);

        // the picker pane sits inside the outer border
        assert_eq!(
            ui.picker_area(),
            Rect {
                x: 1,
                y: 1,
                width: 78,
                height: 22
            }
        );
        // content sits inside the picker border
        assert_eq!(
            layout.input,
            Rect {
                x: 2,
                y: 2,
                width: 76,
                height: 1
            }
        );
        assert_eq!(
            layout.status,
            Rect {
                x: 2,
                y: 3,
                width: 76,
                height: 0
            }
        );
        assert_eq!(
            layout.results,
            Rect {
                x: 2,
                y: 3,
                width: 76,
                height: 19
            }
        );
        // the ui area is inset by the outer border only (not the picker border)
        assert_eq!(
            ui.area(),
            Rect {
                x: 1,
                y: 1,
                width: 78,
                height: 22
            }
        );
    }

    #[test]
    fn layout_with_preview() {
        let (mut ui, mut picker, mut state, mut footer) = setup(RenderConfig::default());
        let mut preview = test_preview();
        let area = rect(80, 24);

        let layout = layout_of(
            &mut ui,
            &mut picker,
            &mut state,
            &mut footer,
            Some(&mut preview),
            area,
        );

        assert!(preview.visible());
        // side Right, 60% of 80 = 48, clamped to [15, 50] (+2 border padding)
        assert_eq!(
            layout.preview,
            Rect {
                x: 32,
                y: 0,
                width: 48,
                height: 24
            }
        );
        assert_eq!(
            ui.picker_area(),
            Rect {
                x: 0,
                y: 0,
                width: 32,
                height: 24
            }
        );
        assert_eq!(
            layout.results,
            Rect {
                x: 0,
                y: 1,
                width: 32,
                height: 23
            }
        );
    }

    #[test]
    fn layout_hides_preview_when_too_small() {
        let (mut ui, mut picker, mut state, mut footer) = setup(RenderConfig::default());
        let mut preview = test_preview();
        let area = rect(10, 24);

        let layout = layout_of(
            &mut ui,
            &mut picker,
            &mut state,
            &mut footer,
            Some(&mut preview),
            area,
        );

        // the preview pane would be wider than the results area, so it is hidden
        assert!(!preview.visible());
        assert_eq!(layout.preview, Rect::default());
        assert_eq!(ui.picker_area(), area);

        // the first pass stays silent
        assert!(!state.contains(Event::PreviewDisabled));

        // afterwards the hide is reported so the cli can explain it
        state.iteration = 1;
        preview.show(true);
        layout_of(
            &mut ui,
            &mut picker,
            &mut state,
            &mut footer,
            Some(&mut preview),
            area,
        );
        assert!(!preview.visible());
        assert!(state.contains(Event::PreviewDisabled));
    }

    #[test]
    fn layout_full_width_footer_spans_outer_area() {
        let mut config = RenderConfig::default();
        config.ui.frame = FrameSetting {
            sides: Some(Borders::ALL),
            ..Default::default()
        };
        let (mut ui, mut picker, mut state, _footer) = setup(config);
        let mut footer = DisplayUI::new(DisplayConfig {
            content: Some(StringOrVec::String("footer".into())),
            ..Default::default()
        });
        let area = rect(80, 24);

        let layout = layout_of(&mut ui, &mut picker, &mut state, &mut footer, None, area);

        // the full-width footer is split off the outer area, below the picker pane
        assert_eq!(
            layout.footer,
            Rect {
                x: 0,
                y: 23,
                width: 80,
                height: 1
            }
        );
        assert_eq!(
            ui.picker_area(),
            Rect {
                x: 0,
                y: 0,
                width: 80,
                height: 23
            }
        );
        assert_eq!(
            layout.input,
            Rect {
                x: 1,
                y: 1,
                width: 78,
                height: 1
            }
        );
    }

    #[test]
    fn render_ui_draws_outer_and_picker_borders() {
        let mut config = RenderConfig::default();
        config.ui.frame = FrameSetting {
            sides: Some(Borders::ALL),
            ..Default::default()
        };
        config.ui.outer_frame = FrameSetting {
            sides: Some(Borders::ALL),
            ..Default::default()
        };
        let (mut ui, _picker, _state, _footer) = setup(config);

        let area = rect(80, 24);
        ui.update_picker_area(Rect {
            x: 1,
            y: 1,
            width: 78,
            height: 22,
        });
        let mut terminal = Terminal::new(TestBackend::new(80, 24)).unwrap();
        terminal.draw(|frame| render_ui(frame, area, &ui)).unwrap();

        let buffer = terminal.backend().buffer();
        // outer border corners at the terminal edges
        assert_eq!(buffer[(0, 0)].symbol(), "┌");
        assert_eq!(buffer[(79, 0)].symbol(), "┐");
        assert_eq!(buffer[(0, 23)].symbol(), "└");
        assert_eq!(buffer[(79, 23)].symbol(), "┘");
        assert_eq!(buffer[(40, 0)].symbol(), "─");
        assert_eq!(buffer[(0, 12)].symbol(), "│");
        // the picker border is drawn around a pane that does not cover the
        // whole area, separating it from the preview side
        ui.update_picker_area(Rect {
            x: 0,
            y: 0,
            width: 32,
            height: 24,
        });
        let mut terminal = Terminal::new(TestBackend::new(80, 24)).unwrap();
        terminal.draw(|frame| render_ui(frame, area, &ui)).unwrap();

        let buffer = terminal.backend().buffer();
        // outer border corners at the terminal edges
        assert_eq!(buffer[(0, 0)].symbol(), "┌");
        assert_eq!(buffer[(79, 0)].symbol(), "┐");
        assert_eq!(buffer[(0, 23)].symbol(), "└");
        assert_eq!(buffer[(79, 23)].symbol(), "┘");
        assert_eq!(buffer[(40, 0)].symbol(), "─");
        assert_eq!(buffer[(0, 12)].symbol(), "│");
        // picker border corners at the picker pane edges
        assert_eq!(buffer[(0, 0)].symbol(), "┌");
        assert_eq!(buffer[(31, 0)].symbol(), "┐");
        assert_eq!(buffer[(0, 23)].symbol(), "└");
        assert_eq!(buffer[(31, 23)].symbol(), "┘");
        // the picker border's right edge separates the panes
        assert_eq!(buffer[(31, 12)].symbol(), "│");
    }

    #[test]
    fn render_ui_without_borders_draws_nothing() {
        let (mut ui, _picker, _state, _footer) = setup(RenderConfig::default());

        let area = rect(80, 24);
        ui.update_picker_area(area);
        let mut terminal = Terminal::new(TestBackend::new(80, 24)).unwrap();
        terminal.draw(|frame| render_ui(frame, area, &ui)).unwrap();

        let buffer = terminal.backend().buffer();
        assert_eq!(buffer[(0, 0)].symbol(), " ");
        assert_eq!(buffer[(79, 23)].symbol(), " ");
    }

    #[test]
    fn layout_capped_status_inline_with_query() {
        let mut config = RenderConfig::default();
        config.status.show = true;
        config.status.match_indent = false;
        config.status.row_connection = RowConnectionStyle::Capped;
        config.status.template = r"\m/\t\s".to_string();

        let (mut ui, mut picker, mut state, mut footer) = setup(config);
        picker.results.status.matched_count = 10;
        picker.results.status.item_count = 20;

        let area = rect(80, 24);
        let layout = layout_of(&mut ui, &mut picker, &mut state, &mut footer, None, area);

        // "10/20" has width 5; \s expands to 0; total width = 5.
        // It sits inline with the query bar on line y=0.
        // input Rect keeps full width 80 so its border is intact.
        // status gets x = 75, width = 5, y = 0, height = 1.
        // query text width is capped by status width (80 - 5 - 2 prompt = 73).
        assert_eq!(
            layout.input,
            Rect {
                x: 0,
                y: 0,
                width: 80,
                height: 1,
            }
        );
        assert_eq!(
            layout.status,
            Rect {
                x: 75,
                y: 0,
                width: 5,
                height: 1,
            }
        );
        assert_eq!(picker.query.width(), 73);
        // results is not pushed down by a separate status line
        assert_eq!(
            layout.results,
            Rect {
                x: 0,
                y: 1,
                width: 80,
                height: 23,
            }
        );
    }

    #[test]
    fn layout_capped_status_with_preview_on_right() {
        let mut config = RenderConfig::default();
        config.status.show = true;
        config.status.match_indent = false;
        config.status.row_connection = RowConnectionStyle::Capped;
        config.status.template = r"\m/\t".to_string();

        let (mut ui, mut picker, mut state, mut footer) = setup(config);
        let mut preview = test_preview();
        picker.results.status.matched_count = 5;
        picker.results.status.item_count = 10;

        let area = rect(80, 24);
        let layout = layout_of(
            &mut ui,
            &mut picker,
            &mut state,
            &mut footer,
            Some(&mut preview),
            area,
        );

        // preview is on the right with width 48, x=32
        // picker pane is x=0, width=32
        // status "5/10" is width 4.
        // max width = results.width - RESULTS_MIN_W = 32 - 5 = 27.
        // status is at x = 32 - 4 = 28, left of preview.
        assert_eq!(
            layout.preview,
            Rect {
                x: 32,
                y: 0,
                width: 48,
                height: 24,
            }
        );
        assert_eq!(
            layout.input,
            Rect {
                x: 0,
                y: 0,
                width: 32,
                height: 1,
            }
        );
        assert_eq!(
            layout.status,
            Rect {
                x: 28,
                y: 0,
                width: 4,
                height: 1,
            }
        );
        assert_eq!(picker.query.width(), 26);
    }

    #[test]
    fn layout_capped_status_accounts_for_input_top_border() {
        let mut config = RenderConfig::default();
        config.status.show = true;
        config.status.match_indent = false;
        config.status.row_connection = RowConnectionStyle::Capped;
        config.status.template = r"\m/\t\s".to_string();
        config.query.frame = FrameSetting {
            sides: Some(Borders::TOP),
            ..Default::default()
        };

        let (mut ui, mut picker, mut state, mut footer) = setup(config);
        picker.results.status.matched_count = 10;
        picker.results.status.item_count = 20;

        let area = rect(80, 24);
        let layout = layout_of(&mut ui, &mut picker, &mut state, &mut footer, None, area);

        assert_eq!(picker.query.top(), 1);
        assert_eq!(
            layout.input,
            Rect {
                x: 0,
                y: 0,
                width: 80,
                height: 2,
            }
        );
        assert_eq!(
            layout.status,
            Rect {
                x: 75,
                y: 1,
                width: 5,
                height: 1,
            }
        );
        assert_eq!(picker.query.width(), 73);

        // Also verify reversed layout
        let mut config_rev = RenderConfig::default();
        config_rev.status.show = true;
        config_rev.status.match_indent = false;
        config_rev.status.row_connection = RowConnectionStyle::Capped;
        config_rev.status.template = r"\m/\t\s".to_string();
        config_rev.query.frame = FrameSetting {
            sides: Some(Borders::TOP),
            ..Default::default()
        };
        config_rev.results.reverse = Some(true);

        let (mut ui, mut picker, mut state, mut footer) = setup(config_rev);
        picker.results.status.matched_count = 10;
        picker.results.status.item_count = 20;

        let layout_rev = layout_of(&mut ui, &mut picker, &mut state, &mut footer, None, area);
        assert_eq!(layout_rev.input.y, 22);
        assert_eq!(layout_rev.input.height, 2);
        assert_eq!(
            layout_rev.status,
            Rect {
                x: 75,
                y: 23,
                width: 5,
                height: 1,
            }
        );
        assert_eq!(picker.query.width(), 73);
    }

    #[cfg(feature = "image")]
    #[test]
    fn overwritten_image_cells_force_terminal_writes_over_empty_prev_buffer() {
        use ratatui::buffer::CellDiffOption;
        use ratatui::prelude::CrosstermBackend;
        use ratatui::widgets::Clear;
        use ratatui::{TerminalOptions, Viewport};
        use std::num::NonZeroU16;
        use std::sync::{Arc, Mutex};

        struct SharedBuf(Arc<Mutex<Vec<u8>>>);
        impl Write for SharedBuf {
            fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
                self.0.lock().unwrap().extend_from_slice(buf);
                Ok(buf.len())
            }
            fn flush(&mut self) -> std::io::Result<()> {
                Ok(())
            }
        }

        let image_area = Rect::new(5, 0, 5, 4);
        let overlay_area = Rect::new(3, 2, 4, 2); // overlaps (5..7, 2..4)
        let mut image_cells = Vec::new();
        let mut covered = false;
        let captured = Arc::new(Mutex::new(Vec::<u8>::new()));
        let mut terminal = Terminal::with_options(
            CrosstermBackend::new(SharedBuf(Arc::clone(&captured))),
            TerminalOptions {
                viewport: Viewport::Fixed(Rect::new(0, 0, 10, 5)),
            },
        )
        .unwrap();

        terminal
            .draw(|frame| {
                let buf = frame.buffer_mut();
                buf[(5, 0)]
                    .set_symbol("<SIXEL>")
                    .set_diff_option(CellDiffOption::ForcedWidth(NonZeroU16::new(1).unwrap()));
                for y in image_area.top()..image_area.bottom() {
                    for x in image_area.left()..image_area.right() {
                        if (x, y) != (5, 0) {
                            buf[(x, y)].set_diff_option(CellDiffOption::Skip);
                        }
                    }
                }
                collect_image_cells(buf, image_area, &mut image_cells);
                frame.render_widget(Clear, overlay_area);
                covered = force_overwritten_image_cells(frame.buffer_mut(), &image_cells);
            })
            .unwrap();

        assert!(covered);
        let emitted = String::from_utf8_lossy(&captured.lock().unwrap()).into_owned();
        assert!(
            emitted.contains("<SIXEL>"),
            "missing sixel write: {emitted:?}"
        );
        assert!(
            emitted.contains("\x1b[3;6H ") && emitted.contains("\x1b[4;6H "),
            "expected explicit space writes over covered sixel cells, got: {emitted:?}"
        );
    }

    #[test]
    fn overlay_allow_mouse_controls_mouse_scroll() {
        use crate::config::{OverlayConfig, OverlayLayoutSettings};
        use crate::nucleo::injector::Injector;
        use crate::ui::{Overlay, OverlayEffect};
        use tokio::sync::mpsc;

        struct StubOverlay {
            allow: Option<bool>,
            actions: Arc<Mutex<Vec<Action<NullActionExt>>>>,
        }

        impl Overlay<NullActionExt, &'static str, ()> for StubOverlay {
            fn allow_mouse(&self) -> Option<bool> {
                self.allow
            }

            fn handle_input(
                &mut self,
                _c: char,
                _state: &mut MMState<'_, &'static str, ()>,
            ) -> OverlayEffect {
                OverlayEffect::None
            }

            fn handle_action(
                &mut self,
                action: &Action<NullActionExt>,
                _state: &mut MMState<'_, &'static str, ()>,
            ) -> OverlayEffect {
                self.actions.lock().unwrap().push(action.clone());
                OverlayEffect::None
            }

            fn draw(&mut self, _frame: &mut Frame) {}

            fn area(&mut self, _ui_area: &Rect, _layout: &OverlayLayoutSettings) {}
        }

        fn run_case(allow: Option<bool>) -> (Vec<Action<NullActionExt>>, u32) {
            let (controller_tx, _controller_rx) = mpsc::unbounded_channel();
            let area = rect(80, 24);
            let pos = Position::new(10, 10);

            let mut worker = Worker::<&'static str, ()>::new_single_column();
            worker.injector().push("a").unwrap();
            worker.injector().push("b").unwrap();
            worker.nucleo.tick(10);

            let (mut ui, mut picker) = UI::new_offline(RenderConfig::default(), worker);
            let mut state = State::new();
            let mut footer = DisplayUI::default();
            let mut preview = None;
            let layout = layout_of(&mut ui, &mut picker, &mut state, &mut footer, None, area);
            picker.results.update_table(
                &mut picker.worker,
                &picker.selector,
                &mut crate::matcher::matcher(),
            );
            picker.results.cursor_jump(0);

            let actions = Arc::new(Mutex::new(Vec::new()));
            let mut overlay_ui = OverlayUI::new(
                vec![Box::new(StubOverlay {
                    allow,
                    actions: Arc::clone(&actions),
                })
                    as Box<dyn Overlay<NullActionExt, &'static str, ()>>]
                .into_boxed_slice(),
                OverlayConfig::default(),
            );

            let mut dispatcher = state.dispatcher(
                &mut ui,
                &mut picker,
                &mut footer,
                &mut preview,
                &controller_tx,
            );
            overlay_ui.enable(0, &area, &mut dispatcher);

            for kind in [
                MouseEventKind::ScrollDown,
                MouseEventKind::ScrollUp,
                MouseEventKind::ScrollDown,
                MouseEventKind::ScrollLeft,
            ] {
                handle_mouse_scroll(kind, pos, layout, &mut dispatcher, Some(&mut overlay_ui));
            }

            let recorded = actions.lock().unwrap().clone();
            (recorded, picker.results.index())
        }

        assert_eq!(
            run_case(None),
            (vec![Action::Down(1), Action::Up(1), Action::Down(1)], 0)
        );
        assert_eq!(run_case(Some(false)), (vec![], 0));
        assert_eq!(run_case(Some(true)), (vec![], 1));
    }
}

// #[cfg(test)]
// async fn send_every_second(tx: mpsc::UnboundedSender<RenderCommand>) {
//     let mut interval = tokio::time::interval(std::time::Duration::from_secs(1));

//     loop {
//         interval.tick().await;
//         if tx.send(RenderCommand::quit()).is_err() {
//             break;
//         }
//     }
// }
