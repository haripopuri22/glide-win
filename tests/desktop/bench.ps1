<#
Client speed benchmark: Freefall's speed benchmark, with glide's own Windows
client in the loop.

Freefall's scripts/bench_speed.py times the brain against a simulated app
(benchmarks/brain-speed.md). Here the same brain runs with the same stand-in
model (fake:scripted, 1.2 s to the first token; the fake decider, 0.4 s) and
the same five requests, but glide is the client: it captures the real screen,
reads the accessibility table and acts on glide's fixture app
(examples/glide_fixture.rs), which logs when each action lands. So every
number is a property of glide plus Freefall's brain under those stated model
latencies, not of any model.

Requests are typed (--text): no speech-to-text, as Freefall's run with
--stt-ms 0. Clocks, in ms, all from the moment glide is started for the
request (the tray starts one glide per request):

  session   the brain's session is open (glide connected)
  action    glide acknowledged the first command that acts
  landed    the fixture saw the effect (searched, find open, pressed, ...)
  done      glide exited: the task's end reached it

Each run is bound to the fixture (--private glide_fixture, as the desktop
suite does), in Background mode as Freefall's run is: glide acts on the
fixture's controls and leaves the mouse and keyboard alone. -Mode drive
moves the real mouse and keyboard instead, still only on the fixture's
window; Esc twice stops glide. "find" presses the fixture's Find button:
Windows' Background mode sends no shortcuts like ctrl+f.

The brain is Freefall's, started by tests/desktop/bench_brain.py: it lets
the scripted model act outside dry-run, as Freefall's benchmark does in its
own process. No model key is used: the brain runs with none.

    cargo build --release --examples
    powershell -NoProfile -File tests\desktop\bench.ps1 -Glide <folder with glide.exe> -Runs 20
#>
param(
    [string]$Glide = "$env:LOCALAPPDATA\Programs\glide",
    [int]$Runs = 20,
    [ValidateSet("background", "drive")][string]$Mode = "background",
    [double]$TtftMs = 1200,
    [double]$DecideMs = 400,
    [string]$Report = "",
    [string]$Examples = "$PSScriptRoot\..\..\target\release\examples"
)
$ErrorActionPreference = "Stop"

$exe = Join-Path $Glide "glide.exe"
$python = Join-Path $Glide "brain\python\python.exe"
$fixtureExe = Join-Path $Examples "glide_fixture.exe"
foreach ($file in $exe, $python, $fixtureExe) { if (-not (Test-Path $file)) { throw "missing $file" } }
$work = Join-Path ([IO.Path]::GetTempPath()) ("glide-bench-" + [Guid]::NewGuid().ToString("N").Substring(0, 8))
New-Item -ItemType Directory $work | Out-Null
if (-not $Report) { $Report = Join-Path $work "bench.md" }

# The five requests of Freefall's benchmark, scripted against the fixture as
# the brain sees it (Get-FixtureTable): element numbers, and the Search
# button's centre in frame pixels, which depend on the display's scaling.
function New-Scenarios($Table) {
    $field, $search, $find = $Table.Field, $Table.Search, $Table.Find
    @(
        @{ Name = "search"; Say = "Type Jev into the search field, then press the Search button."; Script = "type #$($field.N) `"Jev`"`npress #$($search.N)`n---`ndone `"searched for Jev`""; Landed = 'searched query=Jev' },
        @{ Name = "answer"; Say = "What does the result label say?"; Script = "say `"It says No search yet.`"`ndone `"answered`""; Landed = $null },
        @{ Name = "scroll"; Say = "Scroll down."; Script = "done `"nothing to do`""; Landed = 'scrolled top=[1-9]' },
        @{ Name = "find"; Say = "Open the find bar."; Script = "press #$($find.N)`n---`ndone `"find bar open`""; Landed = 'find open' },
        @{ Name = "click"; Say = "Click the Search button."; Script = "click $($search.X) $($search.Y)`n---`ndone `"clicked Search`""; Landed = 'pressed search' }
    )
}

function Now { [DateTimeOffset]::UtcNow.ToUnixTimeMilliseconds() }
function Get-FreePort {
    $listener = [Net.Sockets.TcpListener]::new([Net.IPAddress]::Loopback, 0)
    $listener.Start(); $port = $listener.LocalEndpoint.Port; $listener.Stop(); $port
}

# ---- the brain: Freefall's, with the stand-in model and no key --------------

$script = Join-Path $work "script.txt"
$port = Get-FreePort
$env:FREEFALL_FAKE_SCRIPT_FILE = $script
$env:FREEFALL_FAKE_TTFT_MS = "$TtftMs"
$env:FREEFALL_FAKE_CHUNK_MS = "10"
$env:FREEFALL_FAKE_DECIDE_MS = "$DecideMs"
$env:FREEFALL_FAKE_ANSWERS = '{"step_done": 0.95, "risk": 0, "needs_replan": 0.05}'
$env:FREEFALL_LOG_SESSIONS = "1"
$env:FREEFALL_RUNS_DIR = Join-Path $work "brain-runs"
$env:GLIDE_TIMES = "1"
# Freefall's brain grants Drive only to the app that started it, which proves
# a token the brain was given; glide proves it from GLIDE_OWNER_TOKEN.
$bytes = New-Object byte[] 32
[Security.Cryptography.RandomNumberGenerator]::Create().GetBytes($bytes)
$env:FREEFALL_OWNER_TOKEN = -join ($bytes | ForEach-Object { '{0:x2}' -f $_ })
$env:GLIDE_OWNER_TOKEN = $env:FREEFALL_OWNER_TOKEN
# Nothing in this run may call a model: the brain and glide get no key.
$keys = @(Get-ChildItem env: | Where-Object { $_.Name -like "*_API_KEY" } | ForEach-Object Name)
foreach ($key in $keys) { Remove-Item "env:$key" }
Set-Content $script "" -Encoding ascii
$brain = Start-Process $python -ArgumentList "-I", "-B", "`"$PSScriptRoot\bench_brain.py`"", "serve", "--host", "127.0.0.1", "--port", "$port", "--provider", "fake:scripted", "--decider", "fake" `
    -RedirectStandardOutput (Join-Path $work "brain.txt") -RedirectStandardError (Join-Path $work "brain-err.txt") -PassThru -WindowStyle Hidden
$url = "ws://127.0.0.1:$port/v1/session"
$up = $false
for ($i = 0; $i -lt 120 -and -not $up; $i++) {
    Start-Sleep -Milliseconds 500
    try { $client = [Net.Sockets.TcpClient]::new("127.0.0.1", $port); $client.Close(); $up = $true } catch { }
}
if (-not $up) { Stop-Process -Id $brain.Id -Force; throw "the brain did not start; see $work\brain-err.txt" }
Write-Host "brain $url (fake:scripted, ttft $TtftMs ms, decide $DecideMs ms); work $work"

# ---- one run ------------------------------------------------------------------

function Start-Fixture {
    $log = Join-Path $work ("fixture-" + [Guid]::NewGuid().ToString("N").Substring(0, 8) + ".txt")
    $app = Start-Process $fixtureExe -ArgumentList "`"$log`"" -PassThru
    for ($i = 0; $i -lt 40 -and -not ((Test-Path $log) -and (Select-String -Path $log -Pattern 'ready' -Quiet)); $i++) { Start-Sleep -Milliseconds 250 }
    Start-Sleep -Milliseconds 500
    [pscustomobject]@{ App = $app; Log = $log }
}
function Get-Stamp($Lines, [string]$Pattern) {
    $line = $Lines | Where-Object { $_ -match $Pattern } | Select-Object -First 1
    if ($line -match '^\[t=(\d+)\]') { [int64]$Matches[1] } elseif ($line -match '^t=(\d+) ') { [int64]$Matches[1] } else { $null }
}
function Invoke-Run($Scenario) {
    $fixture = Start-Fixture
    try {
        $argv = @("--brain", $url, "--text", $Scenario.Say, "--mode", $Mode, "--private", "glide_fixture", "--seconds", "30")
        if ($Mode -eq "drive") { $argv += "--drive-consent" }
        $start = Now
        $ErrorActionPreference = "Continue"
        $raw = @(& $exe @argv 2>&1 | ForEach-Object { "$_" })
        $ErrorActionPreference = "Stop"
        $end = Now
        Add-Content (Join-Path $work "glide.log") (@("### $($Scenario.Name)") + $raw)
        $effects = @(Get-Content $fixture.Log)
        $landed = if ($Scenario.Landed) { Get-Stamp $effects $Scenario.Landed } else { $null }
        $answer = Get-Stamp $raw 'say: '
        $ok = $LASTEXITCODE -eq 0 -and $(if ($Scenario.Landed) { $null -ne $landed } else { $null -ne $answer })
        $since = { param($t) if ($null -eq $t) { $null } else { $t - $start } }
        [pscustomobject]@{
            Ok = $ok
            Session = & $since (Get-Stamp $raw 'session s_'); Action = & $since (Get-Stamp $raw 'ok=true')
            Landed = & $since $landed; Answer = & $since $answer; Done = $end - $start
        }
    } finally {
        if (-not $fixture.App.HasExited) { Stop-Process -Id $fixture.App.Id -Force -ErrorAction SilentlyContinue }
    }
}

# One untimed look at the fixture; its element table, as the brain logged it
# for the planner, gives the numbers and the centre the scripts use.
function Get-FixtureTable {
    Set-Content $script "done `"looked`"" -Encoding ascii
    $before = @(Get-ChildItem $env:FREEFALL_RUNS_DIR -Filter *.jsonl -ErrorAction SilentlyContinue | ForEach-Object FullName)
    $null = Invoke-Run @{ Name = "look"; Say = "Look at the window."; Landed = $null }
    $log = Get-ChildItem $env:FREEFALL_RUNS_DIR -Filter *.jsonl | Where-Object { $before -notcontains $_.FullName } | Select-Object -First 1
    if (-not $log) { throw "the brain logged no session for the look at the fixture" }
    $turn = Get-Content $log.FullName | ForEach-Object { $_ | ConvertFrom-Json } | Where-Object { $_.type -eq "turn" } | Select-Object -First 1
    $find = { param($role, $name)
        if ($turn.context -match "#(\d+) $role `"$name`" @(\d+),(\d+)") { [pscustomobject]@{ N = [int]$Matches[1]; X = [int]$Matches[2]; Y = [int]$Matches[3] } }
        else { throw "the fixture's $role `"$name`" is not in the brain's table" }
    }
    [pscustomobject]@{ Field = & $find "(?:text)?field" "Search for"; Search = & $find "button" "Search"; Find = & $find "button" "Find" }
}

function Get-Pct([object[]]$Values, [double]$P) {
    $v = @($Values | Where-Object { $null -ne $_ } | Sort-Object)
    if ($v.Count -eq 0) { return "-" }
    $v[[Math]::Min($v.Count - 1, [int][Math]::Ceiling($P * $v.Count) - 1)]
}
function Format-Clock($Results, [string]$Field) {
    $values = @($Results | ForEach-Object { $_.$Field })
    "{0} / {1}" -f (Get-Pct $values 0.5), (Get-Pct $values 0.95)
}

# ---- all runs -----------------------------------------------------------------

$rows = @()
try {
    $seen = Get-FixtureTable
    Write-Host ("fixture: field #{0}, Search #{1} at {2},{3}, Find #{4}" -f $seen.Field.N, $seen.Search.N, $seen.Search.X, $seen.Search.Y, $seen.Find.N)
    foreach ($sc in (New-Scenarios $seen)) {
        Set-Content $script $sc.Script -Encoding ascii
        $results = @()
        for ($i = 1; $i -le $Runs; $i++) {
            $r = Invoke-Run $sc
            $results += $r
            Write-Host ("{0} {1}: {2} session={3} action={4} landed={5} answer={6} done={7}" -f $sc.Name, $i, $(if ($r.Ok) { "ok" } else { "FAIL" }), $r.Session, $r.Action, $r.Landed, $r.Answer, $r.Done)
        }
        $ok = @($results | Where-Object Ok).Count
        $rows += "| {0} | {1} | {2} | {3} | {4} | {5} | {6}/{7} |" -f $sc.Name, (Format-Clock $results Session), (Format-Clock $results Action),
            (Format-Clock $results Landed), (Format-Clock $results Answer), (Format-Clock $results Done), $ok, $results.Count
    }
} finally {
    Stop-Process -Id $brain.Id -Force -ErrorAction SilentlyContinue
    Remove-Item Env:FREEFALL_FAKE_SCRIPT_FILE, Env:FREEFALL_FAKE_TTFT_MS, Env:FREEFALL_FAKE_CHUNK_MS, Env:FREEFALL_FAKE_DECIDE_MS, Env:FREEFALL_FAKE_ANSWERS, Env:FREEFALL_LOG_SESSIONS, Env:FREEFALL_RUNS_DIR, Env:GLIDE_TIMES, Env:FREEFALL_OWNER_TOKEN, Env:GLIDE_OWNER_TOKEN -ErrorAction SilentlyContinue
}

$table = @(
    "glide $((& $exe --version) -join ' '); $Runs runs a request; $Mode mode; ms from glide's start, p50 / p95",
    "",
    "| request | session | action | landed | answer | done | success |",
    "|---|---:|---:|---:|---:|---:|---:|"
) + $rows
Set-Content $Report $table -Encoding utf8
$table | ForEach-Object { Write-Host $_ }
Write-Host "report $Report; glide's output $work\glide.log"
