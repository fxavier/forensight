import { type ReactNode, useEffect, useState } from "react";

import { Progress } from "./evidence";
import { CredentialsForm, OneTimeSecret, TextField, focus } from "./form";
import type {
  Activity,
  CaseView,
  CustodyEntry,
  ExportImport,
  ExportKind,
  ExportPreview,
  Exported,
  ImportView,
} from "./generated";
import { messages } from "./messages";
import type { Run } from "./run";

const text = messages.exports;

/** De quanto em quanto se volta a ler o caso, enquanto não se vê o trabalho a correr. */
const RETRY = 2000;

const names = (imports: ExportImport[]) => (
  <ul>
    {imports.map((item) => (
      <li key={item.sessionId}>{text.item(item)}</li>
    ))}
  </ul>
);

function Checkbox(props: {
  checked: boolean;
  onChange: (checked: boolean) => void;
  children: ReactNode;
}) {
  return (
    <label>
      <input
        type="checkbox"
        checked={props.checked}
        onChange={(event) => {
          props.onChange(event.currentTarget.checked);
        }}
      />{" "}
      {props.children}
    </label>
  );
}

/** O que se exportou, e o último evento que se tinha visto antes. */
type Done = Exported & { kind: ExportKind; seq: number };

/** Escolher o que sai, ver o que fica de fora e escrever um relatório ou um pacote numa pasta. */
export function ExportPanel(props: {
  view: CaseView;
  imports: ImportView[];
  events: CustodyEntry[];
  activity: Activity | null;
  /** Só um examinador ou um responsável exportam os ficheiros. */
  packages: boolean;
  run: Run;
  onChanged: () => Promise<void>;
}) {
  const { view, activity, run, onChanged } = props;
  const caseId = view.id;
  const [left, setLeft] = useState<string[]>([]);
  const [kind, setKind] = useState<ExportKind>("REPORT");
  const [clear, setClear] = useState(false);
  const [preview, setPreview] = useState<ExportPreview | null>(null);
  const [done, setDone] = useState<Done | null>(null);
  const [code, setCode] = useState<string | null>(null);
  // Uma anulada nunca sai: não se oferece, e a pré-visualização declara-a.
  const offered = props.imports.filter((item) => item.voided === null);
  const sessionIds = offered
    .map((item) => item.sessionId)
    .filter((id) => !left.includes(id));

  // Um pacote pequeno pode começar e acabar entre duas consultas do estado.
  const unseen = view.exporting && activity === null;
  useEffect(() => {
    if (!unseen) return;
    const timer = setInterval(() => void onChanged(), RETRY);
    return () => {
      clearInterval(timer);
    };
  }, [unseen, onChanged]);

  // O resultado de um pacote é o que a custódia disser.
  const result = props.events.find(
    (event) =>
      done?.kind === "EVIDENCE_PACKAGE" &&
      event.seq > done.seq &&
      (event.action === "PACKAGE_EXPORTED" ||
        event.action === "PACKAGE_EXPORT_FAILED"),
  );
  const failed = result?.action === "PACKAGE_EXPORT_FAILED";
  // O começo já se vê, o trabalho acabou, e não consta como.
  const unrecorded =
    done?.kind === "EVIDENCE_PACKAGE" &&
    result === undefined &&
    !view.exporting &&
    props.events.some((event) => event.seq > done.seq);
  const ready = done?.kind === "REPORT" || (result !== undefined && !failed);

  const send = async (
    chosen: ExportPreview,
    password: string,
  ): Promise<string | null> => {
    const refused = await run("reauthenticate", { password });
    if (refused !== null) return refused;
    const sessionIds = chosen.included.map((item) => item.sessionId);
    const failure = await run(
      "export_package",
      // O que se viu, e não o que entretanto mudou.
      {
        caseId,
        kind,
        sessionIds,
        custodySeq: chosen.custodySeq,
        marks: chosen.marks,
        clear: kind === "EVIDENCE_PACKAGE" && clear,
      },
      (reply) => {
        if (reply === null) return;
        setDone({ ...reply, kind, seq: chosen.custodySeq });
        setCode(reply.code);
        setPreview(null);
        setClear(false);
      },
    );
    if (failure === null) {
      await onChanged();
    } else if (kind === "EVIDENCE_PACKAGE") {
      // O que falhou pode já constar da custódia: o que se viu deixou de servir.
      await run("preview_export", { caseId, kind, sessionIds }, setPreview);
    }
    return failure;
  };

  return (
    <>
      <h5>{text.heading}</h5>
      {code !== null && !failed && (
        <OneTimeSecret
          title={text.code}
          secret={code}
          instructions={text.codeInstructions}
          done={text.codeDone}
          onDone={() => {
            setCode(null);
          }}
        />
      )}
      {activity?.kind === "EXPORT" && <Progress activity={activity} />}
      {done && ready && (
        <div role="status">
          <p>{text.done[done.kind](done.file)}</p>
          <p>
            {text.hash[done.kind]} <code className="hash">{done.sha256}</code>
          </p>
          {done.pdf !== null && (
            <p>
              {text.pdf(done.pdf.file)} <code className="hash">{done.pdf.sha256}</code>
            </p>
          )}
        </div>
      )}
      {done && failed && <p role="alert">{text.failed(done.file, result)}</p>}
      {done && unrecorded && <p role="alert">{text.unrecorded(done.file)}</p>}
      {done && !done.signed && <p role="alert">{text.unsigned}</p>}
      {view.exporting && props.packages ? (
        <CredentialsForm
          title={text.cancel}
          submit={text.cancel}
          onValues={async () => {
            const failure = await run("cancel_export", { caseId });
            if (failure === null) await onChanged();
            return failure;
          }}
        >
          <p>{text.cancelHint}</p>
        </CredentialsForm>
      ) : preview === null ? (
        <CredentialsForm
          title={text.choose}
          submit={text.preview}
          onValues={async () => {
            setDone(null);
            return run("preview_export", { caseId, kind, sessionIds }, setPreview);
          }}
        >
          {props.packages && (
            <Checkbox
              checked={kind === "EVIDENCE_PACKAGE"}
              onChange={(checked) => {
                setKind(checked ? "EVIDENCE_PACKAGE" : "REPORT");
              }}
            >
              {text.withFiles}
            </Checkbox>
          )}
          <p>{text.intro[kind]}</p>
          {offered.map((item) => (
            <Checkbox
              key={item.sessionId}
              checked={!left.includes(item.sessionId)}
              onChange={(checked) => {
                setLeft((last) =>
                  checked
                    ? last.filter((id) => id !== item.sessionId)
                    : [...last, item.sessionId],
                );
              }}
            >
              {messages.evidence.title(item.sourceDescription, item.createdAt)}
            </Checkbox>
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
            onValues={(values) => send(preview, values.get("password") ?? "")}
          >
            {kind === "EVIDENCE_PACKAGE" && (
              <>
                <Checkbox checked={clear} onChange={setClear}>
                  {text.clear}
                </Checkbox>
                <p role={clear ? "alert" : undefined}>
                  {clear ? text.clearWarning : text.sealed}
                </p>
              </>
            )}
            <TextField
              name="password"
              label={messages.password}
              hint={text.passwordHint[kind]}
              password="current-password"
            />
          </CredentialsForm>
          <button
            type="button"
            onClick={() => {
              setPreview(null);
              setClear(false);
            }}
          >
            {text.back}
          </button>
        </>
      )}
    </>
  );
}
