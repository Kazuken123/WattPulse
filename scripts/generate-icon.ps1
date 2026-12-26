$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName System.Drawing

$root = Split-Path -Parent $PSScriptRoot
$buildDir = Join-Path $root "build"
New-Item -ItemType Directory -Force -Path $buildDir | Out-Null

$pngPath = Join-Path $buildDir "icon.png"
$icoPath = Join-Path $buildDir "icon.ico"

function Draw-AppIcon {
  param([int]$Size)
  $bmp = New-Object System.Drawing.Bitmap($Size, $Size, [System.Drawing.Imaging.PixelFormat]::Format32bppArgb)
  $g = [System.Drawing.Graphics]::FromImage($bmp)
  $g.SmoothingMode = [System.Drawing.Drawing2D.SmoothingMode]::AntiAlias
  $g.InterpolationMode = [System.Drawing.Drawing2D.InterpolationMode]::HighQualityBicubic
  $g.PixelOffsetMode = [System.Drawing.Drawing2D.PixelOffsetMode]::HighQuality
  $g.Clear([System.Drawing.Color]::Transparent)

  [float]$pad = $Size * 0.06
  [float]$w = $Size - ($pad * 2.0)
  [float]$r = $w * 0.24
  $path = New-Object System.Drawing.Drawing2D.GraphicsPath
  $path.AddArc($pad, $pad, $r * 2, $r * 2, 180, 90)
  $path.AddArc($pad + $w - $r * 2, $pad, $r * 2, $r * 2, 270, 90)
  $path.AddArc($pad + $w - $r * 2, $pad + $w - $r * 2, $r * 2, $r * 2, 0, 90)
  $path.AddArc($pad, $pad + $w - $r * 2, $r * 2, $r * 2, 90, 90)
  $path.CloseFigure()

  $p1 = New-Object System.Drawing.PointF($pad, $pad)
  $p2 = New-Object System.Drawing.PointF(($pad + $w), ($pad + $w))
  $c1 = [System.Drawing.Color]::FromArgb(255, 18, 24, 38)
  $c2 = [System.Drawing.Color]::FromArgb(255, 9, 11, 16)
  $grad = New-Object System.Drawing.Drawing2D.LinearGradientBrush($p1, $p2, $c1, $c2)
  $g.FillPath($grad, $path)

  $glowPath = New-Object System.Drawing.Drawing2D.GraphicsPath
  $glowPath.AddEllipse([float]($Size * 0.14), [float]($Size * 0.12), [float]($Size * 0.72), [float]($Size * 0.72))
  $pgb = New-Object System.Drawing.Drawing2D.PathGradientBrush($glowPath)
  $pgb.CenterColor = [System.Drawing.Color]::FromArgb(100, 10, 132, 255)
  $pgb.SurroundColors = @([System.Drawing.Color]::FromArgb(0, 10, 132, 255))
  $g.FillPath($pgb, $path)

  $penWidth = [float][Math]::Max(1.0, $Size * 0.02)
  $borderPen = New-Object System.Drawing.Pen([System.Drawing.Color]::FromArgb(70, 255, 255, 255), $penWidth)
  $g.DrawPath($borderPen, $path)

  $bolt = New-Object 'System.Drawing.PointF[]' 6
  $bolt[0] = New-Object System.Drawing.PointF([float]($Size * 0.56), [float]($Size * 0.17))
  $bolt[1] = New-Object System.Drawing.PointF([float]($Size * 0.27), [float]($Size * 0.54))
  $bolt[2] = New-Object System.Drawing.PointF([float]($Size * 0.49), [float]($Size * 0.54))
  $bolt[3] = New-Object System.Drawing.PointF([float]($Size * 0.44), [float]($Size * 0.83))
  $bolt[4] = New-Object System.Drawing.PointF([float]($Size * 0.73), [float]($Size * 0.46))
  $bolt[5] = New-Object System.Drawing.PointF([float]($Size * 0.51), [float]($Size * 0.46))

  $bp1 = New-Object System.Drawing.PointF([float]($Size * 0.27), [float]($Size * 0.17))
  $bp2 = New-Object System.Drawing.PointF([float]($Size * 0.73), [float]($Size * 0.83))
  $bc1 = [System.Drawing.Color]::FromArgb(255, 56, 189, 248)
  $bc2 = [System.Drawing.Color]::FromArgb(255, 48, 209, 88)
  $boltGrad = New-Object System.Drawing.Drawing2D.LinearGradientBrush($bp1, $bp2, $bc1, $bc2)
  $g.FillPolygon($boltGrad, $bolt)

  $borderPen.Dispose()
  $boltGrad.Dispose()
  $pgb.Dispose()
  $glowPath.Dispose()
  $grad.Dispose()
  $path.Dispose()
  $g.Dispose()
  return $bmp
}

$bmp256 = Draw-AppIcon -Size 256
$bmp256.Save($pngPath, [System.Drawing.Imaging.ImageFormat]::Png)

$sizes = @(16, 32, 48, 256)
$pngStreams = @()
foreach ($s in $sizes) {
  $b = Draw-AppIcon -Size $s
  $ms = New-Object System.IO.MemoryStream
  $b.Save($ms, [System.Drawing.Imaging.ImageFormat]::Png)
  $pngStreams += ,$ms.ToArray()
  $ms.Dispose()
  $b.Dispose()
}
$bmp256.Dispose()

$fs = [System.IO.File]::Create($icoPath)
$bw = New-Object System.IO.BinaryWriter($fs)
$bw.Write([uint16]0)
$bw.Write([uint16]1)
$bw.Write([uint16]$sizes.Count)

$offset = 6 + (16 * $sizes.Count)
for ($i = 0; $i -lt $sizes.Count; $i++) {
  $sz = $sizes[$i]
  $bytes = $pngStreams[$i]
  $dim = if ($sz -eq 256) { [byte]0 } else { [byte]$sz }
  $bw.Write($dim)
  $bw.Write($dim)
  $bw.Write([byte]0)
  $bw.Write([byte]0)
  $bw.Write([uint16]1)
  $bw.Write([uint16]32)
  $bw.Write([uint32]$bytes.Length)
  $bw.Write([uint32]$offset)
  $offset += $bytes.Length
}
for ($i = 0; $i -lt $sizes.Count; $i++) {
  $bw.Write($pngStreams[$i])
}
$bw.Flush()
$bw.Dispose()
$fs.Dispose()

Write-Host "[WattPulse] Generated icons: $pngPath and $icoPath"
