using namespace System.Windows.Automation

param([Parameter(Mandatory)][string]$Application)
$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName UIAutomationClient, UIAutomationTypes

# A WebView2 profile override does not redirect Tauri's application data.
if ($env:RUNNER_ENVIRONMENT -ne 'github-hosted' -or (Test-Path "$env:APPDATA\com.ririnto.agentdesk\workspace-v1.json")) {
    throw 'Run only on a fresh hosted Windows runner.'
}

function Find-Control($Type, $Name, $ExpectedValue = $null, [switch]$Focused) {
    $condition = [PropertyCondition]::new([AutomationElement]::ControlTypeProperty, $Type)
    $timer = [Diagnostics.Stopwatch]::StartNew()
    do {
        $controls = $window.FindAll([TreeScope]::Descendants, $condition)
        foreach ($control in $controls) {
            if ($control.Current.Name -like $Name -and $control.Current.IsEnabled) {
                if ($Focused -and !$control.Current.HasKeyboardFocus) { continue }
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

function Check-Request($Expected) {
    $editor = Find-Control ([ControlType]::Edit) 'Agent request'
    $document = $editor.GetCurrentPattern([TextPattern]::Pattern)
    $timer = [Diagnostics.Stopwatch]::StartNew()
    do {
        $text = $document.DocumentRange.GetText(-1)
        if ([string]::Equals($text, $Expected, [StringComparison]::Ordinal)) { return }
    } while ($timer.Elapsed.TotalSeconds -lt 15)
    $value = $editor.GetCurrentPattern([ValuePattern]::Pattern).Current.Value
    throw "Request mismatch: expected $($Expected.Length) characters, text $($text.Length), value $($value.Length)"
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

function Stop-AgentDesk {
    if (!$app.CloseMainWindow()) { throw 'Window refused close request' }
    if (!$app.WaitForExit(15000)) { throw 'Window did not exit before restart deadline' }
    if ($app.ExitCode -ne 0) { throw "AgentDesk exited with code $($app.ExitCode)" }
    $app.Dispose()
    $script:app = $null
}

function Measure-Selection($MainNode, $ReviewNode, [switch]$Stale) {
    $MainNode.SetFocus()
    $bounds = $MainNode.Current.BoundingRectangle
    if ($app.MainModule.FileName -ne $Application -or $window.Current.ProcessId -ne $app.Id) {
        throw 'Unexpected installed app window'
    }
    # Keep the comparison inside the node, away from the focus ring and window edge.
    $crop = @($app.MainWindowHandle, $app.Id, ($bounds.Left + 10), ($bounds.Top + 10),
              ($bounds.Right - 10), ($bounds.Bottom - 10))
    $start = [Diagnostics.ProcessStartInfo]::new((Resolve-Path 'window-frames.exe').Path, ($crop -join ' '))
    $start.UseShellExecute = $false
    $start.CreateNoWindow = $true
    $start.RedirectStandardInput = $true
    $start.RedirectStandardOutput = $true
    $observer = [Diagnostics.Process]::Start($start)
    try {
        if ($observer.StandardOutput.ReadLine() -ne 'selected') { throw 'Missing selected-node reference' }
        if ($Stale) {
            $observer.StandardInput.WriteLine('review')
            if ($observer.StandardOutput.ReadLine() -ne 'stale' -or !$observer.WaitForExit(5000) -or $observer.ExitCode -ne 2) {
                throw 'Observer did not reject the already-selected target'
            }
            Write-Host 'WGC control: rejected the selected reference before input.'
            return
        }
        $ReviewNode.GetCurrentPattern([TogglePattern]::Pattern).Toggle()
        $null = Field 'Request draft' $linkedMessage
        $MainNode.SetFocus()
        $toggle = $MainNode.GetCurrentPattern([TogglePattern]::Pattern)
        if ($toggle.Current.ToggleState -ne [ToggleState]::Off -or !$bounds.Equals($MainNode.Current.BoundingRectangle)) {
            throw 'Expected the unselected node at its original bounds'
        }
        $observer.StandardInput.WriteLine('review')
        if ($observer.StandardOutput.ReadLine() -ne 'armed') { throw 'Missing unselected-node control' }
        $before = [Diagnostics.Stopwatch]::GetTimestamp()
        $toggle.Toggle()
        $observer.StandardInput.WriteLine($before)
        $null = Field 'Request draft' $message
        $row = $observer.StandardOutput.ReadLine()
        if (!$observer.WaitForExit(10000) -or $observer.ExitCode -or !$row) { throw 'No measured topology frame' }
        if ($toggle.Current.ToggleState -ne [ToggleState]::On -or !$bounds.Equals($MainNode.Current.BoundingRectangle)) {
            throw 'Selected topology node moved or was not activated'
        }
        Write-Host $row
        return $bounds
    } finally {
        if (!$observer.HasExited) { $observer.Kill() }
        $observer.Dispose()
    }
}

function Check-Topology {
    foreach ($index in 0..5) {
        (Field 'Git worktree folder' '').SetValue((Join-Path $root "lane$index"))
        Invoke-Button 'Open worktree'
        $null = Find-Control ([ControlType]::Button) "lane$index lane$index"
    }
    $modes = foreach ($pair in 1..5) {
        if ($pair % 2) { 'Auto'; 'Off' } else { 'Off'; 'Auto' }
    }
    $trial = 0
    foreach ($mode in $modes) {
        $trial++
        Invoke-Button 'study review'
        $null = Field 'Request draft' $linkedMessage
        $settings = Find-Control ([ControlType]::Button) 'Settings'
        $settings.GetCurrentPattern([ExpandCollapsePattern]::Pattern).Expand()
        $choice = Find-Control ([ControlType]::ComboBox) 'Hardware acceleration'
        if ($choice.GetCurrentPattern([ValuePattern]::Pattern).Current.Value -ne $mode) {
            $choice.GetCurrentPattern([ExpandCollapsePattern]::Pattern).Expand()
            $option = Find-Control ([ControlType]::ListItem) $mode
            $option.GetCurrentPattern([SelectionItemPattern]::Pattern).Select()
            $null = Find-Control ([ControlType]::ComboBox) 'Hardware acceleration' $mode
        }
        Invoke-Button 'Done'
        Stop-AgentDesk
        Start-AgentDesk $basePath
        $null = Field 'Request draft' $linkedMessage
        $settings = Find-Control ([ControlType]::Button) 'Settings'
        $settings.GetCurrentPattern([ExpandCollapsePattern]::Pattern).Expand()
        $null = Find-Control ([ControlType]::ComboBox) 'Hardware acceleration' $mode
        Invoke-Button 'Done'
        $graph = Find-Control ([ControlType]::Group) 'Topology worktrees'
        $buttons = [PropertyCondition]::new([AutomationElement]::ControlTypeProperty, [ControlType]::Button)
        $nodes = @{}
        foreach ($node in $graph.FindAll([TreeScope]::Descendants, $buttons)) {
            $nodes[$node.Current.Name] = $node
        }
        if ($nodes.Count -ne 8) { throw "Unexpected topology: $($nodes.Keys)" }
        $label = if ($mode -eq 'Auto') { 'WebGL 2' } else { 'SVG' }
        $backend = Find-Control ([ControlType]::Text) $label
        Write-Host 'WebView2 topology:' $mode $backend.Current.Name $nodes.Count 'trial' $trial
        $main = $nodes['coast main']
        $review = $nodes['study review']
        $main.GetCurrentPattern([TogglePattern]::Pattern).Toggle()
        $null = Field 'Request draft' $message
        if ($trial -eq 1) { Measure-Selection $main $review -Stale }
        $measured = Measure-Selection $main $review
        if ($trial -eq 1) { $reference = $measured }
        if (!$measured.Equals($reference)) { throw 'Topology target moved between trials' }
        Write-Host 'WebView2: verified topology switch for' $mode
    }
    Stop-AgentDesk
}

function Check-Confirmation($DefaultMessage) {
    $summary = Find-Control ([ControlType]::Button) 'Session drafts'
    $summary.GetCurrentPattern([ExpandCollapsePattern]::Pattern).Expand()
    (Field 'Draft name').SetValue('Coastal notes')
    Invoke-Button 'Create draft'
    (Field 'Request draft' '').SetValue('Unsaved outline')
    $delete = Find-Control ([ControlType]::Button) 'Delete draft'
    $delete.SetFocus()
    $delete.GetCurrentPattern([InvokePattern]::Pattern).Invoke()
    $null = Find-Control ([ControlType]::Text) 'Coastal notes'
    $cancel = Find-Control ([ControlType]::Button) 'Cancel' -Focused
    $cancel.GetCurrentPattern([InvokePattern]::Pattern).Invoke()
    $delete = Find-Control ([ControlType]::Button) 'Delete draft' -Focused
    $null = Field 'Request draft' 'Unsaved outline'
    $delete.GetCurrentPattern([InvokePattern]::Pattern).Invoke()
    $null = Find-Control ([ControlType]::Button) 'Cancel' -Focused
    Invoke-Button 'Delete draft'
    $null = Find-Control ([ControlType]::Button) 'Session drafts' -Focused
    $null = Field 'Request draft' $DefaultMessage
    Write-Host 'WebView2: cancel kept the edit; confirmed deletion restored focus and the default draft.'
}

function Check-Launchers($ExpectedCodex) {
    $settings = Find-Control ([ControlType]::Button) 'Settings'
    $settings.GetCurrentPattern([ExpandCollapsePattern]::Pattern).Expand()
    Invoke-Button 'Check agent launchers'
    # WebView2 exposes the status in the list item's name, not as a separate text node.
    foreach ($name in 'Codex','OpenCode','Freehand','Claude Code') {
        if ($name -eq 'Codex' -and $ExpectedCodex) {
            $row = Find-Control ([ControlType]::ListItem) 'Codex*Found on PATH*codex.cmd'
            if (!$row.Current.Name.EndsWith($ExpectedCodex, [StringComparison]::OrdinalIgnoreCase)) { throw 'Wrong launcher path' }
        } else {
            $null = Find-Control ([ControlType]::ListItem) "$name*Not found on PATH"
        }
    }
    if (Test-Path -LiteralPath "$launcher.executed") { throw 'Launcher discovery ran the fixture' }
    Invoke-Button 'Done'
}

function Check-Audit([switch]$Restore) {
    $identity = Find-Control ([ControlType]::Button) 'GitHub pull request identity'
    $identity.GetCurrentPattern([ExpandCollapsePattern]::Pattern).Expand()
    (Field 'Repository (owner/name)').SetValue('fictional/atlas')
    (Field 'Pull request number').SetValue('1')
    Invoke-Button 'Read GitHub identity'
    $history = Find-Control ([ControlType]::Button) 'Journal history'
    $history.GetCurrentPattern([ExpandCollapsePattern]::Pattern).Expand()
    $interval = Find-Control ([ControlType]::ComboBox) 'Local audit interval'
    $value = $interval.GetCurrentPattern([ValuePattern]::Pattern)
    if ($Restore) {
        if ($value.Current.Value -cne 'Every minute') { throw 'Audit interval not restored' }
        Write-Host 'WebView2: restored Every minute after restart.'
        $history.GetCurrentPattern([ExpandCollapsePattern]::Pattern).Collapse()
        $clear = Find-Control ([ControlType]::Button) 'Clear pull request evidence'
        $clear.SetFocus()
        $clear.GetCurrentPattern([InvokePattern]::Pattern).Invoke()
        $null = Find-Control ([ControlType]::Edit) 'Pull request number' '1' -Focused
        Write-Host 'WebView2: clearing PR evidence returned focus to the retained number.'
        return
    }
    if ($value.Current.Value -cne 'Manual only') { throw 'Unexpected initial interval' }
    $interval.GetCurrentPattern([ScrollItemPattern]::Pattern).ScrollIntoView()
    $interval.SetFocus()
    $interval.GetCurrentPattern([ExpandCollapsePattern]::Pattern).Expand()
    $minute = Find-Control ([ControlType]::ListItem) 'Every minute'
    $clock = [Diagnostics.Stopwatch]::StartNew()
    $minute.GetCurrentPattern([SelectionItemPattern]::Pattern).Select()
    $null = Find-Control ([ControlType]::ComboBox) 'Local audit interval' 'Every minute'
    $audit = Find-Control ([ControlType]::Button) 'Audit local journals'
    $audit.SetFocus()
    $eventId = [AutomationElementIdentifiers]::LiveRegionChangedEvent
    Add-Type -ReferencedAssemblies @([AutomationElement].Assembly.Location, [ControlType].Assembly.Location) -TypeDefinition @'
using System.Collections.Concurrent;
using System.Windows.Automation;
public static class AuditEvents {
    public static readonly BlockingCollection<string> Results = new BlockingCollection<string>();
    public static readonly AutomationEventHandler Changed = (source, args) => {
        try {
            AutomationElement element = (AutomationElement)source;
            if (element.Current.ControlType != ControlType.StatusBar) return;
            // LiveRegionChanged has no text payload. Read its source at callback time.
            var child = TreeWalker.RawViewWalker.GetFirstChild(element);
            if (child != null) Results.Add(child.Current.Name);
        } catch (ElementNotAvailableException) { }
    };
}
'@
    function Check-Result($Expected, $Seconds) {
        $timer = [Diagnostics.Stopwatch]::StartNew()
        do {
            $message = ''
            if ($timer.Elapsed.TotalSeconds -ge $Seconds) { throw 'Missing UIA live status change' }
            $received = [AuditEvents]::Results.TryTake([ref]$message, 500)
        } until ($received -and $message -ceq $Expected)
        $null = Find-Control ([ControlType]::Text) $Expected
        $null = Find-Control ([ControlType]::Button) 'Audit local journals' -Focused
        Write-Host 'UIA LiveRegionChanged source:' $message
    }
    $journal = Join-Path $env:APPDATA 'com.ririnto.agentdesk\queue-9-simulation.json'
    New-Item -ItemType File -Path $journal -Value '{' | Out-Null
    [Automation]::AddAutomationEventHandler($eventId, $window, [TreeScope]::Subtree, [AuditEvents]::Changed)
    try {
        Check-Result 'Changed since last audit: Simulation' 90
        if ($clock.Elapsed.TotalSeconds -lt 59) { throw 'Audit fired before its minute deadline' }
        Invoke-Button 'Audit local journals'
        Check-Result "No change in either journal$([char]0x2019)s candidate evidence." 15
    } finally {
        [Automation]::RemoveAutomationEventHandler($eventId, $window, [AuditEvents]::Changed)
        Remove-Item -LiteralPath $journal
    }
    $history.SetFocus()
    $history.GetCurrentPattern([ExpandCollapsePattern]::Pattern).Collapse()
    $closed = Find-Control ([ControlType]::Button) 'Journal history' -Focused
    if ($closed.GetCurrentPattern([ExpandCollapsePattern]::Pattern).Current.ExpandCollapseState -ne [ExpandCollapseState]::Collapsed) {
        throw 'Journal history still open'
    }
    Write-Host 'WebView2: scheduled change, manual recheck, focus and journal dismissal verified.'
}

$root = Join-Path $env:RUNNER_TEMP ([guid]::NewGuid().ToString())
$repo = Join-Path $root 'coast'
$study = Join-Path $root 'study'
try {
    git init -q -b main $repo
    if ($LASTEXITCODE) { throw 'Cannot initialize checkout' }
    git -C $repo -c user.name=Fixture -c user.email=fixture@example.invalid commit -qm Fixture --allow-empty
    if ($LASTEXITCODE) { throw 'Cannot commit fixture' }
    foreach ($index in 1..7) {
        git -C $repo -c user.name=Fixture -c user.email=fixture@example.invalid commit -qm "Sample $index" --allow-empty
        if ($LASTEXITCODE) { throw 'Cannot create topology history' }
    }
    git -C $repo worktree add -qb review $study
    if ($LASTEXITCODE) { throw 'Cannot create linked checkout' }
    foreach ($index in 0..5) {
        git -C $repo worktree add -qb "lane$index" (Join-Path $root "lane$index")
        if ($LASTEXITCODE) { throw 'Cannot create topology checkout' }
    }
    $env:WEBVIEW2_USER_DATA_FOLDER = Join-Path $root 'profile'
    $tools = Join-Path $root 'synthetic tools'
    $null = New-Item -ItemType Directory -Path $tools
    $client = New-Item -ItemType Directory -Path (Join-Path $root 'client')
    Copy-Item target/debug/examples/fixture_host.exe (Join-Path $client.FullName 'gh.exe')
    $env:AGENTDESK_FIXTURE_HEAD = $env:AGENTDESK_FIXTURE_OTHER_HEAD = git -C $repo rev-parse HEAD
    $env:AGENTDESK_FIXTURE_TREE = $env:AGENTDESK_FIXTURE_OTHER_TREE = git -C $repo rev-parse 'HEAD^{tree}'
    $launcher = Join-Path $tools 'codex.cmd'
    Set-Content -LiteralPath $launcher -Encoding Ascii -Value '@echo unexpected>"%~f0.executed"'
    $gitBin = Split-Path (Get-Command git.exe).Source
    $basePath = "$($client.FullName);$gitBin;$env:SystemRoot\System32;$env:SystemRoot"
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
    Check-Confirmation $linkedMessage
    Check-Audit
    Invoke-Button 'Sessions'
    (Field 'Agent label').SetValue('Notes')
    Invoke-Button 'Start MCP session'
    Invoke-Button 'Use workspace draft'
    $request = 'Verify the linked review. ' * 350 + 'End of request.'
    $editor = Find-Control ([ControlType]::Edit) 'Agent request' $linkedMessage
    $editor.SetFocus()
    $editor.GetCurrentPattern([ValuePattern]::Pattern).SetValue($request)
    Check-Request $request
    Invoke-Button 'Archive and close'
    $null = Find-Control ([ControlType]::Button) 'Cancel' -Focused
    Invoke-Button 'Archive and close'
    $null = Find-Control ([ControlType]::Text) 'Compression verified.'
    Write-Host 'WebView2: verified compression before restart.'
    Stop-AgentDesk
    Start-AgentDesk $basePath
    $null = Find-Control ([ControlType]::Button) 'study review'
    $null = Field 'Request draft' $linkedMessage
    Check-Audit -Restore
    Invoke-Button 'Sessions'
    Invoke-Button 'Session history'
    Invoke-Button 'Notes*'
    Invoke-Button 'Unarchive'
    $null = Find-Control ([ControlType]::Button) 'Restored*1'
    Invoke-Button 'Notes*'
    Invoke-Button 'Continue in new session'
    Check-Request $request
    Write-Host 'WebView2: verified archived request after restart and continued in a new session.'
    Invoke-Button 'Workspace'
    $null = Field 'Request draft' $linkedMessage
    Invoke-Button 'coast main'
    $null = Field 'Request draft' $message
    Write-Host 'WebView2: restored distinct linked and main drafts after a clean installed-app restart.'
    Check-Launchers $null
    Write-Host 'WebView2: all four launchers missing with the fixture directory off the app PATH.'
    Check-Topology
} finally {
    if ($app -and !$app.HasExited) {
        $null = $app.CloseMainWindow()
        if (!$app.WaitForExit(5000)) { $app.Kill(); $app.WaitForExit() }
    }
}
