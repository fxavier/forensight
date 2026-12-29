# Percurso completo num Windows descartável, com a aplicação instalada e SÓ COM O TECLADO: contas, chave
# de recuperação, caso, importação, verificação, ponto de controlo, pacote e forensight-verify. Depois
# mata a aplicação a meio de uma importação, desinstala-a e reinstala-a, abre o mesmo caso, e procura no
# disco o que nunca lá devia estar em claro.
#
# Lê o ecrã pela acessibilidade do Windows, como um leitor de ecrã. Usa o keystore verdadeiro de quem o
# corre: nunca numa máquina com casos.
#
# -PowerCut para a meio da importação, para se tirar a energia ao computador. Depois de o ligar outra
# vez, -Resume confirma que a evidência anterior está intacta, e acaba o percurso.
param([string]$Installer, [string]$Shots = $env:TEMP, [long]$LargeFile = 3GB, [switch]$PowerCut, [switch]$Resume)
$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest
Add-Type -AssemblyName UIAutomationClient, UIAutomationTypes, System.Windows.Forms, System.Drawing
Add-Type -Namespace Native -Name Window -MemberDefinition @'
[DllImport("user32.dll")] public static extern IntPtr GetForegroundWindow();
[DllImport("user32.dll")] public static extern bool SetForegroundWindow(IntPtr window);
[DllImport("user32.dll")] public static extern uint GetWindowThreadProcessId(IntPtr window, out uint process);
[DllImport("user32.dll", CharSet = CharSet.Unicode)] public static extern int GetClassName(IntPtr window, System.Text.StringBuilder name, int size);
'@
$UIA = [Windows.Automation.AutomationElement]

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
}
function Get-Runtime { Get-Process forensight-runtime -ErrorAction SilentlyContinue }

# --- Teclado e ecrã ---
$script:seen = [Collections.Generic.HashSet[string]]::new()
function Get-Page {
  $window = $UIA::FromHandle($script:app.MainWindowHandle)
  $isDocument = [Windows.Automation.PropertyCondition]::new($UIA::ControlTypeProperty, [Windows.Automation.ControlType]::Document)
  $document = $window.FindFirst('Descendants', $isDocument)
  if (-not $document) { return '' }
  # A página pode mudar a meio da leitura: quem espera volta a ler, e só falha se não passar.
  try {
    $text = $document.GetCurrentPattern([Windows.Automation.TextPattern]::Pattern).DocumentRange.GetText(-1)
  } catch { Write-Host "página por ler: $_"; return '' }
  [void]$script:seen.Add($text)
  $text
}
function Wait-Page($pattern, $seconds = 60) {
  $limit = (Get-Date).AddSeconds($seconds)
  while ($true) {
    $page = Get-Page
    if ($page -match $pattern) { Write-Host "ok: no ecrã, «$pattern»"; return $page }
    if ((Get-Date) -gt $limit) { throw "FALHOU: não apareceu no ecrã «$pattern». Estava:`n$page" }
    Start-Sleep -Milliseconds 300
  }
}
function Use-Window {
  $process = 0
  [void][Native.Window]::GetWindowThreadProcessId([Native.Window]::GetForegroundWindow(), [ref]$process)
  if ($process -ne $script:app.Id) {
    [Windows.Forms.SendKeys]::SendWait('%')
    [void][Native.Window]::SetForegroundWindow($script:app.MainWindowHandle)
    Start-Sleep -Milliseconds 300
  }
}
function Send-Key($keys) { [Windows.Forms.SendKeys]::SendWait($keys); Start-Sleep -Milliseconds 60 }
function Send-Text($text) { Send-Key ($text -replace '[+^%~(){}\[\]]', '{$0}') }
function Get-Focus { try { $UIA::FocusedElement.Current } catch { $null } }
# Vai até ao controlo com este nome sem tocar no rato: se não se lá chega com Tab, falha.
function Go-To($name, $type = 'Button') {
  Use-Window
  foreach ($step in 1..150) {
    $focus = Get-Focus
    if ($focus -and $focus.Name -like $name -and $focus.ControlType.ProgrammaticName -eq "ControlType.$type") { return }
    Send-Key '{TAB}'
  }
  throw "FALHOU: não se chega a «$name» ($type) com o teclado"
}
function Press($name) { Go-To $name; Send-Key '{ENTER}' }
# Escreve em campos seguidos, a partir do que tem o foco, e envia.
function Send-Form([string[]]$values) {
  foreach ($index in 0..($values.Count - 1)) {
    if ($index) { Send-Key '{TAB}' }
    Send-Text $values[$index]
  }
  Send-Key '{ENTER}'
}
# Um segredo que aparece uma vez, entre o título e as instruções.
function Read-Secret($title, $instructions) {
  $pattern = "$title\s+(\S.*?)\s+$instructions"
  $page = Wait-Page $pattern
  [void]($page -match $pattern)
  $Matches[1]
}
function Test-Dialog {
  $class = [Text.StringBuilder]::new(64)
  [void][Native.Window]::GetClassName([Native.Window]::GetForegroundWindow(), $class, 64)
  $class.ToString() -eq '#32770'
}
function Send-Dialog($path) {
  Wait-Until 'a janela de escolher ficheiros' { Test-Dialog }
  Start-Sleep -Milliseconds 800
  # As sugestões da janela comem letras a quem escreve depressa: cola-se, e confirma-se o que ficou.
  Wait-Until "o caminho $path na janela" {
    [Windows.Forms.Clipboard]::SetText($path)
    Send-Key '^a'; Send-Key '^v'
    Start-Sleep -Milliseconds 400
    [Windows.Forms.Clipboard]::Clear()
    Send-Key '^a'; Send-Key '^c'
    Start-Sleep -Milliseconds 200
    [Windows.Forms.Clipboard]::GetText() -eq $path
  } 20
  Send-Key '{ENTER}'
  Start-Sleep -Milliseconds 1200
  # Numa pasta, o Enter só entra nela: escolhe-se com o botão que vem a seguir.
  if (Test-Dialog) { Send-Key '{TAB}'; Send-Key '{ENTER}'; Start-Sleep -Milliseconds 1200 }
  Assert (-not (Test-Dialog)) "escolhido $path"
}
function Save-Shot($name) {
  $bounds = [Windows.Forms.SystemInformation]::VirtualScreen
  $image = [Drawing.Bitmap]::new($bounds.Width, $bounds.Height)
  [Drawing.Graphics]::FromImage($image).CopyFromScreen($bounds.Location, [Drawing.Point]::Empty, $bounds.Size)
  $image.Save((Join-Path $Shots "$name.png"))
}
function Start-App {
  $script:app = Start-Process $main -PassThru
  Wait-Until 'a janela abre' { $script:app.Refresh(); $script:app.MainWindowHandle -ne 0 }
}
# Mata a aplicação, e espera pelo broker, pelo worker e pelo WebView2, que ainda tem ficheiros abertos.
function Stop-App {
  Stop-Process -Id $script:app.Id -Force
  Wait-Until 'acabam todos os processos' {
    -not (Get-Runtime) -and -not (Get-CimInstance Win32_Process -Filter "Name = 'msedgewebview2.exe'" | Where-Object CommandLine -like "*$data*")
  } 30
}
function Enter-Session($username, $password, $expected) {
  [void](Wait-Page 'Uma palavra-passe temporária serve')
  Go-To 'Nome de utilizador' Edit
  Send-Form $username, $password
  [void](Wait-Page $expected)
}
function Exit-Session { Press 'Terminar sessão' }

# --- O que não pode ficar em claro no disco ---
$work = Join-Path $env:SystemDrive 'percurso'
$state = Join-Path $work 'estado.json'
$saved = if ($Resume) { Get-Content $state -Raw | ConvertFrom-Json }
$mark = if ($Resume) { $saved.mark } else { "zq$(Get-Random -Minimum 100000 -Maximum 999999)" }
$people = @{ ana = "frase-longa-ana-$mark"; rui = "frase-longa-rui-$mark"; eva = "frase-longa-eva-$mark" }
$secrets = [ordered]@{
  'conteúdo da evidência' = "conteudo-$mark"; 'nome de um ficheiro' = "conversa-$mark"
  'referência do caso' = "referencia-$mark"; 'descrição do caso' = "descricao-$mark"; 'origem' = "origem-$mark"
  'palavra-passe' = "frase-longa"
}
$started = if ($Resume) { [datetime]$saved.started } else { Get-Date }
$source = Join-Path $work 'fonte'
$output = Join-Path $work 'saida'
$folder = Join-Path $env:ProgramFiles 'ForenSight'
$main = Join-Path $folder 'forensight-desktop.exe'
$data = Join-Path $env:LOCALAPPDATA 'mz.forensight.desktop'
if (-not $Resume) {
New-Item -ItemType Directory $source, $output, (Join-Path $source 'sub') | Out-Null
Set-Content (Join-Path $source "conversa-$mark.txt") "conteudo-$mark com acentos: ção"
Set-Content (Join-Path $source 'sub\outro.txt') "outro conteudo-$mark"
[IO.File]::WriteAllBytes((Join-Path $source 'sub\vazio.bin'), [byte[]]@())
$large = Join-Path $work 'grande.bin'
$stream = [IO.File]::Create($large); $stream.SetLength($LargeFile); $stream.Dispose()

auditpol /set '/subcategory:{0CCE9226-69AE-11D9-BED3-505054503030}' /success:enable /failure:enable | Out-Null
wevtutil sl Security /ms:1073741824
Write-Host "$((Get-CimInstance Win32_OperatingSystem).Caption) $([Environment]::OSVersion.Version) $env:PROCESSOR_ARCHITECTURE; rede: $(@(Get-NetAdapter | Where-Object Status -eq 'Up').Count) placas"
$setup = Start-Process $Installer -ArgumentList '/S' -Wait -PassThru
Assert ($setup.ExitCode -eq 0) 'instalado'
}

try {
  if (-not $Resume) {
  Start-App
  # Às vezes a acessibilidade do WebView2 não se liga neste arranque: o ecrã está certo, e o texto vem sempre vazio.
  # Reabre-se uma só vez, aqui, onde ainda não há nada feito. Com texto, mesmo errado, não se reabre.
  $limit = (Get-Date).AddSeconds(30)
  while (-not ($first = Get-Page) -and (Get-Date) -lt $limit) { Start-Sleep -Milliseconds 300 }
  if (-not $first) {
    Write-Host 'aviso: a acessibilidade não deu texto em 30 s; a aplicação foi reaberta uma vez'
    Stop-App
    Start-App
  }
  [void](Wait-Page 'Criar a conta de administrador')
  Go-To 'Nome da pessoa' Edit
  Send-Form 'Ana', 'ana', $people.ana, $people.ana
  Enter-Session 'ana' $people.ana 'Sessão de Ana'
  [void](Wait-Page 'Período experimental: faltam 30 dias')
  $temporary = @{}
  foreach ($person in @('Rui', 'Respons'), @('Eva', 'Operador')) {
    $name, $role = $person
    Go-To 'Nome da pessoa' Edit
    Send-Text $name; Send-Key '{TAB}'; Send-Text $name.ToLower(); Send-Key '{TAB}'; Send-Text $role
    Press 'Criar conta'
    $temporary[$name] = Read-Secret "Palavra-passe temporária de $name" 'Copie-a agora'
    $secrets["palavra-passe temporária de $name"] = $temporary[$name]
    Press 'Já a copiei'
  }
  Save-Shot '1-contas'
  Exit-Session
  foreach ($name in 'Rui', 'Eva') {
    Enter-Session $name.ToLower() $temporary[$name] 'Definir a sua palavra-passe'
    Go-To 'Palavra-passe nova' Edit
    Send-Form $people[$name.ToLower()], $people[$name.ToLower()]
    [void](Wait-Page "Sessão de $name")
    if ($name -eq 'Rui') { Exit-Session }
  }
  # Eva é verificada por Rui, e depois Rui por Eva.
  Press 'Verificar com outra pessoa'
  Go-To 'Nome de utilizador' Edit
  Send-Form 'rui', $people.rui
  [void](Wait-Page 'Verificada\. Já pode receber casos')
  Exit-Session
  Enter-Session 'rui' $people.rui 'Sessão de Rui'
  Press 'Verificar com outra pessoa'
  Go-To 'Nome de utilizador' Edit
  Send-Form 'eva', $people.eva
  [void](Wait-Page 'Verificada\. Já pode receber casos')

  Go-To 'Gerar chave de recuperação'
  Send-Key '+{TAB}'
  Send-Form $people.rui
  $recovery = Read-Secret 'Código de recuperação' 'Escreva-o em papel'
  $secrets['código de recuperação'] = $recovery
  Press 'Já o escrevi em papel'
  Go-To 'Código de recuperação' Edit
  Send-Form $recovery
  [void](Wait-Page 'Testada em')

  Press 'Casos'
  Press 'Criar caso'
  [void](Wait-Page 'O nome por que a equipa conhece o caso')
  Go-To 'Referência' Edit
  Send-Text "referencia-$mark"; Send-Key '{TAB}'; Send-Text "descricao-$mark"; Send-Key '{TAB}'
  Send-Text 'Reservado'; Send-Key '{TAB}{TAB}'; Send-Text 'Eva'
  Press 'Criar caso'
  [void](Wait-Page 'Por onde começar')
  Press 'Evidência'
  [void](Wait-Page 'Ainda não foi importado nada')
  Save-Shot '2-caso'

  Press 'Extrair e importar'
  Press 'Importar pasta'
  Send-Dialog $source
  [void](Wait-Page '3 ficheiros')
  Go-To 'Origem' Edit
  Send-Form "origem-$mark"
  [void](Wait-Page 'Plano da importação')
  Press 'Confirmar e importar'
  [void](Wait-Page '3 ficheiros selados de 3')
  Press 'Evidência'
  Press 'Verificar todo o caso'
  [void](Wait-Page '3 objetos de 3; sem incidentes')
  Press 'Cadeia de custódia'
  Press 'Assinar um ponto de controlo agora'
  Go-To 'Guardar em ficheiro*'
  Send-Key '{ENTER}'
  Send-Dialog $output
  [void](Wait-Page 'Guardado como')
  Save-Shot '3-evidencia'

  Press 'Relatório e exportação'
  Go-To 'Incluir os ficheiros*' CheckBox
  Send-Key ' '
  Press 'Ver o que sai'
  [void](Wait-Page 'Confirmar e exportar')
  Go-To 'Escolher a pasta e exportar'
  Send-Key '+{TAB}'
  Send-Form $people.rui
  Send-Dialog $output
  $code = Read-Secret 'Código do pacote' 'Escreva-o agora'
  $secrets['código do pacote'] = $code
  Press 'Já o escrevi'
  [void](Wait-Page 'Pacote guardado como')
  Save-Shot '4-pacote'

  $package = @(Get-ChildItem $output | Where-Object Name -like 'pacote-*')
  $checkpoint = @(Get-ChildItem $output | Where-Object Name -notlike 'pacote-*')
  Assert ($package.Count -eq 1 -and $checkpoint.Count -eq 1) "saíram o pacote e o ponto de controlo: $($package.Name), $($checkpoint.Name)"
  $extracted = Join-Path $work 'extraido'
  $verify = Join-Path $folder 'forensight-verify.exe'
  $code | & $verify $package[0].FullName --checkpoint $checkpoint[0].FullName --extrair $extracted | Out-Host
  Assert ($LASTEXITCODE -eq 0) 'o forensight-verify aceita o pacote, com o ponto de controlo'
  $before = @(Get-ChildItem $source -Recurse -File | Get-FileHash | ForEach-Object Hash | Sort-Object)
  $after = @(Get-ChildItem (Join-Path $extracted 'objects') -File | Get-FileHash | ForEach-Object Hash | Sort-Object)
  Assert ("$before" -eq "$after") 'os ficheiros do pacote são iguais aos originais'
  'errado' | & $verify $package[0].FullName | Out-Null
  Assert ($LASTEXITCODE -ne 0) 'com outro código, recusa'

  Press 'Bloquear'
  [void](Wait-Page 'Sessão bloqueada')
  Go-To 'Palavra-passe' Edit
  Send-Form $people.rui
  [void](Wait-Page 'Sessão de Rui')

  # Só este ficheiro é obrigado a chegar ao disco: o resto tem de lá estar por mérito do produto.
  $bytes = [Text.Encoding]::UTF8.GetBytes((@{ mark = $mark; started = $started.ToString('o'); recovery = $recovery; code = $code } | ConvertTo-Json))
  $stream = [IO.File]::Create($state); $stream.Write($bytes, 0, $bytes.Length); $stream.Flush($true); $stream.Dispose()
  # A aplicação morre a meio de uma importação.
  Press 'Abrir *'
  Press 'Evidência'
  [void](Wait-Page '3 ficheiros selados de 3')
  Press 'Extrair e importar'
  Press 'Importar ficheiro'
  Send-Dialog $large
  [void](Wait-Page 'Descrever a origem')
  Go-To 'Origem' Edit
  Send-Form 'grande'
  [void](Wait-Page 'Plano da importação')
  Press 'Confirmar e importar'
  Wait-Until 'o worker corre' { @(Get-Runtime).Count -ge 2 } 30
  Start-Sleep -Milliseconds 500
  Assert (@(Get-Runtime).Count -ge 2) 'há um broker e um worker a meio da importação'
  if ($PowerCut) {
    Write-Host "`nTIRE AGORA A ENERGIA AO COMPUTADOR. Não o desligue pelo Windows.`nDepois: test-journey.ps1 -Resume"
    Start-Sleep -Seconds 600
    throw 'FALHOU: a energia não foi tirada'
  }
  Stop-App
  Write-Host 'ok: não ficam processos órfãos'
  # O caso tem de abrir depois de desinstalar, mesmo a pedir que se apaguem os dados, e reinstalar.
  Start-Process (Join-Path $folder 'uninstall.exe') -ArgumentList '/S', '/DELETEAPPDATA' -Wait
  Wait-Until 'o programa foi desinstalado' { -not (Test-Path $folder) }
  Start-Sleep -Seconds 5
  $setup = Start-Process $Installer -ArgumentList '/S' -Wait -PassThru
  Assert ($setup.ExitCode -eq 0 -and (Test-Path $main)) 'desinstalado e reinstalado'
  } else {
    $secrets['código de recuperação'] = $saved.recovery
    $secrets['código do pacote'] = $saved.code
  }
  Start-App
  Enter-Session 'rui' $people.rui 'Sessão de Rui'
  Press 'Abrir *'
  Press 'Evidência'
  $stopped = 'a aplicação ou o computador pararam antes de este ficheiro ficar selado'
  if ($Resume) {
    # Se o corte apanhou o objeto já completo, o produto acaba de o selar: também está certo.
    $page = Wait-Page "$stopped|1 ficheiro selado de 1" 600
    Write-Host $(if ($page -match $stopped) { 'o corte apanhou a importação a meio' } else { 'o ficheiro grande ficou selado: o corte veio tarde, ou o produto acabou o que faltava' })
  } else { [void](Wait-Page $stopped) }
  Press 'Verificar todo o caso'
  Press 'Cadeia de custódia'
  [void](Wait-Page '(?s)Verificação terminada, sem incidentes.*Verificação terminada, sem incidentes' 900)
  Press 'Evidência'
  [void](Wait-Page '3 ficheiros selados de 3')
  Save-Shot '5-depois-da-morte'

  # Com a aplicação aberta e depois fechada: WAL, temporários, logs e o perfil do WebView2.
  function Find-Marks($roots) {
    $latin = [Text.Encoding]::Latin1
    $needles = foreach ($entry in $secrets.GetEnumerator()) {
      foreach ($encoding in [Text.Encoding]::UTF8, [Text.Encoding]::Unicode) {
        [pscustomobject]@{ What = $entry.Key; Text = $latin.GetString($encoding.GetBytes($entry.Value)) }
      }
    }
    Get-ChildItem $roots -Recurse -File -Force -ErrorAction SilentlyContinue |
      Where-Object { $_.LastWriteTime -ge $started -and $_.Length -lt 300MB -and $_.FullName -notlike "$work\*" } | ForEach-Object {
        $path = $_.FullName
        $script:scanned++
        try {
          $file = [IO.File]::Open($path, 'Open', 'Read', 'ReadWrite, Delete')
          $bytes = [byte[]]::new($file.Length); $file.ReadExactly($bytes); $file.Dispose()
        } catch { $script:unread += $path; return }
        $text = $latin.GetString($bytes)
        foreach ($needle in $needles) {
          if ($text.Contains($needle.Text, [StringComparison]::Ordinal)) { "$($needle.What): $path" }
        }
      }
  }
  $script:scanned = 0; $script:unread = @()
  $control = Join-Path $env:TEMP 'controlo.txt'
  Set-Content $control "conteudo-$mark"
  $roots = $env:USERPROFILE, $env:TEMP, $env:ProgramData, $folder, (Join-Path $env:SystemRoot 'Temp')
  $found = @(Find-Marks $roots)
  Remove-Item $control
  Stop-App
  $before = $unread; $script:unread = @()
  $found += @(Find-Marks $data)
  $late = $unread; $script:unread = @($before) + @($late)
  Write-Host "procurados $scanned ficheiros; $($unread.Count) por ler"
  $unread | Where-Object { $_ -like "$data*" } | Sort-Object -Unique | ForEach-Object { Write-Host "por ler: $_" }
  Assert (-not ($late | Where-Object { $_ -like "$data*" })) 'com a aplicação fechada, leram-se todos os ficheiros dela'
  Assert ($found -like '*controlo.txt') 'a procura encontra o que está em claro'
  $found = @($found | Where-Object { $_ -notlike '*controlo.txt' } | Sort-Object -Unique)
  $found | ForEach-Object { Write-Host "em claro: $_" }

  # O controlo é uma ligação deste guião a si próprio, que também existe numa máquina sem rede.
  $listener = [Net.Sockets.TcpListener]::new([Net.IPAddress]::Loopback, 0); $listener.Start()
  $client = [Net.Sockets.TcpClient]::new('127.0.0.1', $listener.LocalEndpoint.Port)
  $client.Dispose(); $listener.Stop()
  Start-Sleep -Seconds 2
  # 5154 é uma porta à escuta; 5156 e 5157, uma ligação permitida ou recusada.
  $tried = @(Get-WinEvent -FilterHashtable @{ LogName = 'Security'; Id = 5154, 5156, 5157; StartTime = $started } | ForEach-Object {
    $fields = @{}
    ([xml]$_.ToXml()).Event.EventData.Data | ForEach-Object { $fields[$_.Name] = $_.'#text' }
    [pscustomobject]@{ Program = Split-Path $fields.Application -Leaf; To = $fields['DestAddress']; Port = $fields['DestPort'] }
  })
  Assert ($tried | Where-Object Program -eq (Get-Process -Id $PID).MainModule.ModuleName) 'o Windows registou as ligações da máquina'
  Assert (-not ($tried | Where-Object Program -like 'forensight*')) 'em todo o percurso, a aplicação e o broker não se ligaram nem ficaram à escuta'
  $web = @($tried | Where-Object Program -eq 'msedgewebview2.exe' | Group-Object To, Port | ForEach-Object Name)
  $web | ForEach-Object { Write-Host "WebView2: $_" }
  Assert (-not $web) 'nem o WebView2'

  # Um código interno no ecrã é um texto por traduzir.
  $words = 'ACTIVE|ADMIN|ALTERED|ARCHIVED|CANCELLED|CANCELLING|CLOSED|COMPLETED|CONSISTENT|DAMAGED|DIFFERENT|EXAMINER|EXPORT|FAILED|FORBIDDEN|IMPORT|INSERTED|INTERRUPTED|MATCHES|MISSING|NONE|OPEN|OPERATOR|PARTIAL|RECOVERY|REGRESSED|REPORT|RESTORABLE|REVIEWER|RUNNING|THROTTLED|TRUNCATED|UNKNOWN|UNLINKED|VERIFICATION|VOIDED'
  $raw = @($seen | Select-String "\b($words)\b|\b[A-Z]{3,}_[A-Z_]{2,}\b|\bundefined\b|\bnull\b|\[object" -CaseSensitive -AllMatches | ForEach-Object { $_.Matches.Value } | Sort-Object -Unique)
  $raw | ForEach-Object { Write-Host "por traduzir: $_" }
  Assert (-not $raw) "nenhum código interno nos $($seen.Count) ecrãs diferentes que se viram"
  Assert (-not ($found | Where-Object { $_ -like "*$data*" })) 'nada em claro na pasta de dados da aplicação'
  Assert (-not $found) 'nada em claro no resto do perfil, nos temporários e no programa'
} catch {
  # Com o ecrã bloqueado não há imagem, e o erro que interessa é o primeiro.
  try { Save-Shot 'falha' } catch { Write-Host "sem imagem: $_" }
  throw
}
# O forensight-verify deixou um código de erro, quando recusou o pacote de propósito.
exit 0
