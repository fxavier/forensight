import { Fragment, type ReactNode, type Ref, type SubmitEvent, useEffect, useEffectEvent, useId, useRef, useState } from "react";

import { useMarks } from "./bookmark";
import { takeValues } from "./form";
import type { ArtifactCounts, ArtifactView, ImportView, JobView, SearchInput, SearchView } from "./generated";
import { Inspector } from "./inspector";
import { type Ask, useNavigation } from "./menu";
import { messages } from "./messages";
import { totals } from "./overview";
import { KIND_ICON, KINDS, Records } from "./records";
import type { Run } from "./run";
import { Empty, Icon, type IconName, Workbench } from "./ui";

const text = messages.search;

/** O primeiro instante de um dia neste computador, ou de `after` dias depois. `NaN` se não é uma data. */
function startOf(day: string, after: number): number | null {
  if (day === "") return null;
  const date = new Date(`${day}T00:00:00`);
  date.setDate(date.getDate() + after);
  return date.getTime();
}

const counted = ({ total, lostTotal }: SearchView, lost: boolean) => (lost ? lostTotal : total);

/** O que se escolhe à esquerda. Os filtros são o resto. */
type Category = Pick<SearchInput, "kind" | "lost" | "marked">;
/** Tudo o que tem data, da mais recente para a mais antiga. */
const TIMELINE: Category = { kind: null, lost: false, marked: false };
/** Os marcados são uma só, com os que estão na base e os outros. */
const same = (one: Category, other: Category) =>
  one.marked || other.marked ? one.marked === other.marked : one.kind === other.kind && one.lost === other.lost;

/** Os pedidos já feitos, pelo próprio objeto: o ecrã pode voltar a montar-se, e nenhum se repete. */
const taken = new WeakSet<Ask>();

type Values = Partial<Record<"text" | "person" | "from" | "to" | "application" | "import", string>>;

const fieldsOf = (form: HTMLFormElement) => [
  ...form.querySelectorAll<HTMLInputElement | HTMLSelectElement>("input, select"),
];

/** Escreve nos filtros. O que falta fica vazio. */
function fill(form: HTMLFormElement, values: Values) {
  for (const field of fieldsOf(form)) {
    field.value = values[field.name as keyof Values] ?? "";
  }
}

/** O que está escrito nos filtros, ou porque não se pode procurar com isso. */
function read(form: HTMLFormElement, caseId: string, category: Category): SearchInput | string {
  const fields = fieldsOf(form);
  // Uma data a meio chega como vazia, e seria como não a ter escrito.
  if (fields.some((field) => field.validity.badInput)) return messages.badInput;
  const values = takeValues(fields);
  const value = (name: keyof Values) => values.get(name) ?? "";
  const [fromMs, untilMs] = [startOf(value("from"), 0), startOf(value("to"), 1)];
  if (Number.isNaN(fromMs) || Number.isNaN(untilMs)) return text.badDate;
  if (fromMs !== null && untilMs !== null && fromMs >= untilMs) return text.badPeriod;
  return {
    caseId,
    text: value("text"),
    person: value("person"),
    fromMs,
    untilMs,
    application: value("application") || null,
    sessionId: value("import") || null,
    kind: category.kind,
    lost: category.lost,
    marked: category.marked,
    skip: 0,
  };
}

interface Option {
  id: string;
  label: string;
}

/** Um filtro. A explicação dele está recolhida, por baixo da barra. */
function Filter(props: {
  name: keyof Values;
  label: string;
  hint: string;
  type?: "date";
  /** Se só se pode escolher. */
  options?: Option[];
}) {
  const id = useId();
  const { name, options } = props;
  const same = { id, name, "aria-describedby": props.hint };
  return (
    <div className={`field ${name}`}>
      <label htmlFor={id}>{props.label}</label>
      {options ? (
        <select {...same}>
          <option value="">{text.all}</option>
          {options.map((option) => (
            <option key={option.id} value={option.id}>
              {option.label}
            </option>
          ))}
        </select>
      ) : (
        <input {...same} type={props.type ?? "text"} autoComplete="off" autoCapitalize="none" spellCheck={false} />
      )}
    </div>
  );
}

const APPLICATIONS = Object.entries(text.applications).map(([id, label]) => ({ id, label }));

/** Os filtros, numa barra. */
function Filters({ ref, imports, busy, onSearch, onClear }: {
  ref: Ref<HTMLFormElement>;
  imports: Option[];
  busy: boolean;
  onSearch: () => void;
  onClear: () => void;
}) {
  const id = useId();
  const hint = (key: string) => `${id}-${key}`;
  const hints: [string, string, ReactNode][] = [
    ["text", text.text, text.textHint],
    ["person", text.person, text.personHint],
    ["period", `${text.from}, ${text.to}`, text.periodHint],
    ["application", text.application, text.applicationHint],
    ["import", text.import, text.importHint],
  ];
  return (
    <form
      ref={ref}
      className="filters"
      aria-label={text.title}
      noValidate
      onSubmit={(event: SubmitEvent<HTMLFormElement>) => {
        event.preventDefault();
        onSearch();
      }}
    >
      <Filter name="text" label={text.text} hint={hint("text")} />
      <Filter name="person" label={text.person} hint={hint("person")} />
      <Filter name="from" label={text.from} hint={hint("period")} type="date" />
      <Filter name="to" label={text.to} hint={hint("period")} type="date" />
      <Filter name="application" label={text.application} hint={hint("application")} options={APPLICATIONS} />
      <Filter name="import" label={text.import} hint={hint("import")} options={imports} />
      <div className="do">
        {/* `aria-disabled` e não `disabled`: o botão não perde o foco durante a espera. */}
        <button type="submit" aria-disabled={busy}>
          {text.submit}
        </button>
        <button type="button" onClick={onClear}>
          {text.clear}
        </button>
      </div>
      <details>
        <summary>{text.filters}</summary>
        <p>{text.hint}</p>
        <dl>
          {hints.map(([key, name, about]) => (
            <div key={key}>
              <dt>{name}</dt>
              <dd id={hint(key)}>{about}</dd>
            </div>
          ))}
        </dl>
      </details>
    </form>
  );
}

/**
 * Quantos registos deste tipo encontraram as análises que contam. É a regra do resumo do caso: `messages` leva o que
 * se quer somar, e `members`, que o resumo não soma, diz se a análise encontrou alguma coisa.
 */
function count(imports: ImportView[], jobs: JobView[], pick: (counts: ArtifactCounts) => number): number {
  const only = jobs.map((job) => ({
    ...job,
    artifacts: {
      messages: pick(job.artifacts),
      lostMessages: 0,
      calls: 0,
      lostCalls: 0,
      contacts: 0,
      lostContacts: 0,
      members: Object.values(job.artifacts).reduce((sum, one) => sum + one, 0),
      lostMembers: 0,
    },
  }));
  return totals(imports, only).messages;
}

/** O que há, por tipo. O recuperado está à parte, e o que é de quem examina também. */
function Categories(props: {
  imports: ImportView[];
  jobs: JobView[];
  chosen: Category | null;
  onChoose: (category: Category) => void;
}) {
  const id = useId();
  const entry = (category: Category, icon: IconName, label: string, pick?: (counts: ArtifactCounts) => number) => (
    <li key={label}>
      <button
        type="button"
        aria-current={props.chosen !== null && same(props.chosen, category) ? "true" : undefined}
        onClick={() => {
          props.onChoose(category);
        }}
      >
        <Icon name={icon} />
        <span className="name">{label}</span>
        {pick && <span className="count">{text.count(count(props.imports, props.jobs, pick))}</span>}
      </button>
    </li>
  );
  const { artifactCount, kinds } = messages.analysis;
  return (
    <div className="side">
      {[false, true].map((lost) => (
        <Fragment key={String(lost)}>
          <h6 id={`${id}-${String(lost)}`}>
            {lost && <Icon name="lost" />}
            {lost ? text.lost : text.inBase}
          </h6>
          <ul className="list" aria-labelledby={`${id}-${String(lost)}`}>
            {entry({ kind: null, lost, marked: false }, "summary", text.talks, (counts) =>
              artifactCount(counts, "MESSAGE", lost) + artifactCount(counts, "CALL", lost),
            )}
            {KINDS.map((kind) =>
              entry({ kind, lost, marked: false }, KIND_ICON[kind], kinds[kind], (counts) =>
                artifactCount(counts, kind, lost),
              ),
            )}
          </ul>
        </Fragment>
      ))}
      <h6 id={`${id}-marks`}>{text.byPeople}</h6>
      <ul className="list" aria-labelledby={`${id}-marks`}>
        {entry({ kind: null, lost: false, marked: true }, "flag", text.marked)}
      </ul>
      <details>
        <summary>{text.aboutCounts}</summary>
        <p>{text.counts}</p>
        <p>{text.kindHint}</p>
        <p>{text.marksHint}</p>
      </details>
    </div>
  );
}

interface Shown {
  asked: SearchInput;
  view: SearchView;
  marks: number;
  /** Muda a cada pesquisa, e não com cada página dela. */
  turn: number;
  /** Se quem a pediu quer ir para os resultados. */
  follow: boolean;
}

/** O que ficou de fora, ou pode faltar. */
function Gaps({ view }: { view: SearchView }) {
  const lists = [
    { hint: text.partial, paths: view.partial },
    { hint: text.gaps, paths: view.gaps },
  ];
  return (
    <>
      {lists.map(
        ({ hint, paths }) =>
          paths.length > 0 && (
            <div role="alert" className="caution" key={hint}>
              {hint}
              <details>
                <summary>{text.basesOf(paths.length)}</summary>
                <ul>
                  {paths.map((path, index) => (
                    <li key={index} className="free">
                      {path}
                    </li>
                  ))}
                </ul>
              </details>
            </div>
          ),
      )}
      {view.anonymous > 0 && <p role="alert" className="caution">{text.anonymous(view.anonymous)}</p>}
      {view.unread > 0 && <p role="alert" className="caution">{text.unread(view.unread)}</p>}
      {view.undated > 0 && <p role="alert" className="caution">{text.undated(view.undated)}</p>}
      {view.repeated > 0 && <p>{text.repeated(view.repeated)}</p>}
    </>
  );
}

/** Procura em todas as análises do caso. Sem nada escrito, é a cronologia. */
export function SearchPanel({ caseId, imports, jobs, run }: {
  caseId: string;
  imports: ImportView[];
  jobs: JobView[];
  run: Run;
}) {
  const marks = useMarks();
  const { place, asked: wanted } = useNavigation();
  const form = useRef<HTMLFormElement>(null);
  const heading = useRef<HTMLHeadingElement>(null);
  const started = useRef(false);
  const [shown, setShown] = useState<Shown | null>(null);
  const [chosen, setChosen] = useState<ArtifactView | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);

  const ask = async (asked: SearchInput, before: SearchView | null, follow = true) => {
    let changed = false as boolean;
    const failure = await run(
      "search_artifacts",
      { ...asked, skip: before?.found.length ?? 0 },
      (view) => {
        // Acabou uma análise entretanto: esta página já não é a que se segue às outras.
        changed =
          before !== null && (view.total !== before.total || view.lostTotal !== before.lostTotal);
        if (changed) return;
        if (before === null) setChosen(view.found[0]?.artifact ?? null);
        setShown((last) => ({
          asked,
          marks,
          view: { ...view, found: [...(before?.found ?? []), ...view.found] },
          turn: (last?.turn ?? 0) + (before === null ? 1 : 0),
          follow,
        }));
      },
    );
    return changed ? text.changed : failure;
  };
  const execute = async (work: () => Promise<string | null>) => {
    if (busy) return;
    setBusy(true);
    setError(await work());
    setBusy(false);
  };
  const search = (category: Category, follow: boolean) => {
    if (form.current === null) return;
    const asked = read(form.current, caseId, category);
    if (typeof asked === "string") setError(asked);
    // Uma de cada vez: a resposta de outra não pode ficar no lugar desta.
    else if (busy) setError(text.busy);
    else void execute(() => ask(asked, null, follow));
  };

  const here = place === "search";
  /** O que se pediu noutro sítio, uma só vez, ou a cronologia da primeira vez que se entra. */
  const arrive = useEffectEvent(() => {
    if (form.current === null) return;
    if (wanted !== null && wanted.caseId === caseId && !taken.has(wanted)) {
      taken.add(wanted);
      started.current = true;
      const { kind = null, lost = false, marked = false } = wanted;
      fill(form.current, { text: wanted.text });
      search({ kind, lost, marked }, true);
    } else if (!started.current) {
      started.current = true;
      search(TIMELINE, false);
    }
  });
  useEffect(() => {
    // Com outra a meio, espera que acabe.
    if (here && !busy) arrive();
  }, [here, busy, wanted]);

  const turn = shown?.turn;
  const follow = shown?.follow ?? false;
  useEffect(() => {
    // Outra pesquisa vê-se do princípio, onde se diz o que é e o que lhe falta.
    const pane = heading.current?.closest(".pane");
    if (pane) pane.scrollTop = 0;
    if (turn !== undefined && follow) heading.current?.focus();
  }, [turn, follow]);

  const sources = imports
    .filter((item) => item.voided === null && item.acquired > 0)
    .map((item) => ({
      id: item.sessionId,
      label: messages.evidence.title(item.sourceDescription, item.createdAt),
    }));
  const origins = new Map(shown?.view.found.map((one) => [one.artifact.id, one]));
  const total = shown ? counted(shown.view, shown.asked.lost) : 0;
  return (
    <>
      <Filters
        ref={form}
        imports={sources}
        busy={busy}
        onSearch={() => {
          search(shown?.asked ?? TIMELINE, true);
        }}
        onClear={() => {
          if (form.current) fill(form.current, {});
          search(shown?.asked ?? TIMELINE, false);
        }}
      />
      {error !== null && <p role="alert">{error}</p>}
      <Workbench
        left={{
          label: text.categories,
          children: (
            <Categories
              imports={imports}
              jobs={jobs}
              chosen={shown?.asked ?? null}
              onChoose={(category) => {
                search(category, false);
              }}
            />
          ),
        }}
        right={{
          label: messages.analysis.detail,
          children: <Inspector item={chosen} found={chosen ? origins.get(chosen.id) : undefined} />,
        }}
      >
        {shown === null ? (
          <Empty icon="search">
            <p role="status">{busy ? messages.working : text.none}</p>
          </Empty>
        ) : (
          <>
            <div className="pad" aria-busy={busy}>
              <div className="found">
                <h6 tabIndex={-1} ref={heading} role="status">
                  {text.found(shown.asked.lost, total)}
                </h6>
                <span className="free">
                  {text.criteria(
                    shown.asked,
                    sources.find(({ id }) => id === shown.asked.sessionId)?.label,
                  )}
                </span>
                <button
                  type="button"
                  className="plain"
                  onClick={() => {
                    const asked = { ...shown.asked, lost: !shown.asked.lost };
                    void execute(() => ask(asked, null));
                  }}
                >
                  {text.other(!shown.asked.lost, counted(shown.view, !shown.asked.lost))}
                </button>
              </div>
              <Gaps view={shown.view} />
              {shown.asked.lost && total > 0 && <p>{messages.analysis.lostArtifactsHint}</p>}
            </div>
            {shown.view.found.length > 0 ? (
              <Records
                kind={shown.asked.kind}
                label={text.results}
                found={shown.view.found.map((one) => one.artifact)}
                origins={origins}
                chosen={chosen?.id ?? null}
                onChoose={setChosen}
                left={total - shown.view.found.length}
                onMore={() => {
                  void execute(async () => {
                    // A página seguinte já não começa onde esta acaba.
                    if (shown.asked.marked && shown.marks !== marks)
                      return (await ask(shown.asked, null)) ?? text.marksChanged;
                    return ask(shown.asked, shown.view);
                  });
                }}
              />
            ) : (
              <Empty icon="search">
                <p>{text.none}</p>
                {shown.asked.text.trim() !== "" && <p>{text.tryPerson}</p>}
              </Empty>
            )}
          </>
        )}
      </Workbench>
    </>
  );
}
