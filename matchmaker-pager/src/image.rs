//! Standalone image viewer for `mm image`, and the `<MM_IMAGE>` header it
//! emits when stdout is redirected.

use std::{io::Write, path::Path, process::exit};

use matchmaker::config::ImageProtocol;

use crate::{EXIT_NO_IMAGE_SUPPORT, config::PagerConfig};

#[cfg(feature = "minus")]
use std::time::Duration;

/// Handle `--image PATH [OPTIONS...]`.
///
/// On a terminal the image is displayed in the interactive pager (builds with
/// the `minus` and `image` features); when that is not possible the command
/// exits silently with [`EXIT_NO_IMAGE_SUPPORT`].
///
/// When stdout is redirected the output is an `<MM_IMAGE>` token whose header
/// carries `OPTIONS` when matchmaker can decode the image itself, otherwise it
/// exits silently with [`EXIT_NO_IMAGE_SUPPORT`].
///
/// `options` are the positional arguments that followed the path, written as
/// `<MM_IMAGE>` header options (`hfit=fill:16 vfit=crop zoom=1.5`). The ones the
/// viewer understands are applied; the rest are dropped.
///
/// `protocol` and `cfg` are the configured image protocol and pager settings.
pub fn handle_image(
    path: &Path,
    options: &[String],
    protocol: ImageProtocol,
    cfg: &PagerConfig,
) -> ! {
    if atty::is(atty::Stream::Stdout) {
        // A terminal can draw the image itself, so there is nothing to print.
        #[cfg(feature = "minus")]
        if show_image(path, options, protocol, cfg) {
            exit(0);
        }
        #[cfg(not(feature = "minus"))]
        let _ = (protocol, cfg);
        exit(EXIT_NO_IMAGE_SUPPORT);
    }

    if path.is_file() {
        let header_options = options.join(" ");
        if let Some(header) = matchmaker::preview::image::path_header(path, Some(&header_options)) {
            let mut stdout = std::io::stdout();
            let _ = write!(stdout, "{header}");
            let _ = stdout.flush();
            exit(0);
        }
    }

    exit(EXIT_NO_IMAGE_SUPPORT);
}

/// Show `path` in the interactive pager, starting in image focus.
///
/// Returns `false` when nothing can be shown: the path is not a file, this build
/// has no decoder for it, images are switched off in the configuration, or no
/// interactive TTY sink is available.
#[cfg(feature = "minus")]
pub(crate) fn show_image(
    path: &Path,
    options: &[String],
    protocol: ImageProtocol,
    cfg: &PagerConfig,
) -> bool {
    try_show_image(path, options, protocol, cfg) == Ok(true)
}

/// Like [`show_image`], distinguishing an unusable file/protocol (`Err(())`,
/// caller may fall through to text) from a failed interactive TTY (`Ok(false)`).
#[cfg(feature = "minus")]
pub(crate) fn try_show_image(
    path: &Path,
    options: &[String],
    protocol: ImageProtocol,
    cfg: &PagerConfig,
) -> Result<bool, ()> {
    use matchmaker::config::PartialImageOptions;
    use matchmaker::preview::image::PreviewImage;

    if !path.is_file() || protocol == ImageProtocol::None {
        return Err(());
    }
    let Ok(image) = PreviewImage::decode_path(path, PartialImageOptions::default(), 0) else {
        return Err(());
    };

    Ok(minus_image(
        cli_image((*image.data).clone(), options),
        protocol,
        cfg,
    ))
}

/// The `minus` graphics backend equivalent to the configured protocol.
///
/// `minus` has no detection mode, so [`ImageProtocol::Auto`] and
/// [`ImageProtocol::None`] fall back to the universally supported halfblocks;
/// callers resolve `Auto` first and skip `None`.
#[cfg(feature = "minus")]
pub const fn to_minus_protocol(protocol: ImageProtocol) -> minus::ImageProtocol {
    use matchmaker::config::ImageProtocol as P;
    match protocol {
        P::Sixel => minus::ImageProtocol::Sixel,
        P::Kitty => minus::ImageProtocol::Kitty,
        P::Iterm2 => minus::ImageProtocol::Iterm2,
        P::Halfblocks | P::Auto | P::None => minus::ImageProtocol::Halfblocks,
    }
}

/// The `minus` graphics backend for a configured protocol, or `None` when
/// images are disabled. [`ImageProtocol::Auto`] is resolved by probing the
/// terminal once, falling back to halfblocks.
#[cfg(feature = "minus")]
pub fn resolve_minus_protocol(protocol: ImageProtocol) -> Option<minus::ImageProtocol> {
    match protocol {
        ImageProtocol::None => None,
        ImageProtocol::Auto => Some(to_minus_protocol(
            matchmaker::tui::query_image(Duration::from_millis(100))
                .unwrap_or(ImageProtocol::Halfblocks),
        )),
        resolved => Some(to_minus_protocol(resolved)),
    }
}

/// Show a single image fullscreen in `minus`, focused so the image keys act on
/// it immediately: a basic image viewer.
///
/// Returns `false` for [`ImageProtocol::None`] or when no interactive TTY sink
/// is available.
#[cfg(feature = "minus")]
pub fn minus_image(image: minus::Image, protocol: ImageProtocol, cfg: &PagerConfig) -> bool {
    use minus::LineNumbers;

    let Some(protocol) = resolve_minus_protocol(protocol) else {
        return false;
    };

    let pager = minus::Pager::new();
    crate::core::configure_pager_with(&pager, cfg, true, crate::core::default_copy_fn());
    if !crate::core::configure_tty_sink(&pager) {
        return false;
    }
    let _ = pager.set_image_protocol(protocol);
    // The page holds one image and nothing else: line numbers only shift it,
    // and wrapping would stop a zoomed image from being panned horizontally.
    let _ = pager.set_line_numbers(LineNumbers::Disabled);
    let _ = pager.horizontal_scroll(true);
    let _ = pager.set_text(" ");
    let _ = pager.replace_with_image(0..1, image);
    let _ = pager.set_image_focus(true);
    minus::dynamic_paging(pager).is_ok()
}

/// The `minus` image for `data` with the `<MM_IMAGE>` header `options`
/// (`hfit=fill:16 vfit=crop zoom=1.5`) applied. Options with no `minus`
/// counterpart (`filter`, `scroll`, `header_lines`) are ignored.
#[cfg(feature = "minus")]
fn cli_image(data: minus::DynamicImage, options: &[String]) -> minus::Image {
    let mut image = minus::Image::new(data);
    for option in options {
        let Some((key, value)) = option.split_once('=') else {
            continue;
        };
        match key {
            "hfit" => image = image.with_width(fit_size(value)),
            "vfit" => image = image.with_height(fit_size(value)),
            "zoom" => {
                if let Some(zoom) = parse_zoom(value) {
                    image = image.with_zoom(zoom);
                }
            }
            _ => {}
        }
    }
    image
}

/// The `minus` size for one axis from a `<MM_IMAGE>` fit value: `contain` and
/// `fill` optionally name a cell count (`fill:16`). `fill` without a count
/// takes the whole viewport extent on its axis rather than shrinking the image
/// to fit inside it; anything else fits automatically, since `minus` has no
/// cropping.
#[cfg(feature = "minus")]
fn fit_size(value: &str) -> minus::ImageSize {
    let (fit, cells) = value
        .split_once(':')
        .map_or((value, None), |(fit, cells)| (fit, cells.parse().ok()));
    match (fit, cells) {
        ("contain" | "fill", Some(cells)) if cells > 0 => minus::ImageSize::Cells(cells),
        ("fill", None | Some(0)) => minus::ImageSize::Percent(100),
        _ => minus::ImageSize::Auto,
    }
}

/// The magnification from a `<MM_IMAGE>` `zoom` value, if it is one (`1.0` or
/// more).
#[cfg(feature = "minus")]
fn parse_zoom(value: &str) -> Option<f32> {
    value
        .parse::<f32>()
        .ok()
        .filter(|zoom| zoom.is_finite() && *zoom >= 1.0)
}

#[cfg(all(test, feature = "minus"))]
mod tests {
    use super::*;

    #[test]
    fn to_minus_protocol_maps_every_protocol() {
        assert_eq!(
            to_minus_protocol(ImageProtocol::Sixel),
            minus::ImageProtocol::Sixel
        );
        assert_eq!(
            to_minus_protocol(ImageProtocol::Kitty),
            minus::ImageProtocol::Kitty
        );
        assert_eq!(
            to_minus_protocol(ImageProtocol::Iterm2),
            minus::ImageProtocol::Iterm2
        );
        assert_eq!(
            to_minus_protocol(ImageProtocol::Halfblocks),
            minus::ImageProtocol::Halfblocks
        );
    }

    #[test]
    fn to_minus_protocol_falls_back_to_halfblocks() {
        assert_eq!(
            to_minus_protocol(ImageProtocol::Auto),
            minus::ImageProtocol::Halfblocks
        );
        assert_eq!(
            to_minus_protocol(ImageProtocol::None),
            minus::ImageProtocol::Halfblocks
        );
    }

    #[test]
    fn fit_size_maps_fit_values() {
        use minus::ImageSize;
        assert_eq!(fit_size("contain"), ImageSize::Auto);
        assert_eq!(fit_size("contain:0"), ImageSize::Auto);
        assert_eq!(fit_size("contain:16"), ImageSize::Cells(16));
        assert_eq!(fit_size("fill"), ImageSize::Percent(100));
        assert_eq!(fit_size("fill:0"), ImageSize::Percent(100));
        assert_eq!(fit_size("fill:16"), ImageSize::Cells(16));
        assert_eq!(fit_size("crop"), ImageSize::Auto);
        assert_eq!(fit_size("crop:4"), ImageSize::Auto);
        assert_eq!(fit_size("bogus:4"), ImageSize::Auto);
        assert_eq!(fit_size("fill:much"), ImageSize::Percent(100));
    }

    #[test]
    fn parse_zoom_accepts_magnifications() {
        assert_eq!(parse_zoom("1.5"), Some(1.5));
        assert_eq!(parse_zoom("1"), Some(1.0));
        assert_eq!(parse_zoom("0.5"), None);
        assert_eq!(parse_zoom("inf"), None);
        assert_eq!(parse_zoom("nan"), None);
        assert_eq!(parse_zoom(""), None);
    }
}
