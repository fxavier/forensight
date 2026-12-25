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
  if ($setup.ExitCode -eq 2 -and $env:PROCESSOR_ARCHITECTURE -eq 'ARM64') {
    # Em ARM, o serviço XtaCache traduz o programa x64 na primeira execução e tem-no aberto: o Windows
    # não o consegue fechar, e o instalador para sem mudar nada. Em x64 esse serviço não existe.
    Write-Host 'aviso: o XtaCache tinha o programa aberto; repete-se'
    $setup = Start-Process $Installer -ArgumentList '/S' -Wait -PassThru
  }
  if ($setup.ExitCode) { Get-Process forensight* | Out-Host }
  Assert ($setup.ExitCode -eq 0) "o instalador acaba sem erro ($($setup.ExitCode))"
}
function Get-Runtime { Get-Process forensight-runtime -ErrorAction SilentlyContinue }
function Stop-App($app) {
  Stop-Process -Id $app.Id -Force
  Wait-Until 'o broker acaba com a aplicação' { -not (Get-Runtime) }
}

# A aplicação, o broker e o WebView2 que ela arrancou.
function Get-Family($app) {
  # O Windows reutiliza os números: um processo mais antigo do que a aplicação pode dizer-se filho dela.
  $since = $app.StartTime.AddSeconds(-1)
  $all = Get-CimInstance Win32_Process | Where-Object { $_.CreationDate -ge $since }
  $ids = @($app.Id)
  do {
    $before = $ids.Count
    $ids = @($ids) + @($all | Where-Object { $ids -contains $_.ParentProcessId -and $ids -notcontains $_.ProcessId } | ForEach-Object ProcessId)
  } while ($ids.Count -gt $before)
  $all | Where-Object { $ids -contains $_.ProcessId }
}
function Wait-Open($app) {
  Wait-Until 'a aplicação está aberta' {
    $app.Refresh(); $app.MainWindowHandle -ne 0 -and (Get-Family $app | Where-Object Name -eq 'msedgewebview2.exe')
  }
  Start-Sleep -Seconds 3
}
function Assert-NoTcp($app) {
  $family = @(Get-Family $app)
  $open = @(Get-NetTCPConnection -ErrorAction SilentlyContinue | Where-Object { $family.ProcessId -contains $_.OwningProcess })
  $own = @($family | Where-Object Name -like 'forensight*' | ForEach-Object ProcessId)
  Assert ($own.Count -eq 2) 'a aplicação e o broker estão a correr'
  $open | Format-Table LocalAddress, LocalPort, RemoteAddress, RemotePort, State, OwningProcess | Out-Host
  Assert (-not ($open | Where-Object { $own -contains $_.OwningProcess })) 'nem ligações nem portas TCP da aplicação e do broker'
  Assert (-not ($open | Where-Object State -eq 'Listen')) 'nem portas TCP do WebView2'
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
try {
if ($NoNetwork) {
  Assert $adapters 'a máquina tinha rede'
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
Wait-Open $app
if ($Screenshot) { Start-Sleep -Seconds 2; Save-Window $app.MainWindowHandle $Screenshot }
Assert-NoTcp $app
if ($NoNetwork) { Assert (-not (Get-NetAdapter | Where-Object Status -eq 'Up')) 'até aqui, a máquina não teve rede' }
} finally {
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
# Com o programa aberto, como numa atualização. Várias vezes, porque os dois processos acabam ao mesmo tempo.
foreach ($time in 1..3) {
  Wait-Open $app
  Install
  $app.Refresh()
  Assert ($app.HasExited -and -not (Get-Runtime)) "instalar por cima fecha a aplicação e o broker ($time)"
  $app = Start-Process $main -PassThru
  Wait-Until 'e o broker arranca outra vez' { Get-Runtime }
}
Assert (Test-Path $case) 'reinstalar conserva os casos'

# Agora com rede, para apanhar o que tentasse sair.
Wait-Until 'a máquina tem rede' { Test-NetConnection github.com -Port 443 -InformationLevel Quiet -WarningAction SilentlyContinue }
Stop-App $app
# Sem o bloqueio: assim, uma ligação do produto seria do mesmo tipo que a de controlo.
Get-NetFirewallRule -DisplayName 'forensight *' | Remove-NetFirewallRule
# O Windows regista cada ligação permitida (5156) ou bloqueada (5157), com o programa e o destino.
auditpol /set '/subcategory:{0CCE9226-69AE-11D9-BED3-505054503030}' /success:enable /failure:enable | Out-Null
$since = Get-Date
$app = Start-Process $main -PassThru
Wait-Open $app
Assert-NoTcp $app
Test-NetConnection github.com -Port 443 -InformationLevel Quiet | Out-Null
Start-Sleep -Seconds 20
$tried = Get-WinEvent -FilterHashtable @{ LogName = 'Security'; Id = 5156, 5157; StartTime = $since } | ForEach-Object {
  $fields = @{}
  ([xml]$_.ToXml()).Event.EventData.Data | ForEach-Object { $fields[$_.Name] = $_.'#text' }
  [pscustomobject]@{ Program = Split-Path $fields.Application -Leaf; To = $fields.DestAddress; Port = $fields.DestPort }
}
Assert ($tried | Where-Object Program -eq 'pwsh.exe') 'o Windows regista as ligações'
Assert (-not ($tried | Where-Object Program -like 'forensight*')) 'a aplicação e o broker não tentam ligar-se a nada'
Write-Host 'Ligações do WebView2, que é do Windows:'
$tried | Where-Object Program -eq 'msedgewebview2.exe' | Group-Object To, Port | Format-Table Count, Name | Out-Host

# O pior pedido possível: com o programa aberto, e a apagar também os dados.
Start-Process (Join-Path $folder 'uninstall.exe') -ArgumentList '/S', '/DELETEAPPDATA' -Wait
Wait-Until 'o programa foi desinstalado' { -not (Test-Path $folder) -and -not (Get-Entry) }
Start-Sleep -Seconds 5
Assert ((Test-Path $case) -and (Test-Path (Join-Path $data 'app.db'))) 'desinstalar conserva os casos e as contas'
