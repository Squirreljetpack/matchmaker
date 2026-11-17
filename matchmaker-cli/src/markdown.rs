//! Markdown rendering shared by `mm --doc` and the preset docs behind `@help`.
//!
//! The styling is loaded once from `markdown.toml` in the config directory;
//! unset fields fall through to the palette of the configured variant.

use std::sync::OnceLock;

use crossterm::style::{Attribute, Color as CColor};
use matchmaker::{config::StyleSetting, utils::style_to_crossterm};
use matchmaker_markdown::{
    Color as MdColor, MermaidHandler, Modifiers as MdModifiers, RenderOptions, RenderedDocument,
    Renderer, Style as MdStyle, Theme, ThemeVariant,
};
use serde::{Deserialize, Serialize};

use crate::paths::markdown_config_path;

/// The base palette matching dark, light, or neutral terminal backgrounds.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
pub enum MarkdownVariant {
    #[default]
    Neutral,
    Dark,
    Light,
}

/// How markdown is styled, both in `mm --doc` and in the preset docs paged by
/// `@help`. Unset fields fall through to the palette of the chosen `variant`.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct MarkdownConfig {
    #[serde(deserialize_with = "cba::serde::transform::camelcase_normalized")]
    pub variant: MarkdownVariant,
    /// Headings, every level.
    pub header: StyleSetting,
    /// Bold text.
    pub bold: StyleSetting,
    /// Italic text.
    pub italic: StyleSetting,
    /// Inline code spans.
    pub inline_code: StyleSetting,
    /// Fenced code blocks.
    pub code_block: StyleSetting,
    /// Raw HTML tags.
    pub html: StyleSetting,
    /// List bullets.
    pub bullet: StyleSetting,
    /// Blockquote bars.
    pub quote: StyleSetting,
    /// Link text.
    pub link: StyleSetting,
    /// Link URLs.
    pub link_url: StyleSetting,
}

/// The user's markdown config, loaded on first use.
static MARKDOWN_CFG: OnceLock<MarkdownConfig> = OnceLock::new();

pub fn markdown_cfg() -> &'static MarkdownConfig {
    MARKDOWN_CFG.get_or_init(|| {
        let path = markdown_config_path();
        let src = std::fs::read_to_string(&path).ok();
        match src.as_deref().and_then(|s| toml::from_str(s).ok()) {
            Some(cfg) => cfg,
            None => {
                if path.exists() {
                    log::warn!(
                        "Failed to parse markdown config at {}; using defaults",
                        path.display()
                    );
                }
                MarkdownConfig::default()
            }
        }
    })
}

impl MarkdownConfig {
    /// Render markdown into ANSI terminal text along with resolved image ranges
    /// and optional sizing metadata.
    pub fn render(&self, md: &str, width: Option<usize>) -> RenderedDocument {
        let mermaid = MermaidHandler;
        Renderer::new(self.to_theme())
            .with_code_handler(&mermaid)
            .render(
                md,
                &RenderOptions {
                    width,
                    wrap_prose: false,
                },
            )
    }

    /// Build a [`Theme`] by patching configured overrides over the base variant.
    fn to_theme(&self) -> Theme {
        let variant = match self.variant {
            MarkdownVariant::Neutral => ThemeVariant::Neutral,
            MarkdownVariant::Dark => ThemeVariant::Dark,
            MarkdownVariant::Light => ThemeVariant::Light,
        };
        let mut theme = Theme::for_variant(variant);
        theme.bold = theme.bold.patched(convert_style(self.bold));
        theme.italic = theme.italic.patched(convert_style(self.italic));
        let header_override = convert_style(self.header);
        for header in &mut theme.headers {
            *header = header.patched(header_override);
        }
        theme.inline_code = theme.inline_code.patched(convert_style(self.inline_code));
        theme.code_block = theme.code_block.patched(convert_style(self.code_block));
        theme.html = theme.html.patched(convert_style(self.html));
        theme.bullet_style = theme.bullet_style.patched(convert_style(self.bullet));
        theme.blockquote_style = theme.blockquote_style.patched(convert_style(self.quote));
        theme.link = theme.link.patched(convert_style(self.link));
        theme.link_url = theme.link_url.patched(convert_style(self.link_url));
        theme
    }
}

fn convert_color(c: CColor) -> Option<MdColor> {
    match c {
        CColor::Reset => Some(MdColor::Reset),
        CColor::Black => Some(MdColor::Ansi(0)),
        CColor::DarkRed => Some(MdColor::Ansi(1)),
        CColor::DarkGreen => Some(MdColor::Ansi(2)),
        CColor::DarkYellow => Some(MdColor::Ansi(3)),
        CColor::DarkBlue => Some(MdColor::Ansi(4)),
        CColor::DarkMagenta => Some(MdColor::Ansi(5)),
        CColor::DarkCyan => Some(MdColor::Ansi(6)),
        CColor::Grey => Some(MdColor::Ansi(7)),
        CColor::DarkGrey => Some(MdColor::Ansi(8)),
        CColor::Red => Some(MdColor::Ansi(9)),
        CColor::Green => Some(MdColor::Ansi(10)),
        CColor::Yellow => Some(MdColor::Ansi(11)),
        CColor::Blue => Some(MdColor::Ansi(12)),
        CColor::Magenta => Some(MdColor::Ansi(13)),
        CColor::Cyan => Some(MdColor::Ansi(14)),
        CColor::White => Some(MdColor::Ansi(15)),
        CColor::AnsiValue(v) => Some(MdColor::Ansi(v)),
        CColor::Rgb { r, g, b } => Some(MdColor::Rgb(r, g, b)),
    }
}

fn convert_style(setting: StyleSetting) -> MdStyle {
    let src = style_to_crossterm(setting.into_style_no_submodifiers());
    let mut mods = MdModifiers::EMPTY;
    if src.attributes.has(Attribute::Bold) {
        mods = mods.union(MdModifiers::BOLD);
    }
    if src.attributes.has(Attribute::Dim) {
        mods = mods.union(MdModifiers::DIM);
    }
    if src.attributes.has(Attribute::Italic) {
        mods = mods.union(MdModifiers::ITALIC);
    }
    if src.attributes.has(Attribute::Underlined) {
        mods = mods.union(MdModifiers::UNDERLINE);
    }
    if src.attributes.has(Attribute::Reverse) {
        mods = mods.union(MdModifiers::REVERSED);
    }
    if src.attributes.has(Attribute::CrossedOut) {
        mods = mods.union(MdModifiers::STRIKETHROUGH);
    }
    MdStyle {
        fg: src.foreground_color.and_then(convert_color),
        bg: src.background_color.and_then(convert_color),
        modifiers: mods,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use matchmaker_markdown::{Color as MdColor, Modifiers as MdModifiers, Theme, ThemeVariant};

    #[test]
    fn mermaid_fences_become_box_diagrams() {
        let md = "before\n\n```mermaid\ngraph LR; A[one] --> B[two]\n```\n\nafter\n";
        let doc = MarkdownConfig::default().render(md, Some(60));
        assert!(doc.ansi.contains("│ one │"), "{}", doc.ansi);
        assert!(!doc.ansi.contains("graph LR"), "{}", doc.ansi);
    }

    #[test]
    fn styles_are_patched_over_the_theme() {
        let cfg: MarkdownConfig = toml::from_str(
            r##"
variant = "light"
header.modifier = "BOLD | ITALIC"
bold.fg = "red"
italic.fg = "green"
inline_code.bg = "#102030"
code_block.fg = "green"
html.fg = "blue"
bullet.fg = "cyan"
quote.fg = "magenta"
link.fg = "white"
"##,
        )
        .unwrap();
        let theme = cfg.to_theme();
        let base = Theme::for_variant(ThemeVariant::Light);

        assert_eq!(theme.bold.fg, Some(MdColor::Ansi(1)));
        assert!(theme.bold.modifiers.contains(MdModifiers::BOLD));
        assert_eq!(theme.italic.fg, Some(MdColor::Ansi(2)));
        assert!(theme.italic.modifiers.contains(MdModifiers::ITALIC));
        assert_eq!(theme.code_block.fg, Some(MdColor::Ansi(2)));
        assert_eq!(theme.code_block.bg, base.code_block.bg);
        assert_eq!(theme.inline_code.bg, Some(MdColor::Rgb(0x10, 0x20, 0x30)));
        assert_eq!(theme.html.fg, Some(MdColor::Ansi(4)));
        assert!(theme.headers[0].modifiers.contains(MdModifiers::ITALIC));
        assert_eq!(theme.bullet_style.fg, Some(MdColor::Ansi(6)));
        assert_eq!(theme.blockquote_style.fg, Some(MdColor::Ansi(5)));
        assert_eq!(theme.link.fg, Some(MdColor::Ansi(15)));
        assert_eq!(theme.link_url.fg, base.link_url.fg);
    }

    #[test]
    fn renders_images_with_exact_byte_ranges_and_dimensions() {
        let long_url = format!(
            "https://example.com/{}/my_image_1.png",
            "very_long_segment_".repeat(7)
        );
        let md = format!(
            concat!(
                "# Title\n\n",
                "![my_alt](assets/my_logo_1.png \"30x10\")\n\n",
                "`![ignored](inline.png)`\n\n",
                "Inline ![badge]({}) here.\n",
            ),
            long_url,
        );
        let doc = MarkdownConfig::default().render(&md, Some(40));
        assert_eq!(doc.images.len(), 2);
        assert_eq!(doc.images[0].target, "assets/my_logo_1.png");
        assert_eq!(
            doc.images[0].width,
            matchmaker_markdown::ImageDimension::Cells(30)
        );
        assert_eq!(
            doc.images[0].height,
            matchmaker_markdown::ImageDimension::Cells(10)
        );
        assert!(
            doc.ansi[doc.images[0].byte_range.clone()].contains("![my_alt](assets/my_logo_1.png)")
        );
        assert_eq!(doc.images[1].target, long_url);
        assert!(doc.ansi[doc.images[1].byte_range.clone()].contains(&long_url));
    }
}
