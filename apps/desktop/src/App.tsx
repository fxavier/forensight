import { invoke } from "@tauri-apps/api/core";
import { useEffect, useState } from "react";

import type { AppStatus } from "./generated";
import { messages } from "./messages";

const POLL_INTERVAL_MS = 2000;

type StatusState =
  | { kind: "loading" }
  | { kind: "loaded"; status: AppStatus }
  | { kind: "error" };

export function StatusView({ state }: { state: StatusState }) {
  return (
    <main>
      <h1>{messages.productName}</h1>
      {state.kind === "loading" && <p role="status">{messages.loading}</p>}
      {state.kind === "loaded" && (
        <>
          <p>{messages.version(state.status.version)}</p>
          <p role="status">{messages.broker[state.status.broker]}</p>
        </>
      )}
      {state.kind === "error" && <p role="alert">{messages.statusError}</p>}
    </main>
  );
}

export function App() {
  const [state, setState] = useState<StatusState>({ kind: "loading" });

  // Consulta em vez de eventos: a janela mantém a permissão para um só comando.
  useEffect(() => {
    const refresh = () => {
      invoke<AppStatus>("get_app_status").then(
        (status) => {
          setState({ kind: "loaded", status });
        },
        (error: unknown) => {
          console.error("get_app_status", error);
          setState({ kind: "error" });
        },
      );
    };
    refresh();
    const timer = setInterval(refresh, POLL_INTERVAL_MS);
    return () => {
      clearInterval(timer);
    };
  }, []);

  return <StatusView state={state} />;
}
