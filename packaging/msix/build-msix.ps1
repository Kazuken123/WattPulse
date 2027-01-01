[CmdletBinding()]
param(
    [Parameter(Mandatory)][string]$PreviousStoreVersion,
    [Parameter(Mandatory)][string]$OutputPath
)

Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'
$repo = (Resolve-Path -LiteralPath (Join-Path $PSScriptRoot '../..')).Path
$sdkBin = Join-Path ${env:ProgramFiles(x86)} 'Windows Kits\10\bin'
$makeAppx = Get-ChildItem -LiteralPath $sdkBin -Directory | Where-Object {
    $_.Name -match '^\d+\.\d+\.\d+\.\d+$'
} | Sort-Object { [version]$_.Name } -Descending | ForEach-Object {
    Join-Path $_.FullName 'x64\makeappx.exe'
} | Where-Object { Test-Path -LiteralPath $_ -PathType Leaf } | Select-Object -First 1
if (-not $makeAppx) { throw 'Install the x64 Windows SDK with MakeAppx.' }

if ($PreviousStoreVersion -notmatch '^\d+\.\d+\.\d+\.0$') {
    throw 'Enter the last accepted x64 package version from Partner Center (or 0.0.0.0 for a first submission).'
}
$output = $ExecutionContext.SessionState.Path.GetUnresolvedProviderPathFromPSPath($OutputPath)
if ([IO.Path]::GetExtension($output) -ne '.msix' -or (Test-Path -LiteralPath $output)) {
    throw 'Provide a new .msix output path.'
}
if (-not (Test-Path -LiteralPath (Split-Path -Parent $output) -PathType Container)) {
    throw 'The output directory must exist.'
}

$version = (Get-Content -Raw (Join-Path $repo 'src-tauri/tauri.conf.json') | ConvertFrom-Json).version
$packageVersion = [version]"$version.0"
if ($packageVersion -le [version]$PreviousStoreVersion -or $packageVersion.Major -lt 1 -or
    $packageVersion.Major -gt 65535 -or $packageVersion.Minor -gt 65535 -or $packageVersion.Build -gt 65535) {
    throw 'The MSIX version must exceed the previous Store version and fit the Store version fields.'
}

Push-Location -LiteralPath $repo
try {
    node scripts/release-update.mjs validate "v$version"
    if ($LASTEXITCODE -ne 0) { throw 'WattPulse release versions disagree.' }
    npm.cmd run build:renderer
    if ($LASTEXITCODE -ne 0) { throw 'Renderer build failed.' }
    cargo build --locked --release --features store-msix --manifest-path src-tauri/Cargo.toml
    if ($LASTEXITCODE -ne 0) { throw 'Store consumer build failed.' }
    $target = (cargo metadata --locked --no-deps --format-version 1 --manifest-path src-tauri/Cargo.toml |
        ConvertFrom-Json).target_directory
    if ($LASTEXITCODE -ne 0 -or -not $target) { throw 'Could not resolve Cargo target directory.' }
} finally {
    Pop-Location
}

$binary = Get-Item -LiteralPath (Join-Path $target 'release\wattpulse.exe')
$reader = [IO.BinaryReader]::new([IO.File]::OpenRead($binary.FullName))
try {
    if ($reader.ReadUInt16() -ne 0x5A4D) { throw 'Expected a Windows PE executable.' }
    $reader.BaseStream.Position = 0x3C
    $reader.BaseStream.Position = $reader.ReadUInt32()
    if ($reader.ReadUInt32() -ne 0x4550 -or $reader.ReadUInt16() -ne 0x8664) {
        throw 'Expected an x64 executable.'
    }
} finally {
    $reader.Dispose()
}
if ([version]$binary.VersionInfo.FileVersion -ne $packageVersion -and
    [version]("$($binary.VersionInfo.FileVersion).0") -ne $packageVersion) {
    throw 'The Windows executable version differs from the package version.'
}

[xml]$manifest = Get-Content -Raw (Join-Path $PSScriptRoot 'AppxManifest.xml')
$identity = $manifest.Package.Identity
if ($identity.Name -cne 'JustanITguy.WattPulse' -or
    $identity.Publisher -cne 'CN=5FAEC72F-39C9-4351-BF46-8558CCAABE33' -or
    $identity.ProcessorArchitecture -cne 'x64' -or $manifest.Package.Applications.Application.Id -cne 'WattPulse') {
    throw 'The MSIX identity differs from the configured Partner Center product.'
}
$identity.Version = $packageVersion.ToString()

$temp = (Resolve-Path -LiteralPath ([IO.Path]::GetTempPath())).Path.TrimEnd([char[]]@('\', '/'))
$work = Join-Path $temp ('wattpulse-msix-' + [guid]::NewGuid().ToString('N'))
$stage = Join-Path $work 'package'
$extract = Join-Path $work 'validated'
$built = Join-Path $work 'WattPulse.msix'
New-Item -ItemType Directory -Path (Join-Path $stage 'Assets') | Out-Null
try {
    $manifest.Save((Join-Path $stage 'AppxManifest.xml'))
    Copy-Item -LiteralPath $binary.FullName -Destination (Join-Path $stage 'WattPulse.exe')
    foreach ($logo in @('Square44x44Logo.png', 'Square150x150Logo.png', 'StoreLogo.png')) {
        Copy-Item -LiteralPath (Join-Path $repo "src-tauri/icons/$logo") -Destination (Join-Path $stage 'Assets')
    }
    & $makeAppx pack /d $stage /p $built /no
    if ($LASTEXITCODE -ne 0) { throw 'MakeAppx pack failed.' }
    & $makeAppx unpack /p $built /d $extract /no
    if ($LASTEXITCODE -ne 0) { throw 'MakeAppx unpack validation failed.' }
    [xml]$packed = Get-Content -Raw (Join-Path $extract 'AppxManifest.xml')
    $actual = $packed.Package.Identity
    if ($actual.Name -cne $identity.Name -or $actual.Publisher -cne $identity.Publisher -or
        $actual.ProcessorArchitecture -cne 'x64' -or [version]$actual.Version -ne $packageVersion -or
        (Get-FileHash -LiteralPath $binary.FullName).Hash -ne
        (Get-FileHash -LiteralPath (Join-Path $extract 'WattPulse.exe')).Hash) {
        throw 'Package verification failed.'
    }
    [IO.File]::Copy($built, $output)
    Write-Output "Validated unsigned x64 Store package $packageVersion at $output"
} finally {
    $resolved = (Resolve-Path -LiteralPath $work).Path
    if ($resolved -ne $work -or (Split-Path -Parent $resolved) -ne $temp) {
        throw 'Unexpected MSIX temporary directory.'
    }
    Remove-Item -LiteralPath $resolved -Recurse -Force
}
