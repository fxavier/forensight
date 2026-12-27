import type { ImportView, JobView } from "./generated";
import { type Part, useNavigation } from "./menu";
import { hasRecords, messages } from "./messages";

const text = messages.overview;

/** O que falta fazer ao caso, e o ecrã onde se faz. */
export type Step = keyof typeof text.steps;
const WHERE: Record<Step, Part> = {
  extract: "extract",
  wait: "evidence",
  answers: "evidence",
  copies: "evidence",
  backups: "evidence",
  look: "analyses",
  evidence: "evidence",
};

/** O passo seguinte, só com o que esta pessoa pode fazer. `null` se não lhe cabe nenhum. */
export function nextStep(
  imports: ImportView[],
  jobs: JobView[],
  can: { extract: boolean; analyse: boolean },
): Step | null {
  const usable = imports.filter((item) => item.voided === null);
  if (usable.some((item) => item.status === "RUNNING" || item.status === "CANCELLING")) return "wait";
  if (!usable.some((item) => item.acquired > 0)) return can.extract ? "extract" : null;
  // Uma que a aplicação deixou a meio está por repetir.
  const analysed = new Set(
    jobs.filter((job) => job.status !== "INTERRUPTED").map((job) => job.objectId),
  );
  const done = ({ objectId }: { objectId: string }) => analysed.has(objectId);
  if (can.analyse) {
    if (usable.some((item) => !item.answers.every(done))) return "answers";
    // De um telefone vêm várias cópias, de dias diferentes: basta ter-se aberto uma.
    if (usable.some((item) => item.copies.length > 0 && !item.copies.some(done))) return "copies";
    if (usable.some((item) => item.backups.length > 0 && !item.backups.some(done))) return "backups";
  }
  return totals(imports, jobs).found ? "look" : "evidence";
}

/** O que há no caso. De um ficheiro analisado várias vezes conta só a última análise. */
export function totals(imports: ImportView[], jobs: JobView[]) {
  // A lista vem da mais recente para a mais antiga.
  const last = new Map<string, JobView>();
  for (const job of jobs) {
    const ended = job.status === "COMPLETED" || job.status === "INCOMPLETE";
    if (hasRecords(job.parser) && ended && !last.has(job.objectId)) {
      last.set(job.objectId, job);
    }
  }
  const sum = (pick: (counts: JobView["artifacts"]) => number) =>
    [...last.values()].reduce((total, job) => total + pick(job.artifacts), 0);
  const messages = sum((counts) => counts.messages);
  const calls = sum((counts) => counts.calls);
  const contacts = sum((counts) => counts.contacts);
  const lost = sum((counts) => counts.lostMessages + counts.lostCalls + counts.lostContacts);
  return {
    messages,
    calls,
    contacts,
    lost,
    /** Há onde procurar mensagens, mesmo que não se tenha encontrado nenhuma. */
    analysed: last.size,
    found: messages + calls + contacts + lost > 0,
    images: imports.reduce((total, item) => total + item.images, 0),
    sealed: imports.reduce((total, item) => total + (item.voided ? 0 : item.acquired), 0),
  };
}

/** O que o caso já tem, e o botão com o que se segue. */
export function CaseOverview(props: {
  imports: ImportView[];
  jobs: JobView[];
  can: { extract: boolean; analyse: boolean };
}) {
  const { go } = useNavigation();
  const { imports, jobs, can } = props;
  const found = totals(imports, jobs);
  const step = nextStep(imports, jobs, can);
  const facts: [string, string][] = [
    [text.imports, text.importsOf(imports.length, found.sealed)],
    ...(found.images > 0 ? ([[text.images, text.number(found.images)]] as [string, string][]) : []),
    // Zero só se diz depois de se ter procurado, e onde.
    ...(found.analysed > 0
      ? ([
          [text.messages, text.soFar(found.messages)],
          [text.calls, text.soFar(found.calls)],
          [text.contacts, text.soFar(found.contacts)],
          [text.lost, text.soFar(found.lost)],
        ] as [string, string][])
      : ([[text.records, text.notAnalysed]] as [string, string][])),
  ];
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
      {found.analysed > 1 && <p>{text.repeated}</p>}
      {step !== null && (
        <>
          <p>{text.steps[step].why}</p>
          <button
            type="button"
            className="primary"
            onClick={() => {
              go(WHERE[step]);
            }}
          >
            {text.steps[step].do}
          </button>
        </>
      )}
    </section>
  );
}
