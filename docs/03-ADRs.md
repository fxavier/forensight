# Architecture Decision Records

## ADR-001 — Desktop standalone, offline-first

**Status:** Accepted  
**Decision:** Product ships as a standalone desktop application; no cloud dependency.  
**Context:** Evidence is sensitive and some laboratories operate air-gapped.  
**Consequences:** Local lifecycle, backup, key recovery, updates and access control become product responsibilities. Enterprise server mode is not part of this baseline.

## ADR-002 — Cross-platform targets

**Status:** Accepted  
**Decision:** Windows, macOS and Linux are product targets.  
**Consequences:** Platform-specific USB, signing, packaging and secure-storage adapters are required. Release support is determined by an explicit OS/version/architecture matrix; “all OS” does not mean every distribution or hardware combination is guaranteed.
**Amended 2026-12-23:** targets unchanged; certification order in ADR-019.  

## ADR-003 — Tauri 2 + React + TypeScript

**Status:** Accepted  
**Decision:** Tauri 2 shell with React/TypeScript UI.  
**Rationale:** Native desktop integration with a web UI and Rust host.  
**Consequences:** Strict Tauri capability allowlists, CSP, no arbitrary frontend filesystem access, and command-level authorization are mandatory.

## ADR-004 — Hybrid backend: Java control plane + Rust device plane

**Status:** Superseded by ADR-013 (2026-12-23)  
**Decision:** Java 21/Spring Boot Modular Monolith owns case/workflow/business APIs; Rust owns USB, device providers, acquisition and evidence ingestion.  
**Rationale:** Reuse mature Java application engineering while keeping hardware-facing and binary-intensive operations in Rust.  
**Consequences:** Versioned IPC contract, process supervision, crash recovery and compatibility tests are required. Avoid duplicating domain rules in both languages.

## ADR-005 — Local process IPC, no public network API

**Status:** Accepted; Java references superseded by ADR-013  
**Decision:** Tauri host supervises Java service; Java launches Rust workers. Use authenticated local IPC with versioned JSON-RPC/NDJSON over inherited stdin/stdout pipes for worker processes. Logs go to stderr. Do not expose a listening TCP port in the MVP.  
**Rationale:** Reduces attack surface and port collision/CSRF risks.  
**Consequences:** Protocol framing, request IDs, backpressure, cancellation, process death and stdout purity must be rigorously tested. If future external integrations require HTTP, add a separately reviewed loopback-only API.
**Amended 2026-12-23:** processes are app, broker and workers (ADR-013, ADR-014). NDJSON between app and broker; length-prefixed binary frames between broker and workers. No HTTP contract is maintained. ADB transport in ADR-016.  

## ADR-006 — SQLite metadata + encrypted filesystem vault

**Status:** Accepted  
**Decision:** SQLite is the local transactional metadata store; evidence is stored as immutable content-addressed objects in an encrypted vault.  
**Rationale:** Zero external service dependency and standalone operation.  
**Consequences:** Implement atomic writes, WAL policy, integrity checks, backup/restore and migration tests. Do not store large binary evidence as SQLite BLOBs.
**Amended 2026-12-23:** one encrypted database per case plus `app.db`. Vault object names are random IDs, not content hashes: a hash in the name reveals known files without decryption, and deduplication across cases would prevent per-case cryptographic erasure.  

## ADR-007 — Encryption strategy

**Status:** Accepted  
**Decision:** Prefer an OS-encrypted volume/container for evidence and application-managed envelope encryption for vault objects where feasible. Protect wrapping keys with OS key stores (DPAPI/CNG, macOS Keychain, Linux Secret Service); use AES-256-GCM with unique nonce per object/key.  
**Consequences:** Define recovery and key-loss policy before production. Do not invent a universal cross-platform secure enclave abstraction. Do not claim encryption at rest if the key is stored beside ciphertext without OS protection.
**Amended 2026-12-23:** application-managed encryption is mandatory, not "where feasible". Keys are hierarchical per case and wrapped per member. Objects use segmented AEAD (STREAM over AES-256-GCM). Recovery in ADR-015.  

## ADR-008 — Android before iOS

**Status:** Accepted  
**Decision:** Implement Android authorized acquisition first; keep provider abstraction ready for iOS.  
**Consequences:** iOS starts only after Android pipeline, evidence model and custody controls are stable. Pairing/backups/services are the initial supported scope.

## ADR-009 — No bypass or exploit acquisition in MVP

**Status:** Accepted  
**Decision:** No lock bypass, exploit chain, stealth installation, privilege escalation or security-control circumvention.  
**Rationale:** Safety, legality, reproducibility and scope control.  
**Consequences:** Capability reporting must clearly state unsupported/permission denied/not available; never imply universal access.

## ADR-010 — Immutable evidence and append-only custody

**Status:** Accepted  
**Decision:** Original acquired objects are immutable; every transfer, verification, processing action and export creates custody/audit records.  
**Consequences:** Derived artefacts are separate objects linked to source evidence. Custody events are hash-chained and periodically signed.
**Amended 2026-12-23:** chain per case with gapless sequence, RFC 8785 canonical JSON and mandatory external checkpoints. A chain without an external checkpoint does not detect removal of its last events.  

## ADR-011 — Parsers are untrusted-code boundaries

**Status:** Accepted  
**Decision:** Parse imported/acquired data in isolated worker processes with resource limits and read-only access to originals.  
**Consequences:** Parser manifests, version pinning, fuzzing, timeouts and crash containment are required.
**Amended 2026-12-23:** parsers are WebAssembly modules in Wasmtime, without WASI, inside a separate process. Validated in spike 001.  

## ADR-012 — No microservices / no Kubernetes

**Status:** Accepted; Java references superseded by ADR-013  
**Decision:** Java backend remains a Modular Monolith; Rust runtime and processing workers are local child processes, not independently deployed network services.  
**Consequences:** Internal module boundaries and contracts are enforced in CI. Do not add Kafka, Redis, Kubernetes or a server database to standalone MVP without a documented ADR.
**Amended 2026-12-23:** the backend is a modular Rust workspace. Module boundaries are crates and are enforced in CI.  

## ADR-013 — Rust em todo o backend local

**Status:** Accepted (2026-12-23). Validado pelo spike 001, incluindo Windows Server x64.
**Decisor:** Xavier Francisco Nhagumbe
**Substitui:** ADR-004. Altera as referências a Java nos ADR-005 e ADR-012.

**Contexto.** O ADR-004 dividia o backend entre Java (domínio) e Rust (dispositivo e evidência). O primeiro cliente é a polícia, em Moçambique. O produto é uma aplicação desktop offline que lê ficheiros controlados pelo investigado.

**Decisão.** Todo o backend local é escrito em Rust: domínio, custódia, vault, aquisição e parsing. A interface mantém-se em Tauri + React. Não há JVM. Python fica fora do MVP. Regras associadas:
- `forbid(unsafe_code)` por omissão. `unsafe` só em crates de fronteira com o SO, com justificação por bloco.
- Parsers de dados adquiridos correm em WebAssembly (Wasmtime, linha LTS), sem WASI, com limites de memória, instruções e tempo.
- O domínio não depende de Tauri, SQLite nem USB, para poder ser testado e, se necessário, reescrito isoladamente.

**Razões.**
1. Controlo de memória previsível, acesso de baixo nível e parsing seguro de binários, sem GC nem JNI/FFM.
2. Um só runtime: desaparecem o IPC entre Java e Rust, a supervisão da JVM e a sua distribuição assinada por plataforma.
3. Chaves e custódia ficam num só modelo de processos, com menor superfície de ataque.

**Precisões, para não justificar a decisão com o que ela não dá.**
- Na opção Java, o parsing também seria em Rust. O que esta decisão muda de facto é o domínio e a eliminação de um runtime: pesa sobretudo a razão 2.
- Continua a haver FFI para USB, keystore do SO e SQLite cifrado. Deixa de haver a da JVM.
- Rust seguro não evita erros de lógica nem negação de serviço. O spike encontrou ambos.

**Alternativa rejeitada: control plane em Java + Spring Boot, com Rust para dispositivo e evidência.**
- A favor: domínio na stack em que a equipa tem mais experiência; ecossistema maduro para migrações, relatórios e assinatura de documentos.
- Contra: dois runtimes, contrato IPC interno versionado, instalador maior, arranque mais lento e benefício reduzido do Spring numa aplicação sem HTTP.
- Não foi medida: foi rejeitada por decisão, sem spike comparativo.

**Evidência.** Spike 001, `spikes/001-sqlite-wal-hostil/`. Critérios congelados antes do código, SHA-256 `bafad1aab8c92bdb49b1f380f1a0c3d98a7dd8e78c57061c3698d6f5ff75bf07`. Resultado: **aprovado**.
- 79 321 linhas iguais às do SQLite oficial, em 49 bases, com WAL.
- 2,03 milhões de entradas mutadas sem falhas, com a versão corrigida.
- 1 GiB lido do vault cifrado, na sandbox, a 60–80 MiB/s com 30 MiB de RAM.
- Os mesmos testes passam em Linux, macOS (Intel) e Windows Server x64.

O spike valida a viabilidade do Rust no caso mais arriscado. Não demonstra que o Rust é melhor do que o Java para o domínio.

**Consequências.**
- O domínio (casos, permissões, relatórios) passa a ser escrito fora da stack principal da equipa. É o maior custo e o principal risco de prazo.
- Spring Modulith, Flyway e Spring Security deixam de estar disponíveis: fronteiras de módulos por crates, migrações e autorização passam a ser responsabilidade do projeto.
- O PRD, C4, ERD, monorepo, contratos, segurança, plano de testes e backlog foram atualizados na baseline 2.0.

**Condições que reabrem a decisão.** Basta uma. Só reabrem o **control plane**; vault, aquisição e parsers ficam em Rust em qualquer caso.
1. **Windows:** a C10 falha em Windows real por causa da stack Rust e não há correção em 10 dias úteis.
2. **Prazo:** a fatia 0.1 ultrapassa 1,5× a estimativa registada antes de começar, e mais de metade do desvio está em código de domínio.
3. **Ecossistema:** um requisito obrigatório do cliente, como assinatura qualificada de relatórios, não tem biblioteca Rust mantida nem pode ser isolado num processo auxiliar.
4. **Natureza do produto:** passa a existir um servidor central multiutilizador, o que também revê o ADR-001.
5. **Continuidade:** à data da 1.0 não há uma segunda pessoa capaz de rever e manter o código Rust.

Não reabrem a decisão: preferência pessoal, comparações genéricas de desempenho ou uma biblioteca Java mais cómoda.

**Revisão:** no fim da fatia 0.1, com as condições 1 a 3 verificadas por escrito.

## ADR-014 — Processos: aplicação, broker e workers

**Status:** Accepted (2026-12-23)

**Contexto.** A baseline não dizia quem detinha as chaves do vault nem como chegavam a quem lê e escreve.
**Decisão.** O núcleo de domínio corre no processo da aplicação Tauri, em crates sem dependência de Tauri. Um broker separado é o único com chaves do vault e acesso aos ficheiros. Aquisição e parsing correm em processos próprios, sem chaves.
**Alternativas.** Tudo num processo: mais simples, mas um defeito na webview ou num parser alcança as chaves. Domínio num terceiro processo: mais isolamento, à custa de mais um protocolo e ciclo de vida, sem ameaça que o justifique agora.
**Consequências.** Um protocolo interno a manter e testar. Não protege contra malware na mesma conta do SO.

## ADR-015 — Recuperação de chaves

**Status:** Accepted (2026-12-23)

**Contexto.** Perder o perfil do SO ou a máquina significaria perder a evidência.
**Decisão.** Cada chave de caso é também cifrada para uma chave pública de recuperação. A privada é gerada no bootstrap, sai da máquina e tem de ser testada antes do primeiro caso.
**Alternativas.** Só keystore do SO: perda definitiva. Partilha M-de-N: melhor separação de poderes, com mais complexidade operacional; fica para evolução.
**Consequências.** Quem detém a chave de recuperação consegue ler todos os casos. O cliente tem de nomear o responsável e guardá-la fisicamente.
**Amended 2026-12-23:** a chave de recuperação deixa de ser gerada no bootstrap. É gerada e testada por um responsável de laboratório com chave verificada, antes do primeiro caso. A instalação pode ser feita só pelo administrador, que de outro modo ficaria com uma chave que abre todos os casos (ADR-021).

## ADR-016 — Transporte ADB

**Status:** Accepted (2026-12-23), condicionado ao spike 002

**Contexto.** O servidor `adb` oficial escuta na porta TCP 5037, o que contradiz o ADR-005 e permite a outros processos locais comandar o dispositivo.
**Decisão.** Falar ADB diretamente por USB em Rust, avaliando a crate [`adb_client`](https://github.com/cocool97/adb_client).
**Alternativa.** Binário oficial com exceção documentada à regra de portas, se o spike falhar em drivers Windows ou fabricantes relevantes.
**Consequências.** O produto assume a compatibilidade do protocolo. A chave ADB é própria e guardada pelo broker.
**Evidência.** Spike 002, `spikes/002-adb-usb/`. Critérios congelados em 2026-12-26, antes do código, SHA-256 `7ab7863094cdcfd9b1ab21be32a6ea22d28622d63c64049695ba06a76db8d830`. Em 2026-12-27, aprovado com pendentes: C1 a C8 e C10 passaram com um Galaxy A51, em macOS e num Windows 11 em máquina virtual, menos o corte do cabo (C5), que só se fez em macOS; faltam o C5 em Windows, mais dois fabricantes e um Windows real (`RESULTADOS.md`). A `adb_client` foi avaliada e posta de lado; o cliente é próprio, sobre a `nusb`.

## ADR-017 — Agente Android visível

**Status:** Accepted (2026-12-23): não incluir no MVP

**Contexto.** Uma aplicação instalada com consentimento e removida no fim aumentaria o acesso a SMS, chamadas e contactos. O ADR-009 só proíbe instalação furtiva.
**Decisão.** Não incluir na 0.2. Decidir com dados do laboratório sobre o que o ADB consegue sem agente.
**Razões.** Altera o dispositivo e aumenta o âmbito do MVP.

## ADR-018 — Modelo temporal

**Status:** Accepted (2026-12-23)

**Contexto.** A timeline depende do relógio do dispositivo, que pode estar errado ou ter sido alterado.
**Decisão.** Registar hora do dispositivo e da workstation no início e no fim da sessão, com incerteza. Cada artefacto guarda valor bruto, UTC calculado, origem do timezone e precisão. A correção é uma opção de visualização, sempre assinalada.
**Consequências.** Sem dispositivo ligado, como numa importação, o desvio é desconhecido e é apresentado como tal.

## ADR-019 — Plataforma certificada inicial

**Status:** Accepted (2026-12-23)

**Contexto.** Certificar três sistemas em paralelo multiplica drivers, assinatura, keystore e laboratório.
**Proposta.** Certificar apenas Windows 10/11 x64 até à 0.3. macOS e Linux compilam na CI desde o início e são certificados na 0.4.
**Pressuposto a confirmar.** O cliente usa workstations Windows.
**Confirmado em 2026-12-23** por Xavier: Windows 10 e 11 de 64 bits, com pelo menos 16 GB de RAM e 1 TB de disco.  
**Amended 2026-12-24:** por decisão de Xavier, até à 0.3 certifica-se só o Windows 11 x64. O Windows 10 deixa de ser uma plataforma suportada: não se testa, e nada se afirma sobre ele. O instalador não ganha uma verificação que o recuse. Uma máquina do cliente com Windows 10 tem de passar a Windows 11 antes de usar o produto. Os requisitos de RAM e de disco não mudam.

## ADR-020 — O sistema não aplica leis

**Status:** Accepted (2026-12-23)
**Decisor:** Xavier Francisco Nhagumbe

**Contexto.** A baseline 2.0 propunha bases legais tipificadas, prazos, apreciação judicial e um perfil de jurisdição versionado.
**Decisão.** O ForenSight limita-se a extrair dados, analisá-los e criar relatórios. Interpretar e aplicar a lei cabe às pessoas. O sistema não valida autorizações, não controla prazos e não bloqueia ações por motivos legais.
**Mantém-se,** por razões técnicas: operador identificado, plano aprovado, custódia, integridade e registo opcional, em texto livre, da finalidade e da referência da autorização.
**Alternativa rejeitada.** Perfil de jurisdição com regras e prazos: acoplava o produto a leis locais em mudança e aumentava o âmbito do MVP.
**Consequências.** Produto mais simples e independente do país. O cumprimento legal depende inteiramente do procedimento do cliente: o sistema não avisa quando um prazo ou uma formalidade falha. O ADR-009 mantém-se: não há bypass nem exploits.

## ADR-021 — Acesso aos casos

**Status:** Accepted (2026-12-23)

**Contexto.** O acesso a um caso depende de possuir a sua chave, e o administrador não a tem. Faltava definir o que acontece quando alguém perde a palavra-passe e como impedir que a reposição de uma conta dê acesso indevido. A chave offline do ADR-015 abre todos os casos e não deve servir para incidentes banais.

**Decisão.**
- Quando alguém perde a palavra-passe, o administrador repõe a mesma conta. O identificador do utilizador mantém-se e nunca é reutilizado.
- A reposição revoga a chave atual, termina as sessões abertas e emite uma palavra-passe temporária aleatória, de uso único e com validade de 24 horas.
- No primeiro login, a pessoa é obrigada a definir uma palavra-passe nova. Até lá, a aplicação não permite mais nenhuma operação. A mesma regra aplica-se às contas criadas de raiz.
- O novo par de chaves só é gerado depois dessa mudança, e a chave privada fica protegida pela palavra-passe definitiva. A reposição não dá acesso a nenhum caso.
- As chaves são versionadas por utilizador. As versões públicas anteriores são conservadas, marcadas como revogadas, para preservar a auditoria.
- Uma chave nova só recebe casos depois de verificada presencialmente, com a pessoa autenticada, por quem não criou nem repôs a conta.
- Cada caso tem pelo menos dois membros, um deles responsável de laboratório, escolhidos por quem o cria.
- Só um responsável *inclui* membros novos. Qualquer membro *restaura* quem já consta como membro, cifrando a chave do caso para a nova chave verificada e removendo a cópia cifrada para a anterior.
- Reposição, primeiro login, geração, revogação e verificação de chaves, inclusão e restauro ficam registados na auditoria, com o utilizador e a versão da chave.
- `app.db` guarda apenas um número de caso neutro; a referência fica em `case.db`.

**Alternativas.**
- Reposição do acesso pelo administrador: cómoda, mas dá-lhe acesso ao conteúdo.
- Conta nova em substituição da anterior: separa as chaves por conta, mas divide a identidade da pessoa na cadeia de custódia e obriga a manter uma ligação entre contas.
- Gerar as chaves no momento da reposição: mais simples, mas ficariam protegidas por uma palavra-passe que o administrador conhece.
- Chave offline para todas as reposições: simples, mas tira do cofre a chave mais poderosa por rotina.
- Inclusão automática de todos os responsáveis: nenhum caso ficaria reservado perante eles.
- Confirmação do código em cada inclusão: mais rigorosa, mas impede incluir quem está ausente.

**Consequências.**
- A instalação pode ser feita por uma só pessoa. O primeiro caso só pode ser criado quando os seus dois membros tiverem chaves verificadas, por alguém que não criou as contas.
- Quem perde a palavra-passe fica sem acesso aos casos até outro membro o restaurar em cada um.
- O administrador pode interromper o acesso de alguém ao repor a conta, mas não ganha acesso aos casos, e a reposição fica registada.
- Se o administrador usar a palavra-passe temporária primeiro, a pessoa não consegue entrar e o abuso é detetado. A chave gerada não recebe casos sem verificação presencial.
- Se o único outro membro de um caso tiver reposto a conta, a verificação exige uma terceira pessoa.
- Revogar a chave não anula cópias antigas. Se houver suspeita de compromisso, e não apenas esquecimento, é necessário trocar também a chave de cada caso afetado.
- `app.db` continua a revelar que um caso existe, quem são os membros e o histórico de chaves de cada um.
- Se todos os membros de um caso perderem o acesso, resta a chave offline.
- Não protege contra um administrador que altere o programa ou instale malware.

## ADR-022 — Leitura dos ficheiros de uma importação

**Status:** Accepted (2026-12-23)

**Contexto.** Os contratos iniciam a importação no broker (`ingest.start`), mas a arquitetura só prevê um worker para aquisição. Os ficheiros importados são sempre hostis (`02-C4.md`). Se o broker os abrisse, o processo que guarda as chaves passaria a percorrer pastas e a abrir ficheiros escolhidos por terceiros. O grant exige também um `providerId`, que não estava definido para importações.

**Decisão.**
- Um worker de aquisição, sem chaves e com um processo por sessão, abre e lê os ficheiros de origem. A importação é mais um provider desse worker.
- O worker recebe do broker o grant e o plano. O plano contém os caminhos absolutos que o operador escolheu no diálogo nativo da aplicação. A interface só conhece uma referência opaca.
- O worker envia ao broker os bytes de cada ficheiro e o resultado de cada item, pelos frames já definidos. O broker calcula o hash, cifra e sela.
- O worker rejeita links simbólicos e tudo o que não seja ficheiro ou pasta normal, e regista o motivo.
- O `providerId` das importações é `import.local`, reservado. O `deviceRef` fica ausente. O schema do grant não muda.

**Alternativas.**
- O broker lê os ficheiros: menos um processo, mas expõe as chaves a dados hostis e a sistemas de ficheiros externos.
- A aplicação lê e envia os bytes ao broker: mantém as chaves isoladas, mas a evidência passaria pelo processo da webview e pelo canal NDJSON, limitado a 1 MiB por linha e proibido de transportar evidência.
- `providerId` opcional no grant: evita um valor reservado, mas cria dois casos a validar.

**Consequências.**
- O modo `acquire` e a sua supervisão são feitos na DF-007, e não só na DF-010, incluindo Job Objects em Windows. A DF-010 reutiliza-os.
- A `PROC-003` passa a poder ser provada com um worker verdadeiro na fatia 0.1.
- O worker corre com a conta do operador: lê o que ele pode ler. A separação protege as chaves; não limita o acesso aos ficheiros.

## ADR-023 — Quem pode verificar chaves

**Status:** Accepted (2026-12-24)

**Contexto.** O ADR-021 impede quem criou ou repôs uma conta de verificar a sua chave, para que um administrador não possa entrar no lugar de outra pessoa. Mas o sistema só conhece contas, não pessoas: um administrador pode criar uma segunda conta para si e verificar com ela.

**Decisão.**
- Não pode verificar uma chave ninguém da cadeia que criou ou repôs a conta: quem a criou, quem criou a conta dessa pessoa, e assim por diante.
- Quem verifica tem de ter a própria chave verificada, exceto se não houver outra conta ativa, com chave verificada e fora dessa cadeia, que o possa fazer.
- Repor uma conta junta quem a repôs a essa cadeia, e nunca tira ninguém. Senão, quem a criou passava a poder verificar a chave nova assim que outro administrador a repusesse.
- Um administrador com a chave verificada não pode mudar de perfil. Senão, promovia-se a responsável de laboratório através de outra conta sua, e gerava a chave de recuperação. Se outro administrador lhe repuser a conta, já pode: a chave nova tem de ser verificada outra vez, por alguém fora da cadeia, tal como numa conta nova.
- A lista de utilizadores mostra a todos quem verificou cada chave, com o nome de utilizador, e quando.
- Aceita-se o que resta. Enquanto a exceção se aplicar, um administrador que controle várias contas pode verificar chaves sozinho. Isso acontece:
  - no início, antes de haver uma pessoa verificada;
  - mais tarde, se só tiverem a chave verificada pessoas da cadeia que criou a conta;
  - se forem desativadas ou repostas todas as contas verificadas que o podiam fazer.
- **Isto pode chegar aos casos que já existem.** Um administrador repõe a conta de um membro, entra com a palavra-passe temporária e verifica a chave nova com outra conta sua. Falta-lhe um membro que ainda abra o caso e lhe restaure o acesso, mas essa pessoa pode ser enganada, porque a conta reposta mantém o nome do colega. A exceção pode aplicar-se mesmo que essa pessoa esteja verificada, se ela pertencer à cadeia da conta reposta. A defesa é o contacto em pessoa: o ecrã pede a quem restaura que confirme com o colega que foi ele que pediu a reposição, e que veja quem verificou a chave.
- Também resta o engano: uma pessoa verificada pode confirmar, de boa-fé, uma segunda conta de um administrador. O programa não sabe que duas contas são da mesma pessoa.
- Uma conta falsa verificada nessas condições continua verificada e pode verificar outras. Tudo fica na auditoria e à vista na lista.

**Alternativas.**
- Exigir sempre um verificador verificado: mais simples, mas ninguém poderia verificar a primeira chave.
- Fixar na instalação duas pessoas de confiança: fecha a falha, mas impede a instalação por uma só pessoa, que o ADR-021 permite.
- Manter só a regra do ADR-021: a proteção que ele descreve não existiria.

**Consequências.**
- A ordem importa: nas instalações novas, o responsável de laboratório e outra pessoa devem verificar-se logo um ao outro, e confirmar os nomes na lista.
- Dar o perfil de administrador a alguém com a chave verificada não se desfaz sozinho: para voltar a outro perfil, outro administrador tem de lhe repor a conta, ou criar-lhe uma nova. O ecrã avisa.
- A primeira conta está na cadeia de todas as outras e por isso não verifica nenhuma. Numa equipa pequena, deve ser ela a criar todas as contas: se a segunda pessoa criar a da terceira, só uma quarta a pode verificar.
- Se a única pessoa verificada que pode verificar uma chave estiver ausente, espera-se por ela, repõe-se a sua conta, ou desativa-se, o que hoje não se pode desfazer.
- Cada administrador que repõe contas deixa de as poder verificar, para sempre. Numa equipa pequena, convém que seja sempre o mesmo a repor. Quem repuser a primeira conta entra na cadeia de todas as que ela criou, e deixa também de as poder verificar.
- A regra é mais restritiva do que o ADR-021 e não o contradiz. O código aplica-a em `verify_key` (a cadeia e o verificador verificado) e em `set_user_role`.

## ADR-024 — Licença e período experimental

**Status:** Accepted (2026-12-26). Aceite por Xavier.

**Contexto.** O cliente paga uma licença anual. O produto não tem Internet, e guarda provas que não podem ficar reféns de um pagamento.

**Decisão.**
- Sem licença, tudo funciona durante 30 dias, contados da criação da primeira conta. Depois é precisa uma licença anual.
- Sem licença válida não se criam casos, importações nem extrações. Abrir, verificar, analisar o que já foi importado, recuperar com a chave offline e exportar continua sempre possível.
- A licença é um ficheiro assinado com Ed25519, com o nome do cliente, o identificador da instalação e a validade. A aplicação traz a chave pública e verifica-a sem Internet. A chave privada fica com Xavier e não é a do manifesto de componentes.
- O prazo usa a hora mais tardia que a aplicação já viu, guardada na `app.db`. Atrasar o relógio não o prolonga.
- O ecrã avisa nos últimos 30 dias. Uma extração já começada acaba, mesmo que o prazo termine a meio.

**Alternativas.**
- Ativação pela Internet: contradiz o funcionamento offline.
- Bloquear tudo no fim do prazo: impediria o acesso a provas.
- Licença sem ligação à instalação: mais simples, mas uma só serviria para qualquer número de computadores.

**Consequências.**
- Um computador novo precisa de uma licença nova para esse identificador.
- Quem apagar os dados da aplicação recomeça os 30 dias, e perde as contas. Quem controlar o computador consegue contornar a licença: protege contra o descuido, não contra a fraude.

## ADR-025 — Ver imagens, vídeos e áudio

**Status:** Accepted (2026-12-26). Aceite por Xavier.

**Contexto.** A DF-012 pede as conversas com as imagens, os vídeos e o áudio à vista. Esses ficheiros são hostis (ADR-011): um deles pode ser feito para atacar quem o abre. A janela não tem chaves do cofre (ADR-014), mas mostra o caso aberto e pode pedir comandos em nome da pessoa.

**Decisão.**
- **As imagens nunca chegam à janela como vieram.** Um módulo WebAssembly, num processo sem chaves, converte-as em pontos de cor. O broker confirma as medidas e faz com eles um JPEG novo, reduzido, que é o que se mostra. Não leva nenhum byte do original, nem metadados.
- O processo que converte serve para várias imagens do mesmo caso, uma de cada vez, porque compilar o módulo demora mais do que converter. Cada imagem tem memória nova. O processo acaba quando se pede uma imagem de outro caso, quando a sessão se bloqueia ou termina, e depois de qualquer falha.
- **Os vídeos e o áudio abrem na janela, tal como vieram, e só quando a pessoa carrega,** com um aviso de que isso é menos seguro. Não há como os converter com o mesmo isolamento. A janela recusa qualquer descarga: guardar um deles é exportar, com a sua permissão e a sua custódia.
- Nada fica no disco em claro: decifra-se só para a memória.
- As imagens começam escondidas, e mostram-se a pedido. Só se convertem as que estão perto de se ver. Pedi-las não conta como atividade: não adia o bloqueio automático.
- Ver não é um evento de custódia, tal como abrir uma conversa: não muda a evidência nem a tira do cofre.

**Alternativas.**
- Abrir tudo na janela: muito mais simples, mas qualquer imagem recebida pelo telefone passaria a poder atacar a janela só por se abrir a conversa.
- Não mostrar vídeo nem áudio: mais seguro, mas obrigava a exportar cada um para o ver noutro programa, sem isolamento nenhum.
- Converter o vídeo e o áudio: não se conhece um leitor em Rust que cubra os formatos dos telefones.

**Consequências.**
- Mostram-se JPEG, PNG, WebP, GIF e BMP. O HEIC do iPhone precisa de outro leitor, e por agora diz-se que não se mostra.
- Uma fotografia de 108 milhões de pontos converte-se, mas não se for um JPEG progressivo, que precisa de mais memória do que se dá: então diz-se que é grande de mais.
- Um ficheiro que conseguisse fugir ao Wasmtime, dentro do processo sem chaves, podia falsificar no ecrã as imagens seguintes do mesmo caso, até o processo acabar. Um processo por imagem não o permitia, mas cada uma demoraria mais um a dois segundos. A evidência selada, a verificação e o que se exporta não passam por ele.
- A cópia serve para ver, e não para medir nem comparar: é reduzida e comprimida outra vez.
- O vídeo e o áudio alteram a regra de `06-INTEGRATION-CONTRACTS.md` de que o conteúdo da evidência não passa por mensagens JSON: vão, aos pedaços e só a pedido, do broker para a aplicação.
- Um ficheiro de vídeo ou de áudio malicioso pode atacar a janela. O que ele alcança é o que a pessoa alcança com a sessão aberta, e não as chaves.

## ADR-026 — Extração de iPhone por backup

**Status:** Accepted (2026-12-26). Aceite por Xavier.

**Contexto.** A DF-015 pede a extração de um iPhone desbloqueado, só com emparelhamento, backups e serviços documentados. O produto já abre e analisa um backup, cifrado ou não (DF-011.5); falta fazê-lo. Quatro factos pesam na decisão:
- Num computador com Windows ou macOS, quem fala com o iPhone por USB é um serviço da Apple. No macOS vem com o sistema. No Windows instala-se com programas da Apple, e atende em `127.0.0.1:27015`.
- Um backup sem palavra-passe não traz as chamadas desde o iOS 13, segundo a Cellebrite e a ElcomSoft. Com palavra-passe, traz.
- Desde o iOS 16.1, o iPhone pede o código dele em cada backup.
- É o iPhone que decide que ficheiros envia: a lista só se conhece no fim, ao contrário do Android.

**Decisão.**
- **Transporte:** o worker de aquisição liga-se ao serviço da Apple da própria máquina. O produto não abre nenhuma porta: é cliente de uma que já existe. Se o serviço faltar, o ecrã diz o que instalar.
- **Protocolo:** a crate [`idevice`](https://github.com/jkcoxson/idevice) (MIT, só Rust), apenas com as partes do serviço USB e do backup. O emparelhamento é nosso: o dela usa a `rsa` 0.9, que tem o aviso RUSTSEC-2023-0071. A chave de emparelhamento é própria e guardada pelo broker, como a do ADB. O serviço da Apple não fica com ela.
- **Nada em claro no disco:** o backup não passa por uma pasta temporária legível. O que tiver de esperar fica cifrado com uma chave que só existe na memória, como já se faz com as cópias do WhatsApp.
- **Plano:** confirma-se «um backup completo deste iPhone», com o telefone, os relógios e o que se decidiu sobre a palavra-passe. Os ficheiros que vierem ficam ligados a esse item. Um backup que não chegue ao fim é `PARTIAL` e nunca se apresenta como completo.
- **Palavra-passe do backup:** é uma escolha de quem extrai, em cada extração, e nunca acontece por omissão.
  - Se o iPhone já tem uma, não se toca nela. O backup sai cifrado, e só se analisa com essa palavra-passe. O programa nunca a tenta adivinhar.
  - Se não tem, o ecrã explica que sem ela não saem as chamadas, e propõe pôr uma temporária. Quem extrai aceita ou recusa.
  - A temporária é gerada pelo programa, guarda-se cifrada em `case.db` **antes** de ser posta no telefone, e retira-se no fim. Se não se conseguir retirar, por exemplo porque o cabo saiu, o ecrã mostra-a e diz como a tirar.
  - Pôr e retirar ficam na custódia, com o resultado de cada um.

**Alternativas.**
- Falar diretamente por USB, como no Android: dispensava o serviço da Apple, mas no Windows obrigava a trocar o controlador do iPhone, e no macOS a disputá-lo ao sistema.
- Usar os programas da `libimobiledevice`: muito testados, mas são LGPL e em C, e escrevem o backup em claro numa pasta.
- Nunca mudar a palavra-passe: não altera nada no telefone, mas perde as chamadas de quase todos os iPhones.
- Mudá-la sempre: extrai mais, mas altera uma definição de um objeto apreendido sem que ninguém o tenha decidido.

**Consequências.**
- Cada computador com Windows precisa do programa da Apple, instalado uma vez e a partir de um ficheiro, porque pode não ter Internet. Falta confirmar qual das versões serve.
- Não saem as mensagens já apagadas do telefone, a não ser as que restem dentro das bases copiadas, nem o que as aplicações excluem do backup. Não há acesso ao sistema de ficheiros completo (ADR-009).
- Pôr a palavra-passe temporária é uma alteração no telefone, pequena e reversível, e a única que se faz de propósito. O iPhone pode pedir o código dele para a pôr e para a tirar.
- O iPhone passa a confiar neste computador, até alguém repor «Localização e privacidade» no telefone.
- Sem um iPhone real só se prova contra um simulado. O suporte de cada versão do iOS só se afirma depois de testado.

## ADR-027 — Análise própria de ficheiros, com o IPED só como referência

**Status:** Accepted (2026-12-28). Aceite por Xavier.

**Contexto.** O produto lê bases de dados, imagens e alguns formatos de texto, e escolhe o leitor pelo nome do ficheiro. Não diz o que os outros ficheiros são, não abre documentos nem arquivos, e um ficheiro com a extensão trocada passa despercebido. O IPED faz isto e muito mais, mas é GPL-3.0, corre em Java e foi feito sobretudo para discos de computador. Avaliou-se integrá-lo, criar um motor de análise à parte, ou alargar o que já existe.

**Decisão.**
- O IPED não é uma dependência, nem de compilação nem de execução. Serve de referência pela documentação pública, e de comparador em testes, corrido à parte.
- Ninguém abre o código-fonte dele para implementar algo aqui, agentes incluídos. Cada assinatura ou formato cita a especificação pública de onde veio.
- Não se cria um motor novo. Cada família de formatos é mais um parser em WebAssembly (ADR-011), com o caminho que as imagens já usam: muitos ficheiros num só trabalho, sem chaves no worker (ADR-014).
- O que a saída quer dizer decide-se em `crates/domain/processing`. Os resultados ficam na `case.db` cifrada, com o objeto, a versão e o hash do módulo, e nunca no cofre: podem refazer-se.
- O tipo de um ficheiro vem dos bytes. O nome só serve para dizer que não condiz, ou quando ainda ninguém leu os bytes.
- «Cifrado» só se diz com prova na estrutura do ficheiro. Entropia alta num formato desconhecido é «possível», e a falta de sinais nunca é «não cifrado».
- O conteúdo de um arquivo lista-se e lê-se, mas não se sela como evidência nova.
- O SHA-256 continua a ser o único hash que o produto calcula, também para comparar com listas de hashes conhecidos. O MD5 e o SHA-1 não se calculam: têm colisões conhecidas, e dois ficheiros diferentes podem ter o mesmo.
- Uma biblioteca externa entra se passar no `cargo deny`, for só Rust e correr dentro do WebAssembly. Outra coisa precisa de um ADR.

**Alternativas.**
- Integrar o IPED: muitas funcionalidades de uma vez, mas com dois motores, dois modelos de resultados, uma JVM (contra o ADR-013) e uma licença que condiciona a distribuição.
- Um motor à parte, em `crates/analysis/*`: nomes mais claros, mas duplicava os parsers, o `wasm-host` e os trabalhos que existem.
- Identificar os ficheiros no broker, ao selar: quase sem custo, mas punha o processo das chaves a interpretar bytes hostis (ADR-011, ADR-022).
- Bibliotecas nativas, como o Tesseract: mais maduras, mas fora do WebAssembly. O OCR decide-se depois do spike 003.

**Consequências.**
- Cada formato é trabalho nosso, com fuzzing e comparação com uma ferramenta independente. O produto não terá a cobertura do IPED, e não se diz que tem.
- Ler o princípio de um ficheiro custa até 1 MiB, porque o cofre autentica segmentos inteiros. Com muitos ficheiros demora, e só corre um trabalho de cada vez.
- Num backup cifrado de iPhone, o hash selado é o do ficheiro cifrado: ali não se encontram cópias nem hashes conhecidos.
- Uma lista que só tenha MD5 ou SHA-1 não serve: quem a tem precisa de a pedir em SHA-256.
- Carving de espaço livre, reconhecimento facial e nomes de entidades ficam fora (`12-NATIVE-ANALYSIS.md`, secção 6).
- Não substitui nenhum ADR. Mantém o ADR-011, o ADR-013, o ADR-014, o ADR-018, o ADR-022 e o ADR-025.

## ADR-028 — Texto em imagens (OCR)

**Status:** Proposed (2026-12-29). Espera pela decisão do Xavier, que também tem de confirmar os critérios do spike 003.

**Contexto.** A DF-017.7 pede o texto das imagens, para se poder procurar nele. O motor tem de correr no Wasmtime, sem WASI (ADR-011), sem rede, e só em Rust (ADR-027). O spike 003 mediu dois candidatos com o motor `rten`, em imagens sintéticas: o modelo por omissão do `ocrs`, e o PP-OCRv5 mobile para escrita latina. Os critérios foram congelados antes do código, por delegação do Xavier e por confirmar por ele: `spikes/003-ocr/CRITERIOS.md`, SHA-256 `f482ca45ed29013a3edc9e77072b2be5c3be85b0b37a91e98269d21086fb751c`.

**O que se mediu** (`spikes/003-ocr/RESULTADOS.md`).
- O modelo por omissão do `ocrs` não tem letras acentuadas no alfabeto. Está **reprovado**.
- O PP-OCRv5 latin lê bem o português: erra 0,6% dos caracteres em capturas, 0,1% em documentos e 0,4% em recibos, e acerta em todos os acentos dos dois primeiros grupos. Falha dois critérios, e por isso está também **reprovado**: demora demais (16 s de processador por captura e 34 s por documento, em mediana, quando o limite era 5 s), e o autor não diz de onde vieram os dados com que o treinou, nem com que licença.

**Decisão proposta.**
- **A DF-017.7 não começa.** Nenhum candidato passou, e os limites não se ajustam aos resultados.
- Se o Xavier a quiser, o ponto de partida é o `rten` com o PP-OCRv5 mobile, sem o `ocrs`. Antes, decide três coisas: que tempo aceita para um trabalho em segundo plano sobre imagens escolhidas (com critérios novos, escritos antes de medir); se um advogado aceita um modelo com dados de treino por declarar; e que imagens verdadeiras, com consentimento, se usam para confirmar.
- Fosse qual fosse o motor: a pedido, sobre imagens escolhidas, sem descarregar nada; o modelo dentro do executável, com o hash em cada resultado; o texto sempre como «leitura automática», com a confiança, e à parte do texto de documentos.

**Alternativas.**
- Tesseract: maduro, mas em C++ e fora do WebAssembly. Não estava instalado e não se mediu.
- Treinar um modelo com dados conhecidos, a partir do `ocrs-models`: resolve a licença e os acentos, mas é outro spike, e não resolve o tempo.
- Serviços de OCR na rede: proibidos pelo ADR-001.
- Não ter OCR: quem investiga continua a ver as imagens, uma a uma.

**Consequências.**
- O texto dentro das imagens continua sem se poder procurar, e o ecrã não o promete.
- O spike fica no repositório, com as imagens a poderem fazer-se outra vez, para medir outro modelo sem começar do princípio.
- Não se provou nada com imagens de telefones verdadeiros.
