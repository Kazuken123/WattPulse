$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
$src = Join-Path $root "native\WattPulseSensor.cs"
$outDir = Join-Path $root "native\bin"
$outExe = Join-Path $outDir "WattPulseSensor.exe"

New-Item -ItemType Directory -Force -Path $outDir | Out-Null

$csc = Get-ChildItem "C:\Windows\Microsoft.NET\Framework64\v4.0*\csc.exe" | Select-Object -First 1 -ExpandProperty FullName
if (-not $csc) {
  throw "Could not find 64-bit csc.exe in C:\Windows\Microsoft.NET\Framework64"
}

Write-Host "[WattPulse] Compiling native sensor agent with $csc ..."
& $csc /nologo /target:exe /platform:x64 /optimize+ `
  /out:$outExe `
  /reference:System.dll `
  /reference:System.Core.dll `
  /reference:System.Management.dll `
  /reference:System.Drawing.dll `
  /reference:System.Web.Extensions.dll `
  $src

if ($LASTEXITCODE -ne 0) {
  throw "csc.exe failed with exit code $LASTEXITCODE"
}

Write-Host "[WattPulse] Built native agent: $outExe ($((Get-Item $outExe).Length) bytes)"
