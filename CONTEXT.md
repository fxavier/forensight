# ForenSight

Aquisição autorizada, preservação e análise forense de dispositivos móveis. Os nomes de entidades, estados e enumerações são os de `docs/04-ERD.md`; aqui só se define a linguagem à volta deles.

## Ingestão

**Importação** (*import*):
Entrada de evidência a partir de ficheiros já existentes, sem contacto com um dispositivo.
_Evitar_: aquisição de ficheiros, upload

**Aquisição** (*acquisition*):
Extração de dados diretamente de um dispositivo ligado.
_Evitar_: importação, extração

**Plano** (*plan*):
Lista congelada do que uma importação ou aquisição se propõe recolher.
_Evitar_: âmbito, seleção

**Aprovação** (*approval*):
Decisão de uma pessoa que permite executar o plano de uma aquisição. Uma importação não tem aprovação.
_Evitar_: confirmação, autorização

**Confirmação** (*confirmation*):
Ato do operador que permite executar o plano da sua própria importação, sem aprovação de terceiros.
_Evitar_: aprovação

**Anular** (*void*):
Marcar uma importação feita por engano, para que o seu conteúdo deixe de poder ser aberto ou exportado. Nada é apagado e pode ser revertido.
_Evitar_: apagar, excluir (reservado ao que fica fora de um relatório)

## Identificação de casos

**Número de caso** (*case number*):
Identificador neutro gerado pelo sistema, visível fora do caso.
_Evitar_: referência

**Referência** (*reference*):
Nome dado ao caso por quem o cria. Só os membros a veem.
_Evitar_: número de caso, número de processo

**Número de processo** (*process number*):
Número atribuído ao inquérito por uma entidade externa. Só os membros o veem.
_Evitar_: número de caso

## Autorização e acesso

**Autorização** (*authorisation*):
Ato legal externo ao sistema que permite examinar a evidência. O sistema só regista a sua referência; nunca a valida.
_Evitar_: usar para aprovação do plano, permissões ou ligação ADB

**Permissão** (*permission*):
O que o perfil e a pertença ao caso deixam um utilizador fazer.
_Evitar_: autorização

**Ligação ADB aceite**:
Consentimento dado no próprio telefone para comunicar com a workstation.
_Evitar_: ADB autorizado

**Membro** (*member*):
Utilizador que possui a chave de um caso e por isso o consegue abrir. O perfil, por si só, não torna ninguém membro.
_Evitar_: utilizador do caso

**Reposição de conta** (*account reset*):
Revogação da chave de um utilizador que perdeu a palavra-passe, para que defina outra e receba uma chave nova na mesma conta. Não devolve o acesso a nenhum caso.
_Evitar_: recuperação

**Chave verificada** (*verified key*):
Chave de um utilizador cujo código foi comparado presencialmente com o dono por outra pessoa, que não criou nem repôs a conta. Só uma chave verificada pode receber casos.
_Evitar_: conta aprovada

**Incluir** (*add*):
Dar acesso a um caso a quem não é membro. Só um responsável de laboratório o faz.
_Evitar_: restaurar

**Restaurar** (*restore*):
Devolver o acesso a quem continua a constar como membro, mas cuja conta foi reposta. Qualquer membro o pode fazer.
_Evitar_: incluir, recuperar

**Recuperação** (*recovery*):
Uso da chave offline para voltar a abrir um caso que mais ninguém consegue abrir.
_Evitar_: reposição

## Licença

**Instalação** (*installation*):
A aplicação num computador, com as suas contas. Tem um identificador próprio, que se envia para pedir a licença.
_Evitar_: máquina, dispositivo

**Período experimental** (*trial*):
Os 30 dias, contados da primeira conta, em que tudo funciona sem licença.

**Licença** (*licence*):
Ficheiro assinado que permite a uma instalação criar casos, importar e extrair até um certo dia. Nunca é precisa para abrir, verificar, analisar ou exportar o que já existe.
_Evitar_: ativação, subscrição

## Custódia

**Checkpoint**:
Declaração assinada do ponto em que está a cadeia de custódia de um caso. Enquanto não for ancorado, não prova nada contra quem controla a máquina.
_Evitar_: âncora

**Ancorar** (*anchor*):
Tirar um checkpoint da máquina e declarar onde ficou guardado. É uma declaração do utilizador, não um facto verificado pelo sistema.
_Evitar_: assinar, selar

**Selar** (*seal*):
Tornar um objeto de evidência imutável depois de confirmado o seu hash.
_Evitar_: ancorar, fechar
