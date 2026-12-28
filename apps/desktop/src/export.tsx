import { useEffect, useState } from "react";

import { Progress } from "./evidence";
import { Checkbox, CredentialsForm, TextField, focus } from "./form";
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
import { Card, Empty } from "./ui";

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

/** O código de um pacote, que só aparece uma vez, e o último evento que se tinha visto antes. */
export interface PackageCode {
  caseId: string;
  code: string;
  file: string;
  seq: number;
}

/** O que a custódia diz de um pacote que começou depois deste evento. */
export const packageResult = (events: CustodyEntry[], seq: number) =>
  events.find(
    (event) =>
      event.seq > seq &&
      (event.action === "PACKAGE_EXPORTED" || event.action === "PACKAGE_EXPORT_FAILED"),
  );

/**
 * Se é certo que este pacote falhou. Só o é com os eventos desde que começou, e sem outro começado pelo meio: na
 * dúvida o código fica, porque o de um pacote bom não volta a aparecer.
 */
export function surelyFailed(events: CustodyEntry[], seq: number): boolean {
  const result = packageResult(events, seq);
  if (result?.action !== "PACKAGE_EXPORT_FAILED") return false;
  const since = events.filter((event) => event.seq > seq && event.seq <= result.seq);
  const started = since.filter((event) => event.action === "PACKAGE_EXPORT_STARTED");
  return since.length === result.seq - seq && started.length <= 1;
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
  /** Quem mostra o código tem de durar mais do que este ecrã. */
  onCode: (code: PackageCode) => void;
  onChanged: () => Promise<void>;
}) {
  const { view, activity, run, onChanged } = props;
  const caseId = view.id;
  const [left, setLeft] = useState<string[]>([]);
  const [kind, setKind] = useState<ExportKind>("REPORT");
  const [clear, setClear] = useState(false);
  /** O que se viu, e para que escolha: outra escolha tem de se ver outra vez. */
  const [seen, setSeen] = useState<{ choice: string; view: ExportPreview } | null>(null);
  const [done, setDone] = useState<Done | null>(null);
  // Uma anulada nunca sai: não se oferece, e a pré-visualização declara-a.
  const offered = props.imports.filter((item) => item.voided === null);
  const sessionIds = offered
    .map((item) => item.sessionId)
    .filter((id) => !left.includes(id));

  const choice = [kind, ...sessionIds].join();
  const preview = seen?.choice === choice ? seen.view : null;
  const setPreview = (view: ExportPreview) => {
    setSeen({ choice, view });
  };
  /** Voltar atrás, ou mudar a escolha, esquece também que ia sair sem cifra. */
  const forget = () => {
    setSeen(null);
    setClear(false);
  };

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
  const result =
    done?.kind === "EVIDENCE_PACKAGE" ? packageResult(props.events, done.seq) : undefined;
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
        if (reply.code !== null) {
          props.onCode({ caseId, code: reply.code, file: reply.file, seq: chosen.custodySeq });
        }
        forget();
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
        <Card title={text.heading} icon="report">
          <CredentialsForm
            untitled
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
        </Card>
      ) : (
        <div className="columns halves">
          <Card title={text.choose} icon="report">
            <CredentialsForm
              untitled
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
                    forget();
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
                    forget();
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
          </Card>
          <Card
            title={text.previewTitle}
            icon="summary"
            actions={
              preview && (
                <button type="button" onClick={forget}>
                  {text.back}
                </button>
              )
            }
          >
            {preview === null ? (
              <Empty icon="report">{text.previewEmpty}</Empty>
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
              </>
            )}
          </Card>
        </div>
      )}
    </>
  );
}
