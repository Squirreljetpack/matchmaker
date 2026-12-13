# System packages

Browse installed and repository packages, inspect metadata, owned files, and
reverse dependencies, open project homepages, and install or remove packages
through your distro's package manager.

## Usage

```sh
mm -o packages/pacman
mm -o packages/apt
mm -o packages/dnf
```

Requirements: `sudo` and `xdg-open` for `@open`.

- `pacman`: `pacman`, plus `paru` or `yay` when installed and optionally
  `pactree` / `paccache` from `pacman-contrib`.
- `apt`: `dpkg-query`, `apt-cache`, `dpkg`, and `apt-get`.
- `dnf`: `rpm` and `dnf`.

The pickers share `<enter>` to install the selection, `@rm` to remove it after
confirmation, `@open` for the package homepage, and `@refresh` (`F5` / `alt-u`)
to sync the package database.

## Presets

### `pacman`

Browse and manage Arch Linux packages.

`@reload`/`@reload (2)` cycle between explicitly installed packages
(`pacman -Qe`), all installed (`pacman -Q`), and all sync repository packages
(`pacman -Sl`). Previews show `pacman -Qi`/`-Si` metadata, `pacman -Ql`/`-Fl`
file lists, and reverse dependencies via `pactree -r`. `<enter>` installs through
`paru`/`yay` when available or `sudo pacman -S --needed`, `@rm` runs
`sudo pacman -Rns` after confirmation, and `@clean` (`ctrl-x`) prunes the package
cache.

### `apt`

Browse and manage Debian/Ubuntu packages.

Cycles between installed packages (`dpkg-query`) and all known packages
(`apt-cache pkgnames`). Previews show `apt-cache show`, `dpkg -L`, and
`apt-cache rdepends --installed`. `<enter>` runs `sudo apt-get install`, and
`@rm` prompts before `sudo apt-get remove`.

### `dnf`

Browse and manage Fedora/RHEL packages.

Cycles between installed RPMs (`rpm -qa`) and available repository packages
(`dnf list --available`). Previews show `rpm -qi`/`dnf info`, `rpm -ql`, and
installed reverse dependencies via `dnf repoquery --whatrequires`. `<enter>` runs
`sudo dnf install`, and `@rm` prompts before `sudo dnf remove`.
