import { Fragment, type ReactNode, type Ref, type SubmitEvent, useEffect, useEffectEvent, useId, useRef, useState } from "react";

import { useMarks } from "./bookmark";
import { takeValues } from "./form";
import { FileInspector } from "./found";
import type {
  ArtifactCounts,
  FoundView,
  ImportView,
  Included,
  JobView,
  SearchedFilesView,
  SearchInput,
  SearchView,
} from "./generated";
import { Inspector } from "./inspector";
import { type Ask, useNavigation } from "./menu";
import { messages } from "./messages";
import { totals } from "./overview";
import { isFile, KIND_ICON, KINDS, type Listed, listedId, Records, recordsOf } from "./records";
import type { Run } from "./run";
import { Empty, Facts, Icon, type IconName, Workbench } from "./ui";

const text = messages.search;
const own = text.files;
const documents = messages.evidence.documents;

/** O primeiro instante de um dia neste computador, ou de `after` dias depois. `NaN` se não é uma data. */
function startOf(day: string, after: number): number | null {
  if (day === "") return null;
  const date = new Date(`${day}T00:00:00`);
  date.setDate(date.getDate() + after);
  return date.getTime();
}

const counted = ({ total, lostTotal }: SearchView, lost: boolean) => (lost ? lostTotal : total);
/** O que há para mostrar. Um ficheiro nunca é dos que já não estão na base. */
const listed = (view: SearchView, lost: boolean) => counted(view, lost) + (lost ? 0 : (view.files?.total ?? 0));

/** Se se procurou nos registos, e no que mais. Sem dizer nada, é só neles. */
const includes = ({ include }: Pick<SearchInput, "include">, what: Included) =>
  include?.includes(what) ?? what === "RECORDS";

/** O que se escolhe à esquerda. Os filtros são o resto. */
type Category = Pick<SearchInput, "kind" | "lost" | "marked" | "include">;
/** Tudo o que tem data, da mais recente para a mais antiga. */
const TIMELINE: Category = { kind: null, lost: false, marked: false };
const MARKED: Category = { kind: null, lost: false, marked: true, include: ["RECORDS", "FILES"] };
const listOf = (what: Included): Category => ({ kind: null, lost: false, marked: false, include: [what] });
/** Os marcados são uma só, com os que estão na base e os outros. O que se junta à cronologia não a muda. */
const same = (one: Category, other: Category) => {
  if (one.marked || other.marked) return one.marked === other.marked;
  if (!includes(one, "RECORDS") || !includes(other, "RECORDS")) return one.include?.[0] === other.include?.[0];
  return one.kind === other.kind && one.lost === other.lost;
};

/** Os pedidos já feitos, pelo próprio objeto: o ecrã pode voltar a montar-se, e nenhum se repete. */
const taken = new WeakSet<Ask>();

type Values = Partial<Record<"text" | "person" | "from" | "to" | "application" | "import", string>>;

export const fieldsOf = (form: HTMLFormElement) => [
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
    ...(category.include && { include: category.include }),
    skip: 0,
  };
}

interface Option {
  id: string;
  label: string;
}

/** Um filtro. A explicação dele está recolhida, por baixo da barra. */
export function Filter(props: {
  name: string;
  label: string;
  hint: string;
  type?: "date";
  /** O que tem escrito quando aparece. */
  value?: string;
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
        <select {...same} defaultValue={props.value}>
          <option value="">{text.all}</option>
          {options.map((option) => (
            <option key={option.id} value={option.id}>
              {option.label}
            </option>
          ))}
        </select>
      ) : (
        <input
          {...same}
          type={props.type ?? "text"}
          defaultValue={props.value}
          autoComplete="off"
          autoCapitalize="none"
          spellCheck={false}
        />
      )}
    </div>
  );
}

export const APPLICATIONS = Object.entries(text.applications).map(([id, label]) => ({ id, label }));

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

/** O que há, por tipo. O recuperado está à parte, e o que é de quem examina também. */
function Categories(props: {
  imports: ImportView[];
  jobs: JobView[];
  chosen: Category | null;
  onChoose: (category: Category) => void;
}) {
  const id = useId();
  const { sum } = totals(props.imports, props.jobs);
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
        {pick && <span className="count">{text.count(sum(pick))}</span>}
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
      <h6 id={`${id}-files`}>{own.title}</h6>
      <ul className="list" aria-labelledby={`${id}-files`}>
        {entry(listOf("FILES"), "file", own.lists.FILES)}
        {entry(listOf("IMAGES"), "image", own.lists.IMAGES)}
        {entry(listOf("IMAGES_WITHOUT_ZONE"), "image", own.lists.IMAGES_WITHOUT_ZONE)}
      </ul>
      <h6 id={`${id}-marks`}>{text.byPeople}</h6>
      <ul className="list" aria-labelledby={`${id}-marks`}>
        {entry(MARKED, "flag", text.marked)}
      </ul>
      <details>
        <summary>{text.aboutCounts}</summary>
        <p>{text.counts}</p>
        <p>{text.kindHint}</p>
        <p>{own.hint}</p>
        <p>{text.marksHint}</p>
      </details>
    </div>
  );
}

const itemOf = (found: FoundView): Listed => (found.type === "RECORD" ? found.artifact : found);

interface Shown {
  asked: SearchInput;
  view: SearchView;
  marks: number;
  /** Muda a cada pesquisa, e não com cada página dela. */
  turn: number;
  /** Se quem a pediu quer ir para os resultados. */
  follow: boolean;
}

/** As importações em que se pode procurar. */
export const sourcesOf = (imports: ImportView[]): Option[] =>
  imports
    .filter((item) => item.voided === null && item.acquired > 0)
    .map((item) => ({
      id: item.sessionId,
      label: messages.evidence.title(item.sourceDescription, item.createdAt),
    }));

const originOf = (sources: Option[], sessionId: string) =>
  sources.find(({ id }) => id === sessionId)?.label ?? sessionId;

/** As bases que não se leram todas, e as análises que não contaram. */
export function Gaps({ view }: { view: Pick<SearchView, "partial" | "gaps" | "repeated"> }) {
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
      {view.repeated > 0 && <p>{text.repeated(view.repeated)}</p>}
    </>
  );
}

/** O texto em que não se procurou, por motivo. O que é zero não se mostra. */
function Unsearched({ files }: { files: SearchedFilesView }) {
  const { documents: found } = files;
  if (found === null) return null;
  const reasons = (
    [
      [own.unidentified, files.unidentified],
      // As que já se tentaram também estão em `pending`.
      [own.unreadable, files.unreadable + found.unreadable],
      [documents.pending, found.pending - found.unreadable],
      [documents.empty, found.empty],
      [documents.encrypted, found.encrypted],
      [documents.cut, found.cut],
      [documents.damaged, found.damaged],
      [documents.pdf, found.pdf],
      [documents.unsupported, found.unsupported],
      [documents.archives, found.archives],
      [documents.unrecognised, found.unrecognised],
      [own.structured, found.structured],
      [own.listed, found.listed],
    ] as const
  ).filter(([, count]) => count > 0);
  if (reasons.length === 0) return null;
  return (
    <div role="alert" className="caution">
      {own.missing}
      <details>
        <summary>{own.why}</summary>
        <Facts facts={reasons.map(([name, count]) => [name, documents.count(count)])} />
      </details>
    </div>
  );
}

/** O que ficou de fora das imagens e dos ficheiros. */
function FilesLeftOut({ asked, view, onList }: {
  asked: SearchInput;
  view: SearchView;
  onList: (what: Included) => void;
}) {
  const { files } = view;
  if (files === null) {
    // Os marcados sabem-se todos: só de uma pessoa ou de uma aplicação é que não.
    if (asked.include?.some((one) => one !== "RECORDS")) return <p role="alert" className="caution">{own.notTheirs}</p>;
    return asked.text.trim() !== "" && asked.kind === null && !asked.lost && <p>{own.notHere}</p>;
  }
  const unplaced = files.withoutZone > 0 && !includes(asked, "IMAGES_WITHOUT_ZONE");
  const images = includes(asked, "IMAGES") || includes(asked, "IMAGES_WITHOUT_ZONE");
  const lines = [
    files.withoutDate > 0 && own.noDates(files.withoutDate),
    files.imagesUnread > 0 && own.unread(files.imagesUnread),
    files.imagesUnsupported > 0 && own.unsupportedImages(files.imagesUnsupported),
    images && files.unidentified > 0 && own.maybeImages(files.unidentified),
    images && files.unreadable > 0 && own.maybeImagesUnreadable(files.unreadable),
  ].filter((line) => line !== false);
  return (
    <>
      {(unplaced || lines.length > 0) && (
        <div role="alert" className="caution">
          {unplaced && (
            <p>
              {own.noZones(files.withoutZone)}{" "}
              <button
                type="button"
                className="plain"
                onClick={() => {
                  onList("IMAGES_WITHOUT_ZONE");
                }}
              >
                {own.seeNoZones}
              </button>
            </p>
          )}
          {lines.map((line) => (
            <p key={line}>{line}</p>
          ))}
        </div>
      )}
      <Unsearched files={files} />
    </>
  );
}

/** O que ficou de fora desta pesquisa. */
function LeftOut({ view }: { view: SearchView }) {
  return (
    <>
      {view.anonymous > 0 && <p role="alert" className="caution">{text.anonymous(view.anonymous)}</p>}
      {view.unread > 0 && <p role="alert" className="caution">{text.unread(view.unread)}</p>}
      {view.undated > 0 && (
        <p role="alert" className="caution">
          {(view.files === null ? text : own).undated(view.undated)}
        </p>
      )}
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
  const [chosen, setChosen] = useState<Listed | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);

  const ask = async (asked: SearchInput, before: SearchView | null, follow = true) => {
    let changed = false as boolean;
    const failure = await run(
      "search_artifacts",
      { ...asked, skip: before?.found.length ?? 0 },
      (view) => {
        // Acabou uma análise entretanto: esta página já não é a que se segue às outras. Com os mesmos totais, a ordem
        // dos ficheiros também pode ser outra.
        changed =
          before !== null &&
          (view.total !== before.total ||
            view.lostTotal !== before.lostTotal ||
            view.files?.total !== before.files?.total ||
            view.revision !== before.revision);
        if (changed) return;
        if (before === null) setChosen(view.found[0] ? itemOf(view.found[0]) : null);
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

  const sources = sourcesOf(imports);
  const origins = new Map(recordsOf(shown?.view.found ?? []).map((one) => [one.artifact.id, one]));
  const total = shown ? listed(shown.view, shown.asked.lost) : 0;
  const records = shown !== null && includes(shown.asked, "RECORDS");
  /** Junta à cronologia, ou tira-lhe, as imagens ou os ficheiros. */
  const join = (asked: SearchInput, what: Included) => {
    const others: Included[] = ["IMAGES", "FILES"];
    const wanted = others.filter((one) => includes(asked, one) !== (one === what));
    void execute(() => ask({ ...asked, include: ["RECORDS", ...wanted] }, null));
  };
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
          children:
            chosen !== null && isFile(chosen) ? (
              <FileInspector
                key={listedId(chosen)}
                caseId={caseId}
                found={chosen}
                origin={originOf(sources, chosen.file.sessionId)}
                run={run}
              />
            ) : (
              <Inspector item={chosen} found={chosen ? origins.get(chosen.id) : undefined} />
            ),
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
                <h6 tabIndex={-1} ref={heading}>
                  <span role="status">
                    {[
                      records && text.found(shown.asked.lost, counted(shown.view, shown.asked.lost)),
                      !shown.asked.lost && shown.view.files && own.found(shown.view.files.total),
                    ]
                      .filter(Boolean)
                      .join("; ") || own.notSearched}
                  </span>
                </h6>
                <span className="free">
                  {text.criteria(
                    shown.asked,
                    sources.find(({ id }) => id === shown.asked.sessionId)?.label,
                  )}
                </span>
                {records && (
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
                )}
              </div>
              {records && shown.asked.kind === null && !shown.asked.marked && !shown.asked.lost && (
                <div className="actions" role="group" aria-label={own.join}>
                  {own.join}:
                  {(["IMAGES", "FILES"] as const).map((what) => (
                    <button
                      key={what}
                      type="button"
                      aria-pressed={includes(shown.asked, what)}
                      onClick={() => {
                        join(shown.asked, what);
                      }}
                    >
                      {what === "IMAGES" ? own.images : own.files}
                    </button>
                  ))}
                </div>
              )}
              <FilesLeftOut
                asked={shown.asked}
                view={shown.view}
                onList={(what) => {
                  void execute(() => ask({ ...shown.asked, ...listOf(what) }, null));
                }}
              />
              <LeftOut view={shown.view} />
              <Gaps view={shown.view} />
              {shown.asked.lost && total > 0 && <p>{messages.analysis.lostArtifactsHint}</p>}
            </div>
            {shown.view.found.length > 0 ? (
              <Records
                kind={shown.asked.kind}
                label={text.results}
                found={shown.view.found.map(itemOf)}
                origins={origins}
                chosen={chosen && listedId(chosen)}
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
                <p>{records ? text.none : shown.view.files ? own.none : own.removeFilters}</p>
                {records && shown.asked.text.trim() !== "" && <p>{text.tryPerson}</p>}
              </Empty>
            )}
          </>
        )}
      </Workbench>
    </>
  );
}
