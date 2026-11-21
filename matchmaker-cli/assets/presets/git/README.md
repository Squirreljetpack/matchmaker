# Git

Interactive Git workflows sharing one keymap: review and stage changes, restore
files or commits from history, switch refs, and search historical diffs. The
pickers are meant to be used inside a repository and can be cycled without
leaving Matchmaker.

## Usage

```sh
mm -o git/status
mm -o git/restore
mm -o git/restore -- src/
mm -o git/switch
mm -o git/grep
```

Requirements: `git` and `awk`. `$EDITOR` edits files from `@open` and rebase
messages. The presets change directory to the repository root, so they work from
any subdirectory. `git/browse.toml` is an override fragment for other presets,
not a standalone picker.

## Presets

### `status`

Review and act on working-tree changes.

Each row is a changed path with its status code. `<enter>` stages the selection,
or unstages it when every selected path is already fully staged. The preview
tabs show the unstaged diff, the staged diff, and the file's history.

`@commit` prompts for a message, and `alt-c` stages everything first. `@restore`
returns the selection to `HEAD`, `@stash` stashes it with an optional message,
and `@rm` deletes the files from disk; those ask for confirmation, while
`@untrack` only runs `git rm --cached`. `@next` opens `restore`, and `@prev`
wraps around to `grep`.

### `restore`

Restore a file or revision from history, a stash, or the reflog.

The optional pathspec limits both the history and the restore target. The tabs
are history (`git log`), stashes, all refs, and reachable refs; a history row is
a ref with its short hash, commit date, and subject. `<enter>` checks the
selected ref or path into the working tree without moving `HEAD`; if the
affected files are dirty it offers to proceed, stash them, or cancel.

`@reset` is the history-rewriting action: on a commit it resets `HEAD` and asks
for mixed, soft, or hard; on a stash it applies the stash and offers to drop,
preserve, or revert it. `@clean` (`@rm`) stashes all changes or squashes selected
commits on the history tab, drops a stash on the stash tab, and runs reflog
expiration plus GC on the ref tabs. Tagging, renaming, fixup/reordering,
rebasing, and diff comparisons are available as well; the destructive variants
ask first. `@next` opens `switch`, and `@prev` returns to `status`.

![Restore history picker](./.README.assets/restore-history.png)

![Stash picker](./.README.assets/restore-stash.png)

### `switch`

Switch to a branch, tag, remote ref, or cached ref.

The tabs are local branches, tags, remote refs from `git ls-remote`, and cached
refs. `<enter>` switches to the selection, offering to continue or stash a dirty
working tree. Remote branches create or update a local tracking branch, while
tags and arbitrary refs detach `HEAD`. `@update` fetches or pulls the current
tab's refs, and `@delete` deletes branches, tags, or remote refs after
confirmation; `@rename`, `@add_remote`, `@add_branch`, and `@copy_remote` cover
the other ref maintenance. `@next` opens `grep`, and `@prev` returns to
`restore`.

### `grep`

Search added and removed lines across repository history.

`git log -Dp` produces one row per changed line, with the commit, file, and line
text. The previews show the commit summary, that commit's diff for the file, and
the file contents at that revision. `<enter>` prints the selected change, so the
picker also works as a historical grep to pipe into another command; it only
reads history. `@next` opens `restore` when the working tree is clean and
`status` otherwise, and `@prev` returns to `switch`.

![Git history grep](./.README.assets/grep-help.png)

![Grep diff preview](./.README.assets/grep-diff.png)
