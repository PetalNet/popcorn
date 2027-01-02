[CmdletBinding()]
param(
    [switch]$PurgeData,
    [string]$InstallDir = $PSScriptRoot
)
$ErrorActionPreference = 'Stop'

function Assert-PlainPath([IO.FileSystemInfo]$Item) {
    while ($Item) {
        $Item.Refresh()
        if (!$Item.Exists -or ($Item.Attributes -band [IO.FileAttributes]::ReparsePoint)) {
            throw "Missing or redirected path: $Item"
        }
        $Item = if ($Item -is [IO.FileInfo]) { $Item.Directory } else { $Item.Parent }
    }
}

function Stop-PopcornApps {
    foreach ($app in Get-Process -Name 'popcorn-desktop','popcorn-node','llama-server','popcorn' -ErrorAction SilentlyContinue) {
        try {
            # Pin the process before checking its image to avoid acting on a reused PID.
            try {
                $null = $app.Handle
                $image = $app.MainModule.FileName
                $name = $app.ProcessName + '.exe'
            } catch { continue } # Inaccessible session or already exited.
            if (![string]::Equals($image, (Join-Path $InstallDir $name), [StringComparison]::OrdinalIgnoreCase)) { continue }
            try { $app.Kill() } catch { if (!$app.HasExited) { throw } }
            if (!$app.WaitForExit(15000)) { throw 'Close Popcorn before uninstalling.' }
        } finally { $app.Dispose() }
    }
}

function Remove-DataTree([IO.DirectoryInfo]$Folder) {
    Assert-PlainPath $Folder
    foreach ($child in $Folder.GetFileSystemInfos()) {
        Assert-PlainPath $child
        if ($child -is [IO.DirectoryInfo]) { Remove-DataTree $child }
        else { $child.Delete() }
    }
    $Folder.Delete()
}

$lock = [Threading.Mutex]::new($false, 'Local\PopcornMaintenance')
try {
    try { $held = $lock.WaitOne(0) } catch [Threading.AbandonedMutexException] { $held = $true }
    if (!$held) { throw 'Another Popcorn maintenance operation is running.' }

    # Never fall back to a different installation if this copy is incomplete.
    $folder = Get-Item -LiteralPath $InstallDir -Force
    if ($folder -isnot [IO.DirectoryInfo] -or !$folder.Parent) { throw 'Invalid installation directory.' }
    Assert-PlainPath $folder
    $InstallDir = $folder.FullName.TrimEnd('\')
    $data = Join-Path ([Environment]::GetFolderPath('LocalApplicationData')) 'popcorn'
    $desktop = [Environment]::GetFolderPath('DesktopDirectory')
    $protected = @(
        $env:USERPROFILE, $env:LOCALAPPDATA, $env:APPDATA, $env:TEMP, $env:SystemRoot,
        $env:ProgramFiles, $env:ProgramData, $desktop, $data,
        (Join-Path $env:USERPROFILE 'Downloads'), (Join-Path $env:LOCALAPPDATA 'Programs'),
        [Environment]::GetFolderPath('MyDocuments')
    )
    foreach ($path in $protected) {
        if ($path -and ([IO.Path]::GetFullPath($path).TrimEnd('\') + '\').StartsWith(
                ($InstallDir + '\'), [StringComparison]::OrdinalIgnoreCase)) {
            throw 'Refusing to uninstall from a protected directory.'
        }
    }

    $payload = @()
    foreach ($name in 'popcorn-desktop.exe','popcorn-node.exe','popcorn.exe','uninstall.ps1') {
        $item = Get-Item -LiteralPath (Join-Path $InstallDir $name) -Force
        if ($item -isnot [IO.FileInfo]) { throw 'Unrecognized Popcorn installation.' }
        Assert-PlainPath $item
        $payload += $item
    }
    $msi = (Get-ItemProperty -LiteralPath 'HKCU:\Software\Popcorn' -Name Desktop -ErrorAction SilentlyContinue).Desktop
    if ([string]::Equals($msi, $payload[0].FullName, [StringComparison]::OrdinalIgnoreCase)) {
        throw 'Use Windows Installer to uninstall this MSI-managed installation.'
    }
    $manifest = Join-Path $InstallDir 'popcorn-runtime.sha256'
    if ([IO.File]::Exists($manifest)) {
        Assert-PlainPath ([IO.FileInfo]$manifest)
        foreach ($line in [IO.File]::ReadLines($manifest)) {
            if ($line -notmatch '^([a-f0-9]{64}) (llama-server\.exe|LICENSE-llama\.cpp|[a-z0-9_.+-]+\.dll)\z') {
                throw 'Invalid Popcorn runtime inventory.'
            }
            $path = Join-Path $InstallDir $Matches[2]
            if ([IO.File]::Exists($path)) {
                Assert-PlainPath ([IO.FileInfo]$path)
                if ((Get-FileHash -LiteralPath $path).Hash -eq $Matches[1]) { $payload += [IO.FileInfo]$path }
            }
        }
        $payload += [IO.FileInfo]$manifest
    }
    if ($PurgeData -and [IO.Directory]::Exists($data)) { Assert-PlainPath ([IO.DirectoryInfo]$data) }

    Set-Location -LiteralPath $env:TEMP
    Stop-PopcornApps
    # Catch locked or read-only payloads before deleting the first required
    # executable, removing startup registration, or purging user data.
    foreach ($item in $payload) {
        Assert-PlainPath $item
        if ($item.IsReadOnly) { throw "Read-only package file: $item" }
        $probe = [IO.File]::Open($item.FullName, [IO.FileMode]::Open, [IO.FileAccess]::Read, [IO.FileShare]::None)
        $probe.Dispose()
    }
    $run = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Run'
    $command = (Get-ItemProperty -LiteralPath $run -Name PopcornNode -ErrorAction SilentlyContinue).PopcornNode
    $node = Join-Path $InstallDir 'popcorn-node.exe'
    if ($command -and $command -match ('^\s*"?' + [regex]::Escape($node) + '"?(?:\s|$)')) {
        Remove-ItemProperty -LiteralPath $run -Name PopcornNode
    }

    $shell = New-Object -ComObject WScript.Shell
    foreach ($special in 'Programs','DesktopDirectory','Startup') {
        $parent = [Environment]::GetFolderPath($special)
        if (!$parent) { continue }
        $link = Join-Path $parent 'Popcorn.lnk'
        if ([IO.File]::Exists($link)) {
            Assert-PlainPath ([IO.FileInfo]$link)
            $shortcut = $shell.CreateShortcut($link)
            if ([string]::Equals($shortcut.TargetPath, $payload[0].FullName, [StringComparison]::OrdinalIgnoreCase) -or
                [string]::Equals($shortcut.TargetPath, $payload[1].FullName, [StringComparison]::OrdinalIgnoreCase)) {
                [IO.File]::Delete($link)
            }
        }
    }

    if ($PurgeData -and [IO.Directory]::Exists($data)) { Remove-DataTree ([IO.DirectoryInfo]$data) }

    # PowerShell reads the script before executing it. Delete only identified
    # files, synchronously, without a second shell or a recursive folder delete.
    foreach ($item in $payload) {
        Assert-PlainPath $item
        $item.Delete()
    }
    $key = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\Popcorn'
    $location = (Get-ItemProperty -LiteralPath $key -Name InstallLocation -ErrorAction SilentlyContinue).InstallLocation
    if ($location -and [string]::Equals($location.TrimEnd('\'), $InstallDir, [StringComparison]::OrdinalIgnoreCase)) {
        Remove-Item -LiteralPath $key -Recurse -Force
    }
    if (!$folder.GetFileSystemInfos().Length) { $folder.Delete() }
} finally {
    if ($held) { $lock.ReleaseMutex() }
    $lock.Dispose()
}
