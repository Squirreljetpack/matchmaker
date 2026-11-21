# Linux presets

Desktop settings panels, local accounts and their last login, and the shared
libraries installed on the system.

## Usage

```sh
mm -o linux/prefpanes
mm -o linux/users
mm -o linux/libs
```

Requirements: `bash`, `find`, `grep`, `sed`, and `sort`; the `prefpanes.sh` and
`icons.sh` helpers sit next to the presets.

- `users`: `getent`, `id`, and `last`; `lastlog` is used when installed.
- `libs`: `ldconfig`, `fd`, and `path-links`.

## Presets

### `prefpanes`

Find and launch the settings panels installed on the desktop.

`prefpanes.sh` reads `.desktop` entries from `/usr/share/applications`,
`/usr/local/share/applications`, and `~/.local/share/applications`, keeps the
ones whose `Categories` contain `Settings`, and skips entries with no name or no
executable. With `XDG_CURRENT_DESKTOP` set, `OnlyShowIn` and `NotShowIn` filter
the list; otherwise every Settings entry is shown, including panels for another
desktop environment. `%`-style field codes are stripped from `Exec`.

Each row is one panel, described by the entry's comment or `Settings`. The
preview shows its icon and command; `icons.sh` resolves `Icon` names through the
desktop's theme, the themes it inherits, and `hicolor`, preferring scalable
icons and the plain name over its `-symbolic` twin. A panel whose icon is not
installed simply has none.

`<enter>` runs the panel's `Exec` line and exits Matchmaker, so this picker is a
launcher: it does not modify any setting itself.

### `users`

Inspect local accounts and their last login.

`getent passwd` lists every account in the user database, including system
accounts whose shell is `/usr/bin/nologin`. The preview shows the account's
groups, its passwd fields (uid, gid, GECOS, home, shell), and its last login from
`lastlog -u` when that command exists, or the latest `last -n 1` entry
otherwise.

`<enter>` prints the user name; nothing here modifies accounts or logs.

### `libs`

Browse shared libraries from the dynamic linker cache or from a filesystem scan.

Rows are the `ldconfig -p` lines without header, footer, and leading tabs:
`libz.so.1 (libc6,x86-64) => /usr/lib/libz.so.1`. `@next`/`@prev` switch to
`fd -t f -t l '\.(so|dll|dylib)(\.[\d\.]+)?$' /`, whose rows are plain absolute
paths; the prompt names the active source (`ldconfig>` or `find *.so>`), and
`-t l` keeps the versioned soname symlinks.

The preview lists the symlink chain of the path after `=>`, or of the whole row.
`<enter>` prints that path, one per line for a multi-selection, so the
`name (arch) =>` prefix never reaches the output.
