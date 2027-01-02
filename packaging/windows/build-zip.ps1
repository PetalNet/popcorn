[CmdletBinding()]
param(
    [Parameter(Mandatory)]
    [ValidatePattern('^(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)(?:-[0-9A-Za-z.-]+)?(?:\+[0-9A-Za-z.-]+)?\z')]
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
function Copy-Payload([string]$Path) {
    $item = Get-Item -LiteralPath $Path -Force
    if ($item -isnot [IO.FileInfo] -or !$item.Length -or ($item.Attributes -band [IO.FileAttributes]::ReparsePoint)) {
        throw "Invalid package file: $Path"
    }
    [IO.File]::Copy($item.FullName, (Join-Path $stage $item.Name))
}

Add-Type -AssemblyName System.IO.Compression.FileSystem
[void][IO.Directory]::CreateDirectory($dist)
New-Item -ItemType Directory -Path $work | Out-Null
try {
    [void][IO.Directory]::CreateDirectory($stage)
    foreach ($exe in 'popcorn-desktop.exe', 'popcorn-node.exe', 'popcorn.exe') {
        Copy-Payload (Join-Path $bin $exe)
    }
    Copy-Payload (Join-Path $PSScriptRoot 'uninstall.ps1')
    if ($LlamaDir) {
        $llama = (Resolve-Path -LiteralPath $LlamaDir).Path
        Copy-Payload (Join-Path $llama 'llama-server.exe')
        Get-ChildItem -LiteralPath $llama -File | Where-Object {
            $_.Extension -eq '.dll' -or $_.Name -eq 'LICENSE-llama.cpp'
        } | ForEach-Object {
            if ($_.Name -notmatch '^[a-z0-9_.+-]+\z') { throw "Unsafe runtime filename: $_" }
            Copy-Payload $_.FullName
        }
        # A portable ZIP can be extracted into a shared folder. Only uninstall
        # optional runtime files that still match this package.
        Get-ChildItem -LiteralPath $stage -File | Where-Object {
            $_.Name -eq 'llama-server.exe' -or $_.Extension -eq '.dll' -or $_.Name -eq 'LICENSE-llama.cpp'
        } | ForEach-Object {
            '{0} {1}' -f (Get-FileHash -LiteralPath $_.FullName).Hash, $_.Name
        } | Set-Content -LiteralPath (Join-Path $stage 'popcorn-runtime.sha256') -Encoding Ascii
    }
    $zip = Join-Path $work $file
    [IO.Compression.ZipFile]::CreateFromDirectory($stage, $zip)
    $out = Join-Path $dist $file
    if ([IO.Directory]::Exists($out)) { throw "Expected an output file: $out" }
    Move-Item -LiteralPath $zip -Destination $out -Force
} finally {
    Remove-Item -LiteralPath $work -Recurse -Force
}
