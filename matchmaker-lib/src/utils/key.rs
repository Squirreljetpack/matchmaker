use crokey::KeyCombination;
use crossterm::event::{KeyCode, KeyModifiers};

pub(crate) fn key_code_as_letter(key: KeyCombination) -> Option<char> {
    match key {
        KeyCombination {
            codes: crokey::OneToThree::One(KeyCode::Char(l)),
            modifiers: KeyModifiers::NONE,
        } => Some(l),
        KeyCombination {
            codes: crokey::OneToThree::One(KeyCode::Char(l)),
            modifiers: KeyModifiers::SHIFT,
        } => Some(l.to_ascii_uppercase()),
        _ => None,
    }
}

/// US-layout punctuation pairs `(unshifted, shifted)`.
const US_SYMBOL_PAIRS: [(char, char); 11] = [
    ('/', '?'),
    ('=', '+'),
    ('-', '_'),
    (',', '<'),
    ('.', '>'),
    (';', ':'),
    ('\'', '"'),
    ('[', '{'),
    (']', '}'),
    ('\\', '|'),
    ('`', '~'),
];

/// Map a US-layout unshifted punctuation key to its shifted symbol (`'/'` -> `'?'`).
fn us_shifted_symbol(base: char) -> Option<char> {
    US_SYMBOL_PAIRS
        .iter()
        .find_map(|&(b, s)| (b == base).then_some(s))
}

/// Map a US-layout shifted punctuation symbol to its unshifted base key (`'?'` -> `'/'`).
fn us_unshifted_symbol(shifted: char) -> Option<char> {
    US_SYMBOL_PAIRS
        .iter()
        .find_map(|&(b, s)| (s == shifted).then_some(b))
}

/// Fallback bind keys bridging the three encodings terminals emit for shifted
/// punctuation across platforms:
///
/// - Legacy Unix ANSI: `Char('?') | ALT` (drops `SHIFT`, translates glyph)
/// - Kitty / CSI u Unix: `Char('/') | ALT | SHIFT` (keeps `SHIFT`, base key)
/// - Windows Console API: `Char('?') | ALT | SHIFT` (keeps `SHIFT`, translates glyph)
///
/// For example, the three encodings of Alt+Shift+/ resolve in fallback order as:
///
/// - Kitty `alt-shift-/` -> `alt-?`, `alt-shift-?`
/// - Windows `alt-shift-?` -> `alt-?`, `alt-shift-/`
/// - legacy Unix `alt-?` -> `alt-shift-/`, `alt-shift-?`
///
/// Windows bare `?` (`Char('?') | SHIFT`) falls back to `?`, then `shift-/`.
///
/// Safety invariants:
/// - Non-`Char` keys (`Delete`, `Backspace`, `Enter`, arrows) and alphanumeric
///   characters are never translated, so `delete` vs `shift-delete`,
///   `ctrl-backspace` vs `ctrl-shift-backspace`, and `a` vs `Shift-A` stay exact.
/// - `SHIFT` is never stripped from an unshifted base key (`'/'`, `'='`, `'.'`,
///   `'\\'`, `'-'`, …), so `alt-shift-/` can never fall back to `alt-/`.
/// - Bare shifted symbols without `SHIFT` (`modifiers.is_empty()`, e.g. typing
///   `?` or `+` in the query bar) do not fall back to `shift-<base>`.
pub(crate) fn shift_symbol_fallbacks(key: KeyCombination) -> Vec<KeyCombination> {
    let KeyCombination {
        codes: crokey::OneToThree::One(KeyCode::Char(c)),
        modifiers,
    } = key
    else {
        return Vec::new();
    };
    if c.is_alphanumeric() {
        return Vec::new();
    }

    let mut fallbacks = Vec::with_capacity(2);
    if modifiers.contains(KeyModifiers::SHIFT) {
        if let Some(shifted) = us_shifted_symbol(c) {
            // Kitty / CSI u base key + SHIFT -> legacy shifted glyph (no SHIFT),
            // then Windows-style shifted glyph + SHIFT. Never strips SHIFT on `c`.
            fallbacks.push(KeyCombination::one_key(
                KeyCode::Char(shifted),
                modifiers - KeyModifiers::SHIFT,
            ));
            fallbacks.push(KeyCombination::one_key(KeyCode::Char(shifted), modifiers));
        } else {
            // Windows-style shifted glyph + SHIFT -> legacy shifted glyph (no SHIFT),
            // then Kitty / CSI u base key + SHIFT.
            fallbacks.push(KeyCombination::one_key(
                KeyCode::Char(c),
                modifiers - KeyModifiers::SHIFT,
            ));
            if let Some(base) = us_unshifted_symbol(c) {
                fallbacks.push(KeyCombination::one_key(KeyCode::Char(base), modifiers));
            }
        }
    } else if !modifiers.is_empty()
        && let Some(base) = us_unshifted_symbol(c)
    {
        // Legacy Unix ANSI modified shifted glyph (e.g. `Alt+?`) -> Kitty / CSI u
        // base key + SHIFT (`alt-shift-/`), then Windows-style `alt-shift-?`.
        fallbacks.push(KeyCombination::one_key(
            KeyCode::Char(base),
            modifiers | KeyModifiers::SHIFT,
        ));
        fallbacks.push(KeyCombination::one_key(
            KeyCode::Char(c),
            modifiers | KeyModifiers::SHIFT,
        ));
    }
    fallbacks
}
