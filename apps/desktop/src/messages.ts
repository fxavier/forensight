import type {
  ArtifactCounts,
  ArtifactKind,
  ArtifactNoteView,
  ArtifactView,
  ExportImport,
  ExportKind,
  ActivityKind,
  BreakKind,
  CaseStatus,
  CellView,
  ConversationView,
  CheckpointView,
  CommandErrorCode,
  CountsView,
  CustodyEntry,
  DeviceArea,
  DeviceAreaView,
  DeviceView,
  IphoneView,
  ImportItemView,
  ImportStatus,
  ImportView,
  ProblemView,
  MediaView,
  HashListView,
  ListedInView,
  Incomparable,
  IncidentView,
  JobView,
  KnownName,
  LinksView,
  LicenceStatus,
  Role,
  RowView,
  StorageState,
  TableView,
  VerificationView,
  VoidView,
  WarningView,
  ImageCountsView,
  ImageView,
  PlaceView,
  FoundRecordView,
  TimePrecision,
  SearchInput,
  ArchiveEntryView,
  DocumentState,
  SimilarImageView,
  SimilarView,
  TextPlaceView,
} from "./generated";
import type { Place } from "./menu";
import type { FoundFile } from "./records";
import type { Tone } from "./ui";

const retry = (seconds: number | null) => {
  if (seconds === null) return "Aguarde e tente de novo.";
  if (seconds === 1) return "Tente de novo dentro de 1 segundo.";
  return seconds <= 60
    ? `Tente de novo dentro de ${String(seconds)} segundos.`
    : `Tente de novo dentro de ${String(Math.ceil(seconds / 60))} minutos.`;
};

/** A `app.db` só abre onde foi criada: numa máquina nova só servem os casos. */
const fromElsewhere =
  "Se copiou a pasta de dados de outro computador, aqui só se aproveita a pasta «cases»: peça apoio para começar uma instalação nova com ela, e recupere os casos com a chave de recuperação.";
const keyUnavailable = `O sistema operativo não entregou a chave da base de dados. Nada foi apagado. Confirme que entrou no computador com o utilizador habitual, feche a aplicação e volte a abri-la. Se continuar, contacte o suporte e não apague a pasta de dados. ${fromElsewhere}`;
const inUse =
  "A aplicação já está aberta neste computador. Use a janela que já está aberta ou feche-a; esta continua sozinha.";
const unreadable = `A base de dados está danificada ou pertence a outra instalação. Nada foi apagado. Contacte o suporte e não apague a pasta de dados. ${fromElsewhere}`;
const newer =
  "A base de dados foi usada por uma versão mais recente da aplicação. Instale essa versão para continuar.";
const storageUnavailable =
  "Não foi possível usar a base de dados. Confirme que o disco tem espaço e permite escrita, feche a aplicação e volte a abri-la.";

/** Uma lista de hashes, com a versão se a tiver. */
const listName = ({ name, version }: ListedInView) => (version === null ? name : `${name} (${version})`);

/** O que entrou de uma lista e, sempre à vista, o que não entrou. */
const listCounts = (list: HashListView) => {
  const { hashes, invalid } = list;
  const refused = `. ${number.format(invalid)} ${invalid === 1 ? "linha não serviu" : "linhas não serviram"}`;
  return `${listName(list)}: ${number.format(hashes)} ${hashes === 1 ? "hash" : "hashes"}${invalid > 0 ? refused : ""}`;
};

const errors: Record<
  Exclude<CommandErrorCode, "THROTTLED">,
  string
> = {
  NOT_AUTHENTICATED: "A sessão terminou. Entre de novo.",
  SESSION_LOCKED: "A sessão está bloqueada. Escreva a palavra-passe.",
  SESSION_ACTIVE: "Já há uma sessão ativa. Termine-a primeiro.",
  REAUTHENTICATION_REQUIRED: "Confirme a palavra-passe para continuar.",
  PASSWORD_REQUIRED: "Defina primeiro a sua palavra-passe.",
  FORBIDDEN: "O seu perfil não permite esta operação.",
  INVALID_CREDENTIALS: "Utilizador ou palavra-passe errados.",
  ALREADY_INITIALISED: "A conta de administrador já existe. Entre com ela.",
  INVALID_USERNAME:
    "O nome de utilizador tem de ter 3 a 32 caracteres: letras sem acentos, algarismos, ponto, hífen ou sublinhado.",
  INVALID_DISPLAY_NAME: "Escreva o nome da pessoa, com 100 caracteres no máximo.",
  INVALID_PASSWORD:
    "A palavra-passe tem de ter pelo menos 12 caracteres e no máximo 256.",
  PASSWORD_REUSED:
    "Escolha uma palavra-passe diferente da temporária, que outra pessoa conhece.",
  USERNAME_TAKEN:
    "Já existe uma conta com este nome de utilizador, talvez desativada. Escolha outro.",
  OWN_ACCOUNT:
    "Não pode mudar o perfil, repor a palavra-passe nem desativar a sua própria conta. Peça a outro administrador.",
  ACCOUNT_CHANGED:
    "Esta conta está desativada ou mudou entretanto. Atualize a lista e tente de novo.",
  VERIFIED_ADMINISTRATOR:
    "Um administrador com a chave verificada não pode mudar de perfil. Se a pessoa precisar de outro, crie-lhe uma conta nova e desative esta, ou reponha-lhe a conta primeiro.",
  VERIFIER_NOT_ALLOWED:
    "Esta pessoa não pode verificar a chave: é o próprio dono, participou na criação ou na reposição da conta, ou ainda não tem a própria chave verificada. Peça a uma pessoa com a chave verificada. Se ninguém nessas condições a puder verificar, como numa instalação nova, serve qualquer pessoa que não tenha participado na criação nem na reposição da conta.",
  KEY_ALREADY_VERIFIED: "Esta chave já está verificada.",
  KEY_NOT_VERIFIED: "Primeiro, outra pessoa tem de verificar a sua chave.",
  RECOVERY_KEY_CHANGED:
    "O estado da chave de recuperação mudou entretanto. Saia e volte a entrar para o ver.",
  RECOVERY_CODE_WRONG:
    "O código não é o da chave de recuperação. Confirme cada letra e cada algarismo com a cópia guardada. Se está a recuperar um caso e o código está certo, o ficheiro de recuperação do caso pode ter sido alterado: volte a copiar a pasta do caso.",
  RECOVERY_KEY_MISSING:
    "Ainda não há uma chave de recuperação testada. Sem ela não se podem criar casos.",
  INVALID_CASE_DETAILS:
    "Preencha a referência, a descrição e a classificação. Cada campo, incluindo o número de processo, tem no máximo 200 caracteres. Se colou o texto de outro programa, pode ter caracteres invisíveis: escreva-o à mão.",
  MEMBER_NOT_ELIGIBLE:
    "Escolha outra pessoa: um membro novo não pode ser quem cria o caso, um administrador nem uma conta desativada. Se a lista estiver desatualizada, feche o caso ou o formulário e volte a abri-lo.",
  MEMBER_NOT_VERIFIED:
    "Esta pessoa ainda não tem uma chave verificada. Só depois disso pode receber casos.",
  MANAGER_REQUIRED:
    "O caso tem de ter sempre um responsável de laboratório que o consiga abrir. Escolha outra pessoa ou, se está a retirar o último, inclua primeiro outro responsável, ou restaure-lhe o acesso.",
  TWO_MEMBERS_REQUIRED:
    "O caso tem de ter pelo menos dois membros. Inclua primeiro outra pessoa.",
  CASE_CHANGED:
    "O caso mudou entretanto. Atualize os casos, volte a abri-lo e tente de novo.",
  INVALID_REASON:
    "Escreva o motivo, com 500 caracteres no máximo. Se colou o texto de outro programa, pode ter caracteres invisíveis: escreva-o à mão.",
  INVALID_NOTE:
    "A nota pode ter 2000 caracteres no máximo. Se colou o texto de outro programa, pode ter caracteres invisíveis: escreva-o à mão.",
  LAST_MANAGER:
    "Nenhum outro responsável de laboratório consegue abrir pelo menos um dos casos desta pessoa. Mude primeiro para esse perfil outro membro que consiga abrir o caso. Se esta pessoa ainda abrir o caso, também pode incluir outro responsável.",
  MEMBER_OF_CASES:
    "Esta pessoa é membro de casos, e um administrador não os pode abrir. Um responsável tem primeiro de a retirar deles. Em alternativa, crie-lhe outra conta.",
  CASE_NOT_FOUND:
    "O caso não existe, não é membro dele, ou a sua conta foi reposta e ainda ninguém lhe restaurou o acesso. Atualize a lista e tente de novo.",
  CASE_UNREADABLE:
    "Não foi possível abrir este caso: os ficheiros estão danificados ou foram trocados. Nada foi apagado. Contacte o suporte e não apague a pasta de dados.",
  SOURCE_NOT_USABLE:
    "Não há aqui nada que se possa importar. Escolha um ficheiro normal, ou uma pasta que tenha algum, que não seja um atalho, e confirme que os consegue abrir.",
  TOO_MANY_FILES:
    "Esta pasta, ou este telefone, tem mais ficheiros do que cabem numa importação: o máximo é 500 000. Se é uma pasta, importe as subpastas, uma de cada vez.",
  DEVICE_NOT_FOUND:
    "Não se encontrou nenhum iPhone, nem nenhum Android com a depuração USB ligada. Veja os passos em «Como preparar o telefone», use um cabo que também passe dados e tente de novo. No Windows, a um Android pode faltar o controlador USB do fabricante.",
  APPLE_SERVICE_MISSING:
    "Não se encontrou nenhum Android com a depuração USB ligada, e para ver um iPhone falta neste computador o programa da Apple que fala com ele. Se é um iPhone, instale o «Dispositivos Apple» ou o iTunes, reinicie o computador e tente de novo.",
  SEVERAL_DEVICES:
    "Há mais do que um telefone ligado. Deixe só o que quer extrair e tente de novo.",
  DEVICE_NOT_AUTHORISED:
    "O telefone não autorizou este computador. Desbloqueie-o, tente de novo e aceite a pergunta no ecrã dele: «Permitir depuração USB?» num Android, «Confiar neste computador?» num iPhone. Se ela não aparecer, desligue e volte a ligar o cabo.",
  DEVICE_BUSY:
    "Outro programa está a usar o telefone, como o «adb», o Android Studio ou o programa do fabricante. Feche-o e tente de novo.",
  DEVICE_NO_ACCESS:
    "O computador não deixou usar o telefone. No Windows, falta o controlador USB do fabricante; no Linux, falta a permissão para o dispositivo USB.",
  DEVICE_LOST:
    "O telefone desligou-se ou deixou de responder. Verifique o cabo, desbloqueie o telefone e tente de novo.",
  IPHONE_NOT_FOUND:
    "Não se encontrou o iPhone desta extração, e a palavra-passe pode continuar lá. Ligue esse iPhone por cabo, desbloqueie-o e tente de novo.",
  PASSWORD_NOT_REMOVED:
    "O iPhone não confirmou que tirou a palavra-passe. Desbloqueie-o, tente de novo e escreva o código dele se o pedir.",
  INVALID_IMPORT_DETAILS:
    "Escreva a descrição da origem, com 500 caracteres no máximo. A finalidade e a referência podem ficar vazias, e têm no máximo 10 000 caracteres.",
  PLAN_CHANGED:
    "Este plano já não serve, e nada foi importado. Cancele, escolha outra vez o que quer importar e reveja o plano novo.",
  IMPORT_RUNNING:
    "Já há uma importação, uma verificação, uma análise ou uma exportação a correr. Espere que acabe e tente de novo.",
  NOT_A_BACKUP:
    "Uma palavra-passe ou uma chave só servem para abrir um backup de iPhone ou uma cópia cifrada do WhatsApp. Num backup, podem faltar o «Manifest.db» ou o «Manifest.plist»: importe a pasta inteira.",
  NOTHING_TO_ANALYSE:
    "Não há aqui o que analisar: pode não estar selado neste caso, ou a importação foi anulada entretanto. Volte a abrir o caso e tente de novo.",
  NOTHING_TO_VERIFY:
    "Não há aqui evidência selada para verificar. Volte a abrir o caso e tente de novo.",
  CUSTODY_REGRESSED:
    "Não se assinou: a custódia já não tem o último ponto que este computador assinou. Pode ter sido reposta uma cópia antiga do caso. Compare-a com um ponto de controlo guardado fora daqui.",
  CUSTODY_BROKEN:
    "A cadeia de custódia foi alterada: não se assina um ponto de controlo, que nunca iria conferir, nem sai um pacote, que não provaria nada. Veja o aviso na cadeia de custódia e peça apoio.",
  CHECKPOINTS_DAMAGED:
    "Não se assinou: o registo do que este computador já assinou neste caso está danificado.",
  INVALID_LOCATION: "Escreva onde o guardou, até 500 caracteres.",
  INVALID_CHECKPOINT:
    "O ficheiro não é um ponto de controlo, ou foi alterado depois de assinado.",
  CHECKPOINT_OF_ANOTHER_CASE: "O ponto de controlo é de outro caso.",
  EXPORT_LEFT_BEHIND:
    "A exportação falhou, e não se conseguiu apagar o ficheiro já escrito. Apague-o à mão na pasta que escolheu: o nome começa por «relatorio-» ou «pacote-», e pode ter evidência em claro. Depois exporte de novo.",
  FILE_NOT_SAVED:
    "Não se conseguiu escrever nessa pasta, ou já lá está outro ficheiro com o mesmo nome. Escolha outra.",
  TOO_MANY_OBJECTS:
    "São mais ficheiros do que cabem de uma vez. Para verificar, faça-o um a um, na lista de evidência; para exportar um pacote, escolha menos importações. Se nem com uma só couber, o caso é grande de mais para um pacote: exporte o relatório.",
  NOTHING_TO_EXPORT:
    "O que escolheu não tem nenhum ficheiro selado. Escolha outras importações, ou exporte só o relatório.",
  EXPORT_CANCELLED: "A exportação foi cancelada, e não ficou nenhum ficheiro.",
  LICENCE_REQUIRED:
    "O período experimental ou a licença terminou. Para criar casos e importar é preciso uma licença nova. Os casos que já existem continuam a abrir, a verificar-se, a analisar-se e a exportar-se.",
  INVALID_LICENCE:
    "Este ficheiro não é uma licença do ForenSight, ou foi alterado. Peça outra vez o ficheiro a quem passou a licença.",
  LICENCE_OF_ANOTHER_INSTALLATION:
    "Esta licença é de outra instalação. Peça uma para o identificador que aparece aqui.",
  LICENCE_EXPIRED: "Esta licença já expirou. Peça uma nova.",
  LICENCE_SHORTER:
    "Já está instalada uma licença que acaba depois desta. Ficou a que já estava. Confirme se escolheu o ficheiro mais recente.",
  INVALID_HASH_LIST_DETAILS: "Escreva o nome e a origem da lista. Cada texto tem até 200 caracteres.",
  HASH_LIST_NAME_TAKEN:
    "Já há neste caso uma lista com este nome e esta versão, mesmo que não se use. Escreva outra versão.",
  INVALID_HASH_LIST:
    "Não se conseguiu ler este ficheiro como lista, ou nenhuma linha é só um SHA-256. Tem de ser um ficheiro de texto com um SHA-256 em cada linha, e mais nada: com o nome do ficheiro ao lado, como o sha256sum e o md5sum escrevem, não serve. Também não servem MD5 nem SHA-1. Não entrou nada.",
  HASH_LIST_OF_ANOTHER_KIND:
    "Pelo menos uma linha desta lista tem o tamanho de um hash de outro tipo, como MD5 ou SHA-1. Basta uma para recusar a lista inteira; também pode ser um SHA-256 cortado. O caso só guarda o SHA-256 dos ficheiros, e os outros nunca coincidiam. Não entrou nada: corrija essa linha, ou peça a lista em SHA-256.",
  HASH_LIST_TOO_LARGE:
    "Esta lista é grande de mais: cabem 2 milhões de linhas e 256 MiB. Não entrou nada, para não ficar uma lista incompleta. Divida-a em várias.",
  BROKER_UNAVAILABLE:
    "O serviço de evidência não respondeu. Aguarde uns segundos e tente de novo.",
  KEY_UNAVAILABLE: keyUnavailable,
  APP_IN_USE: inUse,
  STORAGE_UNAVAILABLE: storageUnavailable,
  STORAGE_FULL: "O disco está cheio. Liberte espaço e tente de novo.",
  DATABASE_UNREADABLE: unreadable,
  DATABASE_NEWER: newer,
  INTERNAL_ERROR:
    "Ocorreu um erro inesperado. Feche a aplicação e volte a abri-la.",
};

const storage: Record<
  Exclude<StorageState, "starting" | "setupRequired" | "ready">,
  string
> = {
  inUse,
  keyUnavailable,
  unreadable,
  newer,
  unavailable: storageUnavailable,
};

const roles: Record<Role, string> = {
  ADMIN: "Administrador",
  LAB_MANAGER: "Responsável de laboratório",
  OPERATOR: "Operador",
  EXAMINER: "Examinador",
  REVIEWER: "Revisor",
};

const dateTime = new Intl.DateTimeFormat("pt-PT", {
  dateStyle: "short",
  timeStyle: "short",
});

/** A hora de uma mensagem conta ao segundo. */
const exactTime = new Intl.DateTimeFormat("pt-PT", {
  dateStyle: "short",
  timeStyle: "medium",
});

const hour = new Intl.DateTimeFormat("pt-PT", { timeStyle: "medium" });
const utcDate = (options: Intl.DateTimeFormatOptions) =>
  new Intl.DateTimeFormat("pt-PT", { ...options, timeZone: "UTC" });
/** Os períodos de um gráfico, em UTC: por extenso, e o que cabe por baixo da coluna. */
const periods = {
  day: [utcDate({ dateStyle: "long" }), utcDate({ day: "2-digit", month: "2-digit" })],
  month: [utcDate({ month: "long", year: "numeric" }), utcDate({ month: "2-digit", year: "numeric" })],
  year: [utcDate({ year: "numeric" }), utcDate({ year: "numeric" })],
} as const;
const utcTime = utcDate({ dateStyle: "short", timeStyle: "short" });
const longDay = new Intl.DateTimeFormat("pt-PT", { dateStyle: "full" });

/** Um texto que não seja uma data mostra-se como está. */
const when = (at: string) =>
  Number.isNaN(Date.parse(at)) ? at : dateTime.format(new Date(at));

/** `ms` em milissegundos desde 1970, que não vem da evidência. */
const instant = (ms: number) => dateTime.format(new Date(ms));

const days = (count: number) => (count === 1 ? "1 dia" : `${String(count)} dias`);

/** Avisa nos últimos 30 dias, para dar tempo a pedir outra. */
const WARN_DAYS = 30;

const licenceState = ({ client, daysLeft, endsMs }: LicenceStatus) => {
  const ended =
    "Não se criam casos nem importações. Os casos que já existem continuam a abrir, a verificar-se, a analisar-se e a exportar-se.";
  if (client === null) {
    return daysLeft === 0
      ? `O período experimental terminou em ${instant(endsMs)}. ${ended}`
      : `Período experimental: ${daysLeft === 1 ? "falta" : "faltam"} ${days(daysLeft)}. Acaba em ${instant(endsMs)}.`;
  }
  if (daysLeft === 0) return `A licença de ${client} terminou em ${instant(endsMs)}. ${ended}`;
  return daysLeft <= WARN_DAYS
    ? `A licença de ${client} acaba dentro de ${days(daysLeft)}, em ${instant(endsMs)}. Peça já a renovação.`
    : `Licença de ${client}, até ${instant(endsMs)}.`;
};

const caseStatuses: Record<CaseStatus, string> = {
  OPEN: "Aberto",
  CLOSED: "Fechado",
  ARCHIVED: "Arquivado",
};

const broken: Record<BreakKind, (seq: number) => string> = {
  MISSING: (seq) => `Atenção: falta o evento ${String(seq)}.`,
  INSERTED: (seq) =>
    `Atenção: o evento ${String(seq)} está a mais, com um número que não é o seguinte.`,
  ALTERED: (seq) =>
    `Atenção: o evento ${String(seq)} foi alterado depois de registado.`,
  UNLINKED: (seq) =>
    `Atenção: o evento ${String(seq)} não continua o anterior. Um dos dois foi trocado.`,
};

const custodyActions = new Map([
  ["CASE_CREATED", "Caso criado"],
  ["CASE_MEMBER_ADDED", "Membro incluído"],
  ["CASE_MEMBER_REMOVED", "Membro retirado"],
  ["CASE_MEMBER_RESTORED", "Acesso restaurado"],
  ["CASE_CLOSED", "Caso fechado"],
  ["CASE_REOPENED", "Caso reaberto"],
  ["CASE_ARCHIVED", "Caso arquivado"],
  ["CASE_RECOVERED", "Caso recuperado com a chave de recuperação"],
  ["IMPORT_CONFIRMED", "Importação confirmada por quem a fez"],
  ["IMPORT_STARTED", "Importação iniciada"],
  ["IMPORT_CANCEL_REQUESTED", "Pedido para cancelar a importação"],
  ["EVIDENCE_SEALED", "Evidência selada, SHA-256"],
  ["IMPORT_ITEMS_FOUND", "Ficheiros que chegaram do telefone, por selar"],
  ["BACKUP_PASSWORD_SET", "Palavra-passe temporária do backup posta no iPhone"],
  ["BACKUP_PASSWORD_NOT_SET", "Palavra-passe temporária do backup não posta: o iPhone ficou sem ela"],
  ["BACKUP_PASSWORD_REMOVED", "Palavra-passe temporária do backup tirada do iPhone"],
  ["BACKUP_PASSWORD_ABSENT", "O iPhone diz que já não tem palavra-passe do backup: não foi este programa que a tirou, ou não chegou a confirmá-lo"],
  ["BACKUP_PASSWORD_LEFT", "Palavra-passe temporária do backup por tirar: pode ter ficado no iPhone"],
  ["IMPORT_ITEM_FAILED", "Ficheiro não importado"],
  ["IMPORT_FINISHED", "Importação terminada"],
  ["IMPORT_INTERRUPTED", "Importação interrompida"],
  ["IMPORT_RECONCILED", "Apurado o que ficou da importação interrompida"],
  ["IMPORT_VOIDED", "Importação anulada"],
  ["REPORT_EXPORTED", "Relatório exportado"],
  ["PACKAGE_EXPORT_STARTED", "Pacote de evidência começado"],
  ["PACKAGE_EXPORTED", "Pacote de evidência exportado"],
  ["PACKAGE_EXPORT_FAILED", "Pacote de evidência não exportado"],
  ["IMPORT_RESTORED", "Anulação de uma importação desfeita"],
  ["INTEGRITY_INCIDENT", "Incidente de integridade"],
  ["VERIFICATION_PASSED", "Verificação terminada, sem incidentes"],
  ["VERIFICATION_FAILED", "Verificação terminada, com incidentes"],
  ["VERIFICATION_CANCELLED", "Verificação cancelada antes do fim"],
  ["VERIFICATION_INTERRUPTED", "Verificação interrompida antes do fim"],
  ["ANALYSIS_STARTED", "Análise começada"],
  ["ANALYSIS_COMPLETED", "Análise terminada"],
  ["ANALYSIS_INCOMPLETE", "Análise parada antes do fim"],
  ["CHECKPOINT_ANCHORED", "Declarou onde guardou um ponto de controlo"],
  ["HASH_LIST_ADDED", "Lista de hashes junta ao caso"],
  ["HASH_LIST_RETIRED", "Deixou de se usar uma lista de hashes"],
  ["HASH_LIST_RESTORED", "Voltou a usar-se uma lista de hashes"],
]);

/** Porque um ficheiro não foi importado (`ReasonCode`, em `crates/protocol`). */
const reasons = new Map([
  ["SOURCE_NOT_FOUND", "o ficheiro já não existe"],
  [
    "SOURCE_NOT_A_FILE",
    "é um atalho, ou não é um ficheiro normal",
  ],
  ["SOURCE_CHANGED", "o ficheiro mudou depois de escolhido ou durante a leitura"],
  ["SOURCE_UNREADABLE", "não foi possível ler tudo"],
  ["PERMISSION_DENIED", "sem permissão para ler"],
  ["DEVICE_UNAVAILABLE", "o telefone desligou-se ou deixou de responder"],
  ["DEVICE_STOPPED", "o iPhone parou o backup antes do fim, ou alguém o recusou no ecrã dele"],
  ["DEVICE_LOCKED", "o iPhone bloqueou-se antes de acabar"],
  [
    "BACKUP_LIST_MISSING",
    "o iPhone acabou, mas não enviou inteira a lista dos ficheiros. Sem ela o backup não se abre. Um iPhone com iOS 9 ou anterior tem outra lista, que esta versão não sabe ler",
  ],
  ["PASSWORD_NOT_SET", "não se conseguiu pôr a palavra-passe temporária, e o backup não foi pedido"],
  ["TOO_MANY_FILES", "o iPhone enviou mais ficheiros do que se aceitam"],
  [
    "INVALID_PATH",
    "o nome tem caracteres que não se conseguem guardar tal como estão",
  ],
  ["CANCELLED", "a importação foi cancelada a meio deste ficheiro"],
  ["INTERRUPTED", "a aplicação ou o computador pararam antes de este ficheiro ficar selado"],
  ["STORAGE_FULL", "o disco está cheio"],
  ["STORAGE_UNAVAILABLE", "não foi possível escrever no disco"],
  [
    "INTEGRITY_CHECK_FAILED",
    "o que ficou gravado não é igual ao que foi lido. A cópia ficou em quarentena",
  ],
  ["WORKER_FAILED", "o processo que lê os ficheiros falhou"],
  // Porque um objeto selado não passou na verificação (`VerifyFailure`).
  ["ALTERED", "o que está no cofre já não é o que foi selado"],
  ["MISSING", "o objeto já não está no cofre"],
  [
    "UNREADABLE",
    "o disco não deixou ler o objeto até ao fim, e não se sabe se mudou",
  ],
]);

/** Porque um pacote não saiu (`PackageFailure`, em `crates/protocol`). */
const packageReasons = new Map([
  ["CANCELLED", "alguém cancelou"],
  ["INTERRUPTED", "a aplicação ou o serviço de evidência pararam a meio"],
  [
    "NOT_WRITTEN",
    "não se conseguiu escrever no destino. Pode estar cheio, ter sido retirado ou não aceitar ficheiros deste tamanho: uma pen em FAT32 só aceita até 4 GB",
  ],
  ["NOT_SIGNED", "não se conseguiu assinar a custódia"],
]);
const packageFailure = (reason: string | null, objectId: string | null) => {
  const why = packageReasons.get(reason ?? "") ?? reasons.get(reason ?? "");
  return `${why ?? reason ?? "motivo desconhecido"}${objectId === null ? "" : `, no objeto ${objectId}`}`;
};

/** Porque uma análise parou antes do fim (`ParseStop`, em `crates/protocol`, e a aplicação). */
const stops = new Map([
  ["CRASHED", "o leitor falhou com este ficheiro"],
  ["MEMORY", "o ficheiro pediu mais memória do que se permite"],
  ["INSTRUCTIONS", "o ficheiro deu mais trabalho do que se permite"],
  ["TIME", "demorou mais tempo do que se permite"],
  ["OUTPUT", "o ficheiro deu mais resultados do que se permite"],
  ["WORKER_FAILED", "o processo que lê o ficheiro falhou"],
  ["CANCELLED", "alguém cancelou"],
  ["ALTERED", "o que está no cofre já não é o que foi selado. Verifique este ficheiro"],
  ["MISSING", "o objeto já não está no cofre. Verifique este ficheiro"],
  ["UNREADABLE", "o disco não deixou ler o objeto até ao fim"],
  ["MALFORMED", "o leitor deu uma resposta que não se percebe"],
  ["NOT_STORED", "não se conseguiu guardar tudo. O disco pode estar cheio"],
  ["NO_END", "o leitor não confirmou que chegou ao fim"],
  ["INTERRUPTED", "a aplicação ou o serviço de evidência pararam a meio"],
  ["PASSWORD_NEEDED", "este backup está cifrado, e falta a palavra-passe. Abra-o outra vez com ela"],
  ["PASSWORD_WRONG", "a palavra-passe não é a deste backup. É a que se definiu ao cifrá-lo, e pode não ser o código do telefone"],
  ["NOT_A_BACKUP", "as chaves do «Manifest.plist» não são as de um backup de iPhone que se saiba ler"],
  ["COPY_KEY_NEEDED", "é uma cópia cifrada do WhatsApp, e falta a chave. Abra-a em «Cópia cifrada do WhatsApp», na importação de onde veio"],
  ["COPY_KEY_WRONG", "a chave não abre esta cópia, ou a cópia está estragada. Uma «crypt14» só se abre com o ficheiro «key» do mesmo telefone"],
  ["NOT_A_COPY", "não é uma cópia do WhatsApp que se saiba ler"],
  ["KEY_MISSING", "o backup não tem a chave deste ficheiro, ou ela está estragada"],
]);

const readers = new Map([
  ["sqlite", "SQLite"],
  ["plist", "property lists"],
  ["json", "JSON"],
  ["xml", "XML"],
  ["exif", "EXIF"],
  ["content", "respostas do Android"],
  ["signature", "formatos de ficheiro"],
  ["documents", "texto de documentos"],
  ["likeness", "semelhança de imagens"],
]);

/** Os leitores que dão mensagens, chamadas e contactos. */
export const hasRecords = (parser: string) => parser === "sqlite" || parser === "content";

/** As partes de um telefone que se escolhem. */
const areaNames: Record<DeviceArea, string> = {
  RECORDS: "Mensagens SMS e MMS, chamadas, contactos e a descrição do telefone",
  WHATSAPP: "WhatsApp: imagens, vídeos, áudio e cópias cifradas",
  MEDIA: "Outras fotografias, vídeos e áudio",
  OTHER: "Outros ficheiros",
};

/** O que se pergunta ao Android em vez de se copiar (`QUERIES`, em `crates/providers/android`). */
const queries = new Map([
  ["content://sms", "Mensagens SMS"],
  ["content://call_log/calls", "Chamadas"],
  ["content://com.android.contacts/data", "Contactos"],
  ["content://mms", "Mensagens MMS"],
  ["content://mms/part", "Partes das mensagens MMS"],
  ["shell://getprop", "Características do telefone"],
  ["shell://packages", "Aplicações instaladas"],
]);

/** O que aconteceu a uma mensagem ou a uma chamada, se não foi o normal. */
const artifactStates = new Map([
  ["DRAFT", "rascunho, não enviada"],
  ["NOT_DOWNLOADED", "chegou o aviso, mas a mensagem não foi descarregada para o telefone"],
  ["CONTACT_DELETED", "apagado no telefone, que ainda o guarda"],
  ["NOTICE_ONLY", "encontrou-se só o aviso de uma mensagem. O telefone apaga-o quando a descarrega, e por isso ela pode ter sido recebida"],
  ["PART_ONLY", "só uma parte de uma mensagem, sem se saber ao certo de qual, de quem nem quando. Pode ser o que uma mensagem que também se mostra dizia antes"],
  ["WAITING", "à espera de ser enviada"],
  ["NOT_SENT", "o envio falhou"],
  ["NOT_MARKED_SENT", "o telefone não a marca como enviada"],
  ["MAYBE_NOT_SENT", "não se sabe se chegou a sair do telefone"],
  ["GROUP_EVENT", "alteração do grupo, e não uma mensagem"],
  ["OTHER_EVENT", "acontecimento da conversa, e não uma mensagem"],
  ["MISSED", "não atendida"],
  ["NOT_ANSWERED", "não atendida"],
  ["VOICEMAIL", "correio de voz"],
  ["REJECTED", "rejeitada"],
  ["BLOCKED", "bloqueada"],
  ["ANSWERED_ELSEWHERE", "atendida noutro aparelho"],
  ["CALL_NOTICE", "aviso de uma chamada, e não uma mensagem"],
  ["REVOKED", "apagada para todos por quem a enviou, ou por um administrador do grupo"],
  ["LOCATION", "localização"],
  ["CONTACT_CARD", "cartão de contacto"],
  ["POLL", "sondagem"],
  ["OTHER_KIND", "de um tipo que ainda não se conhece"],
  ["UNKNOWN_RESULT", "não se conhece o resultado"],
  ["ADMIN", "administrador"],
  ["NOT_ACTIVE", "já não está no grupo"],
  ["SELF", "a pessoa deste telefone"],
]);

const mediaKinds = new Map([
  ["IMAGE", "Imagem"],
  ["VIDEO", "Vídeo"],
  ["AUDIO", "Áudio"],
  ["DOCUMENT", "Documento"],
  ["GIF", "GIF"],
  ["STICKER", "Autocolante"],
  ["OTHER", "Ficheiro"],
]);

const pictureFailures = new Map([
  [
    "UNKNOWN_FORMAT",
    "Este ficheiro não é de um formato que o programa mostre: mostra JPEG, PNG, WebP, GIF e BMP. O HEIC do iPhone ainda não se mostra. Para o ver, exporte-o num pacote de evidência.",
  ],
  ["DAMAGED", "A imagem está estragada ou incompleta, e não se conseguiu converter."],
  ["TOO_LARGE", "A imagem precisa de mais memória ou de mais tempo do que se dá a cada uma."],
  ["ALTERED", "O ficheiro no cofre já não é o que foi selado, e por isso não se mostra. Verifique a evidência."],
  ["MISSING", "O ficheiro não está no cofre. Verifique a evidência."],
  ["UNREADABLE", "O disco não deixou ler o ficheiro. Verifique a evidência."],
  ["KEY_MISSING", "Este ficheiro é de um backup cifrado, e não há chave que o abra."],
]);

/** O mesmo, para o que se abre tal como veio. */
const playerFailures = new Map([
  ...pictureFailures,
  [
    "UNKNOWN_FORMAT",
    "Este ficheiro não é um vídeo nem um áudio de um formato conhecido. Para o ver, exporte-o num pacote de evidência.",
  ],
]);

/** De que versão antiga da base veio uma linha recuperada. */
const versions = new Map([
  ["BASE_REPLACED", "de uma parte da base que as alterações mais recentes substituíram"],
  ["WAL_OLD", "de uma alteração anterior, no ficheiro «-wal»"],
  ["WAL_UNCOMMITTED", "de uma alteração que o telefone não chegou a confirmar, no ficheiro «-wal»"],
  ["JOURNAL", "de como a base era antes de uma alteração, no ficheiro «-journal»"],
]);

const versionFiles = new Map([
  ["BASE_REPLACED", "da própria base"],
  ["WAL_OLD", "do ficheiro «-wal»"],
  ["WAL_UNCOMMITTED", "do ficheiro «-wal»"],
  ["JOURNAL", "do ficheiro «-journal»"],
]);

/** Avisos normais numa base de telefone: dizem onde não se procurou, e não que algo está mal. */
const notes = new Map([
  ["WAL_INVALID_TAIL", "O fim do ficheiro «-wal» é de uma utilização anterior, e não conta como estando na base"],
  ["WAL_UNCOMMITTED_FRAMES", "O ficheiro «-wal» tem alterações que o telefone não chegou a confirmar, e não contam como estando na base"],
  ["VIRTUAL_TABLE_SKIPPED", "Uma tabela virtual não tem linhas próprias, e não se leu"],
  ["BYTES_AFTER_END", "Há dados depois do fim da base, onde não se procurou nada"],
]);

/** Avisos de que pode faltar alguma coisa (`Warn`, em `crates/parsers/sqlite`). */
const problems = new Map([
  ["BAD_HEADER", "Não é uma base de dados SQLite, ou está cifrada ou estragada no princípio"],
  ["PAGE_UNREADABLE", "Uma parte da base não se conseguiu ler"],
  ["PAGE_REVISITED", "Uma parte da base aparece em dois sítios"],
  ["BAD_PAGE_TYPE", "Uma parte da base não é do tipo esperado"],
  ["BAD_CELL", "Uma linha está num sítio impossível, e não se leu"],
  ["CELLS_OVERLAP", "Há linhas umas por cima das outras"],
  ["OVERFLOW_BROKEN", "Falta a continuação de uma linha grande"],
  ["RECORD_TOO_LARGE", "Uma linha é grande de mais, e não se leu"],
  ["BAD_RECORD", "Uma linha está estragada"],
  ["TOO_DEEP", "O ficheiro está organizado de uma forma impossível"],
  ["SCHEMA_NOT_INTERPRETED", "Não se percebeu a declaração de uma tabela: os valores vêm sem o nome das colunas"],
  ["WAL_HEADER_INVALID", "O ficheiro «-wal» não é válido, e não se usou. Podem faltar as alterações mais recentes"],
  ["WAL_TOO_MANY_FRAMES", "O ficheiro «-wal» é grande de mais. Podem faltar as alterações mais recentes"],
  ["FREELIST_BROKEN", "A lista do espaço livre está estragada: podem faltar linhas apagadas"],
  ["PAGES_UNACCOUNTED", "Há partes da base que não pertencem a nada, e onde podem faltar linhas"],
  ["BUDGET_EXHAUSTED", "A leitura parou antes do fim: pode faltar uma parte do que está no ficheiro"],
  ["BASE_VIEW_UNREADABLE", "Não se conseguiu ler a base sem as alterações mais recentes, e não se sabe o que elas mudaram"],
  ["ROWID_DISORDER", "Há linhas fora de ordem"],
  ["WAL_LABEL_LIMIT", "Uma tabela tem linhas a mais para comparar com a versão anterior: as linhas antigas dela não se mostram"],
  ["RECOVERY_BUDGET_EXHAUSTED", "A procura de linhas apagadas parou antes do fim: podem faltar algumas"],
  ["SCHEMA_TOO_LARGE", "A base tem tabelas ou colunas a mais: algumas vêm sem o nome das colunas, ou não se leram"],
  ["WARNINGS_SUPPRESSED", "Há mais avisos iguais que não se mostram"],
  ["WAL_BROKEN", "O ficheiro «-wal» está cortado ou estragado a partir de certo ponto. Podem faltar as alterações mais recentes"],
  ["PLIST_BROKEN", "Não é uma property list da Apple, ou está estragada a partir de certo sítio. O que se mostra é o que se leu antes disso"],
  ["WAL_OLD_FRAMES", "Há versões antigas no ficheiro «-wal», ou no «-journal», onde não se procurou: podem faltar linhas apagadas"],
  ["BASE_PAGES_REPLACED", "Há zonas da base já substituídas onde não se procurou: podem faltar linhas apagadas"],
  ["JOURNAL_UNREADABLE", "O ficheiro «-journal», ou uma parte dele, não se percebe, e não se procurou ali: podem faltar linhas apagadas"],
  ["JOURNAL_HOT", "O ficheiro «-journal» tem uma alteração que pode não ter chegado ao fim: o telefone parou a meio, ou o ficheiro foi copiado enquanto a aplicação escrevia. Podem aparecer na base linhas que ela não chegou a gravar, e outras que ainda existem podem aparecer só como recuperadas do «-journal»"],
  ["IMAGE_UNREADABLE", "Uma imagem não se conseguiu ler do cofre, e as outras leram-se. Verifique a integridade dela"],
  ["IMAGE_BROKEN", "Uma imagem está estragada, e só se leu uma parte do que ela diz"],
  ["IMAGE_UNKNOWN", "Um ficheiro com nome de imagem não é uma imagem que se saiba ler"],
  ["FILE_UNREADABLE", "Um ficheiro não se conseguiu ler do cofre, e os outros leram-se. Verifique a integridade dele"],
  ["DOCUMENT_CUT", "Um documento é grande de mais, e só se leu até ao limite. Os outros leram-se"],
  ["DOCUMENT_DAMAGED", "Uma parte de um documento está estragada ou não se percebe. Mostra-se o que se leu"],
  ["FILE_TOO_LARGE", "O ficheiro é grande de mais para este leitor, e não se leu"],
  ["JSON_BROKEN", "Não é um ficheiro JSON, ou está estragado a partir de certo sítio. O que se mostra é o que se leu antes disso"],
  ["XML_BROKEN", "Não é um ficheiro XML, ou está estragado a partir de certo sítio. O que se mostra é o que se leu antes disso"],
  ["TEXT_ENCODING", "Não se percebe como o ficheiro escreve as letras: algumas, como as que têm acentos, podem aparecer trocadas"],
  ["CONTENT_BROKEN", "A resposta do telefone não se percebe, no todo ou a partir de certo sítio. O que se mostra é o que se leu antes disso"],
  ["CONTENT_AMBIGUOUS", "Um texto imita o princípio de outra linha, ou um valor não é o que devia ser: essas linhas podem ser falsas, ou ter um bocado de outra, e cada uma está marcada. Confirme-as no próprio telefone"],
  ["CONTENT_INCOMPLETE", "O telefone deu também erros, ou a resposta chegou cortada: pode faltar alguma coisa"],
  ["EXTRA_VALUES", "Uma linha tem mais valores do que a tabela tem colunas, e os que sobram não se mostram"],
]);

const number = new Intl.NumberFormat("pt-PT");
const bytes = (size: number) =>
  size === 1 ? "1 byte" : `${number.format(size)} bytes`;

/** Um tamanho para escolher, e não para conferir. */
const about = (size: number) => {
  const [unit, divisor] = size >= 1e9 ? ["GB", 1e9] : size >= 1e6 ? ["MB", 1e6] : ["kB", 1e3];
  return `${number.format(Math.ceil((size / divisor) * 10) / 10)} ${unit}`;
};

const pictures = (count: number) => `${number.format(count)} ${count === 1 ? "imagem" : "imagens"}`;
const files = (count: number, one = "", many = "") =>
  [number.format(count), count === 1 ? "ficheiro" : "ficheiros", count === 1 ? one : many]
    .filter(Boolean)
    .join(" ");

/** Texto da interface em português (pt-MZ), num só lugar. */
export const messages = {
  bareFolders: {
    hint: (count: number) =>
      `${count === 1 ? "1 pasta do telefone veio" : `${number.format(count)} pastas do telefone vieram`} sem nada. O mais provável é ${count === 1 ? "estar vazia" : "estarem vazias"}, mas o telefone responde da mesma forma quando não consegue ler uma. Fica registado.`,
    which: "Ver quais são",
    more: (count: number) => `E mais ${number.format(count)}, que saem no relatório, se ele incluir esta importação.`,
    notKept: "Como não se escolheu nenhuma parte com ficheiros, só fica o número, e não quais são.",
  },
  ui: {
    resize: (panel: string) => `Largura do painel: ${panel}`,
    fold: (panel: string) => `Esconder: ${panel}`,
    unfold: (panel: string) => `Mostrar: ${panel}`,
  },
  shell: {
    search: "Procurar no caso aberto",
    searchHint: "Palavras ou um número",
    find: "Procurar em todos os artefactos",
    closeCase: "Fechar esta vista",
    noCase: "Nenhum caso aberto",
    general: "Geral",
    broker: {
      starting: "Cofre: a arrancar",
      active: "Cofre: ativo",
      unavailable: "Cofre: indisponível",
      altered: "Cofre: programa alterado",
    },
    status: "Estado da aplicação",
    custodyOk: (events: number) => `Custódia: ${number.format(events)} eventos, sem alterações detetadas`,
    custodyBad: "Custódia: há um problema",
    zone: (zone: string) => `Horas em ${zone}`,
    licence: ({ client, daysLeft }: LicenceStatus) => {
      const name = client === null ? "Período experimental" : "Licença";
      if (daysLeft === 0) return `${name}: terminou`;
      return `${name}: ${daysLeft === 1 ? "falta" : "faltam"} ${days(daysLeft)}`;
    },
  },
  menu: {
    label: "Menu",
    places: {
      cases: "Casos",
      accounts: "Contas",
      keys: "Chaves",
      licence: "Licença",
      summary: "Resumo do caso",
      extract: "Extrair e importar",
      evidence: "Evidência",
      search: "Artefactos e pesquisa",
      timeline: "Linha do tempo",
      links: "Ligações",
      conversations: "Conversas",
      images: "Imagens",
      analyses: "Análises por ficheiro",
      report: "Relatório e exportação",
      custody: "Cadeia de custódia",
    } satisfies Record<Place, string>,
    working: (name: string, percent: number) => `${name}: ${String(percent)}%`,
    progress: "Progresso do trabalho em curso",
  },
  overview: {
    caseCard: "Caso",
    sources: "Fontes de evidência",
    start: "Por onde começar",
    integrity: "Integridade",
    imports: "Importações",
    importsOf: (count: number, sealed: number, voided: number) =>
      [
        count === 0 ? "Nenhuma" : `${number.format(count)}, com ${files(sealed, "selado", "selados")}`,
        voided > 0 && `${number.format(voided)} ${voided === 1 ? "anulada" : "anuladas"}`,
      ]
        .filter(Boolean)
        .join("; "),
    messages: "Mensagens",
    calls: "Chamadas",
    contacts: "Contactos, por número",
    found: "O que se encontrou",
    lost: "Recuperados",
    lostHint: "Vieram de zonas livres ou de versões antigas das bases. Contam à parte do que lá está.",
    images: "Imagens",
    marked: "Ver os registos marcados",
    lastVerification: "Última verificação",
    unrecorded: "A última não ficou registada: veja o aviso em cima. Antes dessa:",
    incidents: "Incidentes",
    incidentsOf: (count: number) =>
      count === 0
        ? "Nenhum registado"
        : `${number.format(count)} ${count === 1 ? "objeto não passou" : "objetos não passaram"} numa verificação`,
    custody: "Custódia",
    custodyOk: (events: number) =>
      `${number.format(events)} ${events === 1 ? "evento" : "eventos"}, sem alterações detetadas`,
    custodyBad: "Há um problema: veja o aviso em cima",
    unanchored: "Eventos por ancorar",
    unanchoredOf: (count: number, since: string | null) =>
      `${number.format(count)}${since === null ? "" : `, desde ${when(since)}`}`,
    lastAnchor: "Último ponto guardado fora",
    anchorOf: (seq: number | null) =>
      seq === null ? "Nenhum declarado" : `Até ao evento ${number.format(seq)}, segundo o que se declarou`,
    claim:
      "As alterações à custódia são detetáveis até ao último ponto de controlo guardado fora deste computador.",
    goVerify: "Ir para a verificação",
    goCustody: "Ir para a custódia",
    records: "Mensagens e chamadas",
    notAnalysed: "Ainda não se analisou nada que as tenha",
    number: (count: number) => number.format(count),
    noneF: "Nenhuma no que já se analisou",
    noneM: "Nenhum no que já se analisou",
    partial: "Há análises que não leram tudo: pode haver mais do que estes números dizem.",
    repeated:
      "Se a mesma mensagem ou chamada estiver em mais de um ficheiro analisado, conta mais de uma vez.",
    backupList:
      "Abrir um backup de iPhone só lê a lista dos ficheiros dele. As mensagens, chamadas e contactos que lá estão só contam aqui depois de os analisar, em «Análises por ficheiro».",
    waiting:
      "Há um trabalho a correr, que se vê em baixo. Quando acabar, este resumo diz o que se segue.",
    steps: {
      extract: {
        why: "O passo seguinte é trazer a evidência: extrair de um telefone, ou importar ficheiros.",
        do: "Extrair ou importar",
      },
      answers: {
        why: "O telefone já respondeu, mas falta analisar os contactos, as SMS ou as chamadas.",
        do: "Analisar o que falta",
      },
      copies: {
        why: "Há uma cópia do WhatsApp por abrir. É preciso a chave dela.",
        do: "Abrir a cópia do WhatsApp",
      },
      backups: {
        why: "Há um backup de iPhone por abrir.",
        do: "Abrir o backup",
      },
      files: {
        why: "O backup do iPhone já abriu, mas só se leu a lista dos ficheiros. Falta analisar as mensagens, as chamadas e os contactos.",
        do: "Escolher o que analisar no backup",
      },
      look: {
        why: "As mensagens, chamadas e contactos analisados já se podem ver.",
        do: "Ver conversas e resultados",
      },
      unread: {
        why: "Há evidência selada, e ainda não se leram nela mensagens, chamadas nem contactos.",
        do: "Ver a lista da evidência",
      },
      evidence: {
        why: "No que já se analisou não se encontraram mensagens, chamadas nem contactos.",
        do: "Ver a lista da evidência",
      },
    },
  },
  productName: "ForenSight",
  loading: "A carregar a versão…",
  version: (version: string) => `Versão ${version}`,
  broker: {
    starting: "Serviço de evidência: a arrancar…",
    active: "Serviço de evidência: ativo",
    unavailable:
      "Serviço de evidência: indisponível. A aplicação volta a tentar dentro de um minuto. Se continuar, feche-a e volte a abri-la.",
    altered:
      "Serviço de evidência: não arrancou. Um ficheiro do programa falta ou não é o original. Não use este computador para evidência até o programa ser reinstalado. Os casos não se perdem.",
  },
  statusError:
    "Não foi possível obter a versão da aplicação. Feche a aplicação e volte a abri-la.",
  storageStarting: "A abrir a base de dados…",
  storage,
  error: (code: CommandErrorCode, retryAfterSeconds: number | null) =>
    code === "THROTTLED"
      ? `Demasiadas tentativas falhadas. ${retry(retryAfterSeconds)}`
      : errors[code],
  licence: {
    heading: "Licença",
    state: licenceState,
    clockBehind: (ms: number) =>
      `Este computador já marcou ${instant(ms)}, depois da hora que tem agora, e é essa que conta para a licença. Se a hora de agora está errada, acerte-a. Se está certa, peça uma licença a quem lhe fornece o ForenSight.`,
    installation: "Identificador desta instalação:",
    instructions:
      "Envie-o a quem lhe fornece o ForenSight, que devolve um ficheiro de licença. A licença só serve nesta instalação.",
    installTitle: "Instalar uma licença",
    install: "Instalar licença…",
  },
  working: "Aguarde…",
  /** Num evento alterado, a data pode não ser uma data: mostra-se o que lá está. */
  dateTime: when,
  username: "Nome de utilizador",
  displayName: "Nome da pessoa",
  password: "Palavra-passe",
  newPassword: "Palavra-passe nova",
  confirmation: "Repita a palavra-passe",
  usernameHint:
    "3 a 32 caracteres: letras sem acentos, algarismos, ponto, hífen ou sublinhado.",
  passwordHint: "Pelo menos 12 caracteres. Uma frase é uma boa escolha.",
  badInput: "Uma das datas está incompleta ou não existe. Corrija-a, ou apague-a toda.",
  mismatch: "As duas palavras-passe não são iguais. Escreva-as de novo.",
  bootstrap: {
    title: "Criar a conta de administrador",
    intro:
      "É a primeira conta deste computador. A palavra-passe não fica guardada: se a esquecer, ninguém a pode ler.",
    clock: (now: number) =>
      `Este computador marca ${instant(now)}. Se não estiver certo, acerte-o antes de continuar: é a partir desta hora que se contam os 30 dias do período experimental.`,
    submit: "Criar conta",
  },
  login: {
    title: "Entrar",
    submit: "Entrar",
    passwordHint:
      "Uma palavra-passe temporária serve uma só vez e dura 24 horas.",
  },
  setPassword: {
    title: "Definir a sua palavra-passe",
    intro: (name: string) =>
      `${name}, a palavra-passe temporária já foi usada. Defina agora a sua: se sair antes disso, não volta a conseguir entrar com esta conta e terá de falar com o administrador. A palavra-passe nova não fica guardada e ninguém a pode ler.`,
    submit: "Definir palavra-passe",
    leave: "Sair sem definir",
    leaveWarning:
      "Se sair agora, esta conta fica sem palavra-passe e só o administrador a pode repor.",
  },
  roles,
  key: {
    title: "A sua chave",
    code: "Código",
    verified: "Verificada. Já pode receber casos.",
    unverified:
      "Por verificar. Até lá, não pode receber casos. Anote o código e confirme-o com outra pessoa, que não pode ser quem lhe criou a conta e deve já ter a própria chave verificada, se houver alguém nessas condições.",
    verify: "Verificar com outra pessoa",
    verifyIntro: (code: string) =>
      `Para quem verifica: confirme que está com o dono desta sessão e que o código dele é ${code}. Depois escreva as suas próprias credenciais. A sessão continua a ser do dono.`,
    submit: "Confirmar a chave",
  },
  recovery: {
    title: "Chave de recuperação",
    missing:
      "Ainda não existe. Sem ela não se podem criar casos. Só um responsável de laboratório com a chave verificada a pode gerar.",
    created: (by: string, at: string) =>
      `Gerada por ${by}, em ${dateTime.format(new Date(at))}.`,
    untested: "Por testar: até lá não se podem criar casos.",
    tested: (at: string) => `Testada em ${dateTime.format(new Date(at))}.`,
    needsVerifiedKey:
      "Para a gerar ou testar, outra pessoa tem primeiro de verificar a sua chave.",
    create: "Gerar chave de recuperação",
    createIntro:
      "Quem tiver esta chave abre todos os casos. Vai aparecer um código, uma só vez: tenha papel e caneta à mão, e ninguém por perto. Confirme a sua palavra-passe.",
    code: "Código de recuperação",
    store:
      "Escreva-o em papel agora: não volta a aparecer, nem fica guardado neste computador. Não o fotografe nem o guarde num ficheiro. Guarde o papel num local seguro, fora deste computador.",
    stored: "Já o escrevi em papel",
    test: "Testar a cópia guardada",
    testHint:
      "Copie-o do papel. Maiúsculas, espaços e hífenes não fazem diferença.",
    lost: "Perdi o código: gerar outra chave",
  },
  cases: {
    heading: "Casos",
    empty: "Não é membro de nenhum caso.",
    noneAdmin: "Ainda não há casos.",
    number: "Número",
    status: "Estado",
    statuses: caseStatuses,
    reference: "Referência",
    referenceHint: "O nome por que a equipa conhece o caso. Só os membros o veem.",
    description: "Descrição",
    classification: "Classificação",
    classificationHint: "Texto livre, segundo as regras do laboratório.",
    processNumber: "Número de processo",
    processNumberOptional: "Número de processo (opcional)",
    secondMember: "Segundo membro",
    choose: "Escolha o segundo membro",
    manage: "Gerir caso",
    person: "Pessoa",
    choosePerson: "Escolha uma pessoa",
    addMember: "Incluir membro",
    addMemberHint:
      "Passa a abrir o caso e a ver tudo o que já lá está. Só aparecem pessoas com a chave verificada.",
    noOneToAdd:
      "Não há mais ninguém para incluir: é precisa uma pessoa com a chave verificada, que não seja administrador.",
    removeMember: "Retirar membro",
    removeMemberHint:
      "Deixa de abrir o caso, mas isso não apaga o que já tenha copiado. Se se retirar a si, só outro responsável o pode voltar a incluir.",
    access: {
      ACTIVE: "Com acesso",
      RESTORABLE: "Sem acesso: a conta foi reposta",
      NONE: "Sem acesso: conta desativada, ou reposta e ainda sem chave verificada",
    },
    restoreMember: "Restaurar acesso",
    restoreMemberHint:
      "Para quem teve a conta reposta e já tem a chave nova verificada. Antes, confirme com o colega, em pessoa, que foi ele que pediu a reposição, e veja na lista de utilizadores quem verificou a chave nova: quem repôs a conta pode estar a fazer-se passar por ele. A pessoa volta a abrir este caso; os outros têm de ser restaurados um a um.",
    left: "Retirou-se do caso e deixou de o poder abrir.",
    changedButUnseen: (error: string) =>
      `A mudança foi feita, mas não foi possível mostrar o caso atualizado. ${error}`,
    closeCase: "Fechar caso",
    closeCaseHint: "Pode voltar a abri-lo, indicando o motivo.",
    reopenCase: "Reabrir caso",
    reason: "Motivo",
    reasonHint: "Fica na cadeia de custódia, à vista dos membros.",
    archiveCase: "Arquivar caso",
    archiveCaseHint: "Continua a poder ser consultado e reaberto.",
    secondMemberHint:
      "Não precisa de estar presente. Só aparecem pessoas com a chave verificada, e um dos dois membros tem de ser responsável de laboratório.",
    members: "Membros",
    createdAt: "Criado em",
    none: "Nenhum",
    open: "Abrir",
    refresh: "Atualizar casos",
    unreadable: "Não foi possível abrir este caso",
    create: "Criar caso",
    findRecoverable: "Procurar casos para recuperar",
    recover: "Recuperar caso",
    recoverIntro:
      "Para um caso que já ninguém consegue abrir neste computador. Precisa do código que estava em papel quando o caso foi criado. Os membros que não têm conta aqui deixam de constar.",
    recoverFolder: (folder: string) =>
      `Se o caso vem de outro computador: feche a aplicação nos dois, copie a pasta do caso, que está dentro de «cases», para dentro de «cases» em ${folder} (crie «cases» se não existir), e volte a abrir a aplicação. Não copie mais nada, e deixe de usar o caso no outro computador.`,
    noneRecoverable:
      "Não há aqui nenhum caso por recuperar. Um caso que alguém deste computador ainda consegue abrir não aparece: essa pessoa é que tem de incluir ou restaurar as outras.",
    unreadableCopies: (count: number) =>
      `${count === 1 ? "Há mais 1 caso que ninguém consegue abrir e cuja" : `Há mais ${String(count)} casos que ninguém consegue abrir e cuja`} cópia da chave falta ou está estragada. Volte a copiar a pasta do caso a partir do original.`,
    recovered:
      "Este caso foi recuperado. A recuperação não prova que a pasta copiada seja a original: compare a cadeia de custódia com um ponto de controlo guardado fora dos dois computadores.",
    chooseCase: "Escolha o caso",
    caseToRecover: "Caso",
    caseToRecoverHint: "Se houver dois com o mesmo número, tente um de cada vez.",
    needsVerifiedKey:
      "Para criar um caso, outra pessoa tem primeiro de verificar a sua chave.",
    noCandidates:
      "Ainda não há ninguém que possa ser o segundo membro: é precisa outra pessoa com a chave verificada, que não seja administrador, e um dos dois tem de ser responsável de laboratório.",
    recovery: (by: string, at: string) =>
      `A chave de recuperação também vai poder abrir este caso. Foi gerada por ${by}, em ${dateTime.format(new Date(at))}.`,
    title: (number: string, listed: string) =>
      number === listed ? `Caso ${number}` : `Caso ${number} (na lista: ${listed})`,
    custody: "Cadeia de custódia",
    intact: (events: number) =>
      `${events === 1 ? "1 evento, sem alterações detetadas" : `${number.format(events)} eventos, sem alterações detetadas`}. Só os eventos são verificados, e não os outros dados do caso. Isto também não prova que não faltem os últimos: só um ponto de controlo guardado fora deste computador o mostra.`,
    broken,
    standing: { ok: "Sem alterações detetadas", bad: "Há um problema: veja o aviso em cima" },
    events: "Eventos",
    shown: (shown: number, total: number) => `${number.format(shown)} de ${number.format(total)}`,
    event: "Evento",
    when: "Data",
    who: "Quem",
    what: "O quê",
    unknown: "Ilegível",
    earlier: "Mostrar eventos anteriores",
    equal: (count: number, what: string) => `${number.format(count)} eventos iguais. ${what}`,
    range: (first: number, last: number) => `${String(first)} a ${String(last)}`,
    action: ({ action, detail, objectId, coverage, fileLeft }: CustodyEntry) => {
      if (action === null) return "Ilegível";
      const name = custodyActions.get(action) ?? action;
      if (coverage !== null) {
        const { checked, total, quarantined } = coverage;
        const scope = objectId === null ? "todo o caso" : `só o objeto ${objectId}`;
        return `${name}: ${scope}, ${String(checked)} de ${String(total)} verificados${quarantined > 0 ? `; ${String(quarantined)} em quarentena de fora` : ""}`;
      }
      if (detail === null) return name;
      if (action === "PACKAGE_EXPORT_FAILED") {
        return `${name}: ${packageFailure(detail, objectId)}${fileLeft ? "; pode ter ficado um ficheiro por apagar no destino" : ""}`;
      }
      const object =
        action === "INTEGRITY_INCIDENT" && objectId !== null
          ? `, no objeto ${objectId}`
          : "";
      return `${name}: ${reasons.get(detail) ?? detail}${object}`;
    },
  },
  exports: {
    heading: "Exportar",
    choose: "Escolher o que sai",
    withFiles: "Incluir os ficheiros: exportar um pacote de evidência",
    intro: {
      REPORT:
        "O relatório leva os dados do caso, o resultado e o hash de cada ficheiro das importações que escolher, os registos e os ficheiros que marcou nelas, com as notas, e a custódia. Não leva o conteúdo dos ficheiros. Saem dois: um «.json», que é a referência, e um PDF feito dele, para ler e imprimir.",
      EVIDENCE_PACKAGE:
        "O pacote leva os ficheiros selados das importações que escolher, o relatório com os registos e os ficheiros que marcou nelas (sem o PDF, que sai ao exportar o relatório), a custódia e a sua assinatura. Quem o recebe verifica-o com o forensight-verify, sem precisar deste programa. Um ficheiro em quarentena não sai, e o relatório di-lo.",
    } satisfies Record<ExportKind, string>,
    preview: "Ver o que sai",
    previewTitle: "O que sai",
    previewEmpty: "Escolha o que sai e peça para o ver. Só depois se exporta.",
    included: "Sai",
    excluded: "Fica de fora, e o relatório declara-o",
    nothing: "Nada.",
    item: (item: ExportImport) => {
      const lost = item.markedLost > 0 ? `, ${number.format(item.markedLost)} deles recuperados` : "";
      const marked =
        item.marked === 0
          ? ", sem registos marcados"
          : `, ${number.format(item.marked)} ${item.marked === 1 ? "registo marcado" : "registos marcados"}${lost}`;
      const markedFiles =
        item.markedFiles === 0 ? "" : `, ${files(item.markedFiles, "marcado", "marcados")}`;
      const why =
        item.exclusion === null
          ? ""
          : {
              NOT_SELECTED: ". Não foi escolhida",
              RUNNING: ". Ainda está a decorrer",
              VOIDED: ". Foi anulada",
            }[item.exclusion];
      return `${messages.evidence.title(item.sourceDescription, item.createdAt)}: ${files(item.acquired, "selado", "selados")} de ${number.format(item.total)}${marked}${markedFiles}${why}.`;
    },
    declares: (seq: number, unanchored: number) =>
      `A custódia vai até ao evento ${number.format(seq)}. O relatório também diz quantos eventos estão por ancorar: ${number.format(unanchored)}. Leva os nomes de quem trabalhou no caso.`,
    confirm: "Confirmar e exportar",
    submit: "Escolher a pasta e exportar",
    passwordHint: {
      REPORT:
        "O relatório sai sem cifra: quem tiver o ficheiro lê-o. A exportação fica na cadeia de custódia, em seu nome.",
      EVIDENCE_PACKAGE: "A exportação fica na cadeia de custódia, em seu nome.",
    } satisfies Record<ExportKind, string>,
    sealed:
      "O pacote sai cifrado. O código que o abre aparece uma só vez, depois de escolher a pasta.",
    clear: "Exportar sem cifra",
    clearWarning:
      "Sem cifra, quem tiver o pacote, ou encontrar a pen, abre todos os ficheiros. Só o faça se quem o recebe não puder usar um código.",
    code: "Código do pacote",
    codeInstructions:
      "Escreva-o agora: não fica guardado e não volta a aparecer. Sem ele, ninguém abre o pacote. Entregue-o a quem o vai receber por outra via, e nunca junto com o ficheiro.",
    codeDone: "Já o escrevi",
    cancel: "Cancelar a exportação",
    cancelHint: "O que já se escreveu no destino é apagado.",
    failed: (file: string, { detail, objectId, fileLeft }: CustodyEntry) => {
      const left = fileLeft
        ? `. Pode ter ficado no destino um ficheiro incompleto, com evidência: apague ${file} à mão`
        : ", e não ficou nenhum ficheiro";
      return `O pacote não saiu${left}. Motivo: ${packageFailure(detail, objectId)}.`;
    },
    unrecorded: (file: string) =>
      `A exportação acabou, mas o resultado não ficou registado no caso. Não entregue ${file} sem o verificar com o forensight-verify; se ele o recusar, apague-o.`,
    back: "Voltar à escolha",
    done: {
      REPORT: (file: string) =>
        `Relatório guardado como ${file}. Entregue também o hash, por outra via: quem o recebe confirma com ele que o ficheiro não mudou.`,
      EVIDENCE_PACKAGE: (file: string) =>
        `Pacote guardado como ${file}. Entregue também o hash, por outra via: o forensight-verify mostra-o, e quem recebe o pacote confirma que é igual.`,
    } satisfies Record<ExportKind, (file: string) => string>,
    pdf: (file: string) => `O mesmo, para ler e imprimir, está em ${file}. SHA-256 do PDF:`,
    hash: { REPORT: "SHA-256:", EVIDENCE_PACKAGE: "SHA-256 do manifesto:" },
    unsigned:
      "O relatório saiu e ficou registado, mas não se conseguiu assinar um ponto de controlo. Veja os avisos dos pontos de controlo e tente assinar um agora.",
  },
  checkpoints: {
    heading: "Pontos de controlo",
    unanchored: (events: number, since: string | null) => {
      if (events === 0) return "Nenhum evento por ancorar.";
      const count =
        events === 1
          ? "1 evento por ancorar"
          : `${String(events)} eventos por ancorar`;
      return `${count}${since === null ? "" : `, desde ${when(since)}`}. Quem controlar este computador pode alterá-los sem deixar rasto, até guardar um ponto de controlo fora dele e o declarar aqui. Essa declaração também é um evento, por isso há sempre pelo menos um.`;
    },
    standing: {
      REGRESSED:
        "Esta custódia já não tem o último ponto que este computador assinou: perdeu eventos, ou tem outros no lugar deles. Pode ter sido reposta uma cópia antiga do caso. Compare-a com um ponto de controlo guardado fora daqui.",
      DAMAGED:
        "O registo do que este computador já assinou neste caso está danificado ou incompleto. Compare a custódia com um ponto de controlo guardado fora daqui.",
      UNKNOWN:
        "Não se conseguiu confirmar se a custódia ainda tem o último ponto assinado. Volte a abrir o caso.",
    },
    checkpoint: ({ seq, createdAt, anchor }: CheckpointView) =>
      `Até ao evento ${String(seq)}, assinado em ${when(createdAt)}. ${
        anchor
          ? `${anchor.by} declarou, em ${when(anchor.at)}, que o guardou em: ${anchor.location}`
          : "Ainda não foi declarado fora deste computador."
      } `,
    save: "Guardar em ficheiro",
    saved: (file: string) =>
      `Guardado como ${file}. Leve-o para fora deste computador, numa pen ou impresso, e só depois declare onde ficou.`,
    declare: "Já o guardei fora deste computador",
    declareTitle: (seq: number) =>
      `Declarar onde ficou o ponto de controlo do evento ${String(seq)}`,
    declareSubmit: "Declarar",
    location: "Onde ficou guardado",
    locationHint:
      "Por exemplo, o cofre, o processo em papel ou a pen, e com quem. Não se consegue confirmar: fica registado que o declarou.",
    sign: "Assinar um ponto de controlo agora",
    compare: "Comparar com um ponto de controlo guardado",
    unknownSigner:
      "Atenção: este ficheiro foi assinado com uma chave que o caso não conhece. Pode ter sido feito por outra pessoa, ou o caso ter sido reposto de uma cópia antiga: confirme de onde veio antes de tirar conclusões.",
    earlier: "Mostrar pontos de controlo anteriores",
    compared: {
      MATCHES: (seq: number, total: number) =>
        `Confere: a custódia é a mesma até ao evento ${String(seq)}.${total > seq ? " O ponto de controlo não cobre os que vieram depois." : ""}`,
      TRUNCATED: (seq: number, total: number) =>
        `Não confere: o ponto de controlo cobre ${String(seq)} eventos e a custódia só tem ${String(total)}. Faltam os últimos.`,
      DIFFERENT: (seq: number) =>
        `Não confere: até ao evento ${String(seq)}, a custódia não é a que foi assinada. Foi alterada ou substituída.`,
    },
  },
  evidence: {
    backup: "Backup de iPhone",
    backupHint: (path: string) =>
      `Esta importação tem um backup de iPhone, em ${path.replace(/[/\\]Manifest\.db$/, "")}. Abra-o para ver os ficheiros com o nome que tinham no telefone.`,
    backupPassword: "Palavra-passe do backup, se estiver cifrado",
    backupPasswordHint:
      "A que se definiu ao cifrar o backup no computador. Não fica guardada. Um backup recente pode demorar alguns segundos a abrir.",
    openBackup: "Abrir o backup",
    copy: "Cópia cifrada do WhatsApp",
    copyHint:
      "Esta importação tem cópias que o WhatsApp guarda cifradas no telefone. Só se abrem com a chave delas: a aplicação não a procura nem a tenta adivinhar.",
    copyFile: "Cópia",
    chooseCopy: "Escolha a cópia",
    copyFileHint:
      "«msgstore.db» é a mais recente. As que têm uma data são de dias anteriores, e podem ter mensagens que já foram apagadas.",
    keyFile: "Ficheiro da chave",
    noKeyFile: "Nenhum: escrevo a chave",
    keyFileHint:
      "Para «crypt14», o ficheiro «key» do WhatsApp; para «crypt15», o «encrypted_backup.key». Só aparecem aqui se já estiverem importados neste caso.",
    key: "Ou a chave de 64 algarismos e letras",
    keyHint:
      "Só para «crypt15». É a que o WhatsApp mostra quando se liga a cópia cifrada de ponta a ponta com uma chave. Não fica guardada. Uma cópia protegida com palavra-passe ou com uma chave de acesso não se abre aqui.",
    oneKey: "Escolha o ficheiro da chave, ou escreva a chave: uma das duas coisas, e só uma.",
    openCopy: "Abrir a cópia",
    empty: "Ainda não foi importado nada.",
    noFiles: "Ainda não há ficheiros nesta importação.",
    sources: "Importações",
    detail: "Pormenor",
    file: "Ficheiro",
    name: "Nome",
    pathOf: "Caminho",
    original: "Nome no telefone",
    size: "Tamanho",
    acquiredAt: "Adquirido em",
    incidentName: "Incidente",
    backToImport: "Ver a importação",
    /** O nome curto: o fim do caminho, ou o que se perguntou ao telefone. */
    nameOf: (path: string) =>
      queries.get(path) ?? path.replace(/[/\\]+$/, "").split(/[/\\]/).at(-1) ?? path,
    view: "Que ficheiros se veem",
    viewAll: (count: number) => `Todos (${number.format(count)})`,
    viewAcquired: (count: number) => `Só os adquiridos (${number.format(count)})`,
    /** Em poucas letras, para uma lista. O texto inteiro é `statusOf`. */
    short: {
      RUNNING: "A importar",
      COMPLETED: "Completa",
      PARTIAL: "Parcial",
      FAILED: "Falhou",
      CANCELLING: "A cancelar",
      CANCELLED: "Cancelada",
      INTERRUPTED: "Interrompida",
    } satisfies Record<ImportStatus, string>,
    shortVoided: "Anulada",
    result: "Resultado",
    bytes,
    /** Para uma coluna estreita: os bytes certos estão no pormenor. */
    about,
    choose: "Importar ficheiro",
    chooseFolder: "Importar pasta",
    origins: "De onde vem a evidência",
    fileHint: "Um ficheiro deste computador, de um disco ou de uma pen.",
    folderHint: "Uma pasta e o que está dentro dela, como a de um backup de iPhone.",
    deviceHint: "Um Android ou um iPhone, ligado a este computador por cabo USB.",
    steps: "Passos",
    stepNames: ["Escolher a origem", "Descrever", "Rever o plano", "Importar"],
    choosing: "A ver o que há para importar…",
    chooseDevice: "Extrair de um telefone",
    connecting:
      "A ligar ao telefone. Desbloqueie-o e aceite o que ele perguntar: num Android, «Permitir depuração USB?», com «Permitir sempre»; num iPhone, «Confiar neste computador?», com o código dele. Depois espere: com muitos ficheiros, ver o que há demora alguns minutos.",
    deviceHelp: "Como preparar o telefone",
    androidHelp: "Android",
    iphoneHelp: "iPhone",
    iphoneSteps: [
      "No Windows, instale primeiro o programa da Apple: «Dispositivos Apple», da Microsoft Store, ou o iTunes. Num Mac não falta nada.",
      "Ligue o iPhone a este computador com um cabo que passe dados, e desbloqueie-o.",
      "Toque em «Confiar» quando ele perguntar, e escreva o código do iPhone. É preciso saber esse código.",
      "Um backup grande demora horas. Mantenha o iPhone desbloqueado e a carregar: em Definições › Ecrã e brilho › Bloqueio automático, escolha «Nunca», e reponha o que lá estava no fim.",
      "No fim, se quiser que ele deixe de confiar neste computador: Definições › Geral › Transferir ou repor o iPhone › Repor › Repor localização e privacidade. Isso repõe também as permissões das aplicações.",
    ],
    deviceSteps: [
      "No telefone, abra Definições › Acerca do telefone › Informações do software e toque sete vezes em «Número de compilação». O caminho pode mudar com a marca.",
      "Volte às Definições, abra «Opções de programador» e ligue «Depuração USB».",
      "Ligue o telefone a este computador com um cabo que passe dados, e mantenha-o desbloqueado.",
      "No fim, nas «Opções de programador», escolha «Revogar autorizações de depuração USB» e volte a desligar a «Depuração USB». Sem isso, o telefone continua a confiar neste computador.",
    ],
    device: "Telefone",
    system: "Sistema",
    systemOf: ({ androidVersion, securityPatch, iphone }: DeviceView) =>
      iphone ? `iOS ${iphone.iosVersion}` : [`Android ${androidVersion}`, securityPatch && `atualização de segurança de ${securityPatch}`]
        .filter(Boolean)
        .join(", "),
    serial: "Número de série",
    clock: "Relógios",
    clockOf: ({ clockMs, workstationClockMs }: DeviceView) => {
      const at = (ms: number | null) =>
        ms === null ? "não se sabe" : exactTime.format(new Date(ms));
      const apart =
        clockMs === null || workstationClockMs === null
          ? null
          : Math.round(Math.abs(clockMs - workstationClockMs) / 1000);
      return [
        `telefone: ${at(clockMs)}`,
        `este computador: ${at(workstationClockMs)}`,
        apart !== null &&
          (apart > 5
            ? `diferença de ${number.format(apart)} segundos`
            : "sem diferença que conte"),
      ]
        .filter(Boolean)
        .join("; ");
    },
    otherUsers: (count: number | null) =>
      count === null
        ? "O telefone não disse se tem outros utilizadores ou perfis além do principal. Se tiver, o que lá está não sai."
        : `Este telefone tem mais ${count === 1 ? "1 utilizador ou perfil" : `${number.format(count)} utilizadores ou perfis`} além do principal. O programa só lê o principal: o que está ${count === 1 ? "no outro" : "nos outros"} não sai, e não se sabe o que é. Fica registado.`,
    areas: "O que se extrai",
    areaOf: ({ area, files: count, sizeBytes, rejected }: DeviceAreaView) =>
      area === "RECORDS"
        ? areaNames[area]
        : `${areaNames[area]} (${files(count)}, ${about(sizeBytes)}${rejected === 0 ? "" : `; itens que não se podem ler: ${number.format(rejected)}`})`,
    noArea: "Escolha pelo menos uma parte do telefone.",
    deviceLimits:
      "Sai o que o Android deixa ler por esta ligação. O programa só pede leituras: não instala, não muda nem apaga nada do que lá está. O telefone guarda que aceitou este computador, se marcou «Permitir sempre». As mensagens e chamadas já apagadas e a pasta privada do WhatsApp não saem assim. As cópias cifradas do WhatsApp saem, e abrem-se depois com a chave dele. Das MMS saem os dados, mas ainda não se mostram como mensagens nem trazem as fotografias. Outros perfis do telefone, como o perfil de trabalho ou o das aplicações duplicadas, também não saem.",
    wholeBackup: "Um backup completo do iPhone",
    iphonePassword: ({ encryptsBackup }: IphoneView) =>
      encryptsBackup === null
        ? "O iPhone não disse se já tem uma palavra-passe do backup. Se tiver, é precisa para abrir o backup: a aplicação não a tenta adivinhar nem a muda."
        : encryptsBackup
          ? "Este iPhone já tem uma palavra-passe do backup, posta por quem o usa. O backup sai cifrado com ela, e só se abre com ela: a aplicação não a tenta adivinhar nem a muda. Extraia na mesma, e peça-a."
          : "Este iPhone não tem palavra-passe do backup. Por isso, a Apple deixa de fora o registo de chamadas, as palavras-passe guardadas e os dados de saúde. As mensagens, o WhatsApp, os contactos e as fotografias saem, se estiverem no telefone.",
    iphoneSize: ({ usedBytes }: IphoneView) =>
      `${usedBytes === null ? "" : `O telefone tem ${about(usedBytes)} ocupados, e o backup pode chegar perto disso. `}Pode demorar horas. Só se sabe que ficheiros há à medida que chegam, e cada um é selado logo.`,
    iphoneCode:
      "Ao começar, o iPhone pode pedir o código dele no ecrã. Sem isso, o backup não começa: fique ao pé dele. E mantenha-o desbloqueado até ao fim: se se bloquear, o backup pode parar.",
    temporaryPassword: "Pôr uma palavra-passe temporária, para saírem também as chamadas",
    temporaryHint:
      "Com uma palavra-passe, a Apple inclui no backup o registo de chamadas, as palavras-passe guardadas e os dados de saúde. O programa gera uma, guarda-a neste caso, põe-na no iPhone e tira-a no fim. É uma alteração no telefone, e fica na custódia. O iPhone pode pedir o código dele para a pôr e para a tirar: fique ao pé dele também no fim.",
    temporaryAccepted:
      "Vai pôr-se no iPhone uma palavra-passe do backup temporária, gerada pelo programa, e tirá-la no fim. O iPhone pode pedir o código dele nas duas vezes: fique ao pé dele também no fim.",
    temporaryOn:
      "O iPhone tem, ou vai ter, a palavra-passe temporária do backup. O programa tira-a no fim, ou se cancelar. O iPhone pode pedir o código dele para a pôr e para a tirar: escreva-o, e mantenha-o desbloqueado e ligado ao cabo. Não feche a aplicação antes disso, ou a palavra-passe pode ficar no telefone.",
    temporaryShown: "Palavra-passe temporária do backup",
    temporaryUsed: "Abre-se com a palavra-passe temporária, que já está neste caso.",
    removePassword: "Tirar a palavra-passe agora",
    removePasswordHint:
      "Ligue o iPhone desta extração por cabo e desbloqueie-o. Ele pode pedir o código para a tirar.",
    temporaryWhere: (title: string) =>
      `A palavra-passe temporária pode ter ficado no iPhone de «${title}». Antes de o devolver, veja em «Evidência» como a tirar.`,
    temporaryLeft:
      "A palavra-passe temporária pode ter ficado no iPhone. Para a tirar sem este programa, ligue o iPhone a um computador e abra-o no Finder, na aplicação «Dispositivos Apple» ou no iTunes; em Cópias de segurança, desligue «Encriptar cópia de segurança local» e escreva a palavra-passe que está acima. Se a opção já estiver desligada, não há nada a tirar.",
    iphoneLimits:
      "Sai o que a Apple põe num backup. O programa não instala nada, nem muda nem apaga os dados que lá estão. O iPhone guarda que confia neste computador. As fotografias que só estão no iCloud, o correio e os ficheiros que as aplicações excluem do backup não saem. O que já foi apagado procura-se depois, ao analisar as bases de dados.",
    sizeLater:
      "O tamanho das mensagens, das chamadas e dos contactos só se sabe depois de lidos, e não está contado aqui.",
    keepConnected: "Até ao fim, mantenha o telefone ligado ao cabo e com bateria.",
    analysedAfter:
      "No fim, os contactos, as SMS e as chamadas são analisados sem ser preciso pedir. Se a sessão estiver bloqueada, a análise começa quando a desbloquear. A cópia do WhatsApp abre-se depois, com a chave dela.",
    leftBehind: "Escolheu deixar no telefone, e fica registado:",
    query: (path: string) => {
      const name = queries.get(path);
      return name === undefined ? path : `${name} (${path})`;
    },
    list: (total: number) => `Lista de ficheiros (${number.format(total)})`,
    last: "Última importação",
    seeLast: "Ver a evidência",
    answers: "SMS, chamadas e contactos do telefone",
    answersHint:
      "Analise cada um para os ver neste caso. Os contactos dão nome aos números das mensagens e das chamadas.",
    analyseAnswer: (path: string) => `Analisar: ${queries.get(path) ?? path}`,
    describe: "Descrever a origem",
    files,
    chosen: (name: string, count: number, size: number) =>
      `${name} (${files(count)}, ${bytes(size)})`,
    path: "Origem no computador",
    content: "Conteúdo",
    groups: (count: number) =>
      count === 1
        ? "1 base de dados com ficheiros auxiliares, que ficam ligados"
        : `${number.format(count)} bases de dados com ficheiros auxiliares, que ficam ligados`,
    rejected: (count: number) =>
      count === 1
        ? "Atenção: 1 item não vai ser importado"
        : `Atenção: ${number.format(count)} itens não vão ser importados`,
    rejectedMore: (count: number) =>
      `E mais ${number.format(count)}. No fim da importação, veem-se todos na lista de evidência.`,
    reason: (code: string) => reasons.get(code) ?? code,
    source: "Origem",
    sourceHint: "De onde vem isto. Fica na cadeia de custódia.",
    purpose: "Finalidade",
    purposeOptional: "Finalidade (opcional)",
    reference: "Referência da autorização",
    referenceOptional: "Referência da autorização (opcional)",
    freeHint:
      "Texto livre. O programa não verifica a autorização nem a exige.",
    notGiven: "Não indicada",
    review: "Continuar: rever o plano",
    plan: "Plano da importação",
    planLarge:
      "São muitos ficheiros. A importação pode demorar horas, e é provável que o caso fique grande demais para se exportar num só pacote de evidência ou relatório. Se puder, importe só as pastas de que precisa.",
    planHint:
      "Confirme que é isto que quer importar e que os dados estão certos: depois não se podem corrigir. Os ficheiros originais só são lidos, nunca alterados. Fica registado que foi você quem confirmou, e não que outra pessoa aprovou.",
    planHash: "Código do plano",
    confirm: "Confirmar e importar",
    activities: {
      IMPORT: {
        name: "A importar",
        running: (percent) => `Há uma importação a correr: ${String(percent)}%.`,
      },
      RECOVERY: {
        name: "A apurar uma importação",
        running: (percent) =>
          `Está a ser apurado o que ficou de uma importação interrompida: ${String(percent)}%.`,
      },
      VERIFICATION: {
        name: "A verificar",
        running: (percent) =>
          `Há uma verificação a correr: ${String(percent)}%. Só depois se pode importar ou verificar outra vez.`,
      },
      EXPORT: {
        name: "A exportar",
        running: (percent) => `Há um pacote a ser exportado: ${String(percent)}%.`,
      },
      ANALYSIS: {
        name: "A analisar",
        running: (percent) =>
          `Há uma análise a correr: já leu ${String(percent)}%.`,
      },
      IDENTIFICATION: {
        name: "A identificar ficheiros",
        running: (percent) => `Há uma identificação de ficheiros a correr: ${String(percent)}%.`,
      },
      DOCUMENTS: {
        name: "A ler documentos",
        running: (percent) => `Há uma leitura de documentos a correr: ${String(percent)}%.`,
      },
      COMPARISON: {
        name: "A comparar imagens",
        running: (percent) => `Há uma comparação de imagens a correr: ${String(percent)}%.`,
      },
    } satisfies Record<
      ActivityKind,
      { name: string; running: (percent: number) => string }
    >,
    keepOpen:
      "Pode continuar a trabalhar, bloquear a sessão ou sair dela, mas não feche a aplicação.",
    verification: "Integridade da evidência",
    neverVerified: "Ainda não foi feita nenhuma verificação.",
    verifyCase: "Verificar todo o caso",
    verifyHint:
      "Volta a ler do disco cada objeto selado e compara-o com o que ficou registado. Pode demorar.",
    verify: "Verificar",
    cancelVerification: "Cancelar a verificação",
    cancelVerificationHint:
      "O que já se encontrou fica registado, e a verificação fica como incompleta.",
    earlierVerifications: "Verificações anteriores",
    unrecorded: (failed: number) =>
      `Atenção: a última verificação não ficou registada no caso, e os resultados que estão em «Evidência» são de verificações anteriores. ${failed === 0 ? "Não encontrou problemas até onde chegou" : `${number.format(failed)} ${failed === 1 ? "objeto não estava" : "objetos não estavam"} como ${failed === 1 ? "foi selado" : "foram selados"}`}. Veja se há espaço no disco e verifique outra vez todo o caso antes de fechar a aplicação, que esquece este aviso.`,
    incidents: (count: number) =>
      `Atenção: ${number.format(count)} ${count === 1 ? "objeto selado não passou" : "objetos selados não passaram"} numa verificação. ${count === 1 ? "Está marcado" : "Estão marcados"} na lista de «Evidência», antes dos outros. Este aviso fica mesmo que uma verificação posterior corra bem.`,
    incident: (incident: IncidentView) =>
      `Incidente de integridade em ${dateTime.format(new Date(incident.detectedAt))}, numa verificação de ${incident.detectedBy}: ${reasons.get(incident.reasonCode) ?? incident.reasonCode}.`,
    verified: (item: VerificationView) => {
      const objects = (count: number) =>
        `${number.format(count)} ${count === 1 ? "objeto" : "objetos"}`;
      const reached = {
        COMPLETED: `${objects(item.checked)} de ${number.format(item.total)}`,
        CANCELLED: `cancelada, só chegou a ${objects(item.checked)} de ${number.format(item.total)}`,
        INTERRUPTED: `interrompida, só chegou a ${objects(item.checked)} de ${number.format(item.total)}`,
      }[item.result];
      const failed =
        item.failed > 0
          ? `${number.format(item.failed)} com incidente`
          : item.checked > 0 && "sem incidentes";
      const left =
        item.quarantined > 0 &&
        `${number.format(item.quarantined)} em quarentena não ${item.quarantined === 1 ? "foi verificado" : "foram verificados"}`;
      const result = [reached, failed, left].filter(Boolean).join("; ");
      return `${item.path ?? "Todo o caso"}, em ${dateTime.format(new Date(item.finishedAt))}, por ${item.verifiedBy}: ${result}.`;
    },
    cancel: "Cancelar a importação",
    cancelHint:
      "O que já está selado fica no caso. O resto não é importado, e a lista mostra o que faltou.",
    cancelling: "A cancelar. Espere que o ficheiro em curso acabe de ser tratado.",
    statuses: {
      RUNNING: "A importar",
      COMPLETED: "Completa",
      PARTIAL: "Parcial: nem tudo foi importado",
      FAILED: "Falhou: nada foi importado",
      CANCELLING: "A cancelar",
      CANCELLED: "Cancelada",
      INTERRUPTED: "Interrompida antes de acabar",
    } satisfies Record<ImportStatus, string>,
    statusOf: (item: ImportView): string =>
      item.status === "PARTIAL" && item.acquired === item.total
        ? "Parcial: foi interrompida, mas todos os ficheiros ficaram selados"
        : messages.evidence.statuses[item.status],
    unresolved: (count: number | null) =>
      count === null
        ? "Não se conseguiu ver se ficou alguma coisa por apurar no cofre deste caso. Volte a abri-lo daqui a pouco."
        : `${number.format(count)} ${count === 1 ? "objeto do cofre está" : "objetos do cofre estão"} por apurar neste caso, e não ${count === 1 ? "conta" : "contam"} como evidência. Nada foi apagado. Reinicie a aplicação e volte a abrir o caso; se o aviso continuar, peça apoio antes de repetir a importação.`,
    readImages: (count: number) =>
      `Ler data, local e câmara de ${number.format(count)} ${count === 1 ? "imagem" : "imagens"}`,
    readImagesHint:
      "Lê o EXIF das imagens desta importação que ainda não se leram. Se forem muitas, leem-se por partes. As que o conteúdo já disse que são imagens vêm primeiro; as que só o nome diz que são ficam para um segundo pedido. Enquanto faltar alguma, volta a aparecer este botão.",
    identify: {
      title: "Tipos de ficheiro, pelo conteúdo",
      none: "Ainda não se identificou nenhum ficheiro desta importação.",
      incomplete: "Estes números ainda não são de todos os ficheiros.",
      identified: "Identificados",
      pending: "Por identificar",
      pendingHint:
        "Se um pedido chegou ao fim e ainda restam aqui, fora os que não se leram, o leitor falhou com eles, ou parou antes de lá chegar. Pedir outra vez continua.",
      count: (count: number) => number.format(count),
      files: (count: number) => files(count),
      categories: new Map([
        ["IMAGE", "Imagens"],
        ["VIDEO", "Vídeos, e som em MP4 ou 3GP"],
        ["AUDIO", "Áudio"],
        ["DOCUMENT", "Documentos"],
        ["ARCHIVE", "Arquivos, como ZIP"],
        ["DATABASE", "Bases de dados e listas de propriedades"],
        ["TEXT", "Texto"],
        ["APP", "Aplicações Android"],
        ["UNKNOWN", "Não reconhecidos"],
      ]),
      empty: "Vazios",
      mismatched: "Extensão diferente",
      mismatchedHint: (count: number) =>
        `A extensão não condiz com o conteúdo. Acontece também quando uma aplicação guarda ${count === 1 ? "o ficheiro" : "os ficheiros"} com outro nome.`,
      noExtension: "Sem extensão",
      encrypted: "Cifrados",
      encryptedHint:
        "Vê-se na própria estrutura do ficheiro. Num arquivo, pode ser só uma parte do que lá está.",
      possible: "Possível cifra",
      possibleHint:
        "Não se reconhece o formato, e os dados parecem ao acaso. Pode ser cifra, ou só compressão.",
      cipher: "Cifra",
      notSeen: "Sem sinais vistos",
      notSeenHint: "Não quer dizer que não haja.",
      partial: "Vistos em parte",
      partialHint: (count: number) =>
        `Reconheceu-se o formato, mas ${count === 1 ? "ao ficheiro falta" : "aos ficheiros falta"} uma parte, ou não se leu tudo o que podia dizer mais.`,
      unreadable: "Não se leram",
      unreadableHint: (count: number) =>
        `O cofre não ${count === 1 ? "o" : "os"} deu. ${count === 1 ? "Conta" : "Contam"} em «Por identificar», e ${count === 1 ? "volta a tentar-se" : "voltam a tentar-se"} quando se pedir outra vez. Verifique a integridade ${count === 1 ? "dele" : "deles"}.`,
      notOpened: "Backup por abrir",
      notOpenedHint: (count: number) =>
        `${count === 1 ? "É" : "São"} de um backup de iPhone por abrir ou incompleto. Sem o abrir, não se sabe se ${count === 1 ? "está cifrado" : "estão cifrados"}, e por isso não se ${count === 1 ? "identifica" : "identificam"}.`,
      noKey: "Sem chave",
      noKeyHint: (count: number) =>
        `${count === 1 ? "É" : "São"} de um backup de iPhone já aberto, mas não há chave para ${count === 1 ? "o" : "os"} ler aqui. Não se ${count === 1 ? "identifica" : "identificam"}.`,
      start: (count: number) => `Identificar ${files(count)} pelo conteúdo`,
      startHint:
        "Vê o que cada ficheiro é pelo que tem dentro, e não pelo nome. Se forem muitos, lê-os por partes, umas a seguir às outras, até ao fim.",
      startLimits:
        "Só corre um trabalho de cada vez: até acabar, não se pode importar, verificar nem analisar outra coisa. Pode parar quando quiser. Pedir outra vez continua: só os últimos ficheiros podem ter de se ler de novo.",
      startWaits:
        "Se a sessão se bloquear (10 minutos sem uso), a parte em curso acaba, e o resto espera que a mesma pessoa volte.",
      elsewhere:
        "Está a correr um trabalho noutro caso. Só depois de ele acabar se podem identificar os ficheiros desta importação.",
      /** Ao contrário dos outros trabalhos, este tem partes, e a seguinte só começa com a pessoa cá. */
      waits:
        "Pode ver o resto do caso. Se a sessão se bloquear (10 minutos sem uso) ou sair dela, a parte em curso acaba, e o resto espera que a mesma pessoa volte. Não feche a aplicação.",
      stop: "Parar a identificação",
      stopHint: "Pedir outra vez continua: só os últimos ficheiros podem ter de se ler de novo.",
    },
    documents: {
      title: "Texto dos documentos",
      /** Só se lê o que já se identificou. */
      unidentified: (count: number) =>
        `${files(count)} desta importação ainda não ${count === 1 ? "se identificou" : "se identificaram"} pelo conteúdo, e pode haver documentos entre eles. Identifique-os primeiro.`,
      nothing: "Nenhum dos ficheiros já identificados é um documento, texto simples ou um arquivo.",
      read: "Lidos",
      listed: "Arquivos ZIP listados",
      listedHint: "Vê-se o que têm dentro. Nada se abre, nem um arquivo que esteja dentro de outro.",
      pending: "Por ler",
      count: (count: number) => number.format(count),
      empty: "Sem texto nenhum",
      emptyHint:
        "Leram-se por inteiro. Podem estar em branco, ou ter só imagens ou desenhos: um PDF assim pode ser digitalizado. O texto que está numa imagem não se lê (não se faz OCR).",
      encrypted: "Com palavra-passe",
      encryptedHint: "Não se leem, e não se tenta nenhuma palavra-passe, nem a vazia.",
      cut: "Lidos até ao limite",
      cutHint: "São grandes de mais: falta uma parte do texto, ou da lista.",
      damaged: "Com partes estragadas",
      damagedHint: "Uma parte não se percebeu. O resto leu-se.",
      unreadable: "Não se leram",
      unreadableHint:
        "O cofre não os deu. Contam em «Por ler», e voltam a tentar-se quando se pedir outra vez. Verifique a integridade.",
      unsupported: "DOC, XLS, PPT, RTF e ODF",
      unsupportedHint: "Não se leem.",
      archives: "Outros arquivos e aplicações",
      archivesHint: "Só se lista o que têm os ZIP.",
      unrecognised: "Não reconhecidos",
      unrecognisedHint:
        "Não se sabe o que são. Podem ser texto noutra codificação, como Windows-1252, que ainda não se lê.",
      start: (count: number) => `Ler ${count === 1 ? "1 documento" : `${number.format(count)} documentos`}`,
      startHint:
        "Lê o texto e os dados de PDF, DOCX, XLSX, PPTX e texto simples em UTF-8 ou UTF-16, e a lista do que há nos ZIP. O texto fica guardado no caso, que cresce com isso.",
      startLimits:
        "Só corre um trabalho de cada vez: até acabar, não se pode importar, verificar nem analisar outra coisa. Pode parar quando quiser. Pedir outra vez continua: só os últimos ficheiros podem ter de se ler de novo.",
      startWaits:
        "Se a sessão se bloquear (10 minutos sem uso), a parte em curso acaba, e o resto espera que a mesma pessoa volte.",
      elsewhere:
        "Está a correr um trabalho noutro caso. Só depois de ele acabar se podem ler os documentos desta importação.",
      stop: "Parar a leitura",
      stopHint: "Pedir outra vez continua: só os últimos ficheiros podem ter de se ler de novo.",
    },
    /** Um só documento, no pormenor de um ficheiro. */
    document: {
      title: "Texto do ficheiro",
      list: "O que há dentro",
      states: {
        NOT_IDENTIFIED:
          "Ainda não se sabe o que este ficheiro é. Se for um documento, o texto só se lê depois de se identificarem os ficheiros da importação.",
        PENDING:
          "Pode ler-se, e ainda não se leu. O botão que lê os documentos está na importação. Se já se pediu e chegou ao fim, o leitor falhou com este ficheiro, ou parou antes de lá chegar. Pedir outra vez continua.",
        READ: null,
        ENCRYPTED: "Está cifrado com uma palavra-passe. Não se lê, e não se tenta nenhuma, nem a vazia.",
        UNREADABLE: "O cofre não deu este ficheiro. Verifique a integridade dele.",
        UNSUPPORTED: "É um documento de um formato que não se lê: DOC, XLS, PPT, RTF ou ODF.",
        ARCHIVE_NOT_LISTED: "É um arquivo ou uma aplicação. Só se lista o que têm os ZIP.",
        UNRECOGNISED:
          "Não se reconheceu o formato. Pode ser texto noutra codificação, como Windows-1252, que ainda não se lê.",
        NOT_A_DOCUMENT: null,
      } satisfies Record<DocumentState, string | null>,
      empty: "Não tem texto nenhum. Pode ter imagens, e o texto que está numa imagem não se lê.",
      scanned:
        "Leu-se por inteiro, e não tem texto nenhum. Pode ser digitalizado, se as páginas são imagens, ou estar em branco, ou só ter desenhos. O texto de uma imagem não foi lido por OCR.",
      unknownLetters:
        "Há letras que o ficheiro não diz quais são. No lugar de cada uma, ou de várias seguidas, está «\uFFFD». Veja o documento original.",
      emptyArchive: "Não tem nada dentro.",
      cut: "É grande de mais: leu-se até ao limite, e falta o resto.",
      damaged: "Uma parte está estragada ou não se percebe. Mostra-se o que se leu.",
      overlaps:
        "Há ficheiros a ocupar o mesmo espaço dentro deste, o que os programas normais não fazem. Pode ter sido feito para enganar quem o abre.",
      /** O que não se lê de cada formato, e o que se vê diferente do que o programa mostra. */
      limits: new Map([
        [
          "DOCX",
          "As páginas são as que o ficheiro marca, e podem não ser as que se veem no Word. Não se leem gráficos, desenhos, objetos incorporados nem o endereço das ligações. Uma parte escrita de duas maneiras, para programas novos e velhos, aparece das duas se não dizem o mesmo; o Word só mostra uma.",
        ],
        [
          "XLSX",
          "Uma data aparece como o número que o ficheiro guarda. Não se leem fórmulas, gráficos, caixas de texto, cabeçalhos e rodapés de impressão, nem objetos incorporados. Uma folha escondida lê-se como as outras.",
        ],
        [
          "PPTX",
          "Não se leem gráficos, desenhos nem objetos incorporados. Um diapositivo escondido lê-se como os outros. Uma parte escrita de duas maneiras, para programas novos e velhos, aparece das duas se não dizem o mesmo; o PowerPoint só mostra uma.",
        ],
        [
          "PDF",
          "O texto vem pela ordem em que o ficheiro o desenha, e pode não ser a que se vê. Também se lê o que está escondido, como o texto por baixo de uma digitalização. Uma página que não apareça aqui não tem texto: pode ser uma imagem, e não foi lida por OCR. O valor de um campo aparece à parte se o desenho dele não diz só isso, e sem página se o campo não está em nenhuma. De uma assinatura digital só se lê o que lá está escrito (quem assinou, porquê, onde e quando), e não se verifica se é válida. Não se leem ficheiros anexos, formulários XFA, metadados XMP, o texto alternativo do que está desenhado (ActualText), nem o que foi substituído por uma versão mais nova do mesmo ficheiro. Se alguém juntou outro PDF ao fim deste, pode não se dizer.",
        ],
        [
          "ZIP",
          "Os nomes, os tamanhos e as datas são os que o arquivo declara. Uma data não diz o fuso. Nada se abre, nem um arquivo que esteja dentro de outro.",
        ],
      ]),
      parts: new Map([
        ["DOCX", "Páginas"],
        ["PDF", "Páginas"],
        ["XLSX", "Folhas"],
        ["PPTX", "Diapositivos"],
      ]),
      entries: "Ficheiros listados",
      noPages: "O documento não diz onde acabam as páginas.",
      metadata: new Map([
        ["TITLE", "Título"],
        ["SUBJECT", "Assunto"],
        ["CREATOR", "Autor"],
        ["KEYWORDS", "Palavras-chave"],
        ["DESCRIPTION", "Descrição"],
        ["CATEGORY", "Categoria"],
        ["LAST_MODIFIED_BY", "Modificado por"],
        ["REVISION", "Revisão"],
        ["CREATED", "Criado"],
        ["MODIFIED", "Modificado"],
        ["LAST_PRINTED", "Impresso"],
        ["APPLICATION", "Programa"],
        ["PRODUCER", "Programa que fez o PDF"],
        ["APPLICATION_VERSION", "Versão do programa"],
        ["COMPANY", "Organização"],
        ["MANAGER", "Responsável"],
        ["TEMPLATE", "Modelo"],
        ["PAGES", "Páginas, segundo o programa"],
        ["EDITING_MINUTES", "Minutos de edição"],
      ]),
      /** O que se reparou no ficheiro. */
      noticed: new Map<string, (value: string) => string>([
        [
          "TRAILING_BYTES",
          (value) =>
            `Há ${value} bytes a mais depois do fim do documento. Não se leem, os programas normais não os mostram, e podem esconder alguma coisa.`,
        ],
        [
          "OTHER_DOCUMENT",
          (value) => `Este ficheiro tem outro documento dentro (${value}), que não se lê aqui e que os programas normais não mostram.`,
        ],
      ]),
      metadataHint: "Escreveu-o o programa que fez o documento, e qualquer pessoa o pode mudar.",
      /** De onde vem um pedaço de texto. */
      place: ({ kind, part, name }: TextPlaceView): string => {
        const at = part === null ? "" : ` ${number.format(part)}`;
        switch (kind) {
          case "PAGE":
            return part === null ? "Texto" : `Página${at}`;
          case "SHEET":
            return `Folha${at}${name === null ? "" : `, «${name}»`}`;
          case "SLIDE":
            return `Diapositivo${at}`;
          case "SLIDE_NOTES":
            return `Notas do diapositivo${at}`;
          case "HEADER":
            return "Cabeçalho";
          case "FOOTER":
            return "Rodapé";
          case "NOTE":
            return "Notas de rodapé e finais";
          case "COMMENT":
            return `Comentário${name === null ? "" : `, ${name}`}${part === null ? "" : ` (${number.format(part)})`}`;
          case "FIELD":
            return `Campo preenchido${name === null ? "" : `, «${name}»`}${part === null ? "" : `, página${at}`}`;
          case "LINK":
            return `Endereço de uma ligação${part === null ? "" : `, página${at}`}`;
          case "LINK_TEXT":
            return `Descrição de uma ligação${part === null ? "" : `, página${at}`}`;
          case "OUTLINE":
            return "Marcadores";
          case "ENTRY":
            return "Dentro do arquivo";
          case "DELETED":
            return `Apagado ou movido, com o registo de alterações ligado${part === null ? "" : `, página${at}`}`;
          default:
            return `A partir da linha${at}`;
        }
      },
      entry: ({ size, packed, modified, encrypted, guessed }: ArchiveEntryView): string =>
        [
          bytes(size),
          `${bytes(packed)} no arquivo`,
          modified,
          encrypted && "com palavra-passe",
          guessed && "nome com letras adivinhadas",
        ]
          .filter(Boolean)
          .join("; "),
      more: "Mostrar mais",
    },
    catalogue: {
      title: "Filtrar os ficheiros",
      everywhere: "Todas as importações",
      everywhereHint: "Os ficheiros selados de todo o caso, sem os das importações anuladas.",
      choose: "Escolha um ficheiro para ver o que se sabe dele.",
      name: "Nome",
      nameHint:
        "Palavras que o nome ou o caminho têm, por qualquer ordem, sem contar com maiúsculas nem acentos. Num backup de iPhone já aberto, conta o nome que o ficheiro tinha no telefone.",
      category: "Tipo",
      contentHint: "Só encontram o que já se identificou pelo conteúdo.",
      copied: "Cópias idênticas",
      copiedHint:
        "Ficheiros com outro igual neste caso: o mesmo SHA-256 e o mesmo tamanho. Cada um continua na lista, com a sua origem.",
      kind: "Tipo",
      partial: "Leitura",
      import: "Importação",
      unknown: "Por identificar",
      unreadable: "Não se conseguiu ler",
      unreadableHint: "O cofre não o deu quando se tentou identificar. Verifique a integridade.",
      format: (code: string) =>
        code === "UNKNOWN" ? "Não reconhecido" : code === "EMPTY" ? "Vazio" : code,
      encrypted: "Cifrado",
      copies: (count: number) => `${number.format(count)} ${count === 1 ? "cópia" : "cópias"}`,
      found: (count: number) =>
        `${number.format(count)} ${count === 1 ? "ficheiro encontrado" : "ficheiros encontrados"}`,
      none: "Nenhum ficheiro serve.",
      unidentified: (count: number) =>
        `${count === 1 ? "Falta" : "Faltam"} identificar ${files(count)}. O tipo, a extensão e a cifra ${count === 1 ? "dele" : "deles"} ainda não se sabem, e esses filtros não ${count === 1 ? "o encontram" : "os encontram"}.`,
      uncompared: (count: number) =>
        `Não se ${count === 1 ? "pode" : "podem"} comparar ${files(count)}: ${count === 1 ? "é" : "são"} de um backup de iPhone cifrado, ou ainda por abrir. Pode haver outros que servem, sem se saber.`,
      same: (count: number) =>
        `${count === 1 ? "Há outro ficheiro igual" : `Há outros ${number.format(count)} ficheiros iguais`} a este no caso: o mesmo SHA-256 e o mesmo tamanho.`,
      noCopies: "Não há outro ficheiro igual a este no caso.",
      incomparable: {
        ENCRYPTED_BACKUP:
          "Não se podem comparar as cópias deste ficheiro. É de um backup cifrado de iPhone, em que cada ficheiro tem a sua chave: dois iguais ficam com bytes diferentes. Pode haver outros iguais, sem se saber.",
        UNOPENED_BACKUP:
          "É de um backup de iPhone por abrir, e não se sabe se está cifrado. Se estiver, pode haver outros iguais, sem se saber.",
      } satisfies Record<Incomparable, string>,
    },
    hashLists: {
      title: "Listas de hashes",
      hint: "Um ficheiro está numa lista se o SHA-256 dele lá estiver. A lista não diz o que o ficheiro é, e não estar em nenhuma não diz nada sobre ele.",
      nameOf: listName,
      joined: (list: HashListView) => `Lista junta: ${listCounts(list)}.`,
      summary: (list: HashListView) =>
        `${listCounts(list)}${list.used ? "" : ". Já não se usa"}`,
      counts: (list: HashListView) =>
        `${number.format(list.repeated)} ${list.repeated === 1 ? "linha repetida" : "linhas repetidas"}. ${number.format(list.invalid)} ${list.invalid === 1 ? "linha que não é um SHA-256, e que não se guardou" : "linhas que não são um SHA-256, e que não se guardaram"}.`,
      added: (list: HashListView) =>
        `Origem: ${list.origin}. Junta por ${list.addedBy}, ${dateTime.format(new Date(list.addedAt))}.`,
      file: "SHA-256 do ficheiro da lista:",
      stop: "Deixar de usar",
      again: "Voltar a usar",
      add: "Juntar uma lista",
      choose: "Escolher o ficheiro da lista",
      name: "Nome da lista",
      version: "Versão (opcional)",
      origin: "Origem da lista",
      originHint: "De quem veio. O nome, a versão e a origem ficam na cadeia de custódia.",
      fileHint: "Um ficheiro de texto com um SHA-256 em cada linha, sem o nome do ficheiro ao lado. Não serve MD5 nem SHA-1.",
      filter: "Lista de hashes",
      filterHint:
        "Ficheiros cujo SHA-256 está na lista. Estar nela não diz o que o ficheiro é, e não estar não diz nada sobre ele.",
      any: "Os que estão numa lista qualquer",
      badge: (lists: ListedInView[]) =>
        lists.length === 1 ? `Na lista ${lists.map(listName).join("")}` : `Em ${number.format(lists.length)} listas`,
      within: (list: ListedInView) => `Está na lista ${listName(list)}.`,
      nowhere: "Não está em nenhuma lista em uso. Isso não diz nada sobre o ficheiro.",
      incomparable: {
        ENCRYPTED_BACKUP:
          "Não se pode comparar com as listas. É de um backup cifrado de iPhone, e o SHA-256 que se guardou é o do ficheiro cifrado, e não o do original. Pode estar numa, sem se saber.",
        UNOPENED_BACKUP:
          "É de um backup de iPhone por abrir, e não se sabe se está cifrado. Se estiver, não se pode comparar com as listas.",
      } satisfies Record<Incomparable, string>,
    },
    status: "Estado",
    counts: (item: ImportView) =>
      [
        `${files(item.acquired, "selado", "selados")} de ${number.format(item.total)}`,
        item.failed > 0 && `${number.format(item.failed)} com problemas`,
      ]
        .filter(Boolean)
        .join("; "),
    problems: "Problemas",
    problem: ({ reasonCode, count }: ProblemView) =>
      `${number.format(count)} ${count === 1 ? "item" : "itens"}: ${reasonCode === null ? "motivo desconhecido" : (reasons.get(reasonCode) ?? reasonCode)}`,
    more: (left: number) => `Mostrar mais (faltam ${number.format(left)})`,
    moreLater: (left: number) =>
      `Faltam ${number.format(left)}, que pode ver quando a importação acabar.`,
    title: (source: string, at: string) => `${source}, ${dateTime.format(new Date(at))}`,
    operator: "Importado por",
    voided: (mark: VoidView) =>
      `Importação anulada em ${dateTime.format(new Date(mark.at))}, por ${mark.by}. O conteúdo não se abre nem sai em relatórios ou pacotes de evidência. Nada foi apagado. Motivo: ${mark.reason}`,
    voidImport: "Anular a importação",
    voidImportHint:
      "Para uma importação feita por engano. O conteúdo deixa de se poder abrir na aplicação, mas nada é apagado, e pode desfazer a anulação.",
    restoreImport: "Desfazer a anulação",
    restoreImportHint:
      "O conteúdo volta a contar como antes. A anulação e o motivo continuam na cadeia de custódia.",
    outcome: (status: ImportStatus, item: ImportItemView) => {
      if (item.evidence?.incident) return "Selada, com um incidente";
      if (item.evidence && !item.evidence.quarantined) return "Selada";
      if (item.reasonCode !== null) {
        const reason = reasons.get(item.reasonCode) ?? item.reasonCode;
        return `Não importado: ${reason}.`;
      }
      if (status === "RUNNING") return "À espera…";
      return status === "INTERRUPTED"
        ? "Interrompida antes de acabar. Este ficheiro não conta como evidência."
        : "Não importado: não se chegou a tentar.";
    },
  },
  analysis: {
    empty: "Ainda não foi analisado nada.",
    emptyHint:
      "Ainda não foi analisado nada. Escolha «Analisar» num ficheiro da lista de evidência. Leem-se bases de dados SQLite, onde as aplicações dos telefones guardam as mensagens e as chamadas, property lists da Apple («.plist»), ficheiros JSON e XML, e o que as fotografias dizem da data, do local e da câmara. Se importou a pasta de um backup de iPhone, abra-o primeiro.",
    analyse: "Analisar",
    cancel: "Cancelar a análise",
    cancelHint:
      "O que já foi lido fica guardado, e a análise fica como incompleta. A evidência não muda.",
    list: "Ficheiros analisados",
    detail: "Pormenor do registo",
    results: "Resultados da análise",
    loading: "A ler os resultados…",
    again: "Tentar outra vez",
    tabs: {
      artifacts: "Artefactos",
      backup: "Ficheiros do backup",
      images: "Imagens",
      summary: "Resumo e avisos",
      tables: "Tabelas em bruto",
      compare: "Comparar",
    },
    /** O estado em poucas palavras; `statusOf` diz tudo. */
    badge: (job: JobView): { tone: Tone; label: string } =>
      job.status === "RUNNING"
        ? { tone: "info", label: "A analisar" }
        : job.status !== "COMPLETED"
          ? { tone: "bad", label: "Incompleta" }
          : job.gaps || job.wal === "UNAVAILABLE" || job.journal === "UNAVAILABLE"
            ? { tone: "warn", label: "Com avisos" }
            : { tone: "ok", label: "Completa" },
    title: (job: JobView) =>
      `${job.parser === "signature" ? `Identificação de ${files(job.files)}` : job.parser === "documents" ? `Texto de ${files(job.files)}` : job.parser === "likeness" ? `Comparação de ${pictures(job.files)}` : job.images > 1 ? `${number.format(job.images)} imagens` : (job.original ?? job.path)}, ${dateTime.format(new Date(job.startedAt))}`,
    statusOf: (job: JobView) => {
      const by = `Começada por ${job.startedBy}.`;
      switch (job.status) {
        case "RUNNING":
          return `A analisar. ${by}`;
        case "COMPLETED":
          return job.gaps
            ? `Terminada, mas não se conseguiu ler tudo: veja os avisos. ${by}`
            : `Completa. ${by}`;
        case "INCOMPLETE":
          return `Incompleta: ${stops.get(job.stopReason ?? "") ?? job.stopReason ?? "motivo desconhecido"}. O que se vê aqui não é tudo. ${by}`;
        case "INTERRUPTED":
          return `Incompleta: ${stops.get("INTERRUPTED") ?? ""}. O que se vê aqui não é tudo. ${by}`;
      }
    },
    walUnavailable:
      "Este ficheiro tinha, ou pode ter tido, um companheiro «-wal», com as alterações mais recentes, que não se leu. Podem faltar as últimas mensagens. Se veio de um backup de iPhone, abra primeiro o backup e volte a analisar.",
    journal:
      "Este ficheiro tinha um companheiro «-journal», que não se leu. Se já está selado neste caso, volte a analisar. Se o telefone parou a meio de uma alteração, podem aparecer aqui linhas que ela não chegou a gravar, e outras que ainda existem podem aparecer só como recuperadas.",
    versionsNotSearched:
      "Esta análise foi feita por uma versão anterior do programa, que não procurava linhas apagadas nas versões antigas dos ficheiros «-wal» e «-journal». Volte a analisar para as procurar.",
    readBy: (job: JobView) =>
      `Lido${job.wal === "INCLUDED" ? " com o seu ficheiro «-wal», que tem as alterações mais recentes," : ""}${job.journal === "INCLUDED" ? `${job.wal === "INCLUDED" ? " e" : ""} com o seu ficheiro «-journal», que guarda partes da base como eram antes de uma alteração,` : ""} pelo leitor de ${readers.get(job.parser) ?? job.parser} ${job.parserVersion}, SHA-256:`,
    warnings: "Atenção: não se conseguiu ler tudo.",
    images: "Imagens",
    showImages: "Ver as imagens",
    noImages:
      "Ainda não se leu a data, o local e a câmara das imagens deste caso. Quem pode analisar fá-lo em «Evidência», na importação que as tem.",
    imageDetail: "Pormenor da imagem",
    chooseImage: "Escolha uma imagem para ver o que ela diz de si própria.",
    aboutImages: "O que são estes dados",
    tileSize: "Tamanho",
    tileDate: ({ takenMs, takenRaw }: ImageView) =>
      takenMs !== null
        ? exactTime.format(new Date(takenMs))
        : takenRaw === null
          ? "sem data"
          : `${takenRaw}, no relógio da câmara`,
    hasPlace: "Com local",
    imageProblem: "Com problema",
    file: "Ficheiro",
    storedAs: "Na importação",
    imageCounts: (counts: ImageCountsView) =>
      [
        `${number.format(counts.total)} ${counts.total === 1 ? "imagem" : "imagens"}`,
        `${number.format(counts.dated)} com data`,
        `${number.format(counts.placed)} com local`,
        `${number.format(counts.withCamera)} com a câmara`,
        `${number.format(counts.bare)} sem EXIF`,
        counts.damaged > 0 && `${number.format(counts.damaged)} que não se leram, ou só em parte`,
      ]
        .filter(Boolean)
        .join("; ") + ".",
    imagesHint:
      "É o que cada imagem diz de si própria, no EXIF. Pode estar errado ou ter sido alterado: a hora é a do relógio da câmara. Muitas aplicações de mensagens tiram o EXIF, e não o ter não quer dizer que a imagem foi alterada. Primeiro vêm as que têm local.",
    imageNumber: (position: number, format: string | null) =>
      [`n.º ${number.format(position)}`, format].filter(Boolean).join(", "),
    takenRaw: ({ takenRaw, takenOffset }: ImageView) =>
      takenRaw === null
        ? "sem data"
        : takenOffset === null
          ? `${takenRaw}, no relógio da câmara. Não diz o fuso horário.`
          : `${takenRaw} ${takenOffset}, no relógio da câmara`,
    takenKind: ({ takenKind }: ImageView) =>
      takenKind === "MODIFIED"
        ? "É a data da última alteração, e pode não ser a da fotografia."
        : takenKind === "DIGITIZED"
          ? "É a data em que a imagem ficou em digital, e pode não ser a da fotografia."
          : null,
    gpsTime: (ms: number) => `Pelos satélites: ${exactTime.format(new Date(ms))}`,
    imagePlace: "Local (latitude, longitude)",
    noPlace: "sem local",
    placeOf: ({ latitude, longitude }: PlaceView) => `${latitude}, ${longitude}`,
    altitude: (metres: string) => `Altitude: ${metres} m`,
    camera: "Câmara",
    cameraOf: ({ make, model }: ImageView) =>
      [make, model].filter((part) => part !== null).join(" ") || "não a diz",
    software: (name: string) => `Programa: ${name}`,
    imageState: ({ state, tags }: ImageView) =>
      ({
        READ: tags === 0 ? "Sem EXIF" : `Lida: ${number.format(tags)} campos de EXIF`,
        PARTIAL: "Estragada: só se leu uma parte",
        UNKNOWN: "Não é uma imagem que se saiba ler, apesar do nome",
        UNREADABLE: "Não se conseguiu ler do cofre. Verifique a integridade dela",
      })[state] ?? state,
    notes: "Observações sobre a leitura",
    warning: ({ code, count }: WarningView) =>
      `${notes.get(code) ?? problems.get(code) ?? code}${count > 1 ? ` (${number.format(count)} vezes)` : ""}.`,
    noArtifacts: (completed: boolean) =>
      `${completed ? "Não" : "Até onde a análise chegou, não"} se encontraram aqui mensagens, chamadas nem contactos. Por agora, reconhecem-se as SMS, as MMS, as chamadas e os contactos de Android, as mensagens, as chamadas e os contactos do iPhone, e o WhatsApp dos dois. As linhas desta base estão em «Tabelas em bruto».`,
    kinds: {
      MESSAGE: "Mensagens",
      CALL: "Chamadas",
      MEMBER: "Pessoas dos grupos",
      CONTACT: "Contactos, por número",
    } satisfies Record<ArtifactKind, string>,
    artifactCount: (counts: ArtifactCounts, kind: ArtifactKind, lost: boolean) =>
      ({
        MESSAGE: lost ? counts.lostMessages : counts.messages,
        CALL: lost ? counts.lostCalls : counts.calls,
        MEMBER: lost ? counts.lostMembers : counts.members,
        CONTACT: lost ? counts.lostContacts : counts.contacts,
      })[kind],
    artifactsOf: (kind: ArtifactKind, lost: boolean): string =>
      `${messages.analysis.kinds[kind]}: ${lost ? "apagadas ou antigas" : "na base"}`,
    inBase: "Na base",
    conversations: "Conversas",
    showConversations: "Ver as conversas",
    whichJob: "Análise",
    noTalks:
      "Ainda não há mensagens nem chamadas analisadas. Analise-as primeiro, em «Evidência».",
    chooseTalk: "Escolha uma conversa na lista.",
    aboutConversations: "Como se juntam as conversas",
    chooseRecord: "Escolha um registo para ver tudo o que se sabe dele.",
    detailOf: "Ver o registo",
    lostShort: "recuperadas",
    conversationsHint:
      "Cada linha é uma pessoa ou um grupo desta análise. As mensagens apagadas ou antigas abrem-se à parte. Só se juntam números que são de certeza o mesmo, e por isso a mesma pessoa pode aparecer em mais do que uma linha. As datas são as deste computador e as do que está na base: as apagadas podem ser de antes ou de depois. Os nomes vêm dos contactos já analisados da mesma importação: para os ver, analise também a base dos contactos. Se a importação tiver mais do que um telefone, veja de que ficheiro vem cada nome.",
    period: "Da primeira à última",
    periodOf: ({ firstMs, lastMs }: ConversationView) =>
      firstMs === null || lastMs === null
        ? "sem data"
        : firstMs === lastMs
          ? exactTime.format(new Date(firstMs))
          : `${exactTime.format(new Date(firstMs))} a ${exactTime.format(new Date(lastMs))}`,
    conversationTitle: ({ key, address, name, people, uncertain }: ConversationView): string => {
      const known = address === null ? null : messages.analysis.person(address);
      // Pode ser de um grupo: não passa por uma conversa a dois.
      if (uncertain)
        return key === null
          ? "Sem número nem conversa que se saiba ao certo"
          : known === null
            ? `${name === null ? "Conversa" : `«${name}», conversa`} que não se conseguiu identificar${name !== null || people.length === 0 ? "" : `, com ${people.map((one) => messages.analysis.person(one)).join(", ")}`}`
            : `${known}: não se sabe se a dois ou num grupo`;
      if (name !== null) return known === null ? name : `${name} (${known})`;
      if (known !== null) return known;
      return people.length === 0
        ? "Conversa sem número"
        : people.map((one) => messages.analysis.person(one)).join(", ");
    },
    /** Todos os números que lá estão, para se ver o que se juntou. */
    conversationPeople: ({ key, address, name, people, peopleTotal }: ConversationView) => {
      const more = peopleTotal - people.length;
      const rest = more > 0 ? ` e mais ${number.format(more)}` : "";
      // Já estão no título.
      if (address === null && name === null && key !== null)
        return (
          [
            more > 0 && rest.trim(),
            // Quem recebeu a mensagem de um grupo inclui este telefone.
            key.startsWith("#") && people.length > 1 && "Se for um grupo, um destes números pode ser o deste telefone.",
          ]
            .filter(Boolean)
            .join(". ") || null
        );
      return people.length === 0
        ? null
        : `Números: ${people.map((one) => messages.analysis.person(one)).join(", ")}${rest}`;
    },
    conversationCount: (
      { messages, calls, lostMessages, lostCalls }: ConversationView,
      lost: boolean,
    ) => (lost ? lostMessages + lostCalls : messages + calls),
    conversationCounts: (
      { messages, calls, lostMessages, lostCalls }: ConversationView,
      lost: boolean,
    ) => {
      const [texts, rings] = lost ? [lostMessages, lostCalls] : [messages, calls];
      return [
        texts > 0 && `${number.format(texts)} ${texts === 1 ? "mensagem" : "mensagens"}`,
        rings > 0 && `${number.format(rings)} ${rings === 1 ? "chamada" : "chamadas"}`,
      ]
        .filter(Boolean)
        .join(" e ");
    },
    talk: (conversation: ConversationView, lost: boolean): string =>
      `${messages.analysis.conversationTitle(conversation)}: ${lost ? "apagadas ou antigas" : "na base"}`,
    talkKind: (item: ArtifactView): string =>
      `${item.kind === "CALL" ? "Chamada" : "Mensagem"}: ${messages.analysis.directionOf(item, item.kind).toLowerCase()}`,
    /** Numa chamada estão todas as pessoas, e não se sabe qual delas ligou. */
    talkWho: ({ direction, kind }: ArtifactView) =>
      kind === "CALL" ? "Com: " : direction === "OUTGOING" ? "Para: " : direction === "INCOMING" ? "De: " : "",
    talkHint: "Da mais antiga para a mais recente. As que não têm data aparecem antes das outras.",
    earlier: (left: number) => `Mostrar anteriores (faltam ${number.format(left)})`,
    lostArtifactsHint:
      "Foram encontradas em espaço que a base já não usa, ou substituídas por alterações mais recentes. Podem ter erros: confirme cada uma antes de tirar conclusões.",
    compare: "Comparar com outra cópia",
    compareHint:
      "Mostra o que está na base desta cópia e não tem igual na base da outra. Para ver o que pode ter sido apagado entre as duas, abra a cópia mais antiga e escolha aqui a mais recente.",
    otherCopy: "A outra cópia",
    otherCopyHint: "Tem de ser da mesma aplicação e do mesmo telefone, e já analisada neste caso.",
    chooseCopy: "Escolha uma cópia",
    compareKind: "O que comparar",
    chooseKind: "Escolha o que comparar",
    compareKindHint: "Compara-se um tipo de cada vez.",
    chooseBoth: "Escolha a outra cópia e o que comparar.",
    compared: (kind: ArtifactKind, count: number, other: string): string =>
      `${messages.analysis.kinds[kind]} desta cópia sem igual na base de «${other}»: ${number.format(count)}`,
    comparedHint:
      "Podem ter sido apagadas ou alteradas, ou nunca ter chegado à outra cópia. Contam como iguais as que têm o mesmo sentido, número, conversa, data, texto e tipo de ficheiro, mesmo que o estado seja outro. Nos contactos, contam como iguais os que têm o mesmo nome, número e estado. Veja também se a outra cópia as tem entre as «apagadas ou antigas».",
    readdressedTotal: (count: number) =>
      `${number.format(count)} ${count === 1 ? "tem" : "têm"} na outra cópia uma com a mesma data, sentido e texto, mas com outro número ou conversa. O WhatsApp pode mudar o endereço de uma conversa inteira: ${count === 1 ? "esta pode ser a mesma, e não ter" : "estas podem ser as mesmas, e não ter"} sido ${count === 1 ? "apagada" : "apagadas"}.`,
    readdressed: "Há uma parecida na outra cópia, com outro número ou conversa.",
    otherNotRead:
      "A outra cópia não se leu toda, ou tem partes que não se conhecem. O que aqui parece faltar pode estar lá.",
    otherEmpty:
      "A outra cópia não tem nenhuma na base. Confirme que é da mesma aplicação antes de tirar conclusões.",
    artifactNote: ({ code, subject, count }: ArtifactNoteView) => {
      switch (code) {
        case "UNKNOWN_LAYOUT":
          if (subject.startsWith("content://mms")) {
            return "O telefone respondeu com dados de mensagens MMS, que ainda não se mostram como mensagens. As linhas estão em «Tabelas em bruto».";
          }
          return `A tabela «${subject}» é de uma versão que ainda não se conhece. O que ela tem não se mostra aqui como mensagens, chamadas ou contactos, mas as linhas estão em «Tabelas em bruto».`;
        case "MMS_NOT_SHOWN":
          return `Há ${number.format(count)} linhas de mensagens MMS, que ainda não se mostram aqui. Estão em «Tabelas em bruto», na tabela «pdu».`;
        case "NUMBERS_MISSING":
          return "Não se conseguiram ler todos os contactos ou conversas, e algumas mensagens podem aparecer sem número, ou alguns contactos faltar ou aparecer sem nome ou sem número.";
        case "MEDIA_MISSING":
          return "Não se conseguiu ler tudo o que a base diz dos ficheiros. Alguns podem aparecer como em falta, ou não aparecer, mesmo que estejam neste caso. Nas MMS, também pode faltar texto.";
        case "GROUP_CALL_PEOPLE":
          return `Em ${number.format(count)} chamadas de grupo só se sabe de uma pessoa, ou de nenhuma. Podem ter estado mais.`;
        case "CALL_SETS":
          return `O iPhone juntou ${number.format(count)} chamadas com outras. As pessoas que se mostram em cada uma são as de todo o conjunto.`;
        case "TWO_VERSIONS":
          return "Esta base tem dados nas tabelas antigas e nas novas do WhatsApp. A mesma mensagem, ou a mesma pessoa, pode aparecer duas vezes.";
        case "NOT_READ":
          return "Esta análise não procurou mensagens, chamadas e contactos em todas as linhas. Podem faltar algumas, ou todas: analise o ficheiro outra vez.";
        case "NO_CONVERSATIONS":
          return "Esta análise é de uma versão anterior do programa, que não juntava as mensagens em conversas. Para as ver, analise o ficheiro outra vez.";
        case "NO_CONTACTS":
          return "Esta análise é de uma versão anterior do programa, que não procurava contactos. Se o ficheiro os puder ter, analise-o outra vez.";
        case "NOT_PEOPLE":
          return `${number.format(count)} linhas dos contactos do WhatsApp são de grupos, canais ou listas, e não de pessoas. Não se mostram aqui, mas estão em «Tabelas em bruto».`;
        case "ROWS_WITHOUT_TABLE":
          return `Há ${number.format(count)} linhas recuperadas que não se sabe de que tabela são, e algumas podem ser mensagens, chamadas ou contactos. Estão em «Tabelas em bruto», na linha «Não se sabe de que tabela».`;
        case "BACKUP_LIST_UNKNOWN":
          return "A lista de ficheiros deste backup é de uma versão que ainda não se conhece. O que ela tem está em «Tabelas em bruto».";
        case "BACKUP_LIST_PARTIAL":
          return "A lista de ficheiros deste backup não se leu toda. Podem faltar ficheiros: volte a abri-lo.";
        case "BACKUP_NOT_OPENED":
          return "O «Manifest.plist» deste backup não se percebe, e o «Manifest.db» foi lido como uma base qualquer. Os ficheiros não aparecem com o nome que tinham no telefone. Se o backup está cifrado, não se consegue ler.";
        case "BACKUP_NAMES_MISMATCH":
          return `${files(count)} da lista não têm no disco o nome que um iPhone lhes daria. A lista pode ter sido alterada: confirme o conteúdo antes de confiar no nome.`;
        case "BACKUP_FILES_MISSING":
          return `${files(count, "da lista não está selado", "da lista não estão selados")} nesta importação. Ou não vieram na pasta, ou não se conseguiram importar.`;
        case "BACKUP_DETAILS_UNREADABLE":
          return `Não se conseguiu ler o tamanho, a data ou a chave de ${files(count)}. Se o backup está cifrado, não se abrem.`;
        case "COPIES_HIDDEN":
          return `${number.format(count)} linhas recuperadas são cópias do que já se mostra, e não se repetem aqui. Nas chamadas, o nome guardado com a cópia pode ser outro. Continuam em «Tabelas em bruto».`;
        default:
          return `${code} ${subject}`;
      }
    },
    backupSummary: (encrypted: boolean, count: number) =>
      `Backup ${encrypted ? "cifrado, aberto com a palavra-passe que foi dada" : "sem cifra"}, com ${files(count)}.`,
    findFiles: "Procurar ficheiros",
    find: "Procurar",
    fileName: "Parte do nome, da pasta ou da aplicação",
    fileNameHint: "Deixe vazio para ver todos. Não distingue maiúsculas nem acentos.",
    /** Onde o iPhone guarda o que mais se procura. */
    shortcuts: [
      ["Mensagens", "Library/SMS/sms.db"],
      ["Chamadas", "CallHistory.storedata"],
      ["Contactos", "AddressBook.sqlitedb"],
      ["WhatsApp", "ChatStorage.sqlite"],
      ["Fotografias e vídeos", "Media/DCIM/"],
    ] as const,
    backupShown: (search: string, lost: boolean, total: number) =>
      `${files(total, lost ? "que já não estava na lista" : "", lost ? "que já não estavam na lista" : "")}${search === "" ? "" : ` com «${search}» no nome`}.`,
    lostFiles: (count: number) => `Já não estavam na lista (${number.format(count)})`,
    lostFilesHint:
      "Foram encontrados em espaço que a lista já não usa. Dizem que estes ficheiros existiram num backup anterior, mas o conteúdo normalmente já não está cá. Podem ter erros.",
    domain: "Aplicação ou parte do telefone",
    modified: "Alterado em",
    size: "Tamanho",
    bytes,
    fileMissing: "Não está nesta importação",
    fileEmpty: "Ficheiro vazio",
    /** Normal numa base em uso, e não um alarme. */
    isInformation: ({ code }: ArtifactNoteView) =>
      ["COPIES_HIDDEN", "ROWS_WITHOUT_TABLE", "NO_CONVERSATIONS", "NOT_PEOPLE"].includes(code),
    /** O que muda o valor de um registo, para se ver logo na linha dele. O pormenor diz o resto. */
    signals: (item: ArtifactView, readdressed = false): { tone: Tone; label: string }[] => {
      const files = item.media === null ? [] : [item.media, ...item.more];
      const people = item.kind === "CONTACT" || item.kind === "MEMBER";
      const found: [boolean, Tone, string][] = [
        // Um que ainda não se conheça também não passa por estar na base.
        [!["LIVE", "WAL_ONLY", "WAL_MODIFIED", "SUPERSEDED"].includes(item.origin), "warn", "Recuperada"],
        [item.origin === "SUPERSEDED", "warn", "Versão antiga"],
        [messages.analysis.isDoubtful(item), "bad", "Pode ser falsa"],
        [item.truncated && !messages.analysis.isDoubtful(item), "warn", "Falta uma parte"],
        [item.recentlyDeleted, "warn", "Apagada há pouco no telefone"],
        [item.numberRecovered, "warn", item.kind === "CONTACT" ? "Nome incerto" : "Número incerto"],
        [item.textUnreadable, "warn", "Texto por ler"],
        [item.textNote === "RECOVERED", "warn", "Texto incerto"],
        [item.textNote === "PARTIAL", "warn", "Pode faltar conteúdo"],
        [item.textNote === "UNKNOWN", "warn", "Conteúdo não encontrado"],
        [item.cut, "quiet", "Texto cortado"],
        [files.some(({ confirmed }) => confirmed === false), "bad", "Ficheiro não condiz"],
        [files.some(({ recovered }) => recovered), "warn", "Ficheiro incerto"],
        [files.some(({ state }) => state === "MISSING"), "quiet", "Ficheiro em falta"],
        [files.some(({ state }) => state === "AMBIGUOUS"), "warn", "Ficheiro por identificar"],
        [readdressed, "warn", "Há uma parecida na outra cópia"],
        [item.state !== null && !people, "quiet", artifactStates.get(item.state ?? "") ?? item.state ?? ""],
      ];
      return found.filter(([is]) => is).map(([, tone, label]) => ({ tone, label }));
    },
    kindOf: {
      MESSAGE: "Mensagem",
      CALL: "Chamada",
      MEMBER: "Pessoa de um grupo",
      CONTACT: "Contacto",
    } satisfies Record<ArtifactKind, string>,
    /**
     * Quem está do outro lado, numa linha: os nomes de que não há dúvida, e o número, que nunca falta. O pormenor
     * diz de onde vem cada nome, e os incertos.
     */
    whoOf: ({ number: address, name, names, chat, direction }: ArtifactView) => {
      return {
        names: messages.analysis.sureNames(name, names),
        number:
          address !== null
            ? messages.analysis.person(address)
            : // Numa mensagem enviada para um grupo não falta nada: só há o grupo.
              chat === null || direction !== "OUTGOING"
              ? messages.analysis.unknownNumber
              : null,
      };
    },
    /** O que a aplicação e os contactos lhe chamam, sem os nomes de que há dúvida. */
    sureNames: (name: string | null, names: KnownName[]): string | null => {
      const sure = names.filter(({ own, uncertain }) => !own && !uncertain).map((one) => one.name);
      const all = [...new Set(name === null ? sure : [name, ...sure])];
      return all.length === 0
        ? null
        : `${all.join(", ")}${names.some(({ more }) => more) ? " e outros nomes" : ""}`;
    },
    chatOf: ({ chat, chatName, number: address }: ArtifactView) =>
      chat === null || chat === address ? null : `em ${chatName ?? messages.analysis.person(chat)}`,
    /** O sentido, sem o que aconteceu: isso é um sinal da linha. O que não saiu não aparece como enviado. */
    wayOf: (item: ArtifactView): string => messages.analysis.directionOf(item, item.kind).split(":")[0] ?? "",
    /** O conteúdo, numa linha. */
    lineOf: (item: ArtifactView): string => {
      const own = messages.analysis;
      const files = item.media === null ? [] : [item.media, ...item.more];
      const parts = [
        item.subject !== null && own.subject(item.subject),
        item.kind === "CALL" ? `${own.duration}: ${own.durationOf(item.duration)}` : item.text !== null && own.textOf(item.text),
        ...files.flatMap((file) => [own.mediaOf(file), file.caption]),
      ].filter((part) => typeof part === "string" && part !== "");
      if (parts.length > 0) return parts.join(" · ");
      return item.textUnreadable || item.textNote !== null ? "" : own.noText;
    },
    day: (ms: number | null) => (ms === null ? "Sem data" : longDay.format(new Date(ms))),
    hour: (ms: number) => hour.format(new Date(ms)),
    lastOf: ({ lastMs }: ConversationView) =>
      lastMs === null ? "sem data" : `Última: ${exactTime.format(new Date(lastMs))}`,
    type: "Tipo",
    date: "Data",
    who: "Pessoa",
    application: "Aplicação",
    fileAndMark: "Ficheiro e marca",
    signalsOf: "Avisos",
    hasFile: "Tem ficheiro no caso",
    content: "Conteúdo",
    participants: "Participantes",
    dates: "Datas",
    here: "Neste computador",
    inUtc: "Em UTC",
    source: "Origem",
    base: "Base",
    position: "Posição",
    rawAlone: (raw: string) => `Na base: ${raw}`,
    recentlyDeleted: "Apagada no telefone, que ainda a guarda por uns dias.",
    /** Se falta uma parte da linha, a data podia estar lá. */
    noTime: (truncated: boolean) => (truncated ? "não se sabe" : "sem data"),
    badTime: (raw: string) => `data impossível: ${raw}`,
    timeOf: (ms: number) => exactTime.format(new Date(ms)),
    utc: (ms: number) => `${new Date(ms).toISOString().replace("T", " ").replace("Z", "")} UTC`,
    direction: "Sentido",
    directionOf: ({ direction, state }: ArtifactView, kind: ArtifactKind) => {
      const call = kind === "CALL";
      const known =
        direction === "INCOMING"
          ? "Recebida"
          : direction === "OUTGOING"
            ? call
              ? "Feita"
              : state === null
                ? "Enviada"
                : "De saída"
            : "Não se sabe";
      return state === null ? known : `${known}: ${artifactStates.get(state) ?? state}`;
    },
    /** O WhatsApp junta ao número um fim igual para todos, ou dá um identificador que esconde o número. */
    person: (address: string) =>
      address
        .replaceAll("@s.whatsapp.net", "")
        .replace(/([^\s,]+)@lid/g, "$1 (identificador do WhatsApp, e não um número de telefone)"),
    group: "Grupo",
    inChat: (chat: string, name: string | null) =>
      `Conversa: ${name === null ? chat : `${name} (${chat})`}`,
    role: "Papel no grupo",
    roleOf: (state: string | null) =>
      state === null ? "membro" : (artifactStates.get(state) ?? state),
    /** Só o WhatsApp o diz: numa chamada normal, a pergunta não faz sentido. */
    videoOf: ({ video, service }: ArtifactView) =>
      video === true
        ? "Com vídeo"
        : video === null && service === "WhatsApp"
          ? "Não se sabe se teve vídeo"
          : null,
    mediaOf: ({ kind, name, path, size }: MediaView) => {
      const title = name ?? path?.split("/").at(-1);
      return `${mediaKinds.get(kind) ?? kind}${title === undefined ? "" : `: ${title}`}${size === null ? "" : ` (${bytes(size)})`}`;
    },
    mediaState: ({ state, path, file, confirmed }: MediaView) => {
      if (state === "AMBIGUOUS")
        return "Há neste caso vários ficheiros diferentes com este nome, e não se sabe qual é.";
      if (state === "MISSING")
        return path === null
          ? "Em falta: não se sabe onde o telefone o guardou."
          : `Em falta: não está neste caso. No telefone, estava em ${path}`;
      const found = `Está neste caso: ${file ?? ""}`;
      return confirmed === null
        ? `${found}. Encontrado pelo nome.`
        : confirmed
          ? `${found}. O conteúdo é o que a mensagem diz.`
          : `${found}. Atenção: tem este nome, mas o conteúdo não é o que a mensagem diz.`;
    },
    mediaRecovered: "O que se diz deste ficheiro veio de uma linha apagada, e pode não ser desta mensagem.",
    number: "Número",
    unknownNumber: "não se sabe",
    // Sempre com o número: numa conversa de várias pessoas, só uma pode ter nome.
    contactName: ({ number, name, own, uncertain, path, elsewhere }: KnownName) => {
      const from = own ? "Nome que deu a si próprio no WhatsApp" : "Nos contactos";
      const doubt = uncertain ? ", num contacto apagado ou que pode não ser deste número" : "";
      return `${from} (${messages.analysis.person(number)}): ${name}${doubt}. Em ${path}${elsewhere ? ", e noutro ficheiro da mesma importação" : ""}.`;
    },
    moreNames: "Há mais nomes para estes números. Veja-os na análise dos contactos.",
    contactOf: "Nome",
    situation: "Situação",
    contactTitle: ({ name, chatName }: ArtifactView) =>
      [name ?? (chatName === null && "sem nome"), chatName !== null && `no WhatsApp, deu a si próprio o nome «${chatName}»`]
        .filter(Boolean)
        .join("; "),
    contactState: (state: string | null) =>
      state === null ? "contacto" : (artifactStates.get(state) ?? state),
    contactNumber: (address: string | null) =>
      address === null ? "sem número nem email" : messages.analysis.person(address),
    contactRecovered: "O nome veio de uma linha apagada, e pode não ser deste número.",
    numberRecovered: "O número veio de uma linha apagada, e pode não ser o certo.",
    text: "Conteúdo",
    noText: "(sem texto)",
    textNote: ({ textNote }: ArtifactView) =>
      ({
        RECOVERED: "O texto veio de uma linha apagada, e pode não ser desta mensagem.",
        PARTIAL: "Pode faltar uma parte desta mensagem: texto ou ficheiros.",
        UNKNOWN: "Não se encontrou o conteúdo desta mensagem: não se sabe se tinha texto ou ficheiros.",
      })[textNote ?? ""] ?? null,
    recipients: (all: string) => `Enviada a várias pessoas: ${all}. Uma delas pode ser a deste telefone.`,
    subject: (subject: string) => `Assunto: ${subject}`,
    /** O iPhone marca com este carácter o sítio de cada anexo. */
    textOf: (value: string) => value.replaceAll("\ufffc", "[anexo]"),
    unreadable: (truncated: boolean) =>
      truncated
        ? "Pode ter um texto, que estava na parte que falta ou que não se conseguiu ler."
        : "Tem um texto que não se conseguiu ler.",
    duration: "Duração",
    durationOf: (seconds: number | null) =>
      seconds === null
        ? "não se sabe"
        : [Math.floor(seconds / 3600), Math.floor(seconds / 60) % 60, seconds % 60]
            .map((part) => String(part).padStart(2, "0"))
            .join(":"),
    noTables: "Não se encontraram tabelas.",
    table: "Tabela",
    live: "Linhas na base",
    lost: "Apagadas ou antigas",
    count: (count: number) => number.format(count),
    tableName: (table: TableView) =>
      table.name === null
        ? "Não se sabe de que tabela"
        : table.previous
          ? `${table.name} (como era antes das últimas alterações)`
          : table.name,
    rowsOf: (table: TableView, lost: boolean): string =>
      `${messages.analysis.tableName(table)}: ${lost ? "apagadas ou antigas" : "linhas na base"}`,
    lostHint:
      "Foram encontradas em espaço que a base já não usa, ou substituídas por alterações mais recentes. A mesma linha pode aparecer mais do que uma vez, e uma linha recuperada pode ter erros. A tabela de uma linha recuperada é deduzida da forma dela, e pode ser outra parecida. Confirme cada uma antes de tirar conclusões.",
    hidden: (count: number) =>
      `Há mais ${number.format(count)} ${count === 1 ? "coluna que não se mostra" : "colunas que não se mostram"}.`,
    row: "Linha",
    origin: "Situação",
    noNumber: "sem número",
    value: (position: number) => `Valor ${String(position)}`,
    more: (left: number) => `Mostrar mais (faltam ${number.format(left)})`,
    /** Só as respostas de um telefone não têm página. */
    isDoubtful: (row: Pick<RowView, "page" | "truncated">) => row.truncated && row.page === 0,
    originOf: (row: Pick<RowView, "origin" | "page" | "stillLive" | "truncated" | "version">) => {
      const cut = !row.truncated
        ? ""
        : row.page === 0
          ? " Atenção: esta linha pode ser falsa, ou ter um bocado de outra. Confirme-a no próprio telefone."
          : " Falta uma parte.";
      const known: Record<string, string> = {
        LIVE: "Na base",
        WAL_ONLY: "Na base, só nas alterações mais recentes",
        WAL_MODIFIED: "Na base, alterada há pouco",
      };
      const live = known[row.origin];
      if (live !== undefined) return `${live}.${cut}`;
      const found =
        row.origin === "SUPERSEDED"
          ? "Versão antiga"
          : row.origin === "RECOVERED"
            ? `Recuperada ${row.version === null ? "de espaço que a base já não usa" : (versions.get(row.version.place) ?? row.version.place)}`
            : row.origin;
      const now = row.stillLive
        ? "ainda há na base uma linha com este número de linha, e esta pode ser uma cópia dela"
        : row.stillLive === null
          ? "não se sabe se ainda está na base"
          : "não se encontrou na base uma linha com este número de linha";
      return `${found}: ${now}.${cut}`;
    },
    place: ({ page, offset, version }: Pick<RowView, "page" | "offset" | "version">) =>
      page === 0
        ? ""
        : `Página ${number.format(page)}, byte ${number.format(offset)}${version === null ? "" : `, na versão que começa no byte ${number.format(version.offset)} ${versionFiles.get(version.place) ?? version.place}`}`,
    cell: (value: CellView) => {
      switch (value.kind) {
        case "NULL":
          return "(vazio)";
        case "ABSENT":
          return "(não gravado)";
        case "BLOB":
          return `(binário, ${bytes(value.size)}) ${value.text}`;
        default:
          return value.text;
      }
    },
    cut: (size: number) => `… (cortado: tem ${bytes(size)})`,
    rawTime: (raw: string, precision: TimePrecision | null | undefined) =>
      `Na base: ${raw} (${precision === "MILLISECOND" ? "a base conta frações do segundo" : "a base conta segundos"})`,
    fromBase: (found: FoundRecordView | undefined) => {
      if (found === undefined) return "";
      const application = messages.search.applications[found.application ?? ""];
      return application === undefined ? found.path : `${application}: ${found.path}`;
    },
  },
  similar: {
    title: "Imagens parecidas",
    hint: "Procura em todo o caso as imagens que se parecem com esta: a mesma fotografia com outra compressão, outro tamanho ou um pequeno corte, e também outras que só se parecem.",
    search: "Procurar parecidas no caso",
    found: ({ state, total }: SimilarView) => {
      switch (state) {
        case "READ":
          return total === 0
            ? "Nenhuma das imagens comparadas se parece com esta."
            : `${pictures(total)} ${total === 1 ? "parecida" : "parecidas"} com esta, da mais próxima para a mais distante.`;
        case null:
          return "Esta imagem ainda não se comparou.";
        case "FLAT":
          return "Esta imagem não se compara: é quase toda da mesma cor, ou tem pouca coisa sobre um fundo liso, e parecia-se com todas as que são assim.";
        case "UNSUPPORTED":
          return "Esta imagem não se compara: é de um formato que ainda não se sabe abrir, como o HEIC.";
        case "TOO_LARGE":
          return "Esta imagem não se compara: é grande de mais.";
        case "UNREADABLE":
          return "Esta imagem não se comparou: não se conseguiu ler do cofre. Verifique a integridade dela.";
        case "NO_KEY":
          return "Esta imagem não se compara: é de um backup cifrado de iPhone, e o caso não tem a chave dela.";
        case "NOT_AN_IMAGE":
          return "Este ficheiro não se compara: o conteúdo dele não é o de uma imagem que se saiba comparar.";
        default:
          return "Esta imagem não se compara: está estragada ou cortada, ou fez falhar quem a lê.";
      }
    },
    /** O que ainda se pode fazer com uma imagem que nunca se há de comparar. */
    insteadOf: ({ state }: SimilarView) =>
      state === "FLAT" || state === "UNSUPPORTED"
        ? "As cópias exatas dela podem encontrar-se em Evidência, com o filtro «Cópias idênticas»."
        : null,
    caution:
      "Parecida não quer dizer a mesma: veja as duas antes de concluir. Páginas de texto parecem-se quase todas umas com as outras, e desenhos simples, como autocolantes, também se confundem muitas vezes.",
    identical: "Cópia idêntica (mesmo SHA-256)",
    alike: "Parecida",
    distance: (bits: number) => `Distância: ${number.format(bits)} em 64`,
    origin: ({ source, importedAt, path, original }: SimilarImageView) =>
      `Importação «${source}», ${dateTime.format(new Date(importedAt))}${original === null ? "" : `. Na importação: ${path}`}`,
    incomplete: "Nem todas as imagens do caso se compararam. Entre estas pode haver outras parecidas:",
    /** Uma frase por cada razão. */
    missing: ({ missing: view }: SimilarView) => {
      if (view === null) return [];
      const pending = view.pending - view.unreadable;
      return [
        pending > 0 && `${pictures(pending)} por comparar`,
        view.unreadable > 0 &&
          `${pictures(view.unreadable)} que não se ${view.unreadable === 1 ? "conseguiu" : "conseguiram"} ler do cofre`,
        view.unsupported > 0 && `${pictures(view.unsupported)} de um formato que não se sabe abrir, como o HEIC`,
        view.failed > 0 &&
          `${pictures(view.failed)} ${view.failed === 1 ? "estragada, cortada, grande" : "estragadas, cortadas, grandes"} de mais, ou que ${view.failed === 1 ? "fez" : "fizeram"} falhar quem as lê`,
        view.flat > 0 && `${pictures(view.flat)} quase ${view.flat === 1 ? "toda" : "todas"} da mesma cor, ou com pouca coisa sobre um fundo liso`,
        view.noKey > 0 && `${pictures(view.noKey)} de um backup cifrado de iPhone, sem a chave no caso`,
        view.unidentified > 0 &&
          `${files(view.unidentified)} por identificar pelo conteúdo: só ${view.unidentified === 1 ? "conta" : "contam"} como ${view.unidentified === 1 ? "imagem" : "imagens"} pelo nome. Os de um backup de iPhone por abrir não contam`,
      ].filter((one) => one !== false);
    },
    start: (count: number) => `Comparar ${pictures(count)} do caso`,
    startHint:
      "Pode demorar: cerca de um segundo por fotografia grande, ou mais num computador lento. Só corre um trabalho de cada vez. Pode parar quando quiser, e pedir outra vez continua. Fechar o programa só perde os últimos segundos. Se a sessão se bloquear, o resto espera que a mesma pessoa volte.",
    stop: "Parar a comparação",
    about: "Como se comparam",
    counts: (view: SimilarView): [string, string][] => [["Comparadas no caso", pictures(view.compared)]],
    method: (limit: number) =>
      `Cada imagem reduz-se a um resumo de 64 bits, que diz onde ela clareia e escurece (dHash). A distância é o número de bits diferentes, e mostram-se as que têm ${number.format(limit)} ou menos. Encontra quase sempre a mesma imagem com outra compressão ou outro tamanho; com um corte ou uma rotação pequena, muitas vezes; com um corte grande, ao espelho ou rodada 90 graus, quase nunca. Só o SHA-256 diz que dois ficheiros são iguais; num backup cifrado de iPhone nem ele o mostra, porque cada cópia se cifra com a sua chave.`,
  },
  media: {
    show: "Mostrar as imagens",
    hide: "Esconder as imagens",
    hint: "São cópias feitas para o ecrã, num processo isolado, e só ficam na memória. De uma imagem animada vê-se só o princípio. A evidência é o ficheiro original, que não muda.",
    loading: "A converter a imagem…",
    larger: "Ver maior",
    smaller: "Ver mais pequena",
    size: (width: number, height: number) => `Cópia. O original tem ${String(width)} × ${String(height)} pontos.`,
    notShown: "Não se mostra",
    failure: (code: string | null) =>
      pictureFailures.get(code ?? "") ?? "Não foi possível converter esta imagem.",
    openVideo: "Abrir o vídeo",
    openAudio: "Abrir o áudio",
    close: "Fechar",
    openWarning:
      "Abre o ficheiro original dentro do programa, o que é menos seguro do que ver uma imagem: um ficheiro feito para isso pode atacar o programa.",
    openFailure: (code: string | null) =>
      playerFailures.get(code ?? "") ?? "Não foi possível abrir este ficheiro.",
    onlySound:
      "Só se ouve o som: este ficheiro não tem imagem, ou este computador não a consegue mostrar. Para o ver noutro programa, exporte-o num pacote de evidência.",
    noPicture: "Sem imagem para mostrar.",
    notPlayed:
      "Este computador não consegue tocar este ficheiro, ou deixou de o conseguir ler. Para o ver noutro programa, exporte-o num pacote de evidência.",
  },
  bookmarks: {
    heading: "Marca e nota",
    unmarked: "Sem marca.",
    marked: "Marcado.",
    mark: "Marcar",
    change: "Mudar a nota",
    unmark: "Tirar a marca",
    save: "Guardar",
    cancel: "Cancelar",
    note: "Nota",
    noteHint: "Opcional. É sua, e não faz parte da evidência. As versões anteriores ficam no caso.",
    by: (name: string, at: string) => `Por ${name}, em ${when(at)}`,
  },
  search: {
    onlyMarks: "Só os marcados",
    categories: "Categorias",
    inBase: "Na base",
    lost: "Recuperado (apagado ou antigo)",
    byPeople: "De quem examina",
    marked: "Marcados",
    /** O que não é uma mensagem, uma chamada nem um contacto. */
    files: {
      title: "Ficheiros do caso",
      join: "Juntar",
      images: "Imagens",
      files: "Ficheiros",
      lists: {
        FILES: "Nomes e documentos",
        IMAGES: "Imagens com data",
        IMAGES_WITHOUT_ZONE: "Imagens com hora sem fuso",
      },
      hint: "Os ficheiros selados, pela data de modificação, e as imagens já lidas, pela hora em que foram tiradas. Uma fotografia pode aparecer duas vezes, em duas datas: a da imagem e a do ficheiro. Cada linha diz de que é a data.",
      found: (count: number) => `Imagens e ficheiros: ${number.format(count)}`,
      way: "Sentido/data",
      who: "Pessoa ou ficheiro",
      kinds: { IMAGE: "Imagem", FILE: "Ficheiro", DOCUMENT: "Documento" } satisfies Record<
        FoundFile["type"],
        string
      >,
      modified: "Modificado",
      // Curtos, para caberem inteiros na coluna.
      taken: { ORIGINAL: "Tirada", DIGITIZED: "Digitalizada", MODIFIED: "Alterada" } as Record<
        string,
        string
      >,
      bySatellites: "Satélites",
      satellites: "Hora dos satélites",
      camera: "Hora da câmara",
      noZone: "Sem fuso",
      otherTime: (name: string, ms: number) => `${name}: ${exactTime.format(new Date(ms))}`,
      twoTimes: "A hora da câmara e a dos satélites não são iguais. As duas estão aqui, e não se escolhe uma.",
      ownDate:
        "A data de modificação que o ficheiro tinha na origem. Uma cópia pode ter-lha mudado, e o relógio podia estar errado.",
      phoneDate: "A data de modificação que o backup de iPhone diz. A da cópia não se usa.",
      where: "Onde está o que procurou",
      whole: "Ler o texto do ficheiro",
      notHere:
        "Não se procurou nos nomes dos ficheiros, nas imagens nem no texto dos documentos.",
      notTheirs:
        "Não se procurou em imagens nem em ficheiros: não se sabe de que pessoa são, nem de que aplicação. Procure sem pessoa e sem aplicação.",
      noZones: (count: number) =>
        `${number.format(count)} ${count === 1 ? "imagem tem" : "imagens têm"} uma hora sem fuso. Não se sabe onde ${count === 1 ? "fica" : "ficam"} na ordem, e não ${count === 1 ? "está" : "estão"} nela.`,
      seeNoZones: "Ver essas imagens",
      noDates: (count: number) =>
        `${number.format(count)} ${count === 1 ? "imagem lida não diz" : "imagens lidas não dizem"} quando ${count === 1 ? "foi tirada" : "foram tiradas"}.`,
      unread: (count: number) =>
        `${number.format(count)} ${count === 1 ? "imagem está por ler" : "imagens estão por ler"}: não se sabe quando ${count === 1 ? "foi tirada" : "foram tiradas"}. Leia-as em «Evidência».`,
      unsupportedImages: (count: number) =>
        `${number.format(count)} ${count === 1 ? "imagem é" : "imagens são"} de um formato de que não se lê a data (GIF ou BMP), ou não se ${count === 1 ? "reconheceu" : "reconheceram"} ao ler. Não ${count === 1 ? "aparece" : "aparecem"} aqui.`,
      maybeImages: (count: number) =>
        `${number.format(count)} ${count === 1 ? "ficheiro está" : "ficheiros estão"} por identificar, e pode haver imagens entre eles. Identifique-os em «Evidência»; os de um backup de iPhone precisam de o ter aberto, e com a chave se for cifrado.`,
      maybeImagesUnreadable: (count: number) =>
        `Não se ${count === 1 ? "conseguiu ler 1 ficheiro" : `conseguiram ler ${number.format(count)} ficheiros`} para saber o que ${count === 1 ? "é" : "são"}. Pode haver imagens entre eles.`,
      cameraWithoutZone: (raw: string) => `Hora da câmara, sem fuso: ${raw}`,
      notSearched: "Não se procurou em imagens nem em ficheiros",
      removeFilters: "Tire a pessoa e a aplicação dos filtros para procurar em imagens e em ficheiros.",
      none: "Nenhuma imagem e nenhum ficheiro com estes filtros.",
      /** Também serve quando há registos à mistura. */
      undated: (count: number) =>
        `${number.format(count)} ${count === 1 ? "resultado sem data certa ficou" : "resultados sem data certa ficaram"} de fora. Procure sem datas para ${count === 1 ? "o" : "os"} ver, no fim.`,
      missing: "Não se procurou em todo o texto. Em alguns ficheiros só se procurou no nome:",
      why: "Ver o que faltou",
      unidentified: "Por identificar",
      unreadable: "Não se conseguiram ler",
      structured: "JSON, XML, listas de propriedades (plist) e bases SQLite: não se procurou no que têm dentro",
      listed: "ZIP: só se procurou nos nomes do que têm dentro",
    },
    aboutCounts: "O que contam estes números",
    counts:
      "O que as análises encontraram em cada ficheiro, sem filtros. A pesquisa pode dar menos, se houver várias análises da mesma base. O total certo do que procurou é o que está por cima dos resultados.",
    clear: "Limpar filtros",
    filters: "O que faz cada filtro",
    count: (count: number) => number.format(count),
    none: "Nada com estes filtros.",
    tryPerson: "Se procurou um nome dado pelos contactos, escreva-o em «Pessoa».",
    aboutClock: "O que estas datas valem",
    basesOf: (count: number) => (count === 1 ? "1 base" : `${number.format(count)} bases`),
    marksHint:
      "Os marcados aparecem de todos os tipos, com os ficheiros. Uma marca fica na análise em que foi posta: se analisar a base outra vez, ela continua aqui, mas não passa para a análise nova. Se marcar a mesma mensagem nas duas, aparece duas vezes.",
    marksChanged: "As marcas mudaram entretanto: a lista voltou ao princípio.",
    title: "Procurar em todo o caso",
    nothingYet: "Ainda não há mensagens, chamadas nem contactos para procurar. Analise-os primeiro, em «Evidência».",
    submit: "Procurar",
    hint: "Deixe tudo vazio para ver a cronologia: as mensagens e chamadas de todas as análises, da mais recente para a mais antiga. Só se procura no que já foi analisado e reconhecido como mensagem, chamada, contacto ou membro de um grupo. O que está só nas outras tabelas, nas imagens ou em ficheiros por analisar não aparece aqui. As imagens e os ficheiros só aparecem se os juntar.",
    text: "Palavras",
    textHint:
      "Aparece o que tiver todas, mesmo dentro de outras palavras, com ou sem acentos: no texto, no assunto, nos ficheiros, nos números e nos nomes que a base das mensagens guarda. Os nomes dados pelos contactos procuram-se em «Pessoa». Nos ficheiros, procura-se no nome e no caminho, no texto dos documentos já lidos e nos nomes do que há dentro dos ZIP. As palavras podem estar umas no nome e outras no texto. O autor e o título dos documentos não se procuram.",
    person: "Pessoa",
    personHint:
      "Um número, uma parte dele, ou um nome. O mesmo número pode estar escrito de outra maneira, por exemplo sem o código do país: se não encontrar, procure só os últimos algarismos. O nome procura-se nas mensagens, nos grupos e nos contactos já analisados da mesma importação. De uma mensagem enviada para um grupo só se sabe o grupo, e não quem a recebeu. Não se aplica a imagens nem a ficheiros.",
    from: "Desde o dia",
    to: "Até ao dia",
    periodHint: "Dias inteiros, no fuso deste computador. O que não tem data fica de fora, e é contado.",
    badDate: "Uma das datas não existe.",
    badPeriod: "O primeiro dia é depois do último.",
    all: "Todas",
    application: "Aplicação",
    applicationHint: "A de que é a base, e não a de cada mensagem. Não se aplica a imagens nem a ficheiros.",
    applications: {
      ANDROID: "Telefone Android",
      IPHONE: "iPhone",
      WHATSAPP: "WhatsApp",
    } as Record<string, string>,
    talks: "Mensagens e chamadas",
    kindHint: "Os contactos e os membros de grupos não têm data, e procuram-se à parte.",
    import: "Importação",
    importHint:
      "Escolha uma para ver só um telefone, se cada um foi importado à parte. Se há duas cópias da mesma base, a mesma mensagem aparece uma vez por cada uma.",
    results: "Resultados da pesquisa",
    found: (lost: boolean, count: number) =>
      `${lost ? "Apagadas ou antigas" : "Na base"}: ${number.format(count)}`,
    other: (lost: boolean, count: number) =>
      `Ver ${lost ? "as apagadas ou antigas" : "as que estão na base"} (${number.format(count)})`,
    partial:
      "Estas bases não se leram todas, ou têm partes que não se conhecem. Pode haver mais do que o que aqui aparece:",
    unread: (count: number) =>
      `${number.format(count)} sem as palavras que procurou, mas com texto que falta ou que não se conseguiu ler. Podem tê-las: procure sem palavras para as ver.`,
    undated: (count: number) =>
      `${number.format(count)} sem data ficaram de fora, na base ou apagadas. Procure sem datas para as ver, no fim.`,
    anonymous: (count: number) =>
      `${number.format(count)} ficaram de fora porque não se sabe ao certo de quem são, na base ou apagadas. Podem ser desta pessoa: procure sem pessoa para as ver.`,
    gaps: "Nestas bases há avisos, ou linhas que não se sabe de que tabela são. Pode faltar alguma coisa, sobretudo do que foi apagado:",
    repeated: (count: number) =>
      `${number.format(count)} ${count === 1 ? "análise ficou" : "análises ficaram"} de fora, porque há outra da mesma base, mais completa ou mais recente.`,
    busy: "Ainda há uma pesquisa em curso. Espere que acabe.",
    /** O que se pediu, porque o formulário pode ter mudado entretanto. */
    criteria: (asked: SearchInput, source: string | undefined): string => {
      const day = (ms: number) => new Date(ms).toLocaleDateString("pt-PT");
      const own = messages.search;
      const parts = [
        asked.marked && own.onlyMarks,
        asked.kind !== null
          ? messages.analysis.kinds[asked.kind]
          : !asked.marked && (asked.include?.includes("RECORDS") ?? true) && own.talks,
        !asked.marked &&
          asked.include
            ?.map((one) => (one === "RECORDS" ? null : own.files.lists[one]))
            .filter((name) => name !== null)
            .join(", "),
        asked.text.trim() !== "" && `com «${asked.text.trim()}»`,
        asked.person.trim() !== "" && `de ou com «${asked.person.trim()}»`,
        asked.fromMs !== null && `desde ${day(asked.fromMs)}`,
        asked.untilMs !== null && `até ${day(asked.untilMs - 1)}`,
        asked.application !== null && (own.applications[asked.application] ?? asked.application),
        source,
      ];
      return parts.filter(Boolean).join(", ");
    },
    changed: "Houve análises ou importações que mudaram entretanto. Procure outra vez.",
    clock:
      "A primeira data está no fuso deste computador, e a segunda em UTC. A base guarda-a contada em UTC, sem dizer o fuso em que o telefone estava. O desvio do relógio do telefone é desconhecido: se estava errado, a data também está.",
  },
  /** O que é comum às contagens por data e às ligações. */
  when: {
    scope: "Que registos contar",
    submit: "Contar",
    utcHint: "Os dias são inteiros e em UTC, e não no fuso deste computador.",
    nothing: "Ainda não há mensagens nem chamadas analisadas neste caso, ou nenhuma com estes filtros. Se entretanto acabou uma análise, conte outra vez.",
    counted: ({ messages: said, calls }: CountsView) =>
      `${number.format(said)} ${said === 1 ? "mensagem" : "mensagens"} e ${number.format(calls)} ${calls === 1 ? "chamada" : "chamadas"}`,
    total: ({ counts }: LinksView): string => `Na base: ${messages.when.counted(counts)}`,
    undated: (count: number, bounded: boolean) =>
      `${number.format(count)} sem data: ${bounded ? "não contaram, porque se pediram datas" : "contaram, mas não têm dia nem hora"}.`,
    daysLeft: (count: number) => `${number.format(count)} de dias mais antigos não couberam no gráfico.`,
    lost: (count: number) => `${number.format(count)} apagadas ou antigas não contaram aqui.`,
    seeLost: "Ver as recuperadas",
    copies: (count: number) =>
      `${number.format(count)} ${count === 1 ? "tem um registo igual" : "têm um registo igual"} noutra base do caso, e por isso contaram mais do que uma vez. Se as bases vieram de importações diferentes, escolha só uma.`,
    by: { day: "Por dia", month: "Por mês", year: "Por ano" },
    units: { day: "Dia", month: "Mês", year: "Ano" },
    pickHint: {
      day: "Escolha um dia para ver os registos dele.",
      month: "Escolha um mês para o ver dia a dia.",
      year: "Escolha um ano para o ver mês a mês.",
    },
    gaps: "As datas estão tão longe umas das outras que os anos sem nada não aparecem. Algumas podem estar erradas.",
    period: (unit: "day" | "month" | "year", ms: number) => periods[unit][0].format(new Date(ms)),
    tick: (unit: "day" | "month" | "year", ms: number) => periods[unit][1].format(new Date(ms)),
    hours: "Por hora do dia",
    hour: "Hora",
    hourOf: (hour: number) => `Das ${String(hour)}h às ${String(hour + 1)}h UTC`,
    hoursHint:
      "As horas são em UTC, e não as do sítio onde o telefone estava. O desvio do relógio do telefone é desconhecido: se estava errado, a hora também está.",
    asTable: "Ver em tabela",
    recordsOf: (label: string, count: number) => `${label}, em UTC: ${number.format(count)}`,
  },
  links: {
    scope: "Que registos contar",
    phone: "Este telefone",
    from: "Entre",
    with: "E",
    first: "Primeira (UTC)",
    last: "Última (UTC)",
    outgoing: "Do telefone para fora",
    incoming: "De fora para o telefone",
    unknownWay: "Sem se saber o sentido",
    application: (application: string | null): string =>
      application === null ? "Não se sabe" : (messages.search.applications[application] ?? application),
    time: (ms: number | null) => (ms === null ? "sem data" : utcTime.format(new Date(ms))),
    list: (count: number) => `${number.format(count)} ${count === 1 ? "ligação" : "ligações"}`,
    title: (one: string, other: string) => `${one} e ${other}`,
    nothing: "Nenhuma ligação. Ainda não há mensagens nem chamadas analisadas, ou nenhuma com estes filtros. Se entretanto acabou uma análise, conte outra vez.",
    none: "Nenhuma ligação: o que contou não prova que alguém comunicou com alguém.",
    choose: "Escolha uma ligação.",
    inGroup: "Contam só as mensagens desta pessoa para o grupo. Estar no mesmo grupo não liga duas pessoas.",
    proof: (count: number) => `Ver os registos (${number.format(count)})`,
    back: "Voltar às ligações",
    view: "Como ver",
    table: "Tabela",
    drawing: "Desenho",
    nobody: (count: number) =>
      `${number.format(count)} sem pessoa conhecida: o número falta, não se sabe ao certo de quem é, ou são mais de 200 pessoas num só registo. Não estão em nenhuma ligação.`,
    noContact: (count: number) =>
      `${number.format(count)} ${count === 1 ? "não é uma comunicação e não está" : "não são comunicações e não estão"} em nenhuma ligação: rascunhos, mensagens que não saíram do telefone e avisos da própria conversa, como o de uma chamada. As chamadas contam-se pelo registo de chamadas, e não por esses avisos.`,
    about: "O que conta como ligação",
    hint: "Cada mensagem ou chamada que está na base liga o telefone à outra pessoa, ou quem escreveu ao grupo. Uma chamada não atendida também conta, e uma mensagem que não se sabe se saiu do telefone também. Uma mensagem enviada a várias pessoas conta em cada uma. Duas pessoas só são a mesma se o número for de certeza o mesmo: o nome não chega. Cada importação conta à parte, porque pode ser outro telefone.",
    drawn: (shown: number, total: number) =>
      shown === total
        ? `Estão no desenho todas as ligações (${number.format(total)}).`
        : `As ${number.format(shown)} ligações com mais registos. Ficaram de fora ${number.format(total - shown)}, que estão na tabela.`,
    drawingHint:
      "Pessoas à esquerda, telefones ao meio, grupos à direita. A linha é mais grossa quantos mais registos houver. Clique numa para a escolher.",
    drawingLabel: "Desenho das ligações com mais registos. A tabela diz o mesmo por palavras.",
  },
  users: {
    title: "Utilizadores",
    name: "Nome",
    role: "Perfil",
    key: "Chave",
    manage: "Gerir",
    refresh: "Atualizar",
    verified: "Verificada",
    verifiedBy: (name: string, at: string) =>
      `por ${name}, em ${dateTime.format(new Date(at))}`,
    unverified: "Por verificar",
    noKey: "Ainda sem chave",
    pending: (expiresAt: number) =>
      `À espera da palavra-passe definitiva, até ${dateTime.format(expiresAt)}`,
    noPassword: "Sem palavra-passe válida: a temporária foi usada ou expirou. É preciso repô-la.",
    disabled: "Desativada",
    changeRole: "Mudar perfil",
    changeRoleHint:
      "Um administrador com a chave verificada não pode mudar de perfil, a não ser que outro administrador lhe reponha a conta, e antes de a chave nova ser verificada.",
    disable: "Desativar",
    confirmDisable: "Confirmar desativação",
    withoutManagerSeen: "Já anotei estes casos",
    withoutManager: (numbers: string[]) =>
      `A conta foi desativada. Sem responsável de laboratório que os consiga abrir: ${numbers.join(", ")}. Até outro membro de cada um destes casos ter esse perfil, ou um responsável recuperar o acesso, ninguém pode mudar os membros nem o estado.`,
    oneAdministrator:
      "Só há um administrador com chave. Se perder a palavra-passe, ninguém lha pode repor: crie outra conta de administrador, para outra pessoa. Se já a criou, falta essa pessoa entrar e definir a palavra-passe.",
    reset: "Repor palavra-passe",
    confirmReset: "Confirmar reposição",
    resetHint:
      "Só para quem a perdeu. A palavra-passe atual deixa de servir e a pessoa perde o acesso a todos os seus casos. Para o recuperar, define uma nova, outra pessoa verifica-lhe a chave, e um membro de cada caso restaura-lhe o acesso. Se mais nenhum membro conseguir abrir um caso, ninguém o restaura: não reponha ao mesmo tempo todos os membros que ainda abrem o mesmo caso.",
    cancel: "Cancelar",
    create: "Criar conta",
    created: (name: string) => `Palavra-passe temporária de ${name}`,
    deliver:
      "Copie-a agora: não volta a aparecer. Entregue-a em mão. Serve uma só vez, dura 24 horas, e a pessoa tem de definir a sua logo ao entrar.",
    delivered: "Já a copiei",
  },
  unlock: {
    title: "Sessão bloqueada",
    intro: (name: string) =>
      `A sessão de ${name} está bloqueada. Escreva a palavra-passe para continuar.`,
    submit: "Desbloquear",
  },
  session: {
    title: (name: string) => `Sessão de ${name}`,
    lock: "Bloquear",
    logout: "Terminar sessão",
  },
};
