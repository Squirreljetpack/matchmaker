//! Fullscreen paging, markdown rendering, and the standalone image viewer.
//!
//! With the `minus` feature output is streamed into an interactive `minus`
//! pager. minus draws on stdout when it is a terminal; when stdout is
//! redirected (e.g. `mm | ...`), `matchmaker-minus`'s configurable output sink
//! points it at the controlling tty (`/dev/tty`) instead, so a redirected
//! stdout is never polluted with pager UI. Only when no interactive sink is
//! available — or without the feature — is output piped into the external
//! pager chain `MM_PAGER -> $PAGER -> less -> more`.
//!
//! Configuration lives in `pager.toml` in the config directory, loaded through
//! [`pager_cfg`].

pub mod config;
pub mod core;
pub mod directory;
pub mod display;
#[cfg(feature = "image")]
pub mod image;
#[cfg(feature = "markdown")]
pub mod markdown;
#[cfg(feature = "osc52")]
pub mod osc52;
#[cfg(feature = "tail")]
pub mod tail;

#[cfg(feature = "bat")]
pub mod bat;
pub use config::{MarkdownConfig, MarkdownVariant, PagerConfig, pager_cfg, pager_config_path};

#[cfg(feature = "minus")]
pub use core::{
    CopyFn, build_input_register, configure_pager, configure_pager_with, configure_tty_sink,
    minus_page, minus_text, set_default_copy_fn,
};
pub use core::{
    PagerOpts, external_pager, external_text, minus_available, page_child, page_file, page_reader,
    page_text, resolve_pager, wait_with_timeout,
};
#[cfg(all(feature = "minus", feature = "image"))]
pub use image::minus_page_preview;
#[cfg(feature = "markdown")]
pub use markdown::page_markdown;

/// Exit code for `--image` when nothing can show the path: matchmaker has no
/// decoder for it, or the build/config cannot display it. `159` is HTTP 415
/// wrapped into the 0-255 an exit status carries.
pub const EXIT_NO_IMAGE_SUPPORT: i32 = 159;
