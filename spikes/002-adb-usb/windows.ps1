# C8 (e C3, C6 e C7) no Windows, com o telefone ligado e desbloqueado. Correr como utilizador normal.
# Só lê do telefone, e só escreve aqui contagens, versões e identificadores de modelo.
param([Parameter(Mandatory)][string]$Sha256)
$ErrorActionPreference = 'Stop'
$spike = Join-Path $PSScriptRoot 'spike-002-adb-usb.exe'
$seed = Join-Path $PSScriptRoot 'spike.seed'
if (-not (Test-Path $seed)) {
    $bytes = [byte[]]::new(32)
    [Security.Cryptography.RandomNumberGenerator]::Create().GetBytes($bytes)
    [IO.File]::WriteAllText($seed, -join ($bytes | ForEach-Object { $_.ToString('x2') }))
}
$admin = ([Security.Principal.WindowsPrincipal][Security.Principal.WindowsIdentity]::GetCurrent()).IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator)
"Windows: $((Get-CimInstance Win32_OperatingSystem).Version); administrador: $admin"
if ($admin) { Write-Error 'O C8 mede o utilizador normal: corra sem administrador.' }

'--- Controladores (sem número de série)'
Get-CimInstance Win32_PnPEntity | Where-Object { $_.PNPDeviceID -match '^USB\\VID_' } | ForEach-Object {
    "$(($_.PNPDeviceID -split '\\')[1]) serviço: $($_.Service); erro: $($_.ConfigManagerErrorCode)"
}
'--- O que o programa vê'
& $spike ver
'--- Ligar: aceite no telefone'
& $spike $seed ligar
if ($LASTEXITCODE -ne 0) { exit 1 }
'--- Outra vez, sem perguntar'
& $spike $seed ligar
if ($LASTEXITCODE -ne 0) { exit 1 }
if ((Read-Host 'Nesta segunda vez o telefone voltou a perguntar? (s/n)') -ne 'n') { Write-Error 'O C1 falha: voltou a perguntar. Marcou «Permitir sempre»?' }

'--- Ler o ficheiro grande'
$out = Join-Path $PSScriptRoot 'ler.txt'
$run = Start-Process $spike -ArgumentList "`"$seed`"", 'ler', $Sha256 -PassThru -NoNewWindow -RedirectStandardOutput $out
$null = $run.Handle
$ports = 0
$peak = 0
while (-not $run.HasExited) {
    $ports += @(Get-NetTCPConnection -State Listen -OwningProcess $run.Id -ErrorAction SilentlyContinue).Count
    $run.Refresh()
    if (-not $run.HasExited) { $peak = [Math]::Max($peak, $run.PeakWorkingSet64) }
    Start-Sleep -Milliseconds 500
}
Get-Content $out -Encoding utf8
"saída: $($run.ExitCode); memória máxima: $([Math]::Round($peak / 1MB, 1)) MiB; portas à escuta: $ports; processos adb: $(@(Get-Process adb -ErrorAction SilentlyContinue).Count)"
exit $run.ExitCode
