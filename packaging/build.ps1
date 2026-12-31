<#
.SYNOPSIS
Builds the TinyToys MSIX package for the Microsoft Store (x64).
.DESCRIPTION
Without the three identity parameters the package carries local test
values and cannot be uploaded. -Portable also writes a zip of the same
binary that runs without installing. -Installer also writes a setup
program of it; it needs Inno Setup 6.7 or later.
#>
param(
    [string]$IdentityName,
    [string]$Publisher,
    [string]$PublisherDisplayName,
    [string]$Version,
    [switch]$Portable,
    [switch]$Installer,
    # sign with a throwaway self-signed certificate, for local installs only
    [switch]$TestSign
)
$ErrorActionPreference = 'Stop'
$root = Split-Path $PSScriptRoot -Parent
$target = 'x86_64-pc-windows-msvc'

function Invoke-Tool([string]$tool, [string[]]$arguments) {
    $ErrorActionPreference = 'Continue'   # tools report progress on stderr
    & $tool @arguments
    if ($LASTEXITCODE -ne 0) { throw "$(Split-Path $tool -Leaf) failed with exit code $LASTEXITCODE" }
}

function Find-SdkTool([string]$name) {
    $key = 'HKLM:\SOFTWARE\Microsoft\Windows Kits\Installed Roots'
    $kit = (Get-ItemProperty $key -ErrorAction SilentlyContinue).KitsRoot10
    if (-not $kit) { $kit = "${env:ProgramFiles(x86)}\Windows Kits\10\" }
    $found = Get-ChildItem (Join-Path $kit 'bin') -Directory |
        Where-Object { $_.Name -match '^10\.[\d.]+$' -and (Test-Path (Join-Path $_.FullName "x64\$name")) } |
        Sort-Object { [version]$_.Name } | Select-Object -Last 1
    if (-not $found) { throw "$name not found. Install the Windows 10/11 SDK." }
    Join-Path $found.FullName "x64\$name"
}

$identity = @($IdentityName, $Publisher, $PublisherDisplayName) | Where-Object { $_ }
$local = @($identity).Count -eq 0
if ($local) {
    $IdentityName = 'TinyToys.LocalTest'
    $Publisher = 'CN=TinyToys Local Test'
    $PublisherDisplayName = 'TinyToys Local Test'
}
elseif (@($identity).Count -ne 3) {
    throw 'Give all of -IdentityName, -Publisher and -PublisherDisplayName, or none of them.'
}

$makeappx = Find-SdkTool 'makeappx.exe'
$makepri = Find-SdkTool 'makepri.exe'
if ($TestSign) { $signtool = Find-SdkTool 'signtool.exe' }
if ($Installer) {
    $iscc = "${env:ProgramFiles(x86)}", $env:ProgramFiles, "$env:LOCALAPPDATA\Programs" |
        ForEach-Object { Join-Path $_ 'Inno Setup 6\ISCC.exe' } | Where-Object { Test-Path $_ } |
        Select-Object -First 1
    if (-not $iscc) { throw 'Inno Setup 6 not found. Install it from https://jrsoftware.org/isdl.php' }
}

Push-Location $root
try {
    $ErrorActionPreference = 'Continue'
    $metadata = (& cargo metadata --locked --no-deps --format-version 1) -join "`n"
    $code = $LASTEXITCODE
    $ErrorActionPreference = 'Stop'
    if ($code -ne 0) { throw "cargo metadata failed with exit code $code" }
    $metadata = ConvertFrom-Json $metadata
    $cargoVersion = ($metadata.packages | Where-Object { $_.name -eq 'tinytoys' }).version

    if (-not $Version) {
        if ($cargoVersion -notmatch '^(\d+)\.(\d+)\.(\d+)') { throw "Cannot read version '$cargoVersion'" }
        $Version = "$([int]$Matches[1] + 1).$($Matches[2]).$($Matches[3]).0"
    }
    $parts = $Version -split '\.'
    if ($Version -notmatch '^\d{1,5}(\.\d{1,5}){3}$' -or ($parts | Where-Object { [int]$_ -gt 65535 }) -or
        [int]$parts[0] -eq 0 -or [int]$parts[3] -ne 0) {
        throw "Version '$Version' must be a.b.c.0 with a from 1 to 65535 and b, c from 0 to 65535."
    }

    # static CRT: a package cannot count on VCRUNTIME140.dll being installed
    $rustflags = $env:RUSTFLAGS
    $env:RUSTFLAGS = "$rustflags -C target-feature=+crt-static".Trim()
    try { Invoke-Tool 'cargo' @('build', '--release', '-p', 'tinytoys', '--locked', '--target', $target) }
    finally { $env:RUSTFLAGS = $rustflags }
}
finally { Pop-Location }

$release = Join-Path $metadata.target_directory "$target\release"
$work = Join-Path $metadata.target_directory 'tinytoys-msix'
$layout = Join-Path $work 'layout'   # owned by this script, recreated on every run
if (Test-Path $layout) { Remove-Item $layout -Recurse -Force }
New-Item -ItemType Directory -Force (Join-Path $layout 'Assets') | Out-Null

Copy-Item (Join-Path $PSScriptRoot 'assets\*.png') (Join-Path $layout 'Assets')

$manifest = Get-Content -Raw -Encoding UTF8 (Join-Path $PSScriptRoot 'AppxManifest.xml')
$values = @{ IdentityName = $IdentityName; Publisher = $Publisher
    PublisherDisplayName = $PublisherDisplayName; Version = $Version }
foreach ($key in $values.Keys) {
    $manifest = $manifest.Replace("{{$key}}", [Security.SecurityElement]::Escape($values[$key]))
}
$manifestPath = Join-Path $layout 'AppxManifest.xml'
[IO.File]::WriteAllText($manifestPath, $manifest, (New-Object System.Text.UTF8Encoding($false)))

# one resources.pri for all scales: without removing <packaging> makepri splits them off
$config = Join-Path $work 'priconfig.xml'
Invoke-Tool $makepri @('createconfig', '/cf', $config, '/dq', 'en-US', '/pv', '10.0.0', '/o')
[xml]$xml = Get-Content -Raw $config
$packaging = $xml.SelectSingleNode('/resources/packaging')
if ($packaging) { $null = $packaging.ParentNode.RemoveChild($packaging) }
$xml.Save($config)
Invoke-Tool $makepri @('new', '/pr', $layout, '/cf', $config, '/mn', $manifestPath,
    '/of', (Join-Path $layout 'resources.pri'), '/o')

# added after makepri, which would read "-x64" in a file name as a resource qualifier
Copy-Item (Join-Path $release 'tinytoys.exe') $layout
# the same names as apps/tinytoys/build.rs gives them, which also checks the hash of the program
$presentmon = Join-Path $root 'third_party\presentmon'
Copy-Item (Join-Path $presentmon 'PresentMon-2.6.1-x64.exe') $layout
foreach ($name in 'LICENSE.txt', 'THIRD_PARTY.txt', 'CEREAL.txt') {
    Copy-Item (Join-Path $presentmon $name) (Join-Path $layout "PresentMon-$name")
}
Copy-Item (Join-Path $root 'LICENSE') (Join-Path $layout 'LICENSE.txt')
Copy-Item (Join-Path $root 'NOTICE') (Join-Path $layout 'NOTICE.txt')
& (Join-Path $PSScriptRoot 'notices.ps1') -OutFile (Join-Path $layout 'THIRD-PARTY-NOTICES.txt')

if ($Portable) {
    # picked from the package layout, so it holds the same binary and notices
    $zip = Join-Path $work "TinyToys_${cargoVersion}_x64_portable.zip"
    $files = 'tinytoys.exe', 'PresentMon-2.6.1-x64.exe', 'PresentMon-LICENSE.txt',
        'PresentMon-THIRD_PARTY.txt', 'PresentMon-CEREAL.txt', 'LICENSE.txt', 'NOTICE.txt',
        'THIRD-PARTY-NOTICES.txt' | ForEach-Object { Join-Path $layout $_ }
    Compress-Archive -LiteralPath $files -DestinationPath $zip -Force
}

if ($Installer) {
    Invoke-Tool $iscc @('/Qp', "/DVersion=$cargoVersion", "/DLayout=$layout", "/DOutDir=$work",
        (Join-Path $PSScriptRoot 'installer.iss'))
    $setup = Join-Path $work "TinyToys_${cargoVersion}_x64_setup.exe"
}

$suffix = if ($local) { '_localtest' } else { '' }
$package = Join-Path $work "TinyToys_${Version}_x64$suffix.msix"
Invoke-Tool $makeappx @('pack', '/o', '/h', 'SHA256', '/d', $layout, '/p', $package)

if ($TestSign) {
    # The certificate is made in memory: nothing is added to a certificate store. The key file
    # lives in %TEMP% until signtool is done; only the public .cer stays.
    $signDir = Join-Path ([IO.Path]::GetTempPath()) "tinytoys-testsign-$PID"
    New-Item -ItemType Directory -Force $signDir | Out-Null
    $pfx = Join-Path $signDir 'test.pfx'
    $cer = Join-Path $signDir 'TinyToys-test.cer'
    $key = New-Object System.Security.Cryptography.RSACng 2048
    try {
        $request = New-Object System.Security.Cryptography.X509Certificates.CertificateRequest(
            (New-Object System.Security.Cryptography.X509Certificates.X500DistinguishedName($Publisher)),
            $key, [Security.Cryptography.HashAlgorithmName]::SHA256,
            [Security.Cryptography.RSASignaturePadding]::Pkcs1)
        $usage = New-Object System.Security.Cryptography.OidCollection
        $null = $usage.Add((New-Object System.Security.Cryptography.Oid('1.3.6.1.5.5.7.3.3')))
        $request.CertificateExtensions.Add((New-Object System.Security.Cryptography.X509Certificates.X509BasicConstraintsExtension($false, $false, 0, $true)))
        $request.CertificateExtensions.Add((New-Object System.Security.Cryptography.X509Certificates.X509KeyUsageExtension('DigitalSignature', $true)))
        $request.CertificateExtensions.Add((New-Object System.Security.Cryptography.X509Certificates.X509EnhancedKeyUsageExtension($usage, $false)))
        $certificate = $request.CreateSelfSigned([DateTimeOffset]::Now.AddDays(-1), [DateTimeOffset]::Now.AddDays(30))
        $password = [guid]::NewGuid().ToString('N')
        [IO.File]::WriteAllBytes($pfx, $certificate.Export('Pfx', $password))
        [IO.File]::WriteAllBytes($cer, $certificate.Export('Cert'))
        Invoke-Tool $signtool @('sign', '/fd', 'SHA256', '/f', $pfx, '/p', $password, $package)
    }
    finally {
        if (Test-Path $pfx) { Remove-Item $pfx -Force }
        $key.Dispose()
    }
    Write-Output "Test certificate (public part): $cer"
}

Write-Output "Package: $package"
Write-Output "Version: $Version"
Write-Output "SHA-256: $((Get-FileHash $package -Algorithm SHA256).Hash.ToLowerInvariant())"
if ($Portable) {
    Write-Output "Portable: $zip"
    Write-Output "SHA-256: $((Get-FileHash $zip -Algorithm SHA256).Hash.ToLowerInvariant())"
}
if ($Installer) {
    Write-Output "Installer: $setup"
    Write-Output "SHA-256: $((Get-FileHash $setup -Algorithm SHA256).Hash.ToLowerInvariant())"
}
if ($local) { Write-Warning 'Local test identity: this package cannot be uploaded to the Store.' }
elseif ($TestSign) { Write-Warning 'Test-signed: upload a package built without -TestSign.' }
