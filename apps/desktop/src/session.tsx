import { invoke } from "@tauri-apps/api/core";
import {
  type ReactNode,
  type SubmitEvent,
  useId,
  useState,
} from "react";

import type {
  BootstrapInput,
  CommandError,
  LoginInput,
  ReauthenticateInput,
  SessionStatus,
} from "./generated";
import { messages } from "./messages";

/** Executa um comando. Devolve o texto do erro, ou `null` se correu bem. */
export type Run = (
  command: "bootstrap" | "login" | "logout" | "lock" | "reauthenticate",
  input?: BootstrapInput | LoginInput | ReauthenticateInput,
) => Promise<string | null>;

function isCommandError(error: unknown): error is CommandError {
  return typeof error === "object" && error !== null && "code" in error;
}

export function errorText(error: unknown): string {
  return isCommandError(error)
    ? messages.error(error.code, error.retryAfterSeconds)
    : messages.error("INTERNAL_ERROR", null);
}

export const run: Run = async (command, input) => {
  try {
    await invoke(command, input && { input });
    return null;
  } catch (error) {
    return errorText(error);
  }
};

type Field = Pick<HTMLInputElement, "name" | "type" | "value">;

/**
 * Lê os campos e apaga logo as palavras-passe do formulário: nunca chegam ao estado do React.
 */
export function takeValues(fields: Iterable<Field>): Map<string, string> {
  const values = new Map<string, string>();
  for (const field of fields) {
    values.set(field.name, field.value);
    if (field.type === "password") field.value = "";
  }
  return values;
}

function TextField(props: {
  name: string;
  label: string;
  hint?: string;
  password?: "current-password" | "new-password";
  autoFocus?: boolean;
}) {
  const id = useId();
  return (
    <div className="field">
      <label htmlFor={id}>{props.label}</label>
      <input
        id={id}
        name={props.name}
        type={props.password ? "password" : "text"}
        autoComplete={props.password ?? "off"}
        autoCapitalize="none"
        spellCheck={false}
        autoFocus={props.autoFocus}
        aria-describedby={props.hint && `${id}-hint`}
      />
      {props.hint && <small id={`${id}-hint`}>{props.hint}</small>}
    </div>
  );
}

function CredentialsForm(props: {
  title: string;
  submit: string;
  children: ReactNode;
  /** Devolve o texto do erro, ou `null` se correu bem. */
  onValues: (values: Map<string, string>) => Promise<string | null>;
}) {
  const titleId = useId();
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);

  const submit = async (form: HTMLFormElement) => {
    const inputs = [...form.querySelectorAll("input")];
    setError(null);
    setBusy(true);
    const failure = await props.onValues(takeValues(inputs));
    setBusy(false);
    setError(failure);
    if (failure !== null) {
      inputs.find((input) => input.type === "password")?.focus();
    }
  };

  return (
    <form
      aria-labelledby={titleId}
      noValidate
      onSubmit={(event: SubmitEvent<HTMLFormElement>) => {
        event.preventDefault();
        if (!busy) void submit(event.currentTarget);
      }}
    >
      <h2 id={titleId}>{props.title}</h2>
      {props.children}
      {error !== null && <p role="alert">{error}</p>}
      {/* `aria-disabled` e não `disabled`: o botão não perde o foco durante a espera. */}
      <button type="submit" aria-disabled={busy}>
        {busy ? messages.working : props.submit}
      </button>
    </form>
  );
}

export function bootstrapWith(run: Run, values: Map<string, string>) {
  const password = values.get("password") ?? "";
  if (password !== values.get("confirmation")) {
    return Promise.resolve(messages.bootstrap.mismatch);
  }
  return run("bootstrap", {
    username: values.get("username") ?? "",
    displayName: values.get("displayName") ?? "",
    password,
  });
}

export function BootstrapForm({ run }: { run: Run }) {
  return (
    <CredentialsForm
      title={messages.bootstrap.title}
      submit={messages.bootstrap.submit}
      onValues={(values) => bootstrapWith(run, values)}
    >
      <p>{messages.bootstrap.intro}</p>
      <TextField name="displayName" label={messages.displayName} autoFocus />
      <TextField
        name="username"
        label={messages.username}
        hint={messages.bootstrap.usernameHint}
      />
      <TextField
        name="password"
        label={messages.password}
        hint={messages.bootstrap.passwordHint}
        password="new-password"
      />
      <TextField
        name="confirmation"
        label={messages.confirmation}
        password="new-password"
      />
    </CredentialsForm>
  );
}

export function LoginForm({ run }: { run: Run }) {
  return (
    <CredentialsForm
      title={messages.login.title}
      submit={messages.login.submit}
      onValues={(values) =>
        run("login", {
          username: values.get("username") ?? "",
          password: values.get("password") ?? "",
        })
      }
    >
      <TextField name="username" label={messages.username} autoFocus />
      <TextField
        name="password"
        label={messages.password}
        password="current-password"
      />
    </CredentialsForm>
  );
}

/** Botões que não pedem dados. */
function Actions({ run, lock }: { run: Run; lock: boolean }) {
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const execute = async (command: "lock" | "logout") => {
    if (busy) return;
    setError(null);
    setBusy(true);
    const failure = await run(command);
    setBusy(false);
    setError(failure);
  };
  return (
    <>
      {error !== null && <p role="alert">{error}</p>}
      <div className="actions">
        {lock && (
          <button
            type="button"
            aria-disabled={busy}
            onClick={() => {
              void execute("lock");
            }}
          >
            {messages.session.lock}
          </button>
        )}
        <button
          type="button"
          aria-disabled={busy}
          onClick={() => {
            void execute("logout");
          }}
        >
          {messages.session.logout}
        </button>
      </div>
    </>
  );
}

export function SessionView({
  session,
  run,
}: {
  session: SessionStatus;
  run: Run;
}) {
  if (!session.locked) {
    return (
      <section>
        <h2>{messages.session.title(session.displayName)}</h2>
        {/* As `key` separam os dois ecrãs: o erro de um não passa para o outro. */}
        <Actions key="active" run={run} lock />
      </section>
    );
  }
  return (
    <section>
      <CredentialsForm
        title={messages.unlock.title}
        submit={messages.unlock.submit}
        onValues={(values) =>
          run("reauthenticate", { password: values.get("password") ?? "" })
        }
      >
        <p>{messages.unlock.intro(session.displayName)}</p>
        <TextField
          name="password"
          label={messages.password}
          password="current-password"
          autoFocus
        />
      </CredentialsForm>
      <Actions key="locked" run={run} lock={false} />
    </section>
  );
}
