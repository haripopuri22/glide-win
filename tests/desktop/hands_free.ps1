# Hands-free end to end: "Hey glide" heard by the tray, run as a task.
#
# Starts glide's tray from an app folder with a data folder of its own
# (hands-free on, Drive allowed: the tray only drives). The requests are
# questions, answered in words. The tray listens to a spoken WAV file instead of the
# microphone (GLIDE_HANDS_FREE_WAV). Reads what the popover shows and
# checks what the brain heard.
#
#   powershell -NoProfile -File tests\desktop\hands_free.ps1 -Glide <app folder>
#
# The app folder holds glide-tray.exe and its brain (an installed glide, or
# the release zip unpacked). Needs OPENAI_API_KEY: speech goes to OpenAI.
# Refuses to run while a glide tray runs: only one may.
param(
    [Parameter(Mandatory = $true)][string]$Glide,
    [int]$TimeoutSeconds = 90
)
$ErrorActionPreference = "Stop"
Add-Type -AssemblyName System.Speech

$cases = @(
    @{ Name = "wake + request"; Say = 'Hey glide, what day is it today?'; Heard = 'what day is it' },
    @{ Name = "wake, pause, request"; Say = 'Hey glide. <break time="1500ms"/> What day is it today?'; Heard = 'what day is it' },
    @{ Name = "near-sounding speech"; Say = 'Hey Clyde, are you coming tonight?'; Heard = $null }
)
# Without a request, how long to watch that none runs, once the tray
# listens (when its brain is ready).
$quietSeconds = 20

$tray = Join-Path $Glide "glide-tray.exe"
if (-not (Test-Path $tray)) { throw "no glide-tray.exe in $Glide" }
if (-not [Environment]::GetEnvironmentVariable("OPENAI_API_KEY")) { throw "OPENAI_API_KEY is not set" }
if (Get-Process glide-tray -ErrorAction SilentlyContinue) { throw "a glide tray is running: quit it first" }

# A folder of its own, removed at the end.
$work = Join-Path $env:TEMP ("glide-hands-free-" + [guid]::NewGuid().ToString("N"))
New-Item -ItemType Directory (Join-Path $work "data\glide") | Out-Null
$brainLog = Join-Path $work "data\glide\logs\brain.log"

# The tray listens once its brain is ready, which the brain's log says.
function Wait-Brain([datetime]$deadline) {
    while ((Get-Date) -lt $deadline) {
        if ((Test-Path $brainLog) -and (Select-String -Path $brainLog -Pattern "brain listening on" -Quiet)) { return $true }
        Start-Sleep -Seconds 1
    }
    $false
}
# Drive allowed, so no box waits for an answer: the tray runs tasks only in Drive.
Set-Content -Encoding ascii (Join-Path $work "data\glide\settings.txt") "hands_free=on", "drive=allowed"
$format = New-Object System.Speech.AudioFormat.SpeechAudioFormatInfo 16000, ([System.Speech.AudioFormat.AudioBitsPerSample]::Sixteen), ([System.Speech.AudioFormat.AudioChannel]::Mono)
$ssml = '<speak version="1.0" xmlns="http://www.w3.org/2001/10/synthesis" xml:lang="en-US">{0}<break time="1500ms"/></speak>'

function Save-Speech([string]$say, [string]$wav) {
    $tts = New-Object System.Speech.Synthesis.SpeechSynthesizer
    try {
        $tts.SetOutputToWaveFile($wav, $format)
        $tts.SpeakSsml(($ssml -f $say))
    } finally { $tts.Dispose() }
}

# The text of every child window of the tray's popover (WM_GETTEXT works
# across processes, whatever UI Automation makes of the controls).
Add-Type -TypeDefinition @"
using System;
using System.Collections.Generic;
using System.Runtime.InteropServices;
using System.Text;
public static class PopoverText {
    delegate bool EnumProc(IntPtr hwnd, IntPtr data);
    [DllImport("user32.dll")] static extern bool EnumWindows(EnumProc proc, IntPtr data);
    [DllImport("user32.dll")] static extern bool EnumChildWindows(IntPtr parent, EnumProc proc, IntPtr data);
    [DllImport("user32.dll")] static extern uint GetWindowThreadProcessId(IntPtr hwnd, out uint pid);
    [DllImport("user32.dll", CharSet = CharSet.Unicode)] static extern int GetClassName(IntPtr hwnd, StringBuilder name, int size);
    [DllImport("user32.dll", CharSet = CharSet.Unicode)] static extern IntPtr SendMessage(IntPtr hwnd, uint msg, IntPtr wparam, StringBuilder text);
    [DllImport("user32.dll")] static extern IntPtr SendMessage(IntPtr hwnd, uint msg, IntPtr wparam, IntPtr lparam);
    const uint WM_GETTEXT = 0x000D, WM_GETTEXTLENGTH = 0x000E;
    static string Text(IntPtr hwnd) {
        int length = (int)SendMessage(hwnd, WM_GETTEXTLENGTH, IntPtr.Zero, IntPtr.Zero);
        var text = new StringBuilder(length + 1);
        SendMessage(hwnd, WM_GETTEXT, (IntPtr)(length + 1), text);
        return text.ToString();
    }
    public static string Of(uint trayId) {
        var lines = new List<string>();
        EnumWindows((window, _) => {
            uint pid;
            GetWindowThreadProcessId(window, out pid);
            var name = new StringBuilder(64);
            GetClassName(window, name, name.Capacity);
            if (pid == trayId && name.ToString() == "glide.popover") {
                EnumChildWindows(window, (child, __) => { lines.Add(Text(child)); return true; }, IntPtr.Zero);
            }
            return true;
        }, IntPtr.Zero);
        return string.Join("\n", lines);
    }
}
"@

function Read-PopoverText([int]$trayId) {
    [PopoverText]::Of([uint32]$trayId) -replace "`r", ""
}

function Invoke-Case($case) {
    $wav = Join-Path $work ("case-" + [guid]::NewGuid().ToString("N") + ".wav")
    Save-Speech $case.Say $wav
    # This case's brain writes its own log.
    Remove-Item $brainLog -ErrorAction SilentlyContinue
    $saved = @{ LOCALAPPDATA = $env:LOCALAPPDATA; GLIDE_HANDS_FREE_WAV = $env:GLIDE_HANDS_FREE_WAV }
    $env:LOCALAPPDATA = Join-Path $work "data"
    $env:GLIDE_HANDS_FREE_WAV = $wav
    try { $process = Start-Process -FilePath $tray -PassThru }
    finally {
        $env:LOCALAPPDATA = $saved.LOCALAPPDATA
        $env:GLIDE_HANDS_FREE_WAV = $saved.GLIDE_HANDS_FREE_WAV
    }
    try {
        $text = ""
        if (-not (Wait-Brain (Get-Date).AddSeconds($TimeoutSeconds))) {
            return [pscustomobject]@{ Case = $case.Name; Passed = $false; Heard = "(the brain did not start)" }
        }
        $waitFor = if ($case.Heard) { $TimeoutSeconds } else { $quietSeconds }
        $deadline = (Get-Date).AddSeconds($waitFor)
        while ((Get-Date) -lt $deadline) {
            Start-Sleep -Seconds 2
            $text = Read-PopoverText $process.Id
            if ($text -match "(?m)^(done:|\(stopped|error)") { break }
        }
        $heard = ([regex]::Match($text, "(?m)^heard: (.*)$")).Groups[1].Value
        $passed = if ($case.Heard) {
            $heard.ToLowerInvariant() -like "*$($case.Heard)*"
        } else { -not $heard }
        [pscustomobject]@{ Case = $case.Name; Passed = $passed; Heard = $heard }
    } finally {
        Stop-Process -Id $process.Id -Force -ErrorAction SilentlyContinue
        $process.WaitForExit(10000) | Out-Null
    }
}

try {
    $results = foreach ($case in $cases) { Invoke-Case $case }
    $results | Format-Table -AutoSize | Out-String -Width 200
    $failed = @($results | Where-Object { -not $_.Passed }).Count
    $results = @($results)
    "{0} of {1} passed" -f ($results.Count - $failed), $results.Count
    if ($failed) { exit 1 }
} finally {
    Remove-Item -Recurse -Force $work -ErrorAction SilentlyContinue
}
