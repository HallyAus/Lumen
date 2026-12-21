Add-Type -AssemblyName System.Drawing
$root = [IO.Path]::GetFullPath((Join-Path $PSScriptRoot '..\assets'))
$bmp = [Drawing.Bitmap]::new(256,256)
$g = [Drawing.Graphics]::FromImage($bmp)
$g.SmoothingMode = 'AntiAlias'
function Draw-Layer([string]$start,[string]$end,[int[]]$xy) {
    $points = for($i=0;$i -lt $xy.Count;$i+=2){ [Drawing.Point]::new($xy[$i],$xy[$i+1]) }
    $fill = [Drawing.Drawing2D.LinearGradientBrush]::new([Drawing.Rectangle]::new(0,0,256,256),[Drawing.ColorTranslator]::FromHtml($start),[Drawing.ColorTranslator]::FromHtml($end),65.0)
    $p = [Drawing.Drawing2D.GraphicsPath]::new()
    $p.AddPolygon([Drawing.Point[]]$points)
    $pen = [Drawing.Pen]::new($fill,14)
    $pen.LineJoin = 'Round'
    $g.DrawPath($pen,$p)
    $g.FillPath($fill,$p)
    $p.Dispose();$pen.Dispose();$fill.Dispose()
}
Draw-Layer '#756BFF' '#2B37C1' @(24,44,94,44,120,68,212,68,212,208,24,208)
Draw-Layer '#73F5DC' '#00A9DF' @(45,91,222,91,199,201,45,201)
Draw-Layer '#5069FC' '#3942CC' @(22,208,54,120,234,120,202,208)
Draw-Layer '#FFFFFF' '#D8ECFF' @(112,148,126,148,117,174,151,174,147,183,100,183)
$g.Dispose()
$bmp.Save((Join-Path $root 'Lumen.png'),[Drawing.Imaging.ImageFormat]::Png)
$bmp.Dispose()
$data=[IO.File]::ReadAllBytes((Join-Path $root 'Lumen.png'))
$out=[IO.BinaryWriter]::new([IO.File]::Create((Join-Path $root 'Lumen.ico')))
$out.Write([byte[]]@(0,0,1,0,1,0,0,0,0,0,1,0,32,0))
$out.Write([int]$data.Length);$out.Write([int]22);$out.Write($data);$out.Dispose()
