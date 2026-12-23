import type { CommandErrorCode, StorageState } from "./generated";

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
  INVALID_CREDENTIALS: "Utilizador ou palavra-passe errados.",
  ALREADY_INITIALISED: "A conta de administrador já existe. Entre com ela.",
  INVALID_USERNAME:
    "O nome de utilizador tem de ter 3 a 32 caracteres: letras sem acentos, algarismos, ponto, hífen ou sublinhado.",
  INVALID_DISPLAY_NAME: "Escreva o nome da pessoa, com 100 caracteres no máximo.",
  INVALID_PASSWORD:
    "A palavra-passe tem de ter pelo menos 12 caracteres e no máximo 256.",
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
  confirmation: "Repita a palavra-passe",
  bootstrap: {
    title: "Criar a conta de administrador",
    intro:
      "É a primeira conta deste computador. A palavra-passe não fica guardada: se a esquecer, ninguém a pode ler.",
    usernameHint:
      "3 a 32 caracteres: letras sem acentos, algarismos, ponto, hífen ou sublinhado.",
    passwordHint: "Pelo menos 12 caracteres. Uma frase é uma boa escolha.",
    mismatch: "As duas palavras-passe não são iguais. Escreva-as de novo.",
    submit: "Criar conta",
  },
  login: { title: "Entrar", submit: "Entrar" },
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
