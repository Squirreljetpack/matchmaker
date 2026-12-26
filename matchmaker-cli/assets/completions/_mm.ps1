
using namespace System.Management.Automation
using namespace System.Management.Automation.Language

Register-ArgumentCompleter -Native -CommandName 'mm' -ScriptBlock {
    param($wordToComplete, $commandAst, $cursorPosition)

    $commandElements = $commandAst.CommandElements
    $command = @(
        'mm'
        for ($i = 1; $i -lt $commandElements.Count; $i++) {
            $element = $commandElements[$i]
            if ($element -isnot [StringConstantExpressionAst] -or
                $element.StringConstantType -ne [StringConstantType]::BareWord -or
                $element.Value.StartsWith('-') -or
                $element.Value -eq $wordToComplete) {
                break
        }
        $element.Value
    }) -join ';'

    $completions = @(switch ($command) {
        'mm' {
            [CompletionResult]::new('-o', '-o', [CompletionResultType]::ParameterName, 'Paths without a toml extension refer to a preset')
            [CompletionResult]::new('--override', '--override', [CompletionResultType]::ParameterName, 'Paths without a toml extension refer to a preset')
            [CompletionResult]::new('-C', '-C ', [CompletionResultType]::ParameterName, 'Context lines rolled into each item')
            [CompletionResult]::new('--list', '--list', [CompletionResultType]::ParameterName, 'Test a preset (see `mm --doc other`)')
            [CompletionResult]::new('-d', '-d', [CompletionResultType]::ParameterName, 'Display built-in documentation')
            [CompletionResult]::new('--doc', '--doc', [CompletionResultType]::ParameterName, 'Display built-in documentation')
            [CompletionResult]::new('-F', '-F ', [CompletionResultType]::ParameterName, 'Run in fullscreen')
            [CompletionResult]::new('--test-keys', '--test-keys', [CompletionResultType]::ParameterName, 'test-keys')
            [CompletionResult]::new('--last-key', '--last-key', [CompletionResultType]::ParameterName, 'Print the last key pressed in the last `mm` run')
            [CompletionResult]::new('--no-read', '--no-read', [CompletionResultType]::ParameterName, 'Force the default command to run')
            [CompletionResult]::new('-q', '-q', [CompletionResultType]::ParameterName, 'Reduce the verbosity level')
            [CompletionResult]::new('-v', '-v', [CompletionResultType]::ParameterName, 'Increase the verbosity level')
            [CompletionResult]::new('--help', '--help', [CompletionResultType]::ParameterName, 'help')
            [CompletionResult]::new('-V', '-V ', [CompletionResultType]::ParameterName, 'Print version')
            [CompletionResult]::new('--version', '--version', [CompletionResultType]::ParameterName, 'Print version')
            [CompletionResult]::new('config', 'config', [CompletionResultType]::ParameterValue, 'Inspect, validate, or dump configuration files')
            [CompletionResult]::new('preset', 'preset', [CompletionResultType]::ParameterValue, 'List, download, or resolve presets')
            [CompletionResult]::new('image', 'image', [CompletionResultType]::ParameterValue, 'Print the token for an image for use with the preview image protocol')
            [CompletionResult]::new('pager', 'pager', [CompletionResultType]::ParameterValue, 'built-in pager (see `mm --doc pager`)')
            break
        }
        'mm;config' {
            [CompletionResult]::new('-q', '-q', [CompletionResultType]::ParameterName, 'Reduce the verbosity level')
            [CompletionResult]::new('-v', '-v', [CompletionResultType]::ParameterName, 'Increase the verbosity level')
            [CompletionResult]::new('--help', '--help', [CompletionResultType]::ParameterName, 'help')
            [CompletionResult]::new('paths', 'paths', [CompletionResultType]::ParameterValue, 'Show resolved configuration paths')
            [CompletionResult]::new('dump', 'dump', [CompletionResultType]::ParameterValue, 'Write default templates (TTY) or print resolved config (piped)')
            [CompletionResult]::new('check', 'check', [CompletionResultType]::ParameterValue, 'Validate config.toml and pager.toml')
            break
        }
        'mm;config;paths' {
            [CompletionResult]::new('-q', '-q', [CompletionResultType]::ParameterName, 'Reduce the verbosity level')
            [CompletionResult]::new('-v', '-v', [CompletionResultType]::ParameterName, 'Increase the verbosity level')
            [CompletionResult]::new('--help', '--help', [CompletionResultType]::ParameterName, 'help')
            break
        }
        'mm;config;dump' {
            [CompletionResult]::new('-q', '-q', [CompletionResultType]::ParameterName, 'Reduce the verbosity level')
            [CompletionResult]::new('-v', '-v', [CompletionResultType]::ParameterName, 'Increase the verbosity level')
            [CompletionResult]::new('--help', '--help', [CompletionResultType]::ParameterName, 'help')
            break
        }
        'mm;config;check' {
            [CompletionResult]::new('-q', '-q', [CompletionResultType]::ParameterName, 'Reduce the verbosity level')
            [CompletionResult]::new('-v', '-v', [CompletionResultType]::ParameterName, 'Increase the verbosity level')
            [CompletionResult]::new('--help', '--help', [CompletionResultType]::ParameterName, 'help')
            break
        }
        'mm;preset' {
            [CompletionResult]::new('--download', '--download', [CompletionResultType]::ParameterName, 'Download all presets from GitHub, or a specific subfolder / preset file')
            [CompletionResult]::new('--list', '--list', [CompletionResultType]::ParameterName, 'List installed presets')
            [CompletionResult]::new('-q', '-q', [CompletionResultType]::ParameterName, 'Reduce the verbosity level')
            [CompletionResult]::new('-v', '-v', [CompletionResultType]::ParameterName, 'Increase the verbosity level')
            [CompletionResult]::new('--help', '--help', [CompletionResultType]::ParameterName, 'help')
            break
        }
        'mm;image' {
            [CompletionResult]::new('-q', '-q', [CompletionResultType]::ParameterName, 'Reduce the verbosity level')
            [CompletionResult]::new('-v', '-v', [CompletionResultType]::ParameterName, 'Increase the verbosity level')
            [CompletionResult]::new('--help', '--help', [CompletionResultType]::ParameterName, 'help')
            break
        }
        'mm;pager' {
            [CompletionResult]::new('-q', '-q', [CompletionResultType]::ParameterName, 'Reduce the verbosity level')
            [CompletionResult]::new('-v', '-v', [CompletionResultType]::ParameterName, 'Increase the verbosity level')
            [CompletionResult]::new('--help', '--help', [CompletionResultType]::ParameterName, 'help')
            break
        }
    })

    $completions.Where{ $_.CompletionText -like "$wordToComplete*" } |
        Sort-Object -Property ListItemText
}
