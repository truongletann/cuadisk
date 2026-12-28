# Install cuadisk: downloads latest cuadisk.exe from GitHub Releases into %LOCALAPPDATA%\Programs\cuadisk,
# adds it to User PATH, and creates a Start Menu shortcut.
#   irm https://raw.githubusercontent.com/truongletann/cuadisk/main/scripts/install.ps1 | iex
$ErrorActionPreference = 'Stop'
[Net.ServicePointManager]::SecurityProtocol = [Net.SecurityProtocolType]::Tls12

$url = 'https://github.com/truongletann/cuadisk/releases/latest/download/cuadisk.exe'
$installDir = Join-Path $env:LOCALAPPDATA 'Programs\cuadisk'
$targetExe = Join-Path $installDir 'cuadisk.exe'
$tmp = Join-Path $env:TEMP ("cuadisk-setup-" + [guid]::NewGuid().ToString('N'))
$tmpExe = Join-Path $tmp 'cuadisk.exe'

try {
    New-Item -ItemType Directory -Path $tmp -Force | Out-Null
    Write-Host "Downloading $url ..."
    Invoke-WebRequest -Uri $url -OutFile $tmpExe -UseBasicParsing
    Unblock-File -Path $tmpExe -ErrorAction SilentlyContinue

    $running = Get-Process -Name 'cuadisk' -ErrorAction SilentlyContinue
    if ($running) {
        Write-Host "Closing running cuadisk instance..."
        $running | Stop-Process -Force -ErrorAction SilentlyContinue
        Start-Sleep -Milliseconds 400
    }

    New-Item -ItemType Directory -Path $installDir -Force | Out-Null
    Copy-Item -Path $tmpExe -Destination $targetExe -Force

    # Add to User PATH if not already present
    $userPath = [Environment]::GetEnvironmentVariable('Path', 'User')
    if (-not $userPath) { $userPath = '' }
    $entries = $userPath -split ';' | Where-Object { $_ -and $_.Trim() -ne '' }
    $hasDir = $entries | Where-Object { $_.TrimEnd('\') -ieq $installDir.TrimEnd('\') }
    if (-not $hasDir) {
        $newPath = ($entries + $installDir) -join ';'
        [Environment]::SetEnvironmentVariable('Path', $newPath, 'User')
        if ($env:Path -notlike "*$installDir*") {
            $env:Path = "$env:Path;$installDir"
        }
    }

    # Create Start Menu shortcut
    $startMenuDir = Join-Path $env:APPDATA 'Microsoft\Windows\Start Menu\Programs'
    if (Test-Path $startMenuDir) {
        $lnkPath = Join-Path $startMenuDir 'cuadisk.lnk'
        $shell = New-Object -ComObject WScript.Shell
        $sc = $shell.CreateShortcut($lnkPath)
        $sc.TargetPath = $targetExe
        $sc.WorkingDirectory = $installDir
        $sc.IconLocation = "$targetExe,0"
        $sc.Description = 'cuadisk - Fast Windows disk analyzer & dev cleaner'
        $sc.Save()
    }

    Write-Host "Installed cuadisk to $targetExe" -ForegroundColor Green
    Write-Host "Launch from Start Menu ('cuadisk') or run 'cuadisk' in a new PowerShell window."
} catch {
    Write-Host "Install failed: $_" -ForegroundColor Red
} finally {
    Remove-Item -Recurse -Force $tmp -ErrorAction SilentlyContinue
}
