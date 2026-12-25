//! CommonMark terminal renderer producing styled ANSI output and exact
//! image byte-range metadata.

pub mod ext;
pub mod ir;
pub mod renderer;
mod table;
pub mod theme;

#[cfg(feature = "mermaid")]
pub use ext::MermaidHandler;
pub use ext::{CodeBlockHandler, DefaultImagePlaceholder, ImagePlaceholderFormatter};
pub use ir::DocumentIr;
pub use renderer::{RenderOptions, Renderer, TableOverflow};
pub use theme::{Color, Modifiers, Style, Theme, ThemeVariant};

/// Sizing constraint for an image axis parsed from markdown metadata.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub enum ImageDimension {
    #[default]
    Auto,
    Cells(u16),
    Percent(u8),
}

/// An image occurrence emitted into a [`RenderedDocument`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RenderedImage {
    /// UTF-8 byte range inside `RenderedDocument::ansi`.
    pub byte_range: std::ops::Range<usize>,
    /// 0-based line index inside the rendered document.
    pub line_index: usize,
    pub alt: String,
    pub target: String,
    pub title: Option<String>,
    pub width: ImageDimension,
    pub height: ImageDimension,
}

/// Output of rendering a markdown document.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RenderedDocument {
    pub ansi: String,
    pub images: Vec<RenderedImage>,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn render(md: &str, width: Option<usize>, wrap_prose: bool) -> RenderedDocument {
        Renderer::new(Theme::default()).render(
            md,
            &RenderOptions {
                width,
                wrap_prose,
                ..RenderOptions::default()
            },
        )
    }

    /// Strip SGR sequences so tests can assert on visible layout.
    fn plain(ansi: &str) -> String {
        let mut out = String::new();
        let mut chars = ansi.chars();
        while let Some(c) = chars.next() {
            if c == '\x1b' {
                for c in chars.by_ref() {
                    if c == 'm' {
                        break;
                    }
                }
            } else {
                out.push(c);
            }
        }
        out
    }

    #[test]
    fn headings_use_theme_levels_with_blank_spacing() {
        let doc = render("# one\n\n## two\n\n### three\n", None, false);
        let lines: Vec<&str> = doc.ansi.lines().collect();
        assert_eq!(lines.len(), 5);
        // H1 is bold+underlined, H2 is bold, H3 only carries colour.
        assert!(lines[0].contains("\x1b[1;4;"), "{:?}", lines[0]);
        assert!(lines[2].contains("\x1b[1;"), "{:?}", lines[2]);
        assert!(!lines[2].contains("\x1b[1;4;"), "{:?}", lines[2]);
        assert!(lines[4].starts_with("\x1b[38;5;"), "{:?}", lines[4]);
        assert_eq!(plain(lines[1]), "");
        assert_eq!(plain(lines[3]), "");
    }

    #[test]
    fn lists_render_markers_continuation_indent_and_task_state() {
        let md = "- one\n  continued\n- two\n\n3. three\n\n- [x] done\n- [ ] todo\n";
        let lines: Vec<String> = render(md, None, false).ansi.lines().map(plain).collect();
        assert_eq!(
            lines,
            [
                "• one",
                "  continued",
                "• two",
                "",
                "3. three",
                "",
                "• ☑ done",
                "• ☐ todo",
            ]
        );
    }

    #[test]
    fn nested_lists_indent_by_marker_depth() {
        let md = "- a\n  - b\n    - c\n";
        let lines: Vec<String> = render(md, None, false).ansi.lines().map(plain).collect();
        assert_eq!(lines, ["• a", "  ◦ b", "    ▪ c"]);
    }

    #[test]
    fn loose_item_paragraphs_keep_indent_after_a_nested_list() {
        let md = "- outer one\n\n  - inner\n\n  outer two\n";
        let lines: Vec<String> = render(md, None, false).ansi.lines().map(plain).collect();
        assert_eq!(lines, ["• outer one", "  ◦ inner", "  outer two"]);
    }

    #[test]
    fn horizontal_rules_fit_within_the_container_prefix() {
        let lines: Vec<String> = render("> ---\n", Some(10), false)
            .ansi
            .lines()
            .map(plain)
            .collect();
        assert_eq!(lines, ["│ ────────"]);
    }

    #[test]
    fn nested_blockquotes_draw_one_bar_per_level_without_stray_blank_lines() {
        let lines: Vec<String> = render("> a\n>\n> > b\n>\n> c\n", None, false)
            .ansi
            .lines()
            .map(plain)
            .collect();
        assert_eq!(lines, ["│ a", "│ ", "│ │ b", "│ │ ", "│ c"]);
    }

    #[test]
    fn list_markers_inside_blockquotes_follow_the_bar() {
        assert_eq!(plain(&render("> - item\n", None, false).ansi), "│ • item\n");
    }

    #[test]
    fn block_constructs_inside_items_keep_the_marker_above_them() {
        let md = "- ```\n  let x = 1;\n  ```\n- > quoted\n";
        let lines: Vec<String> = render(md, None, false).ansi.lines().map(plain).collect();
        assert_eq!(lines, ["•", "  let x = 1;", "", "•", "│ quoted"]);
    }

    #[test]
    fn nested_block_items_do_not_break_outer_item_indentation() {
        let md = "- outer\n  - > inner\n\n  outer cont\n- > quoted\n\n  after quote\n";
        let lines: Vec<String> = render(md, None, false).ansi.lines().map(plain).collect();
        assert_eq!(
            lines,
            [
                "• outer",
                "",
                "  ◦",
                "  │ inner",
                "",
                "  outer cont",
                "",
                "•",
                "│ quoted",
                "",
                "  after quote",
            ]
        );
    }

    #[test]
    fn blockquote_inside_item_indents_cleanly_without_inner_gap() {
        let lines: Vec<String> = render("- outer\n  > quoted\n", None, false)
            .ansi
            .lines()
            .map(plain)
            .collect();
        assert_eq!(lines, ["• outer", "", "  │ quoted"]);

        let wrapped: Vec<String> = render("- > alpha beta gamma\n", Some(12), true)
            .ansi
            .lines()
            .map(plain)
            .collect();
        assert_eq!(wrapped, ["•", "│ alpha beta", "│ gamma"]);
    }

    #[test]
    fn tight_list_inline_image_preserves_order() {
        let lines: Vec<String> = render("- see ![alt](a.png) here\n", None, false)
            .ansi
            .lines()
            .map(plain)
            .collect();
        assert_eq!(lines, ["• see ![alt](a.png) here"]);
    }

    #[test]
    fn truncated_table_cell_keeps_image_byte_range() {
        let doc = render("| ![alt](img.png) |\n|---|\n| row |\n", Some(12), false);
        assert_eq!(doc.images.len(), 1);
        assert!(!doc.images[0].byte_range.is_empty());

        // When the cell shrinks to a single column, the dropped image is not
        // emitted with a `0..0` sentinel range.
        let narrow = render("| ![alt](img.png) |\n|---|\n| r |\n", Some(5), false);
        assert!(narrow.images.is_empty());
    }

    #[test]
    fn fenced_code_blocks_keep_text_and_pad_to_the_widest_line() {
        let md = "```rust\nlet x = 1;\nx\n```\n";
        let lines: Vec<String> = render(md, None, false).ansi.lines().map(plain).collect();
        assert_eq!(lines.len(), 2);
        assert_eq!(lines[0], "  let x = 1;");
        assert_eq!(lines[0].len(), lines[1].len());
        assert!(lines[1].starts_with("  x"), "{:?}", lines[1]);
    }

    #[test]
    fn tables_fit_the_width_budget_by_wrapping_cells() {
        let md = "| aaaaaaaaaa | bbbbbbbbbb |\n|---|---|\n| alpha beta gamma | short |\n";
        let doc = render(md, Some(20), false);
        let lines: Vec<String> = doc.ansi.lines().map(plain).collect();
        assert!(lines.iter().all(|l| l.chars().count() <= 20), "{lines:?}");
        assert!(!doc.ansi.contains('…'), "{}", doc.ansi);
        assert!(lines[0].starts_with('┌') && lines[0].ends_with('┐'));
        assert!(lines.last().unwrap().starts_with('└'));
        // Long words wrap across lines without dropping characters.
        let joined = lines.join("\n");
        assert!(joined.contains("alpha"), "{lines:?}");
        assert!(joined.contains("beta"), "{lines:?}");
        assert!(joined.contains("gamma"), "{lines:?}");
        assert_eq!(joined.matches('a').count(), 10 + 5, "{lines:?}");
        assert_eq!(joined.matches('b').count(), 10 + 1, "{lines:?}");

        let truncated = Renderer::new(Theme::default()).render(
            md,
            &RenderOptions {
                width: Some(20),
                table_overflow: TableOverflow::Truncate,
                ..RenderOptions::default()
            },
        );
        let trunc_lines: Vec<String> = truncated.ansi.lines().map(plain).collect();
        assert_eq!(trunc_lines.len(), 5, "{trunc_lines:?}");
        assert!(trunc_lines.iter().all(|l| l.chars().count() <= 20));
        assert!(truncated.ansi.contains('…'));

        let overflow = Renderer::new(Theme::default()).render(
            md,
            &RenderOptions {
                width: Some(20),
                table_overflow: TableOverflow::Overflow,
                ..RenderOptions::default()
            },
        );
        let over_lines: Vec<String> = overflow.ansi.lines().map(plain).collect();
        assert_eq!(over_lines.len(), 5, "{over_lines:?}");
        assert!(over_lines[0].chars().count() > 20);
        assert!(!overflow.ansi.contains('…'));
    }

    #[test]
    fn block_image_ranges_cover_the_whole_line_and_inline_ranges_the_placeholder() {
        let md = "para\n\n![block](a.png)\n\ntext ![inline](b.png) tail\n";
        let doc = render(md, None, false);
        assert_eq!(doc.images.len(), 2);

        let block = &doc.images[0];
        assert_eq!(block.line_index, 2);
        assert_eq!(
            doc.ansi[..block.byte_range.start].matches('\n').count(),
            block.line_index,
            "a block image range starts at its line start"
        );
        let slice = &doc.ansi[block.byte_range.clone()];
        assert!(slice.contains("![block](a.png)"), "{slice:?}");
        assert!(!slice.contains('\n'));
        assert!(doc.ansi[block.byte_range.end..].starts_with('\n'));

        let inline = &doc.images[1];
        assert_eq!(inline.line_index, 4);
        let slice = &doc.ansi[inline.byte_range.clone()];
        assert!(slice.contains("![inline](b.png)"), "{slice:?}");
        assert!(!slice.contains('\n'));
    }

    #[test]
    fn wrapped_lines_drop_trailing_space_and_empty_spans() {
        let doc = render("prefix ![x](y.png) suffix\n", Some(10), true);
        let lines: Vec<String> = doc.ansi.lines().map(plain).collect();
        assert_eq!(lines, ["prefix", "![x](y.png)", "suffix"]);
        // An empty span would serialize as an SGR right before its reset.
        assert!(!doc.ansi.contains("m\x1b[0m"), "{:?}", doc.ansi);
    }

    #[test]
    fn renders_images_without_mangling_underscores_or_urls() {
        let long_url = format!(
            "https://example.com/{}/my_image_1.png",
            "very_long_segment_".repeat(7)
        );
        let md = format!(
            concat!(
                "# Title\n\n",
                "![my_alt](assets/my_logo_1.png \"40x12\")\n\n",
                "`![ignored](inline.png)`\n\n",
                "```markdown\n",
                "![fenced](fenced.png)\n",
                "```\n\n",
                "Inline ![badge]({}) here.\n\n",
                "![pct](assets/banner.png \"width=50% height=8\")\n",
            ),
            long_url,
        );

        let doc = Renderer::new(Theme::default()).render(
            &md,
            &RenderOptions {
                width: Some(40),
                ..RenderOptions::default()
            },
        );

        assert_eq!(doc.images.len(), 3);
        assert_eq!(doc.images[0].target, "assets/my_logo_1.png");
        assert_eq!(doc.images[0].width, ImageDimension::Cells(40));
        assert_eq!(doc.images[0].height, ImageDimension::Cells(12));
        assert!(
            doc.ansi[doc.images[0].byte_range.clone()].contains("![my_alt](assets/my_logo_1.png)")
        );
        assert!(!doc.ansi[doc.images[0].byte_range.clone()].contains('\n'));

        assert_eq!(doc.images[1].target, long_url);
        assert!(doc.ansi[doc.images[1].byte_range.clone()].contains(&long_url));
        assert!(doc.ansi.contains("Inline "));
        assert!(doc.ansi.contains(" here."));

        assert_eq!(doc.images[2].width, ImageDimension::Percent(50));
        assert_eq!(doc.images[2].height, ImageDimension::Cells(8));
    }

    #[test]
    fn renders_gfm_tables_with_alignment_and_width_budget() {
        let md = concat!(
            "| Left | Center | Right |\n",
            "|:-----|:------:|------:|\n",
            "| a    |   b    |     c |\n",
        );
        let doc = Renderer::new(Theme::default()).render(
            md,
            &RenderOptions {
                width: Some(40),
                ..RenderOptions::default()
            },
        );
        assert!(doc.ansi.contains("┌"));
        assert!(doc.ansi.contains("│"));
        assert!(doc.ansi.contains("└"));
        assert!(doc.ansi.contains("Left"));
        assert!(doc.ansi.contains("Right"));
    }

    #[test]
    fn renders_html_img_with_dimensions() {
        let md = "<img src=\"hero.png\" alt=\"Hero\" width=\"60%\" height=\"10\">";
        let doc = Renderer::new(Theme::default()).render(md, &RenderOptions::default());
        assert_eq!(doc.images.len(), 1);
        assert_eq!(doc.images[0].target, "hero.png");
        assert_eq!(doc.images[0].alt, "Hero");
        assert_eq!(doc.images[0].width, ImageDimension::Percent(60));
        assert_eq!(doc.images[0].height, ImageDimension::Cells(10));
    }

    #[cfg(feature = "mermaid")]
    #[test]
    fn mermaid_handler_renders_box_diagrams() {
        let md = "```mermaid\ngraph LR; A[one] --> B[two]\n```\n";
        let handler = MermaidHandler;
        let doc = Renderer::new(Theme::default())
            .with_code_handler(&handler)
            .render(
                md,
                &RenderOptions {
                    width: Some(60),
                    ..RenderOptions::default()
                },
            );
        assert!(doc.ansi.contains("│ one │"), "{}", doc.ansi);
    }

    #[test]
    fn wraps_prose_with_blockquote_and_list_prefixes() {
        let md = "> - first item wraps cleanly across columns\n";
        let doc = Renderer::new(Theme::default()).render(
            md,
            &RenderOptions {
                width: Some(22),
                wrap_prose: true,
                ..RenderOptions::default()
            },
        );
        let lines: Vec<&str> = doc.ansi.lines().collect();
        assert!(lines.len() >= 2, "{}", doc.ansi);
        assert!(lines.iter().all(|l| l.contains("│ ")), "{}", doc.ansi);
    }

    #[cfg(feature = "ratatui")]
    #[test]
    fn ratatui_ir_converts_without_ansi_roundtrip() {
        let md = "# Heading\n\n**Bold** and *italic*";
        let ir = Renderer::new(Theme::default()).render_ir(md, &RenderOptions::default());
        let text = ir.to_ratatui_text();
        assert!(text.lines.len() >= 3);
    }
}
