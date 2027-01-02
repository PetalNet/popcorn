# WiX reserves the right side for localized headings and body copy.
param([string]$Work, [string]$IconPath)
$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName System.Drawing
$icon = [Drawing.Icon]::new($IconPath, 128, 128)
$logo = $icon.ToBitmap()
$ink = [Drawing.SolidBrush]::new([Drawing.ColorTranslator]::FromHtml('#25232c'))
$gold = [Drawing.SolidBrush]::new([Drawing.ColorTranslator]::FromHtml('#ffdb83'))
$coral = [Drawing.SolidBrush]::new([Drawing.ColorTranslator]::FromHtml('#de493e'))
try {
    foreach ($height in 58,312) {
        $bitmap = [Drawing.Bitmap]::new(493, $height, [Drawing.Imaging.PixelFormat]::Format24bppRgb)
        $g = [Drawing.Graphics]::FromImage($bitmap)
        try {
            $g.Clear([Drawing.Color]::White)
            $g.SmoothingMode = 'AntiAlias'
            $g.InterpolationMode = 'HighQualityBicubic'
            if ($height -eq 58) {
                $g.FillRectangle($gold, 0, 55, 493, 3)
                $g.DrawImage($logo, 439, 6, 42, 42)
            } else {
                $g.FillRectangle($ink, 0, 0, 154, 312)
                $g.FillEllipse($coral, -90, 232, 216, 216)
                $g.FillEllipse($gold, 70, 266, 84, 84)
                $g.FillEllipse($gold, 106, 44, 10, 10)
                $g.FillEllipse($coral, 34, 71, 7, 7)
                $g.DrawImage($logo, 21, 86, 112, 112)
            }
            $bitmap.Save((Join-Path $Work "$height.bmp"), [Drawing.Imaging.ImageFormat]::Bmp)
        } finally { $g.Dispose(); $bitmap.Dispose() }
    }
} finally {
    $logo.Dispose(); $icon.Dispose(); $ink.Dispose(); $gold.Dispose(); $coral.Dispose()
}
$license = Get-Content -Raw -LiteralPath (Join-Path $PSScriptRoot '../../LICENSE')
$text = $license.Replace('\','\\').Replace('{','\{').Replace('}','\}') -replace '\r?\n','\par '
Set-Content -LiteralPath (Join-Path $Work 'license.rtf') -Encoding ascii -Value ('{\rtf1\ansi\deff0{\fonttbl{\f0 Segoe UI;}}\f0\fs18 ' + $text + '}')
