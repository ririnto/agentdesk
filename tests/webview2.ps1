using namespace System.Windows.Automation

param([Parameter(Mandatory)][string]$Application)
$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName UIAutomationClient, UIAutomationTypes

# A WebView2 profile override does not redirect Tauri's application data.
if ($env:RUNNER_ENVIRONMENT -ne 'github-hosted' -or (Test-Path "$env:APPDATA\com.ririnto.agentdesk\workspace-v1.json")) {
    throw 'Run only on a fresh hosted Windows runner.'
}

function Find-Control($Type, $Name, $ExpectedValue = $null) {
    $condition = [PropertyCondition]::new([AutomationElement]::ControlTypeProperty, $Type)
    $timer = [Diagnostics.Stopwatch]::StartNew()
    do {
        $controls = $window.FindAll([TreeScope]::Descendants, $condition)
        foreach ($control in $controls) {
            if ($control.Current.Name -like $Name -and $control.Current.IsEnabled) {
                if ($null -ne $ExpectedValue -and $control.GetCurrentPattern([ValuePattern]::Pattern).Current.Value -cne $ExpectedValue) { continue }
                Write-Host $Name ($control.GetSupportedPatterns().ProgrammaticName -join ', ')
                return $control
            }
        }
    } while ($timer.Elapsed.TotalSeconds -lt 15)
    $tree = $window.FindAll([TreeScope]::Descendants, [Condition]::TrueCondition)
    $tree | Select-Object -First 40 | ForEach-Object {
        Write-Host $_.Current.ControlType.ProgrammaticName $_.Current.Name
    }
    throw "Missing $Name in $($Type.ProgrammaticName)"
}

function Invoke-Button($Name) {
    $button = Find-Control ([ControlType]::Button) $Name
    # WebView2 exposes aria-pressed worktree buttons as toggles.
    $toggle = $null
    if ($button.TryGetCurrentPattern([TogglePattern]::Pattern, [ref]$toggle)) {
        $toggle.Toggle()
    } else {
        $button.GetCurrentPattern([InvokePattern]::Pattern).Invoke()
    }
}

function Field($Name, $ExpectedValue = $null) {
    $edit = Find-Control ([ControlType]::Edit) $Name $ExpectedValue
    return $edit.GetCurrentPattern([ValuePattern]::Pattern)
}

function Start-AgentDesk($ChildPath) {
    # Keep the process handle so Windows PowerShell can read ExitCode after shutdown.
    $start = [Diagnostics.ProcessStartInfo]::new($Application)
    $start.UseShellExecute = $false
    $start.CreateNoWindow = $true
    $start.EnvironmentVariables['PATH'] = $ChildPath
    $script:app = [Diagnostics.Process]::Start($start)
    # The debug build starts as a console process before Tauri creates its window.
    if (![Threading.SpinWait]::SpinUntil([Func[bool]]{ $app.Refresh(); $app.HasExited -or $app.MainWindowTitle -eq 'AgentDesk' }, 15000)) {
        throw 'Missing AgentDesk window'
    }
    if ($app.HasExited) { throw "AgentDesk exited during startup: $($app.ExitCode)" }
    $script:window = [AutomationElement]::FromHandle($app.MainWindowHandle)
    Write-Host 'Native window:' $window.Current.Name $window.Current.ClassName
}

function Check-Launchers($ExpectedCodex) {
    $settings = Find-Control ([ControlType]::Button) 'Settings'
    $settings.GetCurrentPattern([ExpandCollapsePattern]::Pattern).Expand()
    Invoke-Button 'Check agent launchers'
    $list = Find-Control ([ControlType]::List) 'Launcher evidence'
    $items = [PropertyCondition]::new([AutomationElement]::ControlTypeProperty, [ControlType]::ListItem)
    $timer = [Diagnostics.Stopwatch]::StartNew()
    do {
        $rows = @{}
        foreach ($item in $list.FindAll([TreeScope]::Descendants, $items)) {
            $names = @($item.FindAll([TreeScope]::Descendants, [Condition]::TrueCondition) | ForEach-Object { $_.Current.Name } | Where-Object { $_ })
            if ($names.Count) { $rows[$names[0]] = $names }
        }
        $ready = $rows.Count -eq 4
        foreach ($name in 'Codex','OpenCode','Freehand','Claude Code') {
            $row = $rows[$name]
            if ($name -eq 'Codex' -and $ExpectedCodex) {
                $ready = $ready -and $row -contains 'Found on PATH' -and $row -like "*$ExpectedCodex"
            } else {
                $ready = $ready -and $row -contains 'Not found on PATH'
            }
        }
    } until ($ready -or $timer.Elapsed.TotalSeconds -gt 15)
    if (!$ready) {
        $list.FindAll([TreeScope]::Descendants, [Condition]::TrueCondition) | ForEach-Object {
            Write-Host $_.Current.ControlType.ProgrammaticName $_.Current.Name
        }
        throw 'Unexpected launcher evidence'
    }
    if (Test-Path -LiteralPath "$launcher.executed") { throw 'Launcher discovery ran the fixture' }
    Invoke-Button 'Done'
}

$root = Join-Path $env:RUNNER_TEMP ([guid]::NewGuid().ToString())
$repo = Join-Path $root 'coast'
$study = Join-Path $root 'study'
try {
    git init -q -b main $repo
    if ($LASTEXITCODE) { throw 'Cannot initialize checkout' }
    git -C $repo -c user.name=Fixture -c user.email=fixture@example.invalid commit -qm Fixture --allow-empty
    if ($LASTEXITCODE) { throw 'Cannot commit fixture' }
    git -C $repo worktree add -qb review $study
    if ($LASTEXITCODE) { throw 'Cannot create linked checkout' }
    $env:WEBVIEW2_USER_DATA_FOLDER = Join-Path $root 'profile'
    $tools = Join-Path $root 'synthetic tools'
    $null = New-Item -ItemType Directory -Path $tools
    $launcher = Join-Path $tools 'codex.cmd'
    Set-Content -LiteralPath $launcher -Encoding Ascii -Value '@echo unexpected>"%~f0.executed"'
    $gitBin = Split-Path (Get-Command git.exe).Source
    $basePath = "$gitBin;$env:SystemRoot\System32;$env:SystemRoot"
    Start-AgentDesk "$tools;$basePath"
    Check-Launchers $launcher
    Write-Host 'WebView2: discovered synthetic codex.cmd before opening a worktree without executing it.'
    (Field 'Git worktree folder').SetValue($repo)
    Invoke-Button 'Open worktree'
    $null = Find-Control ([ControlType]::Button) 'coast main'
    $message = 'Verify the original checkout'
    (Field 'Request draft').SetValue($message)
    Invoke-Button 'Save draft'
    $null = Find-Control ([ControlType]::Text) 'Draft saved locally'
    Invoke-Button 'review*'
    $null = Find-Control ([ControlType]::Button) 'study review'
    if ((Field 'Request draft').Current.Value -ne '') { throw 'Draft leaked to linked checkout' }
    Invoke-Button 'coast main'
    $null = Find-Control ([ControlType]::Text) 'Draft saved locally'
    if ((Field 'Request draft').Current.Value -ne $message) { throw 'Original draft missing' }
    Write-Host 'WebView2: installed window opened linked Git worktrees and kept their drafts separate.'

    Invoke-Button 'study review'
    $linkedMessage = 'Compare the coastal review'
    (Field 'Request draft' '').SetValue($linkedMessage)
    Invoke-Button 'Save draft'
    $null = Find-Control ([ControlType]::Text) 'Draft saved locally'
    if (!$app.CloseMainWindow()) { throw 'Window refused close request' }
    if (!$app.WaitForExit(15000)) { throw 'Window did not exit before restart deadline' }
    if ($app.ExitCode -ne 0) { throw "AgentDesk exited with code $($app.ExitCode)" }
    $app.Dispose()
    Start-AgentDesk $basePath
    $null = Find-Control ([ControlType]::Button) 'study review'
    $null = Field 'Request draft' $linkedMessage
    Invoke-Button 'coast main'
    $null = Field 'Request draft' $message
    Write-Host 'WebView2: restored distinct linked and main drafts after a clean installed-app restart.'
    Check-Launchers $null
    Write-Host 'WebView2: all four launchers missing with the fixture directory off the app PATH.'
} finally {
    if ($app -and !$app.HasExited) {
        $null = $app.CloseMainWindow()
        if (!$app.WaitForExit(5000)) { $app.Kill(); $app.WaitForExit() }
    }
}
