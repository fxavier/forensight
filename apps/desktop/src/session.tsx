import { useEffect, useState } from "react";

import { KeyPanel, UsersPanel } from "./accounts";
import { CasesPanel } from "./cases";
import { CredentialsForm, TextField, withConfirmation } from "./form";
import type { Activity, SessionStatus } from "./generated";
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

export function SessionView({
  session,
  activity,
  run,
}: {
  session: SessionStatus;
  activity: Activity | null;
  run: Run;
}) {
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
  if (!session.locked) {
    return (
      <section className="wide">
        <h2>{messages.session.title(session.displayName)}</h2>
        {/* As `key` separam os ecrãs: o erro de um não passa para o outro. */}
        <Actions key="active" run={run} lock />
        {session.key && <KeyPanel status={session.key} run={run} />}
        <CasesPanel session={session} activity={activity} run={run} />
        <RecoveryPanel
          isManager={session.role === "LAB_MANAGER"}
          keyVerified={session.key?.verified ?? false}
          run={run}
        />
        <UsersPanel
          isAdmin={session.role === "ADMIN"}
          keyVerified={session.key?.verified ?? false}
          run={run}
        />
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
