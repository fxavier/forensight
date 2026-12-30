// Gerado a partir de crates/app-services. Não editar.

export type Role = "ADMIN" | "LAB_MANAGER" | "OPERATOR" | "EXAMINER" | "REVIEWER";

export type BrokerState = "starting" | "active" | "unavailable" | "altered";

export type StorageState = "starting" | "inUse" | "setupRequired" | "ready" | "keyUnavailable" | "unreadable" | "newer" | "unavailable";

export type KeyStatus = { 
/**
 * Para duas pessoas compararem.
 */
code: string, verified: boolean, };

export type KeyVerification = { 
/**
 * Nome da pessoa e, entre parênteses, o nome de utilizador, que é único.
 */
by: string, 
/**
 * RFC 3339, em UTC.
 */
at: string, };

export type SessionStatus = { displayName: string, role: Role, locked: boolean, 
/**
 * Entrou com uma palavra-passe temporária: só pode definir a sua ou sair.
 */
passwordRequired: boolean, 
/**
 * Chave do dono da sessão. `None` até definir a palavra-passe.
 */
key: KeyStatus | null, };

export type ActivityKind = "IMPORT" | "RECOVERY" | "VERIFICATION" | "EXPORT" | "ANALYSIS" | "IDENTIFICATION" | "DOCUMENTS" | "COMPARISON";

export type LicenceStatus = { 
/**
 * O que se dá a quem passa a licença.
 */
installation: string, 
/**
 * O nome que está na licença, ou `null` no período experimental.
 */
client: string | null, 
/**
 * O primeiro instante em que já não serve.
 */
endsMs: number, 
/**
 * `0` se já acabou. Um dia começado conta.
 */
daysLeft: number, 
/**
 * O relógio do computador está atrás da hora mais tardia que se viu, que é esta e que conta.
 */
clockBehindMs: number | null, };

export type Activity = { kind: ActivityKind, percent: number, 
/**
 * De que caso é. `None` a quem não é membro dele.
 */
caseId: string | null, };

export type AppStatus = { version: string, broker: BrokerState, storage: StorageState, session: SessionStatus | null, 
/**
 * O que está a correr no cofre, em qualquer caso. `null` se não houver nada.
 */
activity: Activity | null, 
/**
 * `null` enquanto não houver contas, ou a base não abrir.
 */
licence: LicenceStatus | null, };

export type CommandErrorCode = "NOT_AUTHENTICATED" | "SESSION_LOCKED" | "SESSION_ACTIVE" | "REAUTHENTICATION_REQUIRED" | "PASSWORD_REQUIRED" | "FORBIDDEN" | "INVALID_CREDENTIALS" | "THROTTLED" | "ALREADY_INITIALISED" | "INVALID_USERNAME" | "INVALID_DISPLAY_NAME" | "INVALID_PASSWORD" | "PASSWORD_REUSED" | "USERNAME_TAKEN" | "OWN_ACCOUNT" | "VERIFIED_ADMINISTRATOR" | "ACCOUNT_CHANGED" | "VERIFIER_NOT_ALLOWED" | "KEY_ALREADY_VERIFIED" | "KEY_NOT_VERIFIED" | "RECOVERY_KEY_CHANGED" | "RECOVERY_CODE_WRONG" | "RECOVERY_KEY_MISSING" | "INVALID_CASE_DETAILS" | "MEMBER_NOT_ELIGIBLE" | "MEMBER_NOT_VERIFIED" | "MANAGER_REQUIRED" | "TWO_MEMBERS_REQUIRED" | "CASE_CHANGED" | "INVALID_REASON" | "INVALID_NOTE" | "LAST_MANAGER" | "MEMBER_OF_CASES" | "CASE_NOT_FOUND" | "CASE_UNREADABLE" | "SOURCE_NOT_USABLE" | "TOO_MANY_FILES" | "DEVICE_NOT_FOUND" | "APPLE_SERVICE_MISSING" | "SEVERAL_DEVICES" | "DEVICE_NOT_AUTHORISED" | "DEVICE_BUSY" | "DEVICE_NO_ACCESS" | "DEVICE_LOST" | "IPHONE_NOT_FOUND" | "PASSWORD_NOT_REMOVED" | "INVALID_IMPORT_DETAILS" | "PLAN_CHANGED" | "IMPORT_RUNNING" | "NOTHING_TO_VERIFY" | "NOTHING_TO_ANALYSE" | "NOT_A_BACKUP" | "CUSTODY_REGRESSED" | "CUSTODY_BROKEN" | "CHECKPOINTS_DAMAGED" | "INVALID_LOCATION" | "INVALID_CHECKPOINT" | "CHECKPOINT_OF_ANOTHER_CASE" | "FILE_NOT_SAVED" | "EXPORT_LEFT_BEHIND" | "TOO_MANY_OBJECTS" | "NOTHING_TO_EXPORT" | "EXPORT_CANCELLED" | "LICENCE_REQUIRED" | "INVALID_LICENCE" | "LICENCE_OF_ANOTHER_INSTALLATION" | "LICENCE_EXPIRED" | "LICENCE_SHORTER" | "INVALID_HASH_LIST_DETAILS" | "HASH_LIST_NAME_TAKEN" | "INVALID_HASH_LIST" | "HASH_LIST_OF_ANOTHER_KIND" | "HASH_LIST_TOO_LARGE" | "BROKER_UNAVAILABLE" | "KEY_UNAVAILABLE" | "APP_IN_USE" | "STORAGE_UNAVAILABLE" | "STORAGE_FULL" | "DATABASE_UNREADABLE" | "DATABASE_NEWER" | "INTERNAL_ERROR";

export type CommandError = { code: CommandErrorCode, 
/**
 * Só com `THROTTLED`.
 */
retryAfterSeconds: number | null, };

export type BootstrapInput = { username: string, displayName: string, password: string, };

export type LoginInput = { username: string, password: string, };

export type ReauthenticateInput = { password: string, };

export type SetPasswordInput = { password: string, };

export type UserSummary = { id: string, username: string, displayName: string, role: Role, enabled: boolean, key: KeyStatus | null, 
/**
 * Quem verificou a chave em uso, para que uma verificação estranha dê nas vistas.
 */
verification: KeyVerification | null, 
/**
 * Milissegundos desde 1970. `None` se não houver palavra-passe temporária por usar.
 */
temporaryPasswordExpiresAt: number | null, };

export type CreateUserInput = { username: string, displayName: string, role: Role, };

export type PasswordIssued = { temporaryPassword: string, };

export type SetUserRoleInput = { userId: string, role: Role, };

export type UserInput = { userId: string, };

export type VerifyUserKeyInput = { username: string, password: string, };

export type RecoveryKeyStatus = { 
/**
 * Nome da pessoa e, entre parênteses, o nome de utilizador.
 */
createdBy: string, 
/**
 * RFC 3339, em UTC.
 */
createdAt: string, testedAt: string | null, };

export type RecoveryKeyCreated = { code: string, };

export type TestRecoveryKeyInput = { code: string, };

export type CaseStatus = "OPEN" | "CLOSED" | "ARCHIVED";

export type CaseHeader = { reference: string, title: string, };

export type CaseSummary = { id: string, 
/**
 * Neutro: visível a quem não é membro.
 */
number: string, status: CaseStatus, 
/**
 * `None` para o administrador, ou se o caso não se conseguir abrir.
 */
header: CaseHeader | null, };

export type CreateCaseInput = { reference: string, title: string, classification: string, 
/**
 * Vazio se não houver.
 */
processNumber: string, 
/**
 * Quem cria é sempre o primeiro membro.
 */
secondMemberId: string, };

export type CaseCreated = { id: string, number: string, };

export type CaseInput = { caseId: string, };

export type MemberAccess = "ACTIVE" | "RESTORABLE" | "NONE";

export type CaseMember = { id: string, 
/**
 * Nome da pessoa e, entre parênteses, o nome de utilizador.
 */
name: string, role: Role, access: MemberAccess, };

export type VerificationResult = "COMPLETED" | "CANCELLED" | "INTERRUPTED";

export type VerificationView = { 
/**
 * De onde veio o único objeto verificado. `null` se foi todo o caso.
 */
path: string | null, result: VerificationResult, 
/**
 * Objetos a verificar.
 */
total: number, checked: number, 
/**
 * Dos verificados, os que não estavam como foram selados.
 */
failed: number, 
/**
 * Os que ficaram de fora por estarem em quarentena.
 */
quarantined: number, verifiedBy: string, 
/**
 * RFC 3339, em UTC.
 */
startedAt: string, finishedAt: string, };

export type CaseView = { id: string, number: string, status: CaseStatus, reference: string, title: string, classification: string, processNumber: string | null, 
/**
 * RFC 3339, em UTC.
 */
createdAt: string, members: Array<CaseMember>, 
/**
 * Objetos no cofre que não se conseguiram apurar depois de uma interrupção. `null` se nem se
 * conseguiu ver se os há, ou se há outro trabalho a correr.
 */
unresolved: number | null, 
/**
 * Objetos selados que já falharam alguma verificação, mesmo que depois tenham passado.
 */
incidents: number, 
/**
 * Se há uma verificação deste caso a correr.
 */
verifying: boolean, 
/**
 * Se há um pacote deste caso a sair.
 */
exporting: boolean, 
/**
 * Objetos que não passaram numa verificação que não se conseguiu registar. `null` se todas o
 * ficaram.
 */
unrecorded: number | null, 
/**
 * As últimas, da mais recente para a mais antiga.
 */
verifications: Array<VerificationView>, };

export type CustodyInput = { caseId: string, 
/**
 * Só os eventos anteriores a este. `null` para os mais recentes.
 */
before: number | null, };

export type Coverage = { checked: number, total: number, 
/**
 * Os que ficaram de fora por estarem em quarentena.
 */
quarantined: number, };

export type CustodyEntry = { seq: number, action: string | null, actor: string | null, occurredAt: string | null, 
/**
 * A pessoa incluída, retirada ou restaurada, ou o motivo de reabrir.
 */
detail: string | null, 
/**
 * O objeto a que diz respeito, se for só um.
 */
objectId: string | null, 
/**
 * Só no fim de uma verificação.
 */
coverage: Coverage | null, 
/**
 * Uma exportação falhou e pode ter ficado um ficheiro no destino.
 */
fileLeft: boolean, };

export type BreakKind = "MISSING" | "INSERTED" | "ALTERED" | "UNLINKED";

export type CustodyBreak = { seq: number, kind: BreakKind, };

export type SignedStanding = "CONSISTENT" | "REGRESSED" | "DAMAGED" | "UNKNOWN";

export type AnchorView = { location: string, by: string, 
/**
 * RFC 3339, em UTC.
 */
at: string, };

export type CheckpointView = { id: string, 
/**
 * Último evento que cobre.
 */
seq: number, eventHash: string, 
/**
 * RFC 3339, em UTC.
 */
createdAt: string, 
/**
 * `null` enquanto ninguém declarar que o guardou fora da máquina.
 */
anchor: AnchorView | null, };

export type AnchoringView = { 
/**
 * Eventos depois do último checkpoint que alguém declarou ter guardado fora da máquina.
 */
unanchored: number, 
/**
 * Quando aconteceu o primeiro deles. RFC 3339, em UTC.
 */
since: string | null, signed: SignedStanding, 
/**
 * Do mais avançado para o mais antigo.
 */
checkpoints: Array<CheckpointView>, };

export type CustodyView = { 
/**
 * Uma página, por ordem.
 */
events: Array<CustodyEntry>, 
/**
 * Eventos da cadeia inteira, que é toda verificada de cada vez.
 */
total: number, 
/**
 * Se há outros antes destes.
 */
earlier: boolean, 
/**
 * Primeiro ponto em que a cadeia não bate certo. `None` não prova que não faltem os últimos.
 */
broken: CustodyBreak | null, anchoring: AnchoringView, };

export type CheckpointInput = { caseId: string, checkpointId: string, };

export type AnchorCheckpointInput = { caseId: string, checkpointId: string, 
/**
 * Onde ficou guardado, em texto livre.
 */
location: string, };

export type SavedCheckpoint = { file: string, };

export type ComparisonResult = "MATCHES" | "TRUNCATED" | "DIFFERENT";

export type CustodyComparison = { result: ComparisonResult, 
/**
 * Último evento que o checkpoint cobre.
 */
seq: number, 
/**
 * Eventos que a custódia tem agora.
 */
total: number, 
/**
 * Se o caso tem algum checkpoint assinado com a mesma chave. Sem isso, qualquer pessoa pode ter
 * feito o ficheiro, e o resultado não prova nada por si.
 */
knownSigner: boolean, };

export type ExportKind = "REPORT" | "EVIDENCE_PACKAGE";

export type PreviewExportInput = { caseId: string, kind: ExportKind, 
/**
 * As importações a incluir. Uma anulada fica sempre de fora.
 */
sessionIds: Array<string>, };

export type ExportPackageInput = { caseId: string, kind: ExportKind, sessionIds: Array<string>, 
/**
 * O da pré-visualização: se o caso mudou depois dela, tem de se ver outra vez.
 */
custodySeq: number, 
/**
 * O mesmo, para as marcas, que não estão na custódia.
 */
marks: number, 
/**
 * A pessoa confirmou que o pacote sai sem cifra. Um relatório sai sempre em claro.
 */
clear: boolean, };

export type ExclusionReason = "NOT_SELECTED" | "RUNNING" | "VOIDED";

export type ExportImport = { sessionId: string, sourceDescription: string, 
/**
 * RFC 3339, em UTC.
 */
createdAt: string, total: number, acquired: number, 
/**
 * Registos marcados nas bases desta importação, e quantos deles foram recuperados.
 */
marked: number, markedLost: number, 
/**
 * Ficheiros marcados desta importação.
 */
markedFiles: number, 
/**
 * Porque fica de fora. `null` se é incluída.
 */
exclusion: ExclusionReason | null, };

export type ExportPreview = { 
/**
 * Último evento da custódia que se incluiu.
 */
custodySeq: number, 
/**
 * Mudanças de marcas, de registos e de ficheiros, até agora: cresce com cada uma.
 */
marks: number, included: Array<ExportImport>, excluded: Array<ExportImport>, 
/**
 * Eventos que o relatório vai declarar por ancorar.
 */
unanchored: number, };

export type Exported = { file: string, 
/**
 * Do relatório, ou do manifesto do pacote, que cobre tudo o que ele tem.
 */
sha256: string, 
/**
 * O mesmo relatório para ler ou imprimir. `null` num pacote.
 */
pdf: ExportedPdf | null, 
/**
 * Se ficou assinado um checkpoint que cobre a exportação.
 */
signed: boolean, 
/**
 * O que abre um pacote cifrado. É a única vez que é mostrado.
 */
code: string | null, };

export type ExportedPdf = { file: string, sha256: string, };

export type SetCaseMemberInput = { caseId: string, userId: string, 
/**
 * `true` para incluir, `false` para retirar.
 */
member: boolean, };

export type ReopenCaseInput = { caseId: string, reason: string, };

export type RecoverableCase = { id: string, number: string, };

export type RecoverableCases = { 
/**
 * Onde se põe a cópia da pasta dos casos de outra máquina. Só para mostrar.
 */
folder: string, cases: Array<RecoverableCase>, 
/**
 * Outros que também ninguém abre, mas cuja cópia da chave falta ou não se percebe.
 */
unreadable: number, };

export type RecoverCaseInput = { caseId: string, code: string, 
/**
 * Como num caso novo: quem recupera nunca fica sozinho com ele.
 */
secondMemberId: string, };

export type RestoreCaseMemberInput = { caseId: string, userId: string, };

export type UserDisabled = { 
/**
 * Números dos casos que ficaram sem um responsável que os consiga abrir.
 */
casesWithoutManager: Array<string>, };

export type SelectSourceInput = { folder: boolean, };

export type DeviceArea = "RECORDS" | "WHATSAPP" | "MEDIA" | "OTHER";

export type DeviceAreaView = { area: DeviceArea, files: number, sizeBytes: number, 
/**
 * Ficheiros e pastas que não se podem ler. Num plano, os de uma parte por escolher são só os
 * que não entram nele.
 */
rejected: number, 
/**
 * Se se vai extrair.
 */
chosen: boolean, };

export type BareFoldersView = { count: number, 
/**
 * As primeiras. Nenhuma, se só se escolheram as mensagens, as chamadas e os contactos.
 */
paths: Array<string>, };

export type IphoneView = { iosVersion: string, 
/**
 * Se já tem uma palavra-passe do backup. `null` se ele não o disse.
 */
encryptsBackup: boolean | null, 
/**
 * Bytes ocupados no telefone.
 */
usedBytes: number | null, };

export type DeviceView = { manufacturer: string, model: string, androidVersion: string, securityPatch: string, serial: string, 
/**
 * O relógio do telefone, em milissegundos desde 1970.
 */
clockMs: number | null, 
/**
 * O deste computador, no mesmo momento.
 */
workstationClockMs: number | null, 
/**
 * Utilizadores ou perfis de um Android além do principal, que não se leem. `null` se não se sabe.
 */
otherUsers: number | null, bareFolders: BareFoldersView | null, areas: Array<DeviceAreaView>, 
/**
 * Só de um iPhone, que não tem versão de Android nem partes: extrai-se o backup inteiro.
 */
iphone: IphoneView | null, };

export type ImportSource = { selectionId: string, name: string, 
/**
 * Ficheiros que se podem importar.
 */
files: number, sizeBytes: number, device: DeviceView | null, };

export type PrepareImportInput = { caseId: string, 
/**
 * O que `select_import_source` devolveu.
 */
selectionId: string, sourceDescription: string, 
/**
 * Texto livre, ou vazio.
 */
purpose: string, 
/**
 * Texto livre, ou vazio.
 */
authorizationReference: string, 
/**
 * As partes do telefone que se extraem. Vazio nas outras importações.
 */
areas: Array<DeviceArea>, 
/**
 * Pôr no iPhone, só durante o backup, uma palavra-passe gerada pelo programa. Só num que não tenha nenhuma.
 */
temporaryPassword: boolean, };

export type RejectedItem = { path: string, reasonCode: string, };

export type ImportPlanView = { planHash: string, 
/**
 * Aceitou-se pôr no iPhone uma palavra-passe temporária.
 */
temporaryPassword: boolean, path: string, 
/**
 * Ficheiros que se vão tentar ler.
 */
files: number, sizeBytes: number, 
/**
 * Bases SQLite com ficheiros auxiliares.
 */
groups: number, 
/**
 * Ficheiros e pastas que já se sabe que não vão ser importados.
 */
rejected: number, 
/**
 * Os primeiros desses. Os outros veem-se na lista de evidência.
 */
rejectedItems: Array<RejectedItem>, sourceDescription: string, purpose: string | null, authorizationReference: string | null, device: DeviceView | null, };

export type StartImportInput = { caseId: string, planHash: string, };

export type ImportStatus = "RUNNING" | "COMPLETED" | "PARTIAL" | "FAILED" | "CANCELLING" | "CANCELLED" | "INTERRUPTED";

export type IncidentView = { 
/**
 * `ALTERED`, `MISSING` ou `UNREADABLE`.
 */
reasonCode: string, detectedBy: string, 
/**
 * RFC 3339, em UTC.
 */
detectedAt: string, };

export type FileIdentityView = { 
/**
 * Como em [`FileCategoryView`].
 */
category: string, 
/**
 * `UNKNOWN` se não se reconheceu, e `EMPTY` se não tem nada.
 */
format: string, mime: string, 
/**
 * Falta-lhe uma parte.
 */
partial: boolean, 
/**
 * `ENCRYPTED`, provado pela estrutura; `POSSIBLE`, se só parece; ou `NOT_SEEN`.
 */
encryption: string, 
/**
 * O que prova que está cifrado.
 */
proof: string | null, 
/**
 * `MATCH`, `MISMATCH`, `NO_EXTENSION` ou `UNKNOWN`: a extensão comparada com o conteúdo.
 */
nameMatch: string, };

export type EvidenceView = { objectId: string, 
/**
 * Falhou a verificação: não é evidência selada.
 */
quarantined: boolean, sha256: string | null, 
/**
 * RFC 3339, em UTC.
 */
acquiredAt: string, 
/**
 * A última vez que não passou numa verificação.
 */
incident: IncidentView | null, 
/**
 * O que é, pelo conteúdo. `null` se ainda não se identificou, ou se não se conseguiu ler.
 */
identity: FileIdentityView | null, 
/**
 * Tentou-se identificar, e nunca se conseguiu ler.
 */
unreadable: boolean, 
/**
 * De quem examina, e não da evidência. `null` se não está marcado.
 */
bookmark: BookmarkView | null, };

export type ImportItemView = { path: string, 
/**
 * O nome que tinha no telefone, se é de um backup de iPhone já aberto.
 */
original: string | null, sizeBytes: number, 
/**
 * Um dos valores de `PLAN_ITEM.outcome` (`docs/04-ERD.md`).
 */
outcome: string, reasonCode: string | null, evidence: EvidenceView | null, };

export type VoidView = { by: string, 
/**
 * RFC 3339, em UTC.
 */
at: string, reason: string, };

export type BackupSource = { 
/**
 * Num backup de iPhone, o do `Manifest.db`.
 */
objectId: string, path: string, };

export type BackupPasswordView = { password: string, state: BackupPasswordState, };

export type BackupPasswordState = "OFF" | "ON" | "MAYBE_ON";

export type ProblemView = { 
/**
 * `None` se não ficou registada.
 */
reasonCode: string | null, count: number, };

export type FileCategoryView = { 
/**
 * `IMAGE`, `VIDEO`, `AUDIO`, `DOCUMENT`, `ARCHIVE`, `DATABASE`, `TEXT`, `APP`, `UNKNOWN` ou `EMPTY`.
 */
category: string, count: number, };

export type FileTotalsView = { 
/**
 * Também os vazios e os que não se reconheceram.
 */
identified: number, 
/**
 * Os que se podem pedir agora, com os `unreadable`.
 */
pending: number, 
/**
 * Já se tentaram, e o cofre não os deu.
 */
unreadable: number, 
/**
 * De backups de iPhone por abrir: antes disso não se sabe se estão cifrados.
 */
notOpened: number, 
/**
 * De um backup cifrado já aberto, sem a chave deles.
 */
noKey: number, empty: number, noExtension: number, 
/**
 * O nome diz uma coisa e o conteúdo outra.
 */
mismatched: number, 
/**
 * Provado pela estrutura do ficheiro.
 */
encrypted: number, 
/**
 * Só parece cifrado, por não ter forma nenhuma.
 */
possible: number, 
/**
 * Reconheceram-se, mas falta-lhes uma parte.
 */
partial: number, 
/**
 * Só as que têm ficheiros.
 */
categories: Array<FileCategoryView>, };

export type DocumentTotalsView = { 
/**
 * De que se leu o texto, com os `empty`.
 */
read: number, 
/**
 * Os ZIP de que se fez a lista.
 */
listed: number, 
/**
 * Leram-se por inteiro, e não têm texto nenhum.
 */
empty: number, 
/**
 * Precisam de uma palavra-passe, que nunca se tenta.
 */
encrypted: number, 
/**
 * Chegou-se a um limite, e falta o resto.
 */
cut: number, 
/**
 * Uma parte não se percebeu.
 */
damaged: number, 
/**
 * Os que se podem pedir agora, com os `unreadable`.
 */
pending: number, 
/**
 * Já se tentaram, e o cofre não os deu.
 */
unreadable: number, 
/**
 * Ainda não se leem.
 */
pdf: number, 
/**
 * DOC, XLS, PPT, RTF e ODF, que não se leem.
 */
unsupported: number, 
/**
 * Arquivos que não são ZIP, e aplicações: não se lista o que têm.
 */
archives: number, 
/**
 * Não se reconheceram: podem ser texto numa codificação que não se lê, como Windows-1252.
 */
unrecognised: number, 
/**
 * JSON, XML, listas de propriedades e bases SQLite: têm texto, e não se leem como documentos.
 */
structured: number, };

export type DocumentInput = { caseId: string, objectId: string, 
/**
 * O `more` da página anterior, ou zero.
 */
after: number, };

export type DocumentState = "NOT_IDENTIFIED" | "PENDING" | "READ" | "ENCRYPTED" | "UNREADABLE" | "PDF_NOT_READ" | "UNSUPPORTED" | "ARCHIVE_NOT_LISTED" | "UNRECOGNISED" | "NOT_A_DOCUMENT";

export type DocumentMetadataView = { 
/**
 * Um código do parser, como `TITLE`.
 */
name: string, value: string, };

export type TextPieceView = { id: number, 
/**
 * `PAGE`, `SHEET`, `SLIDE`, `SLIDE_NOTES`, `HEADER`, `FOOTER`, `NOTE`, `COMMENT`, `DELETED` ou `LINE`.
 */
kind: string, 
/**
 * O número da página, da folha, do diapositivo ou da primeira linha.
 */
part: number | null, 
/**
 * O nome da folha, ou de quem comentou.
 */
name: string | null, 
/**
 * Tal como está no documento.
 */
text: string, };

export type ArchiveEntryView = { id: number, name: string, 
/**
 * O ZIP não diz em que codificação está o nome.
 */
guessed: boolean, size: number, packed: number, 
/**
 * Como lá está, sem fuso.
 */
modified: string, encrypted: boolean, };

export type DocumentView = { state: DocumentState, 
/**
 * O que os bytes dizem que é.
 */
format: string | null, 
/**
 * A análise de onde veio isto.
 */
jobId: string | null, cut: boolean, damaged: boolean, 
/**
 * Há entradas do ZIP a ocupar os mesmos bytes, o que nenhum programa faz.
 */
overlaps: boolean, 
/**
 * Leu-se por inteiro, e não tem texto nenhum.
 */
empty: boolean, 
/**
 * Páginas, folhas ou diapositivos. `None` se não os há, ou se o documento não diz onde as páginas acabam.
 */
parts: number | null, 
/**
 * Quantas entradas de um ZIP se listaram.
 */
entries: number, 
/**
 * Só na primeira página.
 */
metadata: Array<DocumentMetadataView>, text: Array<TextPieceView>, listed: Array<ArchiveEntryView>, 
/**
 * Para pedir a página seguinte. `None` se não há mais.
 */
more: number | null, };

export type ImportView = { sessionId: string, status: ImportStatus, sourceDescription: string, purpose: string | null, authorizationReference: string | null, 
/**
 * Quem confirmou o plano e o executou.
 */
operator: string, 
/**
 * RFC 3339, em UTC.
 */
createdAt: string, finishedAt: string | null, planHash: string, 
/**
 * Itens do plano.
 */
total: number, acquired: number, 
/**
 * Itens que se tentaram, ou recusaram, e não foram adquiridos.
 */
failed: number, 
/**
 * Os `failed`, juntos por razão, a mais frequente primeiro.
 */
problems: Array<ProblemView>, 
/**
 * Os primeiros itens: antes de todos, os que não foram adquiridos.
 */
items: Array<ImportItemView>, 
/**
 * `null` se não veio nenhuma, se a extração é de antes de se registarem, ou se não se escolheu nenhuma parte
 * com ficheiros: aí só fica o número, na custódia.
 */
bareFolders: BareFoldersView | null, 
/**
 * Os backups de iPhone que vieram nela. Nenhum, se foi anulada.
 */
backups: Array<BackupSource>, 
/**
 * As bases em cópias cifradas do WhatsApp, e os ficheiros que podem ser a chave delas.
 */
copies: Array<BackupSource>, keyFiles: Array<BackupSource>, 
/**
 * Os contactos, as SMS e as chamadas que um Android respondeu, por esta ordem.
 */
answers: Array<BackupSource>, 
/**
 * Imagens seladas, pelo nome do ficheiro.
 */
images: number, 
/**
 * Imagens de que falta ler a data, o local e a câmara, com `ReadImages`.
 */
unreadImages: number, 
/**
 * O que são os ficheiros, pelo conteúdo. `None` se foi anulada.
 */
files: FileTotalsView | null, 
/**
 * O que se leu dos documentos. `None` se foi anulada.
 */
documents: DocumentTotalsView | null, 
/**
 * Foi anulada: o conteúdo não se abre nem sai do caso. O estado continua a ser o do que
 * aconteceu.
 */
voided: VoidView | null, 
/**
 * Só se se aceitou pôr uma no iPhone.
 */
backupPassword: BackupPasswordView | null, };

export type ImportInput = { caseId: string, sessionId: string, };

export type VoidImportInput = { caseId: string, sessionId: string, reason: string, };

export type ImportItemsInput = { caseId: string, sessionId: string, 
/**
 * Quantos já se têm.
 */
offset: number, };

export type FilesInput = { caseId: string, 
/**
 * `null` procura em todas as importações que não se anularam.
 */
sessionId: string | null, 
/**
 * Como em [`FileCategoryView`].
 */
category: string | null, 
/**
 * Palavras que o nome ou o caminho têm. É o do telefone, se se conhece.
 */
name: string, 
/**
 * Só os que têm uma extensão que não condiz com o conteúdo.
 */
mismatched: boolean, 
/**
 * `ENCRYPTED` ou `POSSIBLE`.
 */
encryption: string | null, 
/**
 * Só os que têm outro igual no caso.
 */
copied: boolean, 
/**
 * Só os que são iguais a este objeto, e ele.
 */
copiesOf: string | null, 
/**
 * Só os que estão numa destas listas de hashes, pelo `id` delas. As que já não se usam não contam.
 */
hashLists: Array<string> | null, 
/**
 * O `entry` do último que já se tem, ou zero.
 */
after: number, 
/**
 * Quantos se querem. Dão-se pelo menos 50 e no máximo 1000, se os houver.
 */
limit: number, };

export type Incomparable = "ENCRYPTED_BACKUP" | "UNOPENED_BACKUP";

export type ListedInView = { id: string, name: string, version: string | null, };

export type FileView = { entry: number, 
/**
 * A importação de onde veio.
 */
sessionId: string, item: ImportItemView, 
/**
 * Quantos outros têm o mesmo SHA-256 e o mesmo tamanho, no caso todo.
 */
copies: number, 
/**
 * Porque o hash dele não serve para o comparar, se não serve.
 */
incomparable: Incomparable | null, 
/**
 * As listas de hashes em uso onde está. Não diz o que o ficheiro é, e vazio não diz nada dele.
 */
hashLists: Array<ListedInView>, };

export type FilesView = { 
/**
 * Os que servem ao todo.
 */
total: number, 
/**
 * Ficheiros da importação, ou do caso, por identificar: a categoria, a extensão e a cifra não os encontram.
 */
unidentified: number, 
/**
 * Ficheiros da importação, ou do caso, que não se podem comparar com os outros nem com uma lista: `copied` e
 * `hashLists` não os encontram. Só vem com um desses filtros.
 */
incomparable: number | null, 
/**
 * Pela ordem em que entraram no caso.
 */
files: Array<FileView>, };

export type AddHashListInput = { caseId: string, name: string, 
/**
 * Vazia se não tiver nenhuma.
 */
version: string, 
/**
 * De quem veio. Texto livre.
 */
origin: string, };

export type UseHashListInput = { caseId: string, listId: string, used: boolean, };

export type HashListView = { id: string, name: string, version: string | null, origin: string, 
/**
 * O do ficheiro da lista.
 */
sha256: string, 
/**
 * Hashes diferentes.
 */
hashes: number, 
/**
 * Linhas com um hash que já lá estava.
 */
repeated: number, 
/**
 * Linhas que não são um SHA-256, e que não se guardaram.
 */
invalid: number, addedBy: string, addedAt: string, 
/**
 * Falso se já não se usa.
 */
used: boolean, };

export type VerifyEvidenceInput = { caseId: string, 
/**
 * `null` para todo o caso.
 */
objectId: string | null, };

export type StartProcessingInput = { caseId: string, objectId: string, 
/**
 * A de um backup de iPhone cifrado, para o seu `Manifest.db`, ou os 64 algarismos de uma cópia do
 * WhatsApp. Não se guarda.
 */
password: string | null, 
/**
 * O ficheiro da chave de uma cópia do WhatsApp, selado neste caso.
 */
keyObjectId: string | null, };

export type ReadImagesInput = { caseId: string, sessionId: string, };

export type JobInput = { caseId: string, jobId: string, };

export type RowsInput = { caseId: string, jobId: string, 
/**
 * `null` para as linhas que não se sabe de que tabela são.
 */
table: number | null, 
/**
 * As que já não estão vivas, em vez das que estão. Nunca vêm juntas.
 */
lost: boolean, 
/**
 * O `id` da última que já se tem, ou zero.
 */
after: number, };

export type JobStatus = "RUNNING" | "COMPLETED" | "INCOMPLETE" | "INTERRUPTED";

export type BesideState = "NONE" | "INCLUDED" | "UNAVAILABLE";

export type JobView = { id: string, objectId: string, path: string, 
/**
 * O nome que tinha no telefone, se é de um backup de iPhone já aberto.
 */
original: string | null, 
/**
 * Quantas imagens recebeu, e `path` é a primeira. Zero se não era de imagens.
 */
images: number, 
/**
 * Quantos ficheiros recebeu para identificar, e `path` é o primeiro. Zero se não era isso.
 */
files: number, status: JobStatus, 
/**
 * Porque ficou incompleta.
 */
stopReason: string | null, parser: string, parserVersion: string, moduleSha256: string, wal: BesideState, 
/**
 * O mesmo para o `-journal`.
 */
journal: BesideState, 
/**
 * Procurou nas versões antigas das páginas. As análises de versões anteriores do programa não o faziam.
 */
versionsSearched: boolean, 
/**
 * Há avisos de que não se leu tudo, mesmo que tenha chegado ao fim.
 */
gaps: boolean, 
/**
 * O que se reconheceu até agora.
 */
artifacts: ArtifactCounts, startedBy: string, 
/**
 * RFC 3339, em UTC.
 */
startedAt: string, finishedAt: string | null, };

export type TableView = { 
/**
 * `null` para as linhas que não se sabe de que tabela são.
 */
position: number | null, name: string | null, 
/**
 * Como a tabela era antes do WAL.
 */
previous: boolean, 
/**
 * `null` se não se percebeu a declaração.
 */
columns: Array<string> | null, hiddenColumns: number, 
/**
 * Linhas na base, tal como estava.
 */
live: number, 
/**
 * As que já não estão na base: versões que o WAL substituiu ou apagou, e o que se encontrou em
 * espaço livre.
 */
lost: number, };

export type WarningView = { code: string, count: number, detail: number, 
/**
 * Diz que pode faltar alguma coisa. Os outros são normais numa base em uso.
 */
gap: boolean, };

export type ParsedView = { job: JobView, tables: Array<TableView>, warnings: Array<WarningView>, artifacts: ArtifactCounts, artifactNotes: Array<ArtifactNoteView>, 
/**
 * Só na análise do `Manifest.db` de um backup de iPhone que se abriu.
 */
backup: BackupView | null, 
/**
 * Só numa análise de imagens.
 */
images: ImageCountsView | null, };

export type CellKind = "NULL" | "ABSENT" | "INTEGER" | "REAL" | "TEXT" | "BLOB";

export type CellView = { kind: CellKind, text: string, 
/**
 * Há mais do que se mostra.
 */
cut: boolean, 
/**
 * Bytes, num texto ou num valor binário.
 */
size: number, };

export type RowView = { id: number, 
/**
 * `LIVE`, `WAL_ONLY`, `WAL_MODIFIED`, `SUPERSEDED` ou `RECOVERED`.
 */
origin: string, 
/**
 * O número da linha na tabela.
 */
number: string | null, page: number, offset: number, 
/**
 * Falta uma parte.
 */
truncated: boolean, 
/**
 * `null` se estava nas páginas da base tal como ela se abre.
 */
version: VersionView | null, 
/**
 * Há uma linha viva com o mesmo número: esta pode ser uma versão antiga dela. `null` se não se
 * pode saber, ou se a linha está viva.
 */
stillLive: boolean | null, values: Array<CellView>, hiddenValues: number, };

export type ArtifactsInput = { caseId: string, jobId: string, kind: ArtifactKind, 
/**
 * As que já não estão na base, em vez das que estão. Nunca vêm juntas.
 */
lost: boolean, 
/**
 * Quantas já se têm.
 */
skip: number, };

export type CompareInput = { caseId: string, 
/**
 * A análise da cópia onde se vai buscar o que se mostra.
 */
jobId: string, 
/**
 * A análise da cópia onde se procura.
 */
otherJobId: string, kind: ArtifactKind, 
/**
 * Quantas já se têm.
 */
skip: number, };

export type ComparisonView = { 
/**
 * Quantas faltam na outra, e não só nesta página.
 */
total: number, 
/**
 * Quantas há na base da outra. Se nenhuma, pode ser de outra aplicação.
 */
otherTotal: number, 
/**
 * Das que faltam, quantas têm na outra uma com a mesma data, sentido, texto e tipo de ficheiro, mas com
 * outro número ou conversa. O WhatsApp muda o endereço de conversas inteiras.
 */
readdressedTotal: number, 
/**
 * O `id` de cada uma dessas, nesta página.
 */
readdressed: Array<number>, 
/**
 * A outra cópia leu-se toda. Se não, o que falta pode estar lá na mesma.
 */
otherRead: boolean, artifacts: Array<ArtifactView>, };

export type ConversationsInput = { caseId: string, jobId: string, 
/**
 * Quantas já se têm.
 */
skip: number, };

export type ConversationInput = { caseId: string, jobId: string, 
/**
 * O `key` de `ConversationView`.
 */
key: string | null, 
/**
 * As que já não estão na base, em vez das que estão. Nunca vêm juntas.
 */
lost: boolean, 
/**
 * Quantas já se têm.
 */
skip: number, };

export type ConversationsView = { 
/**
 * Quantas há, e não só nesta página.
 */
total: number, conversations: Array<ConversationView>, };

export type Included = "RECORDS" | "IMAGES" | "IMAGES_WITHOUT_ZONE" | "FILES";

export type SearchInput = { caseId: string, 
/**
 * Palavras, ou partes delas, que têm de aparecer todas.
 */
text: string, 
/**
 * Um número, uma parte dele, ou um nome.
 */
person: string, 
/**
 * Milissegundos desde 1970, em UTC.
 */
fromMs: number | null, 
/**
 * O primeiro instante que já não conta.
 */
untilMs: number | null, 
/**
 * `ANDROID`, `IPHONE` ou `WHATSAPP`.
 */
application: string | null, 
/**
 * Só o que veio nesta importação.
 */
sessionId: string | null, 
/**
 * `null` para as mensagens e as chamadas.
 */
kind: ArtifactKind | null, 
/**
 * As que não estão vivas na base, em vez das que estão. Nunca vêm juntas.
 */
lost: boolean, 
/**
 * Só o que está marcado: os registos de qualquer tipo, se `kind` for `null`.
 */
marked: boolean, 
/**
 * O que se procura. Sem nada, só os registos.
 */
include?: Array<Included>, 
/**
 * Quantas já se têm.
 */
skip: number, };

export type BookmarkInput = { caseId: string, artifactId: number, 
/**
 * Falso para lhe tirar a marca.
 */
marked: boolean, 
/**
 * Vazia se não tiver nenhuma.
 */
note: string, };

export type BookmarkFileInput = { caseId: string, objectId: string, 
/**
 * Falso para lhe tirar a marca.
 */
marked: boolean, 
/**
 * Vazia se não tiver nenhuma.
 */
note: string, };

export type BookmarkView = { note: string | null, by: string, 
/**
 * RFC 3339, em UTC.
 */
at: string, };

export type TimePrecision = "SECOND" | "MILLISECOND";

export type FoundRecordView = { 
/**
 * A base, com o nome que tinha no telefone se se souber.
 */
path: string, 
/**
 * Como em `SearchInput`.
 */
application: string | null, 
/**
 * `null` se não há uma data.
 */
timePrecision: TimePrecision | null, artifact: ArtifactView, };

export type TextPlaceView = { kind: string, part: number | null, name: string | null, };

export type FoundView = { "type": "RECORD" } & FoundRecordView | { "type": "IMAGE", file: FileView, timeMs: number | null, image: ImageView, } | { "type": "FILE", file: FileView, timeMs: number | null, } | { "type": "DOCUMENT", file: FileView, timeMs: number | null, place: TextPlaceView, 
/**
 * À volta da primeira palavra que se encontrou. O que não se vê está à vista, como `[U+202E]`.
 */
excerpt: string, };

export type SearchedFilesView = { 
/**
 * Quantos se encontraram, sem os registos.
 */
total: number, 
/**
 * As imagens que servem, com uma hora sem fuso e sem a dos satélites. As quatro primeiras são zero se não se pediram
 * imagens.
 */
withoutZone: number, 
/**
 * As que servem, e não dizem quando foram tiradas.
 */
withoutDate: number, 
/**
 * As que ainda não se leram.
 */
imagesUnread: number, 
/**
 * As que não têm uma data que se saiba ler: GIF, BMP, e as que o leitor não reconheceu.
 */
imagesUnsupported: number, 
/**
 * Os ficheiros que ainda não se tentaram identificar: podem ser documentos ou imagens. Este e o seguinte só se
 * contam quando se procura no texto deles, ou se pedem imagens.
 */
unidentified: number, 
/**
 * Os que já se tentaram identificar, e o cofre não deu.
 */
unreadable: number, 
/**
 * O que se leu e o que não se leu dos documentos. `null` se não se procurou no texto deles.
 */
documents: DocumentTotalsView | null, };

export type SearchView = { 
/**
 * Quantas estão na base, e quantas não. Os números que se seguem são das duas juntas.
 */
total: number, lostTotal: number, 
/**
 * Ficaram de fora porque se pediram datas e estas não têm uma.
 */
undated: number, 
/**
 * Não têm o que se procurou, mas falta-lhes texto, ou não se conseguiu ler.
 */
unread: number, 
/**
 * Procurou-se uma pessoa, e não se sabe de quem são estas.
 */
anonymous: number, 
/**
 * As bases que não se leram todas: pode lá haver mais, ou nomes que não se encontraram.
 */
partial: Array<string>, 
/**
 * As outras em que pode faltar alguma coisa do que foi apagado, ou um valor.
 */
gaps: Array<string>, 
/**
 * Análises de uma base de que se usou outra, mais completa ou mais recente.
 */
repeated: number, 
/**
 * `null` se não se pediram, ou se se pediu uma pessoa ou uma aplicação, que os ficheiros não têm.
 */
files: SearchedFilesView | null, 
/**
 * Uma marca do que já se analisou e muda a ordem, e do que está anulado. Se mudar entre duas páginas, a ordem dos ficheiros já pode
 * ser outra, mesmo com os mesmos totais: volta-se a pedir do princípio. `null` se `files` o for.
 */
revision: string | null, found: Array<FoundView>, };

export type LinkRef = { sessionId: string, 
/**
 * Como em `SearchInput`.
 */
application: string | null, 
/**
 * `null` é o telefone. Uma pessoa só está aqui se `other` for um grupo.
 */
person: string | null, 
/**
 * A outra pessoa, ou o grupo.
 */
other: string, };

export type LinksInput = { caseId: string, 
/**
 * Como em `SearchInput`, e o mesmo para o que se segue.
 */
sessionId: string | null, application: string | null, fromMs: number | null, untilMs: number | null, 
/**
 * Só esta, com os registos que a provam. A importação e a aplicação são as dela.
 */
link: LinkRef | null, 
/**
 * Quantas ligações já se têm; com `link`, quantos registos dela.
 */
skip: number, };

export type CountsView = { messages: number, calls: number, };

export type DayView = { 
/**
 * Dias desde 1970, em UTC.
 */
day: number, counts: CountsView, };

export type LinkView = { link: LinkRef, group: boolean, 
/**
 * O nome do grupo.
 */
name: string | null, 
/**
 * Os que os contactos da mesma importação dão aos dois.
 */
names: Array<KnownName>, counts: CountsView, 
/**
 * Destas, as que saíram do telefone e as que chegaram a ele. As que faltam não o dizem.
 */
outgoing: number, incoming: number, firstMs: number | null, lastMs: number | null, };

export type LinksView = { 
/**
 * Quantas ligações há, e não só nesta página.
 */
total: number, 
/**
 * Os registos que contaram, cada um uma vez. Um pode provar várias ligações, se foi para várias pessoas.
 */
counts: CountsView, 
/**
 * Destes, os que não se sabe ao certo de quem são: não estão em nenhuma ligação.
 */
nobody: number, 
/**
 * Dos que contaram, os que não são uma comunicação: não chegaram a sair do telefone, ou são avisos da conversa.
 */
noContact: number, 
/**
 * Os que não têm data. Não estão nos dias nem nas horas e, se se pediram datas, não contaram.
 */
undated: number, 
/**
 * Os que não estão na base. Nunca contam com os outros.
 */
lostTotal: number, 
/**
 * Os que têm um igual noutra base do caso, e por isso contaram mais do que uma vez.
 */
copies: number, 
/**
 * Só os dias que têm alguma coisa, por ordem.
 */
days: Array<DayView>, 
/**
 * Registos de dias mais antigos, que já não couberam.
 */
daysLeft: number, 
/**
 * As 24 horas do dia, em UTC.
 */
hours: Array<CountsView>, links: Array<LinkView>, 
/**
 * Uma página dos registos da ligação que se escolheu, do mais recente para o mais antigo.
 */
found: Array<FoundRecordView>, 
/**
 * Como em `SearchView`, e o mesmo para o que se segue.
 */
partial: Array<string>, gaps: Array<string>, repeated: number, };

export type ConversationView = { 
/**
 * Para a abrir. `null` junta as mensagens e chamadas sem conversa nem número.
 */
key: string | null, 
/**
 * O endereço da pessoa ou do grupo, se se sabe.
 */
address: string | null, 
/**
 * Não se sabe que conversa é: pode ser a dois ou de um grupo.
 */
uncertain: boolean, name: string | null, 
/**
 * Os outros números que lá aparecem, só os primeiros, e quantos são.
 */
people: Array<string>, 
/**
 * Os nomes que os contactos dão a estes números.
 */
names: Array<KnownName>, peopleTotal: number, messages: number, calls: number, lostMessages: number, lostCalls: number, 
/**
 * Milissegundos desde 1970, em UTC, do que está na base. Se já não está lá nada, do resto, e o
 * nome e os números também.
 */
firstMs: number | null, lastMs: number | null, };

export type VersionView = { 
/**
 * `BASE_REPLACED`, `WAL_OLD`, `WAL_UNCOMMITTED` ou `JOURNAL`.
 */
place: string, 
/**
 * O byte desse ficheiro onde a página começa.
 */
offset: number, };

export type ArtifactKind = "MESSAGE" | "CALL" | "MEMBER" | "CONTACT";

export type KnownName = { number: string, name: string, 
/**
 * É o que a pessoa deu a si própria, e não o que lhe deu o dono do telefone.
 */
own: boolean, 
/**
 * O contacto foi apagado, ou não se sabe ao certo se o nome é deste número.
 */
uncertain: boolean, 
/**
 * A base de contactos de onde veio: uma importação pode ter mais do que um telefone.
 */
path: string, 
/**
 * Outra base da mesma importação dá-lhe o mesmo nome.
 */
elsewhere: boolean, 
/**
 * O número tem mais nomes, que não se mostram.
 */
more: boolean, };

export type ArtifactCounts = { messages: number, lostMessages: number, calls: number, lostCalls: number, 
/**
 * Pessoas de grupos.
 */
members: number, lostMembers: number, contacts: number, lostContacts: number, };

export type ArtifactNoteView = { code: string, 
/**
 * O nome da tabela, ou vazio.
 */
subject: string, count: number, };

export type MediaState = "PRESENT" | "MISSING" | "AMBIGUOUS";

export type MediaView = { 
/**
 * `IMAGE`, `VIDEO`, `AUDIO`, `DOCUMENT`, `GIF`, `STICKER` ou `OTHER`.
 */
kind: string, 
/**
 * Onde a aplicação diz que está. `null` se o telefone não o guardou.
 */
path: string | null, name: string | null, 
/**
 * O que se escreveu com ele.
 */
caption: string | null, mime: string | null, size: number | null, 
/**
 * Tudo o que está acima veio de uma linha apagada, e pode não ser desta mensagem.
 */
recovered: boolean, state: MediaState, 
/**
 * O ficheiro selado, e o seu nome. Só se `state` for `PRESENT`.
 */
objectId: string | null, file: string | null, 
/**
 * Se o conteúdo é o que a mensagem diz.
 */
confirmed: boolean | null, };

export type ArtifactView = { id: number, kind: ArtifactKind, 
/**
 * `INCOMING` ou `OUTGOING`.
 */
direction: string | null, state: string | null, 
/**
 * Apagada no telefone, que ainda a guarda por uns dias.
 */
recentlyDeleted: boolean, number: string | null, 
/**
 * O número veio de uma linha apagada, e pode não ser o certo.
 */
numberRecovered: boolean, service: string | null, 
/**
 * A data como está na base.
 */
timeRaw: string | null, 
/**
 * Milissegundos desde 1970, em UTC.
 */
timeMs: number | null, 
/**
 * Segundos.
 */
duration: number | null, text: string | null, 
/**
 * Há um texto, mas num formato que não se conseguiu ler.
 */
textUnreadable: boolean, 
/**
 * Há mais texto do que se mostra: tem `size` bytes.
 */
cut: boolean, size: number, 
/**
 * O endereço da conversa ou do grupo, se a aplicação o distingue do da pessoa.
 */
chat: string | null, chatName: string | null, 
/**
 * O nome da pessoa, como a aplicação o guarda.
 */
name: string | null, 
/**
 * Os nomes que os contactos dão a `number` e a `recipients`.
 */
names: Array<KnownName>, 
/**
 * Só nas chamadas.
 */
video: boolean | null, media: MediaView | null, 
/**
 * Os outros ficheiros, numa mensagem com vários.
 */
more: Array<MediaView>, 
/**
 * O assunto de uma MMS.
 */
subject: string | null, 
/**
 * As pessoas que a receberam, se foram várias. Uma delas pode ser a do telefone.
 */
recipients: string | null, 
/**
 * `RECOVERED`: o texto veio de uma linha apagada. `PARTIAL`: falta uma parte. `UNKNOWN`: não se
 * sabe se tinha texto.
 */
textNote: string | null, table: string, 
/**
 * Como em `RowView`, e o mesmo para o que se segue.
 */
origin: string, rowNumber: string | null, page: number, offset: number, truncated: boolean, version: VersionView | null, stillLive: boolean | null, bookmark: BookmarkView | null, };

export type BackupView = { encrypted: boolean, files: number, 
/**
 * Os que já não estavam na lista.
 */
lostFiles: number, };

export type BackupFilesInput = { caseId: string, 
/**
 * A análise do `Manifest.db`.
 */
jobId: string, 
/**
 * Uma parte do nome. Vazio para todos.
 */
search: string, 
/**
 * Os que já não estavam na lista do backup, em vez dos que estão. Nunca vêm juntos.
 */
lost: boolean, 
/**
 * Quantos já se têm.
 */
skip: number, };

export type BackupFilesView = { 
/**
 * Quantos há com este nome, e não só nesta página.
 */
total: number, files: Array<BackupFileView>, };

export type BackupFileView = { id: number, 
/**
 * A aplicação, ou a parte do telefone, a que pertence.
 */
domain: string, path: string, 
/**
 * `null` se o ficheiro não está selado na mesma importação.
 */
objectId: string | null, sizeBytes: number | null, 
/**
 * Milissegundos desde 1970, em UTC.
 */
modifiedMs: number | null, 
/**
 * Como em `RowView`: de onde veio a linha da lista.
 */
origin: string, };

export type ImageCountsView = { total: number, dated: number, placed: number, withCamera: number, 
/**
 * Lidas, e sem nenhum campo de EXIF.
 */
bare: number, 
/**
 * Não se leram, ou só em parte.
 */
damaged: number, };

export type ImagesInput = { caseId: string, jobId: string, 
/**
 * Quantas já se têm.
 */
skip: number, };

export type SimilarInput = { caseId: string, objectId: string, 
/**
 * Quantas já se têm.
 */
skip: number, };

export type NotComparedView = { 
/**
 * Quase todas da mesma cor, ou com pouca coisa sobre um fundo liso: pareciam-se umas com as outras.
 */
flat: number, 
/**
 * De um formato que não se sabe abrir, como o HEIC.
 */
unsupported: number, 
/**
 * Estragadas, grandes demais, ou que fizeram falhar quem as lê.
 */
failed: number, 
/**
 * As que se podem pedir agora, com as `unreadable`.
 */
pending: number, 
/**
 * Já se tentaram, e o cofre não as deu.
 */
unreadable: number, 
/**
 * De um backup cifrado de iPhone que não tem a chave delas.
 */
noKey: number, 
/**
 * Ficheiros do caso por identificar: podem ser imagens com outro nome.
 */
unidentified: number, };

export type SimilarImageView = { objectId: string, path: string, 
/**
 * O domínio e o caminho que tinha no telefone, se é de um backup já aberto.
 */
original: string | null, sessionId: string, 
/**
 * A descrição e a data da importação.
 */
source: string, importedAt: string, 
/**
 * Bits diferentes, de 64.
 */
distance: number, 
/**
 * O mesmo SHA-256 e o mesmo tamanho. Só isto diz que é a mesma.
 */
identical: boolean, };

export type SimilarView = { 
/**
 * O que se percebeu da escolhida: `READ`, ou porque não se compara (`FLAT`, `UNSUPPORTED`, `DAMAGED`,
 * `TOO_LARGE`, `FAILED`, `UNREADABLE`, `NO_KEY`, `NOT_AN_IMAGE`). `null` se ainda não se tentou.
 */
state: string | null, 
/**
 * Imagens do caso que se podem comparar, com a escolhida. Se mudar entre duas páginas, a lista já é outra.
 */
compared: number, 
/**
 * As que não se compararam. Só com a primeira página, porque contá-las demora: `null` nas outras.
 */
missing: NotComparedView | null, 
/**
 * Bits diferentes, no máximo, entre duas que se dizem parecidas.
 */
limit: number, 
/**
 * Quantas são parecidas ao todo.
 */
total: number, 
/**
 * Das mais parecidas para as menos.
 */
images: Array<SimilarImageView>, };

export type MediaInput = { caseId: string, objectId: string, };

export type PreviewPicture = { 
/**
 * As medidas do original.
 */
width: number, height: number, 
/**
 * Em base64.
 */
jpeg: string, };

export type PreviewView = { image: PreviewPicture | null, 
/**
 * Um `PreviewFailure` do broker.
 */
failure: string | null, };

export type OpenedMedia = { 
/**
 * O formato, pelo conteúdo e não pelo nome. É um dos que [`media_type`](crate::media_type) conhece.
 */
format: string | null, 
/**
 * Um `PreviewFailure` do broker.
 */
failure: string | null, };

export type ImageView = { objectId: string, path: string, 
/**
 * O nome que tinha no telefone, se é de um backup de iPhone já aberto.
 */
original: string | null, 
/**
 * O número dela nas tabelas da análise.
 */
number: number, 
/**
 * `READ`, `PARTIAL`, `UNKNOWN` ou `UNREADABLE`.
 */
state: string, format: string | null, 
/**
 * Quantos campos tem o EXIF.
 */
tags: number, 
/**
 * A hora do relógio da câmara, como está na imagem.
 */
takenRaw: string | null, 
/**
 * De que campo veio: `ORIGINAL`, `DIGITIZED` ou `MODIFIED`.
 */
takenKind: string | null, 
/**
 * Sem o fuso não se sabe a hora em UTC, que são milissegundos desde 1970.
 */
takenOffset: string | null, takenMs: number | null, 
/**
 * A hora dos satélites, em UTC.
 */
gpsMs: number | null, place: PlaceView | null, 
/**
 * Metros.
 */
altitude: string | null, make: string | null, model: string | null, software: string | null, };

export type PlaceView = { latitude: string, longitude: string, };
