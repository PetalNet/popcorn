param(
    [string] $Asset,
    [string] $InstallDir = ''
)
$ErrorActionPreference = 'Stop'
Set-Location $env:TEMP

$destination = if ($InstallDir -and (Test-Path -LiteralPath $InstallDir)) {
    $InstallDir
} else {
    Join-Path $env:LOCALAPPDATA 'Programs\Popcorn'
}
$stage = Join-Path $PSScriptRoot 'stage'
$backup = Join-Path $PSScriptRoot 'backup'
$stopped = $false
$backedUp = @()

function Start-PopcornApps {
    $nodeExe = Join-Path $destination 'popcorn-node.exe'
    $desktopExe = Join-Path $destination 'popcorn-desktop.exe'
    if ((Test-Path -LiteralPath $nodeExe) -and !(Get-Process -Name popcorn-node -ErrorAction SilentlyContinue)) {
        Start-Process -FilePath $nodeExe -WorkingDirectory $destination -WindowStyle Hidden
        Start-Sleep -Milliseconds 600
    }
    if ((Test-Path -LiteralPath $desktopExe) -and !(Get-Process -Name popcorn-desktop -ErrorAction SilentlyContinue)) {
        Start-Process -FilePath $desktopExe -WorkingDirectory $destination
    }
}

function Stop-PopcornApps {
    $apps = Get-Process -Name popcorn-desktop,popcorn-node,llama-server -ErrorAction SilentlyContinue
    if ($apps) {
        $apps | Stop-Process -Force -ErrorAction SilentlyContinue
        $apps | Wait-Process -Timeout 15 -ErrorAction SilentlyContinue
        Start-Sleep -Milliseconds 700
    }
}

function Copy-WithRetry([string]$Src, [string]$Dst) {
    for ($i = 0; $i -lt 8; $i++) {
        try {
            Copy-Item -LiteralPath $Src -Destination $Dst -Force
            return
        } catch {
            if ($i -eq 7) { throw }
            Start-Sleep -Milliseconds 350
        }
    }
}

if ((Split-Path $Asset) -ne $PSScriptRoot -or (Split-Path $PSScriptRoot -Leaf) -notmatch '^\d+-\d+$') {
    throw 'Invalid update directory'
}

try {
    if ($Asset.EndsWith('.zip')) {
        Expand-Archive -LiteralPath $Asset -DestinationPath $stage -Force
        $desktop = Get-ChildItem -LiteralPath $stage -Recurse -File -Filter popcorn-desktop.exe | Select-Object -First 1
        if (!$desktop -or !(Test-Path -LiteralPath (Join-Path $desktop.DirectoryName 'popcorn-node.exe'))) {
            throw 'Incomplete Popcorn archive'
        }
    }

    $stopped = $true
    Stop-PopcornApps

    if ($Asset.EndsWith('.zip')) {
        New-Item -ItemType Directory -Force -Path $destination | Out-Null
        New-Item -ItemType Directory -Force -Path $backup | Out-Null
        $files = Get-ChildItem -LiteralPath $desktop.DirectoryName -File
        foreach ($f in $files) {
            $target = Join-Path $destination $f.Name
            if (Test-Path -LiteralPath $target) {
                $bak = Join-Path $backup $f.Name
                Copy-Item -LiteralPath $target -Destination $bak -Force
                $backedUp += [PSCustomObject]@{ Bak = $bak; Target = $target }
            }
            Copy-WithRetry $f.FullName $target
        }
    } elseif ($Asset.EndsWith('.msi')) {
        $installer = Start-Process -FilePath "$env:SystemRoot\System32\msiexec.exe" -ArgumentList "/i `"$Asset`" /passive /norestart" -Wait -PassThru
        if ($installer.ExitCode -notin 0,3010) { throw 'Installer failed' }
    } else {
        $installer = Start-Process -FilePath $Asset -Wait -PassThru
        if ($installer.ExitCode -ne 0) { throw 'Installer failed' }
    }

    Start-PopcornApps
} catch {
    if ($backedUp.Count -gt 0) {
        Stop-PopcornApps
        foreach ($item in $backedUp) {
            if (Test-Path -LiteralPath $item.Bak) {
                Copy-Item -LiteralPath $item.Bak -Destination $item.Target -Force -ErrorAction SilentlyContinue
            }
        }
    }
    if ($stopped) { Start-PopcornApps }
    throw
} finally {
    Set-Location $env:TEMP
    Remove-Item -LiteralPath $PSScriptRoot -Recurse -Force -ErrorAction SilentlyContinue
}
