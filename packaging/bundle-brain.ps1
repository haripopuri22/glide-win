#Requires -Version 7
<#
.SYNOPSIS
  Build glide for Windows x64 with Freefall's brain bundled next to it:
  packaging\out\glide-windows-x64.zip (glide.exe, glide-tray.exe, brain\python\...).

.DESCRIPTION
  1. Freefall at the commit Cargo.toml pins, so the brain and the client
     crates come from one Freefall version.
  2. glide.exe and glide-tray.exe (cargo build --locked --release), with no
     build-machine paths.
  3. The python.org Windows embeddable Python, pinned by SHA-256, every
     executable file checked for its exact expected signer (Smart App Control
     runs signed code only).
  4. The brain's dependencies from Freefall's hash lock (wheels only, PyPI
     only, --require-hashes) and the brain itself, built offline.
  5. A smoke test: the bundled glide starts the bundled brain and a client
     session opens.

  Steps 3 and 4 follow Freefall's clients\windows\packaging\build-msi.ps1
  (MIT, Copyright (c) 2026 Freefall contributors), at the same commit.

  It builds files. It does not sign, upload or publish anything.

.EXAMPLE
  pwsh packaging\bundle-brain.ps1 -HostPython py -HostPythonArgs -3.13
#>
param(
  # Bump both together: the SHA-256 python.org lists for python-<version>-embed-amd64.zip.
  [ValidatePattern('^3\.\d+\.\d+$')] [string] $PythonVersion = "3.13.17",
  [ValidatePattern('^[0-9a-fA-F]{64}$')] [string] $PythonSha256 = "9e35319bffedab8b36ad44d8f377cb4f1733bcec257a0b6d04d94f01486ddb38",
  # A full Python of the same major.minor that runs pip (CI: actions/setup-python).
  [string] $HostPython = "python",
  # Arguments that pick the version, for the py launcher: -HostPythonArgs -3.13
  [string[]] $HostPythonArgs = @()
)

$ErrorActionPreference = "Stop"
Set-StrictMode -Version Latest

$Root = (Resolve-Path -LiteralPath (Join-Path $PSScriptRoot "..")).Path
$Out = Join-Path $PSScriptRoot "out"
$Stage = Join-Path $Out "stage"
$Freefall = Join-Path $Out "freefall"

function Invoke-Checked([string] $What, [scriptblock] $Command) {
  & $Command
  if ($LASTEXITCODE -ne 0) { throw "$What failed (exit $LASTEXITCODE)" }
}

# One spelling for a folder, whatever its slashes or a trailing separator.
function Get-FullDir([string] $Path) {
  [IO.Path]::GetFullPath($Path).Replace('/', '\').TrimEnd('\')
}

function Invoke-HostPython { & $HostPython @HostPythonArgs @args }

if (Test-Path -LiteralPath $Stage) { Remove-Item -LiteralPath $Stage -Recurse -Force }
New-Item -ItemType Directory -Force -Path $Stage | Out-Null

Write-Host "1/5 Freefall at the commit Cargo.toml pins"
# Each Freefall crate names the commit; they must all name the same one.
$Revs = @(Select-String -LiteralPath (Join-Path $Root "Cargo.toml") -Pattern '^rev = "([0-9a-f]{40})"$' |
  ForEach-Object { $_.Matches[0].Groups[1].Value } | Sort-Object -Unique)
if ($Revs.Count -ne 1) { throw "expected one 40-character Freefall commit in Cargo.toml, found $($Revs.Count)" }
$Rev = $Revs[0]
if (Test-Path -LiteralPath $Freefall) { Remove-Item -LiteralPath $Freefall -Recurse -Force }
Invoke-Checked "git init" { git init -q $Freefall }
Invoke-Checked "git fetch" { git -C $Freefall fetch -q --depth 1 https://github.com/walidboulanouar/freefall $Rev }
Invoke-Checked "git checkout" { git -C $Freefall -c advice.detachedHead=false checkout -q FETCH_HEAD }
$Head = (git -C $Freefall rev-parse HEAD).Trim()
if ($Head -ne $Rev) { throw "checked out $Head, expected $Rev" }
# glide-win's small changes to the brain (packaging/brain-patches/README.md).
foreach ($Patch in Get-ChildItem -LiteralPath (Join-Path $Root "packaging\brain-patches") -Filter "*.patch" | Sort-Object Name) {
  Invoke-Checked "git apply $($Patch.Name)" { git -C $Freefall apply -p1 $Patch.FullName }
}

Write-Host "2/5 glide.exe and glide-tray.exe (release)"
$CargoHome = if ($env:CARGO_HOME) { $env:CARGO_HOME } else { Join-Path $HOME ".cargo" }
$PreviousRustFlags = $env:CARGO_ENCODED_RUSTFLAGS
try {
  # Panic locations name the checkout and the cargo registry (the user name).
  # Encoded flags are split on 0x1F only, so paths with spaces stay whole.
  $env:CARGO_ENCODED_RUSTFLAGS = @("--remap-path-prefix=$Root=glide", "--remap-path-prefix=$CargoHome=cargo") -join [char]0x1F
  Invoke-Checked "cargo build" { cargo build --locked --release --manifest-path (Join-Path $Root "Cargo.toml") --bin glide --bin glide-tray }
} finally {
  $env:CARGO_ENCODED_RUSTFLAGS = $PreviousRustFlags
}
$TargetDir = if ($env:CARGO_TARGET_DIR) { $env:CARGO_TARGET_DIR } else { Join-Path $Root "target" }
$Glide = Join-Path $Stage "glide.exe"
Copy-Item -LiteralPath (Join-Path $TargetDir "release\glide.exe") -Destination $Glide
$GlideTray = Join-Path $Stage "glide-tray.exe"
Copy-Item -LiteralPath (Join-Path $TargetDir "release\glide-tray.exe") -Destination $GlideTray

Write-Host "3/5 python.org embeddable Python $PythonVersion, checked and signed"
$Archive = Join-Path $Out "python-$PythonVersion-embed-amd64.zip"
Invoke-WebRequest -Uri "https://www.python.org/ftp/python/$PythonVersion/python-$PythonVersion-embed-amd64.zip" -OutFile $Archive -UseBasicParsing
$Actual = (Get-FileHash -Algorithm SHA256 -LiteralPath $Archive).Hash
if ($Actual -ne $PythonSha256.ToUpperInvariant()) { throw "Python archive SHA-256 is $Actual, expected $PythonSha256" }
$PyDir = Join-Path $Stage "brain\python"
$PyDirFull = Get-FullDir $PyDir
Expand-Archive -LiteralPath $Archive -DestinationPath $PyDir
$Python = Join-Path $PyDir "python.exe"
if (-not (Test-Path -LiteralPath $Python)) { throw "the archive has no python.exe (use the embed-amd64 zip)" }
# Signers as Freefall's build checks them: the PSF for Python's own files,
# Microsoft for the two Visual C++ runtime DLLs, matched by thumbprint and
# exact name. A version bump can change them: every mismatch is listed.
$PsfName = "Python Software Foundation"
$PsfThumbprints = @(
  "BC3C0F36FC89EE2CAB2F6A91C724C8C0DB625032",  # python.exe, the core DLLs and the .pyd files
  "D168B1A7474EF0190D23B7CABEB4482986ED73F6",  # libcrypto-3.dll, libssl-3.dll
  "36168EE17C1A240517388540C903BB6717DD2563"   # libffi-8.dll
)
$MsSigners = @{
  "2650247AC56048BC7928663C02733D25898A1D6E" = "Microsoft Windows Software Compatibility Publisher"  # embedded
  "AD714D3C4B2B794A95441375C954130E9109EF4C" = "Microsoft Windows"  # Windows system catalog
}
$MsFiles = @("vcruntime140.dll", "vcruntime140_1.dll")
$PeFilter = { $_.Extension -in @(".exe", ".dll", ".pyd") }
$SimpleName = [System.Security.Cryptography.X509Certificates.X509NameType]::SimpleName
$PyBinaries = @(Get-ChildItem -LiteralPath $PyDir -Recurse -File | Where-Object $PeFilter)
if ($PyBinaries.Count -lt 10) { throw "too few binaries in the embeddable Python ($($PyBinaries.Count))" }
$Unexpected = @()
foreach ($f in $PyBinaries) {
  $sig = Get-AuthenticodeSignature -LiteralPath $f.FullName
  $cert = $sig.SignerCertificate
  $cn = if ($cert) { $cert.GetNameInfo($SimpleName, $false) } else { "" }
  $thumb = if ($cert) { $cert.Thumbprint.ToUpperInvariant() } else { "" }
  if ($MsFiles -ccontains $f.Name -and (Get-FullDir $f.DirectoryName) -eq $PyDirFull) {
    $ok = $sig.Status -eq "Valid" -and $MsSigners.ContainsKey($thumb) -and $cn -ceq $MsSigners[$thumb]
  } else {
    $ok = $sig.Status -eq "Valid" -and $cn -ceq $PsfName -and $PsfThumbprints -ccontains $thumb
  }
  if (-not $ok) { $Unexpected += "$($f.Name): status $($sig.Status), signer '$cn', thumbprint $thumb" }
}
if ($Unexpected.Count -gt 0) {
  foreach ($line in $Unexpected) { Write-Host "unexpected signature: $line" }
  throw "$($Unexpected.Count) file(s) in the embeddable Python have an unexpected signature"
}
# The ._pth file is the whole sys.path of an embeddable Python.
$Pth = @(Get-ChildItem -LiteralPath $PyDir -Filter "python*._pth")
if ($Pth.Count -ne 1) { throw "expected one python*._pth file, found $($Pth.Count)" }
$StdlibZip = $Pth[0].BaseName + ".zip"
Set-Content -LiteralPath $Pth[0].FullName -Encoding ascii -Value @($StdlibZip, ".", "Lib\site-packages", "import site")
$SitePackages = Join-Path $PyDir "Lib\site-packages"
New-Item -ItemType Directory -Force -Path $SitePackages | Out-Null

Write-Host "4/5 brain and its hash-locked dependencies (wheels only)"
$Want = ($PythonVersion -split '\.')[0..1] -join '.'
$HostMinor = (Invoke-HostPython -c "import sys; print('%d.%d' % sys.version_info[:2])").Trim()
if ($LASTEXITCODE -ne 0) { throw "cannot run the host Python '$HostPython'" }
if ($HostMinor -ne $Want) { throw "the host Python is $HostMinor; it must be $Want, like the embeddable Python" }
$Lock = Join-Path $Freefall "scripts\brain-lock-windows.txt"
$LockTool = Join-Path $Freefall "scripts\dmg_brain.py"
Get-ChildItem env: | Where-Object { $_.Name -like "PIP_*" } | ForEach-Object { Remove-Item -LiteralPath "env:$($_.Name)" }
$env:PIP_CONFIG_FILE = "nul"
$env:PIP_NO_INPUT = "1"
Invoke-Checked "lock check" { Invoke-HostPython -I $LockTool check-lock --target windows }
$BuildVenv = Join-Path $Out "build-venv"
if (Test-Path -LiteralPath $BuildVenv) { Remove-Item -LiteralPath $BuildVenv -Recurse -Force }
Invoke-Checked "build venv" { Invoke-HostPython -I -m venv $BuildVenv }
$Pip = Join-Path $BuildVenv "Scripts\python.exe"
$Common = @("-I", "-m", "pip", "install", "--disable-pip-version-check", "--no-cache-dir", "--no-compile",
  "--no-warn-script-location", "--no-deps")
$Locked = @("--require-hashes", "--only-binary", ":all:", "--index-url", "https://pypi.org/simple", "-r", $Lock)
Invoke-Checked "locked wheels into the build venv" { & $Pip @Common @Locked }
Invoke-Checked "pip check" { & $Pip -I -m pip check }
$Report = Join-Path $Out "pip-report.json"
Invoke-Checked "locked wheels" { & $Pip @Common @Locked --target $SitePackages --report $Report }
Invoke-Checked "report check" { Invoke-HostPython -I $LockTool check-report --target windows --report $Report }
Invoke-Checked "brain install" { & $Pip @Common --target $SitePackages --no-build-isolation --no-index $Freefall }
Remove-Item -LiteralPath $BuildVenv -Recurse -Force
Get-ChildItem -LiteralPath $SitePackages -Recurse -Filter "direct_url.json" | Remove-Item -Force
# Leave out what the brain never runs, as Freefall's build does.
$Pruned = @()
foreach ($Pattern in @("setuptools", "setuptools-*.dist-info", "_distutils_hack", "distutils-precedence.pth",
    "adodbapi", "isapi", "pythonwin", "win32com", "win32comext", "pythoncom.py",
    "win32\Demos", "win32\test", "win32\scripts", "win32\include", "win32\libs")) {
  foreach ($Item in @(Get-Item -Path (Join-Path $SitePackages $Pattern) -ErrorAction SilentlyContinue)) {
    Remove-Item -LiteralPath $Item.FullName -Recurse -Force
    $Pruned += $Item.Name
  }
}
$Win32Keep = @("win32api.pyd", "win32job.pyd", "_win32sysloader.pyd")
$Win32Dir = Join-Path $SitePackages "win32"
if (-not (Test-Path -LiteralPath (Join-Path $Win32Dir "win32api.pyd"))) { throw "pywin32's win32\win32api.pyd is missing: its layout changed" }
foreach ($Item in @(Get-ChildItem -LiteralPath $Win32Dir -File | Where-Object $PeFilter | Where-Object { $Win32Keep -notcontains $_.Name }) +
    @(Get-ChildItem -LiteralPath (Join-Path $SitePackages "pywin32_system32") -File -Filter "pythoncom*.dll")) {
  Remove-Item -LiteralPath $Item.FullName -Force
  $Pruned += $Item.Name
}
if (-not ($Pruned -contains "setuptools" -and $Pruned -contains "pythonwin")) {
  throw "setuptools or pywin32's pythonwin was not found to leave out: check the prune list ($($Pruned -join ', '))"
}
foreach ($Scripts in @((Join-Path $SitePackages "bin"), (Join-Path $PyDir "Scripts"))) {
  if (Test-Path -LiteralPath $Scripts) { Remove-Item -LiteralPath $Scripts -Recurse -Force }
}
Get-ChildItem -LiteralPath $PyDir -Recurse -Directory -Filter "__pycache__" | Remove-Item -Recurse -Force
Invoke-Checked "compileall" { & $Python -I -B -m compileall -f -q -j 0 --invalidation-mode unchecked-hash -s $PyDir -p "brain\python" (Join-Path $PyDir "Lib") }
Invoke-Checked "brain import" { & $Python -I -B -c "import freefall, sys; print('brain', freefall.__name__, sys.version)" }
Invoke-Checked "pywin32 import" { & $Python -I -B -c "import pywintypes, win32api, win32con, win32job, mcp.os.win32.utilities; print('pywin32 ok')" }
Copy-Item -LiteralPath (Join-Path $Freefall "LICENSE") -Destination (Join-Path $Stage "brain\LICENSE-freefall.txt")
Copy-Item -LiteralPath (Join-Path $Root "LICENSE") -Destination (Join-Path $Stage "LICENSE.txt")
Copy-Item -LiteralPath (Join-Path $Root "NOTICE") -Destination (Join-Path $Stage "NOTICE.txt")

# Nothing we built may name this machine's folders.
$Needles = @($Root, $Freefall, $Stage, $CargoHome) | ForEach-Object { $_; $_.Replace('\', '/') } | Select-Object -Unique
$BrainFiles = @(Get-ChildItem -LiteralPath $SitePackages -Directory |
  Where-Object { $_.Name -eq "freefall" -or $_.Name -like "freefall-*.dist-info" } | Get-ChildItem -Recurse -File)
# The brain is dozens of modules plus its dist-info: a handful means the layout changed.
if ($BrainFiles.Count -lt 10) { throw "only $($BrainFiles.Count) brain files found to check for build paths" }
$Own = @(Get-Item -LiteralPath $Glide, $GlideTray) + $BrainFiles
$Hits = @($Own | Select-String -SimpleMatch -Pattern $Needles -List)
if ($Hits) {
  $Hits | ForEach-Object { Write-Host "build path in: $($_.Path)" }
  throw "build-machine paths left in the bundle (see above)"
}

Write-Host "5/5 smoke test: the bundled glide starts the bundled brain"
$BrainOut = Join-Path $Out "smoke-brain.txt"
$Brain = Start-Process -FilePath $Glide -ArgumentList "brain" -RedirectStandardOutput $BrainOut -PassThru -WindowStyle Hidden
try {
  $Url = $null
  for ($i = 0; $i -lt 120 -and -not $Url; $i++) {
    Start-Sleep -Milliseconds 500
    if ($Brain.HasExited) { throw "glide brain exited ($($Brain.ExitCode)); see %LOCALAPPDATA%\glide\logs\brain.log" }
    $Match = Select-String -LiteralPath $BrainOut -Pattern 'ws://\S+' -ErrorAction SilentlyContinue | Select-Object -First 1
    if ($Match) { $Url = $Match.Matches[0].Value }
  }
  if (-not $Url) { throw "the bundled brain did not start within 60 s" }
  Invoke-Checked "client session" { & $Glide --brain $Url --fake --seconds 5 }
} finally {
  if (-not $Brain.HasExited) { Stop-Process -Id $Brain.Id -Force }
}

$Zip = Join-Path $Out "glide-windows-x64.zip"
if (Test-Path -LiteralPath $Zip) { Remove-Item -LiteralPath $Zip -Force }
Compress-Archive -Path (Join-Path $Stage "*") -DestinationPath $Zip
$Size = [math]::Round((Get-Item -LiteralPath $Zip).Length / 1MB, 1)
Write-Host "built $Zip ($Size MB) with Freefall $Rev"
