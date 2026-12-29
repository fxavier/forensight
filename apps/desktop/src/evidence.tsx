import {
  type Dispatch,
  Fragment,
  type KeyboardEvent,
  type ReactNode,
  type SetStateAction,
  useEffect,
  useRef,
} from "react";
import { flushSync } from "react-dom";

import { BareFolders } from "./bare-folders";
import { Bookmark, Flag } from "./bookmark";
import { CatalogueFilters, Copies, everything, Kind, originOf, useCatalogue, type Wanted } from "./catalogue";
import { DocumentText, Documents } from "./document";
import { ChoiceField, CredentialsForm, TextField } from "./form";
import type { Activity, BackupSource, CaseView, FileIdentityView, ImportItemView, ImportView, ListedInView } from "./generated";
import { HashListsPanel, useHashLists } from "./hash-lists";
import { type Batches, Identify, isInBatches } from "./identify";
import { Picture, PicturesSwitch } from "./media";
import { messages } from "./messages";
import { Progress } from "./progress";
import type { Run } from "./run";
import { Badge, Empty, Facts, Icon, type Tone, Workbench } from "./ui";

const text = messages.evidence;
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
          untitled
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
          untitled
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

/** São partes de uma base, e não se analisam sozinhos. O `-wal` vai com ela. */
export const COMPANION = /-(wal|shm|journal)$/i;
/** O que o telefone diz de si e das suas aplicações: é texto, sem mensagens nem chamadas. */
const DESCRIPTION = /^shell:\/\//;
/** Só pelo nome, para oferecer o botão: o que o ficheiro é, vê-o quem o converte, e di-lo se não o souber mostrar. */
const PICTURE = /\.(jpe?g|png|webp|gif|bmp|hei[cf]|hif|avif|tiff?|dng)$/i;

export const isRunning = ({ status }: ImportView) =>
  status === "RUNNING" || status === "CANCELLING";

/** A ordem dos ficheiros ainda pode mudar: juntar páginas repetiria uns e esconderia outros. */
export const isMoving = (item: ImportView, verifying: boolean) => isRunning(item) || verifying;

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
export const problems = (item: ImportView): [string, string][] =>
  item.problems.length === 0
    ? []
    : [[text.problems, item.problems.map(text.problem).join("; ")]];

const TONES: Record<ImportView["status"], Tone> = {
  RUNNING: "info",
  COMPLETED: "ok",
  PARTIAL: "warn",
  FAILED: "bad",
  CANCELLING: "info",
  CANCELLED: "warn",
  INTERRUPTED: "warn",
};

/** Uma importação numa lista: abre-a. */
export function ImportButton(props: {
  item: ImportView;
  /** Escolhida, onde a lista escolhe. */
  chosen?: boolean;
  /** Também quem a fez. */
  operator?: boolean;
  onOpen: () => void;
}) {
  const { item } = props;
  return (
    <button type="button" className="plain source" aria-pressed={props.chosen} onClick={props.onOpen}>
      <Icon name="evidence" />
      <span>
        <strong className="free">{item.sourceDescription}</strong>
        <small>{messages.dateTime(item.createdAt)}</small>
        {props.operator && <small className="free">{`${text.operator} ${item.operator}`}</small>}
        <small>{text.counts(item)}</small>
        {item.voided ? (
          <Badge tone="quiet">{text.shortVoided}</Badge>
        ) : (
          <Badge tone={TONES[item.status]}>{text.short[item.status]}</Badge>
        )}
      </span>
    </button>
  );
}

/** O que se está a ver no ecrã da evidência. */
export interface Picked {
  sessionId: string;
  /** A mais recente quando se escolheu: uma que chegue depois passa a ser a escolhida. */
  newest: string | undefined;
  /** Só os adquiridos, que numa lista vêm depois de todos os que falharam. */
  acquired: boolean;
  /** O que se procura entre os selados, ou `null` se se vê a lista da importação. */
  wanted: Wanted | null;
  /** Tal como se viu: pode não estar nas páginas que se voltaram a ler. */
  file: ImportItemView | null;
  /** O lugar na lista. Dois podem ter o mesmo caminho, se o nome não se conseguiu guardar inteiro. */
  index: number;
  /** Muda quando os filtros se repõem sem ser no formulário deles, que então começa outra vez. */
  form: number;
}

export function pickedImport(imports: ImportView[], picked: Picked | null): ImportView | undefined {
  // A lista vem da mais recente para a mais antiga.
  const [newest] = imports;
  if (!picked || picked.newest !== newest?.sessionId) return newest;
  return imports.find((item) => item.sessionId === picked.sessionId) ?? newest;
}

/** Uma importação sem filtros nem ficheiro escolhido. `before` é o que se via, se alguém a escolheu agora. */
export const pick = (
  imports: ImportView[],
  sessionId: string,
  before?: Picked | null,
): Picked => ({
  sessionId,
  newest: imports[0]?.sessionId,
  acquired: false,
  wanted: null,
  file: null,
  index: -1,
  form: before === undefined ? 0 : (before?.form ?? 0) + 1,
});

/**
 * O mesmo ficheiro noutra leitura da lista. Dois podem ter o mesmo caminho: conta o objeto no cofre, e só um que
 * ainda estava por ler pode ter ganhado um entretanto.
 */
const same = (one: ImportItemView, seen: ImportItemView | null) =>
  one.path === seen?.path &&
  (one.evidence?.objectId === seen.evidence?.objectId ||
    (seen.evidence === null && seen.reasonCode === null));

/** Onde começam os adquiridos na ordem em que os ficheiros se leem. */
export const beforeAcquired = (item: ImportView) => item.total - item.acquired;

const isSealed = (
  file: ImportItemView,
): file is ImportItemView & { evidence: NonNullable<ImportItemView["evidence"]> } =>
  file.evidence !== null && !file.evidence.quarantined;

/** O que se marca de um ficheiro é o objeto no cofre. */
const markable = ({ objectId, bookmark }: NonNullable<ImportItemView["evidence"]>) => ({
  id: objectId,
  bookmark,
});

/** Se se oferece ver como imagem: pelo conteúdo, se já se sabe o que é, e senão pelo nome. */
function isPicture(file: ImportItemView): boolean {
  const identity = file.evidence?.identity;
  if (identity && identity.format !== "UNKNOWN") return identity.category === "IMAGE";
  return PICTURE.test(file.original ?? file.path);
}

function toneOf(status: ImportView["status"], file: ImportItemView): Tone {
  if (file.evidence?.incident) return "bad";
  if (file.evidence && !file.evidence.quarantined) return "ok";
  if (file.reasonCode !== null) return "bad";
  return status === "RUNNING" ? "info" : "warn";
}

/** Uma linha da lista. */
interface Row {
  file: ImportItemView;
  /** A importação de onde veio. */
  item: ImportView;
  /** Quantos outros há iguais. Só se sabe quando se procura. */
  copies?: number;
  /** As listas de hashes onde está. Também só quando se procura. */
  lists?: ListedInView[];
}

/** Os ficheiros de uma importação, ou de todas. Escolhe-se uma linha com o rato, ou com as setas. */
function FileTable(props: {
  label: string;
  rows: Row[];
  /** São de várias importações: diz de qual é cada um. */
  origin?: boolean;
  chosen: number;
  onPick: (row: Row, index: number) => void;
}) {
  const { rows, chosen } = props;
  const move = (event: KeyboardEvent<HTMLTableRowElement>, index: number) => {
    const to = {
      ArrowDown: index + 1,
      ArrowUp: index - 1,
      Home: 0,
      End: rows.length - 1,
      Enter: index,
      " ": index,
    }[event.key];
    if (to === undefined) return;
    event.preventDefault();
    const row = rows[to];
    if (!row) return;
    props.onPick(row, to);
    const line = event.currentTarget.parentElement?.children[to];
    if (line instanceof HTMLElement) line.focus();
  };
  return (
    <table role="grid" className="files" aria-label={props.label}>
      <thead>
        <tr>
          <th scope="col">{text.name}</th>
          <th scope="col">{text.pathOf}</th>
          <th scope="col" className="number">
            {text.size}
          </th>
          <th scope="col">{text.catalogue.kind}</th>
          <th scope="col">{text.result}</th>
        </tr>
      </thead>
      <tbody>
        {rows.map((row, index) => {
          const { file, item } = row;
          const path = file.original ?? file.path;
          return (
            <tr
              key={index}
              aria-selected={index === chosen}
              // Uma só paragem com Tab: dentro da lista anda-se com as setas.
              tabIndex={index === Math.max(chosen, 0) ? 0 : -1}
              onClick={() => {
                props.onPick(row, index);
              }}
              onKeyDown={(event) => {
                move(event, index);
              }}
            >
              <th scope="row" className="free">
                {text.nameOf(path)}
                {isSealed(file) && !item.voided && <Flag item={markable(file.evidence)} />}
                {props.origin && <small>{text.title(item.sourceDescription, item.createdAt)}</small>}
              </th>
              <td title={path}>{path}</td>
              <td className="number">{text.about(file.sizeBytes)}</td>
              <td>
                {isSealed(file) && (
                  <Kind identity={file.evidence.identity} copies={row.copies} lists={row.lists} />
                )}
              </td>
              <td>
                <Badge tone={toneOf(item.status, file)}>
                  {text.outcome(item.status, file)}
                </Badge>
              </td>
            </tr>
          );
        })}
      </tbody>
    </table>
  );
}

/** O que o conteúdo diz de um ficheiro. */
function identityFacts(identity: FileIdentityView | null): [string, ReactNode][] {
  const { identify, catalogue } = text;
  if (!identity) return [[catalogue.kind, catalogue.unknown]];
  const known = !["UNKNOWN", "EMPTY"].includes(identity.format);
  const facts: [string, ReactNode][] = [
    [
      catalogue.kind,
      known
        ? `${catalogue.format(identity.format)} (${identity.mime})`
        : catalogue.format(identity.format),
    ],
  ];
  const tell = (name: string, tone: Tone, label: string, hint: string) => {
    facts.push([
      name,
      <Fragment key={name}>
        <Badge tone={tone}>{label}</Badge> <small>{hint}</small>
      </Fragment>,
    ]);
  };
  if (identity.nameMatch === "MISMATCH")
    tell(catalogue.name, "info", identify.mismatched, identify.mismatchedHint(1));
  if (identity.encryption === "ENCRYPTED")
    tell(identify.cipher, "info", catalogue.encrypted, identify.encryptedHint);
  else if (identity.encryption === "POSSIBLE")
    tell(identify.cipher, "info", identify.possible, identify.possibleHint);
  else if (identity.format !== "EMPTY")
    facts.push([
      identify.cipher,
      <Fragment key="cipher">
        {identify.notSeen}. <small>{identify.notSeenHint}</small>
      </Fragment>,
    ]);
  if (identity.partial) tell(catalogue.partial, "info", identify.partial, identify.partialHint(1));
  return facts;
}

/** Um ficheiro, e o que se lhe pode fazer. */
function FileDetail(props: {
  caseId: string;
  item: ImportView;
  imports: ImportView[];
  /** As listas de hashes em uso. */
  lists: string[];
  run: Run;
  file: ImportItemView;
  active: boolean;
  onBack: () => void;
  onVerify: (objectId: string) => void;
  onAnalyse: ((objectId: string) => void) | null;
}) {
  const { item, file, onAnalyse } = props;
  const { evidence } = file;
  const path = file.original ?? file.path;
  const usable = evidence !== null && !evidence.quarantined && !props.active;
  const facts: [string, ReactNode][] = [
    ...(file.original === null ? [] : ([[text.original, file.original]] as [string, string][])),
    [text.pathOf, <code key="path">{text.query(file.path)}</code>],
    [text.size, text.bytes(file.sizeBytes)],
    [
      text.result,
      <Badge key="result" tone={toneOf(item.status, file)}>
        {text.outcome(item.status, file)}
      </Badge>,
    ],
  ];
  if (evidence?.sha256) {
    facts.push([
      "SHA-256",
      <code key="hash" className="hash">
        {evidence.sha256}
      </code>,
    ]);
  }
  if (evidence) facts.push([text.acquiredAt, messages.dateTime(evidence.acquiredAt)]);
  if (evidence && !evidence.quarantined) {
    facts.push([text.catalogue.import, originOf(props.imports, item.sessionId)]);
    facts.push(...identityFacts(evidence.identity));
  }
  if (evidence?.incident) facts.push([text.incidentName, text.incident(evidence.incident)]);
  return (
    <div className="detail">
      <button type="button" className="plain" onClick={props.onBack}>
        {text.backToImport}
      </button>
      <h5 className="free">{text.nameOf(path)}</h5>
      {isSealed(file) && !item.voided && isPicture(file) && (
        <>
          <PicturesSwitch />
          <Picture objectId={file.evidence.objectId} name={path} />
        </>
      )}
      <Facts facts={facts} />
      {isSealed(file) && !item.voided && (
        <section aria-label={messages.bookmarks.heading}>
          <h6>{messages.bookmarks.heading}</h6>
          <Bookmark key={file.evidence.objectId} item={markable(file.evidence)} />
        </section>
      )}
      {isSealed(file) && !item.voided && (
        <Copies
          key={[file.evidence.objectId, ...props.lists].join(" ")}
          caseId={props.caseId}
          compared={props.lists.length > 0}
          objectId={file.evidence.objectId}
          imports={props.imports}
          run={props.run}
        />
      )}
      {usable && (
        <div className="actions">
          <button
            type="button"
            aria-label={`${text.verify} ${path}`}
            onClick={() => {
              props.onVerify(evidence.objectId);
            }}
          >
            {text.verify}
          </button>
          {!item.voided && onAnalyse && !COMPANION.test(path) && !DESCRIPTION.test(file.path) && (
            <button
              type="button"
              aria-label={`${messages.analysis.analyse} ${path}`}
              onClick={() => {
                onAnalyse(evidence.objectId);
              }}
            >
              {messages.analysis.analyse}
            </button>
          )}
        </div>
      )}
      {evidence !== null && !evidence.quarantined && !item.voided && (
        // Um trabalho que acaba pode ter lido este ficheiro.
        <DocumentText
          key={`${evidence.objectId} ${String(props.active)}`}
          caseId={props.caseId}
          objectId={evidence.objectId}
          run={props.run}
        />
      )}
    </div>
  );
}

interface EvidenceActions {
  /** Objetos do cofre que não se conseguiram apurar. `null` se não se sabe. */
  unresolved: number | null;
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
  /** Identificar os ficheiros pelo conteúdo. Só começa e para com `onAnalyse`. */
  identification: Batches;
  /** Ler o texto dos documentos e o que há nos ZIP. O mesmo. */
  reading: Batches;
  run: Run;
  /** Tirar a palavra-passe que ficou no iPhone. Devolve o erro, ou `null`. `null` se esta pessoa não extrai. */
  onRemovePassword: ((sessionId: string) => Promise<string | null>) | null;
  /** Só para o responsável, que é quem pode anular. */
  voiding: { caseId: string; run: Run; onChanged: () => Promise<void> } | null;
}

/** Uma importação, e o que falta fazer com o que ela trouxe. */
function ImportDetail(
  props: EvidenceActions & {
    caseId: string;
    item: ImportView;
    imports: ImportView[];
    activity: Activity | null;
  },
) {
  const { item, imports, activity, identification } = props;
  const active = activity !== null;
  const options = (files: BackupSource[]) =>
    files.map(({ objectId, path }) => ({ id: objectId, label: path }));
  return (
    <>
      <h5 className="free">{text.title(item.sourceDescription, item.createdAt)}</h5>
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
      <BareFolders bare={item.bareFolders} />
      {item.backupPassword?.state === "MAYBE_ON" && (
        <p role="alert">{text.temporaryLeft}</p>
      )}
      {!active && props.onRemovePassword && item.backupPassword?.state === "MAYBE_ON" && (
        <CredentialsForm
          untitled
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
      {item.files && (
        <Identify
          sessionId={item.sessionId}
          files={item.files}
          caseId={props.caseId}
          activity={activity}
          onStart={props.onAnalyse && identification.onStart}
          onStop={identification.onStop}
        />
      )}
      {item.files && item.documents && (
        <Documents
          sessionId={item.sessionId}
          files={item.files}
          documents={item.documents}
          caseId={props.caseId}
          activity={activity}
          onStart={props.onAnalyse && props.reading.onStart}
          onStop={props.reading.onStop}
        />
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
      {/* Sem nada selado não há o que anular. Uma interrompida que ainda não se conciliou é
          recusada: só se oferece depois. */}
      {props.voiding &&
        !isRunning(item) &&
        (item.status !== "INTERRUPTED" || props.unresolved !== null) &&
        (item.acquired > 0 || item.voided) && (
          <VoidForm {...props.voiding} item={item} />
        )}
    </>
  );
}

/** A bancada da evidência: as importações, os ficheiros da escolhida e o pormenor. */
export function EvidenceBench(
  props: EvidenceActions & {
    caseId: string;
    run: Run;
    imports: ImportView[];
    /** Os ficheiros adquiridos que já se leram, por importação. */
    acquired: Record<string, ImportItemView[]>;
    picked: Picked | null;
    onPick: Dispatch<SetStateAction<Picked | null>>;
    /** O que verifica todo o caso. */
    verification: ReactNode;
    activity: Activity | null;
    /** Este caso estava a ser verificado quando se abriu. */
    verifying: boolean;
    /** Já não há nada a correr. */
    onSettled: () => Promise<void>;
    /** Ler mais ficheiros desta. */
    onMore: (item: ImportView, acquired: boolean) => void;
  },
) {
  const { imports, picked, onPick, onSettled, activity } = props;
  const kind = activity?.kind ?? null;
  const active = kind !== null;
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

  // Um trabalho destes tem muitas partes, e os totais mudam com cada uma. Ler tudo a cada consulta seria pesado num
  // caso grande: lê-se a cada 10%, e nunca duas vezes ao mesmo tempo.
  const step = isInBatches(props.caseId, activity) ? Math.floor(activity.percent / 10) : null;
  const seen = useRef(step);
  const reading = useRef(false);
  useEffect(() => {
    const last = seen.current;
    if (reading.current && step !== null) return;
    seen.current = step;
    if (step === null || last === null || step === last) return;
    reading.current = true;
    void onSettled().finally(() => {
      reading.current = false;
    });
  }, [step, onSettled]);

  const whole = useRef<HTMLDivElement>(null);
  const item = pickedImport(imports, picked);
  const wanted = picked?.sessionId === item?.sessionId ? (picked?.wanted ?? null) : null;
  const everywhere = wanted !== null && wanted.sessionId === null;
  const catalogue = useCatalogue(props.run, props.caseId, wanted, imports);
  const hashLists = useHashLists(props.run, props.caseId, imports);
  const used = hashLists.lists?.filter((list) => list.used) ?? [];
  const left = {
    label: text.sources,
    children: (
      <div className="detail">
        <h5>{text.sources}</h5>
        <ul className="sources">
          {item && imports.length > 1 && (
            <li>
              <button
                type="button"
                className="plain source all"
                aria-pressed={everywhere}
                onClick={() => {
                  onPick({ ...pick(imports, item.sessionId, picked), wanted: everything(null) });
                }}
              >
                <Icon name="evidence" />
                <span>
                  <strong>{text.catalogue.everywhere}</strong>
                </span>
              </button>
            </li>
          )}
          {imports.map((other) => (
            <li key={other.sessionId}>
              <ImportButton
                item={other}
                chosen={other === item && !everywhere}
                onOpen={() => {
                  onPick(pick(imports, other.sessionId, picked));
                }}
              />
            </li>
          ))}
        </ul>
        {props.verification}
        <HashListsPanel
          caseId={props.caseId}
          lists={hashLists.lists}
          error={hashLists.error}
          canChange={props.onAnalyse !== null}
          run={props.run}
          onChanged={async (retired) => {
            await hashLists.read();
            // Enquanto se esperava pode ter-se escolhido outra coisa: conta o filtro de agora. Sai se for por várias
            // listas, que já não são as mesmas, ou pela que se deixou de usar.
            onPick((now) => {
              const lists = now?.wanted?.hashLists;
              if (!now?.wanted || !lists || (lists.length === 1 && lists[0] !== retired)) return now;
              return { ...now, wanted: { ...now.wanted, hashLists: null }, form: now.form + 1 };
            });
            await onSettled();
          }}
        />
      </div>
    ),
  };
  if (!item) {
    return (
      <Workbench left={left}>
        <Empty icon="evidence">
          <p>{text.empty}</p>
        </Empty>
      </Workbench>
    );
  }

  const now = picked?.sessionId === item.sessionId ? picked : pick(imports, item.sessionId);
  const moving = isMoving(item, active && props.verifying);
  const only = now.acquired && !moving ? props.acquired[item.sessionId] : undefined;
  const found = catalogue.view;
  const rows: Row[] =
    wanted === null
      ? (only ?? item.items).map((file) => ({ file, item }))
      : (found?.files ?? []).map((one) => ({
          file: one.item,
          item: imports.find((other) => other.sessionId === one.sessionId) ?? item,
          copies: one.copies,
          lists: one.hashLists,
        }));
  const files = rows.map((row) => row.file);
  const total = wanted === null ? (only ? item.acquired : item.total) : (found?.total ?? 0);
  // O mesmo ficheiro, depois de a lista se voltar a ler: o que se sabe dele pode ter mudado.
  const there = files[now.index];
  const chosen =
    now.file === null || (there && same(there, now.file))
      ? now.index
      : files.findIndex((one) => same(one, now.file));
  const file = files[chosen] ?? item.items.find((one) => same(one, now.file)) ?? now.file;
  const back = () => {
    // O botão desaparece: o foco passa para o que toma o lugar dele.
    flushSync(() => {
      onPick({ ...now, file: null, index: -1 });
    });
    whole.current?.focus();
  };
  return (
    <Workbench
      left={left}
      right={{
        label: text.detail,
        children: (
          <Fragment key={item.sessionId}>
            {file && (
              <FileDetail
                item={item}
                file={file}
                caseId={props.caseId}
                imports={imports}
                lists={used.map((list) => list.id)}
                run={props.run}
                active={active}
                onBack={back}
                onVerify={props.onVerify}
                onAnalyse={props.onAnalyse}
              />
            )}
            {/* Fica montada: o que se está a escrever nela não se perde por se ver um ficheiro. */}
            <div ref={whole} tabIndex={-1} className="detail" hidden={file !== null}>
              {everywhere && <p>{text.catalogue.choose}</p>}
              <div hidden={everywhere}>
                <ImportDetail {...props} item={item} />
              </div>
            </div>
          </Fragment>
        ),
      }}
    >
      {(everywhere || (!item.voided && item.acquired > 0)) && (
        <CatalogueFilters
          key={`${everywhere ? "" : item.sessionId} ${String(now.form)}`}
          wanted={wanted}
          sessionId={everywhere ? null : item.sessionId}
          lists={used}
          onWanted={(wanted) => {
            onPick({ ...now, wanted, file: null, index: -1 });
          }}
          onClear={() => {
            onPick({ ...now, wanted: everywhere ? everything(null) : null, file: null, index: -1 });
          }}
        />
      )}
      {catalogue.error !== null && <p role="alert">{catalogue.error}</p>}
      <div className="listing">
        {wanted === null ? (
          <h5>{text.list(item.total)}</h5>
        ) : (
          <h5 role="status" hidden={found === null && !catalogue.busy}>
            {found && text.catalogue.found(total)} {catalogue.busy && messages.working}
          </h5>
        )}
        {everywhere && <p>{text.catalogue.everywhereHint}</p>}
        {found !== null && found.unidentified > 0 && (
          <p className="caution">{text.catalogue.unidentified(found.unidentified)}</p>
        )}
        {found !== null && found.incomparable !== null && found.incomparable > 0 && (
          <p className="caution">{text.catalogue.uncompared(found.incomparable)}</p>
        )}
        {/* Os que falharam vêm primeiro, e podem ser milhares. */}
        {wanted === null && !moving && item.acquired > 0 && beforeAcquired(item) > 0 && (
          <div className="actions" role="group" aria-label={text.view}>
            {[false, true].map((acquired) => (
              <button
                key={String(acquired)}
                type="button"
                aria-pressed={(only !== undefined) === acquired}
                onClick={() => {
                  onPick({ ...now, acquired });
                  if (acquired && !props.acquired[item.sessionId]) props.onMore(item, true);
                }}
              >
                {acquired ? text.viewAcquired(item.acquired) : text.viewAll(item.total)}
              </button>
            ))}
          </div>
        )}
      </div>
      {files.length === 0 ? (
        (wanted === null || found !== null) && (
          <Empty icon="file">
            <p>{wanted === null ? text.noFiles : text.catalogue.none}</p>
          </Empty>
        )
      ) : (
        <FileTable
          label={wanted === null ? text.list(item.total) : text.catalogue.found(total)}
          rows={rows}
          origin={everywhere}
          chosen={now.file === null ? -1 : chosen}
          onPick={(row, index) => {
            onPick({ ...now, sessionId: row.item.sessionId, file: row.file, index });
          }}
        />
      )}
      {files.length < total && (
        <div className="listing">
          {moving && wanted === null ? (
            <p>{text.moreLater(total - files.length)}</p>
          ) : (
            <button
              type="button"
              aria-disabled={catalogue.busy}
              onClick={() => {
                if (wanted === null) props.onMore(item, only !== undefined);
                else catalogue.onMore();
              }}
            >
              {text.more(total - files.length)}
            </button>
          )}
        </div>
      )}
    </Workbench>
  );
}
