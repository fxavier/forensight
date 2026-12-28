import { type ReactNode, type SubmitEvent, useId, useRef, useState } from "react";

import { takeValues } from "./form";
import type { CountsView, DayView, ImportView, LinksInput, LinksView } from "./generated";
import { messages } from "./messages";
import { moveFocus } from "./records";
import type { Run } from "./run";
import { APPLICATIONS, fieldsOf, Filter, Gaps, sourcesOf } from "./search";

const text = messages.when;

export const DAY = 86_400_000;
export const sumOf = ({ messages, calls }: CountsView) => messages + calls;
export type Scope = Pick<LinksInput, "sessionId" | "application" | "fromMs" | "untilMs">;
export const EVERYTHING: Scope = { sessionId: null, application: null, fromMs: null, untilMs: null };

/** O dia em UTC, como o escreve um campo de data. */
const dayField = (ms: number) => new Date(ms).toISOString().slice(0, 10);

/** O período, a aplicação e a importação. Os dias são em UTC, como os das contagens. */
export function ScopeForm(props: {
  title: string;
  imports: ImportView[];
  /** O que está à vista: muda o que está escrito quando se escolhe um mês no gráfico. */
  scope: Scope;
  busy: boolean;
  onScope: (scope: Scope) => void;
  onError: (error: string) => void;
}) {
  const id = useId();
  const { scope, onError, onScope } = props;
  return (
    <form
      className="filters scope"
      aria-label={props.title}
      noValidate
      onSubmit={(event: SubmitEvent<HTMLFormElement>) => {
        event.preventDefault();
        const fields = fieldsOf(event.currentTarget);
        if (fields.some((field) => field.validity.badInput)) {
          onError(messages.badInput);
          return;
        }
        const values = takeValues(fields);
        const day = (name: string, after: number) => {
          const value = values.get(name) ?? "";
          return value === "" ? null : Date.parse(`${value}T00:00:00Z`) + after;
        };
        const [fromMs, untilMs] = [day("from", 0), day("to", DAY)];
        if (Number.isNaN(fromMs) || Number.isNaN(untilMs)) onError(messages.search.badDate);
        else if (fromMs !== null && untilMs !== null && fromMs >= untilMs) onError(messages.search.badPeriod);
        else
          onScope({
            fromMs,
            untilMs,
            application: values.get("application") || null,
            sessionId: values.get("import") || null,
          });
      }}
    >
      {/* A chave: o que se escreve não se perde, a não ser que o gráfico mude o período. */}
      <Filter
        key={`from ${String(scope.fromMs)}`}
        name="from"
        label={messages.search.from}
        hint={id}
        type="date"
        value={scope.fromMs === null ? "" : dayField(scope.fromMs)}
      />
      <Filter
        key={`to ${String(scope.untilMs)}`}
        name="to"
        label={messages.search.to}
        hint={id}
        type="date"
        value={scope.untilMs === null ? "" : dayField(scope.untilMs - DAY)}
      />
      <Filter name="application" label={messages.search.application} hint={id} options={APPLICATIONS} />
      <Filter name="import" label={messages.search.import} hint={id} options={sourcesOf(props.imports)} />
      <div className="do">
        <button type="submit" aria-disabled={props.busy}>
          {text.submit}
        </button>
        <button
          type="button"
          onClick={(event) => {
            event.currentTarget.form?.reset();
            for (const field of event.currentTarget.form ? fieldsOf(event.currentTarget.form) : []) field.value = "";
            onScope(EVERYTHING);
          }}
        >
          {messages.search.clear}
        </button>
      </div>
      <p id={id} className="aside">
        {text.utcHint}
      </p>
    </form>
  );
}

/** As contagens que se pediram; `use` diz se não servem, e porquê. Uma de cada vez: a resposta de outra não pode ficar no lugar desta. */
export function useLinks(caseId: string, run: Run) {
  const [shown, setShown] = useState<{ scope: Scope; view: LinksView } | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const doing = useRef(false);
  const load = async (input: Omit<LinksInput, "caseId">, use: (view: LinksView) => string | undefined) => {
    if (doing.current) {
      setError(messages.search.busy);
      return;
    }
    doing.current = true;
    setBusy(true);
    let said: string | undefined;
    const failure = await run("list_links", { caseId, ...input }, (view) => {
      said = use(view);
    });
    setError(failure ?? said ?? null);
    doing.current = false;
    setBusy(false);
  };
  return { shown, setShown, error, setError, busy, load };
}

/** O que não contou, ou contou a mais. */
export function Doubts({ view, scope, onLost }: { view: LinksView; scope: Scope; onLost: () => void }) {
  return (
    <>
      <Gaps view={view} />
      {view.copies > 0 && (
        <p role="alert" className="caution">
          {text.copies(view.copies)}
        </p>
      )}
      {view.lostTotal > 0 && (
        <p>
          {text.lost(view.lostTotal)}{" "}
          <button type="button" className="plain" onClick={onLost}>
            {text.seeLost}
          </button>
        </p>
      )}
      {view.undated > 0 && <p>{text.undated(view.undated, scope.fromMs !== null || scope.untilMs !== null)}</p>}
    </>
  );
}

/** Uma coluna: um dia, um mês, um ano ou uma hora. */
export interface Column {
  label: string;
  /** O que cabe por baixo dela. */
  tick: string;
  counts: CountsView;
}

/** O primeiro número redondo acima deste. */
export function roundUp(value: number): number {
  const power = 10 ** Math.floor(Math.log10(Math.max(1, value)));
  return ([1, 2, 5, 10].find((step) => step * power >= value) ?? 10) * power;
}

/** Mensagens e chamadas, empilhadas, por coluna. O mesmo está numa tabela, para quem não vê o desenho. */
export function Columns(props: {
  label: string;
  /** O que é cada coluna, na tabela. */
  of: string;
  columns: Column[];
  chosen?: number;
  /** Se as colunas se podem escolher. */
  onPick?: (index: number) => void;
  note?: ReactNode;
}) {
  const { columns, onPick, chosen } = props;
  const [at, setAt] = useState<number | null>(null);
  const top = roundUp(Math.max(1, ...columns.map(({ counts }) => sumOf(counts))));
  const every = Math.ceil(columns.length / 8);
  const seen = columns[at ?? chosen ?? -1];
  const height = (count: number) => ({ height: `${String((100 * count) / top)}%` });
  const entry = chosen !== undefined && chosen >= 0 ? chosen : 0;
  return (
    <figure className="chart">
      <figcaption>
        <strong>{props.label}</strong>
        <span className="key messages">{messages.analysis.kinds.MESSAGE}</span>
        <span className="key calls">{messages.analysis.kinds.CALL}</span>
        <span className="readout" aria-hidden="true">
          {seen && `${seen.label}: ${text.counted(seen.counts)}`}
        </span>
      </figcaption>
      <div className="plot">
        <span className="scale" aria-hidden="true">
          {messages.search.count(top)}
        </span>
        <div
          className="bars"
          role="group"
          aria-label={props.label}
          aria-hidden={onPick === undefined}
          onKeyDown={(event) => {
            moveFocus(event, "button", 7);
          }}
          onPointerLeave={() => {
            setAt(null);
          }}
        >
          {columns.map((column, index) => {
            const bars = (
              <>
                {column.counts.calls > 0 && <span className="part calls" style={height(column.counts.calls)} />}
                {column.counts.messages > 0 && (
                  <span className="part messages" style={height(column.counts.messages)} />
                )}
              </>
            );
            const look = () => {
              setAt(index);
            };
            return onPick ? (
              <button
                key={column.label}
                type="button"
                className="column"
                aria-pressed={index === chosen}
                aria-label={`${column.label}: ${text.counted(column.counts)}`}
                tabIndex={index === entry ? 0 : -1}
                onPointerEnter={look}
                onFocus={look}
                onClick={() => {
                  onPick(index);
                }}
              >
                {bars}
              </button>
            ) : (
              <span key={column.label} className="column" onPointerEnter={look}>
                {bars}
              </span>
            );
          })}
        </div>
        <div className="ticks" aria-hidden="true">
          {columns.map((column, index) => (
            <span key={column.label}>{index % every === 0 && column.tick}</span>
          ))}
        </div>
      </div>
      {props.note}
      <details>
        <summary>{text.asTable}</summary>
        <table>
          <thead>
            <tr>
              <th scope="col">{props.of}</th>
              <th scope="col" className="number">
                {messages.analysis.kinds.MESSAGE}
              </th>
              <th scope="col" className="number">
                {messages.analysis.kinds.CALL}
              </th>
            </tr>
          </thead>
          <tbody>
            {columns
              .filter(({ counts }) => sumOf(counts) > 0)
              .map((column) => (
                <tr key={column.label}>
                  <th scope="row">{column.label}</th>
                  <td className="number">{messages.search.count(column.counts.messages)}</td>
                  <td className="number">{messages.search.count(column.counts.calls)}</td>
                </tr>
              ))}
          </tbody>
        </table>
      </details>
    </figure>
  );
}

export type Unit = "day" | "month" | "year";
export interface Period extends Column {
  fromMs: number;
  untilMs: number;
}

/** O início do período em que está este instante, ou do que vem `after` depois. */
function startOf(unit: Unit, ms: number, after: number): number {
  const date = new Date(ms);
  // `Date.UTC` lê 0 a 99 como 1900 a 1999.
  const start = new Date(0);
  start.setUTCFullYear(
    date.getUTCFullYear() + (unit === "year" ? after : 0),
    unit === "year" ? 0 : date.getUTCMonth() + (unit === "month" ? after : 0),
    unit === "day" ? date.getUTCDate() + after : 1,
  );
  return start.getTime();
}

/** Mais colunas do que isto não se leem: junta-se por mês, e depois por ano. */
const MOST = 100;

/**
 * As colunas do gráfico. Um período sem nada também tem a sua, para um silêncio se ver; só não a tem se houver anos a
 * mais, o que só acontece com datas erradas.
 */
export function periodsOf(days: DayView[]): { unit: Unit; periods: Period[]; gaps: boolean } {
  const [first, last] = [days[0], days.at(-1)];
  if (!first || !last) return { unit: "day", periods: [], gaps: false };
  const span = last.day - first.day + 1;
  const unit: Unit = span <= MOST ? "day" : span <= MOST * 30 ? "month" : "year";
  const found = new Map<number, CountsView>();
  for (const { day, counts } of days) {
    const start = startOf(unit, day * DAY, 0);
    const before = found.get(start) ?? { messages: 0, calls: 0 };
    found.set(start, { messages: before.messages + counts.messages, calls: before.calls + counts.calls });
  }
  const gaps = span > MOST * 366;
  const starts: number[] = [];
  if (gaps) starts.push(...found.keys());
  else
    for (let at = startOf(unit, first.day * DAY, 0); at <= last.day * DAY; at = startOf(unit, at, 1)) starts.push(at);
  const periods = starts.map((fromMs) => ({
    fromMs,
    untilMs: startOf(unit, fromMs, 1),
    label: text.period(unit, fromMs),
    tick: text.tick(unit, fromMs),
    counts: found.get(fromMs) ?? { messages: 0, calls: 0 },
  }));
  return { unit, periods, gaps };
}

/** Das 24 horas do dia. */
export function Hours({ view }: { view: LinksView }) {
  return (
    <Columns
      label={text.hours}
      of={text.hour}
      columns={view.hours.map((counts, hour) => ({ label: text.hourOf(hour), tick: String(hour), counts }))}
      note={<p className="aside">{text.hoursHint}</p>}
    />
  );
}
