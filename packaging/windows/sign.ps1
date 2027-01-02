# A pre-provisioned CurrentUser certificate is optional on release runners.
param([Parameter(Mandatory)][string[]]$Files)
$ErrorActionPreference = 'Stop'
if (!$env:POPCORN_SIGNING_THUMBPRINT) { return }
if ($env:POPCORN_SIGNING_THUMBPRINT -notmatch '^[a-fA-F0-9]{40}$') { throw 'Invalid signing thumbprint' }
$cert = Get-Item -LiteralPath "Cert:\CurrentUser\My\$env:POPCORN_SIGNING_THUMBPRINT"
foreach ($file in $Files) {
    $result = Set-AuthenticodeSignature -LiteralPath $file -Certificate $cert -HashAlgorithm SHA256
    if ($result.Status -ne 'Valid') { throw "Signing failed for $file ($($result.Status))" }
}
