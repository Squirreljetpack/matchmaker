# Processes

Browse the process table, inspect a process tree, its resource usage and its
sockets, then signal or kill the selected processes.

## Usage

```sh
mm -o ps
mm -o ps -- 8080
mm preset --download ps
```

The second form opens the sockets tab with the query prefilled with `8080`, so
the picker starts on the connections that mention that port. A non-numeric first
argument is ignored and the process tab opens as usual.

Requirements: `ps`, plus `pstree` (falling back to `ps --forest`), `top`, and
`lsof` for the previews; a missing tool leaves its tab empty. On Windows the
preset needs only PowerShell 5.1, which Windows 10 and 11 ship.

Rows come from `ps -eo pgid,pid,user,%cpu,vsz,rss,etime,stat,command`, split on
runs of spaces, and the command is the default search column. The header is the
label `[procs]`, so the column order is not otherwise on screen: `pgid` is the
process group id (normally led by the shell that started the job), `vsz` and
`rss` are virtual and resident memory in KiB, `etime` is elapsed wall-clock time
since start, and `stat` carries the state and flags (`S` sleeping, `R` running,
`Z` zombie, `+` in the foreground, `s` session leader). A second header tab
lists listening and connected sockets, and the previews show the process tree,
live resource usage (`top -b -p`), and the selected process's open files and
sockets (`lsof -p`).

When stdout is a terminal, `<enter>` copies the selected PIDs and closes the
picker; when piped, it prints them one per line, so the picker also works in a
pipeline. `@return` prints the active column of the selection.

The kill binds signal the selection, its group leader, or its whole process
group (`ctrl` for `SIGTERM`, `alt` for `SIGKILL`). A single row is signalled
immediately, a multi-row selection asks first. A process counts as gone once it
exits or becomes a zombie: targets are waited on for `MM_KILL_TIMEOUT` seconds
(default `1`) and survivors are reported as `Failed:`.

On Windows the same `mm -o ps` resolves to `win.main.toml`, with six columns
that have a cheap equivalent: `PID`, `PPID`, `CPU` (cumulative seconds, like
`TIME+`), `MEM` (working set in MiB), `ELAPSED`, and `COMMAND`. There is no
`USER`, `STAT`, or sampling preview; the previews show the process's details,
its direct children, and its sockets, with the socket tab keeping `PID` first
followed by `STATE`, `LOCAL`, `REMOTE`, `PROTO`, and `PROCESS`, so the kill binds
work from either tab. Windows has no signals or process groups, so
`Stop-Process` (`ctrl-k`) and `taskkill /PID /F` (`alt-k`) stand in, the group
binds are absent, and every kill asks for confirmation.

![Process picker](./.README.assets/ps.png)
