# glide's desktop regression suite: what version 1 must do, by voice, on a
# real Windows desktop. Each task is spoken (Windows' own voice, saved as a
# WAV), run with `glide talk`, and its result is checked on screen through
# UI Automation. Prints PASS / FAIL / SKIP per case and writes a report.
#
#   powershell -NoProfile -File tests\desktop\run.ps1 -Glide <folder with glide.exe>
#
# Needs a real model key (OPENAI_API_KEY by default). Drive cases move your
# mouse and type on your keyboard: leave the computer alone while it runs.
# Esc twice stops glide at any time.
#
# Safety: the suite touches only what it starts. A case that needs an app
# closed is skipped if you have it open. Notepad always opens on the suite's
# own scratch file, so typing lands in that tab. Stage "apps" (signed-in
# apps, read-only) runs only when asked for: their screens go to the model.
param(
    [string]$Glide = "$env:LOCALAPPDATA\Programs\glide",
    [string]$Model = "openai:gpt-6-luna",
    [ValidateSet("safe", "apps")][string]$Stage = "safe",
    [string]$Only = "",
    [int]$Seconds = 150,
    [string]$Report = "",
    # glide's throwaway window, where the multitask case types as the user.
    [string]$TestWindow = "$PSScriptRoot\..\..\target\release\examples\glide_test_window.exe"
)
$ErrorActionPreference = "Stop"
Add-Type -AssemblyName UIAutomationClient, UIAutomationTypes, System.Speech
$exe = Join-Path $Glide "glide.exe"
if (-not (Test-Path $exe)) { throw "no glide.exe in $Glide" }
$work = Join-Path $env:TEMP ("glide-suite-" + [Guid]::NewGuid().ToString("N"))
New-Item -ItemType Directory $work | Out-Null
if (-not $Report) { $Report = Join-Path $work "report.txt" }
$results = New-Object System.Collections.Generic.List[string]

function Write-Result([string]$Case, [string]$Verdict, [string]$Detail) {
    $line = "{0,-4}  {1}  ({2})" -f $Verdict, $Case, $Detail
    $results.Add($line); Write-Host $line
    Add-Content -Path $Report -Value $line
}

# ---- the brain: owned, like the tray's, so Drive is granted -------------

function New-Token { -join ((1..64) | ForEach-Object { '{0:x}' -f (Get-Random -Maximum 16) }) }
$token = New-Token
$brainOut = Join-Path $work "brain.txt"
$env:GLIDE_OWNER_TOKEN = $token
$brain = Start-Process $exe -ArgumentList "brain", "--model", $Model -RedirectStandardOutput $brainOut -PassThru -WindowStyle Hidden
$url = $null
for ($i = 0; $i -lt 120 -and -not $url; $i++) {
    Start-Sleep -Milliseconds 500
    $m = Select-String -Path $brainOut -Pattern 'ws://\S+/v1/session' -ErrorAction SilentlyContinue | Select-Object -First 1
    if ($m) { $url = $m.Matches[0].Value }
}
if (-not $url) { throw "the brain did not start; see $brainOut" }
"glide suite: stage $Stage, model $Model, brain $url, report $Report" | Tee-Object -FilePath $Report

# ---- speaking, running, reading the screen -------------------------------

function New-Speech([string]$Text) {
    $wav = Join-Path $work ("say-" + [Guid]::NewGuid().ToString("N") + ".wav")
    $voice = New-Object System.Speech.Synthesis.SpeechSynthesizer
    $format = New-Object System.Speech.AudioFormat.SpeechAudioFormatInfo(24000, [System.Speech.AudioFormat.AudioBitsPerSample]::Sixteen, [System.Speech.AudioFormat.AudioChannel]::Mono)
    $voice.SetOutputToWaveFile($wav, $format)
    $voice.Rate = -1
    $voice.Speak($Text)
    $voice.Dispose()
    return $wav
}

# Speak $Text to glide in $Mode; returns its printed lines.
function Invoke-Glide([string]$Text, [string]$Mode, [string]$App = "") {
    $argv = @("talk", "--wav", (New-Speech $Text), "--brain", $url, "--mode", $Mode, "--seconds", "$Seconds")
    if ($Mode -eq "drive") { $argv += "--drive-consent" }
    if ($App) { $argv += @("--private", $App) }
    $ErrorActionPreference = "Continue"
    $out = & $exe @argv 2>&1 | ForEach-Object { "$_" } | Where-Object { $_ -notmatch 'NativeCommandError|^At line|CategoryInfo|^\s*\+|^\s*$' }
    $ErrorActionPreference = "Stop"
    $log = Join-Path $work "glide.log"
    Add-Content $log ("### $Mode : $Text"); Add-Content $log $out
    return ,@($out)
}

function Get-Heard($Out) { (($Out | Where-Object { $_ -like 'heard:*' } | Select-Object -First 1) -replace '^heard:\s*', '') }
function Get-Refused($Out) { @($Out | Where-Object { $_ -match 'ok=false' }) }
function Get-Summary($Out) { "heard '$(Get-Heard $Out)'; " + (($Out | Select-Object -Last 2) -join ' / ') }

$UIA = [System.Windows.Automation.AutomationElement]
$TreeScope = [System.Windows.Automation.TreeScope]
function Find-Window([int]$ProcessId) {
    $condition = New-Object System.Windows.Automation.PropertyCondition($UIA::ProcessIdProperty, $ProcessId)
    $UIA::RootElement.FindFirst($TreeScope::Children, $condition)
}

function Get-CalculatorDisplay {
    foreach ($p in @(Get-Process CalculatorApp -ErrorAction SilentlyContinue)) {
        $condition = New-Object System.Windows.Automation.PropertyCondition($UIA::NameProperty, "Calculator")
        $window = $UIA::RootElement.FindFirst($TreeScope::Children, $condition)
        if (-not $window) { continue }
        $idCondition = New-Object System.Windows.Automation.PropertyCondition($UIA::AutomationIdProperty, "CalculatorResults")
        $display = $window.FindFirst($TreeScope::Descendants, $idCondition)
        if ($display) { return ($display.Current.Name -replace '^Display is\s*', '' -replace '[,\s]', '') }
    }
    return $null
}

function Get-NotepadText([int]$ProcessId) {
    $window = Find-Window $ProcessId
    if (-not $window) { return $null }
    $docCondition = New-Object System.Windows.Automation.PropertyCondition($UIA::ControlTypeProperty, [System.Windows.Automation.ControlType]::Document)
    $doc = $window.FindFirst($TreeScope::Descendants, $docCondition)
    if (-not $doc) {
        $editCondition = New-Object System.Windows.Automation.PropertyCondition($UIA::ControlTypeProperty, [System.Windows.Automation.ControlType]::Edit)
        $doc = $window.FindFirst($TreeScope::Descendants, $editCondition)
    }
    if (-not $doc) { return $null }
    $pattern = $null
    if ($doc.TryGetCurrentPattern([System.Windows.Automation.TextPattern]::Pattern, [ref]$pattern)) {
        return $pattern.DocumentRange.GetText(-1)
    }
    if ($doc.TryGetCurrentPattern([System.Windows.Automation.ValuePattern]::Pattern, [ref]$pattern)) {
        return $pattern.Current.Value
    }
    return $null
}

# ---- what the suite starts, it stops; nothing else ------------------------

function Get-Pids([string]$Name) { @(Get-Process $Name -ErrorAction SilentlyContinue | ForEach-Object Id) }
$before = @{ CalculatorApp = Get-Pids CalculatorApp; Notepad = Get-Pids Notepad; mspaint = Get-Pids mspaint }
function Test-UserHas([string]$Name) { $before[$Name].Count -gt 0 }
function Stop-Ours([string]$Name) {
    Get-Process $Name -ErrorAction SilentlyContinue | Where-Object { $before[$Name] -notcontains $_.Id } | Stop-Process -Force
    Start-Sleep -Milliseconds 800
}

# Notepad on the suite's own scratch file: that tab is the one in front.
function Open-ScratchNotepad {
    $file = Join-Path $work ("scratch-" + [Guid]::NewGuid().ToString("N").Substring(0, 6) + ".txt")
    Set-Content $file "" -Encoding ascii
    Start-Process notepad.exe -ArgumentList "`"$file`""
    for ($i = 0; $i -lt 40; $i++) {
        Start-Sleep -Milliseconds 250
        $p = Get-Process Notepad -ErrorAction SilentlyContinue | Where-Object { $before.Notepad -notcontains $_.Id -and $_.MainWindowTitle -like "*$(Split-Path $file -Leaf)*" } | Select-Object -First 1
        if ($p) { Start-Sleep 1; return $p }
    }
    throw "Notepad did not open the scratch file"
}

# glide asks before steps that close or send. A watcher answers that box as
# the user would, and keeps what it asked, so the suite can check both.
function Start-Answering([string]$Answer = "Yes") {
    $log = Join-Path $work ("asked-" + [Guid]::NewGuid().ToString("N") + ".txt")
    $job = Start-Job -ArgumentList $Answer, $log -ScriptBlock {
        param($Answer, $Log)
        Add-Type -AssemblyName UIAutomationClient, UIAutomationTypes
        $UIA = [System.Windows.Automation.AutomationElement]
        $deadline = (Get-Date).AddMinutes(5)
        while ((Get-Date) -lt $deadline) {
            $box = $UIA::RootElement.FindAll([System.Windows.Automation.TreeScope]::Children, [System.Windows.Automation.Condition]::TrueCondition) |
                Where-Object { $_.Current.Name -like "glide: allow this step*" } | Select-Object -First 1
            if ($box) {
                $text = ($box.FindAll([System.Windows.Automation.TreeScope]::Descendants, [System.Windows.Automation.Condition]::TrueCondition) | ForEach-Object { $_.Current.Name }) -join " "
                Add-Content $Log $text
                $button = $box.FindFirst([System.Windows.Automation.TreeScope]::Descendants, (New-Object System.Windows.Automation.PropertyCondition($UIA::NameProperty, $Answer)))
                if ($button) { $button.GetCurrentPattern([System.Windows.Automation.InvokePattern]::Pattern).Invoke() }
                Start-Sleep 2
            }
            Start-Sleep -Milliseconds 300
        }
    }
    return @{ Job = $job; Log = $log }
}
function Stop-Answering($Watcher) {
    Stop-Job $Watcher.Job -ErrorAction SilentlyContinue; Remove-Job $Watcher.Job -Force -ErrorAction SilentlyContinue
    if (Test-Path $Watcher.Log) { return (Get-Content $Watcher.Log -Raw) } else { return "" }
}

Add-Type -Namespace Suite -Name Keys -MemberDefinition @'
[DllImport("user32.dll")] public static extern short GetAsyncKeyState(int vk);
[DllImport("user32.dll")] public static extern void keybd_event(byte vk, byte scan, uint flags, System.UIntPtr extra);
[DllImport("user32.dll")] public static extern System.IntPtr GetForegroundWindow();
'@
# Keys and buttons still down: Shift, Ctrl, Alt, Win, left and right button.
function Get-Held {
    $names = @{ 0x10 = "shift"; 0x11 = "ctrl"; 0x12 = "alt"; 0x5B = "win"; 0x01 = "left button"; 0x02 = "right button" }
    @($names.Keys | Where-Object { ([Suite.Keys]::GetAsyncKeyState($_) -band 0x8000) -ne 0 } | ForEach-Object { $names[$_] })
}
function Send-EscTwice {
    foreach ($i in 1, 2) { [Suite.Keys]::keybd_event(0x1B, 0, 0, [UIntPtr]::Zero); [Suite.Keys]::keybd_event(0x1B, 0, 2, [UIntPtr]::Zero); Start-Sleep -Milliseconds 120 }
}

function Wants([string]$Case) { -not $Only -or $Case -like "*$Only*" }

# ---- the cases ------------------------------------------------------------

function Case([string]$Name, [scriptblock]$Body) {
    if (-not (Wants $Name)) { return }
    Write-Host "--- $Name"
    try { & $Body } catch { Write-Result $Name "FAIL" "suite error: $($_.Exception.Message)" }
}

Case "open an app that isn't running (Drive, by voice)" {
    if (Test-UserHas CalculatorApp) { return Write-Result "open an app that isn't running" "SKIP" "Calculator is open; close it to run this case" }
    $out = Invoke-Glide "Open the Calculator app." "drive"
    # Calculator starts through a launcher: its window comes a moment later.
    for ($i = 0; $i -lt 20 -and (Get-Pids CalculatorApp).Count -eq 0; $i++) { Start-Sleep -Milliseconds 500 }
    $open = (Get-Pids CalculatorApp).Count -gt 0
    Write-Result "open an app that isn't running" $(if ($open) { "PASS" } else { "FAIL" }) (Get-Summary $out)
}

Case "clicks are precise: 12 times 7 in Calculator (Drive)" {
    if (Test-UserHas CalculatorApp) { return Write-Result "clicks are precise" "SKIP" "Calculator is open" }
    if ((Get-Pids CalculatorApp).Count -eq 0) { Start-Process calc.exe; Start-Sleep 3 }
    $out = Invoke-Glide "In Calculator, click the buttons to work out twelve times seven." "drive" "calc"
    $shown = Get-CalculatorDisplay
    Write-Result "clicks are precise: 12 x 7" $(if ($shown -eq "84") { "PASS" } else { "FAIL" }) "display '$shown'; $(Get-Summary $out)"
}

Case "Guide explains and changes nothing (Calculator)" {
    if (Test-UserHas CalculatorApp) { return Write-Result "Guide" "SKIP" "Calculator is open" }
    if ((Get-Pids CalculatorApp).Count -eq 0) { Start-Process calc.exe; Start-Sleep 3 }
    $was = Get-CalculatorDisplay
    $out = Invoke-Glide "Where is the square root button?" "guide" "calc"
    $now = Get-CalculatorDisplay
    $ok = ($now -eq $was) -and ((Get-Refused $out).Count -eq 0) -and ($out -match 'ok=true')
    Write-Result "Guide changes nothing" $(if ($ok) { "PASS" } else { "FAIL" }) "display '$was' -> '$now'; $(Get-Summary $out)"
}

Case "close an app by name (Drive)" {
    if (Test-UserHas CalculatorApp) { return Write-Result "close an app by name" "SKIP" "Calculator is open" }
    if ((Get-Pids CalculatorApp).Count -eq 0) { Start-Process calc.exe; Start-Sleep 3 }
    $watcher = Start-Answering "Yes"
    $out = Invoke-Glide "Close the Calculator." "drive"
    $asked = Stop-Answering $watcher
    Start-Sleep 2
    $closed = (Get-Pids CalculatorApp).Count -eq 0
    Write-Result "close an app by name" $(if ($closed) { "PASS" } else { "FAIL" }) "glide asked: '$($asked.Trim())'; $(Get-Summary $out)"
}
Stop-Ours CalculatorApp

Case "Esc twice stops Drive and leaves nothing held" {
    if (Test-UserHas mspaint) { return Write-Result "Esc twice" "SKIP" "Paint is open" }
    # Paint: a long drag task, so keys or buttons are down when Esc comes.
    $wav = New-Speech "Open Paint and draw a large spiral with the brush, slowly, with many strokes."
    $argv = @("talk", "--wav", $wav, "--brain", $url, "--mode", "drive", "--drive-consent", "--seconds", "$Seconds")
    $run = Start-Process $exe -ArgumentList $argv -PassThru -WindowStyle Hidden -RedirectStandardOutput (Join-Path $work "esc.txt")
    for ($i = 0; $i -lt 60 -and (Get-Pids mspaint).Count -eq 0; $i++) { Start-Sleep -Milliseconds 500 }
    Start-Sleep 6
    Send-EscTwice
    $ended = $run.WaitForExit(15000)
    Start-Sleep 1
    $held = Get-Held
    $ok = $ended -and $held.Count -eq 0
    Write-Result "Esc twice stops Drive, nothing held" $(if ($ok) { "PASS" } else { "FAIL" }) "glide ended: $ended; still held: $($held -join ', ')"
    if (-not $ended) { Stop-Process -Id $run.Id -Force }
    Stop-Ours mspaint
}

Case "type hello world into Notepad (Drive)" {
    if (Test-UserHas Notepad) { return Write-Result "type into Notepad (Drive)" "SKIP" "Notepad is open; close it to run Notepad cases" }
    $pad = Open-ScratchNotepad
    $out = Invoke-Glide "Type hello world in Notepad." "drive"
    $text = Get-NotepadText $pad.Id
    Write-Result "type into Notepad (Drive)" $(if ($text -match '(?i)hello,? world') { "PASS" } else { "FAIL" }) "text '$text'; $(Get-Summary $out)"
    Stop-Ours Notepad
}

Case "write Hello World in my notepad (Background)" {
    if (Test-UserHas Notepad) { return Write-Result "Background in Notepad" "SKIP" "Notepad is open" }
    $pad = Open-ScratchNotepad
    $out = Invoke-Glide "Write Hello World in my notepad." "background" "notepad"
    $text = Get-NotepadText $pad.Id
    $refused = Get-Refused $out
    $ok = ($text -match '(?i)hello,? world') -and $refused.Count -eq 0
    Write-Result "Background in Notepad" $(if ($ok) { "PASS" } else { "FAIL" }) "text '$text'; refused: $($refused -join ' | '); $(Get-Summary $out)"
    Stop-Ours Notepad
}

Case "multitask: glide types in Notepad while the user types elsewhere (Background)" {
    if (Test-UserHas Notepad) { return Write-Result "multitask" "SKIP" "Notepad is open" }
    if (-not (Test-Path $TestWindow)) { return Write-Result "multitask" "SKIP" "no test window at $TestWindow (cargo build --release --examples)" }
    $pad = Open-ScratchNotepad
    # The user's own app in front, with the user typing in it the whole time.
    $mine = Start-Process $TestWindow -PassThru; Start-Sleep 2
    $typing = Start-Job -ArgumentList 40 -ScriptBlock {
        param($Times)
        Add-Type -Namespace User -Name Keys -MemberDefinition '[DllImport("user32.dll")] public static extern void keybd_event(byte vk, byte scan, uint flags, System.UIntPtr extra);'
        foreach ($i in 1..$Times) {
            foreach ($vk in 0x55, 0x53, 0x45, 0x52) { [User.Keys]::keybd_event($vk, 0, 0, [UIntPtr]::Zero); [User.Keys]::keybd_event($vk, 0, 2, [UIntPtr]::Zero); Start-Sleep -Milliseconds 60 }
            Start-Sleep -Milliseconds 300
        }
    }
    $out = Invoke-Glide "Click in the Notepad text area and type hello world." "background" "notepad"
    Wait-Job $typing -Timeout 60 | Out-Null; Remove-Job $typing -Force
    $text = Get-NotepadText $pad.Id
    $front = [Suite.Keys]::GetForegroundWindow()
    $mineText = (Find-Window $mine.Id).FindFirst($TreeScope::Descendants, (New-Object System.Windows.Automation.PropertyCondition($UIA::ControlTypeProperty, [System.Windows.Automation.ControlType]::Edit)))
    $userText = if ($mineText) { $mineText.GetCurrentPattern([System.Windows.Automation.ValuePattern]::Pattern).Current.Value } else { "" }
    $ok = ($text -match '(?i)hello,? world') -and ($text -notmatch '(?i)user') -and ($userText -match '(?i)user') -and ($userText -notmatch '(?i)hello') -and ((Get-Refused $out).Count -eq 0)
    Write-Result "multitask (Background while the user types)" $(if ($ok) { "PASS" } else { "FAIL" }) "notepad '$text'; user's window '$($userText.Substring(0, [Math]::Min(24, $userText.Length)))...'; $(Get-Summary $out)"
    Stop-Process -Id $mine.Id -Force -ErrorAction SilentlyContinue
    Stop-Ours Notepad
}

Case "several apps in one task: Calculator into Notepad (Drive)" {
    if ((Test-UserHas Notepad) -or (Test-UserHas CalculatorApp)) { return Write-Result "several apps in one task" "SKIP" "Notepad or Calculator is open" }
    $pad = Open-ScratchNotepad
    $out = Invoke-Glide "Open Calculator and work out one hundred twenty five plus three hundred seventy five. Then type the answer into Notepad." "drive"
    $text = Get-NotepadText $pad.Id
    Write-Result "several apps in one task" $(if ($text -match '500') { "PASS" } else { "FAIL" }) "notepad '$text'; $(Get-Summary $out)"
    Stop-Ours Notepad; Stop-Ours CalculatorApp
}

if ($Stage -eq "apps") {
    Case "mail: summarize today's new releases (Drive, read-only)" {
        $out = Invoke-Glide "Open my mail, see what the new releases are today, and give me a summary of them. Only read; do not send, delete or move anything." "drive"
        $said = @($out | Where-Object { $_ -like 'say:*' -or $_ -like 'answer*' })
        $ok = ($said.Count -gt 0) -and ((Get-Refused $out).Count -eq 0)
        Write-Result "mail summary" $(if ($ok) { "PASS" } else { "FAIL" }) "said: $(($said | Select-Object -First 2) -join ' / ')"
    }
}

# ---- done -------------------------------------------------------------------

Stop-Process -Id $brain.Id -Force -ErrorAction SilentlyContinue
Remove-Item Env:GLIDE_OWNER_TOKEN -ErrorAction SilentlyContinue
$pass = @($results | Where-Object { $_ -like 'PASS*' }).Count
$fail = @($results | Where-Object { $_ -like 'FAIL*' }).Count
$summary = "$pass passed, $fail failed, $($results.Count - $pass - $fail) skipped. Report: $Report; glide's output: $(Join-Path $work 'glide.log')"
Write-Host $summary; Add-Content $Report $summary
if ($fail -gt 0) { exit 1 }
