import { Fragment, useEffect, useRef, useState } from "react";

import { Checkbox, ChoiceField, CredentialsForm, TextField, focus } from "./form";
import type {
  Activity,
  BackupSource,
  CaseView,
  DeviceArea,
  DeviceView,
  IphoneView,
  ImportPlanView,
  ImportSource,
  ImportView,
} from "./generated";
import { messages } from "./messages";
import type { Run } from "./run";

const text = messages.evidence;
/** Com cerca de 200 000 ficheiros, um relatório passa os 256 MiB que o verificador aceita. */
const LARGE = 150_000;
/** Uma lista destas vê-se toda de uma vez. */
const SHORT = 20;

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

export function Progress({ activity }: { activity: Activity }) {
  const { name, running } = text.activities[activity.kind];
  return (
    <p>
      <progress max={100} value={activity.percent} aria-label={name} />{" "}
      {running(activity.percent)} {text.keepOpen}
    </p>
  );
}

/** O que não se pode deixar de ver, seja qual for o ecrã do caso. */
export function EvidenceAlerts(props: {
  view: CaseView;
  imports: ImportView[];
  activity: Activity | null;
}) {
  const { unrecorded, incidents, unresolved } = props.view;
  return (
    <>
      {unrecorded !== null && <p role="alert">{text.unrecorded(unrecorded)}</p>}
      {incidents > 0 && <p role="alert">{text.incidents(incidents)}</p>}
      {/* Com outro trabalho a correr não se vê; quando acaba, volta-se a ler. */}
      {unresolved !== 0 && (unresolved !== null || props.activity === null) && (
        <p role="alert">{text.unresolved(unresolved)}</p>
      )}
      {props.imports
        .filter((item) => item.backupPassword?.state === "MAYBE_ON")
        .map((item) => (
          <p key={item.sessionId} role="alert" className="free">
            {text.temporaryWhere(text.title(item.sourceDescription, item.createdAt))}
          </p>
        ))}
    </>
  );
}

/** Verificar a evidência do caso, e o que as verificações encontraram. */
export function VerificationPanel(props: {
  view: CaseView;
  /** Há evidência selada para verificar. */
  sealed: boolean;
  activity: Activity | null;
  run: Run;
  onStarted: () => Promise<void>;
  onCancelled: () => Promise<void>;
}) {
  const { view, activity, run } = props;
  const [last, ...earlier] = view.verifications;
  return (
    <>
      <h5>{text.verification}</h5>
      <p role="status" className="free">
        {last ? text.verified(last) : text.neverVerified}
      </p>
      {earlier.length > 0 && (
        <details>
          <summary>{text.earlierVerifications}</summary>
          <ul className="free">
            {earlier.map((item) => (
              <li key={item.startedAt}>{text.verified(item)}</li>
            ))}
          </ul>
        </details>
      )}
      {activity?.kind === "VERIFICATION" && <Progress activity={activity} />}
      {activity !== null && view.verifying && (
        <CredentialsForm
          title={text.cancelVerification}
          submit={text.cancelVerification}
          onValues={async () => {
            const failure = await run("cancel_verification", {
              caseId: view.id,
            });
            if (failure === null) await props.onCancelled();
            return failure;
          }}
        >
          <p>{text.cancelVerificationHint}</p>
        </CredentialsForm>
      )}
      {activity === null && props.sealed && (
        <CredentialsForm
          title={text.verifyCase}
          submit={text.verifyCase}
          onValues={async () => {
            const input = { caseId: view.id, objectId: null };
            const failure = await run("verify_evidence", input);
            if (failure === null) await props.onStarted();
            return failure;
          }}
        >
          <p>{text.verifyHint}</p>
        </CredentialsForm>
      )}
    </>
  );
}

/** O que o telefone diz de si, com os dois relógios. */
const deviceFacts = (device: DeviceView): [string, string][] => [
  [text.device, `${device.manufacturer} ${device.model}`.trim() || text.notGiven],
  [text.system, text.systemOf(device)],
  [text.serial, device.serial || text.notGiven],
  [text.clock, text.clockOf(device)],
];

/** Um Android pode ter mais do que o utilizador principal, e o resto não sai. */
function OtherUsers({ device: { iphone, otherUsers } }: { device: DeviceView }) {
  return iphone || otherUsers === 0 ? null : <p role="alert">{text.otherUsers(otherUsers)}</p>;
}

/** O que é preciso saber antes de pedir um backup a um iPhone. */
function IphoneNotes({ iphone, password }: { iphone: IphoneView; password: boolean }) {
  return (
    <>
      <p role={iphone.encryptsBackup === false ? undefined : "alert"}>
        {password ? text.temporaryAccepted : text.iphonePassword(iphone)}
      </p>
      <p>{text.iphoneSize(iphone)}</p>
      <p>{text.iphoneCode}</p>
    </>
  );
}

/** Escolher um ficheiro, uma pasta ou um telefone, descrevê-los, ver o plano e confirmá-lo. */
export function ImportSourceForm(props: {
  caseId: string;
  /** O que está a correr, em qualquer caso. */
  activity: Activity | null;
  /** A que está a correr neste caso. */
  current: ImportView | undefined;
  /** Esta pessoa pode analisar: o que o telefone responder analisa-se logo a seguir. */
  analyses: boolean;
  run: Run;
  /** A importação começou. */
  onStarted: () => Promise<void>;
  /** Pediu-se para a parar. */
  onCancelled: () => Promise<void>;
}) {
  const { caseId, run } = props;
  const [source, setSource] = useState<ImportSource | null>(null);
  const [plan, setPlan] = useState<ImportPlanView | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState<"FILES" | "DEVICE" | null>(null);
  /** As partes do telefone que ficam nele. */
  const [left, setLeft] = useState<DeviceArea[]>([]);
  /** Aceitou-se pôr no iPhone uma palavra-passe temporária. Nunca por omissão. */
  const [password, setPassword] = useState(false);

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

  // Só uma de cada vez, em qualquer caso. Só se cancela no caso a que pertence.
  if (props.activity !== null) {
    return (
      <>
        <Progress activity={props.activity} />
        {props.current?.backupPassword?.state === "ON" && (
          <p role="status">{text.temporaryOn}</p>
        )}
        {props.current?.status === "CANCELLING" && (
          <p role="status">{text.cancelling}</p>
        )}
        {props.current?.status === "RUNNING" && (
          <CredentialsForm
            title={text.cancel}
            submit={text.cancel}
            onValues={async () => {
              const failure = await run("cancel_import", { caseId });
              if (failure === null) await props.onCancelled();
              return failure;
            }}
          >
            <p>{text.cancelHint}</p>
          </CredentialsForm>
        )}
      </>
    );
  }

  if (plan) {
    return (
      <CredentialsForm
        title={text.plan}
        submit={text.confirm}
        cancel={cancel}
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
            ...(plan.device ? deviceFacts(plan.device) : ([[text.path, plan.path]] as [string, string][])),
            [
              text.content,
              plan.device?.iphone
                ? text.wholeBackup
                : `${text.files(plan.files)}, ${text.bytes(plan.sizeBytes)}`,
            ],
            [text.source, plan.sourceDescription],
            [text.purpose, plan.purpose ?? text.notGiven],
            [text.reference, plan.authorizationReference ?? text.notGiven],
            [text.planHash, plan.planHash],
          ]}
        />
        {plan.device && (
          <>
            {plan.device.iphone ? (
              <IphoneNotes iphone={plan.device.iphone} password={plan.temporaryPassword} />
            ) : (
              <p>{text.sizeLater}</p>
            )}
            <OtherUsers device={plan.device} />
            <p>{text.keepConnected}</p>
            {props.analyses &&
              plan.device.areas.some(
                ({ area, chosen, files }) => area === "RECORDS" && chosen && files > 0,
              ) && <p>{text.analysedAfter}</p>}
            {plan.device.areas.some(({ chosen, files, rejected }) => !chosen && files + rejected > 0) && (
              <div role="alert">
                <p>{text.leftBehind}</p>
                <ul className="free">
                  {plan.device.areas
                    .filter(({ chosen, files, rejected }) => !chosen && files + rejected > 0)
                    .map((item) => (
                      <li key={item.area}>{text.areaOf(item)}</li>
                    ))}
                </ul>
              </div>
            )}
          </>
        )}
        {plan.files > LARGE && <p role="alert">{text.planLarge}</p>}
        {plan.groups > 0 && <p>{text.groups(plan.groups)}</p>}
        {plan.rejected > 0 && (
          <div role="alert">
            <p>{text.rejected(plan.rejected)}</p>
            <ul className="free">
              {plan.rejectedItems.map((item, index) => (
                <li key={index}>
                  {`${item.path}: ${text.reason(item.reasonCode)}`}
                </li>
              ))}
            </ul>
            {plan.rejected > plan.rejectedItems.length && (
              <p>
                {text.rejectedMore(plan.rejected - plan.rejectedItems.length)}
              </p>
            )}
          </div>
        )}
      </CredentialsForm>
    );
  }

  if (source) {
    const found = source.device?.areas.filter(({ files, rejected }) => files + rejected > 0) ?? [];
    const areas = found.map(({ area }) => area).filter((area) => !left.includes(area));
    return (
      <CredentialsForm
        title={text.describe}
        submit={text.review}
        cancel={cancel}
        onValues={(values) => {
          const value = (name: string) => values.get(name) ?? "";
          if (source.device && !source.device.iphone && areas.length === 0) return Promise.resolve(text.noArea);
          return run(
            "prepare_import",
            {
              caseId,
              selectionId: source.selectionId,
              sourceDescription: value("sourceDescription"),
              purpose: value("purpose"),
              authorizationReference: value("authorizationReference"),
              areas,
              temporaryPassword: password && source.device?.iphone?.encryptsBackup === false,
            },
            setPlan,
          );
        }}
      >
        {source.device ? (
          <>
            <Facts facts={deviceFacts(source.device)} />
            <OtherUsers device={source.device} />
            {source.device.iphone ? (
              <>
                <IphoneNotes iphone={source.device.iphone} password={false} />
                {source.device.iphone.encryptsBackup === false && (
                  <>
                    <Checkbox checked={password} onChange={setPassword}>
                      {text.temporaryPassword}
                    </Checkbox>
                    <p>{text.temporaryHint}</p>
                  </>
                )}
                <p>{text.iphoneLimits}</p>
              </>
            ) : (
              <>
                <fieldset>
                  <legend>{text.areas}</legend>
                  {found.map((item) => (
                    <Checkbox
                      key={item.area}
                      checked={!left.includes(item.area)}
                      onChange={(checked) => {
                        setLeft((before) =>
                          checked
                            ? before.filter((area) => area !== item.area)
                            : [...before, item.area],
                        );
                      }}
                    >
                      {text.areaOf(item)}
                    </Checkbox>
                  ))}
                </fieldset>
                <p>{text.deviceLimits}</p>
              </>
            )}
          </>
        ) : (
          <p>{text.chosen(source.name, source.files, source.sizeBytes)}</p>
        )}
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
      </CredentialsForm>
    );
  }

  const choose = async (what: "FILES" | "DEVICE", select: () => Promise<string | null>) => {
    if (busy) return;
    setError(null);
    setLeft([]);
    setPassword(false);
    setBusy(what);
    const failure = await select();
    setBusy(null);
    setError(failure);
  };
  return (
    <>
      {error !== null && <p role="alert">{error}</p>}
      {busy && (
        <p role="status">{busy === "DEVICE" ? text.connecting : text.choosing}</p>
      )}
      {[false, true].map((folder) => (
        <button
          key={String(folder)}
          type="button"
          aria-disabled={busy !== null}
          onClick={() => {
            void choose("FILES", () => run("select_import_source", { folder }, setSource));
          }}
        >
          {folder ? text.chooseFolder : text.choose}
        </button>
      ))}
      <button
        type="button"
        aria-disabled={busy !== null}
        onClick={() => {
          void choose("DEVICE", () => run("select_device", undefined, setSource));
        }}
      >
        {text.chooseDevice}
      </button>
      <details>
        <summary>{text.deviceHelp}</summary>
        {(
          [
            [text.androidHelp, text.deviceSteps],
            [text.iphoneHelp, text.iphoneSteps],
          ] as const
        ).map(([title, steps]) => (
          <Fragment key={title}>
            <p>{title}</p>
            <ol>
              {steps.map((step) => (
                <li key={step}>{step}</li>
              ))}
            </ol>
          </Fragment>
        ))}
      </details>
    </>
  );
}

/** São partes de uma base, e não se analisam sozinhos. O `-wal` vai com ela. */
export const COMPANION = /-(wal|shm|journal)$/i;
/** O que o telefone diz de si e das suas aplicações: é texto, sem mensagens nem chamadas. */
const DESCRIPTION = /^shell:\/\//;

const isRunning = ({ status }: ImportView) =>
  status === "RUNNING" || status === "CANCELLING";

/** Anular uma importação feita por engano, ou desfazer a anulação. */
function VoidForm(props: {
  caseId: string;
  item: ImportView;
  run: Run;
  onChanged: () => Promise<void>;
}) {
  const { caseId, item, run } = props;
  const { sessionId } = item;
  const [title, hint] = item.voided
    ? [text.restoreImport, text.restoreImportHint]
    : [text.voidImport, text.voidImportHint];
  return (
    <details>
      <summary>{title}</summary>
      <CredentialsForm
        title={`${title}: ${item.sourceDescription}`}
        submit={title}
        onValues={async (values) => {
          const failure = await (item.voided
            ? run("restore_voided_import", { caseId, sessionId })
            : run("void_import", {
                caseId,
                sessionId,
                reason: values.get("reason") ?? "",
              }));
          if (failure === null) await props.onChanged();
          return failure;
        }}
      >
        <p>{hint}</p>
        {!item.voided && (
          <TextField
            name="reason"
            label={messages.cases.reason}
            hint={messages.cases.reasonHint}
          />
        )}
      </CredentialsForm>
    </details>
  );
}

/** Porque falharam os que falharam, juntos por razão: num telefone são centenas. */
const problems = (item: ImportView): [string, string][] =>
  item.problems.length === 0
    ? []
    : [[text.problems, item.problems.map(text.problem).join("; ")]];

/** Como ficou a última importação, no ecrã onde se começou. */
export function LastImport({ imports, onSee }: { imports: ImportView[]; onSee: () => void }) {
  // A lista vem da mais recente para a mais antiga.
  const [last] = imports;
  if (!last || isRunning(last)) return null;
  return (
    <section>
      <h5>{text.last}</h5>
      <p className="free">{text.title(last.sourceDescription, last.createdAt)}</p>
      <Facts
        facts={[
          [text.status, text.statusOf(last)],
          [text.content, text.counts(last)],
          ...problems(last),
        ]}
      />
      <button type="button" onClick={onSee}>
        {text.seeLast}
      </button>
    </section>
  );
}

/** As importações do caso, com o resultado de cada ficheiro. */
export function EvidenceList(props: {
  imports: ImportView[];
  /** Objetos do cofre que não se conseguiram apurar. `null` se não se sabe. */
  unresolved: number | null;
  activity: Activity | null;
  /** Este caso estava a ser verificado quando se abriu. */
  verifying: boolean;
  /** Já não há nada a correr. */
  onSettled: () => Promise<void>;
  /** Mostrar mais ficheiros desta. */
  onMore: (item: ImportView) => void;
  /** Verificar só este objeto. */
  onVerify: (objectId: string) => void;
  /** Analisar este objeto. `null` se esta pessoa não o pode fazer neste caso. */
  onAnalyse: ((objectId: string) => void) | null;
  /** Abrir um backup de iPhone, ou uma cópia do WhatsApp. Devolve o erro, ou `null`. Só com `onAnalyse`. */
  onOpenBackup: (
    objectId: string,
    password: string | null,
    keyObjectId: string | null,
  ) => Promise<string | null>;
  /** Ler o EXIF das imagens de uma importação. Só com `onAnalyse`. */
  onReadImages: (sessionId: string) => void;
  /** Tirar a palavra-passe que ficou no iPhone. Devolve o erro, ou `null`. `null` se esta pessoa não extrai. */
  onRemovePassword: ((sessionId: string) => Promise<string | null>) | null;
  /** Só para o responsável, que é quem pode anular. */
  voiding: { caseId: string; run: Run; onChanged: () => Promise<void> } | null;
}) {
  const { imports, onSettled } = props;
  const kind = props.activity?.kind ?? null;
  const active = kind !== null;
  const moving = (item: ImportView) =>
    isRunning(item) || (active && props.verifying);
  // Pode ter acabado enquanto se abria o caso: a lista ainda diz que corre.
  const was = useRef<Activity["kind"] | "BEFORE" | null>(
    kind ??
      (props.verifying || imports.some((item) => isRunning(item) || item.status === "INTERRUPTED")
        ? "BEFORE"
        : null),
  );
  // Uma análise pode começar sozinha, logo a seguir a outra coisa ou depois de nada: sem a ver na lista,
  // não se podia cancelar.
  useEffect(() => {
    if (was.current !== kind) void onSettled();
    was.current = kind;
  }, [kind, onSettled]);

  const options = (files: BackupSource[]) =>
    files.map(({ objectId, path }) => ({ id: objectId, label: path }));

  return (
    <>
      <h5>{text.heading}</h5>
      {imports.length === 0 && <p>{text.empty}</p>}
      {imports.map((item) => (
        <section key={item.sessionId}>
          <h6>{text.title(item.sourceDescription, item.createdAt)}</h6>
          {item.voided && <p className="free">{text.voided(item.voided)}</p>}
          <Facts
            facts={[
              [text.status, text.statusOf(item)],
              [text.content, text.counts(item)],
              ...problems(item),
              [text.operator, item.operator],
              [text.purpose, item.purpose ?? text.notGiven],
              [text.reference, item.authorizationReference ?? text.notGiven],
              ...(item.backupPassword
                ? ([[text.temporaryShown, item.backupPassword.password]] as [string, string][])
                : []),
            ]}
          />
          {item.backupPassword?.state === "MAYBE_ON" && (
            <p role="alert">{text.temporaryLeft}</p>
          )}
          {!active && props.onRemovePassword && item.backupPassword?.state === "MAYBE_ON" && (
            <CredentialsForm
              title={text.removePassword}
              submit={text.removePassword}
              onValues={() => props.onRemovePassword?.(item.sessionId) ?? Promise.resolve(null)}
            >
              <p>{text.removePasswordHint}</p>
            </CredentialsForm>
          )}
          {/* Na lista ficam depois de todos os que falharam, que podem ser milhares. */}
          {!active && props.onAnalyse && item.answers.length > 0 && (
            <>
              <h6>{text.answers}</h6>
              <p>{text.answersHint}</p>
              <div className="actions">
                {item.answers.map(({ objectId, path }) => (
                  <button
                    key={objectId}
                    type="button"
                    onClick={() => {
                      props.onAnalyse?.(objectId);
                    }}
                  >
                    {text.analyseAnswer(path)}
                  </button>
                ))}
              </div>
            </>
          )}
          {!active && props.onAnalyse && item.unreadImages > 0 && (
            <>
              <button
                type="button"
                onClick={() => {
                  props.onReadImages(item.sessionId);
                }}
              >
                {text.readImages(item.unreadImages)}
              </button>
              <p>{text.readImagesHint}</p>
            </>
          )}
          {!active &&
            props.onAnalyse &&
            item.backups.map(({ objectId, path }) => (
              <CredentialsForm
                key={objectId}
                title={text.backup}
                submit={text.openBackup}
                onValues={(values) => {
                  // Vazia é não a ter: um backup sem cifra não a pede.
                  const password = values.get("password") ?? "";
                  return props.onOpenBackup(objectId, password === "" ? null : password, null);
                }}
              >
                <p className="free">{text.backupHint(path)}</p>
                {item.backupPassword ? (
                  <p>{text.temporaryUsed}</p>
                ) : (
                  <TextField
                    name="password"
                    label={text.backupPassword}
                    hint={text.backupPasswordHint}
                    password="off"
                  />
                )}
              </CredentialsForm>
            ))}
          {!active && props.onAnalyse && item.copies.length > 0 && (
            <CredentialsForm
              title={text.copy}
              submit={text.openCopy}
              onValues={(values) => {
                const get = (name: string) => values.get(name) || null;
                const copy = get("copy");
                if (copy === null) return Promise.resolve(text.chooseCopy);
                const [digits, file] = [get("key"), get("keyFile")];
                // Uma das duas: dizer qual conta seria escolher por quem a deu.
                if ((digits === null) === (file === null)) return Promise.resolve(text.oneKey);
                return props.onOpenBackup(copy, digits, file);
              }}
            >
              <p>{text.copyHint}</p>
              <ChoiceField
                name="copy"
                label={text.copyFile}
                choose={text.chooseCopy}
                hint={text.copyFileHint}
                options={options(item.copies)}
              />
              <ChoiceField
                name="keyFile"
                label={text.keyFile}
                choose={text.noKeyFile}
                hint={text.keyFileHint}
                options={options(imports.flatMap(({ keyFiles }) => keyFiles))}
              />
              <TextField name="key" label={text.key} hint={text.keyHint} password="off" />
            </CredentialsForm>
          )}
          {/* Num telefone são milhares: só se abre a quem a pedir. */}
          <details open={item.total <= SHORT}>
          <summary>{text.list(item.total)}</summary>
          <table>
            <thead>
              <tr>
                <th scope="col">{text.file}</th>
                <th scope="col">{text.result}</th>
              </tr>
            </thead>
            <tbody>
              {item.items.map((file, index) => (
                <tr key={index}>
                  <th scope="row" className="free">
                    {file.original !== null && (
                      <>
                        {file.original}
                        <br />
                      </>
                    )}
                    {text.query(file.path)}
                    <br />
                    <small>{text.bytes(file.sizeBytes)}</small>
                  </th>
                  <td className="free">
                    {text.outcome(item.status, file)}
                    {file.evidence?.sha256 && (
                      <p>
                        {"SHA-256: "}
                        <code className="hash">{file.evidence.sha256}</code>
                      </p>
                    )}
                    {file.evidence?.incident && (
                      <p>{text.incident(file.evidence.incident)}</p>
                    )}
                    {file.evidence && !file.evidence.quarantined && !active && (
                      <button
                        type="button"
                        aria-label={`${text.verify} ${file.original ?? file.path}`}
                        onClick={() => {
                          if (file.evidence) props.onVerify(file.evidence.objectId);
                        }}
                      >
                        {text.verify}
                      </button>
                    )}
                    {file.evidence &&
                      !file.evidence.quarantined &&
                      !active &&
                      !item.voided &&
                      props.onAnalyse &&
                      !COMPANION.test(file.original ?? file.path) &&
                      !DESCRIPTION.test(file.path) && (
                        <button
                          type="button"
                          aria-label={`${messages.analysis.analyse} ${file.original ?? file.path}`}
                          onClick={() => {
                            if (file.evidence) {
                              props.onAnalyse?.(file.evidence.objectId);
                            }
                          }}
                        >
                          {messages.analysis.analyse}
                        </button>
                      )}
                  </td>
                </tr>
              ))}
            </tbody>
          </table>
          {/* A correr, a ordem muda a cada resultado: juntar páginas repetiria uns e esconderia outros. */}
          {item.items.length < item.total && moving(item) && (
            <p>{text.moreLater(item.total - item.items.length)}</p>
          )}
          {item.items.length < item.total && !moving(item) && (
            <button
              type="button"
              onClick={() => {
                props.onMore(item);
              }}
            >
              {text.more(item.total - item.items.length)}
            </button>
          )}
          </details>
          {/* Sem nada selado não há o que anular. Uma interrompida que ainda não se conciliou é
              recusada: só se oferece depois. */}
          {props.voiding &&
            !isRunning(item) &&
            (item.status !== "INTERRUPTED" || props.unresolved !== null) &&
            (item.acquired > 0 || item.voided) && (
              <VoidForm {...props.voiding} item={item} />
            )}
        </section>
      ))}
    </>
  );
}
