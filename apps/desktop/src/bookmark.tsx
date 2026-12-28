import { createContext, type ReactNode, use, useState } from "react";

import { CredentialsForm, TextField } from "./form";
import type { ArtifactView, BookmarkView } from "./generated";
import { messages } from "./messages";
import type { Run } from "./run";
import { Icon } from "./ui";

const text = messages.bookmarks;

interface Marked {
  id: number;
  /** Se já o estava. */
  marked: boolean;
}

interface Bookmarks {
  /** O que mudou desde que se leu cada registo: o mesmo pode estar à vista em vários sítios. */
  changed: Map<number, BookmarkView | null>;
  /** Sobe quando se marca ou desmarca um registo, e não quando só muda a nota. */
  version: number;
  /** As notas por guardar: escolher outro registo não apaga o que se estava a escrever. */
  drafts: Map<number, string>;
  /** `null` se não se pode marcar. */
  change: ((item: Marked, marked: boolean, note: string) => Promise<string | null>) | null;
}

const Context = createContext<Bookmarks>({
  changed: new Map(),
  version: 0,
  drafts: new Map(),
  change: null,
});

export function Bookmarking(props: {
  caseId: string;
  allowed: boolean;
  run: Run;
  children: ReactNode;
}) {
  const { caseId, run } = props;
  const [changed, setChanged] = useState<Bookmarks["changed"]>(new Map());
  const [version, setVersion] = useState(0);
  // Muda sem voltar a desenhar: só se lê ao mostrar um registo.
  const [drafts] = useState(() => new Map<number, string>());
  const change = (item: Marked, marked: boolean, note: string) =>
    run("bookmark", { caseId, artifactId: item.id, marked, note }, (mark) => {
      setChanged((last) => new Map(last).set(item.id, mark));
      if (marked !== item.marked) setVersion((last) => last + 1);
    });
  return (
    <Context value={{ changed, version, drafts, change: props.allowed ? change : null }}>
      {props.children}
    </Context>
  );
}

/** Muda sempre que se marca ou desmarca um registo. */
export const useMarks = () => use(Context).version;

/** A marca que um registo tem agora. */
export function useMark(item: ArtifactView): BookmarkView | null {
  const now = use(Context).changed.get(item.id);
  return now === undefined ? item.bookmark : now;
}

/** A marca de um registo e a nota que tem, e como as mudar. */
export function Bookmark({ item }: { item: ArtifactView }) {
  const { drafts, change } = use(Context);
  const [draft] = useState(() => drafts.get(item.id));
  const [editing, setEditing] = useState(draft !== undefined);
  // Quem passa com as setas por uma nota por guardar não vai parar dentro dela.
  const [asked, setAsked] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const mark = useMark(item);
  const finish = () => {
    drafts.delete(item.id);
    setEditing(false);
  };
  const own = { id: item.id, marked: mark !== null };
  return (
    <div
      className="mark"
      onInput={(event) => {
        if (event.target instanceof HTMLInputElement) drafts.set(item.id, event.target.value);
      }}
    >
      {mark === null && !editing && <p>{text.unmarked}</p>}
      {mark && (
        <p className="free">
          <strong className="flagged">
            <Icon name="flag" /> {text.marked}
          </strong>
          {mark.note !== null && ` ${mark.note}`}
          <br />
          <small>{text.by(mark.by, mark.at)}</small>
        </p>
      )}
      {change !== null &&
        (editing ? (
          <>
            <CredentialsForm
              title={mark ? text.change : text.mark}
              submit={text.save}
              onValues={async (values) => {
                const failure = await change(own, true, values.get("note") ?? "");
                if (failure === null) finish();
                return failure;
              }}
            >
              <TextField
                name="note"
                label={text.note}
                hint={text.noteHint}
                value={(asked ? undefined : draft) ?? mark?.note ?? ""}
                autoFocus={asked}
              />
            </CredentialsForm>
            <button
              type="button"
              onClick={finish}
            >
              {text.cancel}
            </button>
          </>
        ) : (
          <>
            <button
              type="button"
              onClick={() => {
                setError(null);
                setAsked(true);
                setEditing(true);
              }}
            >
              {mark ? text.change : text.mark}
            </button>
            {mark && (
              <button
                type="button"
                onClick={() => {
                  void change(own, false, "").then(setError);
                }}
              >
                {text.unmark}
              </button>
            )}
          </>
        ))}
      {error !== null && <p role="alert">{error}</p>}
    </div>
  );
}
