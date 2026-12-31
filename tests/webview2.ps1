using namespace System.Windows.Automation

param([Parameter(Mandatory)][string]$Application)
$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName UIAutomationClient, UIAutomationTypes

# A WebView2 profile override does not redirect Tauri's application data.
if ($env:RUNNER_ENVIRONMENT -ne 'github-hosted' -or (Test-Path "$env:APPDATA\com.ririnto.agentdesk\workspace-v1.json")) {
    throw 'Run only on a fresh hosted Windows runner.'
}

function Find-Control($Type, $Name) {
    $condition = [PropertyCondition]::new([AutomationElement]::ControlTypeProperty, $Type)
    $timer = [Diagnostics.Stopwatch]::StartNew()
    do {
        $controls = $window.FindAll([TreeScope]::Descendants, $condition)
        foreach ($control in $controls) {
            if ($control.Current.Name -like $Name -and $control.Current.IsEnabled) {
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

function Field($Name) {
    $edit = Find-Control ([ControlType]::Edit) $Name
    return $edit.GetCurrentPattern([ValuePattern]::Pattern)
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
    $app = Start-Process -FilePath $Application -NoNewWindow -PassThru
    # The debug build starts as a console process before Tauri creates its window.
    if (![Threading.SpinWait]::SpinUntil([Func[bool]]{ $app.Refresh(); $app.HasExited -or $app.MainWindowTitle -eq 'AgentDesk' }, 15000)) {
        throw 'Missing AgentDesk window'
    }
    if ($app.HasExited) { throw "AgentDesk exited during startup: $($app.ExitCode)" }
    $window = [AutomationElement]::FromHandle($app.MainWindowHandle)
    Write-Host 'Native window:' $window.Current.Name $window.Current.ClassName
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
} finally {
    if ($app -and !$app.HasExited) {
        $null = $app.CloseMainWindow()
        if (!$app.WaitForExit(5000)) { $app.Kill(); $app.WaitForExit() }
    }
}
