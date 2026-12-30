import { useEffect, useEffectEvent, useState } from "react";

import { CredentialsForm, TextField } from "./form";
import type { HashListView } from "./generated";
import { messages } from "./messages";
import type { Run } from "./run";

const text = messages.evidence.hashLists;

/** As listas de hashes do caso, também as que já não se usam. `null` enquanto não se leem. */
export function useHashLists(run: Run, caseId: string, imports: unknown) {
  const [lists, setLists] = useState<HashListView[] | null>(null);
  const [error, setError] = useState<string | null>(null);
  const read = () => run("list_hash_lists", { caseId }, setLists).then(setError);
  const start = useEffectEvent(read);
  // Também quando o caso se relê: o ecrã pode ter-se refeito enquanto uma lista entrava.
  useEffect(() => {
    void start();
  }, [caseId, imports]);
  return { lists, error, read };
}

/** As listas de hashes: juntar uma, e deixar de a usar. Nenhuma se apaga. */
export function HashListsPanel(props: {
  caseId: string;
  lists: HashListView[] | null;
  /** O que falhou ao ler as listas. */
  error: string | null;
  canChange: boolean;
  run: Run;
  /** `retired` é a que se deixou de usar, se foi isso que mudou. */
  onChanged: (retired: string | null) => Promise<void>;
}) {
  const { caseId, lists, canChange, run } = props;
  const [failure, setFailure] = useState<string | null>(null);
  const [joined, setJoined] = useState<HashListView | null>(null);
  const [busy, setBusy] = useState(false);
  const use = async (listId: string, used: boolean) => {
    if (busy) return;
    setBusy(true);
    setJoined(null);
    const failed = await run("use_hash_list", { caseId, listId, used });
    setFailure(failed);
    if (failed === null) await props.onChanged(used ? null : listId);
    setBusy(false);
  };
  const error = failure ?? props.error;
  // Quem só vê não precisa de saber de uma coisa que o caso não tem.
  if (error === null && !canChange && !lists?.length) return null;
  return (
    <>
      <h5>{text.title}</h5>
      {error !== null && <p role="alert">{error}</p>}
      <p>{text.hint}</p>
      {joined && (
        <p role="status" className="free">
          {text.joined(joined)}
        </p>
      )}
      {lists !== null && lists.length > 0 && (
        <ul className="free">
          {lists.map((list) => (
            <li key={list.id}>
              <details>
                <summary>{text.summary(list)}</summary>
                <p>{text.counts(list)}</p>
                <p>{text.added(list)}</p>
                <p>
                  {text.file} <code className="hash">{list.sha256}</code>
                </p>
                {canChange && (
                  <button
                    type="button"
                    aria-disabled={busy}
                    aria-label={`${list.used ? text.stop : text.again}: ${text.nameOf(list)}`}
                    onClick={() => {
                      void use(list.id, !list.used);
                    }}
                  >
                    {list.used ? text.stop : text.again}
                  </button>
                )}
              </details>
            </li>
          ))}
        </ul>
      )}
      {canChange && (
        <details>
          <summary>{text.add}</summary>
          {/* Fechar o diálogo não apaga o que se escreveu; juntar a lista começa um formulário novo. */}
          <CredentialsForm
            key={lists?.length ?? 0}
            untitled
            keep
            title={text.add}
            submit={text.choose}
            onValues={async (values) => {
              let added = null as HashListView | null;
              setJoined(null);
              const failed = await run(
                "add_hash_list",
                {
                  caseId,
                  name: values.get("name") ?? "",
                  version: values.get("version") ?? "",
                  origin: values.get("origin") ?? "",
                },
                (list) => {
                  added = list;
                },
              );
              if (added) {
                setJoined(added);
                await props.onChanged(null);
              }
              return failed;
            }}
          >
            <TextField name="name" label={text.name} />
            <TextField name="version" label={text.version} />
            <TextField name="origin" label={text.origin} hint={text.originHint} />
            <p>{text.fileHint}</p>
          </CredentialsForm>
        </details>
      )}
    </>
  );
}
