import type { Activity, ImportView, JobView } from "./generated";
import { type Part, useNavigation } from "./menu";
import { hasRecords, messages } from "./messages";

const text = messages.overview;

/** O que falta fazer ao caso, e o ecrã onde se faz. */
export type Step = keyof typeof text.steps;
const WHERE: Record<Step, Part> = {
  extract: "extract",
  answers: "evidence",
  copies: "evidence",
  backups: "evidence",
  files: "analyses",
  look: "analyses",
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
  can: { extract: boolean; analyse: boolean },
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
  const lost = sum((counts) => counts.lostMessages + counts.lostCalls + counts.lostContacts);
  const usable = imports.filter((item) => item.voided === null);
  return {
    messages,
    calls,
    contacts,
    lost,
    any: messages + calls + contacts + lost > 0,
    /** Quantos ficheiros se analisaram à procura de mensagens. */
    analysed: read.length,
    partial: read.some((job) => job.status !== "COMPLETED" || job.gaps),
    images: usable.reduce((total, item) => total + item.images, 0),
    imports: usable.length,
    sealed: usable.reduce((total, item) => total + item.acquired, 0),
  };
}

/** O que o caso já tem, e o botão com o que se segue. */
export function CaseOverview(props: {
  imports: ImportView[];
  jobs: JobView[];
  activity: Activity | null;
  can: { extract: boolean; analyse: boolean };
  /** Analisa as respostas do telefone que faltam, umas atrás das outras. */
  onAnswers: () => void;
}) {
  const { go } = useNavigation();
  const { imports, jobs, can } = props;
  const found = totals(imports, jobs);
  // Só se trabalha numa coisa de cada vez: até acabar, não há botão que sirva.
  // O estado consulta-se de tempos a tempos: a lista pode já dizer que corre.
  const working =
    props.activity !== null ||
    imports.some(({ status }) => status === "RUNNING" || status === "CANCELLING");
  const step = working ? null : nextStep(imports, jobs, can);
  const facts: [string, string][] = [
    [text.imports, text.importsOf(found.imports, found.sealed, imports.length - found.imports)],
  ];
  if (found.images > 0) facts.push([text.images, text.number(found.images)]);
  if (found.analysed === 0) facts.push([text.records, text.notAnalysed]);
  else {
    const soFar = (count: number, none: string) => (count === 0 ? none : text.number(count));
    facts.push(
      [text.messages, soFar(found.messages, text.noneF)],
      [text.calls, soFar(found.calls, text.noneF)],
      [text.contacts, soFar(found.contacts, text.noneM)],
      [text.lost, soFar(found.lost, text.noneM)],
    );
  }
  return (
    <section>
      <h5>{text.heading}</h5>
      <dl>
        {facts.map(([name, value]) => (
          <div key={name}>
            <dt>{name}</dt>
            <dd>{value}</dd>
          </div>
        ))}
      </dl>
      {found.partial && <p>{text.partial}</p>}
      {found.analysed > 1 && <p>{text.repeated}</p>}
      {imports.some((item) => item.backups.length > 0) && <p>{text.backupList}</p>}
      {working && <p>{text.waiting}</p>}
      {step !== null && (
        <>
          <p>{text.steps[step].why}</p>
          <button
            type="button"
            className="primary"
            onClick={() => {
              if (step === "answers") props.onAnswers();
              else go(WHERE[step]);
            }}
          >
            {text.steps[step].do}
          </button>
          {/* Sem a chave de uma cópia, o que já se analisou não fica à espera dela. */}
          {found.any && step !== "look" && (
            <button
              type="button"
              onClick={() => {
                go("analyses");
              }}
            >
              {text.steps.look.do}
            </button>
          )}
        </>
      )}
    </section>
  );
}
