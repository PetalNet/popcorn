[CmdletBinding()]
param(
    [Parameter(Mandatory)]
    [ValidatePattern('^(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)$')]
    [string]$Version
)
Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'
$v = [version]$Version
if ($v.Major -gt 255 -or $v.Minor -gt 255 -or $v.Build -gt 65535) {
    throw 'MSI version exceeds 255.255.65535'
}
$pkg = Split-Path $PSScriptRoot -Parent
$target = Join-Path $pkg 'target'
$dist = Join-Path $pkg 'dist'
$triple = 'x86_64-pc-windows-msvc'
$bin = $env:BIN_DIR
if (!$bin) {
    $manifest = Join-Path (Split-Path $pkg -Parent) 'Cargo.toml'
    cargo build --locked --release --manifest-path $manifest --target-dir $target `
        --target $triple --bin popcorn-desktop --bin popcorn-node --bin popcorn
    if ($LASTEXITCODE) { throw 'Cargo build failed' }
    $bin = Join-Path $target "$triple\release"
}
$bin = (Resolve-Path -LiteralPath $bin).Path
$source = Join-Path $PSScriptRoot 'popcorn.wxs'
$work = Join-Path $pkg ("work." + [guid]::NewGuid())
$file = "Popcorn-$Version-x64.msi"
New-Item -ItemType Directory -Force -Path $dist, $work | Out-Null
try {
    $msi = Join-Path $work $file
    wix build $source -arch x64 -d "Version=$Version" -d "BinDir=$bin" `
        -intermediateFolder $work -out $msi
    if ($LASTEXITCODE) { throw 'WiX build failed' }
    Move-Item -LiteralPath $msi -Destination (Join-Path $dist $file) -Force
} finally {
    Remove-Item -LiteralPath $work -Recurse -Force
}
