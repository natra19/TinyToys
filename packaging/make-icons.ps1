# Draws the package icons in packaging/assets and the tray PNGs from the logo SVGs.
# Needs only Windows: Edge renders each SVG large, System.Drawing scales it down.
# Run again after the logo changes and commit the PNGs.
$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName System.Drawing

$logoDir = (Resolve-Path (Join-Path $PSScriptRoot '..\crates\tt-ui\ui\logo')).Path
$out = Join-Path $PSScriptRoot 'assets'
$edge = "${env:ProgramFiles(x86)}\Microsoft\Edge\Application\msedge.exe"
$temp = Join-Path ([IO.Path]::GetTempPath()) "tinytoys-icons-$PID"
New-Item -ItemType Directory -Force $out, $temp | Out-Null

function Read-Logo([string]$name) {
    $page = Join-Path $temp "$name.html"; $shot = Join-Path $temp "$name.png"
    $svg = ([Uri](Join-Path $logoDir "$name.svg")).AbsoluteUri
    [IO.File]::WriteAllText($page, "<body style='margin:0'><img src='$svg' style='display:block;width:1024px;height:1024px'>")
    $arguments = '--headless', '--disable-gpu', '--hide-scrollbars', '--force-device-scale-factor=1',
        '--default-background-color=00000000', '--window-size=1024,1024',
        "--user-data-dir=`"$temp\edge`"", "--screenshot=`"$shot`"", "`"$page`""
    Start-Process $edge $arguments -Wait -WindowStyle Hidden
    if (-not (Test-Path $shot)) { throw "Edge did not render $name.svg" }
    [System.Drawing.Image]::FromFile($shot)
}

# $share is the part of the canvas that the SVG covers; the logo leaves a small margin itself.
function Save-Icon($logo, [int]$size, [double]$share, [string]$file) {
    $bitmap = New-Object System.Drawing.Bitmap($size, $size, [System.Drawing.Imaging.PixelFormat]::Format32bppArgb)
    $g = [System.Drawing.Graphics]::FromImage($bitmap)
    $g.InterpolationMode = 'HighQualityBicubic'; $g.PixelOffsetMode = 'HighQuality'
    $side = [single]($size * $share); $edgeGap = [single](($size - $side) / 2)
    $g.DrawImage($logo, $edgeGap, $edgeGap, $side, $side)
    $g.Dispose()
    $bitmap.Save($file, [System.Drawing.Imaging.ImageFormat]::Png)
    $bitmap.Dispose()
}

$logos = @{}
foreach ($name in 'logo-light', 'logo-dark', 'tray-light', 'tray-dark', 'tray-awake-light', 'tray-awake-dark') {
    $logos[$name] = Read-Logo $name
    if ($name -like 'tray*') { Save-Icon $logos[$name] 32 1 (Join-Path $logoDir "$name.png") }
}
foreach ($scale in 100, 125, 150, 200, 400) {
    $px = { param($base) [int][Math]::Round($base * $scale / 100, [MidpointRounding]::AwayFromZero) }
    Save-Icon $logos['logo-light'] (& $px 44) 0.83 "$out\Square44x44Logo.scale-$scale.png"
    Save-Icon $logos['logo-light'] (& $px 150) 0.55 "$out\Square150x150Logo.scale-$scale.png"
    Save-Icon $logos['logo-light'] (& $px 50) 0.9 "$out\StoreLogo.scale-$scale.png"
}
foreach ($n in 16, 20, 24, 30, 32, 36, 40, 48, 60, 64, 72, 80, 96, 256) {
    # the tray drawing has no bevel, which stays clearer at small sizes
    $kind = if ($n -le 24) { 'tray' } else { 'logo' }
    $name = "$out\Square44x44Logo.targetsize-$n"
    Save-Icon $logos["$kind-light"] $n 1 "$name.png"
    Save-Icon $logos["$kind-dark"] $n 1 "${name}_altform-unplated.png"
    Save-Icon $logos["$kind-light"] $n 1 "${name}_altform-lightunplated.png"
}
$logos.Values | ForEach-Object { $_.Dispose() }
Remove-Item $temp -Recurse -Force -ErrorAction SilentlyContinue   # Edge may still hold its profile
Write-Output "$((Get-ChildItem $out -Filter *.png).Count) icons in $out"
