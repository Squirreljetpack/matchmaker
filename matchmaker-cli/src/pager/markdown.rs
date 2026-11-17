//! Paging of `matchmaker-markdown` output, including its embedded images.

use std::path::Path;

use crate::config::PagerConfig;

use super::minus_available;
#[cfg(feature = "pager")]
use super::{configure_pager, configure_tty_sink};
#[cfg(feature = "pager")]
use minus::Pager;

#[cfg(all(feature = "pager", feature = "image"))]
use std::{
    sync::{Arc, atomic::AtomicBool},
    thread,
};

#[cfg(all(feature = "pager", feature = "image"))]
use std::{process::Command, sync::atomic::Ordering};

#[cfg(all(feature = "pager", feature = "image"))]
use minus::hooks::Hook;

/// Page rendered markdown text fullscreen; uses `minus` when available and
/// asynchronously decodes image ranges to replace in the pager, or falls back
/// to the external pager otherwise.
pub(crate) fn page_markdown(
    ansi: &str,
    images: Vec<matchmaker_markdown::RenderedImage>,
    base_dir: Option<&Path>,
    protocol: matchmaker::config::ImageProtocol,
    cfg: &PagerConfig,
) {
    #[cfg(not(feature = "pager"))]
    let _ = (images, base_dir, protocol, cfg);
    if minus_available() {
        #[cfg(feature = "pager")]
        return minus_markdown(ansi, images, base_dir, protocol, cfg);
    }
    super::external_text(ansi);
}

#[cfg(all(feature = "pager", feature = "image"))]
const fn to_minus_protocol(protocol: matchmaker::config::ImageProtocol) -> minus::ImageProtocol {
    match protocol {
        matchmaker::config::ImageProtocol::Sixel => minus::ImageProtocol::Sixel,
        // Minus currently supports Sixel and Halfblocks; fall back cleanly for other backends.
        _ => minus::ImageProtocol::Halfblocks,
    }
}

/// Page rendered markdown in `minus` while asynchronously loading and sending
/// image replacements for the resolved byte ranges.
///
/// When `protocol` is [`ImageProtocol::Auto`](matchmaker::config::ImageProtocol::Auto)
/// and the document contains images, probes the terminal once via
/// [`matchmaker::tui::query_image`].
#[cfg(feature = "pager")]
fn minus_markdown(
    ansi: &str,
    mut images: Vec<matchmaker_markdown::RenderedImage>,
    base_dir: Option<&Path>,
    protocol: matchmaker::config::ImageProtocol,
    cfg: &PagerConfig,
) {
    #[cfg(feature = "image")]
    let minus_protocol = if protocol == matchmaker::config::ImageProtocol::None {
        images.clear();
        None
    } else if !images.is_empty() {
        let resolved = if protocol == matchmaker::config::ImageProtocol::Auto {
            matchmaker::tui::query_image(std::time::Duration::from_millis(100))
                .unwrap_or(matchmaker::config::ImageProtocol::Halfblocks)
        } else {
            protocol
        };
        Some(to_minus_protocol(resolved))
    } else {
        None
    };

    let pager = Pager::new();
    configure_pager(&pager, cfg);
    if !configure_tty_sink(&pager) {
        return;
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

    let _ = minus::dynamic_paging(pager);

    #[cfg(feature = "image")]
    cancel.store(true, Ordering::Relaxed);
}

#[cfg(all(feature = "pager", feature = "image"))]
const fn to_minus_size(dim: matchmaker_markdown::ImageDimension) -> minus::ImageSize {
    match dim {
        matchmaker_markdown::ImageDimension::Auto => minus::ImageSize::Auto,
        matchmaker_markdown::ImageDimension::Cells(n) => minus::ImageSize::Cells(n),
        matchmaker_markdown::ImageDimension::Percent(p) => minus::ImageSize::Percent(p),
    }
}

#[cfg(all(feature = "pager", feature = "image"))]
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

#[cfg(all(feature = "pager", feature = "image"))]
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
    let path_str = path.to_str()?;
    PreviewImage::decode_path(path_str, PartialImageOptions::default(), 0).ok()
}

#[cfg(all(feature = "pager", feature = "image"))]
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
