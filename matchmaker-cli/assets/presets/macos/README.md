# macOS preference panes and services

Two pickers for macOS administration: open a System Settings pane, or inspect
and control the background services registered with `launchctl`.

## Usage

```sh
mm -o macos/prefpanes
mm -o macos/services
```

Requirements: macOS Tahoe for `prefpanes`, plus the built-in `defaults`,
`plutil`, `sips`, `mdfind`, `osascript`, and `open`; the folder includes an
arm64 `render_symbol` helper, rebuilt from `render_symbol.swift` for another
architecture. `services` needs `launchctl`, and `$EDITOR` edits plists.

## Presets

### prefpanes

Browse and open System Settings panes and installed third-party preference panes.

Rows come from the bundled `extensions.csv` and from `.prefPane` bundles in
`/Library/PreferencePanes` and `~/Library/PreferencePanes`; each row is a pane
or a pane section. The preview resolves the pane's bundle, renders its icon into
`/tmp/mm_pref_*.png` (reusing the cached image), and shows the open target.

`<enter>` opens the pane in System Settings, or opens a third-party bundle
directly. `@record` (`ctrl-r`) merges the current pane and its anchors into
`extensions.csv`, so open the pane you want to record first; the file is written
in place. `@show` copies the current pane id and displays its anchors, and
`alt-s` shows the bundle, icon UTI, and symbol name used for rendering.

![macOS preference panes](./.README.assets/prefpanes.png)

### services

Inspect and control the services in your user's `launchctl` domain.

`launchctl list` produces one row per service. The main preview runs
`launchctl print` on the resolved target; the secondary one shows the target,
plist path, and program path.

When stdout is a terminal, `<enter>` copies the selected service's PID and
exits; when piped, it prints the PID, so one can be picked from a script.
`@open` edits the plist with `$EDITOR`; `@load`, `@unload`,
`@restart`, `@kill`, and `@pause` call the corresponding `launchctl` operations,
each after confirmation. `@copy` copies the plist path and `@copy (all)` the
resolved target.

`launchctl list` covers the current user's domain, not system daemons; use
`sudo launchctl` outside this preset for those.
