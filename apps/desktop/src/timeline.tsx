import { useEffect, useRef, useState } from "react";

import type { ArtifactView, ImportView, SearchView } from "./generated";
import { Inspector } from "./inspector";
import { useNavigation } from "./menu";
import { messages } from "./messages";
import { Records, recordsOf } from "./records";
import type { Run } from "./run";
import { Empty, Workbench } from "./ui";
import { useFirstVisit } from "./visit";
import { Columns, Doubts, EVERYTHING, Hours, type Period, periodsOf, type Scope, ScopeForm, sumOf, useLinks } from "./when";

const text = messages.when;

/** Quantas mensagens e chamadas houve em cada dia, em todo o caso, e as do dia que se escolher. */
export function TimelinePanel({ caseId, imports, run }: { caseId: string; imports: ImportView[]; run: Run }) {
  const { look } = useNavigation();
  const { shown, setShown, error, setError, busy, load } = useLinks(caseId, run);
  const [day, setDay] = useState<{ period: Period; scope: Scope; view: SearchView } | null>(null);
  const [chosen, setChosen] = useState<ArtifactView | null>(null);
  const heading = useRef<HTMLHeadingElement>(null);
  const reading = useRef(false);

  const show = (scope: Scope) =>
    load({ ...scope, link: null, skip: 0 }, (view) => {
      // Cada contagem tem o seu âmbito, mesmo igual ao anterior: é por ele que se sabe de qual são os registos.
      setShown({ scope: { ...scope }, view });
      setDay(null);
      setChosen(null);
      return undefined;
    });
  useFirstVisit("timeline", () => void show(EVERYTHING));

  const read = async (period: Period, scope: Scope, before: SearchView | null) => {
    if (reading.current) {
      setError(messages.search.busy);
      return;
    }
    reading.current = true;
    const { fromMs, untilMs } = period;
    const asked = { text: "", person: "", kind: null, lost: false, marked: false };
    let changed = false as boolean;
    const failure = await run(
      "search_artifacts",
      { caseId, ...asked, ...scope, fromMs, untilMs, skip: before?.found.length ?? 0 },
      (view) => {
        changed = view.total !== (before?.total ?? sumOf(period.counts));
        // De outro filtro que se pediu entretanto, já não interessa.
        setDay({ period, scope, view: { ...view, found: [...(before?.found ?? []), ...view.found] } });
        if (before === null) setChosen(recordsOf(view.found)[0]?.artifact ?? null);
      },
    );
    reading.current = false;
    setError(failure ?? (changed ? messages.search.changed : null));
  };
  const opened = day?.scope === shown?.scope ? day : null;
  const from = opened?.period.fromMs;
  useEffect(() => {
    if (from !== undefined) heading.current?.focus();
  }, [from]);

  const { unit, periods, gaps } = periodsOf(shown?.view.days ?? []);
  const found = recordsOf(opened?.view.found ?? []);
  const origins = new Map(found.map((one) => [one.artifact.id, one]));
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
        right={
          opened
            ? {
                label: messages.analysis.detail,
                children: <Inspector item={chosen} found={chosen ? origins.get(chosen.id) : undefined} />,
              }
            : undefined
        }
      >
        {shown === null ? (
          <Empty icon="timeline">
            <p role="status">{busy ? messages.working : text.nothing}</p>
          </Empty>
        ) : (
          <>
            <div className="pad" aria-busy={busy}>
              <h6>
                <span role="status">{text.total(shown.view)}</span>
              </h6>
              <Doubts
                view={shown.view}
                scope={shown.scope}
                onLost={() => {
                  look({ lost: true });
                }}
              />
              {shown.view.daysLeft > 0 && <p role="alert">{text.daysLeft(shown.view.daysLeft)}</p>}
              {periods.length > 0 && (
                <>
                  <Columns
                    label={text.by[unit]}
                    of={text.units[unit]}
                    columns={periods}
                    chosen={periods.findIndex(({ fromMs }) => fromMs === from)}
                    onPick={(index) => {
                      const period = periods[index];
                      if (!period || sumOf(period.counts) === 0) return;
                      // O mês pode começar antes do dia que se pediu.
                      const fromMs = Math.max(period.fromMs, shown.scope.fromMs ?? period.fromMs);
                      const untilMs = Math.min(period.untilMs, shown.scope.untilMs ?? period.untilMs);
                      if (unit === "day") void read(period, shown.scope, null);
                      else void show({ ...shown.scope, fromMs, untilMs });
                    }}
                    note={<p className="aside">{gaps ? text.gaps : text.pickHint[unit]}</p>}
                  />
                  <Hours view={shown.view} />
                </>
              )}
            </div>
            {opened && (
              <>
                <div className="pad">
                  <h6 tabIndex={-1} ref={heading}>
                    {text.recordsOf(opened.period.label, opened.view.total)}
                  </h6>
                </div>
                <Records
                  kind={null}
                  label={text.recordsOf(opened.period.label, opened.view.total)}
                  found={found.map((one) => one.artifact)}
                  origins={origins}
                  chosen={chosen?.id ?? null}
                  onChoose={setChosen}
                  left={opened.view.total - opened.view.found.length}
                  onMore={() => void read(opened.period, opened.scope, opened.view)}
                />
              </>
            )}
          </>
        )}
      </Workbench>
    </>
  );
}
