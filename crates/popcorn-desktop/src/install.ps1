param([string] $Asset)
$ErrorActionPreference = 'Stop'
$destination = Join-Path $env:LOCALAPPDATA 'Programs\Popcorn'
$stage = Join-Path $PSScriptRoot 'stage'
$backup = "$destination.previous-$PID"
$stopped = $false
$replaced = $false
function Start-PopcornApps {
    foreach ($name in 'popcorn-node','popcorn-desktop') {
        if (!(Get-Process -Name $name -ErrorAction SilentlyContinue)) {
            Start-Process -FilePath (Join-Path $destination "$name.exe") -WorkingDirectory $destination
        }
    }
}
function Stop-PopcornApps {
    $apps = Get-Process -Name popcorn-desktop,popcorn-node -ErrorAction SilentlyContinue |
        Where-Object { $_.Path -and (Split-Path $_.Path) -eq $destination }
    if ($apps) {
        $apps | Stop-Process -Force
        $apps | Wait-Process -Timeout 30
    }
}
if ((Split-Path $Asset) -ne $PSScriptRoot -or (Split-Path $PSScriptRoot -Leaf) -notmatch '^\d+-\d+$') {
    throw 'Invalid update directory'
}
try {
    if ($Asset.EndsWith('.zip')) {
        Expand-Archive -LiteralPath $Asset -DestinationPath $stage
        $desktop = Get-ChildItem $stage -Recurse -File -Filter popcorn-desktop.exe | Select-Object -First 1
        if (!$desktop -or !(Test-Path (Join-Path $desktop.DirectoryName 'popcorn-node.exe'))) {
            throw 'Incomplete Popcorn archive'
        }
    }
    $stopped = $true
    Stop-PopcornApps
    if ($Asset.EndsWith('.zip')) {
        if (Test-Path $destination) {
            Move-Item -LiteralPath $destination -Destination $backup
            $replaced = $true
        }
        Copy-Item -LiteralPath $desktop.DirectoryName -Destination $destination -Recurse
    } elseif ($Asset.EndsWith('.msi')) {
        $installer = Start-Process -FilePath "$env:SystemRoot\System32\msiexec.exe" -ArgumentList "/i `"$Asset`" /passive /norestart" -Wait -PassThru
        if ($installer.ExitCode -notin 0,3010) { throw 'Installer failed' }
    } else {
        $installer = Start-Process -FilePath $Asset -Wait -PassThru
        if ($installer.ExitCode -ne 0) { throw 'Installer failed' }
    }
    Start-PopcornApps
    if ($replaced) { Remove-Item -LiteralPath $backup -Recurse -Force -ErrorAction SilentlyContinue }
} catch {
    if ($replaced) {
        Stop-PopcornApps
        if (Test-Path $destination) { Remove-Item -LiteralPath $destination -Recurse -Force }
        Move-Item -LiteralPath $backup -Destination $destination
    }
    if ($stopped) { Start-PopcornApps }
    throw
} finally {
    Remove-Item -LiteralPath $PSScriptRoot -Recurse -Force
}
