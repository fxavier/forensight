# Publicar uma versão

O instalador faz-se numa máquina de quem publica, no sistema a que se destina: `.exe` em Windows, `.dmg` em macOS e `.deb` em Linux. A CI também os faz (o de macOS só no `master` ou a pedido), com chaves e um certificado que deita fora, só para os testar: esses não se distribuem.

**Só o Windows 11 x64 está certificado** (ADR-019). O de macOS e o de Linux servem para experimentar, até à 0.4: veja [macOS e Linux](#macos-e-linux).

## Uma vez

1. **Chave do manifesto de componentes.** Numa máquina de confiança:

   ```bash
   cargo run --release -p components -- nova-chave <ficheiro>
   ```

   - Guarda o ficheiro cifrado, fora do computador, com uma segunda cópia noutro local. Não a ponhas no repositório nem na CI.
   - Quem a tiver consegue fazer um serviço de evidência que a aplicação aceita.
   - Se a perderes, cria outra: a versão seguinte leva a chave pública nova. As versões instaladas continuam a funcionar.
   - Se for roubada, cria outra, publica uma versão nova e avisa quem usa as anteriores: não há forma de a revogar à distância.
2. **Chave das licenças**, diferente da anterior (o instalador não se faz se forem a mesma):

   ```bash
   cargo run --release -p components -- nova-chave <ficheiro>
   ```

   - Mostra a chave pública: guarda-a, porque vai em cada versão. A privada não é precisa para fazer o instalador. `chave-publica <ficheiro>` volta a mostrá-la.
   - Guarda a privada cifrada, fora do computador, com uma segunda cópia noutro local. Quem a tiver passa licenças.
   - Se a perderes, cria outra. A versão seguinte leva a chave pública nova e **deixa de aceitar as licenças antigas**: passa outra a cada cliente antes de o atualizares.
3. **Certificado de assinatura de código**, de uma entidade reconhecida pelo Windows, instalado em `Cert:\CurrentUser\My`.
4. **Ferramentas:** as do `.claude/CLAUDE.md`, mais `cargo install cargo-cyclonedx --version 0.5.10 --locked`.

## Em cada versão

1. Muda a versão em `VERSION`, `Cargo.toml`, `package.json` e `apps/desktop/package.json`, corre `npm install --package-lock-only`, e espera pela CI verde.
2. Num checkout limpo desse commit, em PowerShell:

   ```powershell
   npm ci
   $env:FORENSIGHT_COMPONENT_KEY_FILE = '<ficheiro da chave>'
   $env:FORENSIGHT_LICENCE_KEY = '<chave PÚBLICA das licenças>'
   $env:FORENSIGHT_CERT_THUMBPRINT = '<impressão digital do certificado>'
   $env:FORENSIGHT_TIMESTAMP_URL = '<servidor de carimbo temporal da entidade>'
   node scripts/build-installer.mjs
   ```

   Decifra a chave só depois do `npm ci`, numa pasta que só a tua conta leia, e apaga o ficheiro decifrado assim que o instalador estiver feito. Os programas do `npm` e do `cargo` correm com a tua conta: usa uma máquina só para isto.

   O carimbo temporal tem de ser de um servidor RFC 3161. Sem ele, a assinatura deixa de valer quando o certificado expirar.
3. O resultado fica em `target/installer/`: o instalador e o seu SHA-256. Entrega o SHA-256 por outro canal.
4. Prova-o num Windows descartável, porque o teste arranca o produto e desinstala-o no fim:

   ```powershell
   scripts/test-installer.ps1 -Installer <instalador>
   ```

   Com `-NoNetwork` desliga a rede até a aplicação funcionar, e com `-NoWebView` tira antes o WebView2, o que não se consegue em Windows 11.

5. Prova o percurso completo, noutro Windows descartável, numa consola de administrador do PowerShell 7. Abre-a à mão: lançado por uma tarefa agendada logo depois de arrancar, o teste fica numa sessão sem cofre de credenciais, e a aplicação diz que o Windows não entregou a chave. O teste conduz a aplicação só com o teclado: não toques no computador enquanto corre.

   ```powershell
   scripts/test-journey.ps1 -Installer <instalador>
   ```

   Cria as contas, a chave de recuperação e um caso, importa, verifica, exporta e confere o pacote, mata a aplicação a meio de uma importação, desinstala-a, reinstala-a e abre o mesmo caso, e procura no disco e nas ligações o que lá não devia estar.
6. Prova uma perda de energia, noutro Windows descartável. O teste para a meio de uma importação de 3 GB e diz quando se tira a energia. Tira-a mesmo: desligar pelo Windows não serve. Numa máquina virtual, usa a opção que corta a energia.

   ```powershell
   scripts/test-journey.ps1 -Installer <instalador> -PowerCut
   # tirar a energia, ligar outra vez, entrar com a mesma conta do Windows
   scripts/test-journey.ps1 -Resume
   ```

   No fim, o teste diz se o corte apanhou a importação a meio. Se não apanhou, repete e tira a energia mais cedo.
7. Repete o passo 5 num Windows 11 x64 limpo e sem placa de rede. Se falhar logo no primeiro ecrã, com «Estava:» vazio e a aplicação à vista, foi o WebView2 que não entregou o texto à acessibilidade (visto uma vez em 13 arranques): repete a partir de um Windows limpo.

8. Instala uma licença de teste, passada para essa instalação, como se explica abaixo. Uma chave pública mal copiada só se nota aqui.

## Passar uma licença

1. O cliente abre a aplicação como administrador ou responsável de laboratório, abre «Licença», no fundo do ecrã, e envia o identificador da instalação, por exemplo `1A2B-3C4D-5E6F-7A8B-9C0D`.
2. Na tua máquina, com a chave privada das licenças:

   ```bash
   cargo run --release -p components -- licenca <chave> <identificador> <AAAA-MM-DD> <ficheiro> "<nome do cliente>"
   ```

   O dia é o último em que serve, até à meia-noite UTC (duas da manhã em Moçambique).
3. Envia o ficheiro. O cliente escolhe «Instalar licença…». Não é preciso Internet.

- Cada licença serve numa instalação. Um computador novo, ou uma instalação refeita, tem outro identificador e precisa de outra.
- Para renovar, passa outra com o novo dia. Pode instalar-se antes de a anterior acabar, e substitui-a.
- Uma licença passada não se anula à distância: vale até ao último dia.
- Se o relógio do cliente esteve adiantado, a aplicação conta a partir dessa hora e mostra-a no ecrã. Para voltar a funcionar, a licença tem de acabar depois dela. Fica assim válida até esse dia, mesmo com o relógio já certo.

## macOS e Linux

O mesmo comando, `node scripts/build-installer.mjs`, no próprio sistema, só com `FORENSIGHT_COMPONENT_KEY_FILE` e `FORENSIGHT_LICENCE_KEY`. O nome do ficheiro diz para que processador é: o do computador onde se fez.

| | macOS | Linux |
|---|---|---|
| Ficheiro | `.dmg`: arrasta-se a aplicação para Aplicações | `.deb`: `sudo apt install ./<ficheiro>` |
| Sistema | macOS 13.3 ou mais recente | Ubuntu 22.04, Debian 12 ou mais recentes. Faz-se no mais antigo que se quer servir |
| Assinatura | ad hoc, sem certificado da Apple nem notarização | nenhuma: confira o SHA-256 |
| Chaves | Porta-chaves | um Secret Service, como o `gnome-keyring` |
| Dados | `~/Library/Application Support/mz.forensight.desktop` | `~/.local/share/mz.forensight.desktop` |

- **macOS, a primeira vez:** se a imagem veio da Internet, o macOS recusa abrir a aplicação. Definições do Sistema › Privacidade e segurança › «Abrir mesmo assim».
- **macOS, ao mudar de versão:** sem um certificado, cada versão é outro programa para o Porta-chaves, que volta a pedir autorização para dar as chaves.
- **Linux:** o pacote recomenda o `gnome-keyring`, o `usbmuxd` (iPhone) e as regras de USB do Android. Com `--no-install-recommends` faltam.
- Desinstalar não apaga os casos nem as contas.
- `scripts/test-installer.sh <instalador>` instala, arranca, adultera o broker, repara e desinstala, em macOS e Linux descartáveis.

**Falta para os distribuir:** a certificação da 0.4 (DF-014); em macOS, um certificado Developer ID da Apple, a notarização e o *hardened runtime*, que ainda não se experimentou com o Wasmtime; um telefone verdadeiro em Linux.

## O que o instalador de Windows faz

- Instala em `Program Files`, onde só um administrador escreve, recusa qualquer outra pasta, e leva o WebView2: não precisa de rede.
- Instala por cima de uma versão anterior e conserva os dados. Se o programa estiver aberto, pede para o fechar; em modo silencioso, fecha-o.
- Não instala uma versão mais antiga por cima. No ecrã, quem instala ainda pode desinstalar primeiro a mais recente: os dados ficam, mas a versão antiga pode não os abrir.
- Desinstalar **nunca apaga** os casos nem as contas, que ficam em `%LOCALAPPDATA%\mz.forensight.desktop`, mesmo que se escolha apagar os dados da aplicação. Quem quiser apagá-los fá-lo à mão.
- Junto ao programa ficam o `forensight-verify.exe`, o manifesto de componentes e os SBOM.
