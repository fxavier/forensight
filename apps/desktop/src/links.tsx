import { type KeyboardEvent, useEffect, useRef, useState } from "react";

import type { ArtifactView, ImportView, LinkRef, LinksView, LinkView } from "./generated";
import { Inspector, Names } from "./inspector";
import { useNavigation } from "./menu";
import { messages } from "./messages";
import { Records } from "./records";
import type { Run } from "./run";
import { sourcesOf } from "./search";
import { Empty, Facts, Icon, Workbench } from "./ui";
import { useFirstVisit } from "./visit";
import { Columns, Doubts, EVERYTHING, Hours, periodsOf, type Scope, ScopeForm, sumOf, useLinks } from "./when";

const text = messages.links;

const keyOf = ({ sessionId, application, person, other }: LinkRef) =>
  JSON.stringify([sessionId, application, person, other]);

/** O nome de que não há dúvida e o número, que nunca falta. */
function titleOf(one: LinkView, address: string | null): string {
  if (address === null) return text.phone;
  const sure =
    one.group && address === one.link.other
      ? one.name
      : messages.analysis.sureNames(
          null,
          one.names.filter(({ number }) => number === address),
        );
  const known = messages.analysis.person(address);
  return sure === null ? known : `${sure} (${known})`;
}

/** Quem comunicou com quem. Escolhe-se uma linha com o rato, ou com as setas. */
function LinkTable(props: {
  links: LinkView[];
  total: number;
  chosen: string | null;
  /** Só com mais do que uma importação. */
  sources: Map<string, string> | null;
  onChoose: (key: string) => void;
}) {
  const { links, chosen, sources, onChoose } = props;
  const move = (event: KeyboardEvent<HTMLTableRowElement>, index: number) => {
    const to = {
      ArrowDown: index + 1,
      ArrowUp: index - 1,
      Home: 0,
      End: links.length - 1,
      Enter: index,
      " ": index,
    }[event.key];
    const one = to === undefined ? undefined : links[to];
    if (to === undefined) return;
    event.preventDefault();
    if (!one) return;
    onChoose(keyOf(one.link));
    const row = event.currentTarget.parentElement?.children[to];
    if (row instanceof HTMLElement) row.focus();
  };
  const entry = Math.max(
    0,
    links.findIndex(({ link }) => keyOf(link) === chosen),
  );
  return (
    <table role="grid" className="ties" aria-label={text.list(props.total)}>
      <thead>
        <tr>
          <th scope="col">{text.from}</th>
          <th scope="col">{text.with}</th>
          <th scope="col">{messages.search.application}</th>
          {sources && <th scope="col">{messages.search.import}</th>}
          <th scope="col" className="number">
            {messages.analysis.kinds.MESSAGE}
          </th>
          <th scope="col" className="number">
            {messages.analysis.kinds.CALL}
          </th>
          <th scope="col">{text.first}</th>
          <th scope="col">{text.last}</th>
        </tr>
      </thead>
      <tbody>
        {links.map((one, index) => {
          const key = keyOf(one.link);
          return (
            <tr
              key={key}
              aria-selected={key === chosen}
              tabIndex={index === entry ? 0 : -1}
              onClick={() => {
                onChoose(key);
              }}
              onKeyDown={(event) => {
                move(event, index);
              }}
            >
              <th scope="row" className="free">
                {titleOf(one, one.link.person)}
              </th>
              <td className="free">
                {one.group && <Icon name="group" />} {titleOf(one, one.link.other)}
              </td>
              <td>{text.application(one.link.application)}</td>
              {sources && <td className="free">{sources.get(one.link.sessionId) ?? ""}</td>}
              <td className="number">{messages.search.count(one.counts.messages)}</td>
              <td className="number">{messages.search.count(one.counts.calls)}</td>
              <td>{text.time(one.firstMs)}</td>
              <td>{text.time(one.lastMs)}</td>
            </tr>
          );
        })}
      </tbody>
    </table>
  );
}

/** As ligações que cabem no desenho. */
const DRAWN = 20;
const ROW = 30;
const WIDTH = 880;
const X = { people: 250, phones: 440, groups: 630 };

interface Dot {
  x: number;
  y: number;
  label: string;
}

/** Pessoas à esquerda, telefones ao meio, grupos à direita. A tabela diz o mesmo a quem não vê o desenho. */
function Drawing(props: {
  view: LinksView;
  sources: Map<string, string> | null;
  chosen: string | null;
  onChoose: (key: string) => void;
}) {
  const drawn = props.view.links.slice(0, DRAWN);
  const [people, phones, groups] = [new Map<string, string>(), new Map<string, string>(), new Map<string, string>()];
  for (const one of drawn) {
    const { sessionId, person, other } = one.link;
    if (person === null) phones.set(sessionId, props.sources?.get(sessionId) ?? text.phone);
    else if (!people.has(person)) people.set(person, titleOf(one, person));
    const side = one.group ? groups : people;
    // O nome pode só vir numa das ligações.
    if (!side.has(other) || side.get(other) === messages.analysis.person(other)) side.set(other, titleOf(one, other));
  }
  const height = Math.max(people.size, groups.size, phones.size * 2, 2) * ROW;
  const place = (all: Map<string, string>, x: number) =>
    new Map<string, Dot>(
      [...all].map(([key, label], index) => [key, { x, y: ((index + 0.5) * height) / all.size, label }]),
    );
  const dots = {
    people: place(people, X.people),
    phones: place(phones, X.phones),
    groups: place(groups, X.groups),
  };
  const most = Math.max(...drawn.map(({ counts }) => sumOf(counts)));
  const short = (label: string, size: number) => (label.length > size ? `${label.slice(0, size - 1)}…` : label);
  return (
    <figure className="drawing">
      <figcaption>
        <p>{text.drawn(drawn.length, props.view.total)}</p>
        <p className="aside">{text.drawingHint}</p>
      </figcaption>
      <svg viewBox={`0 0 ${String(WIDTH)} ${String(height)}`} role="img" aria-label={text.drawingLabel}>
        {drawn.map((one) => {
          const { sessionId, person, other } = one.link;
          const from = person === null ? dots.phones.get(sessionId) : dots.people.get(person);
          const to = (one.group ? dots.groups : dots.people).get(other);
          if (!from || !to) return null;
          const key = keyOf(one.link);
          const middle = (from.x + to.x) / 2;
          const path = `M${String(from.x)} ${String(from.y)}C${String(middle)} ${String(from.y)} ${String(middle)} ${String(to.y)} ${String(to.x)} ${String(to.y)}`;
          return (
            <g
              key={key}
              className={key === props.chosen ? "tie chosen" : "tie"}
              onClick={() => {
                props.onChoose(key);
              }}
            >
              <title>{`${titleOf(one, person)}, ${titleOf(one, other)}, ${text.application(one.link.application)}: ${messages.when.counted(one.counts)}`}</title>
              <path className="reach" d={path} />
              <path className="thread" d={path} strokeWidth={1.5 + 8.5 * Math.sqrt(sumOf(one.counts) / most)} />
            </g>
          );
        })}
        {[...dots.people.entries()].map(([key, { x, y, label }]) => (
          <g key={key}>
            <circle cx={x} cy={y} r={5} />
            <text x={x - 12} y={y} textAnchor="end">
              <title>{label}</title>
              {short(label, 36)}
            </text>
          </g>
        ))}
        {[...dots.phones.entries()].map(([key, { x, y, label }]) => (
          <g key={key}>
            <rect x={x - 6} y={y - 10} width={12} height={20} rx={2} />
            <text x={x} y={y + 24} textAnchor="middle">
              <title>{label}</title>
              {short(label, 28)}
            </text>
          </g>
        ))}
        {[...dots.groups.entries()].map(([key, { x, y, label }]) => (
          <g key={key}>
            <rect x={x - 5} y={y - 5} width={10} height={10} />
            <text x={x + 12} y={y} textAnchor="start">
              <title>{label}</title>
              {short(label, 36)}
            </text>
          </g>
        ))}
      </svg>
    </figure>
  );
}

/** O que contou e não está em nenhuma ligação. */
function Unlinked({ view }: { view: LinksView }) {
  return (
    <>
      {view.nobody > 0 && <p role="alert" className="caution">{text.nobody(view.nobody)}</p>}
      {view.noContact > 0 && <p>{text.noContact(view.noContact)}</p>}
    </>
  );
}

/** O que se sabe de uma ligação. */
function Detail({ one, source, busy, onProof }: {
  one: LinkView;
  source: string | undefined;
  busy: boolean;
  onProof: () => void;
}) {
  const unknown = sumOf(one.counts) - one.outgoing - one.incoming;
  return (
    <div className="inspector">
      <h5 className="free">
        {text.title(titleOf(one, one.link.person), titleOf(one, one.link.other))}
        <Names of={one} />
      </h5>
      <Facts
        facts={[
          [messages.search.application, text.application(one.link.application)],
          ...(source === undefined ? [] : ([[messages.search.import, source]] as [string, string][])),
          [messages.analysis.kinds.MESSAGE, messages.search.count(one.counts.messages)],
          [messages.analysis.kinds.CALL, messages.search.count(one.counts.calls)],
          [text.outgoing, messages.search.count(one.outgoing)],
          [text.incoming, messages.search.count(one.incoming)],
          ...(unknown > 0 ? ([[text.unknownWay, messages.search.count(unknown)]] as [string, string][]) : []),
          [text.first, text.time(one.firstMs)],
          [text.last, text.time(one.lastMs)],
        ]}
      />
      {one.link.person !== null && <p>{text.inGroup}</p>}
      <button type="button" className="primary" aria-disabled={busy} onClick={onProof}>
        {text.proof(sumOf(one.counts))}
      </button>
    </div>
  );
}

/** Quem comunicou com quem, em todo o caso, e os registos que o provam. */
export function LinksPanel({ caseId, imports, run }: { caseId: string; imports: ImportView[]; run: Run }) {
  const { look } = useNavigation();
  const { shown, setShown, error, setError, busy, load } = useLinks(caseId, run);
  const [drawing, setDrawing] = useState(false);
  const [chosen, setChosen] = useState<string | null>(null);
  const [proof, setProof] = useState<LinksView | null>(null);
  const [record, setRecord] = useState<ArtifactView | null>(null);
  const heading = useRef<HTMLHeadingElement>(null);
  const [turn, setTurn] = useState(0);
  useEffect(() => {
    if (turn > 0) heading.current?.focus();
  }, [turn]);

  const show = (scope: Scope) =>
    load({ ...scope, link: null, skip: 0 }, (view) => {
      setShown({ scope, view });
      setChosen(view.links[0] ? keyOf(view.links[0].link) : null);
      setProof(null);
      return undefined;
    });
  useFirstVisit("links", () => void show(EVERYTHING));
  const more = ({ scope, view }: { scope: Scope; view: LinksView }) =>
    load({ ...scope, link: null, skip: view.links.length }, (next) => {
      // Acabou uma análise entretanto: esta página já não é a que se segue às outras.
      if (next.total !== view.total || sumOf(next.counts) !== sumOf(view.counts)) return messages.search.changed;
      setShown({ scope, view: { ...next, links: [...view.links, ...next.links] } });
      return undefined;
    });
  const prove = (scope: Scope, link: LinkRef, before: LinksView | null) =>
    load({ ...scope, link, skip: before?.found.length ?? 0 }, (view) => {
      if (before !== null && sumOf(view.counts) !== sumOf(before.counts)) return messages.search.changed;
      setProof({ ...view, found: [...(before?.found ?? []), ...view.found] });
      if (before === null) {
        setRecord(view.found[0]?.artifact ?? null);
        setTurn((last) => last + 1);
      }
      return undefined;
    });

  const sources = sourcesOf(imports);
  const named = sources.length > 1 ? new Map(sources.map(({ id, label }) => [id, label])) : null;
  const one = shown?.view.links.find(({ link }) => keyOf(link) === chosen);
  const [proved] = proof?.links ?? [];
  const origins = new Map(proof?.found.map((found) => [found.artifact.id, found]));
  const lost = () => {
    look({ lost: true });
  };
  return (
    <>
      <ScopeForm
        title={text.scope}
        imports={imports}
        scope={shown?.scope ?? EVERYTHING}
        busy={busy}
        onScope={(scope) => void show(scope)}
        onError={setError}
      />
      {error !== null && <p role="alert">{error}</p>}
      <Workbench
        right={{
          label: messages.analysis.detail,
          children:
            proof && proved ? (
              <Inspector item={record} found={record ? origins.get(record.id) : undefined} />
            ) : one && shown ? (
              <Detail
                one={one}
                source={named?.get(one.link.sessionId)}
                busy={busy}
                onProof={() => void prove(shown.scope, one.link, null)}
              />
            ) : (
              <Empty icon="links">
                <p>{text.choose}</p>
              </Empty>
            ),
        }}
      >
        {shown === null || shown.view.links.length === 0 ? (
          <>
            {shown && (
              <div className="pad">
                <Doubts view={shown.view} scope={shown.scope} onLost={lost} />
                <Unlinked view={shown.view} />
              </div>
            )}
            <Empty icon="links">
              <p role="status">
                {busy ? messages.working : shown && sumOf(shown.view.counts) > 0 ? text.none : text.nothing}
              </p>
            </Empty>
          </>
        ) : proof && proved ? (
          <>
            <div className="pad" aria-busy={busy}>
              <button
                type="button"
                className="plain"
                onClick={() => {
                  setProof(null);
                  setTurn((last) => last + 1);
                }}
              >
                {text.back}
              </button>
              <h6 tabIndex={-1} ref={heading} className="free">
                {text.title(titleOf(proved, proved.link.person), titleOf(proved, proved.link.other))}
              </h6>
              <p>{messages.when.total(proof)}</p>
              <Doubts view={proof} scope={shown.scope} onLost={lost} />
              {proof.days.length > 0 && (
                <>
                  <Columns
                    label={messages.when.by[periodsOf(proof.days).unit]}
                    of={messages.when.units[periodsOf(proof.days).unit]}
                    columns={periodsOf(proof.days).periods}
                  />
                  <Hours view={proof} />
                </>
              )}
            </div>
            <Records
              kind={null}
              label={text.proof(sumOf(proof.counts))}
              found={proof.found.map((found) => found.artifact)}
              origins={origins}
              chosen={record?.id ?? null}
              onChoose={setRecord}
              left={sumOf(proof.counts) - proof.found.length}
              onMore={() => void prove(shown.scope, proved.link, proof)}
            />
          </>
        ) : (
          <>
            <div className="pad" aria-busy={busy}>
              <div className="found">
                <h6 tabIndex={-1} ref={heading}>
                  <span role="status">{text.list(shown.view.total)}</span>
                </h6>
                <div className="actions" role="group" aria-label={text.view}>
                  {[false, true].map((drawn) => (
                    <button
                      key={String(drawn)}
                      type="button"
                      aria-pressed={drawing === drawn}
                      onClick={() => {
                        setDrawing(drawn);
                      }}
                    >
                      {drawn ? text.drawing : text.table}
                    </button>
                  ))}
                </div>
              </div>
              <Doubts view={shown.view} scope={shown.scope} onLost={lost} />
              <Unlinked view={shown.view} />
              <details>
                <summary>{text.about}</summary>
                <p>{text.hint}</p>
              </details>
            </div>
            {drawing ? (
              <Drawing view={shown.view} sources={named} chosen={chosen} onChoose={setChosen} />
            ) : (
              <LinkTable
                links={shown.view.links}
                total={shown.view.total}
                chosen={chosen}
                sources={named}
                onChoose={setChosen}
              />
            )}
            {!drawing && shown.view.links.length < shown.view.total && (
              <div className="pad">
                <button type="button" aria-disabled={busy} onClick={() => void more(shown)}>
                  {messages.analysis.more(shown.view.total - shown.view.links.length)}
                </button>
              </div>
            )}
          </>
        )}
      </Workbench>
    </>
  );
}
