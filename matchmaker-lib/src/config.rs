//! Config Types.
//! See `src/bin/mm/config.rs` for an example

use std::ffi::OsString;

use matchmaker_partial_macros::partial;
use ratatui::layout::Rect;

pub use crate::config_types::*;
pub use crate::utils::{
    Percentage,
    serde::{StringOrVec, escaped_opt_char, escaped_opt_string, os_strings},
};

use crate::collections::HiddenColumns;
use crate::tui::IoStream;

use cba::serde::transform::{camelcase_normalized, camelcase_normalized_option};
use ratatui::{
    style::{Color, Modifier, Style},
    text::Span,
    widgets::{BorderType, Borders},
};

use serde::{Deserialize, Deserializer, Serialize};

/// Configures how columns/text are preprocessed.
#[derive(Default, Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
#[partial(path, derive(Debug, Clone, PartialEq, Deserialize, Serialize))]
pub struct PreprocessConfig {
    /// Whether to parse ansi sequences from input
    #[partial(alias = "a")]
    pub ansi: bool,
    /// Trim the input
    #[partial(alias = "t")]
    pub trim: bool,
    /// Sanitize the input text/string
    #[partial(alias = "s")]
    pub sanitize: bool,
    /// Skip lines that are empty in a specific column
    pub require_column: Option<usize>,
}

/// Exit conditions of the render loop.
#[derive(Default, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
#[partial(path, derive(Debug, Clone, PartialEq, Deserialize, Serialize))]
pub struct ExitConfig {
    // note: a field for exit if query produces (n) matches is a consistent generalization but i don't think there's much use for it.
    /// Exit automatically if there is only one match.
    pub first: bool,
    /// Allow returning without any items selected.
    pub allow_empty: bool,
    /// Abort if no items.
    pub abort_empty: bool,
    /// Last processed key is written here.
    /// Set to an empty path to disable.
    pub last_key_path: Option<std::path::PathBuf>,
}

/// The ui config.
#[derive(Default, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
#[partial(recurse, path, derive(Debug, Clone, PartialEq, Deserialize, Serialize))]
pub struct RenderConfig {
    /// The default overlay style
    pub ui: UiConfig,
    /// The input bar style
    #[partial(alias = "q")]
    pub query: QueryConfig,
    /// The results table style
    #[partial(alias = "r")]
    pub results: ResultsConfig,

    /// The results status style
    pub status: StatusConfig,
    /// The toast log
    pub toast: ToastConfig,
    /// The preview panel style
    #[partial(alias = "p")]
    pub preview: PreviewConfig,
    #[partial(alias = "f")]
    pub footer: DisplayConfig,
    #[partial(alias = "h")]
    pub header: DisplayConfig,
}

/// Terminal settings.
#[partial(path, derive(Debug, Clone, PartialEq, Deserialize, Serialize))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct TerminalConfig {
    pub stream: IoStream, // consumed
    pub restore_fullscreen: bool,
    pub extended_keys: bool,
    /// Include `REPORT_ALTERNATE_KEYS` when pushing Kitty keyboard enhancement
    /// flags (`extended_keys`), so compliant terminals report layout-resolved
    /// shifted symbols (e.g. `alt-?`, `alt-+`) instead of base+shift.
    pub report_alternate_keys: bool,
    pub sleep_ms: u64, // necessary to give ratatui a small delay before resizing after entering and exiting
    #[serde(flatten)]
    #[partial(recurse)]
    pub layout: Option<TerminalLayoutSettings>, // None for fullscreen
    pub clear_on_exit: bool,

    // unimplemented: currently favoring Execute2
    pub clear_after_execute: bool,

    /// Snapshot the terminal attributes at TUI start and restore them when the
    /// TUI pauses or exits, so foreground children cannot leak termios changes.
    /// Set programmatically by clients that execute foreground commands.
    #[partial(skip)]
    #[serde(skip)]
    pub preserve_tty_mode: bool,
}

impl Default for TerminalConfig {
    fn default() -> Self {
        Self {
            stream: IoStream::default(),
            restore_fullscreen: true,
            sleep_ms: 100,
            layout: Option::default(),
            extended_keys: true,
            report_alternate_keys: true,
            clear_on_exit: true,
            clear_after_execute: true,
            preserve_tty_mode: false,
        }
    }
}

/// Shared clipboard settings for matchmaker clients.
#[partial(
    path,
    derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)
)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct ClipboardConfig {
    /// Whether to use OSC 52 for clipboard copying.
    pub osc52: bool,
    /// Whether to preserve a trailing newline on copied text.
    pub copy_trailing_newline: bool,
}

impl Default for ClipboardConfig {
    fn default() -> Self {
        Self {
            osc52: true,
            copy_trailing_newline: false,
        }
    }
}

/// The container ui.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
#[partial(path, derive(Debug, Clone, PartialEq, Deserialize, Serialize))]
pub struct UiConfig {
    #[partial(recurse)]
    #[partial(alias = "f")]
    pub frame: FrameSetting,
    /// Border drawn around the entire ui, outside the picker pane.
    #[partial(recurse)]
    #[partial(alias = "of")]
    pub outer_frame: FrameSetting,
    /// Flip the vertical layout direction; `None` auto-detects fullscreen top/bottom cursor placement.
    #[partial(alias = "r")]
    pub reverse: Option<bool>,
    pub tick_rate: u8, // separate from render, but best place ig
    pub mouse_events: bool,
    /// Enable horizontal mouse wheel scrolling on results.
    pub mouse_horizontal_scroll: bool,
    /// Clear unpinned toasts when mouse scrolling or clicking results.
    pub mouse_clears_toasts: bool,
    /// Debounce interval for mouse scroll events in milliseconds.
    /// When scroll events arrive within this window, they are buffered and sent
    /// together as a batch to avoid triggering multiple render cycles.
    /// Set to 0 to disable debouncing (default: 100).
    pub mouse_scroll_debounce_ms: u64,
    /// Cross-match shifted punctuation bindings across legacy ANSI, Kitty CSI u,
    /// and Windows console encodings (e.g. `?` <-> `shift-?`, `alt-+` <-> `alt-shift-=`).
    /// Disable on non-US keyboard layouts if US shifted-symbol pairs cause unwanted matches.
    pub shift_symbol_fallback: bool,
}

impl Default for UiConfig {
    fn default() -> Self {
        Self {
            frame: Default::default(),
            outer_frame: Default::default(),
            reverse: None,
            tick_rate: 60,
            mouse_events: true,
            mouse_horizontal_scroll: false,
            mouse_clears_toasts: true,
            mouse_scroll_debounce_ms: 0,
            shift_symbol_fallback: true,
        }
    }
}

/// The query (input) bar ui.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
#[partial(path, derive(Debug, Clone, PartialEq, Deserialize, Serialize))]
pub struct QueryConfig {
    #[partial(recurse)]
    #[partial(alias = "f")]
    pub frame: FrameSetting,

    // text styles
    #[partial(recurse = "")]
    pub style: StyleSetting,

    #[partial(recurse = "")]
    pub prompt_style: StyleSetting,

    /// The prompt prefix.
    #[serde(deserialize_with = "deserialize_string_or_char_as_double_width")]
    pub prompt: String,

    /// Cursor style.
    pub cursor: CursorSetting,

    /// Initial text in the input bar.
    #[partial(alias = "i")]
    pub initial: String,

    /// Maintain padding when moving the cursor in the bar.
    pub scroll_padding: bool,

    /// Recenter the cursor when it reaches the left scroll edge.
    pub recenter_left_scroll_edge: bool,

    /// Word movement stops at these characters in addition to whitespace.
    pub word_boundaries: Vec<char>,

    // experimental
    pub reset_cursor_on_query_change: bool,
}

impl Default for QueryConfig {
    fn default() -> Self {
        Self {
            frame: Default::default(),
            style: Default::default(),
            prompt_style: StyleSetting {
                modifier: Modifier::ITALIC,
                ..Default::default()
            },
            prompt: "> ".to_string(),
            cursor: Default::default(),
            initial: Default::default(),

            scroll_padding: true,
            recenter_left_scroll_edge: false,
            word_boundaries: Vec::new(),
            reset_cursor_on_query_change: false,
        }
    }
}

impl QueryConfig {}

#[derive(Debug, Default, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
#[partial(path, derive(Debug, Clone, PartialEq, Deserialize, Serialize))]
pub struct OverlayConfig {
    #[partial(recurse)]
    #[partial(alias = "f")]
    pub frame: FrameSetting,
    pub outer_dim: bool,
    pub layout: OverlayLayoutSettings,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[partial(path, derive(Debug, Clone, PartialEq, Deserialize, Serialize))]
pub struct OverlayLayoutSettings {
    /// w, h
    #[partial(alias = "p")]
    pub percentage: [Percentage; 2],
    /// w, h
    pub min: [u16; 2],
    /// w, h
    pub max: [u16; 2],

    /// y_offset as a percentage of total height: 50 for neutral, (default: 55)
    pub y_offset: Percentage,
}

impl Default for OverlayLayoutSettings {
    fn default() -> Self {
        Self {
            percentage: [Percentage::new(60), Percentage::new(30)],
            min: [10, 10],
            max: [200, 30],
            y_offset: Percentage::new(55),
        }
    }
}

// pub struct OverlaySize

#[partial(path, derive(Debug, Clone, PartialEq, Deserialize, Serialize))]
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct AutoscrollSettings {
    /// Number of characters at the start of the line to always keep visible.
    #[partial(alias = "i")]
    pub initial_preserved: usize,
    /// Enable/disable horizontal autoscroll.
    #[partial(alias = "a")]
    pub enabled: bool,
    /// Number of characters to show around the match.
    #[partial(alias = "c")]
    pub context: usize,
    /// Whether to autoscroll to the end of the line.
    #[partial(alias = "e")]
    pub end: bool,
    /// Enable autoscroll even when wrap = true. Ignored if enable = false.
    pub always: bool,
}

impl Default for AutoscrollSettings {
    fn default() -> Self {
        Self {
            initial_preserved: 0,
            enabled: true,
            context: 4,
            end: false,
            always: false,
        }
    }
}

#[partial(path, derive(Debug, Clone, PartialEq, Deserialize, Serialize))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct ResultsConfig {
    #[partial(recurse)]
    #[partial(alias = "f")]
    pub frame: FrameSetting,
    /// Orient the frame padding along the active preview layout: zero the
    /// perpendicular axis while the preview is visible and mirror the
    /// remaining axis when the preview sits on the left or bottom edge.
    pub oriented_padding: bool,

    // prefixes
    #[serde(deserialize_with = "deserialize_string_or_char_as_double_width")]
    pub multi_prefix: String,
    pub default_prefix: String,

    #[serde(alias = "prefix")]
    #[partial(recurse = "")]
    pub prefix_style: StyleSetting,

    #[serde(alias = "prefix_inactive")]
    #[partial(recurse = "")]
    pub prefix_inactive_style: StyleSetting,

    /// Enable selections
    pub multi: bool,

    // text styles
    #[partial(recurse = "")]
    pub style: StyleSetting,

    // inactive_col styles
    #[serde(alias = "inactive")]
    #[partial(recurse = "")]
    pub inactive_style: StyleSetting,

    // inactive_col styles on the current item
    #[serde(alias = "inactive_current")]
    #[partial(recurse = "")]
    pub inactive_current_style: StyleSetting,

    #[serde(alias = "match")]
    #[partial(recurse = "")]
    pub match_style: StyleSetting,

    /// current item style
    #[serde(alias = "current")]
    #[partial(recurse = "")]
    pub current_style: StyleSetting,

    /// How the styles are applied across the row:
    /// Disjoint: Styles are applied per column.
    /// Capped: The inactive styles are applied per row, and the active styles applied on the active column.
    /// Full: Inactive column styles are ignored, the current style is applied on the current row.
    #[serde(deserialize_with = "camelcase_normalized")]
    pub row_connection: RowConnectionStyle,

    // scroll
    #[partial(alias = "c")]
    #[serde(alias = "cycle")]
    pub scroll_wrap: bool,
    #[partial(alias = "sp")]
    pub scroll_padding: u16,

    // wrap
    #[partial(alias = "w")]
    pub wrap: bool,
    pub min_width: u16,
    pub min_width_from_cols: bool,

    // autoscroll
    #[partial(recurse, alias = "a")]
    pub autoscroll: AutoscrollSettings,

    // ------------
    // experimental
    // ------------
    pub column_spacing: Count,
    pub current_prefix: String,
    #[partial(alias = "acp")]
    pub active_column_min_percentage_hint: Option<Percentage>,

    /// Maximum row height.
    /// VScroll/Preview can still be used to view the whole result.
    pub max_height: usize,
    pub show_skipped: bool,
    /// Always false if max_height is set
    pub vscroll_current_only: bool,

    /// Keep the previous results visible for up to this many milliseconds while
    /// a reload is still injecting new input instead of briefly clearing the
    /// table; the table is rebuilt once a result arrives or the worker settles.
    /// Held rows can't be navigated, so the hold expires to keep a slow source
    /// from looking frozen. `0` clears immediately. Defaults to 250.
    pub delay_clear_ms: u64,

    /// Truncate the row height instead of the columns individually
    pub uniformly_truncate_columns: bool,

    // lowpri: maybe space-around/space-between instead?
    #[partial(alias = "ra")]
    pub right_align_last: bool,
    #[partial(alias = "v")]
    #[serde(alias = "vertical")]
    pub stacked_columns: bool,

    #[serde(alias = "hr")]
    #[serde(deserialize_with = "camelcase_normalized")]
    pub separator: HorizontalSeparator,

    #[partial(recurse = "")]
    pub separator_style: StyleSetting,

    pub width_overrides: Vec<u16>,

    /// `[grow, shrink]` pixel deltas required before a column's preferred
    /// width is recomputed. Smaller values make the table re-flow more
    /// eagerly; larger values reduce flicker. Defaults to `[4, 4]`.
    #[partial(alias = "rct")]
    pub resize_col_thresholds: [u16; 2],

    /// Hidden columns state (mask + unhide order). Library users set the
    /// initial state here, e.g. `HiddenColumns::default()` with `set(2)` to
    /// hide the third column; the config-driven path initializes it from
    /// `columns.names[].hidden`. Updated at runtime by hide/unhide actions.
    /// Skipped by serde (not part of the serialized config) and by the
    /// partial mirror.
    #[partial(skip)]
    #[serde(skip)]
    pub hidden_columns: HiddenColumns,
}

impl Default for ResultsConfig {
    fn default() -> Self {
        ResultsConfig {
            frame: Default::default(),
            oriented_padding: false,

            multi_prefix: "▌ ".to_string(),
            default_prefix: Default::default(),
            prefix_style: Default::default(),
            prefix_inactive_style: Default::default(),
            multi: true,

            style: Default::default(),
            inactive_style: Default::default(),

            inactive_current_style: StyleSetting {
                // fg: Some(Color::DarkGray),
                // bg: Some(Color::Black),
                ..Default::default()
            },

            match_style: StyleSetting {
                fg: Some(Color::Green),
                modifier: Modifier::ITALIC,
                ..Default::default()
            },

            // Without fg default to White, row_connection = Capped causes active to be grayed so make sure to enforce it in the toml.
            current_style: StyleSetting {
                bg: Some(Color::Black),
                modifier: Modifier::BOLD,
                ..Default::default()
            },

            row_connection: RowConnectionStyle::Capped,

            scroll_wrap: false,
            scroll_padding: 2,

            wrap: false,
            min_width: 2,
            min_width_from_cols: false,
            active_column_min_percentage_hint: None,
            max_height: 0,

            autoscroll: Default::default(),

            column_spacing: Default::default(),
            current_prefix: Default::default(),
            right_align_last: false,
            stacked_columns: false,
            separator: Default::default(),
            separator_style: Default::default(),
            show_skipped: true,
            vscroll_current_only: true,
            delay_clear_ms: 250,

            width_overrides: vec![],
            resize_col_thresholds: [0, 0],
            uniformly_truncate_columns: true,
            hidden_columns: HiddenColumns::default(),
        }
    }
}

/// Status-line interaction configuration.
///
/// Coordinate regions preserve the original absolute-offset API. Ordered actions
/// are assigned to `i`/`interactive` template spans from left to right.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(untagged)]
pub enum StatusInteractionSetting {
    Regions(InteractionRegionSetting),
    Actions(Vec<String>),
}

impl Default for StatusInteractionSetting {
    fn default() -> Self {
        Self::Actions(Vec::new())
    }
}

impl<'de> Deserialize<'de> for StatusInteractionSetting {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        #[derive(Deserialize)]
        #[serde(untagged)]
        enum Repr {
            Actions(Vec<String>),
            Regions(InteractionRegionSetting),
        }

        Ok(match Repr::deserialize(deserializer)? {
            Repr::Actions(actions) => Self::Actions(actions),
            Repr::Regions(regions) => Self::Regions(regions),
        })
    }
}

#[partial(path, derive(Debug, Clone, PartialEq, Deserialize, Serialize))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct StatusConfig {
    #[partial(recurse = "")]
    pub style: StyleSetting,

    /// Whether the status is visible.
    pub show: bool,
    /// Indent the status to match the results.
    pub match_indent: bool,

    /// Supports replacements:
    /// - `\r` -> cursor row (1-based, `-` when there is no current row)
    /// - `\m` -> match count
    /// - `\t` -> total count
    /// - `\s` -> available whitespace / # appearances
    /// - `\S` -> Increment # appearances for `\s`
    ///
    /// For example: `r#"\m/\t"#.to_string()`
    #[partial(alias = "t")]
    pub template: String,

    /// - Full: available whitespace is computed using the full ui width when replacing `\s` in the template.
    /// - Disjoint: available whitespace is computed using the width of the results pane (preventing overflow into preview).
    /// - Capped: status sits inline with the query bar, aligned to the right (and left of the preview when on the right), with `\s` expanding to 0.
    pub row_connection: RowConnectionStyle,

    pub interactions: StatusInteractionSetting,
}
impl Default for StatusConfig {
    fn default() -> Self {
        Self {
            style: StyleSetting {
                fg: Some(Color::Green),
                modifier: Modifier::ITALIC,
                ..Default::default()
            },
            show: false,
            match_indent: true,
            template: String::new(),
            row_connection: RowConnectionStyle::Disjoint,

            interactions: Default::default(),
        }
    }
}

impl StatusConfig {}

/// The toast log drawn at the edge of the ui.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
#[partial(path, derive(Debug, Clone, PartialEq, Deserialize, Serialize))]
pub struct ToastConfig {
    #[partial(recurse)]
    #[partial(alias = "f")]
    pub frame: FrameSetting,

    /// Maximum number of message rows shown. The frame adds its own rows.
    pub max_height: u16,

    /// Render the `: ` separator between prefix and message in the style of
    /// the end of the prefix span.
    pub match_separator_style: bool,

    /// Wrap long toast lines across rows instead of clipping (default: true).
    pub wrap: bool,
}

impl Default for ToastConfig {
    fn default() -> Self {
        Self {
            frame: FrameSetting {
                sides: Some(Borders::TOP),
                ui_reverse: true,
                ..Default::default()
            },
            max_height: 5,
            match_separator_style: true,
            wrap: true,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
#[partial(path, derive(Debug, Clone, PartialEq, Deserialize, Serialize))]
pub struct DisplayConfig {
    #[partial(recurse)]
    #[partial(alias = "f")]
    pub frame: FrameSetting,

    #[partial(recurse)]
    pub style: StyleSetting,

    /// Indent content to match the results table.
    pub match_indent: bool,
    /// Enable line wrapping.
    pub wrap: bool,

    /// Static content to display.
    pub content: Option<StringOrVec>,

    /// This setting controls the effective width of the displayed content.
    /// - Full: Effective width is the full ui width.
    /// - Capped: Effective width is the full ui width, but
    ///   any width exceeding the width of the Results UI is occluded by the preview pane.
    /// - Disjoint: Same as capped. Additionally, the (bg) style is applied to individual
    /// columns instead of uniformly on the row.
    ///
    /// # Note
    /// The width effect only applies on the footer, and when the content is singular.
    #[serde(deserialize_with = "camelcase_normalized")]
    pub row_connection: RowConnectionStyle,

    /// (client-app responsibility) This setting controls how many lines are read from the input for display with the header.
    /// Note: Incoming lines are partitioned into columns the same way regular lines are.
    #[partial(alias = "h")]
    pub header_lines: usize,

    pub interactions: Vec<InteractionRegionSetting>,
}

pub type InteractionRegionSetting = Vec<(u8, String)>;
pub type ResolvedInteractionRegionSetting = Vec<(u16, String)>;

impl Default for DisplayConfig {
    fn default() -> Self {
        DisplayConfig {
            frame: Default::default(),
            match_indent: true,
            style: StyleSetting {
                fg: Some(Color::Cyan),
                ..Default::default()
            },
            wrap: false,
            row_connection: Default::default(),
            content: None,
            header_lines: 0,

            interactions: Default::default(),
        }
    }
}

/// # Example
/// ```rust
/// use matchmaker::config::{PreviewConfig, PreviewSetting, PreviewLayout};
///
/// let _ = PreviewConfig {
///     layout: vec![
///         PreviewSetting {
///             layout: PreviewLayout::default(),
///             command: String::new(),
///             ..Default::default()
///         }
///     ],
///     ..Default::default()
/// };
/// ```
#[partial(path, derive(Debug, Clone, PartialEq, Deserialize, Serialize))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct PreviewConfig {
    #[partial(recurse)]
    #[partial(alias = "f")]
    pub frame: FrameSetting,
    #[partial(recurse, set = "recurse")]
    #[partial(alias = "l")]
    pub layout: Vec<PreviewSetting>,
    #[serde(alias = "scroll")]
    #[partial(recurse)]
    #[partial(alias = "i")]
    pub initial: PreviewInitialSetting,
    /// Whether to cycle to top after scrolling to the bottom and vice versa.
    #[partial(alias = "c")]
    #[serde(alias = "cycle")]
    pub scroll_wrap: bool,
    pub wrap: bool,
    /// Whether to show the preview pane initially.
    /// Can either be a boolean or a number which the relevant dimension of the available ui area must reach.
    pub show: ShowCondition,
    /// Trim trailing and initial new lines,
    pub trim_ends: bool,
    pub initial_layout: u8,

    pub reevaluate_show_on_resize: bool,

    /// Width of the drag area for resizing the preview pane.
    /// If `None`, it defaults to the width of the preview frame.
    /// If `0`, drag resizing is disabled.
    pub drag_width: Option<u16>,

    /// How `<MM_IMAGE>` preview images are displayed.
    #[partial(recurse)]
    pub image: ImageOptions,
}

impl Default for PreviewConfig {
    fn default() -> Self {
        PreviewConfig {
            frame: FrameSetting {
                padding: Padding(ratatui::widgets::Padding::left(2)),
                ..Default::default()
            },
            initial: Default::default(),
            initial_layout: 0,
            layout: Default::default(),
            scroll_wrap: false,
            wrap: false,
            show: Default::default(),
            reevaluate_show_on_resize: false,
            drag_width: None,
            trim_ends: false,
            image: Default::default(),
        }
    }
}

/// Determines the initial scroll offset of the preview window.
#[partial(path, derive(Debug, Clone, PartialEq, Deserialize, Serialize))]
#[derive(Default, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct PreviewInitialSetting {
    /// Extract the initial display index `n` of the preview window from this column.
    /// `n` lines are skipped after the header lines are consumed.
    pub index: Option<StringOrInt>,
    /// For adjusting the initial scroll index. This defaults to -1 when indexing for compatibility with tools like rg with 1-indexed lines.
    #[partial(alias = "o")]
    pub offset: Option<isize>,
    /// How far from the bottom of the preview window the scroll offset should appear.
    #[partial(alias = "p")]
    pub percentage: Percentage,
    /// Keep the top N lines as the fixed header so that they are always visible.
    #[partial(alias = "h")]
    pub header_lines: usize,

    #[partial(alias = "t")]
    pub tail: bool,
}

// impl Default for PreviewInitialSetting {
//     fn default() -> Self {
//         Self {
//             index: Default::default(),
//             offset: None,
//             percentage: Default::default(),
//             header_lines: Default::default(),
//             tail: false,
//         }
//     }
// }

/// How a single image axis is fitted into the preview pane.
///
/// The image keeps its proportions, so the two axes resolve together; [the image
/// guide] documents the combinations and the cell extents each mode fits into.
///
/// [the image guide]: https://github.com/Squirreljetpack/matchmaker/blob/main/matchmaker-cli/assets/docs/image.md
#[derive(Default, Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub enum ImageFit {
    /// Shrink the axis to this many cells (`0` = the pane), never upscaling.
    Contain(u16),
    /// Scale the axis to this many cells (`0` = the pane), up or down.
    Fill(u16),
    /// Keep the scale implied by the other axis, cropping this one's overflow.
    #[default]
    Crop,
}

impl ImageFit {
    /// Parse `contain`, `fill` or `crop`, the first two optionally with a cell count:
    /// `fill:16`. `0` and no count both mean the pane.
    pub(crate) fn parse(value: &str) -> Option<Self> {
        let (fit, cells) = match value.split_once(':') {
            Some((fit, cells)) => (fit, Some(cells.parse().ok()?)),
            None => (value, None),
        };
        match fit {
            "contain" => Some(Self::Contain(cells.unwrap_or(0))),
            "fill" => Some(Self::Fill(cells.unwrap_or(0))),
            "crop" if cells.is_none() => Some(Self::Crop),
            _ => None,
        }
    }
}

impl TryFrom<String> for ImageFit {
    type Error = String;

    fn try_from(value: String) -> Result<Self, Self::Error> {
        Self::parse(&value).ok_or_else(|| format!("unknown image fit: {value}"))
    }
}

impl From<ImageFit> for String {
    fn from(fit: ImageFit) -> Self {
        match fit {
            ImageFit::Contain(0) => "contain".to_string(),
            ImageFit::Contain(cells) => format!("contain:{cells}"),
            ImageFit::Fill(0) => "fill".to_string(),
            ImageFit::Fill(cells) => format!("fill:{cells}"),
            ImageFit::Crop => "crop".to_string(),
        }
    }
}

/// Resampling filter used when the image has to be scaled.
#[derive(Default, Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ImageFilter {
    Nearest,
    #[default]
    Triangle,
    CatmullRom,
    Gaussian,
    Lanczos3,
}

#[cfg(feature = "image")]
impl From<ImageFilter> for ratatui_image::FilterType {
    fn from(filter: ImageFilter) -> Self {
        match filter {
            ImageFilter::Nearest => Self::Nearest,
            ImageFilter::Triangle => Self::Triangle,
            ImageFilter::CatmullRom => Self::CatmullRom,
            ImageFilter::Gaussian => Self::Gaussian,
            ImageFilter::Lanczos3 => Self::Lanczos3,
        }
    }
}

/// Terminal graphics protocol used to display preview images.
#[derive(Default, Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ImageProtocol {
    /// Use the protocol detected from the terminal.
    #[default]
    Auto,
    /// Unicode half blocks, works everywhere.
    Halfblocks,
    Sixel,
    Kitty,
    Iterm2,
    /// Never display images.
    None,
}

/// How preview images are displayed.
///
/// Every option is described in [the image guide], which `mm --doc image` renders
/// in a terminal.
///
/// [the image guide]: https://github.com/Squirreljetpack/matchmaker/blob/main/matchmaker-cli/assets/docs/image.md
#[partial(path, derive(Debug, Clone, PartialEq, Deserialize, Serialize))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct ImageOptions {
    /// Graphics protocol; `auto` uses the terminal-detected one.
    #[serde(deserialize_with = "camelcase_normalized")]
    pub protocol: ImageProtocol,
    /// How the image width is fitted to the pane.
    pub horizontal_fit: ImageFit,
    /// How the image height is fitted to the pane.
    pub vertical_fit: ImageFit,
    /// Resampling filter used when the image has to be scaled.
    #[serde(deserialize_with = "camelcase_normalized")]
    pub filter: ImageFilter,
    /// Magnification of the image; `1.0` shows it at its fitted size.
    pub zoom: f32,
    /// Initial display offset in cells, as `[vertical, horizontal]`.
    pub scroll: [u16; 2],
    /// Lines of the preview's text drawn above the image, taken from the start of the
    /// output after the image payload.
    pub header_lines: u16,
}

impl Default for ImageOptions {
    fn default() -> Self {
        Self {
            protocol: ImageProtocol::Auto,
            horizontal_fit: ImageFit::Contain(0),
            vertical_fit: ImageFit::Crop,
            filter: ImageFilter::Triangle,
            zoom: 1.0,
            scroll: [0, 0],
            header_lines: 0,
        }
    }
}
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
#[partial(path, derive(Debug, Clone, PartialEq, Deserialize, Serialize))]
pub struct PreviewerConfig {
    pub try_lossy: bool,
    pub delay_clear_ms: u64,

    // todo
    pub cache: u8,

    pub debounce_ms: u64,
    pub max_procs: usize,
    pub always_trigger: bool,

    pub help: HelpDisplayConfig,
    #[serde(with = "os_strings")]
    pub shell: Vec<OsString>,
    pub trim_commands: bool,

    /// Whether to parse `<MM_IMAGE>` image headers from the preview output.
    /// Disabling this displays such output as text instead.
    pub images: bool,

    /// Extra arguments passed to preview commands.
    pub command_args: Vec<OsString>,

    /// Maximum number of lines kept from the preview output (`0` = unlimited,
    /// positive = keep first `n`, negative = keep last `n`).
    pub line_limit: isize,
}

impl Default for PreviewerConfig {
    fn default() -> Self {
        Self {
            try_lossy: false,
            delay_clear_ms: 1,
            cache: 0,
            debounce_ms: 50,
            max_procs: 4,
            always_trigger: true,
            help: Default::default(),
            shell: Default::default(),
            trim_commands: false,
            images: true,

            command_args: Default::default(),
            line_limit: 0,
        }
    }
}

#[partial(path, derive(Debug, Clone, PartialEq, Deserialize, Serialize))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct HelpDisplayConfig {
    pub colors: Option<HelpColorConfig>,
    pub hide_semantic: bool,
    pub seq_brackets: Option<[char; 2]>,
    pub quote_traces: bool,
    pub max_item_len: usize,
    pub ellipsize_center: bool,
    pub event_trigger_prefix: String,
    pub show_events: bool,
    pub sort_fn_last: bool,
    pub combine_keys: bool,
    pub trace_modifier: Modifier,
    pub alias_modifier: Option<Modifier>,
}

impl Default for HelpDisplayConfig {
    fn default() -> Self {
        Self {
            colors: Some(Default::default()),
            hide_semantic: true,
            seq_brackets: Some(['[', ']']),
            quote_traces: false,
            max_item_len: 50,
            ellipsize_center: false,
            event_trigger_prefix: "#".to_string(),
            show_events: false,
            sort_fn_last: true,
            combine_keys: true,
            trace_modifier: Modifier::ITALIC,
            alias_modifier: Some(Modifier::ITALIC),
        }
    }
}

impl HelpDisplayConfig {
    /// Consistent helper for consumers to use in `F1` pages.
    pub fn heading_style(&self) -> Style {
        let mut style = Style::default().add_modifier(Modifier::BOLD | Modifier::UNDERLINED);
        if let Some(colors) = &self.colors {
            style = style.fg(colors.section);
        }
        style
    }
}

/// Help coloring
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct HelpColorConfig {
    #[serde(deserialize_with = "camelcase_normalized")]
    pub section: Color,
    #[serde(deserialize_with = "camelcase_normalized")]
    pub key: Color,
    #[serde(deserialize_with = "camelcase_normalized")]
    pub value: Color,
}

impl Default for HelpColorConfig {
    fn default() -> Self {
        Self {
            section: Color::Blue,
            key: Color::Green,
            value: Color::White,
        }
    }
}

// ----------- SETTING TYPES -------------------------

#[derive(Default, Debug, Clone, PartialEq, Deserialize, Serialize)]
#[partial(path, merge, derive(Debug, Clone, PartialEq, Deserialize, Serialize))]
#[serde(default, deny_unknown_fields)]
pub struct FrameSetting {
    #[serde(alias = "type", deserialize_with = "camelcase_normalized_option")]
    pub border_type: Option<BorderType>,
    /// Given as sides joined by `|`. i.e.:
    /// `sides = "TOP | BOTTOM"`
    /// `sides = "ALL"`
    /// When omitted, this either ALL or the side that sits between results and the corresponding layout if either padding or type are specified, otherwise NONE.
    ///
    /// An empty string enforces no sides:
    /// `sides = ""`
    pub sides: Option<Borders>,
    /// Supply as either 1, 2, or 4 numbers for:
    ///
    /// - Same padding on all sides
    /// - Vertical and horizontal padding values
    /// - Top, Right, Bottom, Left padding values
    ///
    /// respectively.
    pub padding: Padding,
    pub title: String,
    pub title_style: StyleSetting,
    pub style: StyleSetting,
    #[serde(flatten)]
    #[partial(recurse)]
    pub border_style: StyleSetting,
    /// Apply `ui.reverse` vertical border/padding mirroring to this frame.
    pub ui_reverse: bool,
}

impl FrameSetting {
    /// Resolve dynamic directional settings: mirror vertical border sides and
    /// padding when `reverse` is active and [`Self::ui_reverse`] opts in.
    pub fn resolved(&self, reverse: bool) -> Self {
        let mut out = self.clone();
        if reverse && out.ui_reverse {
            out.mirror_vertical();
        }
        out
    }

    /// Flip vertical border sides and vertical padding in place.
    pub fn mirror_vertical(&mut self) {
        self.sides = self.sides.map(mirror_vertical_borders);
        std::mem::swap(&mut self.padding.0.top, &mut self.padding.0.bottom);
    }

    pub fn as_block(&self) -> ratatui::widgets::Block<'_> {
        let mut ret = ratatui::widgets::Block::default()
            .padding(self.padding.0)
            .style(Style::from(self.style));

        if !self.title.is_empty() {
            let title = Span::styled(&self.title, Style::from(self.title_style));

            ret = ret.title(title)
        };

        if !self.is_empty() {
            ret = ret
                .borders(self.sides())
                .border_type(self.border_type.unwrap_or_default())
                .border_style(Style::from(self.border_style));
        }

        ret
    }

    /// The sides drawn when `sides` is unset: all of them when the border has
    /// a visible border_style or type, none otherwise. In the preview pane,
    /// [`PreviewUI::frame`] narrows the resolved border to the edge shared with
    /// the results pane.
    ///
    /// [`PreviewUI::frame`]: crate::ui::PreviewUI::frame
    pub fn sides(&self) -> Borders {
        if let Some(s) = self.sides {
            s
        } else if self.border_type != Default::default() || self.border_style != Default::default()
        {
            Borders::ALL
        } else {
            Borders::NONE
        }
    }

    pub fn as_static_block(&self) -> ratatui::widgets::Block<'static> {
        let mut ret = ratatui::widgets::Block::default()
            .padding(self.padding.0)
            .style(Style::from(self.style));

        if !self.title.is_empty() {
            let title: Span<'static> =
                Span::styled(self.title.clone(), Style::from(self.title_style));

            ret = ret.title(title)
        };

        if !self.is_empty() {
            ret = ret
                .borders(self.sides())
                .border_type(self.border_type.unwrap_or_default())
                .border_style(Style::from(self.border_style));
        }

        ret
    }

    pub fn is_empty(&self) -> bool {
        self.sides() == Borders::NONE
    }

    pub fn inner_of(&self, mut outer: Rect) -> Rect {
        outer.width = outer.width.saturating_sub(self.width());
        outer.height = outer.height.saturating_sub(self.height());
        outer.x += self.left();
        outer.y += self.top();

        outer
    }

    pub fn height(&self) -> u16 {
        let mut height = 0;
        height += self.sides().contains(Borders::BOTTOM) as u16;
        height += self.padding.bottom;
        height += self.top();

        height
    }

    pub fn width(&self) -> u16 {
        let mut width = 0;
        width += self.sides().contains(Borders::LEFT) as u16
            + self.sides().contains(Borders::RIGHT) as u16;

        width += self.padding.left + self.padding.right;

        width
    }

    pub fn left(&self) -> u16 {
        let mut width = 0;
        width += self.sides().contains(Borders::LEFT) as u16;
        width += self.padding.left;

        width
    }

    pub fn top(&self) -> u16 {
        let mut height = 0;
        height += self.sides().contains(Borders::TOP) as u16;
        height += self.padding.top;

        height += (!self.title.is_empty() as u16)
            .saturating_sub(self.sides().contains(Borders::TOP) as u16);

        height
    }

    pub fn dimension(&self, side: Side) -> u16 {
        match side {
            Side::Left => self.left(),
            Side::Right => self.width() - self.left(),
            Side::Top => self.top(),
            Side::Bottom => self.height() - self.top(),
        }
    }
}

fn mirror_vertical_borders(sides: Borders) -> Borders {
    let mut mirrored = sides;

    if sides.contains(Borders::TOP) {
        mirrored.insert(Borders::BOTTOM);
    } else {
        mirrored.remove(Borders::BOTTOM);
    }

    if sides.contains(Borders::BOTTOM) {
        mirrored.insert(Borders::TOP);
    } else {
        mirrored.remove(Borders::TOP);
    }

    mirrored
}

// how to determine how many rows to allocate?
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
#[partial(path, derive(Debug, Clone, PartialEq, Deserialize, Serialize))]
pub struct TerminalLayoutSettings {
    /// Percentage of total rows to occupy.
    #[partial(alias = "p")]
    pub percentage: Percentage,
    pub min: u16,
    pub max: u16, // 0 for terminal height cap
    /// How the terminal viewport is scrolled into place when the requested
    /// height is not already available below the cursor.
    #[serde(deserialize_with = "camelcase_normalized")]
    pub scroll: ScrollStrategy,
}

impl Default for TerminalLayoutSettings {
    fn default() -> Self {
        Self {
            percentage: Percentage::new(90), // don't scroll up all the way cuz it looks more interesting
            min: 10,
            max: 120,
            scroll: ScrollStrategy::default(),
        }
    }
}

#[cfg(feature = "partial")]
fn is_default_partial_frame(frame: &PartialFrameSetting) -> bool {
    *frame == PartialFrameSetting::default()
}

#[partial(path, derive(Debug, Clone, PartialEq, Deserialize, Serialize))]
#[derive(Default, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct PreviewSetting {
    #[serde(flatten)]
    #[partial(recurse)]
    pub layout: PreviewLayout,
    /// Layout-specific overrides layered over the global
    /// [`PreviewConfig::frame`]. An empty value means the layout has no
    /// frame overrides.
    #[cfg(feature = "partial")]
    #[serde(skip_serializing_if = "is_default_partial_frame")]
    #[partial(recurse = "PartialFrameSetting")]
    pub frame: PartialFrameSetting,
    #[serde(default, alias = "cmd", alias = "x")]
    pub command: String,

    #[cfg(feature = "partial")]
    #[partial(unwrap)]
    #[serde(alias = "scroll")]
    #[serde(default)]
    pub initial: PartialPreviewInitialSetting,
}

#[partial(path, derive(Debug, Clone, PartialEq, Deserialize, Serialize))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct PreviewLayout {
    pub side: Side,
    /// Percentage of total rows/columns to occupy.
    #[serde(alias = "p")]
    // we need serde here since its specified inside the value but i don't think there's another case for it.
    pub percentage: Percentage,
    pub min: i16,
    pub max: i16,
}

impl Default for PreviewLayout {
    fn default() -> Self {
        Self {
            side: Side::Right,
            percentage: Percentage::new(60),
            min: 15,
            max: 120,
        }
    }
}

use crate::utils::serde::bounded_usize;
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
#[partial(path, derive(Debug, Clone, PartialEq, Deserialize, Serialize))]
pub struct ColumnsConfig {
    /// The strategy of how columns are parsed from input lines
    #[partial(alias = "s")]
    pub split: Split,
    /// Column names
    #[partial(alias = "n")]
    // #[partial(recurse, set = "recurse")] // partial application is better on the command line but we don't want it for overrides
    pub names: Vec<ColumnSetting>,
    /// Maximum number of columns to autogenerate when names is unspecified. Minimum of 1, maximum of 16.
    #[serde(deserialize_with = "bounded_usize::<_, 1, 16>")]
    #[serde(alias = "max")]
    max_columns: usize,
    #[partial(alias = "i")]
    pub default: StringOrInt,
}

impl ColumnsConfig {
    pub fn max_cols(&self) -> usize {
        self.max_columns.clamp(1, 16)
    }
}

impl Default for ColumnsConfig {
    fn default() -> Self {
        Self {
            split: Default::default(),
            names: Default::default(),
            max_columns: 6,
            default: StringOrInt::Int(0),
        }
    }
}

// ----------- Matcher config
pub use crate::config_matcher::*;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config_types::ScrollStrategy;

    #[derive(Deserialize)]
    struct StatusInteractionTest {
        interactions: StatusInteractionSetting,
    }

    #[test]
    fn status_interactions_deserialize_both_shapes() {
        let actions =
            toml::from_str::<StatusInteractionTest>(r#"interactions = ["first", "second"]"#)
                .expect("ordered actions")
                .interactions;
        let regions = toml::from_str::<StatusInteractionTest>(
            r#"interactions = [[0, "first"], [5, "second"]]"#,
        )
        .expect("coordinate regions")
        .interactions;
        let empty = toml::from_str::<StatusInteractionTest>(r#"interactions = []"#)
            .expect("empty ordered actions")
            .interactions;

        assert_eq!(
            actions,
            StatusInteractionSetting::Actions(vec!["first".into(), "second".into()])
        );
        assert_eq!(
            regions,
            StatusInteractionSetting::Regions(vec![(0, "first".into()), (5, "second".into())])
        );
        assert_eq!(empty, StatusInteractionSetting::Actions(Vec::new()));
    }
    #[test]
    fn layout_scroll_deserializes_normalized() {
        let de = |scroll: &str| {
            ::toml::from_str::<TerminalLayoutSettings>(&format!(
                "percentage = 50\nmin = 1\nmax = 0\n{scroll}"
            ))
            .expect("valid toml")
            .scroll
        };

        assert_eq!(de("scroll = \"lazy\""), ScrollStrategy::Lazy);
        assert_eq!(de("scroll = \"Aggressive\""), ScrollStrategy::Aggressive);
        assert_eq!(de("scroll = \"compact\""), ScrollStrategy::Compact);
        assert_eq!(
            ::toml::from_str::<TerminalLayoutSettings>("percentage = 50\nmin = 1\nmax = 0")
                .expect("valid toml")
                .scroll,
            ScrollStrategy::default(),
            "defaults to the enum default",
        );
    }

    #[test]
    fn image_fit_extent() {
        let options: ImageOptions =
            ::toml::from_str("horizontal_fit = \"fill:16\"\nvertical_fit = \"contain\"")
                .expect("valid toml");
        assert_eq!(options.horizontal_fit, ImageFit::Fill(16));
        assert_eq!(options.vertical_fit, ImageFit::Contain(0));
        assert_eq!(String::from(options.vertical_fit), "contain");
        assert_eq!(String::from(options.horizontal_fit), "fill:16");
    }

    #[test]
    fn inner_of_all_sides() {
        let b = FrameSetting {
            sides: Some(Borders::ALL),
            ..Default::default()
        };
        let outer = Rect {
            x: 2,
            y: 3,
            width: 80,
            height: 24,
        };
        assert_eq!(
            b.inner_of(outer),
            Rect {
                x: 3,
                y: 4,
                width: 78,
                height: 22
            }
        );
    }

    #[test]
    fn inner_of_partial_sides() {
        let b = FrameSetting {
            sides: Some(Borders::TOP | Borders::BOTTOM),
            ..Default::default()
        };
        let outer = Rect {
            x: 2,
            y: 3,
            width: 80,
            height: 24,
        };
        assert_eq!(
            b.inner_of(outer),
            Rect {
                x: 2,
                y: 4,
                width: 80,
                height: 22
            }
        );
    }

    #[test]
    fn inner_of_padding() {
        let b = FrameSetting {
            padding: Padding(ratatui::widgets::Padding::left(1)),
            ..Default::default()
        };
        let outer = Rect {
            x: 2,
            y: 3,
            width: 80,
            height: 24,
        };
        assert_eq!(
            b.inner_of(outer),
            Rect {
                x: 3,
                y: 3,
                width: 79,
                height: 24
            }
        );
    }

    #[test]
    fn inner_of_saturates_at_zero() {
        let b = FrameSetting {
            sides: Some(Borders::ALL),
            ..Default::default()
        };
        let tiny = Rect {
            x: 0,
            y: 0,
            width: 1,
            height: 1,
        };
        assert_eq!(
            b.inner_of(tiny),
            Rect {
                x: 1,
                y: 1,
                width: 0,
                height: 0
            }
        );
    }

    #[test]
    fn frame_setting_deserializes_border_type_and_alias_type() {
        let with_border_type: FrameSetting = toml::from_str("border_type = \"Rounded\"").unwrap();
        assert_eq!(with_border_type.border_type, Some(BorderType::Rounded));

        let with_type_alias: FrameSetting = toml::from_str("type = \"Plain\"").unwrap();
        assert_eq!(with_type_alias.border_type, Some(BorderType::Plain));

        #[cfg(feature = "partial")]
        {
            let partial_border_type: PartialFrameSetting =
                toml::from_str("border_type = \"Thick\"").unwrap();
            assert_eq!(partial_border_type.border_type, Some(BorderType::Thick));

            let partial_type_alias: PartialFrameSetting =
                toml::from_str("type = \"Double\"").unwrap();
            assert_eq!(partial_type_alias.border_type, Some(BorderType::Double));
        }
    }
}
