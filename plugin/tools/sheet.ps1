# Puts several pictures side by side, scaled, for one look.
param([string]$Out, [double]$Scale, [string]$In)
Add-Type -AssemblyName System.Drawing
$im = $In.Split(',') | ForEach-Object { [Drawing.Image]::FromFile((Resolve-Path $_)) }
$w = 0; $h = 0; foreach ($i in $im) { $w += [int]($i.Width * $Scale) + 12; $h = [Math]::Max($h, [int]($i.Height * $Scale)) }
$b = New-Object Drawing.Bitmap $w, $h; $g = [Drawing.Graphics]::FromImage($b); $g.InterpolationMode = 'HighQualityBicubic'; $g.Clear([Drawing.Color]::Gray); $x = 0
foreach ($i in $im) { $g.DrawImage($i, $x, 0, [int]($i.Width * $Scale), [int]($i.Height * $Scale)); $x += [int]($i.Width * $Scale) + 12; $i.Dispose() }
$b.Save("$PWD\$Out"); "$w x $h"
