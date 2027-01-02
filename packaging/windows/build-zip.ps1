[CmdletBinding()]
param(
    [Parameter(Mandatory)]
    [ValidatePattern('^(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)$')]
    [string]$Version,
    [string]$LlamaDir = $env:LLAMA_DIR
)
Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'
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
$work = Join-Path $pkg ("work." + [guid]::NewGuid())
$stage = Join-Path $work 'stage'
$file = "Popcorn-$Version-windows-x64.zip"
New-Item -ItemType Directory -Force -Path $dist, $stage | Out-Null
try {
    foreach ($exe in @('popcorn-desktop.exe', 'popcorn-node.exe', 'popcorn.exe')) {
        Copy-Item -LiteralPath (Join-Path $bin $exe) -Destination $stage -Force
    }
    if ($LlamaDir) {
        $llama = (Resolve-Path -LiteralPath $LlamaDir).Path
        $server = Join-Path $llama 'llama-server.exe'
        if (!(Test-Path -LiteralPath $server)) { throw "Missing llama-server.exe in $llama" }
        Get-ChildItem -LiteralPath $llama -File | Where-Object {
            $_.Name -eq 'llama-server.exe' -or $_.Extension -eq '.dll' -or $_.Name -eq 'LICENSE-llama.cpp'
        } | ForEach-Object {
            Copy-Item -LiteralPath $_.FullName -Destination $stage -Force
        }
    }
    $zip = Join-Path $work $file
    Compress-Archive -Path (Join-Path $stage '*') -DestinationPath $zip -CompressionLevel Optimal -Force
    Move-Item -LiteralPath $zip -Destination (Join-Path $dist $file) -Force
} finally {
    Remove-Item -LiteralPath $work -Recurse -Force
}
