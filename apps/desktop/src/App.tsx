import { invoke } from "@tauri-apps/api/core";
import { useCallback, useEffect, useState } from "react";

import type { AppStatus } from "./generated";
import { LicencePanel } from "./licence";
// `?inline`: a CSP só deixa carregar imagens em `data:`.
import logoDark from "./logo-dark.png?inline";
import logo from "./logo.png?inline";
import { messages } from "./messages";
import { type Run, run as runCommand } from "./run";
import { BootstrapForm, LoginForm, SessionView, Workspace } from "./session";

const POLL_INTERVAL_MS = 2000;

type StatusState =
  | { kind: "loading" }
  /** `stale` se a última consulta falhou e isto é o que se sabia antes. */
  | { kind: "loaded"; status: AppStatus; stale: boolean }
  | { kind: "error" };

function Screen({ status, run }: { status: AppStatus; run: Run }) {
  if (status.session) {
    return (
      <SessionView session={status.session} run={run} />
    );
  }
  switch (status.storage) {
    case "starting":
      return <p role="status">{messages.storageStarting}</p>;
    case "setupRequired":
      return <BootstrapForm run={run} />;
    case "ready":
      return <LoginForm run={run} />;
    default:
      return <p role="alert">{messages.storage[status.storage]}</p>;
  }
}

/** Quem pode instalar uma licença, com a sessão aberta. */
const canInstall = ({ session }: AppStatus) =>
  session !== null &&
  !session.locked &&
  !session.passwordRequired &&
  (session.role === "ADMIN" || session.role === "LAB_MANAGER");

export function StatusView({ state, run }: { state: StatusState; run: Run }) {
  const brand = (
    <h1>
      <picture>
        <source media="(prefers-color-scheme: dark)" srcSet={logoDark} />
        <img src={logo} alt={messages.productName} width={260} height={80} />
      </picture>
    </h1>
  );
  const licence = state.kind === "loaded" && state.status.licence && (
    <LicencePanel
      licence={state.status.licence}
      canInstall={canInstall(state.status)}
      run={run}
    />
  );
  const footer = state.kind === "loaded" && (
    <footer>
      <p>{messages.version(state.status.version)}</p>
      <p role="status">{messages.broker[state.status.broker]}</p>
    </footer>
  );
  const session = state.kind === "loaded" ? state.status.session : null;
  if (state.kind === "loaded" && session && !session.locked && !session.passwordRequired) {
    return (
      <Workspace
        session={session}
        activity={state.status.activity}
        run={run}
        brand={brand}
        notice={state.stale && <p role="alert">{messages.statusError}</p>}
      >
        {licence}
        {footer}
      </Workspace>
    );
  }
  return (
    <main className="gate">
      {brand}
      {state.kind === "loading" && <p role="status">{messages.loading}</p>}
      {state.kind === "loaded" && (
        <>
          {state.stale && <p role="alert">{messages.statusError}</p>}
          <Screen status={state.status} run={run} />
          {licence}
          {footer}
        </>
      )}
      {state.kind === "error" && <p role="alert">{messages.statusError}</p>}
    </main>
  );
}

export function App() {
  const [state, setState] = useState<StatusState>({ kind: "loading" });

  const refresh = useCallback(
    (keep = true) =>
      invoke<AppStatus>("get_app_status").then(
        (status) => {
          setState({ kind: "loaded", status, stale: false });
        },
        (error: unknown) => {
          console.error("get_app_status", error);
          // O ecrã fica: pode ter o que não volta a aparecer, como uma palavra-passe temporária.
          setState((last) =>
            keep && last.kind === "loaded" ? { ...last, stale: true } : { kind: "error" },
          );
        },
      ),
    [],
  );

  // Consulta em vez de eventos: a janela só tem permissão para os comandos.
  useEffect(() => {
    void refresh();
    const timer = setInterval(() => {
      void refresh();
    }, POLL_INTERVAL_MS);
    return () => {
      clearInterval(timer);
    };
  }, [refresh]);

  const run: Run = useCallback(
    async (command, input, onReply) => {
      const failure = await runCommand(command, input, onReply);
      // O ecrã muda já, sem esperar pela próxima consulta. Depois de sair, o anterior não fica.
      const left = !failure && (command === "logout" || command === "lock");
      await refresh(!left);
      return failure;
    },
    [refresh],
  );

  return <StatusView state={state} run={run} />;
}
