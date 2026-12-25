//! Standalone image viewer for `mm image`, and the `<MM_IMAGE>` header it
//! emits when stdout is redirected.

use std::io::IsTerminal;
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
    if std::io::stdout().is_terminal() {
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

#[cfg(all(feature = "minus", feature = "image"))]
mod preview_pager {
    use std::{
        ops::Range,
        process::{Child, ChildStdout},
    };

    use log::error;
    use matchmaker::{
        Apply as _,
        config::{ImageFit, ImageOptions},
        preview::image::HeaderParser,
    };

    use super::resolve_minus_protocol;
    use crate::core::minus_stream_child;

    /// Stream `stdout` into `minus`, rendering a leading `<MM_IMAGE>` preview
    /// image inline after `header_lines` lines of text.
    pub fn minus_page_preview(
        stdout: ChildStdout,
        child: Child,
        cfg: &crate::config::PagerConfig,
        options: &ImageOptions,
    ) {
        // Resolve the graphics protocol before `minus_stream_child` starts
        // `dynamic_paging`, so `Auto` terminal probing never races with `minus`
        // reading `/dev/tty`. Disabled images fall back to plain text paging.
        let Some(protocol) = (std::env::var("PG_IMAGE").as_deref() != Ok("false"))
            .then(|| resolve_minus_protocol(options.protocol))
            .flatten()
        else {
            crate::core::minus_page(stdout, child, cfg);
            return;
        };

        let mut feed = PreviewFeed::new(options.clone(), protocol);
        minus_stream_child(stdout, child, cfg, |pager, chunk| {
            let mut sink = PagerSink(pager);
            match chunk {
                Some(chunk) => feed.feed(&mut sink, chunk),
                None => {
                    feed.finish(&mut sink);
                    true
                }
            }
        });
    }

    trait PreviewSink {
        fn push_str(&mut self, text: &str) -> bool;
        fn set_image_protocol(&mut self, protocol: minus::ImageProtocol);
        fn set_image_focus(&mut self, focus: bool);
        fn replace_with_image(&mut self, range: Range<usize>, image: minus::Image) -> bool;
    }

    struct PagerSink<'a>(&'a minus::Pager);

    impl PreviewSink for PagerSink<'_> {
        fn push_str(&mut self, text: &str) -> bool {
            self.0.push_str(text).is_ok()
        }

        fn set_image_protocol(&mut self, protocol: minus::ImageProtocol) {
            let _ = self.0.set_image_protocol(protocol);
        }

        fn set_image_focus(&mut self, focus: bool) {
            let _ = self.0.set_image_focus(focus);
        }

        fn replace_with_image(&mut self, range: Range<usize>, image: minus::Image) -> bool {
            self.0.replace_with_image(range, image).is_ok()
        }
    }

    struct PreviewFeed {
        parser: HeaderParser,
        options: ImageOptions,
        protocol: minus::ImageProtocol,
        text: Vec<u8>,
        pushed_bytes: usize,
        last_byte_was_newline: bool,
        has_text: bool,
        image_placed: bool,
        newlines: usize,
        pending: Option<minus::Image>,
        id: usize,
    }

    impl PreviewFeed {
        fn new(options: ImageOptions, protocol: minus::ImageProtocol) -> Self {
            Self {
                parser: HeaderParser::new(true),
                options,
                protocol,
                text: Vec::new(),
                pushed_bytes: 0,
                last_byte_was_newline: false,
                has_text: false,
                image_placed: false,
                newlines: 0,
                pending: None,
                id: 0,
            }
        }

        fn feed(&mut self, sink: &mut impl PreviewSink, chunk: &[u8]) -> bool {
            self.parser.feed(chunk, &mut self.text);
            let collecting = match &self.parser {
                HeaderParser::Sniffing => true,
                HeaderParser::Path { remaining, .. } | HeaderParser::Inline { remaining, .. } => {
                    *remaining > 0
                }
                HeaderParser::Text => false,
            };
            if collecting {
                return true;
            }

            if !matches!(&self.parser, HeaderParser::Text) {
                let id = self.id;
                self.id += 1;
                match self.parser.decode(id) {
                    Some(Ok(image)) => {
                        sink.set_image_protocol(self.protocol);
                        self.options.apply(image.options);
                        self.pending = Some(to_minus_image((*image.data).clone(), &self.options));
                    }
                    Some(Err(e)) => error!("failed to decode <MM_IMAGE> in ShowPreview: {e}"),
                    None => {}
                }
            }

            self.flush(sink)
        }

        fn push_chunk(&mut self, sink: &mut impl PreviewSink, text: &str) -> bool {
            if text.is_empty() {
                return true;
            }
            if !sink.push_str(text) {
                return false;
            }
            self.pushed_bytes += text.len();
            self.last_byte_was_newline = text.ends_with('\n');
            true
        }

        // `minus` strips `\n` when splitting `orig_text` into lines, so image
        // replacements must target a real non-newline character (`" "`) on its
        // own line rather than a `\n` byte.
        fn place_pending_line(&mut self, sink: &mut impl PreviewSink) -> bool {
            let Some(image) = self.pending.take() else {
                return true;
            };
            let marker = self.pushed_bytes;
            if !self.push_chunk(sink, " \n") || !sink.replace_with_image(marker..marker + 1, image)
            {
                return false;
            }
            self.image_placed = true;
            true
        }

        fn flush(&mut self, sink: &mut impl PreviewSink) -> bool {
            if self.pending.is_some()
                && self.options.header_lines == 0
                && !self.place_pending_line(sink)
            {
                return false;
            }

            if self.text.is_empty() {
                return true;
            }

            self.has_text = true;
            let text = String::from_utf8_lossy(&self.text).into_owned();
            self.text.clear();

            if self.pending.is_some() {
                let wanted = (self.options.header_lines as usize).saturating_sub(self.newlines);
                if let Some(offset) = nth_newline(&text, wanted) {
                    let (head, tail) = text.split_at(offset + 1);
                    if !self.push_chunk(sink, head) || !self.place_pending_line(sink) {
                        return false;
                    }
                    return self.push_chunk(sink, tail);
                }
                self.newlines += text.bytes().filter(|byte| *byte == b'\n').count();
            }

            self.push_chunk(sink, &text)
        }

        fn finish(&mut self, sink: &mut impl PreviewSink) {
            let incomplete_header =
                !matches!(&self.parser, HeaderParser::Sniffing | HeaderParser::Text)
                    || !self.text.is_empty();

            if !self.flush(sink) {
                return;
            }
            if incomplete_header && let Some(Err(e)) = self.parser.decode(self.id) {
                error!("incomplete <MM_IMAGE> in ShowPreview: {e}");
            }
            if let Some(image) = self.pending.take() {
                let (placeholder, offset) = if self.pushed_bytes == 0 || self.last_byte_was_newline
                {
                    (" ", 0)
                } else {
                    ("\n ", 1)
                };
                let marker = self.pushed_bytes + offset;
                if self.push_chunk(sink, placeholder)
                    && sink.replace_with_image(marker..marker + 1, image)
                {
                    self.image_placed = true;
                }
            }
            if self.image_placed && !self.has_text {
                sink.set_image_focus(true);
            }
        }
    }

    fn to_minus_image(data: minus::DynamicImage, options: &ImageOptions) -> minus::Image {
        let mut image = minus::Image::new(data).with_size(
            fit_to_size(options.horizontal_fit),
            fit_to_size(options.vertical_fit),
        );
        if options.zoom.is_finite() && options.zoom > 1.0 {
            image = image.with_zoom(options.zoom);
        }
        image
    }

    fn fit_to_size(fit: ImageFit) -> minus::ImageSize {
        match fit {
            ImageFit::Contain(cells) if cells > 0 => minus::ImageSize::Cells(cells),
            ImageFit::Fill(cells) if cells > 0 => minus::ImageSize::Cells(cells),
            ImageFit::Fill(_) => minus::ImageSize::Percent(100),
            ImageFit::Contain(_) | ImageFit::Crop => minus::ImageSize::Auto,
        }
    }

    fn nth_newline(text: &str, target: usize) -> Option<usize> {
        if target == 0 {
            return None;
        }
        let mut seen = 0;
        for (offset, byte) in text.bytes().enumerate() {
            if byte == b'\n' {
                seen += 1;
                if seen == target {
                    return Some(offset);
                }
            }
        }
        None
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[derive(Default)]
        struct MockSink {
            text: String,
            protocol: Option<minus::ImageProtocol>,
            focused: bool,
            replacements: Vec<(Range<usize>, minus::Image)>,
        }

        impl PreviewSink for MockSink {
            fn push_str(&mut self, text: &str) -> bool {
                self.text.push_str(text);
                true
            }

            fn set_image_protocol(&mut self, protocol: minus::ImageProtocol) {
                self.protocol = Some(protocol);
            }

            fn set_image_focus(&mut self, focus: bool) {
                self.focused = focus;
            }

            fn replace_with_image(&mut self, range: Range<usize>, image: minus::Image) -> bool {
                self.replacements.push((range, image));
                true
            }
        }

        // Minimal valid 1x1 RGBA PNG (contains `\r\n\x1a\n` in its header).
        const PNG_1X1: &[u8] = &[
            0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a, 0x00, 0x00, 0x00, 0x0d, 0x49, 0x48,
            0x44, 0x52, 0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0x08, 0x06, 0x00, 0x00,
            0x00, 0x1f, 0x15, 0xc4, 0x89, 0x00, 0x00, 0x00, 0x0b, 0x49, 0x44, 0x41, 0x54, 0x78,
            0x9c, 0x63, 0xf8, 0x0f, 0x04, 0x00, 0x09, 0xfb, 0x03, 0xfd, 0xfb, 0x5e, 0x6b, 0x2b,
            0x00, 0x00, 0x00, 0x00, 0x49, 0x45, 0x4e, 0x44, 0xae, 0x42, 0x60, 0x82,
        ];

        fn run_stream(chunks: &[&[u8]], options: ImageOptions) -> MockSink {
            let mut sink = MockSink::default();
            let mut feed = PreviewFeed::new(options, minus::ImageProtocol::Kitty);
            for chunk in chunks {
                assert!(feed.feed(&mut sink, chunk));
            }
            feed.finish(&mut sink);
            sink
        }

        #[test]
        fn image_only_stream_renders_non_empty_placeholder_immediately() {
            let header = format!(
                "\x1e<MM_IMAGE/png:{}> hfit=contain vfit=contain\n",
                PNG_1X1.len()
            );
            let mut sink = MockSink::default();
            let mut feed = PreviewFeed::new(ImageOptions::default(), minus::ImageProtocol::Kitty);

            assert!(feed.feed(&mut sink, header.as_bytes()));
            assert!(sink.replacements.is_empty());

            // Split across the embedded `\n` in the PNG signature, with no trailing text.
            assert!(feed.feed(&mut sink, &PNG_1X1[..8]));
            assert!(sink.replacements.is_empty());
            assert!(feed.feed(&mut sink, &PNG_1X1[8..]));

            assert_eq!(sink.protocol, Some(minus::ImageProtocol::Kitty));
            assert_eq!(sink.replacements.len(), 1);
            let range = sink.replacements[0].0.clone();
            assert_eq!(&sink.text[range], " ");
            assert_eq!(sink.text.lines().collect::<Vec<_>>(), vec![" "]);

            feed.finish(&mut sink);
            assert_eq!(sink.replacements.len(), 1);
            assert!(sink.focused);
        }

        #[test]
        fn header_lines_places_placeholder_line_after_nth_newline() {
            let header = format!(
                "\x1e<MM_IMAGE/png:{}> header_lines=4 hfit=fill:20 vfit=contain zoom=1.5\n",
                PNG_1X1.len()
            );
            let mut payload = header.into_bytes();
            payload.extend_from_slice(PNG_1X1);
            payload.extend_from_slice(
                b"\x1b[31mline 1\x1b[0m\r\nline 2\nline 3\r\nline 4\nrest 1\nrest 2\n",
            );

            // Feed in chunks split on `\n` (matching `read_until(b'\n')`).
            let chunks: Vec<&[u8]> = payload.split_inclusive(|b| *b == b'\n').collect();
            let sink = run_stream(&chunks, ImageOptions::default());

            assert!(!sink.focused);
            assert_eq!(sink.replacements.len(), 1);
            let (range, image) = &sink.replacements[0];
            assert_eq!(&sink.text[range.clone()], " ");
            assert_eq!(image.width, minus::ImageSize::Cells(20));
            assert_eq!(image.height, minus::ImageSize::Auto);
            assert_eq!(image.zoom, 1.5);
            assert_eq!(
                sink.text.lines().collect::<Vec<_>>(),
                vec![
                    "\x1b[31mline 1\x1b[0m",
                    "line 2",
                    "line 3",
                    "line 4",
                    " ",
                    "rest 1",
                    "rest 2",
                ]
            );
        }

        #[test]
        fn eof_with_fewer_than_header_lines_places_image_after_text() {
            let header = format!("\x1e<MM_IMAGE/png:{}> header_lines=4\n", PNG_1X1.len());
            let mut payload = header.into_bytes();
            payload.extend_from_slice(PNG_1X1);
            payload.extend_from_slice(b"line 1\nline 2");

            let chunks: Vec<&[u8]> = payload.split_inclusive(|b| *b == b'\n').collect();
            let sink = run_stream(&chunks, ImageOptions::default());

            assert!(!sink.focused);
            assert_eq!(sink.replacements.len(), 1);
            let range = sink.replacements[0].0.clone();
            assert_eq!(&sink.text[range], " ");
            assert_eq!(
                sink.text.lines().collect::<Vec<_>>(),
                vec!["line 1", "line 2", " "]
            );
        }

        #[test]
        fn failed_decode_falls_through_to_text_without_control_bytes() {
            let chunks: Vec<&[u8]> = vec![b"\x1e<MM_IMAGE/png:3>\n", b"abc", b"line after\n"];
            let sink = run_stream(&chunks, ImageOptions::default());

            // The declared bytes are consumed by the failed decode; the header
            // and payload never reach the pager as text.
            assert_eq!(sink.text, "line after\n");
            assert!(sink.replacements.is_empty());
            assert_eq!(
                sink.protocol, None,
                "no image renders, so no protocol is set"
            );
        }

        #[test]
        fn fit_to_size_maps_image_fit() {
            assert_eq!(fit_to_size(ImageFit::Contain(0)), minus::ImageSize::Auto);
            assert_eq!(
                fit_to_size(ImageFit::Contain(16)),
                minus::ImageSize::Cells(16)
            );
            assert_eq!(
                fit_to_size(ImageFit::Fill(0)),
                minus::ImageSize::Percent(100)
            );
            assert_eq!(fit_to_size(ImageFit::Fill(16)), minus::ImageSize::Cells(16));
            assert_eq!(fit_to_size(ImageFit::Crop), minus::ImageSize::Auto);
        }
    }
}

#[cfg(all(feature = "minus", feature = "image"))]
pub use preview_pager::minus_page_preview;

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
