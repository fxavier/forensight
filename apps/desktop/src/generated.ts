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

export type ActivityKind = "IMPORT" | "RECOVERY" | "VERIFICATION" | "EXPORT";

export type Activity = { kind: ActivityKind, percent: number, };

export type AppStatus = { version: string, broker: BrokerState, storage: StorageState, session: SessionStatus | null, 
/**
 * O que está a correr no cofre, em qualquer caso. `null` se não houver nada.
 */
activity: Activity | null, };

export type CommandErrorCode = "NOT_AUTHENTICATED" | "SESSION_LOCKED" | "SESSION_ACTIVE" | "REAUTHENTICATION_REQUIRED" | "PASSWORD_REQUIRED" | "FORBIDDEN" | "INVALID_CREDENTIALS" | "THROTTLED" | "ALREADY_INITIALISED" | "INVALID_USERNAME" | "INVALID_DISPLAY_NAME" | "INVALID_PASSWORD" | "PASSWORD_REUSED" | "USERNAME_TAKEN" | "OWN_ACCOUNT" | "VERIFIED_ADMINISTRATOR" | "ACCOUNT_CHANGED" | "VERIFIER_NOT_ALLOWED" | "KEY_ALREADY_VERIFIED" | "KEY_NOT_VERIFIED" | "RECOVERY_KEY_CHANGED" | "RECOVERY_CODE_WRONG" | "RECOVERY_KEY_MISSING" | "INVALID_CASE_DETAILS" | "MEMBER_NOT_ELIGIBLE" | "MEMBER_NOT_VERIFIED" | "MANAGER_REQUIRED" | "TWO_MEMBERS_REQUIRED" | "CASE_CHANGED" | "INVALID_REASON" | "LAST_MANAGER" | "MEMBER_OF_CASES" | "CASE_NOT_FOUND" | "CASE_UNREADABLE" | "SOURCE_NOT_USABLE" | "TOO_MANY_FILES" | "INVALID_IMPORT_DETAILS" | "PLAN_CHANGED" | "IMPORT_RUNNING" | "NOTHING_TO_VERIFY" | "CUSTODY_REGRESSED" | "CUSTODY_BROKEN" | "CHECKPOINTS_DAMAGED" | "INVALID_LOCATION" | "INVALID_CHECKPOINT" | "CHECKPOINT_OF_ANOTHER_CASE" | "FILE_NOT_SAVED" | "EXPORT_LEFT_BEHIND" | "TOO_MANY_OBJECTS" | "NOTHING_TO_EXPORT" | "EXPORT_CANCELLED" | "BROKER_UNAVAILABLE" | "KEY_UNAVAILABLE" | "APP_IN_USE" | "STORAGE_UNAVAILABLE" | "STORAGE_FULL" | "DATABASE_UNREADABLE" | "DATABASE_NEWER" | "INTERNAL_ERROR";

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
 * Porque fica de fora. `null` se é incluída.
 */
exclusion: ExclusionReason | null, };

export type ExportPreview = { 
/**
 * Último evento da custódia que se incluiu.
 */
custodySeq: number, included: Array<ExportImport>, excluded: Array<ExportImport>, 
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
 * Se ficou assinado um checkpoint que cobre a exportação.
 */
signed: boolean, 
/**
 * O que abre um pacote cifrado. É a única vez que é mostrado.
 */
code: string | null, };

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

export type ImportSource = { selectionId: string, name: string, 
/**
 * Ficheiros que se podem importar.
 */
files: number, sizeBytes: number, };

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
authorizationReference: string, };

export type RejectedItem = { path: string, reasonCode: string, };

export type ImportPlanView = { planHash: string, path: string, 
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
rejectedItems: Array<RejectedItem>, sourceDescription: string, purpose: string | null, authorizationReference: string | null, };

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
incident: IncidentView | null, };

export type ImportItemView = { path: string, sizeBytes: number, 
/**
 * Um dos valores de `PLAN_ITEM.outcome` (`docs/04-ERD.md`).
 */
outcome: string, reasonCode: string | null, evidence: EvidenceView | null, };

export type VoidView = { by: string, 
/**
 * RFC 3339, em UTC.
 */
at: string, reason: string, };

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
 * Os primeiros itens: antes de todos, os que não foram adquiridos.
 */
items: Array<ImportItemView>, 
/**
 * Foi anulada: o conteúdo não se abre nem sai do caso. O estado continua a ser o do que
 * aconteceu.
 */
voided: VoidView | null, };

export type ImportInput = { caseId: string, sessionId: string, };

export type VoidImportInput = { caseId: string, sessionId: string, reason: string, };

export type ImportItemsInput = { caseId: string, sessionId: string, 
/**
 * Quantos já se têm.
 */
offset: number, };

export type VerifyEvidenceInput = { caseId: string, 
/**
 * `null` para todo o caso.
 */
objectId: string | null, };
