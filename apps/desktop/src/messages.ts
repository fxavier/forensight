import type { CommandErrorCode, Role, StorageState } from "./generated";

const retry = (seconds: number | null) => {
  if (seconds === null) return "Aguarde e tente de novo.";
  if (seconds === 1) return "Tente de novo dentro de 1 segundo.";
  return seconds <= 60
    ? `Tente de novo dentro de ${String(seconds)} segundos.`
    : `Tente de novo dentro de ${String(Math.ceil(seconds / 60))} minutos.`;
};

const keyUnavailable =
  "O sistema operativo não entregou a chave da base de dados. Nada foi apagado. Confirme que entrou no computador com o utilizador habitual, feche a aplicação e volte a abri-la. Se continuar, contacte o suporte e não apague a pasta de dados.";
const inUse =
  "A aplicação já está aberta neste computador. Use a janela que já está aberta ou feche-a; esta continua sozinha.";
const unreadable =
  "A base de dados está danificada ou pertence a outra instalação. Nada foi apagado. Contacte o suporte e não apague a pasta de dados.";
const newer =
  "A base de dados foi usada por uma versão mais recente da aplicação. Instale essa versão para continuar.";
const storageUnavailable =
  "Não foi possível usar a base de dados. Confirme que o disco tem espaço e permite escrita, feche a aplicação e volte a abri-la.";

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
    "Não pode mudar o perfil nem desativar a sua própria conta. Peça a outro administrador.",
  ACCOUNT_CHANGED:
    "Esta conta está desativada ou mudou entretanto. Atualize a lista e tente de novo.",
  VERIFIED_ADMINISTRATOR:
    "Um administrador com a chave verificada não pode mudar de perfil. Se a pessoa precisar de outro, crie-lhe uma conta nova e desative esta.",
  VERIFIER_NOT_ALLOWED:
    "Esta pessoa não pode verificar a chave: é o próprio dono, participou na criação da conta, ou ainda não tem a própria chave verificada. Peça a uma pessoa com a chave verificada. Se ninguém nessas condições a puder verificar, como numa instalação nova, serve qualquer pessoa que não tenha participado na criação da conta.",
  KEY_ALREADY_VERIFIED: "Esta chave já está verificada.",
  KEY_NOT_VERIFIED: "Primeiro, outra pessoa tem de verificar a sua chave.",
  RECOVERY_KEY_CHANGED:
    "O estado da chave de recuperação mudou entretanto. Saia e volte a entrar para o ver.",
  RECOVERY_CODE_WRONG:
    "O código não é o da chave de recuperação. Confirme cada letra e cada algarismo com a cópia guardada.",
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

/** Texto da interface em português (pt-MZ), num só lugar. */
export const messages = {
  productName: "ForenSight",
  loading: "A carregar a versão…",
  version: (version: string) => `Versão ${version}`,
  broker: {
    starting: "Serviço de evidência: a arrancar…",
    active: "Serviço de evidência: ativo",
    unavailable:
      "Serviço de evidência: indisponível. A aplicação volta a tentar dentro de um minuto. Se continuar, feche-a e volte a abri-la.",
  },
  statusError:
    "Não foi possível obter a versão da aplicação. Feche a aplicação e volte a abri-la.",
  storageStarting: "A abrir a base de dados…",
  storage,
  error: (code: CommandErrorCode, retryAfterSeconds: number | null) =>
    code === "THROTTLED"
      ? `Demasiadas tentativas falhadas. ${retry(retryAfterSeconds)}`
      : errors[code],
  working: "Aguarde…",
  username: "Nome de utilizador",
  displayName: "Nome da pessoa",
  password: "Palavra-passe",
  newPassword: "Palavra-passe nova",
  confirmation: "Repita a palavra-passe",
  usernameHint:
    "3 a 32 caracteres: letras sem acentos, algarismos, ponto, hífen ou sublinhado.",
  passwordHint: "Pelo menos 12 caracteres. Uma frase é uma boa escolha.",
  mismatch: "As duas palavras-passe não são iguais. Escreva-as de novo.",
  bootstrap: {
    title: "Criar a conta de administrador",
    intro:
      "É a primeira conta deste computador. A palavra-passe não fica guardada: se a esquecer, ninguém a pode ler.",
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
    noPassword: "Sem palavra-passe válida: a temporária foi usada ou expirou",
    disabled: "Desativada",
    changeRole: "Mudar perfil",
    changeRoleHint:
      "Um administrador com a chave verificada não pode voltar a mudar de perfil.",
    disable: "Desativar",
    confirmDisable: "Confirmar desativação",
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
