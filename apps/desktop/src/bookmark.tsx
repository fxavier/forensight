import { createContext, type ReactNode, use, useState } from "react";

import { CredentialsForm, TextField } from "./form";
import type { ArtifactView, BookmarkView } from "./generated";
import { messages } from "./messages";
import type { Run } from "./run";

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
  /** `null` se não se pode marcar. */
  change: ((item: Marked, marked: boolean, note: string) => Promise<string | null>) | null;
}

const Context = createContext<Bookmarks>({ changed: new Map(), version: 0, change: null });

export function Bookmarking(props: {
  caseId: string;
  allowed: boolean;
  run: Run;
  children: ReactNode;
}) {
  const { caseId, run } = props;
  const [changed, setChanged] = useState<Bookmarks["changed"]>(new Map());
  const [version, setVersion] = useState(0);
  const change = (item: Marked, marked: boolean, note: string) =>
    run("bookmark", { caseId, artifactId: item.id, marked, note }, (mark) => {
      setChanged((last) => new Map(last).set(item.id, mark));
      if (marked !== item.marked) setVersion((last) => last + 1);
    });
  return (
    <Context value={{ changed, version, change: props.allowed ? change : null }}>
      {props.children}
    </Context>
  );
}

/** Muda sempre que se marca ou desmarca um registo. */
export const useMarks = () => use(Context).version;

/** A marca de um registo e a nota que tem, e como as mudar. */
export function Bookmark({ item }: { item: ArtifactView }) {
  const { changed, change } = use(Context);
  const [editing, setEditing] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const now = changed.get(item.id);
  const mark = now === undefined ? item.bookmark : now;
  const own = { id: item.id, marked: mark !== null };
  return (
    <div>
      {mark && (
        <p className="free">
          <strong>{text.marked}</strong>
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
                if (failure === null) setEditing(false);
                return failure;
              }}
            >
              <TextField
                name="note"
                label={text.note}
                hint={text.noteHint}
                value={mark?.note ?? ""}
                autoFocus
              />
            </CredentialsForm>
            <button
              type="button"
              onClick={() => {
                setEditing(false);
              }}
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
