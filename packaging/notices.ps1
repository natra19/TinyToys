# Writes the third-party notices for tinytoys.exe (x86_64-pc-windows-msvc) to -OutFile.
# Covers: the crates linked into the program (normal dependencies, no proc macros), the Rust
# standard library, the Fluent icons, the Patrick Hand font, the GeoNames data and PresentMon. Texts come from the crate sources in the
# cargo registry, or from packaging/licenses/<repository name> when a crate ships none.
param([Parameter(Mandatory)][string]$OutFile)
$ErrorActionPreference = 'Stop'
$root = Split-Path $PSScriptRoot -Parent
$target = 'x86_64-pc-windows-msvc'

function Invoke-Cargo([string[]]$arguments) {
    $previous = [Console]::OutputEncoding
    [Console]::OutputEncoding = New-Object System.Text.UTF8Encoding($false)
    $ErrorActionPreference = 'Continue'   # cargo reports progress on stderr
    try { $output = & cargo @arguments }
    finally { [Console]::OutputEncoding = $previous }
    if ($LASTEXITCODE -ne 0) { throw "cargo $($arguments -join ' ') failed with exit code $LASTEXITCODE" }
    $output
}

Push-Location $root
try {
    $linked = Invoke-Cargo @('tree', '-p', 'tinytoys', '--locked', '--target', $target,
        '-e', 'normal,no-proc-macro', '--prefix', 'none', '-f', '{p}') |
        ForEach-Object { $p = $_ -split ' '; "$($p[0]) $($p[1].TrimStart('v'))" } | Sort-Object -Unique
    # `cargo metadata` as a whole has keys that differ only in case, which PowerShell 5.1 rejects
    $json = (Invoke-Cargo @('metadata', '--locked', '--format-version', '1', '--filter-platform', $target)) -join "`n"
    $sysroot = (& rustc --print sysroot)
    if ($LASTEXITCODE -ne 0) { throw 'rustc --print sysroot failed' }
}
finally { Pop-Location }

if ($PSVersionTable.PSVersion.Major -ge 6) { $packages = (ConvertFrom-Json $json -AsHashtable).packages }
else {
    Add-Type -AssemblyName System.Web.Extensions
    $serializer = New-Object System.Web.Script.Serialization.JavaScriptSerializer
    $serializer.MaxJsonLength = [int]::MaxValue
    $packages = $serializer.DeserializeObject($json)['packages']
}
$byId = @{}
foreach ($p in $packages) { $byId["$($p['name']) $($p['version'])"] = $p }

$texts = [ordered]@{}   # licence text -> components it applies to
function Add-Text([string]$component, [string]$path) {
    $text = ([IO.File]::ReadAllText($path) -replace "`r`n", "`n").Trim()
    if (-not $texts.Contains($text)) { $texts[$text] = New-Object System.Collections.Generic.List[string] }
    $texts[$text].Add("$component ($(Split-Path $path -Leaf))")
}

$pattern = '^(licen[cs]e|copying|copyright|notice|unlicense)'
$list = New-Object System.Collections.Generic.List[string]
$missing = New-Object System.Collections.Generic.List[string]
foreach ($id in $linked) {
    $p = $byId[$id]
    if ($null -eq $p) { throw "cargo metadata has no package '$id'" }
    if ($null -eq $p['source']) { continue }   # our own crates, covered by LICENSE
    $dir = Split-Path $p['manifest_path'] -Parent
    $licence = $p['license']
    $list.Add("$id - $licence - $($p['repository'])")
    $files = @(Get-ChildItem $dir -File | Where-Object { $_.Name -match $pattern })
    if ($p['license_file']) { $files += Get-Item (Join-Path $dir $p['license_file']) }
    $folder = Join-Path $dir 'LICENSES'
    if (Test-Path $folder) {
        $found = @(Get-ChildItem $folder -File)
        # Slint is used under the GPL, not under its royalty-free or paid licence
        if ($licence -match 'LicenseRef-Slint-Royalty-free') { $found = @($found | Where-Object { $_.Name -match '^GPL-3.0' }) }
        $files += $found
    }
    if (-not $files -and $p['repository']) {
        $kept = Join-Path $PSScriptRoot "licenses\$(($p['repository'].TrimEnd('/') -split '/')[-1])"
        if (Test-Path $kept) { $files = @(Get-ChildItem $kept -File) }
    }
    if (-not $files) { $missing.Add("$id ($licence)"); continue }
    foreach ($f in ($files | Sort-Object FullName -Unique)) { Add-Text $id $f.FullName }
}

$others = @(
    @('Rust standard library', (Join-Path $sysroot 'share\doc\rust\licenses\MIT.txt')),
    @('Rust standard library', (Join-Path $sysroot 'share\doc\rust\licenses\Apache-2.0.txt')),
    @('Fluent UI System Icons', (Join-Path $root 'crates\tt-ui\ui\icons\LICENSE')),
    @('Patrick Hand font', (Join-Path $root 'crates\modules\screen-capture\fonts\PatrickHand-OFL.txt')),
    @('PresentMon 2.6.1', (Join-Path $root 'third_party\presentmon\LICENSE.txt')),
    @('PresentMon 2.6.1 third-party', (Join-Path $root 'third_party\presentmon\THIRD_PARTY.txt')),
    @('PresentMon 2.6.1 (cereal)', (Join-Path $root 'third_party\presentmon\CEREAL.txt')))
foreach ($o in $others) {
    if (Test-Path $o[1]) { Add-Text $o[0] $o[1] } else { $missing.Add("$($o[0]): $($o[1])") }
}

$out = New-Object System.Text.StringBuilder
$null = $out.AppendLine("Third-party notices for TinyToys`n`nTinyToys uses Slint (https://slint.dev) under the GNU General Public License, version 3.`n")
if ($missing.Count) { $null = $out.AppendLine("NO LICENCE TEXT FOUND FOR:`n$($missing -join "`n")`n") }
$null = $out.AppendLine("Converter city and country names: GeoNames (https://www.geonames.org), cities15000 and`ncountryInfo, filtered, under CC BY 4.0 (https://creativecommons.org/licenses/by/4.0/).`n")
$null = $out.AppendLine("Rust crates (name, version, licence, source):`n`n$($list -join "`n")")
foreach ($entry in $texts.GetEnumerator()) {
    $null = $out.AppendLine("`n$('=' * 78)`nApplies to: $($entry.Value -join ', ')`n$('=' * 78)`n`n$($entry.Key)")
}
[IO.File]::WriteAllText($OutFile, $out.ToString(), (New-Object System.Text.UTF8Encoding($true)))
Write-Output "notices: $($list.Count) crates, $($texts.Count) distinct texts, $($missing.Count) missing"
foreach ($m in $missing) { Write-Warning "no licence text: $m" }
