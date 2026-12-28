use cba::_info;
use cba::bait::ResultExt;
use crossterm::event::{MouseButton, MouseEvent, MouseEventKind};
use log::debug;
use ratatui::layout::{Position, Rect};

use crate::SSS;
use crate::action::{Action, ActionExt};
use crate::config::Side;
use crate::event::{BindSender, EventSender};
use crate::message::{BindDirective, Event};
use crate::ui::{DisplayUI, OverlayUI, PickerUI, PreviewUI, QueryUI, ResultsUI, ToastUI, UI};

use super::{Layout, MMState, State};

/// Handles a mouse event. `Some` carries the cursor-wrap result of a scroll;
/// `None` leaves the caller's cursor-wrap flag untouched.
pub(crate) fn handle_mouse<A: ActionExt, T: SSS, D: 'static>(
    mouse: MouseEvent,
    state: &mut State,
    ui: &mut UI,
    picker_ui: &mut PickerUI<T, D>,
    footer_ui: &mut DisplayUI,
    preview_ui: &mut Option<PreviewUI>,
    controller_tx: &EventSender,
    bind_tx: &BindSender<A>,
    overlay_ui: Option<&mut OverlayUI<A, T, D>>,
) -> Option<bool> {
    if matches!(mouse.kind, MouseEventKind::Up(MouseButton::Left)) {
        state.dragging = None;
    }

    if let Some(overlay_ui) = overlay_ui
        && overlay_ui.index().is_some()
    {
        let mut dispatcher = state.dispatcher(ui, picker_ui, footer_ui, preview_ui, controller_tx);
        if overlay_ui.handle_mouse(mouse, &mut dispatcher) {
            return None;
        }
    }

    let pos = Position::from((mouse.column, mouse.row));
    let layout = state.layout;

    match mouse.kind {
        MouseEventKind::Down(button) => {
            emit_click(
                pos, button, layout, state, picker_ui, footer_ui, &ui, preview_ui, bind_tx,
            );
        }
        MouseEventKind::ScrollDown
        | MouseEventKind::ScrollUp
        | MouseEventKind::ScrollLeft
        | MouseEventKind::ScrollRight => {
            let mut dispatcher =
                state.dispatcher(ui, picker_ui, footer_ui, preview_ui, controller_tx);
            return Some(handle_mouse_scroll(
                mouse.kind,
                pos,
                layout,
                &mut dispatcher,
            ));
        }
        MouseEventKind::Drag(MouseButton::Left) => {
            if let Some(Err(start_pos)) = &mut state.dragging
                && let Some(p) = preview_ui.as_mut()
            {
                let side = p.setting().map(|s| &s.layout.side).unwrap_or(&Side::Right);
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
            } else if let Some(Ok((start_pos, stored_column))) = &mut state.dragging {
                if pos.x > start_pos.x {
                    picker_ui
                        .results
                        .resize_col((pos.x - start_pos.x) as i16, *stored_column);
                } else if pos.x < start_pos.x {
                    picker_ui
                        .results
                        .resize_col(-((start_pos.x - pos.x) as i16), *stored_column);
                }
                *start_pos = pos;
            }
        }
        _ => {}
    }

    None
}

fn handle_mouse_scroll<T: SSS, D: 'static>(
    kind: MouseEventKind,
    pos: Position,
    layout: Layout,
    state: &mut MMState<'_, T, D>,
) -> bool {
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
                if state.ui.config.mouse_clears_toasts {
                    state.insert(Event::ClearToast);
                }
                let next = matches!(kind, MouseEventKind::ScrollDown) ^ state.ui.reverse();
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
            } else if state.ui.config.mouse_horizontal_scroll
                && (!left
                    || state.picker_ui.results.hscroll > 0
                    || !state.picker_ui.query.is_empty())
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

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ClickTarget {
    Results { row: u16 },
    Query { offset: Option<u16> },
    Status { action: Option<String> },
    Header { action: Option<String> },
    Footer { action: Option<String> },
    Toast { pos: Option<Position> },
    Preview,
}

/// A mouse click on a pane, including the action it carries.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Click {
    pub button: MouseButton,
    pub target: ClickTarget,
}

impl Click {
    fn new(button: MouseButton, target: ClickTarget) -> Self {
        Self { button, target }
    }

    /// Resolves a mouse position against the current layout into a click.
    /// Drag starts are applied to state and produce no click.
    fn resolve<T: SSS, D>(
        pos: Position,
        button: MouseButton,
        layout: Layout,
        state: &mut State,
        picker_ui: &mut PickerUI<T, D>,
        footer_ui: &DisplayUI,
        toast_ui: &ToastUI,
        preview_ui: &Option<PreviewUI>,
    ) -> Option<Self> {
        let left = button == MouseButton::Left;
        let preview_side = preview_ui
            .as_ref()
            .filter(|p| p.visible())
            .and_then(|p| p.setting().map(|s| s.layout.side));
        let results_inner = picker_ui
            .results
            .frame(preview_side)
            .inner_of(layout.results);

        if left
            && let Some(p) = preview_ui.as_ref()
            && p.visible()
            && p.drag_width() > 0
            && let Some(side) = p.setting().map(|s| s.layout.side)
            && preview_drag_area(side, layout.preview, p.drag_width()).contains(pos)
        {
            state.dragging = Some(Err(pos));
            _info!(state.dragging);
            return None;
        }

        if results_inner.contains(pos) {
            let relative_x = pos.x.saturating_sub(results_inner.x);
            if left && let Some(idx) = picker_ui.results.get_gutter_col_idx(relative_x) {
                _info!(state.dragging);
                state.dragging = Some(Ok((pos, idx)));
                return None;
            }
            return Some(Self::new(
                button,
                ClickTarget::Results {
                    row: pos.y - results_inner.top(),
                },
            ));
        }

        if layout.input.contains(pos) {
            let text_start_x = layout.input.x + picker_ui.query.left();
            let offset = (pos.x >= text_start_x).then_some(pos.x.saturating_sub(text_start_x));
            return Some(Self::new(button, ClickTarget::Query { offset }));
        }

        if layout.status.contains(pos) {
            let x = pos.x.saturating_sub(layout.status.x);
            debug!("Status clicked at x: {x}");
            return Some(Self::new(
                button,
                ClickTarget::Status {
                    action: find_interaction(picker_ui.status.interactions(), x),
                },
            ));
        }

        if layout.header.contains(pos) {
            let rel_x = pos.x.saturating_sub(layout.header.x);
            let rel_y = pos.y.saturating_sub(layout.header.y);
            debug!("Header clicked at x: {rel_x}, y: {rel_y}");
            return Some(Self::new(
                button,
                ClickTarget::Header {
                    action: picker_ui.header.get_interaction(rel_x, rel_y),
                },
            ));
        }

        if layout.toast.contains(pos) {
            let inner = toast_ui.inner_of(layout.toast);
            let rel = inner.contains(pos).then(|| Position {
                x: pos.x - inner.x,
                y: pos.y - inner.y,
            });
            return Some(Self::new(button, ClickTarget::Toast { pos: rel }));
        }

        if layout.footer.contains(pos) {
            let rel_x = pos.x.saturating_sub(layout.footer.x);
            let rel_y = pos.y.saturating_sub(layout.footer.y);
            debug!("Footer clicked at x: {rel_x}, y: {rel_y}");
            return Some(Self::new(
                button,
                ClickTarget::Footer {
                    action: footer_ui.get_interaction(rel_x, rel_y),
                },
            ));
        }

        if preview_ui.as_ref().is_some_and(|p| p.visible()) && layout.preview.contains(pos) {
            return Some(Self::new(button, ClickTarget::Preview));
        }

        None
    }

    fn process<A: ActionExt>(
        &self,
        query: &mut QueryUI,
        results: &mut ResultsUI,
        bind_tx: &BindSender<A>,
    ) {
        if self.button != MouseButton::Left {
            return;
        }

        match &self.target {
            ClickTarget::Results { row } => {
                if let Some(idx) = results.get_index_of_row(*row) {
                    results.cursor_jump(idx);
                }
            }
            ClickTarget::Query { offset } => {
                if let Some(offset) = *offset {
                    query.set_at_visual_offset(offset);
                } else {
                    query.set(None, 0);
                }
            }
            ClickTarget::Status {
                action: Some(action),
            }
            | ClickTarget::Header {
                action: Some(action),
            }
            | ClickTarget::Footer {
                action: Some(action),
            } => {
                bind_tx
                    .send(BindDirective::Action(Action::Semantic(action.clone())))
                    ._elog();
                log::debug!("Click triggered: @{action}");
            }
            ClickTarget::Status { action: None }
            | ClickTarget::Header { action: None }
            | ClickTarget::Footer { action: None }
            | ClickTarget::Toast { .. }
            | ClickTarget::Preview => {}
        }
    }
}

fn preview_drag_area(side: Side, area: Rect, width: u16) -> Rect {
    match side {
        Side::Right => Rect {
            x: area.x,
            y: area.y,
            width,
            height: area.height,
        },
        Side::Left => Rect {
            x: area.x + area.width.saturating_sub(width),
            y: area.y,
            width,
            height: area.height,
        },
        Side::Bottom => Rect {
            x: area.x,
            y: area.y,
            width: area.width,
            height: width,
        },
        Side::Top => Rect {
            x: area.x,
            y: area.y + area.height.saturating_sub(width),
            width: area.width,
            height: width,
        },
    }
}

/// Resolves a click before handlers run, inserts [`Event::Clicked`], and
/// exposes the click on state for handlers to inspect.
#[allow(clippy::too_many_arguments)]
fn emit_click<A: ActionExt, T: SSS, D>(
    pos: Position,
    button: MouseButton,
    layout: Layout,
    state: &mut State,
    picker_ui: &mut PickerUI<T, D>,
    footer_ui: &DisplayUI,
    ui: &UI,
    preview_ui: &Option<PreviewUI>,
    bind_tx: &BindSender<A>,
) {
    let Some(click) = Click::resolve(
        pos, button, layout, state, picker_ui, footer_ui, &ui.toast, preview_ui,
    ) else {
        return;
    };

    state.insert(Event::Clicked);
    if ui.config.mouse_clears_toasts
        && click.button == MouseButton::Left
        && matches!(click.target, ClickTarget::Results { .. })
    {
        state.insert(Event::ClearToast);
    }
    click.process(&mut picker_ui.query, &mut picker_ui.results, bind_tx);
    state.set_click(click);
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

#[cfg(test)]
mod test {
    use super::*;
    use crate::action::NullActionExt;
    use crate::config::{OverlayConfig, OverlayLayoutSettings, RenderConfig};
    use crate::message::BindDirective;
    use crate::nucleo::Worker;
    use crate::nucleo::injector::Injector;
    use crate::ui::{Overlay, OverlayEffect};
    use std::sync::{Arc, Mutex};
    use tokio::sync::mpsc;

    use super::super::test::{layout_of, rect, setup};

    #[test]
    fn overlay_handle_mouse_controls_mouse_events() {
        use crossterm::event::KeyModifiers;

        enum Mode {
            Default,
            Fixed(OverlayEffect),
        }

        struct DefaultOverlay {
            actions: Arc<Mutex<Vec<Action<NullActionExt>>>>,
        }

        impl Overlay<NullActionExt, &'static str, ()> for DefaultOverlay {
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

            fn draw(&mut self, _frame: &mut ratatui::Frame) {}

            fn area(&mut self, _ui_area: &Rect, _layout: &OverlayLayoutSettings) {}
        }

        struct FixedOverlay(OverlayEffect);

        impl Overlay<NullActionExt, &'static str, ()> for FixedOverlay {
            fn handle_input(
                &mut self,
                _c: char,
                _state: &mut MMState<'_, &'static str, ()>,
            ) -> OverlayEffect {
                OverlayEffect::None
            }

            fn handle_mouse(
                &mut self,
                _mouse: MouseEvent,
                _state: &mut MMState<'_, &'static str, ()>,
            ) -> OverlayEffect {
                match self.0 {
                    OverlayEffect::None => OverlayEffect::None,
                    OverlayEffect::Disable => OverlayEffect::Disable,
                    OverlayEffect::Passthrough => OverlayEffect::Passthrough,
                }
            }

            fn draw(&mut self, _frame: &mut ratatui::Frame) {}

            fn area(&mut self, _ui_area: &Rect, _layout: &OverlayLayoutSettings) {}
        }

        fn mouse_event(kind: MouseEventKind, pos: Position) -> MouseEvent {
            MouseEvent {
                kind,
                column: pos.x,
                row: pos.y,
                modifiers: KeyModifiers::NONE,
            }
        }

        fn run_case(mode: Mode) -> (Vec<Action<NullActionExt>>, u32, bool, bool) {
            let (controller_tx, _controller_rx) = mpsc::unbounded_channel();
            let (bind_tx, _bind_rx) = mpsc::unbounded_channel::<BindDirective<NullActionExt>>();
            let area = rect(80, 24);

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

            let results_inner = picker.results.config.frame.inner_of(layout.results);
            let pos = Position::new(
                results_inner.x + results_inner.width / 2,
                results_inner.y + results_inner.height / 2,
            );

            let actions = Arc::new(Mutex::new(Vec::new()));
            let overlay: Box<dyn Overlay<NullActionExt, &'static str, ()>> = match mode {
                Mode::Default => Box::new(DefaultOverlay {
                    actions: Arc::clone(&actions),
                }),
                Mode::Fixed(effect) => Box::new(FixedOverlay(effect)),
            };
            let mut overlay_ui =
                OverlayUI::new(vec![overlay].into_boxed_slice(), OverlayConfig::default());

            {
                let mut dispatcher = state.dispatcher(
                    &mut ui,
                    &mut picker,
                    &mut footer,
                    &mut preview,
                    &controller_tx,
                );
                overlay_ui.enable(0, &area, &mut dispatcher);
            }

            state.reset();
            for kind in [
                MouseEventKind::ScrollDown,
                MouseEventKind::ScrollUp,
                MouseEventKind::ScrollDown,
                MouseEventKind::ScrollLeft,
                MouseEventKind::Down(MouseButton::Left),
            ] {
                handle_mouse(
                    mouse_event(kind, pos),
                    &mut state,
                    &mut ui,
                    &mut picker,
                    &mut footer,
                    &mut preview,
                    &controller_tx,
                    &bind_tx,
                    Some(&mut overlay_ui),
                );
                if overlay_ui.index().is_none() {
                    break;
                }
            }

            // Left-button release clears any active drag even while an overlay swallows it.
            state.dragging = Some(Err(pos));
            handle_mouse(
                mouse_event(MouseEventKind::Up(MouseButton::Left), pos),
                &mut state,
                &mut ui,
                &mut picker,
                &mut footer,
                &mut preview,
                &controller_tx,
                &bind_tx,
                Some(&mut overlay_ui),
            );
            assert!(state.dragging.is_none());

            let recorded = actions.lock().unwrap().clone();
            (
                recorded,
                picker.results.index(),
                state.click().is_some(),
                overlay_ui.index().is_some(),
            )
        }

        assert_eq!(
            run_case(Mode::Default),
            (
                vec![Action::Down(1), Action::Up(1), Action::Down(1)],
                0,
                false,
                true,
            )
        );
        assert_eq!(
            run_case(Mode::Fixed(OverlayEffect::None)),
            (vec![], 0, false, true)
        );
        assert_eq!(
            run_case(Mode::Fixed(OverlayEffect::Passthrough)),
            (vec![], 1, true, true)
        );
        assert_eq!(
            run_case(Mode::Fixed(OverlayEffect::Disable)),
            (vec![], 0, false, false)
        );
    }

    #[test]
    fn click_is_resolved_and_available_before_handlers_run() {
        let (mut ui, mut picker, mut state, mut footer) = setup(RenderConfig::default());
        let layout = layout_of(
            &mut ui,
            &mut picker,
            &mut state,
            &mut footer,
            None,
            rect(80, 24),
        );
        let (bind_tx, _bind_rx) = mpsc::unbounded_channel::<BindDirective<NullActionExt>>();
        state.reset();

        assert!(state.click().is_none());

        let results = picker.results.config.frame.inner_of(layout.results);
        let pos = Position {
            x: results.x + results.width / 2,
            y: results.y + results.height / 2,
        };
        emit_click(
            pos,
            MouseButton::Left,
            layout,
            &mut state,
            &mut picker,
            &footer,
            &ui,
            &None,
            &bind_tx,
        );
        assert_eq!(state.events, Event::Clicked | Event::ClearToast);
        assert_eq!(
            state.click(),
            Some(&Click {
                button: MouseButton::Left,
                target: ClickTarget::Results {
                    row: pos.y - results.top(),
                },
            })
        );
        state.reset();
        assert!(state.click().is_none());

        picker.query.set(Some("abc".to_string()), 0);
        let pos = Position {
            x: layout.input.x + picker.query.left() + 3,
            y: layout.input.y + layout.input.height / 2,
        };
        emit_click(
            pos,
            MouseButton::Left,
            layout,
            &mut state,
            &mut picker,
            &footer,
            &ui,
            &None,
            &bind_tx,
        );
        assert_eq!(picker.query.cursor(), 3);

        state.reset();
        picker.query.set(Some("abc".to_string()), 0);
        emit_click(
            pos,
            MouseButton::Right,
            layout,
            &mut state,
            &mut picker,
            &footer,
            &ui,
            &None,
            &bind_tx,
        );
        assert_eq!(state.events, Event::Clicked);
        assert_eq!(
            state.click(),
            Some(&Click {
                button: MouseButton::Right,
                target: ClickTarget::Query { offset: Some(3) },
            })
        );
        assert_eq!(picker.query.cursor(), 0);
    }

    #[test]
    fn toast_click_reports_inner_relative_coordinates_and_precedes_footer() {
        let mut cfg = RenderConfig::default();
        cfg.ui.reverse = Some(true);
        let (mut ui, mut picker, mut state, mut footer) = setup(cfg);
        let mut layout = layout_of(
            &mut ui,
            &mut picker,
            &mut state,
            &mut footer,
            None,
            rect(80, 24),
        );
        layout.results = Rect::default();
        layout.input = Rect::default();
        layout.toast = Rect::new(0, 21, 80, 3);
        // Overlapping footer rect verifies toast takes precedence.
        layout.footer = layout.toast;
        let inner = ui.toast.inner_of(layout.toast);
        let (bind_tx, _bind_rx) = mpsc::unbounded_channel::<BindDirective<NullActionExt>>();
        state.reset();

        emit_click(
            Position {
                x: inner.x + 75,
                y: inner.y,
            },
            MouseButton::Left,
            layout,
            &mut state,
            &mut picker,
            &footer,
            &ui,
            &None,
            &bind_tx,
        );
        assert_eq!(
            state.click(),
            Some(&Click {
                button: MouseButton::Left,
                target: ClickTarget::Toast {
                    pos: Some(Position { x: 75, y: 0 }),
                },
            })
        );

        let border_y = layout.toast.y + layout.toast.height - 1;
        state.reset();
        emit_click(
            Position {
                x: inner.x + 5,
                y: border_y,
            },
            MouseButton::Left,
            layout,
            &mut state,
            &mut picker,
            &footer,
            &ui,
            &None,
            &bind_tx,
        );
        assert_eq!(
            state.click(),
            Some(&Click {
                button: MouseButton::Left,
                target: ClickTarget::Toast { pos: None },
            })
        );
    }
}
