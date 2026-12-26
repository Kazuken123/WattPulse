param(
  [string]$ThermalExeSource = "$PSScriptRoot\..\src-tauri\thermal-service\target\release\wattpulse-thermal.exe",
  [string]$PawnIoSetupPath = "$env:TEMP\wattpulse-pawnio\PawnIO_setup.exe",
  [string]$LogPath = "$env:TEMP\wattpulse-pawnio\install-log.txt"
)

$ErrorActionPreference = 'Stop'

function Write-Log([string]$Msg) {
  $line = "[$(Get-Date -Format 'HH:mm:ss')] $Msg"
  Write-Output $line
  if ($LogPath) {
    $logDir = Split-Path -Parent $LogPath
    if ($logDir -and -not (Test-Path $logDir)) {
      New-Item -ItemType Directory -Force -Path $logDir | Out-Null
    }
    Add-Content -Path $LogPath -Value $line -Encoding UTF8
  }
}

if ($LogPath -and (Test-Path $LogPath)) {
  Remove-Item -Path $LogPath -Force -ErrorAction SilentlyContinue
}

$isAdmin = ([Security.Principal.WindowsPrincipal][Security.Principal.WindowsIdentity]::GetCurrent()).IsInRole(
  [Security.Principal.WindowsBuiltInRole]::Administrator
)
if (-not $isAdmin) {
  Write-Log 'ERROR: Script requires Administrator privileges.'
  exit 5
}

try {
  # 1. Install official signed PawnIO driver if not already running/installed
  $pawnSvc = Get-Service -Name 'PawnIO' -ErrorAction SilentlyContinue
  if (-not $pawnSvc) {
    if (-not (Test-Path $PawnIoSetupPath)) {
      $setupDir = Split-Path -Parent $PawnIoSetupPath
      New-Item -ItemType Directory -Force -Path $setupDir | Out-Null
      Write-Log 'Downloading official PawnIO 2.2.0 setup...'
      Invoke-WebRequest -Uri 'https://github.com/namazso/PawnIO.Setup/releases/download/2.2.0/PawnIO_setup.exe' `
        -OutFile $PawnIoSetupPath -UseBasicParsing
    }
    $sig = Get-AuthenticodeSignature -FilePath $PawnIoSetupPath
    if ($sig.Status -ne 'Valid') {
      throw "PawnIO_setup.exe signature invalid: $($sig.Status) - $($sig.StatusMessage)"
    }
    Write-Log "Verified PawnIO_setup.exe signature ($($sig.SignerCertificate.Subject)). Installing silently..."
    $p = Start-Process -FilePath $PawnIoSetupPath -ArgumentList '-install', '-silent' -Wait -PassThru
    Write-Log "PawnIO_setup.exe exited with code $($p.ExitCode)"
    if ($p.ExitCode -notin @(0, 183, 3010)) {
      throw "PawnIO_setup.exe failed with exit code $($p.ExitCode)"
    }
    Start-Sleep -Milliseconds 1200
  } else {
    Write-Log "PawnIO driver already present (Status=$($pawnSvc.Status))."
  }

  # Ensure PawnIO driver is started
  $pawnSvc = Get-Service -Name 'PawnIO' -ErrorAction SilentlyContinue
  if ($pawnSvc -and $pawnSvc.Status -ne 'Running') {
    Write-Log 'Starting PawnIO kernel driver...'
    Start-Service -Name 'PawnIO' -ErrorAction SilentlyContinue
  }

  # 2. Deploy wattpulse-thermal.exe to Admin-protected Program Files directory
  if (-not (Test-Path $ThermalExeSource)) {
    throw "Thermal helper binary not found at: $ThermalExeSource"
  }

  $installDir = 'C:\Program Files\WattPulse'
  $targetExe = Join-Path $installDir 'wattpulse-thermal.exe'
  New-Item -ItemType Directory -Force -Path $installDir | Out-Null

  $svcName = 'WattPulseThermal'
  $existing = Get-Service -Name $svcName -ErrorAction SilentlyContinue
  if ($existing) {
    if ($existing.Status -ne 'Stopped') {
      Write-Log "Stopping existing $svcName service..."
      Stop-Service -Name $svcName -Force -ErrorAction SilentlyContinue
      Start-Sleep -Milliseconds 600
    }
  }

  Write-Log "Copying $ThermalExeSource -> $targetExe"
  Copy-Item -Path $ThermalExeSource -Destination $targetExe -Force

  # 3. Verify live CPU temperature via PawnIO before registering service
  Write-Log 'Running live CPU temperature verification (--once)...'
  $probeOut = & $targetExe --once 2>&1 | Out-String
  $probeExit = $LASTEXITCODE
  Write-Log "Probe exit=$probeExit output=$($probeOut.Trim())"
  if ($probeExit -ne 0) {
    throw "CPU temperature probe failed (exit $probeExit): $probeOut"
  }

  # 4. Register / update LocalSystem Windows Service
  if ($existing) {
    Write-Log "Removing previous $svcName service definition before re-registering..."
    sc.exe delete $svcName | Out-Null
    Start-Sleep -Milliseconds 500
  }
  Write-Log "Creating Windows Service $svcName..."
  New-Service -Name $svcName `
    -BinaryPathName "`"$targetExe`"" `
    -DisplayName 'WattPulse CPU Thermal Reader' `
    -StartupType Automatic `
    -Description 'Reads CPU package temperature via signed PawnIO driver and exposes read-only shared memory for WattPulse.' | Out-Null

  sc.exe failure $svcName reset= 86400 actions= restart/5000/restart/15000/"" | Out-Null

  Write-Log "Starting Windows Service $svcName..."
  Start-Service -Name $svcName
  Start-Sleep -Milliseconds 800
  $svcNow = Get-Service -Name $svcName
  Write-Log "Service $svcName status: $($svcNow.Status)"
  if ($svcNow.Status -ne 'Running') {
    throw "Service $svcName did not reach Running state (Status=$($svcNow.Status))."
  }

  Write-Log 'SUCCESS: PawnIO + WattPulseThermal service installed and running.'
  exit 0
} catch {
  Write-Log "FAILED: $($_.Exception.Message)"
  exit 1
}
