import { type SubmitEvent, useEffect, useEffectEvent, useId, useRef, useState } from "react";

import { takeValues } from "./form";
import type { EvidenceView, FilesInput, FilesView, FileView, HashListView, ImportView, ListedInView } from "./generated";
import { messages } from "./messages";
import type { Run } from "./run";
import { fieldsOf, Filter } from "./search";
import { Badge } from "./ui";

const text = messages.evidence.catalogue;
const { identify, hashLists: listed } = messages.evidence;

/** O que se procura entre os ficheiros. `sessionId` a `null` são todas as importações. */
export type Wanted = Omit<FilesInput, "caseId" | "copiesOf" | "after" | "limit">;
export const everything = (sessionId: string | null): Wanted => ({
  sessionId,
  category: null,
  name: "",
  mismatched: false,
  encryption: null,
  copied: false,
  hashLists: null,
});

const options = (entries: Iterable<[string, string]>) =>
  [...entries].map(([id, label]) => ({ id, label }));
const CATEGORIES = options([...identify.categories, ["EMPTY", identify.empty]]);
const ENCRYPTIONS = options([
  ["ENCRYPTED", identify.encrypted],
  ["POSSIBLE", identify.possible],
]);

/** Escolher todas as listas de hashes em uso. */
const ANY = "ANY";

/** Os filtros da lista de ficheiros. */
export function CatalogueFilters(props: {
  wanted: Wanted | null;
  /** A importação à vista, ou `null` se são todas. */
  sessionId: string | null;
  /** As listas de hashes em uso. Sem nenhuma, não há o que escolher. */
  lists: HashListView[];
  onWanted: (wanted: Wanted) => void;
  onClear: () => void;
}) {
  const id = useId();
  const { wanted, lists } = props;
  const hint = (key: string) => `${id}-${key}`;
  const tick = (name: "mismatched" | "copied", label: string) => (
    <label className="tick">
      <input
        type="checkbox"
        name={name}
        defaultChecked={wanted?.[name]}
        aria-describedby={hint(name)}
      />
      {label}
    </label>
  );
  return (
    <form
      className="filters"
      aria-label={text.title}
      noValidate
      onSubmit={(event: SubmitEvent<HTMLFormElement>) => {
        event.preventDefault();
        const form = event.currentTarget;
        const values = takeValues(fieldsOf(form));
        const list = values.get("hashList") ?? "";
        const checked = (name: string) => form.querySelector(`[name=${name}]:checked`) !== null;
        props.onWanted({
          sessionId: props.sessionId,
          category: values.get("category") || null,
          name: values.get("name") ?? "",
          mismatched: checked("mismatched"),
          encryption: values.get("encryption") || null,
          copied: checked("copied"),
          hashLists: list === "" ? null : list === ANY ? lists.map((one) => one.id) : [list],
        });
      }}
    >
      <Filter name="name" label={text.name} hint={hint("name")} value={wanted?.name} />
      <Filter
        name="category"
        label={text.category}
        hint={hint("content")}
        options={CATEGORIES}
        value={wanted?.category ?? ""}
      />
      <Filter
        name="encryption"
        label={identify.cipher}
        hint={hint("content")}
        options={ENCRYPTIONS}
        value={wanted?.encryption ?? ""}
      />
      {lists.length > 0 && (
        <Filter
          name="hashList"
          label={listed.filter}
          hint={hint("hashList")}
          options={[
            ...(lists.length > 1 ? [{ id: ANY, label: listed.any }] : []),
            ...lists.map((list) => ({ id: list.id, label: listed.nameOf(list) })),
          ]}
          value={(wanted?.hashLists?.length === 1 ? wanted.hashLists[0] : wanted?.hashLists && ANY) ?? ""}
        />
      )}
      {tick("mismatched", identify.mismatched)}
      {tick("copied", text.copied)}
      <div className="do">
        <button type="submit">{messages.search.submit}</button>
        <button
          type="button"
          onClick={(event) => {
            const form = event.currentTarget.form;
            for (const field of form ? fieldsOf(form) : []) {
              if (field.type === "checkbox") (field).checked = false;
              else field.value = "";
            }
            props.onClear();
          }}
        >
          {messages.search.clear}
        </button>
      </div>
      <details>
        <summary>{messages.search.filters}</summary>
        <dl>
          {(
            [
              ["name", text.name, text.nameHint],
              ["content", `${text.category}, ${identify.cipher}`, text.contentHint],
              ["mismatched", identify.mismatched, identify.mismatchedHint(2)],
              ["copied", text.copied, text.copiedHint],
              ...(lists.length > 0 ? [["hashList", listed.filter, listed.filterHint] as const] : []),
            ] as const
          ).map(([key, name, about]) => (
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

interface Shown {
  wanted: Wanted;
  view: FilesView;
}

/** Um pedido que já acabou, bem ou mal. */
interface Done {
  wanted: Wanted | null;
  imports: ImportView[];
  failure: string | null;
}

/**
 * Lê a seguir a `before` até ter tantos ficheiros. Pedem-se todos de uma vez, e só uma lista maior do que o servidor
 * dá num pedido leva mais. Se um falhar, dá os que já leu.
 */
async function pages(
  run: Run,
  asked: Omit<FilesInput, "after" | "limit">,
  before: FileView[],
  until: number,
) {
  let files = before;
  let view = null as FilesView | null;
  let failure: string | null;
  let read: number;
  do {
    read = 0;
    const input = { ...asked, after: files.at(-1)?.entry ?? 0, limit: until - files.length };
    failure = await run("list_files", input, (page) => {
      read = page.files.length;
      files = [...files, ...page.files];
      view = { ...page, files };
    });
  } while (failure === null && read > 0 && files.length < until);
  return { view, failure };
}

/** Os ficheiros que servem, por páginas. Volta a ler-se quando as importações mudam, sem encurtar o que já se via. */
export function useCatalogue(run: Run, caseId: string, wanted: Wanted | null, imports: ImportView[]) {
  const [shown, setShown] = useState<Shown | null>(null);
  // O erro fica com o pedido a que pertence: enquanto se espera pelo seguinte, não se vê.
  const [done, setDone] = useState<Done | null>(null);
  // Um pedido mais novo toma o lugar do anterior.
  const turn = useRef(0);

  const read = (asked: Wanted, before: FileView[], until: number) => {
    const mine = ++turn.current;
    void pages(run, { ...asked, caseId, copiesOf: null }, before, until).then(({ view, failure }) => {
      if (mine !== turn.current) return;
      if (view !== null) setShown({ wanted: asked, view });
      setDone({ wanted: asked, imports, failure });
    });
  };

  const start = useEffectEvent(() => {
    if (wanted === null) turn.current++;
    else read(wanted, [], shown?.wanted === wanted ? shown.view.files.length : 1);
  });
  useEffect(() => {
    start();
  }, [wanted, imports, caseId]);

  // O que se vê é sempre do que se pediu: o de outro filtro não fica à espera deste.
  const now = shown !== null && shown.wanted === wanted ? shown.view : null;
  const settled = done !== null && done.wanted === wanted && done.imports === imports ? done : null;
  const busy = wanted !== null && settled === null;
  return {
    view: now,
    busy,
    error: settled?.failure ?? null,
    onMore: () => {
      if (busy || wanted === null || now === null) return;
      setDone(null);
      read(wanted, now.files, now.files.length + 1);
    },
  };
}

/** O que o conteúdo diz de um ficheiro, em poucas palavras. */
export function Kind(props: { of: EvidenceView; copies?: number; lists?: ListedInView[] }) {
  const { of, copies = 0, lists = [] } = props;
  const { identity, unreadable } = of;
  return (
    <span className="kinds">
      {identity ? text.format(identity.format) : <small>{unreadable ? text.unreadable : text.unknown}</small>}
      {identity?.nameMatch === "MISMATCH" && <Badge tone="info">{identify.mismatched}</Badge>}
      {identity?.encryption === "ENCRYPTED" && <Badge tone="info">{text.encrypted}</Badge>}
      {identity?.encryption === "POSSIBLE" && <Badge tone="info">{identify.possible}</Badge>}
      {copies > 0 && <Badge tone="quiet">{text.copies(copies)}</Badge>}
      {lists.length > 0 && <Badge tone="quiet">{listed.badge(lists)}</Badge>}
    </span>
  );
}

/**
 * Os outros ficheiros do caso iguais a este, cada um com a sua origem, e as listas de hashes onde está. Nada se junta
 * nem se esconde.
 */
export function Copies(props: {
  caseId: string;
  objectId: string;
  imports: ImportView[];
  /** Há listas de hashes em uso. */
  compared: boolean;
  run: Run;
}) {
  const { caseId, objectId, run } = props;
  const [view, setView] = useState<FilesView | null>(null);
  const [error, setError] = useState<string | null>(null);
  const read = (before: FileView[], isCurrent: () => boolean) => {
    const asked = { ...everything(null), caseId, copiesOf: objectId };
    void pages(run, asked, before, before.length + 1).then((found) => {
      if (!isCurrent()) return;
      if (found.view !== null) setView(found.view);
      setError(found.failure);
    });
  };
  const start = useEffectEvent((isCurrent: () => boolean) => {
    read([], isCurrent);
  });
  useEffect(() => {
    let current = true;
    // Com as setas passa-se por muitos ficheiros: só se procura aquele em que se para.
    const waiting = setTimeout(() => {
      start(() => current);
    }, 200);
    return () => {
      current = false;
      clearTimeout(waiting);
    };
  }, [caseId, objectId]);

  const others = view?.files.filter((file) => file.item.evidence?.objectId !== objectId) ?? [];
  const reason =
    view?.files.find((file) => file.item.evidence?.objectId === objectId)?.incomparable ?? null;
  // São todos iguais: as listas de um são as de qualquer outro.
  const within = view?.files[0]?.hashLists ?? [];
  const copies = (
    <section aria-label={text.copied}>
      <h6>{text.copied}</h6>
      {error !== null && <p role="alert">{error}</p>}
      {view === null && error === null && <p role="status">{messages.working}</p>}
      {view && (
        <>
          {reason !== null && <p className="caution">{text.incomparable[reason]}</p>}
          {others.length > 0 ? (
            <p>{text.same(view.total - 1)}</p>
          ) : (
            reason === null && <p>{text.noCopies}</p>
          )}
          <ul className="free">
            {others.map((file) => (
              <li key={file.entry}>
                {messages.evidence.query(file.item.original ?? file.item.path)}
                <br />
                <small>{originOf(props.imports, file.sessionId)}</small>
              </li>
            ))}
          </ul>
          {view.files.length < view.total && (
            <button
              type="button"
              onClick={() => {
                read(view.files, () => true);
              }}
            >
              {messages.evidence.more(view.total - view.files.length)}
            </button>
          )}
        </>
      )}
    </section>
  );
  return (
    <>
      {copies}
      {props.compared && view && (
        <section aria-label={listed.title}>
          <h6>{listed.title}</h6>
          {within.map((list) => (
            <p key={list.id} className="free">
              {listed.within(list)}
            </p>
          ))}
          {reason !== null && <p className="caution">{listed.incomparable[reason]}</p>}
          {reason === null && within.length === 0 && <p>{listed.nowhere}</p>}
        </section>
      )}
    </>
  );
}

/** De que importação veio. */
export function originOf(imports: ImportView[], sessionId: string): string {
  const item = imports.find((one) => one.sessionId === sessionId);
  return item ? messages.evidence.title(item.sourceDescription, item.createdAt) : sessionId;
}
