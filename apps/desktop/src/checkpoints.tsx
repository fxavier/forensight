import { useState } from "react";

import { CredentialsForm, TextField } from "./form";
import type {
  AnchoringView,
  CheckpointView,
  CustodyComparison,
  SavedCheckpoint,
} from "./generated";
import { messages } from "./messages";
import type { Run } from "./run";

const text = messages.checkpoints;

/** Quantos se veem sem pedir. */
const SHOWN = 5;

/** O que está por ancorar, os pontos de controlo assinados e o que se pode fazer com eles. */
export function CheckpointPanel(props: {
  caseId: string;
  anchoring: AnchoringView;
  /** Eventos da custódia. */
  total: number;
  /** Se o perfil pode assinar, guardar e declarar. Comparar, podem todos. */
  canAnchor: boolean;
  run: Run;
  onChanged: () => Promise<void>;
}) {
  const { caseId, anchoring, run } = props;
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [saved, setSaved] = useState<SavedCheckpoint | null>(null);
  const [compared, setCompared] = useState<CustodyComparison | null>(null);

  /** Um botão de cada vez; o resultado de um não fica depois do seguinte. */
  const execute = async (work: () => Promise<string | null>) => {
    if (busy) return;
    setError(null);
    setSaved(null);
    setCompared(null);
    setBusy(true);
    const failure = await work();
    setBusy(false);
    setError(failure);
  };
  const button = (
    label: string,
    work: () => Promise<string | null>,
    name = label,
  ) => (
    <button
      type="button"
      aria-label={name}
      aria-disabled={busy}
      onClick={() => {
        void execute(work);
      }}
    >
      {label}
    </button>
  );

  const actions = (checkpoint: CheckpointView) => (
    <>
      {button(
        text.save,
        () =>
          run(
            "save_checkpoint",
            { caseId, checkpointId: checkpoint.id },
            setSaved,
          ),
        `${text.save} ${String(checkpoint.seq)}`,
      )}
      {checkpoint.anchor === null && (
        <details>
          <summary>{text.declare}</summary>
          <CredentialsForm
            title={text.declareTitle(checkpoint.seq)}
            submit={text.declareSubmit}
            onValues={async (values) => {
              const failure = await run("anchor_checkpoint", {
                caseId,
                checkpointId: checkpoint.id,
                location: values.get("location") ?? "",
              });
              if (failure === null) await props.onChanged();
              return failure;
            }}
          >
            <TextField
              name="location"
              label={text.location}
              hint={text.locationHint}
            />
          </CredentialsForm>
        </details>
      )}
    </>
  );

  const list = (checkpoints: CheckpointView[]) => (
    <ul className="free">
      {checkpoints.map((checkpoint) => (
        <li key={checkpoint.id}>
          {text.checkpoint(checkpoint)}
          {props.canAnchor && actions(checkpoint)}
        </li>
      ))}
    </ul>
  );
  const recent = anchoring.checkpoints.slice(0, SHOWN);
  const earlier = anchoring.checkpoints.slice(SHOWN);

  return (
    <>
      <h5>{text.heading}</h5>
      {anchoring.signed !== "CONSISTENT" && (
        <p role="alert">{text.standing[anchoring.signed]}</p>
      )}
      <p>{text.unanchored(anchoring.unanchored, anchoring.since)}</p>
      {recent.length > 0 && list(recent)}
      {earlier.length > 0 && (
        <details>
          <summary>{text.earlier}</summary>
          {list(earlier)}
        </details>
      )}
      {error !== null && <p role="alert">{error}</p>}
      {saved && <p role="status">{text.saved(saved.file)}</p>}
      {compared && (
        <p role={compared.result === "MATCHES" ? "status" : "alert"}>
          {text.compared[compared.result](compared.seq, compared.total)}
        </p>
      )}
      {compared && !compared.knownSigner && (
        <p role="alert">{text.unknownSigner}</p>
      )}
      {props.canAnchor &&
        anchoring.checkpoints[0]?.seq !== props.total &&
        button(text.sign, async () => {
          const failure = await run("create_checkpoint", { caseId });
          if (failure === null) await props.onChanged();
          return failure;
        })}
      {button(text.compare, () =>
        run("verify_custody", { caseId }, setCompared),
      )}
    </>
  );
}
