# INST-001 num Windows descartável: instala, arranca, adultera, repara e desinstala. Corre na CI; numa
# máquina com casos, não: arranca o produto, que usa o keystore de quem o corre.
param([Parameter(Mandatory)][string]$Installer)
$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest

function Assert($condition, $what) {
  if (-not $condition) { throw "FALHOU: $what" }
  Write-Host "ok: $what"
}
function Wait-Until($what, [scriptblock]$condition, $seconds = 60) {
  $limit = (Get-Date).AddSeconds($seconds)
  while (-not (& $condition)) {
    if ((Get-Date) -gt $limit) { throw "FALHOU, esgotado o tempo: $what" }
    Start-Sleep -Milliseconds 250
  }
  Write-Host "ok: $what"
}
function Get-Entry {
  Get-ChildItem 'HKLM:\Software\Microsoft\Windows\CurrentVersion\Uninstall', 'HKLM:\Software\WOW6432Node\Microsoft\Windows\CurrentVersion\Uninstall' |
    Get-ItemProperty | Where-Object { $_.PSObject.Properties['DisplayName'] -and $_.DisplayName -eq 'ForenSight' }
}
function Install {
  $setup = Start-Process $Installer -ArgumentList '/S' -Wait -PassThru
  Assert ($setup.ExitCode -eq 0) 'o instalador acaba sem erro'
}
function Get-Runtime { Get-Process forensight-runtime -ErrorAction SilentlyContinue }
function Stop-App($app) {
  Stop-Process -Id $app.Id -Force
  Wait-Until 'o broker acaba com a aplicação' { -not (Get-Runtime) }
}

Assert ((Get-AuthenticodeSignature $Installer).Status -eq 'Valid') 'o instalador está assinado'
$open = Join-Path $env:SystemDrive 'fora\ForenSight'
$setup = Start-Process $Installer -ArgumentList '/S', "/D=$open" -Wait -PassThru
Assert (($setup.ExitCode -ne 0) -and -not (Test-Path $open) -and -not (Get-Entry)) 'recusa uma pasta fora de Program Files'
Install
$folder = (Get-Entry).InstallLocation.Trim('"')
Assert ($folder.StartsWith($env:ProgramFiles)) "instalado em $folder, onde só um administrador escreve"
$main = Join-Path $folder 'forensight-desktop.exe'
$runtime = Join-Path $folder 'forensight-runtime.exe'
foreach ($name in 'forensight-desktop.exe', 'forensight-runtime.exe', 'forensight-verify.exe', 'uninstall.exe') {
  $path = Join-Path $folder $name
  Assert ((Get-AuthenticodeSignature $path).Status -eq 'Valid') "$name está assinado"
  if ($name -ne 'uninstall.exe') {
    $text = [Text.Encoding]::ASCII.GetString([IO.File]::ReadAllBytes($path))
    Assert ($text -notmatch 'VCRUNTIME140|MSVCP140') "$name não precisa do runtime do Visual C++"
  }
}
foreach ($name in 'components.json', 'sbom-forensight-desktop.json', 'sbom-forensight-runtime.json', 'sbom-forensight-verify.json', 'sbom-interface.json') {
  Assert (Test-Path (Join-Path $folder $name)) "$name foi instalado"
}
Assert (-not (Get-ChildItem $folder -Recurse -Include '*test*', '*components.exe')) 'nada de testes nem da ferramenta de assinar'

# Sem rede para o produto.
foreach ($program in $main, $runtime) {
  New-NetFirewallRule -DisplayName "forensight $program" -Direction Outbound -Program $program -Action Block | Out-Null
}
$app = Start-Process $main -PassThru
Wait-Until 'o broker arranca' { Get-Runtime }
$data = Join-Path $env:LOCALAPPDATA 'mz.forensight.desktop'
Wait-Until 'a base de dados é criada' { Test-Path (Join-Path $data 'app.db') }
$ids = @($app.Id) + @(Get-Runtime | ForEach-Object Id)
Assert (-not (Get-NetTCPConnection -ErrorAction SilentlyContinue | Where-Object { $ids -contains $_.OwningProcess })) 'nem ligações nem portas TCP'
Stop-App $app

# Um byte a mais, e o broker nunca corre.
[IO.File]::AppendAllText($runtime, 'x')
$app = Start-Process $main -PassThru
$limit = (Get-Date).AddSeconds(15)
while ((Get-Date) -lt $limit) {
  if (Get-Runtime) { throw 'FALHOU: correu um broker adulterado' }
  Start-Sleep -Milliseconds 50
}
$app.Refresh()
Assert (-not $app.HasExited) 'com o broker adulterado, a aplicação abre e não o arranca'
Stop-Process -Id $app.Id -Force

# Instalar por cima repara, e os dados ficam.
$case = Join-Path $data 'cases\prova\case.db'
New-Item -ItemType Directory (Split-Path $case) -Force | Out-Null
Set-Content $case 'evidência'
Install
$app = Start-Process $main -PassThru
Wait-Until 'depois de reinstalar, o broker volta a arrancar' { Get-Runtime }
# Com o programa aberto, como numa atualização.
Install
$app.Refresh()
Assert ($app.HasExited -and -not (Get-Runtime)) 'instalar por cima fecha a aplicação e o broker'
$app = Start-Process $main -PassThru
Wait-Until 'e o broker arranca outra vez' { Get-Runtime }
Assert (Test-Path $case) 'reinstalar conserva os casos'

# O pior pedido possível: com o programa aberto, e a apagar também os dados.
Start-Process (Join-Path $folder 'uninstall.exe') -ArgumentList '/S', '/DELETEAPPDATA' -Wait
Wait-Until 'o programa foi desinstalado' { -not (Test-Path $folder) -and -not (Get-Entry) }
Start-Sleep -Seconds 5
Assert ((Test-Path $case) -and (Test-Path (Join-Path $data 'app.db'))) 'desinstalar conserva os casos e as contas'
