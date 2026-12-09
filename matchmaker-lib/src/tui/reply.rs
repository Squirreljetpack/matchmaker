//! The input side of [`super::query`]'s round trip: a terminal's answer
//! arriving on stdin instead of inside the query that asked for it.

use crossterm::event::{KeyCode, KeyEvent, KeyEventKind, KeyModifiers};

/// Rejects terminal replies that reach the event stream as input.
///
/// [`super::query::startup`] reads replies only until the cursor report lands,
/// and a multiplexer answers the graphics probe from its own queue, i.e.
/// possibly after that report. The leftover bytes then arrive as input, where
/// crossterm has no notion of an application command sequence: `ESC _` becomes
/// alt+`_`, the payload becomes plain characters and `ESC \` becomes alt+`\`,
/// turning zellij's
/// `ESC _Gi=31;ENOTSUPPORTED:kitty graphics not supported by host terminalESC \`
/// into keystrokes that the query bar accepts as typing. A reply is never
/// input, so it is dropped here by shape: the `_Gi=<id>;` head this crate's
/// probes use, then the body up to the terminator.
///
/// The first key dropped is alt+`_` on its own, which is what `ESC _` looks
/// like once parsed. Only sequences shaped like a reply are dropped; a key that
/// leaves that shape passes through, so an alt+`_` meant as a binding costs at
/// most that one key.
///
/// Payload characters are matched as text, where crossterm's legacy parser
/// reports uppercase letters with [`KeyModifiers::SHIFT`] (`Gi=` arrives as
/// shift+`G`, not plain `G`). Requiring unmodified keys would reject the head of
/// every reply at its first character.
#[derive(Debug, Default)]
pub(crate) struct ReplyFilter {
    state: ReplyState,
}

#[derive(Debug, Default)]
enum ReplyState {
    /// Not inside a reply; keys are input.
    #[default]
    Idle,
    /// After `ESC _`: matching the `Gi=<id>;` head that marks a reply.
    Head { matched: usize, digits: usize },
    /// Inside a reply body: dropping characters until the `ESC \` terminator.
    Body { seen: usize, after_esc: bool },
}

/// Whether `key` is text, ignoring the `SHIFT` that crossterm's legacy parser
/// carries on uppercase characters.
fn is_text(key: KeyEvent) -> bool {
    key.modifiers.is_empty() || key.modifiers == KeyModifiers::SHIFT
}

impl ReplyFilter {
    /// Whether `key` belongs to a terminal reply and must not be treated as
    /// input. The filter is stateful, so keys must be fed in order.
    pub(crate) fn swallows(&mut self, key: KeyEvent) -> bool {
        if key.kind != KeyEventKind::Press {
            return false;
        }
        match self.state {
            ReplyState::Idle => {
                let is_reply_head =
                    key.code == KeyCode::Char('_') && key.modifiers == KeyModifiers::ALT;
                if is_reply_head {
                    self.state = ReplyState::Head {
                        matched: 0,
                        digits: 0,
                    };
                }
                is_reply_head
            }
            ReplyState::Head { matched, digits } => self.head(key, matched, digits),
            ReplyState::Body { seen, after_esc } => self.body(key, seen, after_esc),
        }
    }

    /// Match the plain-text head of a reply (`Gi=<id>;`). A key that does not
    /// continue it ends the sequence and stays input.
    fn head(&mut self, key: KeyEvent, matched: usize, digits: usize) -> bool {
        const HEAD: &str = "Gi=";

        let KeyCode::Char(c) = key.code else {
            self.state = ReplyState::Idle;
            return false;
        };
        if !is_text(key) {
            self.state = ReplyState::Idle;
            return false;
        }

        let next = match HEAD[matched..].chars().next() {
            Some(expected) if c == expected => Some(ReplyState::Head {
                matched: matched + 1,
                digits,
            }),
            Some(_) => None,
            None if c.is_ascii_digit() => Some(ReplyState::Head {
                matched,
                digits: digits + 1,
            }),
            None if c == ';' && digits > 0 => Some(ReplyState::Body {
                seen: 0,
                after_esc: false,
            }),
            None => None,
        };
        match next {
            Some(state) => {
                self.state = state;
                true
            }
            None => {
                self.state = ReplyState::Idle;
                false
            }
        }
    }

    /// Drop a reply body: its payload is plain characters, so anything else
    /// means the sequence ended without a terminator and stays input.
    fn body(&mut self, key: KeyEvent, seen: usize, after_esc: bool) -> bool {
        // Longest body accepted before the sequence is assumed to be typing.
        const LIMIT: usize = 1024;

        if key.code == KeyCode::Esc {
            // The terminator, or its `ESC` half when the parser splits it.
            self.state = ReplyState::Body {
                seen,
                after_esc: true,
            };
            return true;
        }
        let KeyCode::Char(c) = key.code else {
            self.state = ReplyState::Idle;
            return false;
        };
        if c == '\\' && (after_esc || key.modifiers == KeyModifiers::ALT) {
            self.state = ReplyState::Idle;
            return true;
        }
        if is_text(key) && !c.is_control() && seen < LIMIT {
            self.state = ReplyState::Body {
                seen: seen + 1,
                after_esc: false,
            };
            return true;
        }
        self.state = ReplyState::Idle;
        false
    }
}

#[cfg(test)]
mod tests {
    use super::ReplyFilter;
    use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

    /// A character as crossterm's legacy parser reports it: uppercase letters
    /// carry `SHIFT`.
    fn plain(c: char) -> KeyEvent {
        let modifiers = if c.is_uppercase() {
            KeyModifiers::SHIFT
        } else {
            KeyModifiers::empty()
        };
        KeyEvent::new(KeyCode::Char(c), modifiers)
    }

    fn alt(c: char) -> KeyEvent {
        KeyEvent::new(KeyCode::Char(c), KeyModifiers::ALT)
    }

    /// A reply as crossterm surfaces one: `ESC _` becomes alt+`_`, the payload
    /// characters follow, `ESC \` becomes alt+`\`.
    fn reply(payload: &str) -> Vec<KeyEvent> {
        let mut keys = vec![alt('_')];
        keys.extend(payload.chars().map(plain));
        keys.push(alt('\\'));
        keys
    }

    #[test]
    fn drops_a_late_reply() {
        let mut filter = ReplyFilter::default();
        // zellij's answer to the kitty graphics probe when the attached host
        // terminal has no graphics support.
        for key in reply("Gi=31;ENOTSUPPORTED:kitty graphics not supported by host terminal") {
            assert!(filter.swallows(key), "not dropped: {key:?}");
        }
        // A terminal that does support it answers in the same shape.
        for key in reply("Gi=31;OK") {
            assert!(filter.swallows(key), "not dropped: {key:?}");
        }
        for key in "typing".chars().map(plain) {
            assert!(!filter.swallows(key), "typing dropped: {key:?}");
        }
    }

    #[test]
    fn releases_keys_that_are_not_a_reply() {
        let mut filter = ReplyFilter::default();
        // Only the alt+`_` that started the sequence is spent on a near miss.
        assert!(filter.swallows(alt('_')));
        assert!(!filter.swallows(plain('x')));
        for key in "Gi=31;no terminator".chars().map(plain) {
            assert!(!filter.swallows(key), "typing dropped: {key:?}");
        }
        // A truncated body ends on the first key that is not payload.
        let mut filter = ReplyFilter::default();
        for key in reply("Gi=1;partial").into_iter().take(7) {
            assert!(filter.swallows(key));
        }
        assert!(!filter.swallows(KeyEvent::new(KeyCode::Enter, KeyModifiers::empty())));
        assert!(!filter.swallows(plain('a')));
    }
}
