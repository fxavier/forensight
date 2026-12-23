import { invoke } from "@tauri-apps/api/core";
import { useEffect, useState } from "react";

import { messages } from "./messages";

// ponytail: tipo escrito à mão; a DF-002 passa a gerá-lo a partir de `app_services::AppStatus`.
interface AppStatus {
  version: string;
}

type StatusState =
  { kind: "loading" } | { kind: "loaded"; version: string } | { kind: "error" };

export function StatusView({ state }: { state: StatusState }) {
  return (
    <main>
      <h1>{messages.productName}</h1>
      {state.kind === "loading" && <p role="status">{messages.loading}</p>}
      {state.kind === "loaded" && <p>{messages.version(state.version)}</p>}
      {state.kind === "error" && <p role="alert">{messages.statusError}</p>}
    </main>
  );
}

export function App() {
  const [state, setState] = useState<StatusState>({ kind: "loading" });

  useEffect(() => {
    invoke<AppStatus>("get_app_status").then(
      ({ version }) => {
        setState({ kind: "loaded", version });
      },
      (error: unknown) => {
        console.error("get_app_status", error);
        setState({ kind: "error" });
      },
    );
  }, []);

  return <StatusView state={state} />;
}
