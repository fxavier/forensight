import { useState } from "react";

import type { LicenceStatus } from "./generated";
import { messages } from "./messages";
import type { Run } from "./run";
import { Card } from "./ui";

const text = messages.licence;

/** Até quando se pode criar casos e importar e, a quem pode, como instalar uma licença. */
export function LicencePanel(props: {
  licence: LicenceStatus;
  canInstall: boolean;
  run: Run;
}) {
  const { licence } = props;
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const install = async () => {
    if (busy) return;
    setError(null);
    setBusy(true);
    const failure = await props.run("install_licence", undefined);
    setBusy(false);
    setError(failure);
  };
  return (
    <aside aria-label={text.heading}>
      <p role={licence.daysLeft === 0 ? "alert" : "status"}>{text.state(licence)}</p>
      {licence.clockBehindMs !== null && (
        <p role="alert">{text.clockBehind(licence.clockBehindMs)}</p>
      )}
      {props.canInstall && (
        <Card title={text.installTitle} icon="licence">
          <p>
            {text.installation} <output>{licence.installation}</output>
          </p>
          <p>{text.instructions}</p>
          {error !== null && <p role="alert">{error}</p>}
          <button
            type="button"
            aria-disabled={busy}
            onClick={() => {
              void install();
            }}
          >
            {text.install}
          </button>
        </Card>
      )}
    </aside>
  );
}
