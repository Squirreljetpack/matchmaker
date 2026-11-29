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
use crate::ui::{DisplayUI, OverlayUI, PickerUI, PreviewUI, QueryUI, ResultsUI, UI};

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
    let pos = Position::from((mouse.column, mouse.row));
    let layout = state.layout;
    let allow_bg_mouse = overlay_ui
        .as_ref()
        .and_then(|x| x.current())
        .is_none_or(|o| o.allow_mouse() == Some(true));

    match mouse.kind {
        MouseEventKind::Down(button) if allow_bg_mouse => {
            emit_click(
                pos, button, layout, state, picker_ui, footer_ui, preview_ui, bind_tx,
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
                overlay_ui,
            ));
        }
        MouseEventKind::Drag(MouseButton::Left) if allow_bg_mouse => {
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
        MouseEventKind::Up(MouseButton::Left) => {
            state.dragging = None;
        }
        _ => {}
    }

    None
}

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

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ClickTarget {
    Results { row: u16 },
    Query { offset: Option<u16> },
    Status { action: Option<String> },
    Header { action: Option<String> },
    Footer { action: Option<String> },
    Toast,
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
        preview_ui: &Option<PreviewUI>,
    ) -> Option<Self> {
        let left = button == MouseButton::Left;
        let results_inner = picker_ui.results.config.frame.inner_of(layout.results);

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

        if layout.toast.contains(pos) {
            return Some(Self::new(button, ClickTarget::Toast));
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
            | ClickTarget::Toast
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
fn emit_click<A: ActionExt, T: SSS, D>(
    pos: Position,
    button: MouseButton,
    layout: Layout,
    state: &mut State,
    picker_ui: &mut PickerUI<T, D>,
    footer_ui: &DisplayUI,
    preview_ui: &Option<PreviewUI>,
    bind_tx: &BindSender<A>,
) {
    let Some(click) = Click::resolve(pos, button, layout, state, picker_ui, footer_ui, preview_ui)
    else {
        return;
    };

    state.insert(Event::Clicked);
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
    fn overlay_allow_mouse_controls_mouse_scroll() {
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

            fn draw(&mut self, _frame: &mut ratatui::Frame) {}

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
            &None,
            &bind_tx,
        );
        assert_eq!(state.events, Event::Clicked);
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
}
