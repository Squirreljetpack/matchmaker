use std::{
    fmt::{self, Debug, Display},
    str::FromStr,
};

use serde::{Deserialize, Serialize, Serializer};

use crate::{
    SSS,
    utils::{serde::StringOrVec, string::allowed_semantic_char},
};

/// Bindable actions
/// # Additional
/// See [crate::render::render_loop] for the source code definitions.
#[derive(Debug, Clone, PartialEq)]
pub enum Action<A: ActionExt = NullActionExt> {
    /// Add item to selections
    Select,
    /// Remove item from selections
    Deselect,
    /// Toggle item in selections
    ToggleSelection,
    /// Toggle all selections
    CycleSelections,
    /// Clear all selections
    ClearSelections,
    /// Accept current selection
    Accept,
    /// Quit with code
    Quit(i32),

    // Results
    /// Toggle wrap
    ToggleWrap,
    ToggleHeaderWrap,

    // Results Navigation
    /// Move selection index up
    Up(u16),
    /// Move selection index down
    Down(u16),
    Pos(i32),
    // Scroll half page down
    HalfPageDown,
    // Scroll half page up
    HalfPageUp,
    /// Horizontally scroll (the active column of) the current result.
    /// 0 to reset.
    HScroll(i8),
    /// Vertically scroll the current result.
    /// 0 to reset.
    ///
    /// (Rarely useful, unless you have an extremely long result whose wrap overflows.)
    VScroll(i8),

    // Preview
    /// Cycle preview layouts
    NextPreview,
    /// Cycle preview layouts
    PrevPreview,
    /// Show/hide preview for selection
    Preview(String),
    /// Show help in preview
    Help(String),
    /// Set preview layout
    /// None restores the command of the current layout.
    SetPreview(Option<u8>),
    /// Switch preview layout: if the index is already current, the preview is hidden.
    /// None toggles the preview visibility.
    SwitchPreview(Option<u8>),
    /// Toggle wrap in preview
    TogglePreviewWrap,

    // Preview navigation
    /// Scroll preview up
    PreviewUp(u16),
    /// Scroll preview down
    PreviewDown(u16),
    /// Expand preview dimension
    ExpandPreview(u16),
    /// Shrink preview dimension
    ShrinkPreview(u16),
    /// Scroll preview half page up in rows.
    /// If wrapping is enabled, the visual distance may exceed half a page.
    PreviewHalfPageUp,
    /// Scroll preview half page down in rows.
    /// If wrapping is enabled, the visual distance may exceed half a page.
    PreviewHalfPageDown,

    /// Persistent horizontal scroll
    /// 0 to reset.
    PreviewHScroll(i8),
    /// Persistent single-line vertical scroll
    /// 0 to reset.
    PreviewScroll(i8),
    /// Jump between start, end, initial locations.
    PreviewJump,

    /// Cycle columns
    NextColumn,
    /// Cycle columns backwards
    PrevColumn,
    /// Switch to a specific column
    SwitchColumn(String),
    /// Hide the given or current column. The default column cannot be hidden.
    HideColumn(Option<String>),
    /// Unhide the given or last hidden column.
    UnhideColumn(Option<String>),
    /// Widen a column by 1.
    /// The index is 0-based into the non-hidden columns.
    /// None acts on the active column.
    ExpandColumn(Option<usize>),
    /// Narrow a column by 1.
    /// The index is 0-based into the non-hidden columns.
    /// None acts on the active column.
    ShrinkColumn(Option<usize>),

    // Programmable
    /// Execute command and continue
    Execute(String),
    /// non-blocking [`matchmaker::Action::Execute`]: subsequent actions in the batch begin after its completion
    ExecuteAsync(String),
    /// non-blocking [`matchmaker::Action::Execute`]: subsequent actions in the batch begin after its completion, only if successful
    ExecuteThen(String),
    /// Execute command without leaving the UI
    ExecuteSilent(String),
    /// Exit and become
    Become(String),
    /// Become without exiting the TUI
    BecomeSilent(String),
    /// Reload matcher/worker
    Reload(String),
    /// Print via handler
    Print(String),
    /// Print key via handler
    PrintKey,
    /// Store a value in the state
    Store(String),

    // Edit (Input)
    /// Move cursor forward char
    ForwardChar,
    /// Move cursor backward char
    BackwardChar,
    /// Move cursor forward word
    ForwardWord,
    /// Move cursor backward word
    BackwardWord,
    /// Delete char
    DeleteChar,
    /// Delete word
    DeleteWord,
    /// Delete to start of line
    DeleteLineStart,
    /// Delete to end of line
    DeleteLineEnd,
    /// Clear input
    ClearQuery,
    /// Clear the query from the cursor to the end
    ClearQueryRight,
    /// Clear the query from the start to the cursor
    ClearQueryLeft,
    /// Set input query
    SetQuery(String),
    /// Insert string at cursor into query
    InsertQuery(String),
    /// Set query cursor pos
    QueryPos(i32),

    // Other/Experimental/Debugging
    /// Insert char into input
    Char(char),
    /// Force redraw
    Redraw,
    /// toggle first from [`crate::config::ExitConfig`]
    ToggleExitFirst(Option<bool>), // for everything else we have TransformConfig
    /// Custom action
    Custom(A),
    /// Activate the nth overlay
    Overlay(usize),
    /// Alias for a semantic trigger
    Semantic(String),
    /// A description of a binding, only used for help display.
    Trace(String),
}

// --------------- MACROS ---------------

/// # Example
/// ```rust
///     use matchmaker::{action::{Action, Actions, acs}, render::MMState};
///     pub fn fsaction_aliaser(
///         a: Action,
///         state: &MMState<'_, String, String>,
///     ) -> Actions {
///         match a {
///             Action::Custom(_) => {
///               log::debug!("Ignoring custom action");
///               acs![]
///             }
///             _ => acs![a], // no change
///         }
///     }
/// ```
#[macro_export]
macro_rules! acs {
    ( $( $x:expr ),* $(,)? ) => {
        {
            $crate::action::Actions::from([$($x),*])
        }
    };
}
pub use crate::acs;

/// # Example
/// ```rust
/// #[derive(Debug, Clone, PartialEq)]
/// pub enum FsAction {
///    Filters
/// }
///
/// use matchmaker::{binds::{BindMap, bindmap, key}, action::Action};
/// let default_config: BindMap<FsAction> = bindmap!(
///    key!(alt-enter) => Action::Print("".into()),
///    key!(alt-f), key!(ctrl-shift-f) => FsAction::Filters, // custom actions can be specified directly
/// );
/// ```
#[macro_export]
macro_rules! bindmap {
    ( $( $( $k:expr ),+ => $v:expr ),* $(,)? ) => {{
        let mut map = $crate::binds::BindMap::new();
        $(
            let action = $crate::action::Actions::from($v);
            $(
                map.insert($k.into(), action.clone());
            )+
        )*
        map
    }};
} // btw, Can't figure out if its possible to support optional meta over inserts

// --------------- ACTION_EXT ---------------

pub trait ActionExt: Debug + Clone + PartialEq + SSS {}
impl<T: Debug + Clone + PartialEq + SSS> ActionExt for T {}

impl<T> From<T> for Action<T>
where
    T: ActionExt,
{
    fn from(value: T) -> Self {
        Self::Custom(value)
    }
}
#[derive(Debug, Clone, PartialEq)]
pub enum NullActionExt {}

impl fmt::Display for NullActionExt {
    fn fmt(&self, _: &mut fmt::Formatter<'_>) -> fmt::Result {
        Ok(())
    }
}

impl std::str::FromStr for NullActionExt {
    type Err = String;

    fn from_str(_: &str) -> Result<Self, Self::Err> {
        Err(String::new())
    }
}

// --------------- ACTIONS ---------------
#[derive(Debug, Clone, PartialEq)]
pub struct Actions<A: ActionExt = NullActionExt>(pub Vec<Action<A>>);

impl<A: ActionExt> Action<A> {
    /// Whether this action navigates the results list, dismissing unpinned
    /// toasts via [`crate::message::Event::ClearToast`].
    pub fn clears_toast(&self) -> bool {
        matches!(
            self,
            Action::Up(_)
                | Action::Down(_)
                | Action::Pos(_)
                | Action::HalfPageDown
                | Action::HalfPageUp
        )
    }
}

impl<A: ActionExt> Default for Actions<A> {
    fn default() -> Self {
        Self(Vec::new())
    }
}

impl<A: ActionExt> From<Vec<Action<A>>> for Actions<A> {
    fn from(v: Vec<Action<A>>) -> Self {
        Actions(v)
    }
}

macro_rules! repeat_impl {
    ($($len:expr),*) => {
        $(
            impl<A: ActionExt> From<[Action<A>; $len]> for Actions<A> {
                fn from(arr: [Action<A>; $len]) -> Self {
                    Actions(Vec::from(arr))
                }
            }

            impl<A: ActionExt> From<[A; $len]> for Actions<A> {
                fn from(arr: [A; $len]) -> Self {
                    Actions(arr.into_iter().map(Action::Custom).collect())
                }
            }
        )*
    }
}
impl<A: ActionExt> From<[Action<A>; 0]> for Actions<A> {
    fn from(empty: [Action<A>; 0]) -> Self {
        Actions(Vec::from(empty))
    }
}
repeat_impl!(1, 2, 3, 4, 5, 6, 7, 8, 9, 10);

impl<A: ActionExt> From<Action<A>> for Actions<A> {
    fn from(action: Action<A>) -> Self {
        acs![action]
    }
}
// no conflict because Action is local type
impl<A: ActionExt> From<A> for Actions<A> {
    fn from(action: A) -> Self {
        acs![Action::Custom(action)]
    }
}

// ---------- SERDE ----------------

impl<A: ActionExt + Display> serde::Serialize for Action<A> {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: serde::Serializer,
    {
        serializer.serialize_str(&self.to_string())
    }
}

impl<'de, A: ActionExt + FromStr<Err = String>> Deserialize<'de> for Actions<A> {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        let helper = StringOrVec::deserialize(deserializer)?;
        let strings = match helper {
            StringOrVec::String(s) => vec![s],
            StringOrVec::Vec(v) => v,
        };

        let mut actions = Vec::new();
        for s in strings {
            let action = Action::from_str(&s).map_err(serde::de::Error::custom)?;
            actions.push(action);
        }

        Ok(Actions(actions))
    }
}

impl<A: ActionExt + Display> Serialize for Actions<A> {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: Serializer,
    {
        match self.0.len() {
            1 => serializer.serialize_str(&self.0[0].to_string()),
            _ => {
                let strings: Vec<String> = self.0.iter().map(|a| a.to_string()).collect();
                strings.serialize(serializer)
            }
        }
    }
}

// ----- action serde
enum_from_str_display!(
    units:
    Select, Deselect, ToggleSelection = Toggle, CycleSelections = Cycle, ClearSelections = Clear, Accept,

    HalfPageDown, HalfPageUp,

    ToggleWrap, TogglePreviewWrap, ToggleHeaderWrap, NextPreview, PrevPreview, PreviewJump,

    PreviewHalfPageUp, PreviewHalfPageDown,

    ForwardChar,BackwardChar, ForwardWord, BackwardWord, DeleteChar, DeleteWord, DeleteLineStart, DeleteLineEnd, ClearQuery, ClearQueryRight, ClearQueryLeft = Cancel, Redraw, NextColumn, PrevColumn, PrintKey;

    tuples:
    Execute, ExecuteAsync, ExecuteThen, ExecuteSilent, Become, BecomeSilent, Preview,
    SetQuery, Pos, QueryPos, SwitchColumn, Store, InsertQuery;

    defaults:
    (Up, 1), (Down, 1), (PreviewUp, 1), (PreviewDown, 1), (Quit, 0), (Overlay, 0), (Print, String::new()), (Help, String::new()), (Reload, String::new()), (PreviewScroll, 1), (PreviewHScroll, 1), (HScroll, 0), (VScroll, 0), (ExpandPreview, 1), (ShrinkPreview, 1);

    options:
    SwitchPreview, SetPreview, HideColumn, UnhideColumn, ToggleExitFirst, ExpandColumn, ShrinkColumn
);

macro_rules! enum_from_str_display {
    (
        units: $( $(#[$uattr:meta])* $unit:ident $(= $ualias:ident)? ),*;
        tuples: $( $(#[$tattr:meta])* $tuple:ident $(= $talias:ident)? ),*;
        defaults: $( $(#[$dattr:meta])* ($default:ident $(= $dalias:ident)?, $default_value:expr) ),*;
        options: $( $(#[$oattr:meta])* $optional:ident $(= $oalias:ident)? ),*
    ) => {
        impl<A: ActionExt + Display> std::fmt::Display for Action<A> {
            fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                match self {
                    $(
                        $(#[$uattr])*
                        Self::$unit => write!(f, stringify!($unit)),
                    )*

                    $(
                        $(#[$tattr])*
                        Self::$tuple(inner) => write!(f, concat!(stringify!($tuple), "({})"), inner),
                    )*

                    $(
                        $(#[$dattr])*
                        Self::$default(inner) => {
                            if *inner == $default_value {
                                write!(f, stringify!($default))
                            } else {
                                write!(f, concat!(stringify!($default), "({})"), inner)
                            }
                        },
                    )*

                    $(
                        $(#[$oattr])*
                        Self::$optional(opt) => {
                            if let Some(inner) = opt {
                                write!(f, concat!(stringify!($optional), "({})"), inner)
                            } else {
                                write!(f, stringify!($optional))
                            }
                        },
                    )*

                    Self::Custom(inner) => {
                        write!(f, "{}", inner.to_string())
                    }
                    Self::Char(c) => {
                        write!(f, "{c}")
                    }
                    Self::Semantic(s) => {
                        write!(f, "@{s}")
                    }
                    Self::Trace(s) => {
                        write!(f, "#{s}")
                    }
                }
            }
        }

        impl<A: ActionExt + FromStr<Err = String>> std::str::FromStr for Action<A> {
            type Err = String;

            fn from_str(s: &str) -> Result<Self, Self::Err> {
                use crate::utils::string::ALLOWED_CHARS;

                let s = s.trim();
                match s.parse::<A>() {
                    Ok(x) => return Ok(Self::Custom(x)),
                    Err(e) if !e.is_empty() => return Err(e),
                    _ => {}
                }

                if let Some(s) = s.strip_prefix("@") {
                    if s.chars().all(allowed_semantic_char) && !s.is_empty() {
                        return Ok(Self::Semantic(s.to_string()));
                    } else {
                        return Err(format!("Invalid semantic trigger name: @{s}. Allowed characters are alphanumeric, space, and{}", ALLOWED_CHARS.iter().collect::<String>()));
                    }
                }

                if let Some(s) = s.strip_prefix("#") {
                    return Ok(Self::Trace(s.to_string()));
                }

                let (name, data) = if let Some(pos) = s.find('(') {
                    if s.ends_with(')') {
                        (&s[..pos], Some(&s[pos + 1..s.len() - 1]))
                    } else {
                        (s, None)
                    }
                } else {
                    (s, None)
                };

                match name {
                    $(
                        $(#[$uattr])*
                        n if n.eq_ignore_ascii_case(stringify!($unit))
                           $(|| n.eq_ignore_ascii_case(stringify!($ualias)))? => {
                            if data.is_some() {
                                Err(format!("Unexpected data for unit variant {}", name))
                            } else {
                                Ok(Self::$unit)
                            }
                        },
                    )*

                    $(
                        $(#[$tattr])*
                        n if n.eq_ignore_ascii_case(stringify!($tuple))
                           $(|| n.eq_ignore_ascii_case(stringify!($talias)))? => {
                            let d = data
                            .ok_or_else(|| format!("Missing data for {}", stringify!($tuple)))?
                            .parse()
                            .map_err(|_| format!("Invalid data for {}", stringify!($tuple)))?;
                            Ok(Self::$tuple(d))
                        },
                    )*

                    $(
                        $(#[$dattr])*
                        n if n.eq_ignore_ascii_case(stringify!($default))
                           $(|| n.eq_ignore_ascii_case(stringify!($dalias)))? => {
                            let d = match data {
                                Some(val) => val
                                .parse()
                                .map_err(|_| format!("Invalid data for {}", stringify!($default)))?,
                                None => $default_value,
                            };
                            Ok(Self::$default(d))
                        },
                    )*

                    $(
                        $(#[$oattr])*
                        n if n.eq_ignore_ascii_case(stringify!($optional))
                           $(|| n.eq_ignore_ascii_case(stringify!($oalias)))? => {
                            let d = match data {
                                Some(val) if !val.is_empty() => {
                                    Some(
                                        val.parse()
                                        .map_err(|_| format!("Invalid data for {}", stringify!($optional)))?,
                                    )
                                }
                                _ => None,
                            };
                            Ok(Self::$optional(d))
                        },
                    )*

                    _ => Err(format!("Unknown action: {}.", s)),
                }
            }
        }
    };
}
use enum_from_str_display;

impl<A: ActionExt> IntoIterator for Actions<A> {
    type Item = Action<A>;
    type IntoIter = <Vec<Action<A>> as IntoIterator>::IntoIter;

    fn into_iter(self) -> Self::IntoIter {
        self.0.into_iter()
    }
}

impl<'a, A: ActionExt> IntoIterator for &'a Actions<A> {
    type Item = &'a Action<A>;
    type IntoIter = <&'a Vec<Action<A>> as IntoIterator>::IntoIter;

    fn into_iter(self) -> Self::IntoIter {
        self.0.iter()
    }
}

impl<A: ActionExt> FromIterator<Action<A>> for Actions<A> {
    fn from_iter<T: IntoIterator<Item = Action<A>>>(iter: T) -> Self {
        let mut inner = Vec::<Action<A>>::new();
        inner.extend(iter);
        Actions(inner)
    }
}

use std::ops::{Deref, DerefMut};

impl<A: ActionExt> Deref for Actions<A> {
    type Target = Vec<Action<A>>;

    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

impl<A: ActionExt> DerefMut for Actions<A> {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.0
    }
}
