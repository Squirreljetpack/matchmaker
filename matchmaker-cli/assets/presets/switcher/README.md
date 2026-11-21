# Window switcher

Jump directly to an open window instead of cycling through applications. The
picker lists window titles with their application, and accepting a row raises
that window.

## Usage

```sh
mm -o switcher
```

The preset selects `macos.main.toml` or `linux.main.toml` for the current
platform. The Windows implementation is not available.

Requirements on macOS: Screen Recording permission to read window titles and
capture window screenshots, and Accessibility permission to focus other
applications, both granted to your terminal. The bundled `list` and `switch`
helpers are arm64 builds; rebuild them from the `.swift` sources if needed.
`@copy` and `@reveal_app` use `ps` and `mdfind`.

Requirements on Linux: `xdotool` and `wmctrl` on `PATH`, running under X11 or a
compatible window manager, plus ImageMagick for `import`. The `list.sh` and
`switch.sh` helpers are the platform implementation used by the preset.

Each row is one window. On Linux the currently focused window is omitted, since
switching to it would be a no-op.

`<enter>` focuses the selected window and exits Matchmaker. On Linux, `@return`
focuses the selection and minimizes the window that was active before the
switch; on macOS it is a plain accept. `@copy` copies the macOS application
bundle path or the Linux window id, and `alt-r` reveals the macOS application
in Finder.

The preview is a screenshot of the selected window, cached per window id under
`/tmp/mm_win_*.png`. A run draws the frame captured on the previous visit and
then replaces it with a fresh capture, so the image trails the selection by one
step instead of stalling the cursor. Minimized windows and windows on another
Space or desktop cannot be captured and leave the preview empty.
