# Bootstrap do nebforge (Stage 8.6): S0 -> S1 -> S2 -> S3, ponto fixo S2==S3.
# Uso: powershell -ExecutionPolicy Bypass -File scripts\bootstrap.ps1 [-Neb <caminho-do-neb.exe>]
param(
  [string]$Neb = ""
)
$ErrorActionPreference = "Stop"

$root = Split-Path -Parent $PSScriptRoot
if ($Neb -eq "") { $Neb = Join-Path $root "target\release\neb.exe" }
if (-not (Test-Path $Neb)) { throw "neb nao encontrado em $Neb (rode: cargo build --release)" }

$tmp = Join-Path $env:TEMP "nebforge-bootstrap"
New-Item -ItemType Directory -Force -Path $tmp | Out-Null
$s1 = Join-Path $tmp "s1.exe"
$s2 = Join-Path $tmp "s2.exe"
$s3 = Join-Path $tmp "s3.exe"
$prog = "nebforge\runprog.neb"

function Build-Vm($stub, $out) {
  & $Neb run nebforge\runprog.neb -- $prog --build-vm --stub $stub -o $out
  if ($LASTEXITCODE -ne 0) { throw "falha ao construir $out" }
}
function Build-VmSelf($exe, $out) {
  & $exe $prog --build-vm --stub $exe -o $out
  if ($LASTEXITCODE -ne 0) { throw "falha ao construir $out com $exe" }
}

Push-Location $root
try {
  Write-Host "S1: S0 constroi o nebforge..."
  Build-Vm $Neb $s1
  Write-Host "S2: S1 constroi o nebforge..."
  Build-Vm $s1 $s2
  Write-Host "S3: S2 constroi o nebforge..."
  Build-VmSelf $s2 $s3

  $h2 = (Get-FileHash $s2 -Algorithm SHA256).Hash
  $h3 = (Get-FileHash $s3 -Algorithm SHA256).Hash
  Write-Host "S2: $h2"
  Write-Host "S3: $h3"
  if ($h2 -ne $h3) { throw "PONTO FIXO FALHOU: S2 != S3" }
  Write-Host "PONTO FIXO OK: S2 == S3"
  Write-Host "Artefatos em $tmp (s1.exe, s2.exe==s3.exe)"
}
finally {
  Pop-Location
}
