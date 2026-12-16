# Mutagen sessions

Inspect and manage [Mutagen](https://mutagen.io/) sync sessions from one list.
The picker is useful when several folders are syncing continuously and you need
to see which session is paused, conflicted, or stuck.

## Usage

```sh
mm -o mutagen
```

Requirements: `mutagen`, Python 3 (`python3` on Unix, `python` on Windows) for
the conflict resolver, and `ssh`/`scp` when a session has a remote endpoint. The
diff viewer uses `git diff`.

Rows come from `mutagen sync list`; each row is one session, named by its
configured name or identifier. When stdout is a terminal, `<enter>` pages the
session's detailed configuration; in a pipeline, accepting a row prints the
session name. The preview tabs show the short status, a live
`mutagen sync monitor`, and the detailed configuration from
`mutagen sync list -l`.

`@flush` forces a synchronization cycle, `@pause` and `@resume` control the
session, and `@reset` clears the merge state and rescans. `@rm` terminates the
session after confirmation without deleting either endpoint's files.

`@resolve` walks each conflict and offers to keep Alpha (the local side) or Beta
(the remote side), show a diff, skip it, or quit; for an orphaned folder whose
other side was deleted but which still holds untracked files, it also offers to
delete the orphan. `@resolve alpha` and `@resolve beta` make the same choice for
every conflict without prompting per file, then flush the affected sessions. All
three overwrite or delete files and ask for confirmation before starting.
`@clean` only removes orphaned folders that still contain untracked or ignored
files.

Mutagen owns the sync state; the preset keeps no cache, and actions that change
a session reload the list.
