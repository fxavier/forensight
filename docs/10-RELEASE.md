# Publicar uma versão

O instalador faz-se numa máquina Windows de quem publica. A CI faz outro, com uma chave e um certificado que deita fora, só para o testar: esse não se distribui.

## Uma vez

1. **Chave do manifesto de componentes.** Numa máquina de confiança:

   ```bash
   cargo run --release -p components -- nova-chave <ficheiro>
   ```

   - Guarda o ficheiro cifrado, fora do computador, com uma segunda cópia noutro local. Não a ponhas no repositório nem na CI.
   - Quem a tiver consegue fazer um serviço de evidência que a aplicação aceita.
   - Se a perderes, cria outra: a versão seguinte leva a chave pública nova. As versões instaladas continuam a funcionar.
   - Se for roubada, cria outra, publica uma versão nova e avisa quem usa as anteriores: não há forma de a revogar à distância.
2. **Certificado de assinatura de código**, de uma entidade reconhecida pelo Windows, instalado em `Cert:\CurrentUser\My`.
3. **Ferramentas:** as do `.claude/CLAUDE.md`, mais `cargo install cargo-cyclonedx --version 0.5.10 --locked`.

## Em cada versão

1. Muda a versão em `VERSION`, `Cargo.toml`, `package.json` e `apps/desktop/package.json`, corre `npm install --package-lock-only`, e espera pela CI verde.
2. Num checkout limpo desse commit, em PowerShell:

   ```powershell
   npm ci
   $env:FORENSIGHT_COMPONENT_KEY_FILE = '<ficheiro da chave>'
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

## O que o instalador faz

- Instala em `Program Files`, onde só um administrador escreve, recusa qualquer outra pasta, e leva o WebView2: não precisa de rede.
- Instala por cima de uma versão anterior e conserva os dados. Se o programa estiver aberto, pede para o fechar; em modo silencioso, fecha-o.
- Não instala uma versão mais antiga por cima. No ecrã, quem instala ainda pode desinstalar primeiro a mais recente: os dados ficam, mas a versão antiga pode não os abrir.
- Desinstalar **nunca apaga** os casos nem as contas, que ficam em `%LOCALAPPDATA%\mz.forensight.desktop`, mesmo que se escolha apagar os dados da aplicação. Quem quiser apagá-los fá-lo à mão.
- Junto ao programa ficam o `forensight-verify.exe`, o manifesto de componentes e os SBOM.
