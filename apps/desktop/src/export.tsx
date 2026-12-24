import { useState } from "react";

import { CredentialsForm, TextField, focus } from "./form";
import type {
  ExportImport,
  ExportPreview,
  Exported,
  ImportView,
} from "./generated";
import { messages } from "./messages";
import type { Run } from "./run";

const text = messages.exports;

const names = (imports: ExportImport[]) => (
  <ul>
    {imports.map((item) => (
      <li key={item.sessionId}>{text.item(item)}</li>
    ))}
  </ul>
);

/** Escolher o que entra num relatório, ver o que fica de fora e escrevê-lo numa pasta. */
export function ExportPanel(props: {
  caseId: string;
  imports: ImportView[];
  run: Run;
  onChanged: () => Promise<void>;
}) {
  const { caseId, run } = props;
  const [left, setLeft] = useState<string[]>([]);
  const [preview, setPreview] = useState<ExportPreview | null>(null);
  const [done, setDone] = useState<Exported | null>(null);
  // Uma anulada nunca sai: não se oferece, e a pré-visualização declara-a.
  const offered = props.imports.filter((item) => item.voided === null);
  const sessionIds = offered
    .map((item) => item.sessionId)
    .filter((id) => !left.includes(id));

  return (
    <>
      <h5>{text.heading}</h5>
      {done && (
        <div role="status">
          <p>{text.done(done.file)}</p>
          <p>
            {text.hash} <code>{done.sha256}</code>
          </p>
        </div>
      )}
      {done && !done.signed && <p role="alert">{text.unsigned}</p>}
      {preview === null ? (
        <CredentialsForm
          title={text.choose}
          submit={text.preview}
          onValues={async () => {
            setDone(null);
            return run(
              "preview_export",
              { caseId, kind: "REPORT", sessionIds },
              setPreview,
            );
          }}
        >
          <p>{text.intro}</p>
          {offered.map((item) => (
            <label key={item.sessionId}>
              <input
                type="checkbox"
                checked={!left.includes(item.sessionId)}
                onChange={(event) => {
                  const { checked } = event.currentTarget;
                  setLeft((last) =>
                    checked
                      ? last.filter((id) => id !== item.sessionId)
                      : [...last, item.sessionId],
                  );
                }}
              />{" "}
              {messages.evidence.title(item.sourceDescription, item.createdAt)}
            </label>
          ))}
        </CredentialsForm>
      ) : (
        <>
          <h6 tabIndex={-1} ref={focus}>
            {text.included}
          </h6>
          {preview.included.length === 0 ? (
            <p>{text.nothing}</p>
          ) : (
            names(preview.included)
          )}
          <h6>{text.excluded}</h6>
          {preview.excluded.length === 0 ? (
            <p>{text.nothing}</p>
          ) : (
            names(preview.excluded)
          )}
          <p>{text.declares(preview.custodySeq, preview.unanchored)}</p>
          <CredentialsForm
            title={text.confirm}
            submit={text.submit}
            onValues={async (values) => {
              const password = values.get("password") ?? "";
              const failure =
                (await run("reauthenticate", { password })) ??
                (await run(
                  "export_package",
                  {
                    caseId,
                    kind: "REPORT",
                    // O que se viu, e não o que entretanto mudou.
                    sessionIds: preview.included.map((item) => item.sessionId),
                    custodySeq: preview.custodySeq,
                  },
                  (reply) => {
                    if (reply === null) return;
                    setDone(reply);
                    setPreview(null);
                  },
                ));
              if (failure === null) await props.onChanged();
              return failure;
            }}
          >
            <TextField
              name="password"
              label={messages.password}
              hint={text.passwordHint}
              password="current-password"
            />
          </CredentialsForm>
          <button
            type="button"
            onClick={() => {
              setPreview(null);
            }}
          >
            {text.back}
          </button>
        </>
      )}
    </>
  );
}
