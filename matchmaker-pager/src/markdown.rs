//! Markdown rendering, and paging of that output including its embedded
//! images.

use std::path::Path;

use crossterm::style::{Attribute, Color as CColor};
use matchmaker::{config::StyleSetting, utils::style_to_crossterm};
use matchmaker_markdown::{
    Color as MdColor, MermaidHandler, Modifiers as MdModifiers, RenderOptions, RenderedDocument,
    Renderer, Style as MdStyle, TableOverflow, Theme, ThemeVariant,
};

use crate::config::{MarkdownConfig, MarkdownVariant};
use crate::core::{external_text, minus_available};

#[cfg(feature = "minus")]
use crate::core::{configure_pager, configure_tty_sink};
#[cfg(all(feature = "minus", feature = "image"))]
use crate::image::resolve_minus_protocol;
#[cfg(feature = "minus")]
use minus::Pager;

#[cfg(all(feature = "minus", feature = "image"))]
use std::{
    process::Command,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    thread,
};

#[cfg(all(feature = "minus", feature = "image"))]
use minus::hooks::Hook;

impl MarkdownConfig {
    /// Render markdown into ANSI terminal text along with resolved image ranges
    /// and optional sizing metadata, resolving `auto` table overflow for
    /// interactive display.
    pub fn render(&self, md: &str, width: Option<usize>) -> RenderedDocument {
        self.render_with_overflow(md, width, self.table_overflow.resolve(true))
    }

    /// Render markdown with an explicit [`TableOverflow`] policy.
    pub fn render_with_overflow(
        &self,
        md: &str,
        width: Option<usize>,
        table_overflow: TableOverflow,
    ) -> RenderedDocument {
        let mermaid = MermaidHandler;
        Renderer::new(self.to_theme())
            .with_code_handler(&mermaid)
            .render(
                md,
                &RenderOptions {
                    width,
                    wrap_prose: false,
                    table_overflow,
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

/// Page rendered markdown text fullscreen; uses `minus` when available and
/// asynchronously decodes image ranges to replace in the pager, or falls back
/// to the external pager otherwise. Returns `false` when `minus` failed to
/// attach to a TTY.
pub fn page_markdown(
    ansi: &str,
    mut images: Vec<matchmaker_markdown::RenderedImage>,
    base_dir: Option<&Path>,
    protocol: matchmaker::config::ImageProtocol,
    cfg: &crate::config::PagerConfig,
) -> bool {
    // `PG_IMAGE=false` skips image decoding/loading and terminal protocol
    // detection, leaving the rendered placeholders in the text.
    if std::env::var("PG_IMAGE").as_deref() == Ok("false") {
        images.clear();
    }
    #[cfg(not(feature = "minus"))]
    let _ = (images, base_dir, protocol, cfg);
    if minus_available() {
        #[cfg(feature = "minus")]
        return minus_markdown(ansi, images, base_dir, protocol, cfg);
    }
    external_text(ansi);
    true
}

/// Page rendered markdown in `minus` while asynchronously loading and sending
/// image replacements for the resolved byte ranges.
///
/// When `protocol` is [`ImageProtocol::Auto`](matchmaker::config::ImageProtocol::Auto)
/// and the document contains images, probes the terminal once via
/// [`matchmaker::tui::query_image`].
#[cfg(feature = "minus")]
fn minus_markdown(
    ansi: &str,
    mut images: Vec<matchmaker_markdown::RenderedImage>,
    base_dir: Option<&Path>,
    protocol: matchmaker::config::ImageProtocol,
    cfg: &crate::config::PagerConfig,
) -> bool {
    #[cfg(feature = "image")]
    let minus_protocol = if images.is_empty() {
        None
    } else {
        // Probing the terminal is only worth it when there is an image to
        // draw; without a protocol the images are dropped instead.
        let protocol = resolve_minus_protocol(protocol);
        if protocol.is_none() {
            images.clear();
        }
        protocol
    };

    let pager = Pager::new();
    configure_pager(&pager, cfg);
    if !configure_tty_sink(&pager) {
        return false;
    }
    #[cfg(feature = "image")]
    if let Some(proto) = minus_protocol {
        let _ = pager.set_image_protocol(proto);
    }
    let _ = pager.set_text(ansi);

    #[cfg(feature = "image")]
    let cancel = spawn_markdown_images(&pager, images, base_dir);
    #[cfg(not(feature = "image"))]
    let _ = (&mut images, base_dir, protocol);

    let ok = minus::dynamic_paging(pager).is_ok();

    #[cfg(feature = "image")]
    cancel.store(true, Ordering::Relaxed);
    ok
}

#[cfg(all(feature = "minus", feature = "image"))]
const fn to_minus_size(dim: matchmaker_markdown::ImageDimension) -> minus::ImageSize {
    match dim {
        matchmaker_markdown::ImageDimension::Auto => minus::ImageSize::Auto,
        matchmaker_markdown::ImageDimension::Cells(n) => minus::ImageSize::Cells(n),
        matchmaker_markdown::ImageDimension::Percent(p) => minus::ImageSize::Percent(p),
    }
}

#[cfg(all(feature = "minus", feature = "image"))]
fn spawn_markdown_images(
    pager: &Pager,
    images: Vec<matchmaker_markdown::RenderedImage>,
    base_dir: Option<&Path>,
) -> Arc<AtomicBool> {
    let cancel = Arc::new(AtomicBool::new(false));
    if images.is_empty() {
        return cancel;
    }

    let hook_cancel = Arc::clone(&cancel);
    let _ = pager.add_hook(
        Hook::PostPagerExit,
        0,
        Box::new(move |_| {
            hook_cancel.store(true, Ordering::Relaxed);
        }),
    );

    let pager = pager.clone();
    let thread_cancel = Arc::clone(&cancel);
    let base_dir = base_dir.map(Path::to_path_buf);
    thread::spawn(move || {
        let mut cache: std::collections::HashMap<String, Option<minus::DynamicImage>> =
            std::collections::HashMap::new();
        for img in images {
            if thread_cancel.load(Ordering::Relaxed) {
                break;
            }
            let img_opt = if let Some(cached) = cache.get(&img.target) {
                cached.clone()
            } else {
                let decoded = decode_markdown_image(&img.target, base_dir.as_deref())
                    .map(|p| (*p.data).clone());
                cache.insert(img.target, decoded.clone());
                decoded
            };
            if thread_cancel.load(Ordering::Relaxed) {
                break;
            }
            if let Some(dyn_img) = img_opt
                && pager
                    .replace_with_image(
                        img.byte_range,
                        minus::Image::new(dyn_img)
                            .with_size(to_minus_size(img.width), to_minus_size(img.height)),
                    )
                    .is_err()
            {
                break;
            }
        }
    });

    cancel
}

#[cfg(all(feature = "minus", feature = "image"))]
fn decode_markdown_image(
    target: &str,
    base_dir: Option<&Path>,
) -> Option<matchmaker::preview::image::PreviewImage> {
    use matchmaker::config::PartialImageOptions;
    use matchmaker::preview::image::{PreviewFormat, PreviewImage};

    if target.starts_with("http://") || target.starts_with("https://") {
        let output = Command::new("curl")
            .args(["-fsSL", "--max-time", "10", target])
            .output()
            .ok()?;
        if !output.status.success() || output.stdout.is_empty() {
            return None;
        }
        let clean_url = target.split(['?', '#']).next().unwrap_or(target);
        let fmt = PreviewFormat::from_path(Path::new(clean_url))
            .or_else(|| sniff_image_format(&output.stdout))?;
        return PreviewImage::decode_payload(
            fmt,
            &output.stdout,
            PartialImageOptions::default(),
            0,
        )
        .ok();
    }

    let raw_path = target
        .strip_prefix("file://localhost")
        .or_else(|| target.strip_prefix("file://"))
        .unwrap_or(target);
    let path = if Path::new(raw_path).is_relative() {
        base_dir.map_or_else(|| Path::new(raw_path).to_path_buf(), |d| d.join(raw_path))
    } else {
        Path::new(raw_path).to_path_buf()
    };
    PreviewImage::decode_path(&path, PartialImageOptions::default(), 0).ok()
}

#[cfg(all(feature = "minus", feature = "image"))]
fn sniff_image_format(bytes: &[u8]) -> Option<matchmaker::preview::image::PreviewFormat> {
    use matchmaker::preview::image::PreviewFormat;

    let ext = if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        "png"
    } else if bytes.starts_with(b"\xff\xd8\xff") {
        "jpg"
    } else if bytes.starts_with(b"GIF8") {
        "gif"
    } else if bytes.len() >= 12 && &bytes[0..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
        "webp"
    } else {
        let prefix = std::str::from_utf8(&bytes[..bytes.len().min(512)]).unwrap_or("");
        let trimmed = prefix.trim_start();
        if trimmed.starts_with("<svg") || trimmed.starts_with("<?xml") || trimmed.contains("<svg") {
            "svg"
        } else {
            return None;
        }
    };
    PreviewFormat::from_extension(ext)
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
