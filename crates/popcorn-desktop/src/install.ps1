param(
    [string] $Asset,
    [string] $InstallDir = ''
)
$ErrorActionPreference = 'Stop'
$ProgressPreference = 'SilentlyContinue'
$validated = $false
$stopped = $false
$changes = @()
$cleanup = @()
$keepBackup = $false

function Assert-PlainPath([IO.FileSystemInfo]$Item) {
    while ($Item) {
        $Item.Refresh()
        if (!$Item.Exists -or ($Item.Attributes -band [IO.FileAttributes]::ReparsePoint)) {
            throw "Missing or redirected path: $Item"
        }
        $Item = if ($Item -is [IO.FileInfo]) { $Item.Directory } else { $Item.Parent }
    }
}

function Write-UpdateError($Failure) {
    try {
        $dir = Join-Path ([Environment]::GetFolderPath('LocalApplicationData')) 'popcorn'
        Assert-PlainPath ([IO.DirectoryInfo]$dir)
        $log = Join-Path $dir 'update-error.log'
        # Replace the directory entry, never append through a link.
        $tmp = Join-Path $dir ([IO.Path]::GetRandomFileName())
        $stream = [IO.File]::Open($tmp, [IO.FileMode]::CreateNew, [IO.FileAccess]::Write)
        try {
            $message = $Failure.Exception.Message -replace '[\r\n]+', ' '
            $bytes = [Text.Encoding]::UTF8.GetBytes(("{0:o} {1}" -f [DateTime]::UtcNow, $message))
            $stream.Write($bytes, 0, $bytes.Length)
        } finally { $stream.Dispose() }
        try {
            [IO.File]::Delete($log)
            [IO.File]::Move($tmp, $log)
        } finally { [IO.File]::Delete($tmp) }
    } catch {
        # Logging must never interrupt rollback or write to a closed parent pipe.
    }
}

function Start-PopcornApps {
    foreach ($name in 'popcorn-node','popcorn-desktop') {
        $exe = Join-Path $destination ($name + '.exe')
        Assert-PlainPath ([IO.FileInfo]$exe)
        if (Get-Process -Name $name -ErrorAction SilentlyContinue | Where-Object { $_.Path -eq $exe }) { continue }
        if ($name -eq 'popcorn-node') {
            Start-Process -FilePath $exe -WorkingDirectory $destination -WindowStyle Hidden
            Start-Sleep -Milliseconds 600
        } else {
            Start-Process -FilePath $exe -WorkingDirectory $destination
        }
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
            if (![string]::Equals($image, (Join-Path $destination $name), [StringComparison]::OrdinalIgnoreCase)) { continue }
            try { $app.Kill() } catch { if (!$app.HasExited) { throw } }
            if (!$app.WaitForExit(15000)) { throw 'Close Popcorn before updating.' }
        } finally { $app.Dispose() }
    }
}

function Copy-WithRetry([string]$Src, [string]$Dst, [bool]$Replace = $true) {
    # Publish each complete file on the destination volume, even when TEMP is elsewhere.
    for ($i = 0; $i -lt 8; $i++) {
        $temp = Join-Path ([IO.Path]::GetDirectoryName($Dst)) ([IO.Path]::GetRandomFileName())
        $owned = $false
        try {
            Assert-PlainPath ([IO.FileInfo]$Src)
            $stream = [IO.File]::Open($temp, [IO.FileMode]::CreateNew, [IO.FileAccess]::Write)
            $owned = $true
            try {
                $inputFile = [IO.File]::OpenRead($Src)
                try { $inputFile.CopyTo($stream) } finally { $inputFile.Dispose() }
            } finally { $stream.Dispose() }
            if ($Replace -and [IO.File]::Exists($Dst)) {
                Assert-PlainPath ([IO.FileInfo]$Dst)
                [IO.File]::Replace($temp, $Dst, [System.Management.Automation.Language.NullString]::Value)
            } else {
                [IO.File]::Move($temp, $Dst)
            }
            $owned = $false
            return
        } catch {
            if ($i -eq 7) { throw }
            Start-Sleep -Milliseconds 350
        } finally {
            if ($owned) { [IO.File]::Delete($temp) }
        }
    }
}

function Update-Registration {
    $desktopExe = Join-Path $destination 'popcorn-desktop.exe'
    # WiX owns the uninstall entry and the repair lifecycle for MSI installs.
    $msi = (Get-ItemProperty -LiteralPath 'HKCU:\Software\Popcorn' -Name Desktop -ErrorAction SilentlyContinue).Desktop
    if ([string]::Equals($msi, $desktopExe, [StringComparison]::OrdinalIgnoreCase)) { return }
    $newVersion = [Diagnostics.FileVersionInfo]::GetVersionInfo($desktopExe).ProductVersion
    if (!$newVersion) {
        $output = & (Join-Path $destination 'popcorn.exe') --version 2>$null
        if ($LASTEXITCODE -ne 0 -or ($output -join ' ') -notmatch '\d+\.\d+\.\d+(?:-[0-9A-Za-z.-]+)?(?:\+[0-9A-Za-z.-]+)?') {
            throw 'Cannot read the installed Popcorn version.'
        }
        $newVersion = $Matches[0]
    }
    $key = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\Popcorn'
    $location = (Get-ItemProperty -LiteralPath $key -Name InstallLocation -ErrorAction SilentlyContinue).InstallLocation
    if ($location -and ![string]::Equals($location.TrimEnd('\'), $destination, [StringComparison]::OrdinalIgnoreCase)) { return }
    $shell = Join-Path ([Environment]::SystemDirectory) 'WindowsPowerShell\v1.0\powershell.exe'
    $uninstaller = Join-Path $destination 'uninstall.ps1'
    # Legacy ZIPs have no uninstaller. Never register a nonexistent command.
    if (![IO.File]::Exists($uninstaller)) {
        if ($location) { Set-ItemProperty -LiteralPath $key -Name DisplayVersion -Value $newVersion }
        return
    }
    Assert-PlainPath ([IO.FileInfo]$uninstaller)
    $values = @{
        DisplayName = 'Popcorn'
        DisplayVersion = $newVersion
        Publisher = 'PetalNet'
        InstallLocation = $destination
        DisplayIcon = '"{0}",0' -f $desktopExe
        UninstallString = '"{0}" -NoProfile -NonInteractive -ExecutionPolicy Bypass -File "{1}"' -f $shell, $uninstaller
    }
    if (!(Test-Path -LiteralPath $key)) { New-Item -Path $key -Force | Out-Null }
    foreach ($entry in $values.GetEnumerator()) {
        New-ItemProperty -LiteralPath $key -Name $entry.Key -Value $entry.Value -PropertyType String -Force | Out-Null
    }
    foreach ($name in 'NoModify', 'NoRepair') {
        New-ItemProperty -LiteralPath $key -Name $name -Value 1 -PropertyType DWord -Force | Out-Null
    }
    $size = [Math]::Ceiling(($files | Measure-Object Length -Sum).Sum / 1KB)
    New-ItemProperty -LiteralPath $key -Name EstimatedSize -Value ([int]$size) -PropertyType DWord -Force | Out-Null
    # In-place updates keep existing startup commands and shortcuts valid.
}

function Expand-Payload {
    Add-Type -AssemblyName System.IO.Compression.FileSystem
    $archive = [IO.Compression.ZipFile]::OpenRead($Asset)
    try {
        $remaining = 4GB
        $buffer = [byte[]]::new(128KB)
        foreach ($entry in $archive.Entries) {
            $name = $entry.FullName
            if ($name -notmatch '^(popcorn(-desktop|-node)?\.exe|uninstall\.ps1|popcorn-runtime\.sha256|llama-server\.exe|LICENSE-llama\.cpp|[a-z0-9_.+-]+\.dll)\z' -or
                $name -match '^(con|prn|aux|nul|com[0-9]|lpt[0-9])\.' -or !$entry.Length -or $entry.Length -gt $remaining) {
                throw 'Unexpected file in Popcorn archive.'
            }
            # No subdirectories, alternate data streams, or duplicate entries.
            # Enforce the limit on actual output as well as the ZIP directory.
            $source = $entry.Open()
            try {
                $output = [IO.File]::Open((Join-Path $stage $name), [IO.FileMode]::CreateNew, [IO.FileAccess]::Write)
                try {
                    while (($count = $source.Read($buffer, 0, $buffer.Length)) -gt 0) {
                        $remaining -= $count
                        if ($remaining -lt 0 -or $output.Length + $count -gt $entry.Length) { throw 'Oversized ZIP entry.' }
                        $output.Write($buffer, 0, $count)
                    }
                    if ($output.Length -ne $entry.Length) { throw 'Incomplete ZIP entry.' }
                } finally { $output.Dispose() }
            } finally { $source.Dispose() }
        }
    } finally { $archive.Dispose() }
    foreach ($name in 'popcorn-desktop.exe','popcorn-node.exe','popcorn.exe') {
        Assert-PlainPath ([IO.FileInfo](Join-Path $stage $name))
    }
}

$lock = [Threading.Mutex]::new($false, 'Local\PopcornMaintenance')
try {
    try { $held = $lock.WaitOne(0) } catch [Threading.AbandonedMutexException] { $held = $true }
    if (!$held) { throw 'Another Popcorn maintenance operation is running.' }
    $root = [IO.DirectoryInfo]$PSScriptRoot
    $expected = [IO.Path]::GetFullPath((Join-Path ([IO.Path]::GetTempPath()) 'popcorn-update'))
    if ($root.Parent.FullName -ne $expected -or $root.Name -notmatch '^[0-9]+-[0-9]+\z' -or
        [IO.Path]::GetFullPath([IO.Path]::GetDirectoryName($Asset)) -ne $root.FullName -or
        [IO.Path]::GetFileName($Asset) -notmatch '^update\.(zip|msi|exe)\z') {
        throw "Invalid update directory: $($root.FullName) (expected $expected, asset $Asset)"
    }
    Assert-PlainPath ([IO.FileInfo]$Asset)
    Assert-PlainPath ([IO.FileInfo]$PSCommandPath)
    $validated = $true
    if (!$InstallDir) { throw 'Missing installation directory' }
    $destination = (Get-Item -LiteralPath $InstallDir -Force).FullName.TrimEnd('\')
    if ($destination -notmatch '^[A-Za-z]:\\.') { throw 'Invalid installation directory' }
    foreach ($name in 'popcorn-desktop.exe','popcorn-node.exe') {
        Assert-PlainPath ([IO.FileInfo](Join-Path $destination $name))
    }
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
                ($destination + '\'), [StringComparison]::OrdinalIgnoreCase)) {
            throw 'Refusing to update from a protected directory.'
        }
    }

    Set-Location -LiteralPath $env:TEMP
    $zip = [IO.Path]::GetExtension($Asset) -eq '.zip'
    $registered = (Get-ItemProperty -LiteralPath 'HKCU:\Software\Popcorn' -Name Desktop -ErrorAction SilentlyContinue).Desktop
    if ($registered -eq (Join-Path $destination 'popcorn-desktop.exe') -and [IO.Path]::GetExtension($Asset) -ne '.msi') {
        throw 'This installation requires the Popcorn MSI update.'
    }
    if ($zip) {
        $stage = Join-Path $PSScriptRoot 'stage'
        $backup = Join-Path $PSScriptRoot 'backup'
        foreach ($dir in $stage,$backup) {
            $created = New-Item -ItemType Directory -Path $dir
            Assert-PlainPath $created
            $cleanup += @($created)
        }
        Expand-Payload
        $files = Get-ChildItem -LiteralPath $stage -File -Force
        foreach ($file in $files) {
            $target = Join-Path $destination $file.Name
            if (Test-Path -LiteralPath $target) { Assert-PlainPath ([IO.FileInfo]$target) }
        }
    }

    $stopped = $true
    Stop-PopcornApps
    if ($zip) {
        foreach ($f in $files) {
            $target = Join-Path $destination $f.Name
            $bak = $null
            if ([IO.File]::Exists($target)) {
                $bak = Join-Path $backup $f.Name
                Copy-WithRetry $target $bak $false
            }
            # A failed Replace can already have displaced its destination.
            # A failed Move does not grant ownership of a colliding file.
            $change = [PSCustomObject]@{ Bak = $bak; Target = $target }
            if ($bak) { $changes += $change }
            Copy-WithRetry $f.FullName $target ([bool]$bak)
            if (!$bak) { $changes += $change }
        }
    } elseif ([IO.Path]::GetExtension($Asset) -eq '.msi') {
        $installer = Start-Process -FilePath "$env:SystemRoot\System32\msiexec.exe" -ArgumentList "/i `"$Asset`" /passive /norestart" -Wait -PassThru
        if ($installer.ExitCode -notin 0,3010) { throw "Installer failed with exit code $($installer.ExitCode)" }
    } else {
        $installer = Start-Process -FilePath $Asset -Wait -PassThru
        if ($installer.ExitCode -ne 0) { throw "Installer failed with exit code $($installer.ExitCode)" }
    }

    Start-PopcornApps
    # Publish registration only after a successful restart. Never recursively
    # remove neighboring Popcorn.previous-* folders of unknown ownership.
    if ($zip) {
        try { Update-Registration } catch { Write-UpdateError $_ }
    }
} catch {
    Write-UpdateError $_
    if ($changes.Count) {
        try { Stop-PopcornApps } catch { $keepBackup = $true; Write-UpdateError $_ }
        foreach ($item in $changes) {
            try {
                if ($item.Bak) {
                    Copy-WithRetry $item.Bak $item.Target
                } else {
                    [IO.File]::Delete($item.Target)
                }
            } catch {
                $keepBackup = $true
                Write-UpdateError $_
            }
        }
    }
    if ($stopped -and !$keepBackup) {
        try { Start-PopcornApps } catch { Write-UpdateError $_ }
    }
    if (!$stopped) {
        try { [Console]::Error.WriteLine(($_.Exception.Message -replace '[\r\n]+', ' ')) } catch {}
    }
    exit 1
} finally {
    try {
        if ($validated -and !$keepBackup) {
            foreach ($dir in $cleanup) {
                Assert-PlainPath $dir
                foreach ($file in $dir.GetFiles()) { $file.Delete() }
                $dir.Delete()
            }
            [IO.File]::Delete($Asset)
            [IO.File]::Delete($PSCommandPath)
            $root.Delete()
        }
    } catch { Write-UpdateError $_ }
    if ($held) { $lock.ReleaseMutex() }
    $lock.Dispose()
}
