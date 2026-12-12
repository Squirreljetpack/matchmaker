//! Ratatui text utils

use std::{borrow::Cow, ops::Range};

use cba::_info;
use ratatui::{
    style::{Color, Modifier, Style, Stylize},
    text::{Line, Span, Text},
};
use unicode_segmentation::UnicodeSegmentation;
use unicode_width::UnicodeWidthStr;

use std::cmp::{max, min};
#[allow(unused)]
pub fn apply_style_at(mut text: Text<'_>, start: usize, len: usize, style: Style) -> Text<'_> {
    let mut global_pos = 0;
    let end = start + len;

    for line in text.lines.iter_mut() {
        let mut new_spans = Vec::new();
        let old_spans = std::mem::take(&mut line.spans);

        for span in old_spans {
            let content = span.content.as_ref();
            let span_chars: Vec<char> = content.chars().collect();
            let span_len = span_chars.len();
            let span_end = global_pos + span_len;

            // Check if the current span overlaps with the [start, end) range
            if global_pos < end && span_end > start {
                // Calculate local overlap boundaries relative to this span
                let local_start = max(0, start as isize - global_pos as isize) as usize;
                let local_end = min(span_len, end - global_pos);

                // 1. Part before the styled range
                if local_start > 0 {
                    new_spans.push(Span::styled(
                        span_chars[0..local_start].iter().collect::<String>(),
                        span.style,
                    ));
                }

                // 2. The styled part (patch the existing style with the new one)
                let styled_part: String = span_chars[local_start..local_end].iter().collect();
                new_spans.push(Span::styled(styled_part, span.style.patch(style)));

                // 3. Part after the styled range
                if local_end < span_len {
                    new_spans.push(Span::styled(
                        span_chars[local_end..span_len].iter().collect::<String>(),
                        span.style,
                    ));
                }
            } else {
                // No overlap, keep the span as is
                new_spans.push(span);
            }

            global_pos += span_len;
        }
        line.spans = new_spans;

        // Ratatui Lines are usually separated by a newline in the buffer.
        // If you treat Text as a continuous string, increment for the '\n'.
        global_pos += 1;
    }

    text
}

use crate::config_types::StyleSetting;

/// Add a prefix span to all lines of the original text, applying the appropriate style.
pub fn prefix_span<'a, 'b: 'a>(
    original: &'a mut Text<'b>,
    prefix: String,
    style: StyleSetting,
    inactive_style: StyleSetting,
    is_current: bool,
) {
    let style = if is_current { style } else { inactive_style };
    let prefix_span = Span::styled(prefix, style);

    for line in original.lines.iter_mut() {
        line.spans.insert(0, prefix_span.clone());
    }
}

/// Clip text to a given number of lines.
/// from_end: take from the end
///
/// Returns: original lines > max_lines
pub fn take_lines<'a, 'b: 'a>(original: &'a mut Text<'b>, max_lines: u16, from_end: bool) -> bool {
    let max = max_lines as usize;
    if original.lines.len() <= max {
        return false;
    }
    let new_lines: Vec<Line> = if from_end {
        original
            .lines
            .iter()
            .rev()
            .take(max)
            .collect::<Vec<_>>()
            .into_iter()
            .rev()
            .cloned()
            .collect()
    } else {
        original.lines.iter().take(max).cloned().collect()
    };
    let style = original.style;
    let alignment = original.alignment;
    *original = Text::from(new_lines);
    original.style = style;
    original.alignment = alignment;
    true
}

pub fn debug_row(row: &[Text<'_>]) {
    #[allow(unused_variables)]
    let cols = row.iter().map(|text| {
        text.lines
            .iter()
            .map(|line| {
                line.spans
                    .iter()
                    .map(|span| span.content.as_ref())
                    .collect::<String>()
            })
            .collect::<Vec<_>>()
            .join("")
    });

    _info!("row": cols.collect::<Vec<_>>().join(" │ "));
}

pub fn wrapped_line_height(line: &Line<'_>, width: u16) -> u16 {
    line.width().div_ceil(width as usize) as u16
}

pub fn wrapping_indicator<'a>() -> Span<'a> {
    Span::raw("↵").fg(Color::DarkGray).dim()
}

pub fn truncation_indicator<'a>() -> Span<'a> {
    Span::styled(" ⋮", Style::default().fg(Color::DarkGray))
}

pub fn hscroll_indicator<'a>() -> Span<'a> {
    Span::styled("…", Style::default().fg(Color::DarkGray))
}

// todo: lowpri: refactor to support configuring the wrapping_indicator
/// Helper to slice Cow strings without forcing an allocation if it's currently Borrowed.
/// Helper to slice Cow strings without forcing an allocation if it's currently Borrowed.
fn slice_cow<'a>(cow: &Cow<'a, str>, start: usize, end: usize) -> Cow<'a, str> {
    match cow {
        Cow::Borrowed(s) => Cow::Borrowed(&s[start..end]),
        Cow::Owned(s) => Cow::Owned(s[start..end].to_owned()),
    }
}

/// Wrap a line if it exceeds max_width, with an indicator as the final line character
/// Any grapheme which doesn't fit in max_width is forced onto a new line.
pub fn wrap_line<'a>(line: Line<'a>, max_width: u16, indicator: &Span<'a>) -> Vec<Line<'a>> {
    if max_width == 0 || line.width() as u16 <= max_width {
        return vec![line];
    }

    let (available_width, show_indicator) = if max_width > indicator.width() as u16 {
        (max_width - indicator.width() as u16, true)
    } else {
        (max_width, false)
    };

    let mut wrapped_lines = Vec::new();
    let mut current_spans = Vec::new();
    let mut current_line_width = 0;

    for span in line.spans {
        let mut slice_start = 0;

        // Using grapheme_indices gives us the byte offset directly
        for (idx, grapheme) in span.content.grapheme_indices(true) {
            let g_width = grapheme.width() as u16;

            // Ignore 0-width graphemes in our width calculations;
            // the slicing logic will naturally bundle them with the preceding characters.
            if g_width == 0 {
                continue;
            }

            // Wrap condition: Exceeds width AND it's not the first grapheme on the line
            // (The `> 0` check safely forces an oversized grapheme onto the line to prevent infinite loops)
            if current_line_width + g_width > available_width && current_line_width > 0 {
                // 1. Flush the progress of the current span up to this byte index
                if idx > slice_start {
                    let cow = slice_cow(&span.content, slice_start, idx);
                    current_spans.push(Span::styled(cow, span.style));
                }

                // 2. Append the wrapping indicator and finalize the line
                if show_indicator {
                    current_spans.push(indicator.clone());
                }
                wrapped_lines.push(Line::from(std::mem::take(&mut current_spans)));

                // 3. Reset states for the new line
                slice_start = idx;
                current_line_width = 0;
            }

            current_line_width += g_width;
        }

        // Flush any remaining text in the span after the loop
        let span_len = span.content.len();
        if span_len > slice_start {
            let cow = slice_cow(&span.content, slice_start, span_len);
            current_spans.push(Span::styled(cow, span.style));
        }
    }

    if !current_spans.is_empty() {
        wrapped_lines.push(Line::from(current_spans));
    }

    wrapped_lines
}

/// Convenience wrapper around line wrapper
pub fn wrap_text<'a>(text: Text<'a>, max_width: u16) -> (Text<'a>, bool) {
    let wrapping_span = wrapping_indicator();

    if max_width == 0 {
        return (text, false);
    }

    let mut new_lines = Vec::new();
    let mut did_wrap_any = false;
    let style = text.style;
    let alignment = text.alignment;

    for line in text.lines {
        let new = wrap_line(line, max_width, &wrapping_span);
        did_wrap_any |= new.len() > 1;
        new_lines.extend(new);
    }

    let mut res = Text::from(new_lines);
    res.style = style;
    res.alignment = alignment;
    (res, did_wrap_any)
}

/// Convert to static text, apply hscroll, then wrap unless `max_width` is
/// zero or [`u16::MAX`].
pub fn wrap_text_static<'a>(
    text: &Text<'a>,
    max_width: u16,
    hscroll_offset: i32,
) -> (Text<'static>, bool) {
    let text = to_static(text, hscroll_offset);

    if max_width == 0 || max_width == u16::MAX {
        return (text, false);
    }

    let wrapping_span = wrapping_indicator();
    let mut new_lines = Vec::new();
    let mut did_wrap_any = false;
    let style = text.style;
    let alignment = text.alignment;

    for line in text.lines {
        let new = wrap_line(line, max_width, &wrapping_span);
        did_wrap_any |= new.len() > 1;
        new_lines.extend(new);
    }

    let mut res = Text::from(new_lines);
    res.style = style;
    res.alignment = alignment;
    (res, did_wrap_any)
}

// Convert `Text` into lines of plain `String`s
// pub fn text_to_lines(text: &Text) -> Vec<String> {
//     text.iter()
//         .map(|spans| {
//             spans
//                 .iter()
//                 .map(|span| span.content.as_ref())
//                 .collect::<String>()
//         })
//         .collect()
// }

// Convert `Text` into a single `String` with newlines
// pub fn text_to_string(text: &Text) -> String {
//     text_to_lines(text).join("\n")
// }

/// Helper function to slice a `ratatui::text::Text` based on global byte indices,
/// assuming lines were virtually joined with a single `\n` (1 byte).
pub fn slice_ratatui_text<'a>(text: &'a Text<'_>, range: Range<usize>) -> Text<'a> {
    if range.start == range.end {
        return Text::default();
    }

    let mut result_lines = Vec::new();
    let mut current_line_spans = Vec::new();

    let mut current_byte_idx = 0;
    let mut started_capturing = false;

    let num_lines = text.lines.len();

    for (line_idx, line) in text.lines.iter().enumerate() {
        for span in &line.spans {
            let span_bytes = span.content.len();
            let span_end = current_byte_idx + span_bytes;

            if span_end > range.start {
                started_capturing = true;

                let overlap_start = current_byte_idx.max(range.start);
                let overlap_end = span_end.min(range.end);

                let local_start = overlap_start - current_byte_idx;
                let local_end = overlap_end - current_byte_idx;

                let sliced_content = &span.content[local_start..local_end];

                current_line_spans.push(Span::styled(sliced_content, span.style));
            }

            current_byte_idx = span_end;

            if current_byte_idx >= range.end {
                break;
            }
        }

        if line_idx < num_lines - 1 {
            if current_byte_idx >= range.start {
                started_capturing = true;
                result_lines.push(Line::from(std::mem::take(&mut current_line_spans)));
            }

            current_byte_idx += 1; // Advance 1 byte for the '\n'

            if current_byte_idx >= range.end {
                started_capturing = false;
                break;
            }
        }
    }

    // 3. Flush remaining
    if started_capturing {
        result_lines.push(Line::from(current_line_spans));
    }

    Text::from(result_lines)
}

/// Cleans a Text object by removing explicit 'Reset' colors and 'Not' modifiers.
/// This allows the Text to properly inherit styles from its parent container.
pub fn scrub_text_styles(text: &mut Text<'_>) {
    for line in &mut text.lines {
        scrub_line_styles(line);
    }
}

/// Cleans a Line by removing explicit 'Reset' colors and 'Not' modifiers.
/// This allows the Line to properly inherit styles from its parent container.
pub fn scrub_line_styles(line: &mut Line<'_>) {
    for span in &mut line.spans {
        // 1. Handle Colors: If it's explicitly Reset, make it None (transparent/inherit)
        if span.style.fg == Some(Color::Reset) {
            span.style.fg = None;
        }
        if span.style.bg == Some(Color::Reset) {
            span.style.bg = None;
        }
        if span.style.underline_color == Some(Color::Reset) {
            span.style.underline_color = None;
        }

        span.style.sub_modifier = Modifier::default();
    }
}

pub fn is_empty(text: &Text<'_>) -> bool {
    text.lines.is_empty()
        || text
            .lines
            .iter()
            .all(|l| l.spans.is_empty() || l.spans.iter().all(|s| s.content.is_empty()))
}

pub fn trim_text_lines(text: &mut Text) {
    let lines = &text.lines;

    // 1. Find indices
    let start = lines.iter().position(|l| !l.spans.is_empty()).unwrap_or(0);
    let end = lines
        .iter()
        .rposition(|l| !l.spans.is_empty())
        .map(|i| i + 1)
        .unwrap_or(0);

    // 2. Modify the Vec in place
    if start < end {
        // Only keep the slice if there is actual content
        text.lines = text.lines[start..end].to_vec();
    } else {
        // Everything was empty or whitespace
        text.lines.clear();
    }
}

/// Expand `placeholder` inside a Line and distribute spaces to reach `target_width`.
pub fn expand_indents<'a>(
    input: Line<'a>,
    placeholder: &str,
    ignored_placeholder: &str,
    target_width: usize,
) -> Line<'a> {
    let mut count = 0;
    let mut base_width = 0;

    // Compute display width excluding placeholders
    for span in &input.spans {
        count += span.content.matches(placeholder).count();
        count += span.content.matches(ignored_placeholder).count();

        // Split on both placeholders
        let tmp = span.content.replace(ignored_placeholder, "");
        for segment in tmp.split(placeholder) {
            base_width += segment.width();
        }
    }

    // No placeholders, return a fully owned version of the original line
    if count == 0 {
        let owned_spans: Vec<Span<'static>> = input
            .spans
            .iter()
            .map(|span| Span::styled(span.content.to_string(), span.style))
            .collect();
        return Line::from(owned_spans);
    }

    // If we exceed or meet the target width, just strip the placeholders
    if base_width >= target_width {
        let new_spans: Vec<Span<'static>> = input
            .spans
            .iter()
            .map(|span| {
                let new_content = span.content.replace(placeholder, "");
                Span::styled(new_content, span.style) // String becomes Cow::Owned
            })
            .collect();
        return Line::from(new_spans);
    }

    let total_spaces = target_width - base_width;
    let per = total_spaces / count;
    let mut remainder = total_spaces % count;

    let mut new_spans = Vec::new();

    for span in input.spans {
        // If this span doesn't have the placeholder, clone it as an owned String
        if !span.content.contains(placeholder) {
            new_spans.push(Span::styled(span.content.to_string(), span.style));
            continue;
        }

        let mut new_content = String::new();
        let mut parts = span.content.split(placeholder).peekable();

        while let Some(part) = parts.next() {
            new_content.push_str(part);

            // Add the distributed spaces if there is a next part
            if parts.peek().is_some() {
                let extra = if remainder > 0 {
                    remainder -= 1;
                    1
                } else {
                    0
                };

                new_content.push_str(&" ".repeat(per + extra));
            }
        }

        // Reconstruct the span with the expanded String content
        new_spans.push(Span::styled(new_content, span.style));
    }

    Line::from(new_spans)
}

// Convert to static lifetime for storage without hscroll.
fn to_static_plain(t: &ratatui::text::Text<'_>) -> ratatui::text::Text<'static> {
    ratatui::text::Text {
        lines: t
            .iter()
            .map(|l| ratatui::text::Line {
                spans: l
                    .spans
                    .iter()
                    .map(|s| ratatui::text::Span {
                        content: std::borrow::Cow::Owned(s.content.clone().into_owned()),
                        style: s.style,
                    })
                    .collect(),
                style: l.style,
                alignment: l.alignment,
            })
            .collect(),
        style: t.style,
        alignment: t.alignment,
    }
}

fn hscroll_line(line: &Line<'_>, offset: usize) -> Line<'static> {
    let mut spans = Vec::new();
    let mut remaining = offset;
    let mut current = String::new();
    let mut current_style = Style::default();
    let mut has_content = false;

    for span in &line.spans {
        for grapheme in span.content.graphemes(true) {
            has_content = true;
            if remaining > 0 {
                remaining -= 1;
                continue;
            }
            if span.style != current_style {
                if !current.is_empty() {
                    spans.push(Span::styled(std::mem::take(&mut current), current_style));
                }
                current_style = span.style;
            }
            current.push_str(grapheme);
        }
    }

    if !current.is_empty() {
        spans.push(Span::styled(current, current_style));
    }
    if offset > 0 && has_content {
        spans.insert(0, hscroll_indicator());
    }

    Line {
        spans,
        style: line.style,
        alignment: line.alignment,
    }
}

/// Convert to static lifetime for storage, applying horizontal scrolling.
pub fn to_static(t: &ratatui::text::Text<'_>, hscroll_offset: i32) -> ratatui::text::Text<'static> {
    if hscroll_offset <= 0 {
        return to_static_plain(t);
    }

    let offset = hscroll_offset as usize;
    ratatui::text::Text {
        lines: t.lines.iter().map(|l| hscroll_line(l, offset)).collect(),
        style: t.style,
        alignment: t.alignment,
    }
}

/// Trim a line from the left so its display width does not exceed `max_width`.
pub fn trim_line_left_to_width<'a>(line: &Line<'a>, max_width: u16) -> Line<'static> {
    let total = line.width() as u16;
    if total <= max_width {
        return Line {
            spans: line
                .spans
                .iter()
                .map(|s| Span {
                    content: Cow::Owned(s.content.clone().into_owned()),
                    style: s.style,
                })
                .collect(),
            style: line.style,
            alignment: line.alignment,
        };
    }

    let mut to_skip = total.saturating_sub(max_width);
    let mut spans = Vec::new();

    for span in &line.spans {
        if to_skip == 0 {
            spans.push(Span {
                content: Cow::Owned(span.content.clone().into_owned()),
                style: span.style,
            });
            continue;
        }

        let mut byte_start = None;
        for (idx, g) in span.content.grapheme_indices(true) {
            if to_skip == 0 {
                byte_start = Some(idx);
                break;
            }
            let w = g.width() as u16;
            if w <= to_skip {
                to_skip -= w;
            } else {
                // Grapheme wider than remaining skip budget; drop it as part of trim.
                to_skip = 0;
                byte_start = Some(idx + g.len());
                break;
            }
        }

        if to_skip == 0 {
            if let Some(start) = byte_start {
                if start < span.content.len() {
                    spans.push(Span {
                        content: Cow::Owned(span.content[start..].to_owned()),
                        style: span.style,
                    });
                }
            } else {
                // Entire span consumed exactly.
            }
        }
        // else: entire span skipped, continue
    }

    Line {
        spans,
        style: line.style,
        alignment: line.alignment,
    }
}

pub fn sanitize_string(s: &str) -> String {
    let mut result = String::with_capacity(s.len());

    for c in s.chars() {
        match c {
            '\t' => result.push_str("    "),
            '\r' => result.push(' '),

            c if c.is_control() && c != '\n' && c != '\x1b' => {
                // drop
            }

            _ => result.push(c),
        }
    }

    result
}
pub fn sanitize_line(line: Line) -> Line {
    let mut out = Vec::new();

    for span in line.spans {
        let mut buf = String::with_capacity(span.content.len());

        for c in span.content.chars() {
            match c {
                '\t' => buf.push_str("    "),
                '\r' => buf.push(' '),

                c if c.is_control() && c != '\n' && c != '\x1b' => {
                    // drop
                }

                _ => buf.push(c),
            }
        }

        if !buf.is_empty() {
            out.push(Span::styled(buf, span.style));
        }
    }

    Line::from(out)
}

pub fn apply_to_lines(text: &mut Text<'_>, transform: impl Fn(Line<'_>) -> Line<'_>) {
    for line in text.lines.iter_mut() {
        let owned_line = std::mem::take(line);
        *line = transform(owned_line);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_to_static_applies_hscroll() {
        let text = Text::from("abcdef");
        assert_eq!(to_static(&text, 0).to_string(), "abcdef");
        assert_eq!(to_static(&text, 2).to_string(), "…cdef");
    }

    #[test]
    fn test_wrap_text_static_hscroll_without_wrapping() {
        let text = Text::from("abcdef");
        let (out, wrapped) = wrap_text_static(&text, u16::MAX, 2);
        assert!(!wrapped);
        assert_eq!(out.to_string(), "…cdef");
    }

    #[test]
    fn test_no_wrap_needed() {
        let text = Text::from(Line::from("abc"));
        let (wrapped_text, wrapped) = wrap_text(text, 10);
        assert!(!wrapped);
        assert_eq!(wrapped_text.lines.len(), 1);
        assert_eq!(wrapped_text.lines[0].spans[0].content, "abc");
    }

    #[test]
    fn test_simple_wrap() {
        let text = Text::from(Line::from("abcdef"));
        let (wrapped_text, wrapped) = wrap_text(text, 4);
        assert!(wrapped);
        assert_eq!(wrapped_text.lines.len(), 2);
        assert_eq!(wrapped_text.lines[0].spans.last().unwrap().content, "↵");
    }

    #[test]
    fn test_multiline_input_preserved() {
        let text = Text::from(vec![Line::from("abc"), Line::from("defghij")]);
        let (wrapped_text, wrapped) = wrap_text(text, 5);
        assert!(wrapped);
        assert_eq!(wrapped_text.lines.len(), 3);
        assert_eq!(wrapped_text.lines[0].spans[0].content, "abc");
    }

    #[test]
    fn test_handles_empty_line() {
        let text = Text::from(vec![Line::from(""), Line::from("abc")]);
        let (wrapped_text, wrapped) = wrap_text(text, 3);
        assert!(!wrapped);
        assert_eq!(wrapped_text.lines.len(), 2);
        assert!(wrapped_text.lines[0].spans.is_empty());
    }

    #[test]
    fn test_unicode_emoji_width() {
        let text = Text::from(Line::from("🙂🙂🙂"));
        let (wrapped_text, wrapped) = wrap_text(text, 4); // each emoji width=2
        assert!(wrapped);
        assert!(wrapped_text.lines.len() > 1);
    }

    use ratatui::style::{Color, Style};
    use ratatui::text::{Line, Span, Text};

    #[test]
    fn test_apply_style_multiline_partial_spans() {
        // Construct a Text with 3 lines, each with multiple spans
        let text = Text::from_iter([
            // 12
            Line::from(vec![
                Span::raw("Hello".to_string()),
                Span::styled(", ".to_string(), Style::default().fg(Color::Green)),
                Span::raw("world".to_string()),
            ]),
            // 14
            Line::from(vec![
                Span::raw("This ".to_string()),
                Span::styled("is ".to_string(), Style::default().bg(Color::Yellow)),
                Span::raw("line 2".to_string()),
            ]),
            Line::from(vec![
                Span::raw("Line ".to_string()),
                Span::styled("three".to_string(), Style::default().fg(Color::Cyan)),
                Span::raw(" ends here".to_string()),
            ]),
        ]);

        // Apply a red style from line 1 to the first 2 (3 + 27 - (26 + 2)) chars of line 3.
        let styled_text = apply_style_at(text, 3, 27, Style::default().fg(Color::Red));

        // Build the expected spans manually
        let expected_spans = [
            // Line 1
            vec![
                Span::raw("Hel".to_string()),
                Span::styled("lo".to_string(), Style::default().fg(Color::Red)),
                Span::styled(", ".to_string(), Style::default().fg(Color::Red)),
                Span::styled("world".to_string(), Style::default().fg(Color::Red)), // continues styled into next span
            ],
            // Line 2
            vec![
                Span::styled("This ".to_string(), Style::default().fg(Color::Red)),
                Span::styled(
                    "is ".to_string(),
                    Style::default().bg(Color::Yellow).fg(Color::Red), //merge
                ),
                Span::styled("line 2".to_string(), Style::default().fg(Color::Red)),
            ],
            // Line 3
            vec![
                Span::styled("Li".to_string(), Style::default().fg(Color::Red)),
                Span::styled("ne ".to_string(), Style::default()),
                Span::styled("three".to_string(), Style::default().fg(Color::Cyan)),
                Span::raw(" ends here".to_string()),
            ],
        ];

        assert_eq!(styled_text, Text::from_iter(expected_spans));
    }

    // ------------------------------------------------------------------------
    // Helper to generate a multi-styled, multi-line Ratatui Text object.
    // Equivalent string when joined with \n: "Hello World\nRust🦀"
    // Byte offsets:
    // "Hello " (6) + "World" (5) = 11 bytes.
    // "\n" = 1 byte.
    // "Rust🦀" (4 + 4) = 8 bytes.
    // Total = 20 bytes.
    fn sample_text() -> Text<'static> {
        Text::from(vec![
            Line::from(vec![
                Span::styled("Hello ", Style::default().fg(Color::Red)),
                Span::styled("World", Style::default().fg(Color::Blue)),
            ]),
            Line::from(vec![Span::styled(
                "Rust🦀",
                Style::default().fg(Color::Green),
            )]),
        ])
    }

    #[test]
    fn test_slice_exact_span_boundary() {
        let text = sample_text();
        let sliced = slice_ratatui_text(&text, 0..6);

        let expected = Text::from(vec![Line::from(vec![Span::styled(
            "Hello ",
            Style::default().fg(Color::Red),
        )])]);
        assert_eq!(sliced, expected);
    }

    #[test]
    fn test_slice_across_spans() {
        let text = sample_text();
        // Slice "lo Wo"
        let sliced = slice_ratatui_text(&text, 3..9);

        let expected = Text::from(vec![Line::from(vec![
            Span::styled("lo ", Style::default().fg(Color::Red)),
            Span::styled("Wor", Style::default().fg(Color::Blue)),
        ])]);
        assert_eq!(sliced, expected);
    }

    #[test]
    fn test_slice_across_newline() {
        let text = sample_text();
        // Slice "World\nRus" -> byte indices 6 to 15
        let sliced = slice_ratatui_text(&text, 6..15);

        let expected = Text::from(vec![
            Line::from(vec![Span::styled(
                "World",
                Style::default().fg(Color::Blue),
            )]),
            Line::from(vec![Span::styled("Rus", Style::default().fg(Color::Green))]),
        ]);
        assert_eq!(sliced, expected);
    }

    #[test]
    fn test_slice_multi_byte_emoji() {
        let text = sample_text();
        // Slice just the crab emoji. "Rust" is 4 bytes, so emoji starts at index 12 + 4 = 16.
        // Emoji is 4 bytes, so it ends at 20.
        let sliced = slice_ratatui_text(&text, 16..20);

        let expected = Text::from(vec![Line::from(vec![Span::styled(
            "🦀",
            Style::default().fg(Color::Green),
        )])]);
        assert_eq!(sliced, expected);
    }

    #[test]
    fn test_slice_empty_range() {
        let text = sample_text();
        let sliced = slice_ratatui_text(&text, 5..5);
        assert_eq!(sliced, Text::default());
    }

    #[test]
    fn test_ansi_spaces() {
        use ansi_to_tui::IntoText;
        let s = "no\x1b[31mtes\x1b[0m";
        let text = s.as_bytes().into_text().unwrap();
        let plain = text.to_string();
        assert_eq!(plain, "notes");

        // slice 0..5
        let sliced = slice_ratatui_text(&text, 0..5);
        assert_eq!(sliced.to_string(), "notes");
        assert_eq!(sliced.lines[0].spans.len(), 2);
        assert_eq!(sliced.lines[0].spans[0].content, "no");
        assert_eq!(sliced.lines[0].spans[1].content, "tes");
    }

    #[test]
    fn test_wrap_line_narrow_width_one() {
        let line = Line::from("files");
        let indicator = wrapping_indicator();
        let wrapped = wrap_line(line, 1, &indicator);
        assert_eq!(wrapped.len(), 5);
        assert_eq!(wrapped[0].to_string(), "f");
        assert_eq!(wrapped[1].to_string(), "i");
        assert_eq!(wrapped[2].to_string(), "l");
        assert_eq!(wrapped[3].to_string(), "e");
        assert_eq!(wrapped[4].to_string(), "s");
    }

    #[test]
    fn test_is_empty() {
        assert!(is_empty(&Text::default()));
        assert!(is_empty(&Text::raw("")));
        assert!(is_empty(&Text::from(vec![Line::from(vec![Span::raw("")])])));
        assert!(!is_empty(&Text::raw("hello")));
    }
}
