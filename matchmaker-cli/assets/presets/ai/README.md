# Pi and LLM pickers

Pickers for the [Pi coding agent](https://github.com/badlogic/pi-mono) and the
[llm](https://llm.datasette.io/) CLI: resume previous sessions, inspect model
options, and manage installed Pi extensions.

## Usage

```sh
mm -o ai/pi_sessions
mm -o ai/llm
mm -o ai/pi_extensions
```

Requirements: Python 3 (`python3` on Unix, `python` on Windows).

- `pi_sessions`: `jq` for the Unix previews, plus `node` for `@show`.
- `llm`: `llm` and the plugins that provide the models you use.
- `pi_extensions`: `pi`. Set `MM_EXTENSIONS_FILE` to use a different list, and
  `$EDITOR` to change which editor `@open` launches.

## Presets

### pi_sessions

Browse and resume Pi agent sessions.

Sessions are read from `~/.pi/agent/sessions`, one `*.jsonl` transcript per row.
The preview shows the session's first prompt, the model, token totals, and the
last response; a second tab breaks usage down with `session_stats.py`, and a
third shows the raw JSONL.

`<enter>` starts `pi` in the session's working directory with `--session`, while
`@return` (`alt-enter`) forks it. `@show` exports the session to HTML under
`/tmp/pi/html` and opens it, `@copy` copies the session id, and `@rm` deletes the
session file without asking.

![Pi agent session picker](./.README.assets/session-picker.png)

![Pi session preview](./.README.assets/session-picker-preview.png)

### llm

Pick an installed `llm` model.

`llm models --options` is split into one row per model, with the provider, model
id, aliases, default options, features, and attachments as columns; the last
three are comma-separated lists declared by the plugin. The preview runs the
same command for the selected model. When stdout is a terminal, `<enter>` sets
the selected model as the default; in a pipeline, accepting a row prints the
model name:

```sh
llm -m "$(mm -o ai/llm)" "Summarize this"
```

`@set default` (`ctrl-s`) runs `llm models default` on the selected row.

![llm model picker](./.README.assets/llm-model-picker.png)

### pi_extensions

Manage the Pi extensions listed in `~/.pi/agent/mm_extensions`.

The file is a line-oriented list of JSON extension definitions: a line starting
with `#` is disabled, an unprefixed line is enabled. When it is missing or
empty, the preset seeds it from the current global and project settings with
`pi_extensions_reconcile.py`, so the rows are a desired-state list rather than a
live view of Pi; run `@reconcile` (`ctrl-r`) after changing extensions
elsewhere.

`@accept` toggles the selected extensions, and `@set global`/`@set local` apply
the list to `~/.pi/agent/settings.json` or `.pi/settings.json`, then update and
reload the picker. `ctrl-n` installs a new extension from a
URL, `@rm` removes one from the list and runs `pi uninstall`, and `@prune`
(`alt-p`) uninstalls extensions that are installed but missing from the list.
`@prune`, `@rm`, and the apply actions confirm before changing anything.

![Pi extension manager](./.README.assets/extension-manager.png)
