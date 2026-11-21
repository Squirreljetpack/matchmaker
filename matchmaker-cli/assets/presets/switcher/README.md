# Window switcher

Jump directly to an open window instead of cycling through applications. The
picker lists window titles with their application, and accepting a row raises
that window.

## Usage

```sh
mm -o switcher
```

The preset selects `macos.main.toml` or `linux.main.toml` for the current
platform; there is no Windows implementation.

Requirements on macOS: Screen Recording permission to read window titles and
capture screenshots, and Accessibility permission to focus other applications,
both granted to your terminal. `@copy` and `@reveal_app` use `ps` and `mdfind`;
the bundled `list` and `switch` helpers are arm64 builds, rebuilt from the
`.swift` sources for another architecture.

Requirements on Linux: `xdotool` and `wmctrl` on `PATH`, running under X11 or a
compatible window manager, plus ImageMagick's `import` for screenshots.
`list.sh` and `switch.sh` are the platform implementation.

Each row is one window; on Linux the focused window is omitted, since switching
to it would be a no-op.

`<enter>` focuses the selected window and exits Matchmaker. On Linux, `@return`
focuses the selection and minimizes the previously active window; on macOS it is
a plain accept. `@copy` copies the macOS bundle path or the Linux window id, and
`alt-r` reveals the macOS application in Finder.

The preview is a screenshot of the selected window, cached per window id under
`/tmp/mm_win_*.png`. A run draws the previous capture while taking a new one, so
the image trails the selection by one step instead of stalling the cursor;
minimized windows and windows on another Space or desktop stay empty.
