import { type ReactNode, useEffect, useMemo, useRef, useState } from "react";

import { KeyPanel, UsersPanel } from "./accounts";
import { CasesPanel, type Opened } from "./cases";
import { CredentialsForm, TextField, withConfirmation } from "./form";
import type { Activity, SessionStatus } from "./generated";
import { home, isPart, Menu, Navigation, partsOf, type Place, Screen } from "./menu";
import { messages } from "./messages";
import { RecoveryPanel } from "./recovery";
import type { Run } from "./run";

export function bootstrapWith(run: Run, values: Map<string, string>) {
  return withConfirmation(values, (password) =>
    run("bootstrap", {
      username: values.get("username") ?? "",
      displayName: values.get("displayName") ?? "",
      password,
    }),
  );
}

/** A hora do computador, que se pode acertar com este ecrã aberto. */
function ClockNotice() {
  const [now, setNow] = useState(() => Date.now());
  useEffect(() => {
    const timer = setInterval(() => {
      setNow(Date.now());
    }, 1000);
    return () => {
      clearInterval(timer);
    };
  }, []);
  return <p>{messages.bootstrap.clock(now)}</p>;
}

export function BootstrapForm({ run }: { run: Run }) {
  return (
    <CredentialsForm
      title={messages.bootstrap.title}
      submit={messages.bootstrap.submit}
      onValues={(values) => bootstrapWith(run, values)}
    >
      <p>{messages.bootstrap.intro}</p>
      <ClockNotice />
      <TextField name="displayName" label={messages.displayName} autoFocus />
      <TextField
        name="username"
        label={messages.username}
        hint={messages.usernameHint}
      />
      <TextField
        name="password"
        label={messages.password}
        hint={messages.passwordHint}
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
        hint={messages.login.passwordHint}
        password="current-password"
      />
    </CredentialsForm>
  );
}

/** Quem entrou com uma palavra-passe temporária só pode definir a sua ou sair. */
function SetPasswordForm({ name, run }: { name: string; run: Run }) {
  return (
    <CredentialsForm
      title={messages.setPassword.title}
      submit={messages.setPassword.submit}
      onValues={(values) =>
        withConfirmation(values, (password) =>
          run("set_password", { password }),
        )
      }
    >
      <p>{messages.setPassword.intro(name)}</p>
      <TextField
        name="password"
        label={messages.newPassword}
        hint={messages.passwordHint}
        password="new-password"
        autoFocus
      />
      <TextField
        name="confirmation"
        label={messages.confirmation}
        password="new-password"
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
    const failure = await run(command, undefined);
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

/** A sessão de quem ainda não pode trabalhar: falta a palavra-passe. */
export function SessionView({ session, run }: { session: SessionStatus; run: Run }) {
  if (session.passwordRequired) {
    return (
      <section>
        <SetPasswordForm name={session.displayName} run={run} />
        <details>
          <summary>{messages.setPassword.leave}</summary>
          <p>{messages.setPassword.leaveWarning}</p>
          <Actions key="passwordRequired" run={run} lock={false} />
        </details>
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

/** O menu, e o ecrã escolhido nele. */
export function Workspace(props: {
  session: SessionStatus;
  activity: Activity | null;
  run: Run;
  brand: ReactNode;
  notice: ReactNode;
  /** O que fica por baixo do menu. */
  children: ReactNode;
}) {
  const { session, activity, run } = props;
  const keyVerified = session.key?.verified ?? false;
  const [chosen, go] = useState<Place>(() => home(session.role, keyVerified));
  const [opened, setOpened] = useState<Opened | null>(null);

  const parts = opened ? partsOf(session.role, opened.view.status) : [];
  // O caso pode ter-se fechado, ou deixado de aceitar evidência, com esse ecrã à vista.
  const fallback = opened ? "summary" : "cases";
  const place = isPart(chosen) && !parts.includes(chosen) ? fallback : chosen;
  const main = useRef<HTMLElement>(null);
  const navigation = useMemo(() => ({ place, go }), [place]);
  // Quem estava ao fundo de uma lista longa começa o ecrã seguinte pelo princípio.
  useEffect(() => {
    document.documentElement.scrollTop = 0;
    // O botão que trouxe até aqui pode ter ficado no ecrã que se escondeu.
    if (document.activeElement?.closest("[hidden]")) main.current?.focus();
  }, [place]);
  return (
    <Navigation value={navigation}>
      <div className="shell">
        <header className="side">
          {props.brand}
          <Menu parts={parts} number={opened?.view.number ?? null} activity={activity} />
          <h2>{messages.session.title(session.displayName)}</h2>
          <Actions run={run} lock />
          {props.children}
        </header>
        <main ref={main} tabIndex={-1}>
          {props.notice}
          <CasesPanel
            session={session}
            activity={activity}
            run={run}
            opened={opened}
            setOpened={setOpened}
          />
          <Screen place="keys">
            {session.key && <KeyPanel status={session.key} run={run} />}
            <RecoveryPanel
              isManager={session.role === "LAB_MANAGER"}
              keyVerified={keyVerified}
              run={run}
            />
          </Screen>
          <Screen place="accounts">
            <UsersPanel
              isAdmin={session.role === "ADMIN"}
              keyVerified={keyVerified}
              run={run}
            />
          </Screen>
        </main>
      </div>
    </Navigation>
  );
}
