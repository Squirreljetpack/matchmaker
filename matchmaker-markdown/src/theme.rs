//! Theme and ANSI/Ratatui styling primitives for terminal markdown rendering.

/// Append the decimal representation of `value` (no leading zeros).
fn push_u8_dec(out: &mut String, value: u8) {
    if value >= 100 {
        out.push((b'0' + value / 100) as char);
    }
    if value >= 10 {
        out.push((b'0' + (value / 10) % 10) as char);
    }
    out.push((b'0' + value % 10) as char);
}

/// Base palette preset matching different terminal backgrounds.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub enum ThemeVariant {
    #[default]
    Neutral,
    Dark,
    Light,
}

/// Terminal foreground/background color.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub enum Color {
    Reset,
    Ansi(u8),
    Rgb(u8, u8, u8),
}

/// Bitmask of SGR text attributes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct Modifiers(u8);

impl Modifiers {
    pub const EMPTY: Self = Self(0);
    pub const BOLD: Self = Self(1 << 0);
    pub const ITALIC: Self = Self(1 << 1);
    pub const UNDERLINE: Self = Self(1 << 2);
    pub const STRIKETHROUGH: Self = Self(1 << 3);
    pub const DIM: Self = Self(1 << 4);
    pub const REVERSED: Self = Self(1 << 5);

    #[must_use]
    pub const fn contains(self, other: Self) -> bool {
        (self.0 & other.0) == other.0
    }

    #[must_use]
    pub const fn union(self, other: Self) -> Self {
        Self(self.0 | other.0)
    }

    #[must_use]
    pub const fn is_empty(self) -> bool {
        self.0 == 0
    }
}

/// Terminal style combining optional colors and SGR modifiers.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct Style {
    pub fg: Option<Color>,
    pub bg: Option<Color>,
    pub modifiers: Modifiers,
}

impl Style {
    #[must_use]
    pub const fn new() -> Self {
        Self {
            fg: None,
            bg: None,
            modifiers: Modifiers::EMPTY,
        }
    }

    #[must_use]
    pub const fn fg(mut self, color: Color) -> Self {
        self.fg = Some(color);
        self
    }

    #[must_use]
    pub const fn bg(mut self, color: Color) -> Self {
        self.bg = Some(color);
        self
    }

    #[must_use]
    pub const fn with_modifiers(mut self, modifiers: Modifiers) -> Self {
        self.modifiers = self.modifiers.union(modifiers);
        self
    }

    #[must_use]
    pub const fn is_empty(&self) -> bool {
        self.fg.is_none() && self.bg.is_none() && self.modifiers.is_empty()
    }

    /// Overlay non-empty fields from `other` onto `self`.
    #[must_use]
    pub const fn patched(self, other: Self) -> Self {
        Self {
            fg: match other.fg {
                Some(c) => Some(c),
                None => self.fg,
            },
            bg: match other.bg {
                Some(c) => Some(c),
                None => self.bg,
            },
            modifiers: self.modifiers.union(other.modifiers),
        }
    }

    /// Write the ANSI SGR escape sequence for this style, if non-empty.
    pub fn write_sgr(&self, out: &mut String) {
        if self.is_empty() {
            return;
        }
        out.push_str("\x1b[");
        let mut first = true;
        let mut sep = |out: &mut String| {
            if !first {
                out.push(';');
            }
            first = false;
        };

        if self.modifiers.contains(Modifiers::BOLD) {
            sep(out);
            out.push('1');
        }
        if self.modifiers.contains(Modifiers::DIM) {
            sep(out);
            out.push('2');
        }
        if self.modifiers.contains(Modifiers::ITALIC) {
            sep(out);
            out.push('3');
        }
        if self.modifiers.contains(Modifiers::UNDERLINE) {
            sep(out);
            out.push('4');
        }
        if self.modifiers.contains(Modifiers::REVERSED) {
            sep(out);
            out.push('7');
        }
        if self.modifiers.contains(Modifiers::STRIKETHROUGH) {
            sep(out);
            out.push('9');
        }

        if let Some(fg) = self.fg {
            sep(out);
            match fg {
                Color::Reset => out.push_str("39"),
                Color::Ansi(c) => {
                    out.push_str("38;5;");
                    push_u8_dec(out, c);
                }
                Color::Rgb(r, g, b) => {
                    out.push_str("38;2;");
                    push_u8_dec(out, r);
                    out.push(';');
                    push_u8_dec(out, g);
                    out.push(';');
                    push_u8_dec(out, b);
                }
            }
        }
        if let Some(bg) = self.bg {
            sep(out);
            match bg {
                Color::Reset => out.push_str("49"),
                Color::Ansi(c) => {
                    out.push_str("48;5;");
                    push_u8_dec(out, c);
                }
                Color::Rgb(r, g, b) => {
                    out.push_str("48;2;");
                    push_u8_dec(out, r);
                    out.push(';');
                    push_u8_dec(out, g);
                    out.push(';');
                    push_u8_dec(out, b);
                }
            }
        }
        out.push('m');
    }

    /// Convert to a `ratatui::style::Style`.
    #[cfg(feature = "ratatui")]
    #[must_use]
    pub fn to_ratatui(self) -> ratatui::style::Style {
        use ratatui::style::{Color as RColor, Modifier, Style as RStyle};

        let to_color = |c: Color| match c {
            Color::Reset => RColor::Reset,
            Color::Ansi(idx) => RColor::Indexed(idx),
            Color::Rgb(r, g, b) => RColor::Rgb(r, g, b),
        };
        let mut s = RStyle::default();
        if let Some(fg) = self.fg {
            s = s.fg(to_color(fg));
        }
        if let Some(bg) = self.bg {
            s = s.bg(to_color(bg));
        }
        let mut mods = Modifier::empty();
        if self.modifiers.contains(Modifiers::BOLD) {
            mods |= Modifier::BOLD;
        }
        if self.modifiers.contains(Modifiers::DIM) {
            mods |= Modifier::DIM;
        }
        if self.modifiers.contains(Modifiers::ITALIC) {
            mods |= Modifier::ITALIC;
        }
        if self.modifiers.contains(Modifiers::UNDERLINE) {
            mods |= Modifier::UNDERLINED;
        }
        if self.modifiers.contains(Modifiers::REVERSED) {
            mods |= Modifier::REVERSED;
        }
        if self.modifiers.contains(Modifiers::STRIKETHROUGH) {
            mods |= Modifier::CROSSED_OUT;
        }
        s.add_modifier(mods)
    }
}

#[cfg(feature = "ratatui")]
impl From<ratatui::style::Color> for Color {
    /// Named colors map to their ANSI palette index (`Red` = 1, `LightRed` = 9).
    fn from(color: ratatui::style::Color) -> Self {
        use ratatui::style::Color as R;
        match color {
            R::Reset => Self::Reset,
            R::Black => Self::Ansi(0),
            R::Red => Self::Ansi(1),
            R::Green => Self::Ansi(2),
            R::Yellow => Self::Ansi(3),
            R::Blue => Self::Ansi(4),
            R::Magenta => Self::Ansi(5),
            R::Cyan => Self::Ansi(6),
            R::Gray => Self::Ansi(7),
            R::DarkGray => Self::Ansi(8),
            R::LightRed => Self::Ansi(9),
            R::LightGreen => Self::Ansi(10),
            R::LightYellow => Self::Ansi(11),
            R::LightBlue => Self::Ansi(12),
            R::LightMagenta => Self::Ansi(13),
            R::LightCyan => Self::Ansi(14),
            R::White => Self::Ansi(15),
            R::Indexed(i) => Self::Ansi(i),
            R::Rgb(r, g, b) => Self::Rgb(r, g, b),
        }
    }
}

#[cfg(feature = "ratatui")]
impl From<ratatui::style::Style> for Style {
    /// Takes `fg`, `bg`, and the added modifiers this renderer supports.
    fn from(style: ratatui::style::Style) -> Self {
        use ratatui::style::Modifier;

        let mut modifiers = Modifiers::EMPTY;
        for (from, to) in [
            (Modifier::BOLD, Modifiers::BOLD),
            (Modifier::DIM, Modifiers::DIM),
            (Modifier::ITALIC, Modifiers::ITALIC),
            (Modifier::UNDERLINED, Modifiers::UNDERLINE),
            (Modifier::REVERSED, Modifiers::REVERSED),
            (Modifier::CROSSED_OUT, Modifiers::STRIKETHROUGH),
        ] {
            if style.add_modifier.contains(from) {
                modifiers = modifiers.union(to);
            }
        }
        Self {
            fg: style.fg.map(Color::from),
            bg: style.bg.map(Color::from),
            modifiers,
        }
    }
}

/// Complete visual theme for rendering CommonMark elements.
#[derive(Debug, Clone, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct Theme {
    pub variant: ThemeVariant,
    pub headers: [Style; 6],
    pub bold: Style,
    pub italic: Style,
    pub strikethrough: Style,
    pub inline_code: Style,
    pub code_block: Style,
    /// Raw HTML tags.
    pub html: Style,
    pub blockquote_prefix: String,
    pub blockquote_style: Style,
    pub bullet_chars: Vec<String>,
    pub bullet_style: Style,
    pub link: Style,
    pub link_url: Style,
    pub image_placeholder: Style,
    pub table_border: Style,
    pub table_header: Style,
    pub horizontal_rule_char: char,
    pub horizontal_rule_style: Style,
}

impl Default for Theme {
    fn default() -> Self {
        Self::for_variant(ThemeVariant::Neutral)
    }
}

impl Theme {
    /// Construct a preset theme tailored to `variant`.
    #[must_use]
    pub fn for_variant(variant: ThemeVariant) -> Self {
        let (header_fg, code_bg, code_fg, border_fg, link_fg) = match variant {
            ThemeVariant::Neutral => (
                Color::Ansi(14),
                Color::Ansi(236),
                Color::Ansi(252),
                Color::Ansi(242),
                Color::Ansi(12),
            ),
            ThemeVariant::Dark => (
                Color::Ansi(81),
                Color::Ansi(235),
                Color::Ansi(223),
                Color::Ansi(240),
                Color::Ansi(75),
            ),
            ThemeVariant::Light => (
                Color::Ansi(25),
                Color::Ansi(254),
                Color::Ansi(235),
                Color::Ansi(247),
                Color::Ansi(27),
            ),
        };

        let h1 = Style::new()
            .fg(header_fg)
            .with_modifiers(Modifiers::BOLD.union(Modifiers::UNDERLINE));
        let h2 = Style::new().fg(header_fg).with_modifiers(Modifiers::BOLD);
        let h3 = Style::new().fg(header_fg);

        Self {
            variant,
            headers: [h1, h2, h3, h3, h3, h3],
            bold: Style::new().with_modifiers(Modifiers::BOLD),
            italic: Style::new().with_modifiers(Modifiers::ITALIC),
            strikethrough: Style::new().with_modifiers(Modifiers::STRIKETHROUGH),
            inline_code: Style::new().fg(code_fg).bg(code_bg),
            code_block: Style::new().fg(code_fg).bg(code_bg),
            html: Style::new().fg(border_fg),
            blockquote_prefix: "│ ".to_string(),
            blockquote_style: Style::new().fg(border_fg),
            bullet_chars: vec!["•".to_string(), "◦".to_string(), "▪".to_string()],
            bullet_style: Style::new().fg(header_fg),
            link: Style::new()
                .fg(link_fg)
                .with_modifiers(Modifiers::UNDERLINE),
            link_url: Style::new().fg(border_fg),
            image_placeholder: Style::new().fg(link_fg).with_modifiers(Modifiers::ITALIC),
            table_border: Style::new().fg(border_fg),
            table_header: Style::new().with_modifiers(Modifiers::BOLD),
            horizontal_rule_char: '─',
            horizontal_rule_style: Style::new().fg(border_fg),
        }
    }
}
