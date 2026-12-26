# Print an optspec for argparse to handle cmd's options that are independent of any subcommand.
function __fish_mm_global_optspecs
    string join \n o/override= F test-keys last-key no-read C= q v list= d/doc= help V/version
end

function __fish_mm_needs_command
    # Figure out if the current invocation already has a command.
    set -l cmd (commandline -opc)
    set -e cmd[1]
    argparse -s (__fish_mm_global_optspecs) -- $cmd 2>/dev/null
    or return
    if set -q argv[1]
        # Also print the command, so this can be used to figure out what it is.
        echo $argv[1]
        return 1
    end
    return 0
end

function __fish_mm_using_subcommand
    set -l cmd (__fish_mm_needs_command)
    test -z "$cmd"
    and return 1
    contains -- $cmd[1] $argv
end

complete -c mm -n "__fish_mm_needs_command" -s o -l override -d 'Paths without a toml extension refer to a preset' -r -F
complete -c mm -n "__fish_mm_needs_command" -s C -d 'Context lines rolled into each item' -r
complete -c mm -n "__fish_mm_needs_command" -l list -d 'Test a preset (see `mm --doc other`)' -r
complete -c mm -n "__fish_mm_needs_command" -s d -l doc -d 'Display built-in documentation' -r -f -a "options\t''
binds\t''
template\t''
execute\t''
other\t''
pager\t''
image\t''"
complete -c mm -n "__fish_mm_needs_command" -s F -d 'Run in fullscreen'
complete -c mm -n "__fish_mm_needs_command" -l test-keys
complete -c mm -n "__fish_mm_needs_command" -l last-key -d 'Print the last key pressed in the last `mm` run'
complete -c mm -n "__fish_mm_needs_command" -l no-read -d 'Force the default command to run'
complete -c mm -n "__fish_mm_needs_command" -s q -d 'Reduce the verbosity level'
complete -c mm -n "__fish_mm_needs_command" -s v -d 'Increase the verbosity level'
complete -c mm -n "__fish_mm_needs_command" -l help
complete -c mm -n "__fish_mm_needs_command" -s V -l version -d 'Print version'
complete -c mm -n "__fish_mm_needs_command" -a "config" -d 'Inspect, validate, or dump configuration files'
complete -c mm -n "__fish_mm_needs_command" -a "preset" -d 'List, download, or resolve presets'
complete -c mm -n "__fish_mm_needs_command" -a "image" -d 'Print the token for an image for use with the preview image protocol'
complete -c mm -n "__fish_mm_needs_command" -a "pager" -d 'built-in pager (see `mm --doc pager`)'
complete -c mm -n "__fish_mm_using_subcommand config; and not __fish_seen_subcommand_from paths dump check" -s q -d 'Reduce the verbosity level'
complete -c mm -n "__fish_mm_using_subcommand config; and not __fish_seen_subcommand_from paths dump check" -s v -d 'Increase the verbosity level'
complete -c mm -n "__fish_mm_using_subcommand config; and not __fish_seen_subcommand_from paths dump check" -l help
complete -c mm -n "__fish_mm_using_subcommand config; and not __fish_seen_subcommand_from paths dump check" -f -a "paths" -d 'Show resolved configuration paths'
complete -c mm -n "__fish_mm_using_subcommand config; and not __fish_seen_subcommand_from paths dump check" -f -a "dump" -d 'Write default templates (TTY) or print resolved config (piped)'
complete -c mm -n "__fish_mm_using_subcommand config; and not __fish_seen_subcommand_from paths dump check" -f -a "check" -d 'Validate config.toml and pager.toml'
complete -c mm -n "__fish_mm_using_subcommand config; and __fish_seen_subcommand_from paths" -s q -d 'Reduce the verbosity level'
complete -c mm -n "__fish_mm_using_subcommand config; and __fish_seen_subcommand_from paths" -s v -d 'Increase the verbosity level'
complete -c mm -n "__fish_mm_using_subcommand config; and __fish_seen_subcommand_from paths" -l help
complete -c mm -n "__fish_mm_using_subcommand config; and __fish_seen_subcommand_from dump" -s q -d 'Reduce the verbosity level'
complete -c mm -n "__fish_mm_using_subcommand config; and __fish_seen_subcommand_from dump" -s v -d 'Increase the verbosity level'
complete -c mm -n "__fish_mm_using_subcommand config; and __fish_seen_subcommand_from dump" -l help
complete -c mm -n "__fish_mm_using_subcommand config; and __fish_seen_subcommand_from check" -s q -d 'Reduce the verbosity level'
complete -c mm -n "__fish_mm_using_subcommand config; and __fish_seen_subcommand_from check" -s v -d 'Increase the verbosity level'
complete -c mm -n "__fish_mm_using_subcommand config; and __fish_seen_subcommand_from check" -l help
complete -c mm -n "__fish_mm_using_subcommand preset" -l download -d 'Download all presets from GitHub, or a specific subfolder / preset file' -r
complete -c mm -n "__fish_mm_using_subcommand preset" -l list -d 'List installed presets'
complete -c mm -n "__fish_mm_using_subcommand preset" -s q -d 'Reduce the verbosity level'
complete -c mm -n "__fish_mm_using_subcommand preset" -s v -d 'Increase the verbosity level'
complete -c mm -n "__fish_mm_using_subcommand preset" -l help
complete -c mm -n "__fish_mm_using_subcommand image" -s q -d 'Reduce the verbosity level'
complete -c mm -n "__fish_mm_using_subcommand image" -s v -d 'Increase the verbosity level'
complete -c mm -n "__fish_mm_using_subcommand image" -l help
complete -c mm -n "__fish_mm_using_subcommand pager" -s q -d 'Reduce the verbosity level'
complete -c mm -n "__fish_mm_using_subcommand pager" -s v -d 'Increase the verbosity level'
complete -c mm -n "__fish_mm_using_subcommand pager" -l help
