//! Pager configuration, loaded once from `pager.toml` in the config directory.
//!
//! `pager.toml` replaces both the `[pager]` section of `config.toml` and the
//! separate `markdown.toml`: pager knobs are top-level keys and the markdown
//! styling lives in the `[markdown]` table.

use std::{path::PathBuf, sync::OnceLock};

use serde::{Deserialize, Serialize};

#[cfg(feature = "image")]
use matchmaker::config::ImageProtocol;

/// The file the pager configuration is read from.
pub fn pager_config_path() -> PathBuf {
    cba::birs::config_dir("matchmaker")
        .unwrap_or_default()
        .join("pager.toml")
}

/// The user's pager config, loaded on first use.
static PAGER_CFG: OnceLock<PagerConfig> = OnceLock::new();

pub fn pager_cfg() -> &'static PagerConfig {
    PAGER_CFG.get_or_init(|| {
        let path = pager_config_path();
        // A missing file is normal; one that exists but cannot be read or
        // parsed falls back to the defaults with the reason in the log.
        let src = match std::fs::read_to_string(&path) {
            Ok(src) => src,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return PagerConfig::default(),
            Err(e) => {
                log::warn!(
                    "Failed to read pager config at {}: {e}; using defaults",
                    path.display()
                );
                return PagerConfig::default();
            }
        };
        toml::from_str(&src).unwrap_or_else(|e| {
            log::warn!(
                "Failed to parse pager config at {}: {e}; using defaults",
                path.display()
            );
            PagerConfig::default()
        })
    })
}

/// Knobs for the pager (`pager.toml`).
///
/// Without the `minus` feature, output falls back to the external pager chain
/// `MM_PAGER -> $PAGER -> less -> more`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct PagerConfig {
    /// Extra arguments passed to `bat` when colorizing text; an empty list
    /// disables `bat` and pages the plain text.
    pub bat_opts: Vec<String>,
    /// Show line numbers in the pager.
    pub line_numbers: bool,
    /// Start the pager in follow mode (auto-scroll as new output arrives).
    pub follow: bool,
    /// Footer prompt text shown by the pager.
    pub prompt: Option<String>,
    /// Enable line wrapping.
    pub wrap: bool,
    /// Enable horizontal mouse wheel scrolling (`scroll:left` / `scroll:right`).
    pub mouse_horizontal_scroll: bool,
    /// Queries with no uppercase chars match case-insensitively; queries
    /// with uppercase remain case-sensitive.
    pub smart_case: bool,
    /// Highlight lines changed in git when paging a file.
    pub smart_changes: bool,
    /// Copy selection immediately on mouse release instead of waiting for explicit key.
    pub copy_on_select: bool,
    /// Command that lists a directory; the path is appended as the final
    /// argument. Unset renders a built-in two-level tree; an empty list
    /// disables directory display.
    pub display_directory: Option<Vec<String>>,
    /// How `<MM_IMAGE>` previews are drawn.
    #[cfg(feature = "image")]
    #[serde(deserialize_with = "cba::serde::transform::camelcase_normalized")]
    pub image_protocol: ImageProtocol,
    /// Markdown styling, applied by the pager's markdown renderer.
    #[cfg(feature = "markdown")]
    pub markdown: MarkdownConfig,
}

impl Default for PagerConfig {
    fn default() -> Self {
        Self {
            bat_opts: vec!["--color=always".to_string(), "--style=changes".to_string()],
            line_numbers: false,
            follow: false,
            prompt: None,
            wrap: false,
            mouse_horizontal_scroll: false,
            smart_case: true,
            smart_changes: false,
            copy_on_select: false,
            display_directory: None,
            #[cfg(feature = "image")]
            image_protocol: ImageProtocol::Auto,
            #[cfg(feature = "markdown")]
            markdown: MarkdownConfig::default(),
        }
    }
}

/// The base palette matching dark, light, or neutral terminal backgrounds.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
pub enum MarkdownVariant {
    #[default]
    Neutral,
    Dark,
    Light,
}

/// How markdown tables handle rows wider than the available width.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum TableOverflowSetting {
    /// Wrap in interactive pagers; truncate with `…` in non-interactive output
    /// (such as preview panes).
    #[default]
    Auto,
    /// Wrap cell contents across multiple lines.
    Wrap,
    /// Truncate cell contents to a single line with `…`.
    Truncate,
    /// Render tables at their natural width without constraining to terminal width.
    Overflow,
}

impl TableOverflowSetting {
    /// Resolve to a concrete `matchmaker_markdown::TableOverflow` for the given
    /// interactivity mode.
    #[cfg(feature = "markdown")]
    #[must_use]
    pub const fn resolve(self, interactive: bool) -> matchmaker_markdown::TableOverflow {
        match self {
            Self::Auto => {
                if interactive {
                    matchmaker_markdown::TableOverflow::Wrap
                } else {
                    matchmaker_markdown::TableOverflow::Truncate
                }
            }
            Self::Wrap => matchmaker_markdown::TableOverflow::Wrap,
            Self::Truncate => matchmaker_markdown::TableOverflow::Truncate,
            Self::Overflow => matchmaker_markdown::TableOverflow::Overflow,
        }
    }

    /// Parse a case-insensitive setting name (`auto`, `wrap`, `truncate`, `overflow`).
    #[must_use]
    pub fn parse(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "auto" => Some(Self::Auto),
            "wrap" => Some(Self::Wrap),
            "truncate" => Some(Self::Truncate),
            "overflow" => Some(Self::Overflow),
            _ => None,
        }
    }
}

/// How markdown is styled. Unset fields fall through to the palette of the
/// chosen `variant`.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct MarkdownConfig {
    #[serde(deserialize_with = "cba::serde::transform::camelcase_normalized")]
    pub variant: MarkdownVariant,
    /// How tables handle rows wider than the available width: `auto`, `wrap`,
    /// `truncate`, or `overflow`.
    #[serde(deserialize_with = "cba::serde::transform::camelcase_normalized")]
    pub table_overflow: TableOverflowSetting,
    /// Headings, every level.
    pub header: matchmaker::config::StyleSetting,
    /// Bold text.
    pub bold: matchmaker::config::StyleSetting,
    /// Italic text.
    pub italic: matchmaker::config::StyleSetting,
    /// Inline code spans.
    pub inline_code: matchmaker::config::StyleSetting,
    /// Fenced code blocks.
    pub code_block: matchmaker::config::StyleSetting,
    /// Raw HTML tags.
    pub html: matchmaker::config::StyleSetting,
    /// List bullets.
    pub bullet: matchmaker::config::StyleSetting,
    /// Blockquote bars.
    pub quote: matchmaker::config::StyleSetting,
    /// Link text.
    pub link: matchmaker::config::StyleSetting,
    /// Link URLs.
    pub link_url: matchmaker::config::StyleSetting,
}

#[cfg(all(test, feature = "image", feature = "markdown"))]
mod tests {
    use super::*;

    /// Every shipped pager asset must load as a [`PagerConfig`]: the default
    /// `pager.toml` and one file per bat palette.
    #[test]
    fn shipped_assets_parse() {
        let assets =
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../matchmaker-cli/assets");
        // The sibling crate is absent in a standalone (published) checkout.
        let Ok(entries) = std::fs::read_dir(assets.join("markdown")) else {
            return;
        };
        let mut files: Vec<_> = entries.map(|entry| entry.unwrap().path()).collect();
        files.push(assets.join("pager.toml"));
        assert!(files.len() > 1);

        for file in files {
            let src = std::fs::read_to_string(&file).unwrap();
            toml::from_str::<PagerConfig>(&src)
                .unwrap_or_else(|e| panic!("{} does not load: {e}", file.display()));
        }
    }
}
