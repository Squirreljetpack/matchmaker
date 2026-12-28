## [0.4.1] - 2026-12-28

### 🚀 Features

- *(config)* Default `min_width_from_cols` to false
- Rework toasts: replace matching prefixes, support pinned entries via `ToastPin`/`toast_pin`, and clear a single prefix via `ClearToast`/`clear_toast`

### 🐛 Bug Fixes

- *(windows)* Report alternate keys and honor `ui.shift_symbol_fallback` for shifted symbol binds; canonicalize shifted binds
- *(windows)* Use `CONOUT$` (buffered via `WriteConsoleW`) for pager/OSC52 output and `minus` tty sink helpers
- *(windows)* Add `windows-sys` process cleanup, terminal queries, and input fixes

### ⚙️ Miscellaneous Tasks

- *(execute)* Adapt to `cba` 0.10's `SHELL: Vec<String>` API

## [0.4.0] - 2026-12-26

### 🚀 Features

- *(presets)* Remove docker
- *(preview)* Add PreviewUI::set_tail
- Dispatch bracketed paste to overlays as a unit
- *(cli)* Add config subcommand, lazy pager clipboard, drop --config/--dump-config

### 🐛 Bug Fixes

- Remove atty from deps
- *(preview)* Pin tail + wrap to last visible visual rows

### 💼 Other

- Add configurable table overflow (wrap, truncate, overflow) with auto pager mode
- Add render benchmark suite with output dump mode
- Write SGR color digits without core::fmt
- Store accumulated styles on the style stack
- Replace owned span strings with flat arena IR
- Simplify arena helpers and table scratch buffers

### 🚜 Refactor

- *(config)* Move osc52 and copy_trailing_newline to ClipboardConfig
- *(config)* Derive Copy on ClipboardConfig

## [0.3.4] - 2026-12-25

### 🐛 Bug Fixes

- *(tui)* Pin test stream viewport to resolved area
- *(results)* Clear widths_buffer and index column_name_widths by raw column
- *(header)* Right-align last column when results.right_align_last is set
- *(results)* Prevent width-recompute oscillation after update_width_limits

## [0.3.3] - 2026-12-24

### 🚀 Features

- *(preview)* Unify PreviewBuffer with isize line_limit and windowed reads
- *(presets)* Drive ob-files fs :custom via command

### 🐛 Bug Fixes

- *(tui)* Reject zero terminal dimensions in full_size
- *(cli)* Restore direct nucleo reverse_items for sort.reverse

## [0.3.2] - 2026-12-23

### 🚀 Features

- *(matcher)* Refactor smart casing policy
- *(tui)* Emit OSC 11/111 from ui.outer_frame background when fullscreen
- *(matcher)* Skip hidden columns unless match_hidden is enabled
- *(lib)* Help config heading style helper
- *(presets)* Reverse ps sort direction
- *(cli)* Support sort.reverse for tie order and custom sorts
- *(cli)* Trigger semantic bind on results double-click
- Reload index as a mode tag
- No mouse hscroll by default

### 🐛 Bug Fixes

- *(ps)* Confirm only multi-row kills on Windows
- *(display)* Wrap single-column full-width row with indent-adjusted width
- *(event)* Restore unix signal handlers on event loop exit
- *(presets)* Resolve all macOS prefpanes preview icons via IconServices

## [0.3.1] - 2026-12-19

### 🚀 Features

- *(lib)* Set default resize_col_threshold to none
- *(pager)* Respect PG_IMAGES=false for markdown
- *(config)* Vim arrows
- *(toast)* Add show visibility toggle to ToastUI
- *(tui)* Preserve original tty mode across foreground execution
- *(cli)* Include gif in default image features

### 🐛 Bug Fixes

- *(lib)* Drop stdin after pick
- *(image)* Round fitted cell box up so Resize::Fit keeps the filled axis

## [0.3.0] - 2026-12-16

### 🚀 Features

- Support post_render on overlayui
- *(previewer)* Replace delay_clear with delay_clear_ms and delay clear on Stop

### 🐛 Bug Fixes

- Skip template of invalid keys or when no cmd overridden yet

## [0.2.7] - 2026-12-14

### 🚀 Features

- *(presets)* Update
- *(lua)* Expose toast and send_action to execute payloads
- *(presets)* Run pi update --extensions after apply
- *(presets)* Open ps ports view with numeric first arg

### 🐛 Bug Fixes

- *(tui)* Drop terminal replies that reach the event stream as input
- *(results)* Widen hscroll to i32 so long autoscrolled lines scroll back to start
- *(presets)* [**breaking**] Alias rename to favor space separator
- *(render)* Hide query cursor when overlay is active

### 💼 Other

- Update to latest and relax version floors

### 📚 Documentation

- *(presets)* Drop backticks from preset README subheadings

## [0.2.6] - 2026-12-06

### 🐛 Bug Fixes

- *(config)* Redefine default preview layout slots in the base config
- *(preview)* Resets the scroll when switching layouts

### 🚜 Refactoring

- *(pager)* The external pager is resolved through `has_any` (`$MM_PAGER`, `$PAGER`, `less`, `more`), and the CLI no longer autofills `PAGER` into command environments

## [0.2.4] - 2026-12-06

### 🚀 Features

- *(binds)* `ShowPreview` is bound to `ctrl-p` alongside `ctrl-l` and `F11`

### 🐛 Bug Fixes

- *(bat)* Fall back to `batcat` and `fdfind` on Debian and Ubuntu, where the binaries are renamed
- *(pager)* `MM_PAGER` and `$PAGER` are parsed as command lines, so values like `less -R` work

## [0.2.3] - 2026-12-05

### 🚀 Features

- *(mlua)* Support stdio = "inherit" and "tty" in proc.run

### 🐛 Bug Fixes

- Remove unnecessary flush

## [0.2.2] - 2026-11-30

### 🚀 Features

- *(ui)* Unify mouse clicks behind Clicked event

### 🐛 Bug Fixes

- *(tui)* Skip kitty/sixel probe on Apple_Terminal and non-auto protocols

## [0.2.1] - 2026-11-28

### 🐛 Bug Fixes

- *(event)* Ignore SIGINT while paused and flush tty input on resume

### ⚙️ Miscellaneous Tasks

- Cleanup ci files

## [0.2.0] - 2026-11-26

### 🚀 Features

- Built-in pager for directories, markdown, and images
- *(results)* `invalidate_rows` for targeted row-cache eviction
- *(worker)* Shared column context via `ColumnData` and `Worker::set_data`, so background pushes see the same data as rendering
- *(config)* `delay_clear_ms` replaces `delay_clear` with a bounded hold
- *(cli)* `--presets` takes an optional name to test resolvability
- *(lib)* click + scroll events
- *(binds)* sort aliases first in help display
- *(presets)* Updated styles and binds

### 🐛 Bug Fixes

- *(preview)* Give preview commands a terminal sized to the preview area
- *(preview)* Drop the shutdown wait and kill detached process groups instead
- *(binds)* Sort aliases before non-alias actions in the help display

### 📚 Documentation

- *(presets)* Tighten the preset READMEs and update the pager and image docs

## [0.1.9] - 2026-11-20

### 🐛 Bug Fixes

- *(ci)* Publish to npm on tag releases; a called workflow sees the caller's `push` event, so the old `workflow_call` gate skipped every publish
- *(deps)* Upgrade `jiff` to 1.0.1 in `matchmaker-mlua-bindings`

### 📚 Documentation

- Preset options, execute and template docs, and the ssh hosts preset

## [0.1.8] - 2026-11-19

### 🚀 Features

- Scrollable toast log, drawn at the outer edge of the ui from a new `[toast]` config section, with `Toast`, `ToastJoin` and `ClearToast` actions
- *(toast)* Copied!/failure toasts for `Copy` and `CopyAsync`, and background fetch toasts in git/switch
- *(toast)* Discriminant scoping, `retain`/`with_log`, and a replace-append option
- *(toast)* `match_separator_style` for the prefix separator
- *(config)* `source` renamed to `base`, still inheriting one level; an override whose `base` is empty is a patch that keeps the default preset
- *(config)* `BorderSetting` renamed to `FrameSetting` and `border` to `frame`, now with `style` and `border_style`
- *(config)* Partial padding definitions
- `ansi-*` 16-color theme presets
- *(binds)* Gate the editor behind `{file}`
- *(pager)* `mouse_horizontal_scroll` option in `PagerConfig`
- *(input)* `recenter_left_scroll_edge` scroll mode
- *(cli)* Alphabetic column names exposed as mode tags
- *(cli)* Numeric sort keys compared segment by segment, so durations sort chronologically
- *(cli)* `@help` pages the preset README or comment header
- Templates filled with post-processed content
- *(presets)* Pueue groups and tasks pickers
- *(presets)* Updated READMEs and new presets from Walker
- AI-generated Windows presets
- New `matchmaker-mlua-bindings` crate

### 🐛 Bug Fixes

- Various fixes
- Fix image bleed
- Fix header alignment
- More specific deserialization error messages
- Increment version on worker restart
- Cap and trim the prompt from the left
- *(binds)* `ctrl-backspace`/`alt-backspace` act as `DeleteWord` instead of `ctrl-h`
- *(overlay)* Gate mouse scrolling via `Overlay::allow_scroll`
- *(preview)* Layout bounds and show reporting
- *(cli)* Page the `ShowPreview` payload instead of the preview command
- *(cli)* Expand templates in `@file` payloads
- *(lib)* Honor `columns.names[].ignore` when matching
- *(preset)* Support paths in git presets (restore and grep)
- *(become)* Support lua payloads and resume the TUI when the command does not run
- *(results)* Keep row separators strictly between items
- *(clipboard)* Write OSC 52 to a terminal that cannot be captured
- *(tui)* Open `CONOUT$` with write access only

### 🚜 Refactor

- *(cli)* Use cba birs for config/state/tilde handling

### ⚡ Performance

- *(lib)* Avoid double `row_cache` clones and eager `row_widths` allocation

### 📚 Documentation

- Reorganize preset images and READMEs
- Update docs

### 🧪 Testing

- Make `resolve_relative` and lua output assertions platform-neutral
- Run lua payloads headlessly and give `--list` real state

### 🎨 Styling

- Lints

## [0.1.7] - 2026-10-29

### 🚀 Features

- *(presets)* AI generate presets (zellij)
- *(lib)* ScrollStrategy
- *(lib)* Termination signal propogation + iostream::auto
- *(lib)* Change default status visibility to hidden
- *(presets)* Mutagen preset, pager cb support, cfg fix
- *(presets)* Rename @Accept -> @return, zellij + pi improvements
- *(status)* Resolve interaction regions from template markers
- *(results)* Render row separators over empty rows after table draw
- *(lib)* Support % in field name
- *(lib)* Apply results.reverse to header/footer
- *(lib)* Adjust config defaults
- *(lib)* Frizbee backend
- *(presets)* Bat theme picker, preset picker update
- *(lib)* <MM_IMAGE> preview images
- *(cli)* Add --image helper for <MM_IMAGE> preview tokens
- *(image preview)* Svg (+ refactor)
- *(image preview)* Text + zoom
- *(preview)* Reduce image flicker, support header wrapping
- *(results)* results.delay_clear
- *(presets/git)* Support multi-selection in diff/show/compare/diffstat

### 🐛 Bug Fixes

- More specific mode binds now reliably shadow general binds
- Reduce idle cpu usage by removing spurious wakeups
- *(lib)* Width override triggered RESULTS_MIN_W
- *(render)* Prevent panic on HScroll with empty cells or preserved offsets
- Stacked columns row reversal

### 🚜 Refactor

- Execution strategies + cleanup

### 📚 Documentation

- Update README

## [0.1.6] - 2026-08-19

### 🚀 Features

- *(cli)* Context + --download fix
- *(lib)* Picker overlay improvements
- *(lib)* Store matcher in global to simplify lifetimes in API
- *(lib)* new BindDirective variant: OverrideTick(u8)
- *(presets)* Pi_extensions @prune
- *(cli)* Add tty redirect to pager using minus fork
- *(presets)* Zellij preset
- *(cli)* Experimental lua support v1 (under default feature mlua)

### 🐛 Bug Fixes

- Scroll_to_cursor bug on degenerate widths
- Documentation
- Indentation regions robust to wrapping
- Active_column maintains min width of 1 to guard against unintuitive empty display

## [Unreleased]

### 🚀 Features

- `ShowPreview` action pages the current preview command fullscreen (default
  `F11` / `ctrl-l`), replacing the old `@look` alias. Enabled by the new
  `pager` feature (default on); without it the output is piped into
  `MM_PAGER` → `$PAGER` → `less` → `more`.

## [0.1.5] - 2026-08-14

### 🚀 Features

- Fully configurable initial sorting + move PreprocessOptions to [matcher]
- Minor width algo refactor
- *(overlay)* Pass MMState to on_enable/handle_input/handle_action
- Test backend
- Cleaner api for setting hidden columns by reading from ResultsConfig
- Picker area border
- Word boundaries

### 🐛 Bug Fixes

- Various

## [0.1.4] - 2026-08-12

### 🚀 Features

- Further optimize rendering by skipping frames
- SortReverse action
- , instead of ||| for cli sequence value delimiter
- Parse numeric template specifiers as indices, remove names_from_zero, add 0 as specifier for default column, preset updates
- Debouncing improvements
- Change default quit code 1 -> 0
- Preset updates
- Update deps
- Switch nucleo dep from git patch to crates.io matchmaker-nucleo
- Add --list to run the populating command without starting the matcher
- Pickeroverlay
- *(lib)* Inputui border toggle
- Various improvements
- Add @ command syntax, move execute_async/become handlers to cli
- Refactored matchmaker-partial

### 🐛 Bug Fixes

- Available_width computation in width_limits
- Missed layout update + exclude png,jpg,gif from preset download
- Various

### 🚜 Refactor

- Move out handler definitions from lib to cli

### 📚 Documentation

- Sync config and action documentation; add preset listing

## [0.1.3] - 2026-07-03

- Various bugfixes

## [0.1.2] - 2026-07-03

### 🚀 Features

- Add a gutter index style for absolute indices, update git preset
- Sorting

### 🐛 Bug Fixes

- Misc

## [0.1.1] - 2026-07-01

### 🚀 Features

- Expand widths
- Draggable columns

## [0.1.0] - 2026-07-01

### 🚀 Features

- Change MM_OVERRIDE to specify first override instead of last, support patches for presets
- Refactor overlay api
- Improved kill scripts
- Update docs
- Improved download method
- Option to sort fn last in help display
- Improve default keybind compat
- Cargo-rx preset
- Prefs preset
- Rename CyclePreview to NextPreview/PrevPreview
- Positive min/max constraints on preview layout apply to content area
- Undocumented change to active column determination
- Improve help display sorting
- Reorganize exit codes/Become action
- Bind aliases
- Preset changes
- Tag based mode
- Update pi
- Full refactor

### 🐛 Bug Fixes

- Typos/ordering
- Various
- Various
- Various
- Various
- Various
- Disable column binds when not filtering
- Trace wrapping in binds resolution
- Use -- for shell safety

### 🚜 Refactor

- Split StatusUI apart from ResultsUI

### 🎨 Styling

- Formatter

## [0.0.42] - 2026-05-29

### 🚀 Features

- Demo mode on rg
- Copy action using osc52
- Emoji + unicode dict
- Copy action (sync)

## [0.0.41] - 2026-05-28

### 🐛 Bug Fixes

- column sizing regression

## [0.0.39] - 2026-05-28

### 🚀 Features

- Doc revisions
- Dictionary preset
- Improve mode binding resolution and display
- Results.min_wrap_width -> min_width

### ⚙️ Miscellaneous Tasks

- Remove old ps1 installer

## [0.0.38] - 2026-05-27

### 🐛 Bug Fixes

- Rendering bug

### 💼 Other

- cursor_next/prev now returns whether they caused a wraparound

### ⚙️ Miscellaneous Tasks

- Update release

## [0.0.37] - 2026-05-27

### ⚙️ Miscellaneous Tasks

- Update packaging naming

## [0.0.36] - 2026-05-27

### 🚀 Features

- Update win config

### ⚙️ Miscellaneous Tasks

- Setup cargo dist

## [0.0.35] - 2026-05-26

### 🚀 Features

- Adjust default colors for better visibility
- ExecuteAsync

### ⚙️ Miscellaneous Tasks

- Add gif

## [0.0.34] - 2026-05-26

### 🚀 Features

- Defaults for PAGER and EDITOR

### 🐛 Bug Fixes

- Bugfixes and improvements

## [0.0.33] - 2026-05-25

### 🚀 Features

- Refactor directory to use EnvValue, docs update
- Preview resizing (drag, expand, shrink)

### ⚙️ Miscellaneous Tasks

- Update screenshots

## [0.0.32] - 2026-05-25

### 🚀 Features

- Prefix_styles

### 🐛 Bug Fixes

- Preset tweaks
- fix BecomeSilent to correctly exit

## [0.0.32] - 2026-05-25

### 🚀 Features

- results.prefix_styles

### 🐛 Bug Fixes

- Preset tweaks
- fix BecomeSilent incorrect exit

## [0.0.31] - 2026-05-25

### 🚀 Features

- Doc update

### ⚙️ Miscellaneous Tasks

- Dep updates, preset tweaks

## [0.0.30] - 2026-05-25

### 🚀 Features

- Git-grep preset + more previewer configuration settings
- Support disabling of preview layout
- Git presets
- Preset downloading
- Better no_match/empty semantics
- Ssh, ps presets
- PushHeader, command.directory, improved ssh presets
- Env config, various improvements
- Improvements to preview tail, presets, and others
- Doc updates
- Trigger mode
- Bug fixes
- Doc updates, read MM_INDEX from env
- Config inheritance
- RunPreview action
- Improve help display
- Source envs for initial command
- Kube presets

### 🐛 Bug Fixes

- Various bug fixes and improvements
- Bugfixes
- Incorrect COLUMNS for preview
- Doc update
- More flexible download
- Click indexing
- Execute display + improved presets

### ⚙️ Miscellaneous Tasks

- Update ci

## [0.0.29] - 2026-05-18

## [0.0.29] - 2026-05-18

### 🚀 Features

- Clickable headers and status
- optimize mem footprint
- named overrides (`-o`)
- configurable previewer shell executor

## [0.0.27] - 2026-05-17

### 🚀 Features

- Smoother preview switching

## [0.0.26] - 2026-05-17

### 🚀 Features

- Preliminary windows support windows

### 🐛 Bug Fixes

- Correctly clear screen on exit for all layouts
- Autoscroll bugs
- Autoscroll oob panic

## [0.0.25] - 2026-05-15

### 🚀 Features

- Enable experimental features (i.e. sort controls) for github build
- Optional colors

### 🐛 Bug Fixes

- Don't use wildcard versions

### ⚙️ Miscellaneous Tasks

- Add justfile task runner

## [0.0.24] - 2026-03-24

### 🚀 Features

- Add command_input_separator specifically for splitting only non-piped input

### 🐛 Bug Fixes

- fix broken default config.toml splitting on null separator even for piped input

## [0.0.23] - 2026-03-22

### 🚀 Features

- Max_height
- Refactor styles to StyleSetting
- mimalloc

### 🐛 Bug Fixes

- Previewchange now emits correctly
- fixed broken config.toml

## [0.0.22] - 2026-03-18

- deps update
- refactor

## [0.0.21] - 2026-03-17

### 🚀 Features

- --override (layered configs)
- finish implementing header wrapping config option

## [0.0.20] - 2026-03-15

### 🐛 Bug Fixes

- Invisible columns

## [0.0.19] - 2026-03-14

### 🚀 Features

- reverted template braces [] -> {} for fzf compatibility
- improved docs

## [0.0.18] - 2026-03-13

### 🚀 Features

- moved autoscroll options to results.autoscroll
- autoscroll.end (--keep-right) in fzf.

## [0.0.17] - 2026-03-13

### 🚀 Features

- Rename alias prefix :: -> @.
- Update configs to work with newer syntax.

## [0.0.16] - 2026-03-13

### 🚀 Features

- PageUp -> HalfPageUp for more flexibility

### 🐛 Bug Fixes

- Fix panic in PreviewLayout
- Fix bug causing width sizer to not run

## [0.0.14] - 2026-03-11

- Regex capture groups
- `--doc` to display comprehensive help
- Improve (finalized) width sizing and autoscrolling
- Improved rg example and column switching

## [0.0.13] - 2026-03-11

### 🚀 Features

- Span template shrinkers, doc updates
- Reworked semantic triggers now behave like action aliases
- new actions: Transform, PrintKey, Store
- new example: ripgrep (in options.md)
- cli values now split on ||| instead of nesting level
- support StatusLine template in SetPrompt

## [0.0.12] - 2026-03-09

### 🚀 Features

- Cleaner help display
- Column styles
- Finalize templating
- `start.default_column` and `start.additional_commands`
- ExecuteSilent action
- various bugfixes and documentation

### Performance

- Streamline AppendOnly (preview synchronization) using arc-swap

## [0.0.10] - 2026-03-07

### 💼 Other

- fix cli parsing regressions

## [0.0.9] - 2026-03-07

### 🚀 Features

- Auto-scroll to first match index
- Hscroll
- Semantic aliases in keybinds
- Previewer pausing

### 💼 Other

- matchmaker-partial: support attr(clear) to clear all field attributes.
- various bugfixes

### 🚜 Refactor

- Switch to hashmaps for binds + value sort for display

## [0.0.8] - 2026-02-24

### 🚀 Features

- New actions
- dynamic rebinding
- --last-key now displays the last recorded key
- support --no-multi
- support various toggle/set actions (filtering, sorting, header and more).
- Enhance status line styling
- various bugfixes
- per-preview-layout borders
- hidden columns
- bugfixes
- Richer status line (support template and styling)

## [0.0.7] - 2026-02-22

### 🚀 Features

- matchmaker-partial: support recursive set in collections
- matchmaker-cli: support direct override of preview command (alias: px)
- matchmaker-cli: new aliases: see options.md

### 🚜 Refactor

- Move start and exit configs out from under MatcherConfig to top level

## [0.0.6] - 2026-02-22

### 🚀 Features

- Status template

### 🚜 Refactor

- Lints

## [0.0.4] - 2026-02-19

- Bugfix and documentation updates
- Align version cli and library versions

## [0.0.2] - 2026-02-18

- Various bugfixes and improvements
- New configuration options:
  - PreviewScrollSetting
  - print_template

## [0.0.1] - 2026-02-16

- Re-release as workspace crates.
