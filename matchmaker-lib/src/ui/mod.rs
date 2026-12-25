mod display;
#[cfg(feature = "image")]
mod image;
mod input;
mod overlay;
mod preview;
mod results;
pub mod reverse;
mod status;
pub mod toast;
pub mod utils;
use cba::_trace;
pub use display::*;
#[cfg(feature = "image")]
pub use image::ImageWidget;
pub use input::*;
pub use overlay::*;
pub use preview::*;

pub use ratatui::{
    Frame,
    layout::{Constraint, Direction, Layout, Rect},
    widgets::Table,
};
pub use results::*;
pub use status::*; // reexport for convenience
pub use toast::ToastUI;

#[cfg(feature = "image")]
pub(crate) const fn from_picker_protocol(
    protocol: ratatui_image::picker::ProtocolType,
) -> crate::config::ImageProtocol {
    match protocol {
        ratatui_image::picker::ProtocolType::Halfblocks => crate::config::ImageProtocol::Halfblocks,
        ratatui_image::picker::ProtocolType::Sixel => crate::config::ImageProtocol::Sixel,
        ratatui_image::picker::ProtocolType::Kitty => crate::config::ImageProtocol::Kitty,
        ratatui_image::picker::ProtocolType::Iterm2 => crate::config::ImageProtocol::Iterm2,
    }
}

pub const RESULTS_MIN_W: u16 = 5;
pub const RESULTS_MIN_H: u16 = 1;

use crate::{
    SSS, Selector,
    config::{
        DisplayConfig, FrameSetting, QueryConfig, RenderConfig, ResultsConfig, RowConnectionStyle,
        StatusConfig, TerminalLayoutSettings, UiConfig,
    },
    nucleo::Worker,
    preview::Preview,
    tui::Tui,
};
// UI
pub struct UI {
    pub layout: Option<TerminalLayoutSettings>,
    area: Rect, // unused
    /// Full picker pane rect including its border, set by update_layout_and_state.
    picker_area: Rect,
    pub config: UiConfig,
    pub toast: ToastUI,
}

// requires columns > 1
impl UI {
    pub fn new<T: SSS, D: 'static, W: std::io::Write>(
        mut config: RenderConfig,
        worker: Worker<T, D>,
        selector: Selector,
        view: Option<Preview>,
        tui: &mut Tui<W>,
    ) -> (Self, PickerUI<T, D>, DisplayUI, Option<PreviewUI>) {
        assert!(!worker.columns.is_empty());

        if config.ui.reverse.is_none() {
            config.ui.reverse = (
                tui.is_fullscreen() && tui.area.y < tui.area.height / 2
                // reverse if fullscreen + cursor is in lower half of the screen
            )
            .into()
        }
        let reverse = config.ui.reverse == Some(true);
        reverse::set(reverse);

        let outer_frame = config.ui.outer_frame.resolved(reverse);
        let ui_area = [
            tui.area.width.saturating_sub(outer_frame.width()),
            tui.area.height.saturating_sub(outer_frame.height()),
        ];

        let area = Rect {
            x: tui.area.x + outer_frame.left(),
            y: tui.area.y + outer_frame.top(),
            width: ui_area[0],
            height: ui_area[1],
        };

        let ui = Self {
            layout: tui.config.layout.clone(),
            area,
            picker_area: area,
            config: config.ui,
            toast: ToastUI::new(config.toast),
        };

        let mut picker = PickerUI::new(
            config.results,
            config.status,
            config.query,
            config.header,
            worker,
            selector,
        );
        picker.results.set_reverse(reverse);
        picker.header.set_reverse(reverse);

        #[allow(unused_mut)]
        let preview = if let Some(view) = view {
            let mut preview = PreviewUI::new(view, config.preview, ui_area);
            #[cfg(feature = "image")]
            preview.set_picker(tui.image_picker(preview.config.image.protocol));
            Some(preview)
        } else {
            None
        };

        let mut footer = DisplayUI::new_footer(config.footer);
        footer.set_reverse(!reverse);

        (ui, picker, footer, preview)
    }

    /// Construct a picker UI without a terminal backend.
    ///
    /// Intended for non-interactive use, e.g. formatting templates without
    /// starting the interface. Only the pieces needed offline are built and
    /// returned: the display UI is not used (callers pass a
    /// `DisplayUI::default()` and `None` preview to the dispatcher), there is
    /// no preview, and no reverse detection happens.
    pub fn new_offline<T: SSS, D: 'static>(
        config: RenderConfig,
        worker: Worker<T, D>,
    ) -> (Self, PickerUI<T, D>) {
        assert!(!worker.columns.is_empty());

        let reverse = config.ui.reverse == Some(true);
        reverse::set(reverse);
        let ui = Self {
            layout: None,
            area: Rect::default(),
            picker_area: Rect::default(),
            config: config.ui,
            toast: ToastUI::new(config.toast),
        };

        let mut picker = PickerUI::new(
            config.results,
            config.status,
            config.query,
            config.header,
            worker,
            Selector::new(),
        );
        picker.results.set_reverse(reverse);
        picker.header.set_reverse(reverse);

        (ui, picker)
    }

    pub fn reverse(&self) -> bool {
        self.config.reverse == Some(true)
    }

    pub fn update_dimensions(&mut self, area: Rect) {
        self.area = self.outer_frame().inner_of(area);
    }

    pub fn make_ui(&self) -> ratatui::widgets::Block<'static> {
        self.outer_frame().as_static_block()
    }

    pub fn outer_frame(&self) -> FrameSetting {
        self.config.outer_frame.resolved(self.reverse())
    }

    /// Resolve the outermost frame's background color as an RGB triple for OSC 11.
    ///
    /// Checks `outer_frame.style.bg` first and falls back to `frame.style.bg` when
    /// `outer_frame.style.bg` is unset (explicit `Color::Reset` on `outer_frame` still
    /// opts out). Named ANSI colors (0..=15) depend on the terminal's palette and return
    /// `None`.
    pub fn outer_frame_bg(&self) -> Option<(u8, u8, u8)> {
        self.outer_frame()
            .style
            .bg
            .or(self.frame().style.bg)
            .and_then(color_to_rgb)
    }

    pub fn frame(&self) -> FrameSetting {
        self.config.frame.resolved(self.reverse())
    }

    pub fn picker_area(&self) -> Rect {
        self.picker_area
    }

    pub fn update_picker_area(&mut self, area: Rect) {
        self.picker_area = area;
    }

    pub fn area(&self) -> Rect {
        self.area
    }

    pub fn full_area(&self) -> Rect {
        let outer_frame = self.outer_frame();
        Rect {
            x: self.area.x - outer_frame.left(),
            y: self.area.y - outer_frame.top(),
            width: self.area.width + outer_frame.width(),
            height: self.area.height + outer_frame.height(),
        }
    }
}

fn color_to_rgb(color: ratatui::style::Color) -> Option<(u8, u8, u8)> {
    use ratatui::style::Color;
    match color {
        Color::Rgb(r, g, b) => Some((r, g, b)),
        Color::Indexed(idx @ 16..=231) => {
            let idx = idx - 16;
            let comp = |c: u8| if c == 0 { 0 } else { 55 + 40 * c };
            Some((comp(idx / 36), comp((idx / 6) % 6), comp(idx % 6)))
        }
        Color::Indexed(idx @ 232..=255) => {
            let v = 8 + (idx - 232) * 10;
            Some((v, v, v))
        }
        _ => None,
    }
}

pub struct PickerUI<T: SSS, D> {
    pub results: ResultsUI,
    pub status: StatusUI,
    pub query: QueryUI,
    pub header: DisplayUI,
    pub(crate) selector: Selector,
    pub worker: Worker<T, D>,
    pub filtering: bool,
}

impl<T: SSS, D: 'static> PickerUI<T, D> {
    /// The nucleo item index and a reference to the data of the item currently
    /// under the cursor, if any.
    pub fn current_indexed(&self) -> Option<(u32, &T)> {
        self.worker.get_nth_indexed(self.results.index())
    }

    pub fn new(
        results_config: ResultsConfig,
        status_config: StatusConfig,
        input_config: QueryConfig,
        header_config: DisplayConfig,
        mut worker: Worker<T, D>,
        selector: Selector,
    ) -> Self {
        let mut results = ResultsUI::new(results_config);
        results.init(&mut worker);

        let mut header = DisplayUI::new(header_config);
        header.right_align_last =
            results.config.right_align_last && !results.config.stacked_columns;

        Self {
            results,
            status: StatusUI::new(status_config),
            query: QueryUI::new(input_config),
            header,
            selector,
            worker,
            filtering: true,
        }
    }

    /// The currently selected item indices.
    pub fn selector(&self) -> &Selector {
        &self.selector
    }

    /// Update the rendered table from the worker and current selections.
    pub fn update_table(&mut self, matcher: &mut nucleo::Matcher) {
        self.results
            .update_table(&mut self.worker, &self.selector, matcher);
    }

    /// Clear the selections and flag the results for redraw (selection
    /// markers are rendered by the results).
    pub(crate) fn clear_selections(&mut self) {
        self.selector.clear();
        self.results.set_dirty();
    }

    /// Prefer [`crate::render::MMState::worker_restart`]
    pub fn restart(&mut self) {
        self.worker.restart(true);
        self.results.invalidate_widths();
        self.selector.clear();
    }

    pub(crate) fn active_column_index_raw(&self) -> usize {
        let cursor_byte = self.query.byte_index(self.query.cursor() as usize);

        self.worker.query.active_column_index(cursor_byte)
    }

    /// Get the active column index by checking the query
    ///
    /// We defaulting to empty column when non-filtering so that we can render for f:ist a certain way
    pub fn active_column_index(&self) -> usize {
        if !self.filtering {
            self.worker
                .query
                .empty_column_index()
                .unwrap_or(self.worker.query.primary_column_index())
        } else {
            self.active_column_index_raw()
        }
    }

    pub fn set_filtering(&mut self, s: Option<bool>) {
        if let Some(s) = s {
            self.filtering = s
        } else {
            self.filtering = !self.filtering
        }
        _trace!(self.filtering);
    }

    pub fn layout(&self, area: Rect) -> [Rect; 4] {
        let reverse = reverse::get();
        let PickerUI {
            query,
            header,
            status,
            ..
        } = self;

        let status_height = if status.status_config.show
            && status.status_config.row_connection != RowConnectionStyle::Capped
        {
            1
        } else {
            0
        };

        let mut constraints = [
            Constraint::Length(query.height()), // input
            Constraint::Length(status_height),  // status
            Constraint::Length(header.height()),
            Constraint::Fill(1), // results
        ];

        if reverse {
            constraints.reverse();
        }

        let chunks = Layout::default()
            .direction(Direction::Vertical)
            .constraints(constraints)
            .split(area);

        std::array::from_fn(|i| chunks[if reverse { chunks.len() - i - 1 } else { i }])
    }
}

impl<T: SSS, D: 'static> PickerUI<T, D> {
    pub fn update(&mut self) {
        if self.filtering {
            self.worker
                .find_with_hidden(&self.query.input(), self.results.hidden_cols());
        }

        let active_column = self.active_column_index();
        self.results.update_active_column(active_column);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ratatui::{Terminal, backend::TestBackend, widgets::Borders};

    fn test_ui(config: RenderConfig) -> (UI, PickerUI<&'static str, ()>) {
        let worker = Worker::<&'static str, ()>::new_single_column();
        UI::new_offline(config, worker)
    }

    #[test]
    fn full_area_roundtrips_outer_area() {
        let mut config = RenderConfig::default();
        config.ui.outer_frame = FrameSetting {
            sides: Some(Borders::ALL),
            ..Default::default()
        };
        config.ui.frame = FrameSetting {
            sides: Some(Borders::ALL),
            ..Default::default()
        };
        let (mut ui, _picker) = test_ui(config);

        let area = Rect {
            x: 0,
            y: 0,
            width: 80,
            height: 24,
        };
        ui.update_dimensions(area);
        assert_eq!(ui.full_area(), area);
    }

    #[test]
    fn make_ui_renders_outer_frame() {
        let mut config = RenderConfig::default();
        config.ui.outer_frame = FrameSetting {
            sides: Some(Borders::ALL),
            ..Default::default()
        };
        let (ui, _picker) = test_ui(config);

        let block = ui.make_ui();
        let mut terminal = Terminal::new(TestBackend::new(10, 4)).unwrap();
        terminal
            .draw(|frame| frame.render_widget(block, frame.area()))
            .unwrap();

        let buffer = terminal.backend().buffer();
        assert_eq!(buffer[(0, 0)].symbol(), "┌");
        assert_eq!(buffer[(9, 3)].symbol(), "┘");
    }

    #[test]
    fn picker_layout_stacks_sections() {
        let (_ui, picker) = test_ui(RenderConfig::default());

        let area = Rect {
            x: 0,
            y: 0,
            width: 80,
            height: 24,
        };
        let [input, status, header, results] = picker.layout(area);

        assert_eq!(
            input,
            Rect {
                x: 0,
                y: 0,
                width: 80,
                height: 1
            }
        );
        assert_eq!(
            status,
            Rect {
                x: 0,
                y: 1,
                width: 80,
                height: 0
            }
        );
        assert_eq!(
            header,
            Rect {
                x: 0,
                y: 1,
                width: 80,
                height: 0
            }
        );
        assert_eq!(
            results,
            Rect {
                x: 0,
                y: 1,
                width: 80,
                height: 23
            }
        );
    }

    #[test]
    fn picker_layout_reversed() {
        let mut config = RenderConfig::default();
        config.ui.reverse = Some(true);
        let (_ui, picker) = test_ui(config);

        let area = Rect {
            x: 0,
            y: 0,
            width: 80,
            height: 24,
        };
        let [input, status, header, results] = picker.layout(area);

        // reversed: results at the top, input at the bottom
        assert_eq!(
            results,
            Rect {
                x: 0,
                y: 0,
                width: 80,
                height: 23
            }
        );
        assert_eq!(
            header,
            Rect {
                x: 0,
                y: 23,
                width: 80,
                height: 0
            }
        );
        assert_eq!(
            status,
            Rect {
                x: 0,
                y: 23,
                width: 80,
                height: 0
            }
        );
        assert_eq!(
            input,
            Rect {
                x: 0,
                y: 23,
                width: 80,
                height: 1
            }
        );
    }
}
