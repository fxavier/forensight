import { useEffect, useRef, useState } from "react";

import { CredentialsForm, TextField, focus } from "./form";
import type { ImportPlanView, ImportSource, ImportView } from "./generated";
import { messages } from "./messages";
import type { Run } from "./run";

const text = messages.evidence;

function Facts({ facts }: { facts: [string, string][] }) {
  return (
    <dl>
      {facts.map(([name, value]) => (
        <div key={name}>
          <dt>{name}</dt>
          <dd>{value}</dd>
        </div>
      ))}
    </dl>
  );
}

/** Escolher um ficheiro, descrevê-lo, ver o plano e confirmá-lo. */
export function ImportFile(props: {
  caseId: string;
  importing: boolean;
  run: Run;
  /** A importação começou. */
  onStarted: () => Promise<void>;
}) {
  const { caseId, run } = props;
  const [source, setSource] = useState<ImportSource | null>(null);
  const [plan, setPlan] = useState<ImportPlanView | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);

  const cancel = (
    <button
      type="button"
      onClick={() => {
        setSource(null);
        setPlan(null);
      }}
    >
      {messages.users.cancel}
    </button>
  );

  // Só uma de cada vez, em qualquer caso. O aviso de que está a correr está na lista.
  if (props.importing) return <p role="status">{text.importing}</p>;

  if (plan) {
    return (
      <CredentialsForm
        title={text.plan}
        submit={text.confirm}
        onValues={async () => {
          const input = { caseId, planHash: plan.planHash };
          const failure = await run("start_import", input);
          if (failure === null) await props.onStarted();
          return failure;
        }}
      >
        <p tabIndex={-1} ref={focus}>
          {text.planHint}
        </p>
        <Facts
          facts={[
            [text.file, plan.path],
            [text.size, text.bytes(plan.sizeBytes)],
            [text.source, plan.sourceDescription],
            [text.purpose, plan.purpose ?? text.notGiven],
            [text.reference, plan.authorizationReference ?? text.notGiven],
            [text.planHash, plan.planHash],
          ]}
        />
        {cancel}
      </CredentialsForm>
    );
  }

  if (source) {
    return (
      <CredentialsForm
        title={text.describe}
        submit={text.review}
        onValues={(values) => {
          const value = (name: string) => values.get(name) ?? "";
          return run(
            "prepare_import",
            {
              caseId,
              selectionId: source.selectionId,
              sourceDescription: value("sourceDescription"),
              purpose: value("purpose"),
              authorizationReference: value("authorizationReference"),
            },
            setPlan,
          );
        }}
      >
        <p>{text.chosen(source.name, source.sizeBytes)}</p>
        <TextField
          name="sourceDescription"
          label={text.source}
          hint={text.sourceHint}
          autoFocus
        />
        <TextField name="purpose" label={text.purposeOptional} />
        <TextField
          name="authorizationReference"
          label={text.referenceOptional}
          hint={text.freeHint}
        />
        {cancel}
      </CredentialsForm>
    );
  }

  const choose = async () => {
    if (busy) return;
    setError(null);
    setBusy(true);
    const failure = await run("select_import_source", undefined, setSource);
    setBusy(false);
    setError(failure);
  };
  return (
    <>
      {error !== null && <p role="alert">{error}</p>}
      <button
        type="button"
        aria-disabled={busy}
        onClick={() => {
          void choose();
        }}
      >
        {text.choose}
      </button>
    </>
  );
}

/** As importações do caso, uma linha por ficheiro. */
export function EvidenceList(props: {
  imports: ImportView[];
  importing: boolean;
  /** Já não há nenhuma a correr. */
  onSettled: () => Promise<void>;
}) {
  const { imports, importing, onSettled } = props;
  const was = useRef(importing);
  useEffect(() => {
    if (was.current && !importing) void onSettled();
    was.current = importing;
  }, [importing, onSettled]);

  return (
    <>
      <h5>{text.heading}</h5>
      {imports.length === 0 ? (
        <p>{text.empty}</p>
      ) : (
        <table>
          <thead>
            <tr>
              <th scope="col">{text.file}</th>
              <th scope="col">{text.source}</th>
              <th scope="col">{text.who}</th>
              <th scope="col">{text.result}</th>
            </tr>
          </thead>
          <tbody>
            {imports.flatMap((item) =>
              item.items.map((file, index) => (
                <tr key={`${item.sessionId} ${String(index)}`}>
                  <th scope="row" className="free">
                    {file.path}
                    <br />
                    <small>{text.bytes(file.sizeBytes)}</small>
                  </th>
                  <td className="free">
                    {item.sourceDescription}
                    {item.purpose !== null && (
                      <p>{`${text.purpose}: ${item.purpose}`}</p>
                    )}
                    {item.authorizationReference !== null && (
                      <p>{`${text.reference}: ${item.authorizationReference}`}</p>
                    )}
                  </td>
                  <td>
                    {item.operator}
                    <br />
                    <small>{messages.dateTime(item.createdAt)}</small>
                  </td>
                  <td className="free">
                    {text.outcome(item.status, file)}
                    {file.evidence?.sha256 && (
                      <p>
                        {"SHA-256: "}
                        <code className="hash">{file.evidence.sha256}</code>
                      </p>
                    )}
                  </td>
                </tr>
              )),
            )}
          </tbody>
        </table>
      )}
    </>
  );
}
