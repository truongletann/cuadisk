# Install cuadisk via official Windows NSIS installer (silent per-user install):
# registers cuadisk in Start Menu & Windows Installed Apps, and adds it to User PATH.
#   irm https://raw.githubusercontent.com/truongletann/cuadisk/main/scripts/install.ps1 | iex
$ErrorActionPreference = 'Stop'
[Net.ServicePointManager]::SecurityProtocol = [Net.SecurityProtocolType]::Tls12

$url = 'https://github.com/truongletann/cuadisk/releases/latest/download/cuadisk-setup.exe'
$installDir = Join-Path $env:LOCALAPPDATA 'cuadisk'
$tmp = Join-Path $env:TEMP ("cuadisk-setup-" + [guid]::NewGuid().ToString('N'))
$tmpSetup = Join-Path $tmp 'cuadisk-setup.exe'

try {
    New-Item -ItemType Directory -Path $tmp -Force | Out-Null
    Write-Host "Downloading $url ..."
    Invoke-WebRequest -Uri $url -OutFile $tmpSetup -UseBasicParsing
    Unblock-File -Path $tmpSetup -ErrorAction SilentlyContinue

    $running = Get-Process -Name 'cuadisk' -ErrorAction SilentlyContinue
    if ($running) {
        Write-Host "Closing running cuadisk instance..."
        $running | Stop-Process -Force -ErrorAction SilentlyContinue
        Start-Sleep -Milliseconds 400
    }

    Write-Host "Installing cuadisk to $installDir ..."
    $p = Start-Process -FilePath $tmpSetup -ArgumentList '/S' -Wait -PassThru
    $code = $p.ExitCode
    if ($code -ne 0) {
        Write-Host "Installer exited with code $code." -ForegroundColor Red
        return
    }

    # Add installed directory to User PATH if not already present
    if (Test-Path (Join-Path $installDir 'cuadisk.exe')) {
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
    }

    Write-Host "Installed cuadisk! Launch from Start Menu, or uninstall anytime in Windows Settings -> Installed Apps." -ForegroundColor Green
} catch {
    Write-Host "Install failed: $_" -ForegroundColor Red
} finally {
    Remove-Item -Recurse -Force $tmp -ErrorAction SilentlyContinue
}
