# Zellij pickers

Three pickers for Zellij: switch sessions, jump to a pane, or apply a layout.
They form a ring, and the pane picker is skipped automatically when it would be
empty.

## Usage

```sh
mm -o zellij/session
mm -o zellij/pane
mm -o zellij/layout
mm -o zellij/layout -- my-layout
```

Requirements: `zellij`, `jq`, and `awk`.

`pane` starts on panes in other running sessions (available outside Zellij)
and switches to panes in the current session automatically when no other
session has panes; `@reload` switches between the two views. Current-session
pane and layout actions require running inside Zellij.

## Presets

### session

Switch between Zellij sessions.

Every session is listed, running or exited; exited sessions are attached with
`zellij attach`, which can resurrect them. `<enter>` attaches from outside
Zellij or switches to the session from inside. The preview summarizes tabs and
pane titles; a second layout shows the active pane of a running session or the
cached layout of an exited one. `@rm` kills the selected sessions after
confirmation, and `@new` starts one with Zellij's generated name. `@next` opens
`pane`, or `layout` when there are no panes to focus; `@prev` opens `layout`.

### pane

Focus a pane in the current or another session.

`@reload` (`ctrl-r`) and `@reload (2)` (`ctrl-shift-r`) switch between panes in
other running sessions (the default) and panes in the current session; when no
other session has panes it falls back to the current session. `TAB_ID` is the
tab's id and `TAB_POS` its index in the tab strip. `<enter>` focuses a
current-session pane, or switches to the tab and pane in another session,
attaching afterwards when run from outside Zellij. `@rm` closes the selected
panes after confirmation; `alt-d` kills the sessions containing the selected
panes, deduplicated, after confirmation and is only active in the other-sessions
view. The preview follows the pane's live screen. `@next` opens `layout`;
`@prev` opens `session`.

### layout

Apply a layout to the current tab or open it in a new tab.

Extra names passed after `--` are added to the list of built-in and user
layouts. The picker lists single-tab user layouts from Zellij's layout directory
and skips swap variants. `<enter>` applies the layout to the active tab and keeps
existing terminal panes that do not fit. `@return` replaces the active tab's
panes instead, closing terminals that do not fit, without confirmation or undo;
`@new` opens the layout in a new tab. The preview is the KDL that Zellij
resolves for the layout name. Run it from inside Zellij. `@next` opens
`session`; `@prev` opens `pane`, or `session` when there are no panes to focus.

![Zellij layout picker](./.README.assets/layout-picker.png)
