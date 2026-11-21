# Tabby model selector

List the models, LoRAs, and embeddings available to a
[Tabby](https://github.com/TabbyML/tabby) server, including local model
directories, and load or unload them from one picker.

## Usage

```sh
mm -o misc/tabby-select
```

Requirements: `zsh`, `curl`, `jq`, and `fd`; the preview can use `fs`, `fx`, and
`ds` when installed. Set `TABBY_API_KEY`, since the picker refuses to start
without it. The server defaults to `http://localhost:5000/tabby`; `TS_ADDRESS`
points it elsewhere. Local files are read from `$LLMdir` (default `~/models`),
specifically `models/exl2`, `loras`, and `embeddings`.

The start command merges local entries with the API's model, LoRA, and embedding
lists, local entries winning on a name collision; the type column distinguishes
local `model`, `lora`, and `embedding` entries from their `api-*` counterparts.

`<enter>` loads the selection after confirmation: API entries by name, local
entries from defaults plus an optional `tabby.json` beside the model or in the
LoRA/embedding directory. `ctrl-u` unloads a model, `alt-u` an embedding, and
`alt-shift-u` a LoRA.

The preview shows the local directory when `fs` is available, the API status,
and the raw `/v1/model` response; `alt-l` previews a local entry's `README.md`,
`f2` shows disk usage, and `?` cycles preview layouts.
