use std::{fmt, sync::Arc};

use bitflags::bitflags;
use crossterm::event::MouseEvent;
use ratatui::layout::Rect;

use crate::{
    Actions,
    action::{Action, ActionExt},
    binds::Trigger,
    ui::HeaderTable,
};

bitflags! {
    #[derive(bitflags_derive::FlagsDisplay, bitflags_derive::FlagsFromStr, Debug, PartialEq, Eq, Hash, Clone, Copy, Default, PartialOrd, Ord)]
    pub struct Event: u32 {
        /// Lifecycle start
        const Start        = 1 << 0;

        /// Input/query update
        const QueryChange  = 1 << 1;
        /// Cursor movement
        const CursorChange = 1 << 2;
        /// Cursor disabled or no results
        const CursorLost = 1 << 3;

        /// Preview update
        const PreviewChange = 1 << 4;
        /// Overlay update
        const OverlayChange = 1 << 5;
        /// Preview explicitly set
        const PreviewSet    = 1 << 6;

        const Restarted    = 1 << 7;
        /// First completion of matcher
        const Synced       = 1 << 8;
        /// Matcher finished processing current state
        const Resynced     = 1 << 9;

        /// Window/terminal resize
        const Resize = 1 << 10;
        /// Full redraw
        const Redraw = 1 << 11;

        /// Pause event listener
        const Pause  = 1 << 12;
        /// Resume event listener
        const Resume = 1 << 13;

        /// Reload interrupt
        const Reloaded = 1 << 14;

        // requires connecting [`EventLoop`] to [`Previewer`]
        const PreviewStarted = 1 << 15;
        const PreviewFinished = 1 << 16;

        // Simple redraw request
        const Tick = 1 << 17;

        /// A manual request to open the preview was refused
        const PreviewDisabled = 1 << 18;

        /// Results pane scrolled via mouse
        const ResultsScrolled = 1 << 19;
        /// Preview pane scrolled via mouse
        const PreviewScrolled = 1 << 20;
        /// Toast overlay scrolled via mouse
        const ToastScrolled   = 1 << 21;

        /// Results row area clicked
        const ResultsClicked  = 1 << 22;
        /// Preview pane clicked
        const PreviewClicked  = 1 << 23;
        /// Query input clicked
        const QueryClicked    = 1 << 24;
        /// Status bar clicked
        const StatusClicked   = 1 << 25;
        /// Header clicked
        const HeaderClicked   = 1 << 26;
        /// Footer clicked
        const FooterClicked   = 1 << 27;
        /// Toast overlay clicked
        const ToastClicked    = 1 << 28;
    }
}
// ---------------------------------------------------------------------

#[derive(Default, Debug, Copy, Clone, PartialEq, Eq)]
#[repr(u8)]
pub enum Interrupt {
    #[default]
    None,
    Become,
    Execute,
    ExecuteAsync,
    ExecuteSilent,
    BecomeSilent,
    Print,
    Reload,
    Custom,
}

// ---------------------------------------------------------------------

#[non_exhaustive]
#[derive(Debug, strum_macros::Display, Clone)]
pub enum RenderCommand<A: ActionExt> {
    Action(Action<A>),
    Mouse(MouseEvent),
    Resize(Rect),
    #[cfg(feature = "bracketed-paste")]
    Paste(String),
    HeaderTable(HeaderTable),
    Ack,
    Tick,
    Refresh,
    Redraw,
    NoMatch,
    Empty,
}

impl<A: ActionExt> From<Action<A>> for RenderCommand<A> {
    fn from(action: Action<A>) -> Self {
        RenderCommand::Action(action)
    }
}

impl<A: ActionExt> RenderCommand<A> {
    pub fn quit() -> Self {
        RenderCommand::Action(Action::Quit(1))
    }

    pub fn quit_with(code: i32) -> Self {
        RenderCommand::Action(Action::Quit(code))
    }
}

// ---------------------------------------------------------------------
/// Predicate/remapper used by [`BindDirective::SetActionFilter`]: return `None` to
/// keep an action unchanged, `Some(acs![])` to drop it, or `Some(actions)` to
/// replace it before resolving the bindmap.
pub type ActionFilter<A> = Arc<dyn Fn(&Action<A>) -> Option<Actions<A>> + Send + Sync>;

pub enum BindDirective<A: ActionExt> {
    Bind(Trigger, Actions<A>),
    PushBind(Trigger, Action<A>),
    Unbind(Trigger),
    PopBind(Trigger),
    /// Replace the entire mode stack with the given comma-separated tags.
    SetMode(String),
    /// Push a single mode tag onto the mode stack.
    PushMode(String),
    /// Pop mode tags from the mode stack. Empty string pops the top tag;
    /// a non-empty tag removes all occurrences of that tag.
    PopMode(String),
    /// Set or clear an action whitelist predicate applied before resolving
    /// the bindmap. `None` clears the filter.
    SetActionFilter(Option<ActionFilter<A>>),
    /// Override the event loop tick rate. While overridden, ticks are never
    /// skipped. `None` restores the base tick rate.
    OverrideTickrate(Option<u8>),
    Action(Action<A>),
}

impl<A: ActionExt> fmt::Debug for BindDirective<A> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Bind(k, v) => f.debug_tuple("Bind").field(k).field(v).finish(),
            Self::PushBind(k, v) => f.debug_tuple("PushBind").field(k).field(v).finish(),
            Self::Unbind(k) => f.debug_tuple("Unbind").field(k).finish(),
            Self::PopBind(k) => f.debug_tuple("PopBind").field(k).finish(),
            Self::SetMode(s) => f.debug_tuple("SetMode").field(s).finish(),
            Self::PushMode(s) => f.debug_tuple("PushMode").field(s).finish(),
            Self::PopMode(s) => f.debug_tuple("PopMode").field(s).finish(),
            Self::SetActionFilter(filter) => {
                let label = filter.as_ref().map(|_| "<fn>");
                f.debug_tuple("SetActionFilter").field(&label).finish()
            }
            Self::OverrideTickrate(rate) => f.debug_tuple("OverrideTickrate").field(rate).finish(),
            Self::Action(action) => f.debug_tuple("Action").field(action).finish(),
        }
    }
}
