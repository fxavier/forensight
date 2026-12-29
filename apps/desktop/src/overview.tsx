import type { ReactNode } from "react";

import { isIntact } from "./custody";
import { ImportButton, isRunning } from "./evidence";
import type { Activity, ArtifactKind, CaseView, CustodyView, ImportView, JobView } from "./generated";
import { readsMany } from "./identify";
import { type Part, useNavigation } from "./menu";
import { hasRecords, messages } from "./messages";
import { Badge, Card, Empty, Facts, Icon, type IconName, type Tone } from "./ui";

const text = messages.overview;

/** O que falta fazer ao caso, e o ecrã onde se faz. */
export type Step = keyof typeof text.steps;
const WHERE: Record<Step, Part> = {
  extract: "extract",
  answers: "evidence",
  copies: "evidence",
  backups: "evidence",
  files: "analyses",
  look: "search",
  unread: "evidence",
  evidence: "evidence",
};

const anything = ({ artifacts }: JobView) =>
  Object.values(artifacts).some((count) => count > 0);

/**
 * A análise que conta de cada ficheiro: a última completa ou, sem nenhuma, a última que encontrou alguma coisa. Uma
 * cancelada, ou com a chave errada, não apaga o que outra já encontrou, nem dá o ficheiro por analisado.
 */
function counted(jobs: JobView[]): Map<string, JobView> {
  const found = new Map<string, JobView>();
  // A lista vem da mais recente para a mais antiga.
  for (const job of jobs) {
    // Identificar um ficheiro, ler-lhe o texto ou compará-lo não é analisá-lo: não pode tomar o lugar da análise que leu as mensagens dele.
    if (readsMany(job.parser)) continue;
    if (job.status !== "COMPLETED" && (job.status !== "INCOMPLETE" || !anything(job))) continue;
    const last = found.get(job.objectId);
    if (!last || (last.status !== "COMPLETED" && job.status === "COMPLETED")) {
      found.set(job.objectId, job);
    }
  }
  return found;
}

/** O passo seguinte, só com o que esta pessoa pode fazer. `null` se não lhe cabe nenhum. */
export function nextStep(
  imports: ImportView[],
  jobs: JobView[],
  can: Can,
): Step | null {
  const usable = imports.filter((item) => item.voided === null);
  if (!usable.some((item) => item.acquired > 0)) return can.extract ? "extract" : null;
  const analysed = counted(jobs);
  const done = ({ objectId }: { objectId: string }) => analysed.has(objectId);
  const found = totals(imports, jobs);
  if (can.analyse) {
    if (usable.some((item) => !item.answers.every(done))) return "answers";
    // De um telefone vêm várias cópias, de dias diferentes: basta ter-se aberto uma.
    if (usable.some((item) => item.copies.length > 0 && !item.copies.some(done))) return "copies";
    if (usable.some((item) => item.backups.length > 0 && !item.backups.some(done))) return "backups";
    if (found.analysed === 0 && usable.some((item) => item.backups.length > 0)) return "files";
  }
  if (found.analysed === 0) return "unread";
  return found.any ? "look" : "evidence";
}

/** O que há no caso. De um ficheiro analisado várias vezes conta só uma análise. */
export function totals(imports: ImportView[], jobs: JobView[]) {
  // Abrir um backup só lê a lista dos ficheiros dele: não diz nada das mensagens.
  const lists = new Set(imports.flatMap((item) => item.backups.map(({ objectId }) => objectId)));
  const read = [...counted(jobs).values()].filter(
    (job) => hasRecords(job.parser) && !lists.has(job.objectId),
  );
  const sum = (pick: (counts: JobView["artifacts"]) => number) =>
    read.reduce((total, job) => total + pick(job.artifacts), 0);
  const messages = sum((counts) => counts.messages);
  const calls = sum((counts) => counts.calls);
  const contacts = sum((counts) => counts.contacts);
  const lostOf = {
    messages: sum((counts) => counts.lostMessages),
    calls: sum((counts) => counts.lostCalls),
    contacts: sum((counts) => counts.lostContacts),
  };
  const lost = lostOf.messages + lostOf.calls + lostOf.contacts;
  const usable = imports.filter((item) => item.voided === null);
  return {
    messages,
    calls,
    contacts,
    lost,
    lostOf,
    /** Soma o que se quiser, só das análises que contam. */
    sum,
    any: messages + calls + contacts + lost > 0,
    /** Quantos ficheiros se analisaram à procura de mensagens. */
    analysed: read.length,
    partial: read.some((job) => job.status !== "COMPLETED" || job.gaps),
    images: usable.reduce((total, item) => total + item.images, 0),
    imports: usable.length,
    sealed: usable.reduce((total, item) => total + item.acquired, 0),
  };
}

type Can = { extract: boolean; analyse: boolean };

/** A importação de que trata o passo, para se abrir já nela. */
function importOf(step: Step, imports: ImportView[], jobs: JobView[]): ImportView | undefined {
  if (step !== "copies" && step !== "backups") return undefined;
  const analysed = counted(jobs);
  return imports.find(
    (item) =>
      item.voided === null &&
      item[step].length > 0 &&
      !item[step].some(({ objectId }) => analysed.has(objectId)),
  );
}

const ACCESS: Record<CaseView["members"][0]["access"], Tone> = {
  ACTIVE: "ok",
  RESTORABLE: "warn",
  NONE: "warn",
};

/** Os dados do caso, quem lá está e o que se lhe pode fazer. */
function CaseCard({ view, children }: { view: CaseView; children: ReactNode }) {
  const names = messages.cases;
  return (
    <Card title={text.caseCard} icon="cases">
      <Facts
        facts={[
          [names.reference, view.reference],
          [names.description, view.title],
          [names.classification, view.classification],
          [names.processNumber, view.processNumber ?? names.none],
          [
            names.status,
            <Badge key="status" tone={view.status === "OPEN" ? "ok" : "quiet"}>
              {names.statuses[view.status]}
            </Badge>,
          ],
          [names.createdAt, messages.dateTime(view.createdAt)],
        ]}
      />
      <h6>{names.members}</h6>
      <ul className="members">
        {view.members.map((member) => (
          <li key={member.id}>
            <Icon name="accounts" />
            <span>
              <strong className="free">{member.name}</strong>
              <small>{messages.roles[member.role]}</small>
            </span>
            <Badge tone={ACCESS[member.access]}>{names.access[member.access]}</Badge>
          </li>
        ))}
      </ul>
      {children}
    </Card>
  );
}

/** Quantos há de uma categoria. Se houver algum, leva a eles. */
function Category(props: {
  icon: IconName;
  name: string;
  count: number;
  /** O que se diz quando não há nenhum. */
  none: string;
  /** A maior de todas: as barras comparam-se umas com as outras. */
  most: number;
  onOpen: () => void;
}) {
  const { count } = props;
  if (count === 0) {
    return (
      <li className="category">
        <Icon name={props.icon} />
        <span>{props.name}</span>
        <small>{props.none}</small>
      </li>
    );
  }
  return (
    <li>
      <button type="button" className="plain category" onClick={props.onOpen}>
        <Icon name={props.icon} />
        <span>{props.name}</span>
        <span className="track" aria-hidden="true">
          <span style={{ width: `${String((count / props.most) * 100)}%` }} />
        </span>
        <strong>{text.number(count)}</strong>
      </button>
    </li>
  );
}

const KINDS = [
  ["messages", "message", "MESSAGE", "noneF"],
  ["calls", "call", "CALL", "noneF"],
  ["contacts", "contact", "CONTACT", "noneM"],
] as const satisfies [string, IconName, ArtifactKind, string][];

/** O que se encontrou, por categorias. O recuperado fica à parte do que está nas bases. */
function Categories({ found }: { found: ReturnType<typeof totals> }) {
  const { go, look } = useNavigation();
  const most = Math.max(found.messages, found.calls, found.contacts, found.images, found.lost);
  return (
    <>
      <h6>{text.found}</h6>
      {/* No mesmo sítio dos números: um número incompleto não pode parecer completo. */}
      {found.partial && (
        <p className="partial">
          <Icon name="warn" />
          {text.partial}
        </p>
      )}
      <ul className="categories">
        {found.analysed > 0 &&
          KINDS.map(([name, icon, kind, none]) => (
            <Category
              key={name}
              icon={icon}
              name={text[name]}
              count={found[name]}
              none={text[none]}
              most={most}
              onOpen={() => {
                look({ kind, lost: false });
              }}
            />
          ))}
        {found.images > 0 && (
          <Category
            icon="image"
            name={text.images}
            count={found.images}
            none={text.noneF}
            most={most}
            onOpen={() => {
              go("images");
            }}
          />
        )}
      </ul>
      {found.analysed === 0 ? (
        <Facts facts={[[text.records, text.notAnalysed]]} />
      ) : (
        <>
          <ul className="categories lost">
            <Category
              icon="lost"
              name={text.lost}
              count={found.lost}
              none={text.noneM}
              most={most}
              onOpen={() => {
                look({ lost: true });
              }}
            />
            {KINDS.filter(([name]) => found.lostOf[name] > 0).map(([name, icon, kind, none]) => (
              <Category
                key={name}
                icon={icon}
                name={text[name]}
                count={found.lostOf[name]}
                none={text[none]}
                most={most}
                onOpen={() => {
                  look({ kind, lost: true });
                }}
              />
            ))}
          </ul>
          {found.lost > 0 && <small>{text.lostHint}</small>}
          <button
            type="button"
            onClick={() => {
              look({ marked: true });
            }}
          >
            <Icon name="flag" />
            {text.marked}
          </button>
        </>
      )}
      {found.analysed > 1 && <small>{text.repeated}</small>}
    </>
  );
}

/** O que se sabe da evidência e da custódia. Nada disto prova mais do que o que está escrito. */
function IntegrityCard({ view, custody }: { view: CaseView; custody: CustodyView }) {
  const { go } = useNavigation();
  const { anchoring } = custody;
  const [last] = view.verifications;
  // Os pontos vêm do mais avançado para o mais antigo.
  const anchored = anchoring.checkpoints.find(({ anchor }) => anchor !== null);
  const intact = isIntact(custody);
  return (
    <Card title={text.integrity} icon="custody">
      <Facts
        facts={[
          [
            text.lastVerification,
            [
              view.unrecorded !== null && text.unrecorded,
              last ? messages.evidence.verified(last) : messages.evidence.neverVerified,
            ]
              .filter(Boolean)
              .join(" "),
          ],
          [
            text.incidents,
            <Badge key="incidents" tone={view.incidents > 0 ? "bad" : "quiet"}>
              {text.incidentsOf(view.incidents)}
            </Badge>,
          ],
          [
            text.custody,
            <Badge key="custody" tone={intact ? "ok" : "bad"}>
              {intact ? text.custodyOk(custody.total) : text.custodyBad}
            </Badge>,
          ],
          [text.unanchored, text.unanchoredOf(anchoring.unanchored, anchoring.since)],
          [text.lastAnchor, text.anchorOf(anchored?.seq ?? null)],
        ]}
      />
      <small>{text.claim}</small>
      <div className="actions">
        <button
          type="button"
          onClick={() => {
            go("evidence");
          }}
        >
          {text.goVerify}
        </button>
        <button
          type="button"
          onClick={() => {
            go("custody");
          }}
        >
          {text.goCustody}
        </button>
      </div>
    </Card>
  );
}

/** O painel do caso: o que é, de onde veio a evidência, o que se segue e se está íntegro. */
export function CaseOverview(props: {
  view: CaseView;
  custody: CustodyView;
  imports: ImportView[];
  jobs: JobView[];
  activity: Activity | null;
  can: Can;
  /** Analisa as respostas do telefone que faltam, umas atrás das outras. */
  onAnswers: () => void;
  /** Abre uma importação no ecrã da evidência. */
  onImport: (sessionId: string) => void;
  /** O que se pode fazer ao caso. */
  children: ReactNode;
}) {
  const { go } = useNavigation();
  const { imports, jobs, can } = props;
  const found = totals(imports, jobs);
  // Só se trabalha numa coisa de cada vez: até acabar, não há botão que sirva.
  // O estado consulta-se de tempos a tempos: a lista pode já dizer que corre.
  const working = props.activity !== null || imports.some(isRunning);
  const step = working ? null : nextStep(imports, jobs, can);
  const take = (step: Step) => {
    if (step === "answers") {
      props.onAnswers();
      return;
    }
    const item = importOf(step, imports, jobs);
    if (item) props.onImport(item.sessionId);
    else go(WHERE[step]);
  };
  return (
    <div className="columns dashboard">
      <div className="stack">
        <CaseCard view={props.view}>{props.children}</CaseCard>
        <IntegrityCard view={props.view} custody={props.custody} />
      </div>
      <Card title={text.sources} icon="evidence">
        <Facts
          facts={[
            [
              text.imports,
              text.importsOf(found.imports, found.sealed, imports.length - found.imports),
            ],
          ]}
        />
        {imports.length === 0 ? (
          <Empty icon="evidence">{messages.evidence.empty}</Empty>
        ) : (
          <ul className="sources">
            {imports.map((item) => (
              <li key={item.sessionId}>
                <ImportButton
                  item={item}
                  operator
                  onOpen={() => {
                    props.onImport(item.sessionId);
                  }}
                />
              </li>
            ))}
          </ul>
        )}
      </Card>
      <Card title={text.start} icon="summary">
        {working && <p>{text.waiting}</p>}
        {step !== null && (
          <>
            <p>{text.steps[step].why}</p>
            <div className="actions">
              <button
                type="button"
                className="primary"
                onClick={() => {
                  take(step);
                }}
              >
                {text.steps[step].do}
              </button>
              {/* Sem a chave de uma cópia, o que já se analisou não fica à espera dela. */}
              {found.any && step !== "look" && (
                <button
                  type="button"
                  onClick={() => {
                    go(WHERE.look);
                  }}
                >
                  {text.steps.look.do}
                </button>
              )}
            </div>
          </>
        )}
        <Categories found={found} />
        {imports.some((item) => item.backups.length > 0) && <small>{text.backupList}</small>}
      </Card>
    </div>
  );
}
