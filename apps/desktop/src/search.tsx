import { useState } from "react";

import { Artifacts } from "./analysis";
import { useMarks } from "./bookmark";
import { ChoiceField, CredentialsForm, focus, TextField } from "./form";
import type { ArtifactKind, ImportView, SearchInput, SearchView } from "./generated";
import { messages } from "./messages";
import type { Run } from "./run";

const text = messages.search;

/** O primeiro instante de um dia neste computador, ou de `after` dias depois. `NaN` se não é uma data. */
function startOf(day: string, after: number): number | null {
  if (day === "") return null;
  const date = new Date(`${day}T00:00:00`);
  date.setDate(date.getDate() + after);
  return date.getTime();
}

const counted = ({ total, lostTotal }: SearchView, lost: boolean) => (lost ? lostTotal : total);

/** Procura em todas as análises do caso. Sem nada escrito, é a timeline. */
export function SearchPanel({ caseId, imports, run }: {
  caseId: string;
  imports: ImportView[];
  run: Run;
}) {
  const marks = useMarks();
  const [shown, setShown] = useState<{
    asked: SearchInput;
    view: SearchView;
    marks: typeof marks;
  } | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);

  const ask = async (asked: SearchInput, before: SearchView | null) => {
    let changed = false as boolean;
    const failure = await run(
      "search_artifacts",
      { ...asked, skip: before?.found.length ?? 0 },
      (view) => {
        // Acabou uma análise entretanto: esta página já não é a que se segue às outras.
        changed =
          before !== null && (view.total !== before.total || view.lostTotal !== before.lostTotal);
        if (!changed) {
          setShown({
            asked,
            marks,
            view: { ...view, found: [...(before?.found ?? []), ...view.found] },
          });
        }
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

  const submit = async (values: Map<string, string>) => {
    const value = (name: string) => values.get(name) ?? "";
    const [fromMs, untilMs] = [startOf(value("from"), 0), startOf(value("to"), 1)];
    if (Number.isNaN(fromMs) || Number.isNaN(untilMs)) return text.badDate;
    if (fromMs !== null && untilMs !== null && fromMs >= untilMs) return text.badPeriod;
    // Uma de cada vez: a resposta de outra não pode ficar no lugar desta.
    if (busy) return text.busy;
    setError(null);
    setBusy(true);
    const failure = await ask(
      {
        caseId,
        text: value("text"),
        person: value("person"),
        fromMs,
        untilMs,
        application: value("application") || null,
        sessionId: value("import") || null,
        kind: (value("what") || null) as ArtifactKind | null,
        lost: false,
        marked: value("marks") === "MARKED",
        skip: 0,
      },
      null,
    );
    setBusy(false);
    return failure;
  };

  const sources = imports
    .filter((item) => item.voided === null && item.acquired > 0)
    .map((item) => ({
      id: item.sessionId,
      label: messages.evidence.title(item.sourceDescription, item.createdAt),
    }));
  const lists = shown
    ? [
        { hint: text.partial, paths: shown.view.partial },
        { hint: text.gaps, paths: shown.view.gaps },
      ]
    : [];
  const origins = new Map(shown?.view.found.map((one) => [one.artifact.id, one]));
  return (
    <>
      <h5>{text.heading}</h5>
      <CredentialsForm title={text.title} submit={text.submit} onValues={submit} keep>
        <p>{text.hint}</p>
        <TextField name="text" label={text.text} hint={text.textHint} />
        <TextField name="person" label={text.person} hint={text.personHint} />
        <TextField name="from" label={text.from} type="date" />
        <TextField name="to" label={text.to} hint={text.periodHint} type="date" />
        <ChoiceField
          name="application"
          label={text.application}
          choose={text.all}
          hint={text.applicationHint}
          options={Object.entries(text.applications).map(([id, label]) => ({ id, label }))}
        />
        <ChoiceField
          name="what"
          label={text.kind}
          choose={text.talks}
          hint={text.kindHint}
          options={Object.entries(messages.analysis.kinds).map(([id, label]) => ({ id, label }))}
        />
        <ChoiceField
          name="marks"
          label={text.marks}
          choose={text.allMarks}
          hint={text.marksHint}
          options={[{ id: "MARKED", label: text.onlyMarks }]}
        />
        <ChoiceField
          name="import"
          label={text.import}
          choose={text.all}
          hint={text.importHint}
          options={sources}
        />
      </CredentialsForm>
      {error !== null && <p role="alert">{error}</p>}
      {shown && (
        <section className="wide" key={JSON.stringify(shown.asked)}>
          <h6 tabIndex={-1} ref={focus}>
            {text.found(shown.asked.lost, counted(shown.view, shown.asked.lost))}
          </h6>
          <p className="free">
            {text.criteria(
              shown.asked,
              sources.find(({ id }) => id === shown.asked.sessionId)?.label,
            )}
          </p>
          {lists.map(
            ({ hint, paths }) =>
              paths.length > 0 && (
                <div role="alert" key={hint}>
                  {hint}
                  <ul>
                    {paths.map((path, index) => (
                      <li key={index} className="free">
                        {path}
                      </li>
                    ))}
                  </ul>
                </div>
              ),
          )}
          {shown.view.anonymous > 0 && <p role="alert">{text.anonymous(shown.view.anonymous)}</p>}
          {shown.view.unread > 0 && <p role="alert">{text.unread(shown.view.unread)}</p>}
          {shown.view.undated > 0 && <p role="alert">{text.undated(shown.view.undated)}</p>}
          {shown.view.repeated > 0 && <p>{text.repeated(shown.view.repeated)}</p>}
          <button
            type="button"
            onClick={() => {
              const asked = { ...shown.asked, lost: !shown.asked.lost };
              void execute(() => ask(asked, null));
            }}
          >
            {text.other(!shown.asked.lost, counted(shown.view, !shown.asked.lost))}
          </button>
          {shown.view.found.length > 0 && (
            <>
              <p>{text.clock}</p>
              <Artifacts
                kind={shown.asked.kind}
                label={text.results}
                hint={shown.asked.lost ? messages.analysis.lostArtifactsHint : null}
                found={shown.view.found.map((one) => one.artifact)}
                origins={origins}
                left={counted(shown.view, shown.asked.lost) - shown.view.found.length}
                onMore={() => {
                  void execute(async () => {
                    // A página seguinte já não começa onde esta acaba.
                    if (shown.asked.marked && shown.marks !== marks)
                      return (await ask(shown.asked, null)) ?? text.marksChanged;
                    return ask(shown.asked, shown.view);
                  });
                }}
              />
            </>
          )}
        </section>
      )}
    </>
  );
}
