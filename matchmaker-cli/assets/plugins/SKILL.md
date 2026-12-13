---
name: matchmaker-presets
description: Creates, reviews, debugs, and ports Matchmaker (mm) TOML presets. Use when designing a fuzzy-search workflow, adding previews or keybindings, adapting commands for another shell, or testing a preset with mm.
compatibility: Requires the Matchmaker CLI and a TOML preset; Python-based presets additionally require Python 3.9+ unless they deliberately target another interpreter.
---

# Matchmaker preset authoring

Use this skill to build a complete, portable Matchmaker preset rather than a single command-line override. A preset turns a stream of lines into a small workflow: it defines how input is produced, how rows are split and matched, what previews show, and what actions keys trigger.

## Source of truth

Before inventing configuration keys, consult the version of Matchmaker being used:

```sh
mm --doc options
mm --doc binds
mm --doc template
# dump configuration
mm -o <preset_path> --dump-config | cat
```

If the request is ambiguous, clarify the input source, accepted output, target platforms, and whether the preset may modify files or execute destructive commands before writing it. You may be able to list existing presets on the user's system with `mm preset --list` and use them as examples.

## Preset model

A preset is layered onto Matchmaker's base configuration. It normally contains these sections in this order:

1. `base` (only when inheriting from another preset)
2. `[start]` and optional `[envs]`
3. `[columns]`, `[matcher]`, and UI sections such as `[query]`, `[results]`, `[header]`, and `[footer]`
4. `[previewer]` and `[preview]`
5. `[binds]`, with concrete key binds first and semantic aliases afterward

Use section comments to separate the input, UI, preview, and action portions. Keep the preset self-contained: a reader should be able to understand its input command, row format, preview behavior, and side effects without finding undocumented shell functions elsewhere. Shipped presets use both compact inline commands and sibling helper scripts; choose the simpler form that remains readable and testable.

### Input and output

- `start.command` produces the rows consumed by Matchmaker. Make its output deterministic and keep diagnostics off stdout; stdout is the data stream.
- Use `start.input_separator` when input items are separated by something other than newlines.
- Use `[envs]` for stable values shared by commands. An environment entry can also be command-backed with `value = ...`, `exec = true`, and `force = true` when deriving the value or requiring it to exist is intentional.
- Use `columns.split` (`'\t'`, `csv`, `tsv`, or a regex) when rows contain multiple fields. Give important fields names with `columns.names`; names must be alphanumeric.
- Put file paths in column 1 (a hidden column is fine) and name the column `file`: the defaults' editor binds (`@open`, `@open (2)`) are `{file}^^trigger` binds on `state.current.file`, and a `{name}^^` bind loads ungated only when a column with that name exists (dropped otherwise), so `ctrl-o`/`alt-o` vanish from help for presets without a `file` column. Override them with plain `@open`/`@open (2)` keys: preset binds merge after the defaults and the gated default strips to a plain bind. The Lua-flavored defaults implement both in Lua via `proc.exec`.
- Column order is load-bearing: reordering fields means updating `[header].content` entries, `columns.default`, positional templates (`{2}`, ...), and field order plus dedup/sort keys in any producing script.
- Set `matcher.trim`, `matcher.ansi`, and `start.skip_invalid_lines` deliberately rather than relying on defaults.
- Choose an explicit `start.output_template`, `start.output_separator`, or `start.on_accept` when the accepted value should differ from the displayed row.
- `start.command` and values in `[envs]` are **not** template-expanded. Templates belong in preview commands, bind actions, and output/accept hooks.
- Trailing arguments after `--` reach the populating command as positional parameters (`"$@"`, `"$1"`, ...) as well as templates such as `{$0}`. Forward them explicitly (for example `rg "$@"`) when the preset wraps a tool.
- Treat a preset's input command as a public interface. Quote paths, handle empty output, and return a useful non-zero status when the source cannot be read.

### Column-aligned headers

- `[header].content` accepts a list with one entry per column; entries align over their columns, so include **all columns, not just visible ones**. Hidden columns' entries are never displayed but still occupy their position.
- Use `header.header_lines = N` instead when the input command already emits its own header rows; those lines are consumed from input and never enter matching/selection.
- A picker whose input is only header lines still counts as empty.

### Inheritance and overrides

`base` can inherit from another preset. A common pattern for several related presets stored in the same folder (i.e. `git`) is to define a `base.toml` (in `git/`), and add `base = 'base.toml'` to each of the concrete presets (`git/restore.toml`).
Override only the fields that are intentionally different. Collections such as `preview.layout` are merged by position and then appended; binds override existing keys.

For small, optional tweaks on top of an existing preset without forking it (such as changing `@open` or switching matcher settings), use a patch preset under `patches/<name>.toml` (slashes in the preset name replaced by hyphens, e.g. `patches/git-status.toml`); `presets.toml` layers matching patches automatically.

## Templates

Matchmaker formats templates before executing preview and action commands. Formatted values are shell-quoted by Matchmaker unless the raw modifier is used.

| Template                                  | Meaning                                                              |
| ----------------------------------------- | -------------------------------------------------------------------- |
| `{}`                                      | Entire input line (every column, separator included), quoted         |
| `{=}`                                     | Entire input line, unquoted                                          |
| `{0}`                                     | Primary/default column, quoted                                       |
| `{=0}`                                    | Primary/default column, unquoted                                     |
| `{+}` / `{-}`                             | Full lines of all selected items, quoted / unquoted, space-separated |
| `{+0}` / `{-0}`                           | Primary column of all selected items, quoted / unquoted              |
| `{name}`, `{=name}`, `{+name}`, `{-name}` | Named-column forms                                                   |
| `{$0}`, `{$1}`                            | Trailing command-line arguments                                      |
| `{2..}`, `{..name}`                       | Column ranges                                                        |
| `{#}`, `{!}`                              | Current absolute index / active column                               |

The bare forms (`{}`, `{+}`, `{-}`) expand to the **whole** input line, not the primary column; `{}` is not a synonym for `{0}`. When input uses a non-printing separator (for example `columns.split = "\\x00"`), a bare form embeds that separator, so using it in an action script injects a NUL byte and the process fails with `nul byte found in provided data`. Select the column you mean (`{0}`, `{name}`) whenever a row has more than one field.

Prefer quoted forms when passing values as arguments. Use raw forms only when the receiving program explicitly expects a larger expression or a delimiter-free value. Never build a shell command by concatenating untrusted row data yourself when a Matchmaker template can do the quoting.

## Alternate interpreters (optional)

Commands run through the user's login shell — `$SHELL -c`, falling back to `/bin/sh` — unless `[start].shell` or `[previewer].shell` selects another interpreter. `$SHELL` is arbitrary (fish and nushell are valid), so a default-shell payload is portable only if it avoids shell-specific syntax; several shipped presets use Bash/Zsh arrays without setting `[start].shell` and therefore assume a POSIX-ish shell. When a preset selects an explicit interpreter, every command governed by that setting must be written in that interpreter's language. Setting a Python shell while leaving shell conditionals, pipes, or variable assignments in the command is a syntax error.

When an alternate interpreter receives a Matchmaker template, remember that the inserted value is still shell-quoted. For Python, parse a multi-value placeholder with `shlex.split` rather than a plain `.split()`:

```python
import shlex
items = shlex.split(r"""{+1}""")
```

TOML literal strings (`'''...'''`) pass backslashes through unchanged. Write the source language's intended escapes once; do not double them merely because the source is inside a TOML literal. Keep interpreter-specific guidance short and document the required executable (`python`, `python3`, `pwsh`, etc.) when the preset is not using the default shell.

With the default shell, prefer portable POSIX commands when the preset targets macOS and Linux. Do not assume GNU-only flags (`stat -c`, `sed -i`, `grep -P`, `readlink -f`) on macOS. If Windows is a target, either use an explicit cross-platform interpreter or provide a Windows-compatible command rather than silently relying on `/bin/sh`.

## Platform variants

A preset that cannot be written once for every OS ships one file per platform beside the shared one, named `<platform>.<name>.toml`:

```text
ps/main.toml          ps/win.main.toml
rg.toml               win.rg.toml
zellij/unix.session.toml
```

The prefixes are `win.` (also accepted as `windows.`), `macos.`, `linux.` and `unix.` (both unixes). A platform keeps the files prefixed for itself and ignores the others: `mm preset --list` lists one entry per preset (the variant shadows the plain file), and `-o <name>`, `base =` and `mm preset --download` resolve to this platform's spelling first and the plain file last. A preset that exists for one OS only may live in that OS's folder (`macos/`, `linux/`, `win/`) instead: `-o <name>` and `mm preset <name>` fall back to this platform's folder, and `mm preset --list` hides the folders of other platforms. Inside a prefixed file, write references so they read correctly after a download, which strips the prefix (`base = "base.toml"`). `base.toml` stays unselectable under any prefix, and a folder such as `themes/` is represented by its `main.toml`.

Shell payloads need a pin, because an empty `shell` falls to a startup heuristic that can find `cmd.exe` instead of PowerShell:

```toml
[start]
shell = ["powershell", "-NoProfile", "-Command"]

[previewer]
shell = ["powershell", "-NoProfile", "-Command"]
```

`[previewer] shell` governs `[[preview.layout]]` and `Preview(...)`; `[start] shell` governs `Execute*`, `Become*`, `Reload`, the `[start.command]` populator and `on_accept`. `Transform`, `TransformConfig`, `Copy`/`CopyAsync`, an `exec` `[envs]` entry and `start.directory` are captured rather than executed in place and always use the heuristic shell, so write those as `#!lua` and read values from `state`/`env` (placeholders are not substituted into a `#!lua` payload). A populator that only forwards a child's byte stream is better off with `cmd`, because Windows PowerShell decodes a native child's stdout through the console code page.

## Previews

Use one or more `[[preview.layout]]` entries for distinct views. Keep each command focused:

- A full definition/details view should show the selected item's relevant fields and report missing installations clearly.
- Use `mm pager` in place of `bat` (with `PG_LANG`/`PG_FILENAME` for stdin); don't override a command's own pager.

Note that `[preview]` and `[previewer]` are different sections. Consult `mm --doc options`.

## Binds and actions

Using semantic aliases for workflows creates self-documenting binds:

```toml
[binds]
"ctrl-r" = "@reload source" # help shows: ctrl-r = @reload source
"@reload source" = ["Reload", "Cancel"]
"?" = "SwitchPreview"
```

The other way of describing a bind is using traces. A token beginning with `#` parses as a description-only trace action (`#description`) that contributes no behavior; in help and debug output it is displayed in place of the raw actions that follow it:

```toml
[binds]
"@rm" = ["#kill", "ExecuteOrConfirm(…)", "Reload"]
```

Help output for `@rm` then reads as `kill` instead of the full shell payload, keeping long commands readable while documenting intent beside their definition. Both semantic aliases and traces create runtime documentation; packaging a long action into a semantic aliases allows for reuse across multiple actions, and can help keep the 'bind customization' section of the config cleaner for users who want to adjust it, but traces are more explicitly designed for describing sets of actions.

Guidelines:

- Prefer an action array for ordered operations such as `['ExecuteAsync(...)', 'Reload']`.
- Use `Execute` for a command that should return to Matchmaker, `Become` when the external program should replace Matchmaker, and `ExecuteOrConfirm` when a failure should be surfaced to the user.
- Use `ExecuteSilent`/`ExecuteAsync` when detached or asynchronous behavior is intentional.
- Make destructive operations opt-in and obvious. Confirm the exact selected paths before using `rm`, overwriting files, or changing persistent configuration.
- Keep aliases composable. A key should trigger an alias when the same workflow may later be attached to another key, event, or interaction region.
- Prefer to separate alias words with spaces (`@reload source`, `@add branch`) put a trailing modifier in parentheses (`@open (2)`, `@copy (all)`, `@switch (silent)`). Alias names accept alphanumerics plus `-_.:/+@$()`.
- Reuse the default config's semantic aliases (`@accept`, `@open`, `@rm`, `@copy`, `@next`, ...) instead of redefining standard workflows; define a bind only when behavior differs from the default.
- If you can send key inputs, `mm --test-keys` will output the name of actual key events.

## Scripts next to a preset

For non-trivial logic, prefer a small script beside the preset over a giant inline command. A payload whose first word starts with `@` references a sibling file; relative paths resolve against the preset's directory (the parent of `MM_OVERRIDE`):

```toml
[start]
command = "@./zellij.sh sessions"

[binds]
"@open" = "Execute(@open_item.sh {file})"
```

Choose the reference form deliberately:

- `@script args` runs the file with the configured shell (`start.shell` or `$SHELL`); write it in that shell's dialect.
- `@./script args` executes the file itself: the kernel honors its shebang and the file must be executable (`chmod +x`). Use this for interpreter-specific syntax or non-shell interpreters.
- `@script.lua args` runs on Matchmaker's internal Lua runtime (a fresh VM per run) with access to the `state`/`env` tables.

Templates expand in the arguments too (`Execute(@helper.py kill {+id})` passes one argument per selected id), and `{name}`-style placeholders are already shell-quoted, so write them bare. A payload that starts with `@` needs no environment variable to find its file: the path resolves against the preset directory.

Shell-only contexts cannot use `@`: `preview.layout[].command` and `ShowPreview(...)` payloads run through the preview shell, so they build the helper path inline.

To call a helper from inside a larger inline payload (rather than as the whole payload), resolve it from `MM_OVERRIDE`:

```sh
"$(dirname -- "$MM_OVERRIDE")"/helper.sh has-current-panes
```

Group related helpers into one script with subcommands, and document each subcommand's output shape in its header comment so preset files stay declarative. Keep helpers testable standalone: every subcommand should run correctly when invoked directly from a terminal.

Use the standard library when portability matters. Send data rows only to stdout; send progress, warnings, and diagnostics to stderr. Use atomic same-directory temporary files plus `os.replace`/`Path.replace` for updates so a failed write does not leave a truncated settings file. Validate JSON/TOML-derived input before replacing a user's configuration.

`MM_OVERRIDE` identifies the first applied override and is the reliable anchor for preset-local helpers. It may not be set when a helper is run directly, so provide a deliberate fallback or fail with an actionable message.

### Multi-preset rings

Related pickers can form a ring: each preset binds `@next` / `@prev` to `BecomeSilent(mm -o <sibling>)`, letting users cycle between workflows with one key pair. Guard edges that may have nothing to show with a probe subcommand in the shared script (exit 0 iff the target would list rows) and fall through to the next ring member otherwise. See `zellij/` (`session.toml`, `current.toml`, `layout.toml`, `other.toml`) for a four-preset example sharing a single `zellij.sh`.

## Patterns in shipped presets

Use the repository's presets as style references instead of treating one workflow as canonical:

- `rg.toml` shows a focused source command, ANSI input, regex capture columns, a raw output template, and a query-driven reload flow.
- `git/status.toml` shows inheritance with `base = 'base.toml'`, NUL-delimited input, several preview layouts, semantic aliases, and confirmation around destructive actions.
- `docker/containers.toml` shows sibling helper scripts, command-backed environment values, named columns, and previews that reuse a dispatcher.
- `csv.toml` shows the smallest useful preset: discover input, select a parser, set a header, and preview the active field.
- `ai/pi_sessions.toml` shows a larger multi-column browser with generated metadata, several preview layouts, and helper programs resolved relative to `MM_OVERRIDE`.
- `zellij/` (`session.toml`, `current.toml`, `layout.toml`, `other.toml`) shows a four-preset ring (`@next`/`@prev` navigation with skip-empty probes) sharing one subcommand-driven helper script referenced via `@./`.

Copy the pattern, not the incidental command names. Keep the preset's assumptions explicit and avoid adding UI or abstraction that the workflow does not need.

## A practical authoring workflow

1. **Define the contract.** Record the source command, row format, primary column, accepted output, side effects, target shells, and external dependencies.
2. **Build the smallest input preset.** Make `start.command` produce clean rows and verify it independently.
3. **Add columns and matching.** Configure `columns.split`, names, default column, sort behavior, and ANSI/trim handling.
4. **Add previews.** Start with one reliable layout, then add alternate layouts. Configure `[previewer].shell` if the layout interpreter differs from the default.
5. **Add safe actions.** Put reusable workflows behind semantic aliases and use templates for selected values.
6. **Add scripts only where needed.** Keep helpers focused, use `MM_OVERRIDE` for sibling paths, and separate stdout data from stderr diagnostics.
7. **Exercise non-interactively.** Use `mm --list` to run the start command, `mm --list='N-M'` to render a preview layout, and `mm --list='N@alias'` to exercise a bind alias. `N` is the item's **matcher** index, not its line number in the start output: with an empty query the matcher reorders rows (shortest first), so read `mm --list` to pick the index you want. `--list` may warn that it is "ignoring trailing arguments" when args are supplied, but they still reach `start.command` and templates — the warning is spurious in this mode. The exact `--list` forms are shown by `mm --help`.
8. **Exercise interactively.** Check empty input, one row, many rows, long rows, quotes, backslashes, Unicode, multiple selections, missing files, and command failures.
9. **Check portability and idempotency.** Test on every promised OS/interpreter, run file-rewriting actions twice, and confirm the second run makes no further changes.
10. **Document dependencies.** State required commands, environment variables, config locations, keybindings, and destructive behavior next to the preset or in its README.

Useful checks:

```sh
mm --help
mm --doc options
mm --doc binds
mm --doc template
mm -o path/to/preset.toml --list
mm -o path/to/preset.toml --list='0-0'
mm -o path/to/preset.toml --list='0@alias'
```

Use a temporary `HOME`, settings directory, and input file for tests that mutate state. Do not test a new reconciliation or settings-writing preset directly against a user's real configuration until the creation, existing-file, malformed-input, blank-line, and idempotency cases pass in a throwaway directory.

## Common failure modes

- **Rows are polluted with diagnostics:** a start command wrote status text to stdout. Move it to stderr.
- **A Python preset reports a syntax error:** shell code is still present, or a TOML literal string contains doubled backslashes.
- **Preview works in one layout but not another:** `[start].shell` was set but `[previewer].shell` was not.
- **A selected path is split incorrectly:** use `{+column}` plus `shlex.split`, not a plain `.split()`.
- **A template is printed literally:** it was placed in `start.command` or `[envs]`, where templates are not expanded.
- **A script fails with `nul byte found in provided data`:** a bare `{}`/`{+}`/`{-}` placeholder inserted a raw NUL-separated line; use a column form (`{0}`, `{name}`).
- **`--list='N…'` renders the wrong item:** `N` is matcher order, not input line order; read `mm --list` for the index.
- **The helper cannot be found:** use `MM_OVERRIDE` and `Path.with_name`, not `$PWD` or an assumed install directory.
- **An update destroys a file:** validate the complete new content and write atomically in the target file's directory.
- **A command works on Linux but not macOS:** it depends on GNU utilities, Bash-only syntax, or a non-portable `stat`/`sed`/`grep` flag.
- **A script works from the terminal but fails under mm:** it was written for one interpreter while the payload runs it under another (the configured shell); reference it as `@./script` so its shebang selects the interpreter.
- **A bind shows raw shell in help output:** give the action array a leading `#description` trace.
- **`ctrl-o` / `alt-o` do nothing and appear nowhere in help:** the preset has no column named `file`, so the gated editor binds are inactive. Name the path column `file`, or define your own binds.
- **A command works only in one environment:** document its required tools, shell, variables, working directory, and config files, or provide a fallback.
