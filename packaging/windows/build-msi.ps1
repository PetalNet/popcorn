[CmdletBinding()]
param(
    [Parameter(Mandatory)]
    [ValidatePattern('^(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)$')]
    [string]$Version,
    [string]$LlamaDir = $env:LLAMA_DIR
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
$icon = (Resolve-Path -LiteralPath (Join-Path $PSScriptRoot 'popcorn.ico')).Path
$source = Join-Path $PSScriptRoot 'popcorn.wxs'
$work = Join-Path $pkg ("work." + [guid]::NewGuid())
$file = "Popcorn-$Version-x64.msi"
New-Item -ItemType Directory -Force -Path $dist, $work | Out-Null
try {
    & (Join-Path $PSScriptRoot 'wizard.ps1') -Work $work -IconPath $icon
    $wixArgs = @($source, '-ext', 'WixToolset.UI.wixext', '-ext', 'WixToolset.Util.wixext',
                 '-d', "Art=$work", '-arch', 'x64', '-d', "Version=$Version", '-d', "BinDir=$bin", '-d', "IconPath=$icon")
    if ($LlamaDir) {
        $llama = (Resolve-Path -LiteralPath $LlamaDir).Path
        $server = Join-Path $llama 'llama-server.exe'
        if (!(Test-Path -LiteralPath $server)) { throw "Missing llama-server.exe in $llama" }
        $files = Get-ChildItem -LiteralPath $llama -File | Where-Object {
            $_.Name -eq 'llama-server.exe' -or $_.Extension -eq '.dll' -or $_.Name -eq 'LICENSE-llama.cpp'
        } | Sort-Object Name
        $frag = Join-Path $work 'llama.wxs'
        $lines = @(
            '<?xml version="1.0" encoding="utf-8"?>',
            '<Wix xmlns="http://wixtoolset.org/schemas/v4/wxs">',
            '  <Fragment>',
            '    <ComponentGroup Id="LlamaRuntime" Directory="INSTALLFOLDER">'
        )
        $idx = 0
        $sha = [System.Security.Cryptography.SHA256]::Create()
        try {
            foreach ($f in $files) {
                $idx++
                $hash = $sha.ComputeHash([System.Text.Encoding]::UTF8.GetBytes("popcorn-llama:" + $f.Name.ToLowerInvariant()))
                $guidBytes = New-Object byte[] 16
                [Array]::Copy($hash, $guidBytes, 16)
                $guidBytes[7] = ($guidBytes[7] -band 0x0F) -bor 0x50
                $guidBytes[8] = ($guidBytes[8] -band 0x3F) -bor 0x80
                $compGuid = ([guid]::new($guidBytes)).ToString().ToUpperInvariant()
                $escaped = [System.Security.SecurityElement]::Escape($f.FullName)
                $lines += "      <Component Id=`"LlamaFile$idx`" Guid=`"$compGuid`">"
                $lines += "        <File Id=`"LlamaBin$idx`" Source=`"$escaped`" />"
                $lines += "        <RegistryValue Root=`"HKCU`" Key=`"Software\Popcorn\Llama`" Name=`"f$idx`" Type=`"integer`" Value=`"1`" KeyPath=`"yes`" />"
                $lines += "      </Component>"
            }
        } finally {
            $sha.Dispose()
        }
        $lines += '    </ComponentGroup>'
        $lines += '  </Fragment>'
        $lines += '</Wix>'
        Set-Content -LiteralPath $frag -Value ($lines -join "`r`n") -Encoding utf8
        $wixArgs += @($frag, '-d', 'IncludeLlama=1')
    }
    $msi = Join-Path $work $file
    & wix build @wixArgs -intermediateFolder $work -out $msi
    if ($LASTEXITCODE) { throw 'WiX build failed' }
    Move-Item -LiteralPath $msi -Destination (Join-Path $dist $file) -Force
} finally {
    Remove-Item -LiteralPath $work -Recurse -Force
}
