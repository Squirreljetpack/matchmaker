//! Extension traits for fenced code blocks and image placeholders.

/// Formats specialized fenced code blocks (such as `mermaid` diagrams).
pub trait CodeBlockHandler {
    /// Format a fenced code block with optional language tag `lang` inside
    /// `max_width` columns. Returning `None` falls back to standard code
    /// block rendering.
    fn format_block(
        &self,
        lang: Option<&str>,
        code: &str,
        max_width: Option<usize>,
    ) -> Option<Vec<String>>;
}

/// Built-in `mermaid` diagram handler using `mermaid-text`.
#[cfg(feature = "mermaid")]
#[derive(Debug, Default, Clone, Copy)]
pub struct MermaidHandler;

#[cfg(feature = "mermaid")]
impl CodeBlockHandler for MermaidHandler {
    fn format_block(
        &self,
        lang: Option<&str>,
        code: &str,
        max_width: Option<usize>,
    ) -> Option<Vec<String>> {
        if !lang.is_some_and(|l| l.trim().eq_ignore_ascii_case("mermaid")) {
            return None;
        }
        let diagram = mermaid_text::render_with_width(code, max_width).ok()?;
        if diagram.trim().is_empty() {
            return None;
        }
        Some(diagram.lines().map(ToOwned::to_owned).collect())
    }
}

/// Formats fallback text emitted for image tags prior to/without graphics.
pub trait ImagePlaceholderFormatter {
    fn format_placeholder(&self, alt: &str, target: &str) -> String;
}

/// Default placeholder emitting standard `![alt](target)` syntax.
#[derive(Debug, Default, Clone, Copy)]
pub struct DefaultImagePlaceholder;

impl ImagePlaceholderFormatter for DefaultImagePlaceholder {
    fn format_placeholder(&self, alt: &str, target: &str) -> String {
        format!("![{alt}]({target})")
    }
}
