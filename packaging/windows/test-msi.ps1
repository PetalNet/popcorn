# Disposable Windows CI runners only. Exercise actual Windows Installer transactions.
$ErrorActionPreference = 'Stop'
$root = Join-Path $env:LOCALAPPDATA 'Programs\Popcorn'
$data = Join-Path $env:LOCALAPPDATA 'popcorn'
$key = 'HKCU:\Software\Popcorn'
if ($env:GITHUB_ACTIONS -ne 'true' -or (Test-Path $root) -or (Test-Path $key) -or (Test-Path $data)) {
    throw 'Requires a clean GitHub Actions runner'
}
function Install-TestPackage($Action, $Version, $Options) {
    $file = (Resolve-Path "packaging\dist\Popcorn-$Version-x64.msi").Path
    $log = Join-Path $env:RUNNER_TEMP "msi-$Action-$Version.log"
    $argsLine = '/{0} "{1}" /qn /norestart /l*v "{2}" {3}' -f $Action,$file,$log,$Options
    $proc = Start-Process msiexec.exe -ArgumentList $argsLine -Wait -PassThru
    if ($proc.ExitCode) {
        Get-Content $log | Select-String 'Return value 3|error [0-9]+' -Context 15,3
        throw "msiexec returned $($proc.ExitCode)"
    }
}
$env:BIN_DIR = New-Item -ItemType Directory -Path "$env:RUNNER_TEMP\test-bin"
foreach ($exe in 'popcorn-desktop','popcorn-node','popcorn') {
    Copy-Item "$env:SystemRoot\System32\ping.exe" "$env:BIN_DIR\$exe.exe"
}
foreach ($ver in '1.0.0','1.0.1') {
    & "$PSScriptRoot\build-msi.ps1" -Version $ver
}
New-Item -ItemType Directory -Path $data | Out-Null
Set-Content "$data\sentinel" 'keep'
Install-TestPackage i '1.0.0' 'ADDLOCAL=ALL'
$link = Join-Path ([Environment]::GetFolderPath('DesktopDirectory')) 'Popcorn.lnk'
$run = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Run'
function Test-Integration {
    if (!(Test-Path $link) -or (Get-ItemPropertyValue $key Desktop) -ne "$root\popcorn-desktop.exe" -or
        (Get-ItemPropertyValue $run PopcornNode) -ne ('"{0}\popcorn-node.exe"' -f $root) -or
        !([Environment]::GetEnvironmentVariable('Path','User') -split ';' | Where-Object { $_.TrimEnd('\') -eq $root })) {
        throw 'Missing shell integration'
    }
}
Test-Integration
$node = Start-Process "$root\popcorn-node.exe" -ArgumentList '-t 127.0.0.1' -PassThru
Install-TestPackage i '1.0.1' ''
if (!$node.HasExited) { throw 'Node still running' }
Test-Integration
Install-TestPackage x '1.0.1' ''
if ((Test-Path $link) -or (Test-Path "$root\popcorn.exe") -or
    (Get-ItemProperty $run -Name PopcornNode -ErrorAction SilentlyContinue) -or
    ([Environment]::GetEnvironmentVariable('Path','User') -like "*$root*") -or
    (Get-Content "$data\sentinel") -ne 'keep') { throw 'Uninstall left integration or removed user data' }
