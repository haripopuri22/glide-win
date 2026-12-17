# Install glide, the unofficial Windows app for Freefall's voice and screen
# agent, in one line (PowerShell):
#
#   irm https://raw.githubusercontent.com/haripopuri22/glide-win/main/packaging/install.ps1 | iex
#
# Downloads glide-windows-x64.zip from the latest release of
# https://github.com/haripopuri22/glide-win, checks it against SHA256SUMS
# from the same release, unpacks it to %LOCALAPPDATA%\Programs\glide (no
# administrator rights), adds glide to the Start menu and starts it.
#
# A checksum that is missing or does not match stops the script before
# anything is unpacked or installed. glide is not affiliated with Freefall.
#
# Optional settings (environment):
#   GLIDE_INSTALL_DIR     where glide goes (default %LOCALAPPDATA%\Programs\glide)
#   GLIDE_NO_OPEN=1       do not start glide when done
#   GLIDE_NO_SHORTCUT=1   do not add glide to the Start menu
#   GLIDE_RELEASE_URL     fetch release files from here instead (mirrors, tests)

& {
    $ErrorActionPreference = "Stop"
    Set-StrictMode -Version 2

    $Repo = "haripopuri22/glide-win"
    $ZipName = "glide-windows-x64.zip"
    $SumsName = "SHA256SUMS"

    function Say([string]$Text) { Write-Host $Text }
    function Fail([string]$Text) { throw "glide install: $Text" }

    function Get-ReleaseBase {
        if ($env:GLIDE_RELEASE_URL) { return $env:GLIDE_RELEASE_URL.TrimEnd("/") }
        return "https://github.com/$Repo/releases/latest/download"
    }

    # HTTPS only (file:// for a local mirror).
    function Get-File([string]$Url, [string]$Path) {
        if ($Url -notmatch '^(https|file)://') { Fail "refusing to download over anything but HTTPS: $Url" }
        try {
            (New-Object System.Net.WebClient).DownloadFile($Url, $Path)
        } catch {
            Fail "could not download $Url (is there a release with this file yet?)"
        }
    }

    # The SHA-256 SHA256SUMS lists for $Name, lowercase; fails when absent.
    function Get-ExpectedHash([string]$SumsPath, [string]$Name) {
        foreach ($line in Get-Content -LiteralPath $SumsPath) {
            $parts = $line.Trim() -split '\s+', 2
            if ($parts.Count -eq 2 -and $parts[1].TrimStart('*') -eq $Name) {
                $hash = $parts[0].ToLowerInvariant()
                if ($hash -notmatch '^[0-9a-f]{64}$') { Fail "$SumsName has a malformed line for $Name; nothing was installed" }
                return $hash
            }
        }
        Fail "$Name is not listed in $SumsName; nothing was installed"
    }

    function Stop-InstalledGlide([string]$Dir) {
        $running = Get-Process glide-tray, glide -ErrorAction SilentlyContinue |
            Where-Object { $_.Path -and $_.Path.StartsWith($Dir, [StringComparison]::OrdinalIgnoreCase) }
        if ($running) {
            Say "Closing the glide that is running from $Dir, to replace it..."
            $running | Stop-Process -Force
            Start-Sleep -Seconds 2
        }
    }

    function Add-StartMenuShortcut([string]$Target) {
        $programs = [Environment]::GetFolderPath("Programs")
        $shell = New-Object -ComObject WScript.Shell
        $link = $shell.CreateShortcut((Join-Path $programs "glide.lnk"))
        $link.TargetPath = $Target
        $link.WorkingDirectory = Split-Path $Target
        $link.Description = "glide: voice and screen agent (unofficial Windows app for Freefall)"
        $link.Save()
    }

    if (-not [Environment]::Is64BitOperatingSystem) { Fail "glide needs 64-bit Windows 10 or 11" }
    # Windows PowerShell 5.1 may not offer TLS 1.2 by default.
    [Net.ServicePointManager]::SecurityProtocol = [Net.ServicePointManager]::SecurityProtocol -bor [Net.SecurityProtocolType]::Tls12

    $Dir = if ($env:GLIDE_INSTALL_DIR) { $env:GLIDE_INSTALL_DIR } else { Join-Path $env:LOCALAPPDATA "Programs\glide" }
    $Base = Get-ReleaseBase
    $Temp = Join-Path ([IO.Path]::GetTempPath()) ("glide-install-" + [Guid]::NewGuid().ToString("N"))
    New-Item -ItemType Directory -Path $Temp | Out-Null
    try {
        Say "Downloading glide from $Base ..."
        $Zip = Join-Path $Temp $ZipName
        $Sums = Join-Path $Temp $SumsName
        Get-File "$Base/$SumsName" $Sums
        Get-File "$Base/$ZipName" $Zip

        $expected = Get-ExpectedHash $Sums $ZipName
        $actual = (Get-FileHash -Algorithm SHA256 -LiteralPath $Zip).Hash.ToLowerInvariant()
        if ($actual -ne $expected) { Fail "$ZipName does not match $SumsName (got $actual); nothing was installed" }
        Say "Checksum OK ($actual)."

        $Stage = Join-Path $Temp "stage"
        Expand-Archive -LiteralPath $Zip -DestinationPath $Stage
        if (-not (Test-Path (Join-Path $Stage "glide-tray.exe"))) { Fail "the download has no glide-tray.exe; nothing was installed" }
        Get-ChildItem -LiteralPath $Stage -Recurse -File | Unblock-File

        Stop-InstalledGlide $Dir
        if (Test-Path -LiteralPath $Dir) { Remove-Item -LiteralPath $Dir -Recurse -Force }
        New-Item -ItemType Directory -Path (Split-Path $Dir) -Force | Out-Null
        Move-Item -LiteralPath $Stage -Destination $Dir
    } finally {
        Remove-Item -LiteralPath $Temp -Recurse -Force -ErrorAction SilentlyContinue
    }

    $Tray = Join-Path $Dir "glide-tray.exe"
    if (-not $env:GLIDE_NO_SHORTCUT) { Add-StartMenuShortcut $Tray }
    Say ""
    Say "glide is installed in $Dir"
    Say "  - Its icon is in the tray, by the clock. Click it to type a task, or hold Ctrl+Space to talk."
    Say "  - No model key yet? Pick Model > Demo in the tray menu for a scripted dry run."
    Say "  - For Claude Code:  claude mcp add glide -- `"$Dir\glide.exe`" mcp"
    if (-not $env:GLIDE_NO_OPEN) { Start-Process -FilePath $Tray }
}
