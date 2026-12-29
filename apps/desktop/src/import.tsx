import { Fragment, useId, useState } from "react";

import { isRunning, problems } from "./evidence";
import { Checkbox, CredentialsForm, TextField, focus } from "./form";
import type {
  Activity,
  DeviceArea,
  DeviceView,
  IphoneView,
  ImportPlanView,
  ImportSource,
  ImportView,
} from "./generated";
import { messages } from "./messages";
import { Progress } from "./progress";
import type { Run } from "./run";
import { Card, Facts, Icon, type IconName } from "./ui";

const text = messages.evidence;
/** Com cerca de 200 000 ficheiros, um relatório passa os 256 MiB que o verificador aceita. */
const LARGE = 150_000;

/** O que o telefone diz de si, com os dois relógios. */
const deviceFacts = (device: DeviceView): [string, string][] => [
  [text.device, `${device.manufacturer} ${device.model}`.trim() || text.notGiven],
  [text.system, text.systemOf(device)],
  [text.serial, device.serial || text.notGiven],
  [text.clock, text.clockOf(device)],
];

/** O que de um Android não sai, ou não se sabe se saiu: outros utilizadores, e pastas que vieram sem nada. */
function AndroidNotes({ device: { iphone, otherUsers, bareFolders } }: { device: DeviceView }) {
  if (iphone) return null;
  return (
    <>
      {otherUsers !== 0 && <p role="alert" className="caution">{text.otherUsers(otherUsers)}</p>}
      {bareFolders !== null && bareFolders > 0 && <p>{text.bareFolders(bareFolders)}</p>}
    </>
  );
}

/** O que é preciso saber antes de pedir um backup a um iPhone. */
function IphoneNotes({ iphone, password }: { iphone: IphoneView; password: boolean }) {
  return (
    <>
      <p role={iphone.encryptsBackup === false ? undefined : "alert"} className="caution">
        {password ? text.temporaryAccepted : text.iphonePassword(iphone)}
      </p>
      <p>{text.iphoneSize(iphone)}</p>
      <p>{text.iphoneCode}</p>
    </>
  );
}

/** Em que passo se está. */
function Steps({ now }: { now: number }) {
  return (
    <ol className="steps" aria-label={text.steps}>
      {text.stepNames.map((name, index) => (
        <li key={name} aria-current={index === now ? "step" : undefined} className={index < now ? "done" : ""}>
          {name}
        </li>
      ))}
    </ol>
  );
}

/** Uma das três origens que existem. O botão ocupa o quadro todo. */
function Origin(props: { icon: IconName; label: string; hint: string; busy: boolean; onChoose: () => void }) {
  const id = useId();
  return (
    <div className="origin">
      <Icon name={props.icon} />
      <button type="button" aria-disabled={props.busy} aria-describedby={id} onClick={props.onChoose}>
        {props.label}
      </button>
      <small id={id}>{props.hint}</small>
    </div>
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
    const { current } = props;
    return (
      <>
        {/* Só se mostra o passo se o que corre é uma importação deste caso. */}
        {current && <Steps now={3} />}
        <Card title={text.activities[props.activity.kind].name} icon="extract">
          <Progress activity={props.activity} />
          {current?.backupPassword?.state === "ON" && <p role="status">{text.temporaryOn}</p>}
          {current?.status === "CANCELLING" && <p role="status">{text.cancelling}</p>}
          {current?.status === "RUNNING" && (
            <CredentialsForm
              untitled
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
        </Card>
      </>
    );
  }

  if (plan) {
    return (
      <>
        <Steps now={2} />
        <Card title={text.plan} icon="report">
          <CredentialsForm
            untitled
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
                <AndroidNotes device={plan.device} />
                <p>{text.keepConnected}</p>
                {props.analyses &&
                  plan.device.areas.some(
                    ({ area, chosen, files }) => area === "RECORDS" && chosen && files > 0,
                  ) && <p>{text.analysedAfter}</p>}
                {plan.device.areas.some(({ chosen, files, rejected }) => !chosen && files + rejected > 0) && (
                  <div role="alert" className="caution">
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
            {plan.files > LARGE && <p role="alert" className="caution">{text.planLarge}</p>}
            {plan.groups > 0 && <p>{text.groups(plan.groups)}</p>}
            {plan.rejected > 0 && (
              <div role="alert" className="caution">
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
        </Card>
      </>
    );
  }

  if (source) {
    const found = source.device?.areas.filter(({ files, rejected }) => files + rejected > 0) ?? [];
    const areas = found.map(({ area }) => area).filter((area) => !left.includes(area));
    return (
      <>
        <Steps now={1} />
        <Card title={text.describe} icon="file">
          <CredentialsForm
            untitled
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
                <AndroidNotes device={source.device} />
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
        </Card>
      </>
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
      <Steps now={0} />
      {error !== null && <p role="alert">{error}</p>}
      <div className="origins" role="group" aria-label={text.origins}>
        <Origin
          icon="extract"
          label={text.chooseDevice}
          hint={text.deviceHint}
          busy={busy !== null}
          onChoose={() => {
            void choose("DEVICE", () => run("select_device", undefined, setSource));
          }}
        />
        {[false, true].map((folder) => (
          <Origin
            key={String(folder)}
            icon={folder ? "cases" : "file"}
            label={folder ? text.chooseFolder : text.choose}
            hint={folder ? text.folderHint : text.fileHint}
            busy={busy !== null}
            onChoose={() => {
              void choose("FILES", () => run("select_import_source", { folder }, setSource));
            }}
          />
        ))}
      </div>
      {busy && (
        <p role="status">{busy === "DEVICE" ? text.connecting : text.choosing}</p>
      )}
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

/** Como ficou a última importação, no ecrã onde se começou. */
export function LastImport({ imports, onSee }: { imports: ImportView[]; onSee: (sessionId: string) => void }) {
  // A lista vem da mais recente para a mais antiga.
  const [last] = imports;
  if (!last || isRunning(last)) return null;
  return (
    <Card
      title={text.last}
      icon="evidence"
      actions={
        <button
          type="button"
          onClick={() => {
            onSee(last.sessionId);
          }}
        >
          {text.seeLast}
        </button>
      }
    >
      <p className="free">{text.title(last.sourceDescription, last.createdAt)}</p>
      <Facts
        facts={[
          [text.status, text.statusOf(last)],
          [text.content, text.counts(last)],
          ...problems(last),
        ]}
      />
    </Card>
  );
}
