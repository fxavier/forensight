# INST-001 num Windows descartável: instala, arranca, adultera, repara e desinstala. Corre na CI; numa
# máquina com casos, não: arranca o produto, que usa o keystore de quem o corre.
# -NoNetwork desliga as placas de rede até a aplicação estar a funcionar; -NoWebView tira antes o WebView2 da máquina.
param([Parameter(Mandatory)][string]$Installer, [string]$Screenshot, [switch]$NoNetwork, [switch]$NoWebView)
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
  if ($setup.ExitCode) { Get-Process forensight* | Out-Host }
  Assert ($setup.ExitCode -eq 0) "o instalador acaba sem erro ($($setup.ExitCode))"
}
function Get-Runtime { Get-Process forensight-runtime -ErrorAction SilentlyContinue }
function Stop-App($app) {
  Stop-Process -Id $app.Id -Force
  Wait-Until 'o broker acaba com a aplicação' { -not (Get-Runtime) }
}

function Get-WebView {
  $key = 'HKLM:\SOFTWARE\WOW6432Node\Microsoft\EdgeUpdate\Clients\{F3017226-FE2A-4295-8BDF-00C3A9A7E4C5}'
  $entry = Get-ItemProperty $key -ErrorAction SilentlyContinue
  if ($entry -and $entry.PSObject.Properties['pv'] -and $entry.pv -and $entry.pv -ne '0.0.0.0') { $entry.pv }
}
# Só a janela, mesmo que haja outra por cima.
function Save-Window($window, $path) {
  Add-Type -AssemblyName System.Drawing
  Add-Type -Namespace Native -Name Window -MemberDefinition @'
[DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr window, int[] bounds);
[DllImport("user32.dll")] public static extern bool PrintWindow(IntPtr window, IntPtr target, uint flags);
'@
  $bounds = [int[]]::new(4)
  [Native.Window]::GetWindowRect($window, $bounds) | Out-Null
  $image = [Drawing.Bitmap]::new($bounds[2] - $bounds[0], $bounds[3] - $bounds[1])
  $graphics = [Drawing.Graphics]::FromImage($image)
  $target = $graphics.GetHdc()
  [Native.Window]::PrintWindow($window, $target, 2) | Out-Null
  $graphics.ReleaseHdc($target)
  $image.Save($path)
}

Write-Host "$((Get-CimInstance Win32_OperatingSystem).Caption) $([Environment]::OSVersion.Version) $env:PROCESSOR_ARCHITECTURE"
if ($NoWebView) {
  $folder = "${env:ProgramFiles(x86)}\Microsoft\EdgeWebView\Application"
  # Entre parênteses: o desinstalador apaga a pasta que se está a percorrer.
  @(Get-ChildItem $folder -Recurse -Filter setup.exe) | ForEach-Object {
    Start-Process $_.FullName -ArgumentList '--uninstall', '--msedgewebview', '--system-level', '--force-uninstall' -Wait
  }
  Assert (-not (Get-WebView)) 'a máquina não tem o WebView2'
}
$adapters = @(if ($NoNetwork) { Get-NetAdapter | Where-Object Status -eq 'Up' })
if ($NoNetwork) {
  $adapters | Disable-NetAdapter -Confirm:$false
  Wait-Until 'a máquina não tem rede' { -not (Get-NetAdapter | Where-Object Status -eq 'Up') }
}
Assert ((Get-AuthenticodeSignature $Installer).Status -eq 'Valid') 'o instalador está assinado'
$open = Join-Path $env:SystemDrive 'fora\ForenSight'
$setup = Start-Process $Installer -ArgumentList '/S', "/D=$open" -Wait -PassThru
Assert (($setup.ExitCode -ne 0) -and -not (Test-Path $open) -and -not (Get-Entry)) 'recusa uma pasta fora de Program Files'
Install
Assert (Get-WebView) "o WebView2 está instalado: $(Get-WebView)"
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
Wait-Until 'a janela abre' { $app.Refresh(); $app.MainWindowHandle -ne 0 }
Wait-Until 'o WebView2 corre' { Get-Process msedgewebview2 -ErrorAction SilentlyContinue }
if ($Screenshot) { Start-Sleep -Seconds 5; Save-Window $app.MainWindowHandle $Screenshot }
$ids = @($app.Id) + @(Get-Runtime | ForEach-Object Id)
Assert (-not (Get-NetTCPConnection -ErrorAction SilentlyContinue | Where-Object { $ids -contains $_.OwningProcess })) 'nem ligações nem portas TCP'
if ($NoNetwork) {
  Assert (-not (Get-NetAdapter | Where-Object Status -eq 'Up')) 'até aqui, a máquina não teve rede'
  # O GitHub dá a máquina por perdida se ficar muito tempo sem rede.
  $adapters | Enable-NetAdapter -Confirm:$false
}
Stop-App $app

# Um byte a mais, e o broker nunca corre.
Wait-Until 'o ficheiro do broker fica livre' { try { [IO.File]::AppendAllText($runtime, 'x'); $true } catch [IO.IOException] { $false } }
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
# Com o programa aberto, como numa atualização. Várias vezes, porque depende de quem acaba primeiro.
# No primeiro segundo da aplicação, o Windows 11 fecha-a mas responde com erro, e o instalador para.
foreach ($time in 1..3) {
  Wait-Until 'a aplicação está aberta' { $app.Refresh(); $app.MainWindowHandle -ne 0 }
  Start-Sleep -Seconds 3
  Install
  $app.Refresh()
  Assert ($app.HasExited -and -not (Get-Runtime)) "instalar por cima fecha a aplicação e o broker ($time)"
  $app = Start-Process $main -PassThru
  Wait-Until 'e o broker arranca outra vez' { Get-Runtime }
}
Assert (Test-Path $case) 'reinstalar conserva os casos'

# O pior pedido possível: com o programa aberto, e a apagar também os dados.
Start-Process (Join-Path $folder 'uninstall.exe') -ArgumentList '/S', '/DELETEAPPDATA' -Wait
Wait-Until 'o programa foi desinstalado' { -not (Test-Path $folder) -and -not (Get-Entry) }
Start-Sleep -Seconds 5
Assert ((Test-Path $case) -and (Test-Path (Join-Path $data 'app.db'))) 'desinstalar conserva os casos e as contas'
