import { type KeyboardEvent, type ReactNode, useCallback, useId, useState } from "react";

import { BackupFiles } from "./backup";
import { Compare } from "./compare";
import { hasTalks } from "./conversations";
import { CredentialsForm } from "./form";
import { hasImages } from "./gallery";
import type { Activity, ArtifactKind, ArtifactView, JobView, ParsedView } from "./generated";
import { Inspector } from "./inspector";
import { JobAlerts, Missing, Unread } from "./job";
import { hasRecords, inBatches, messages } from "./messages";
import { KIND_ICON, KINDS, Records } from "./records";
import { Progress } from "./progress";
import type { Run } from "./run";
import { Tables } from "./tables";
import { Badge, Empty, Icon, Workbench } from "./ui";
import { useChosenJob, useFirstVisit, useJob } from "./visit";

const text = messages.analysis;

type Tab = keyof typeof text.tabs;
interface Chosen {
  item: ArtifactView | null;
  /** Há uma parecida na outra cópia. */
  readdressed: boolean;
}
/** O registo escolhido em cada separador onde os há. */
type Picked = Partial<Record<Tab, Chosen>>;
type Pick = (tab: Tab, item: ArtifactView | null, readdressed: boolean) => void;

/** Os separadores do que uma análise encontrou. Ficam todos montados: mudar de um para outro não perde nada. */
function Tabs(props: {
  label: string;
  tabs: { id: Tab; content: ReactNode }[];
  chosen: Tab;
  onChoose: (tab: Tab) => void;
}) {
  const id = useId();
  const { tabs, chosen } = props;
  const move = (event: KeyboardEvent<HTMLElement>) => {
    const step = event.key === "ArrowRight" ? 1 : event.key === "ArrowLeft" ? -1 : 0;
    if (step === 0) return;
    const at = tabs.findIndex((tab) => tab.id === chosen);
    const next = tabs[(at + step + tabs.length) % tabs.length];
    if (!next) return;
    event.preventDefault();
    props.onChoose(next.id);
    document.getElementById(`${id}-${next.id}`)?.focus();
  };
  return (
    <>
      <div className="tabs" role="tablist" aria-label={props.label} onKeyDown={move}>
        {tabs.map((tab) => (
          <button
            key={tab.id}
            id={`${id}-${tab.id}`}
            type="button"
            role="tab"
            className="plain"
            aria-selected={tab.id === chosen}
            aria-controls={`${id}-${tab.id}-panel`}
            tabIndex={tab.id === chosen ? 0 : -1}
            onClick={() => {
              props.onChoose(tab.id);
            }}
          >
            {text.tabs[tab.id]}
          </button>
        ))}
      </div>
      {tabs.map((tab) => (
        <div
          key={tab.id}
          id={`${id}-${tab.id}-panel`}
          role="tabpanel"
          className="pad"
          aria-labelledby={`${id}-${tab.id}`}
          hidden={tab.id !== chosen}
        >
          {tab.content}
        </div>
      ))}
    </>
  );
}

/** As mensagens, as chamadas e os contactos de uma análise, e o que não se conseguiu tirar dela. */
function Found(props: {
  caseId: string;
  view: ParsedView;
  chosen: number | null;
  onChoose: Pick;
  onTalks: (() => void) | null;
  run: Run;
}) {
  const { caseId, view, onChoose, run } = props;
  const [shown, setShown] = useState<{
    kind: ArtifactKind;
    lost: boolean;
    found: ArtifactView[];
  } | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);

  const show = async (kind: ArtifactKind, lost: boolean, found: ArtifactView[]) => {
    if (busy) return;
    setBusy(true);
    setError(
      await run(
        "list_artifacts",
        { caseId, jobId: view.job.id, kind, lost, skip: found.length },
        (page) => {
          if (found.length === 0) onChoose("artifacts", page[0] ?? null, false);
          setShown({ kind, lost, found: [...found, ...page] });
        },
      ),
    );
    setBusy(false);
  };
  const choose = useCallback(
    (item: ArtifactView) => {
      onChoose("artifacts", item, false);
    },
    [onChoose],
  );

  const count = (kind: ArtifactKind, lost: boolean) =>
    text.artifactCount(view.artifacts, kind, lost);
  const choices = [false, true].map((lost) => ({
    lost,
    kinds: KINDS.filter((kind) => count(kind, lost) > 0),
  }));
  const some = choices.some(({ kinds }) => kinds.length > 0);
  const missing = view.artifactNotes.filter((note) => !text.isInformation(note));
  useFirstVisit("analyses", () => {
    const first = choices.find(({ kinds }) => kinds.length > 0);
    if (first?.kinds[0]) void show(first.kinds[0], first.lost, []);
  });
  return (
    <>
      {error !== null && <p role="alert">{error}</p>}
      <Missing notes={view.artifactNotes} />
      {!some && missing.length === 0 && <p>{text.noArtifacts(view.job.status === "COMPLETED")}</p>}
      {choices.map(
        ({ lost, kinds }) =>
          kinds.length > 0 && (
            <div key={String(lost)} className="choices" role="group" aria-label={lost ? text.lost : text.inBase}>
              <strong>
                {lost && <Icon name="lost" />}
                {lost ? text.lost : text.inBase}
              </strong>
              {kinds.map((kind) => (
                <button
                  key={kind}
                  type="button"
                  aria-pressed={shown?.kind === kind && shown.lost === lost}
                  aria-label={text.artifactsOf(kind, lost)}
                  onClick={() => {
                    void show(kind, lost, []);
                  }}
                >
                  <Icon name={KIND_ICON[kind]} />
                  {text.kinds[kind]} <span className="count">{text.count(count(kind, lost))}</span>
                </button>
              ))}
            </div>
          ),
      )}
      {view.artifactNotes.filter(text.isInformation).map((note) => (
        <p key={note.code}>{text.artifactNote(note)}</p>
      ))}
      <div className="found">
        {shown && <h6>{text.artifactsOf(shown.kind, shown.lost)}</h6>}
        {props.onTalks && !view.artifactNotes.some(({ code }) => code === "NO_CONVERSATIONS") && (
          <button type="button" className="plain" onClick={props.onTalks}>
            <Icon name="message" />
            {text.showConversations}
          </button>
        )}
      </div>
      {shown && (
        <>
          {shown.lost && <p>{text.lostArtifactsHint}</p>}
          <Records
            kind={shown.kind}
            label={text.artifactsOf(shown.kind, shown.lost)}
            found={shown.found}
            chosen={props.chosen}
            onChoose={choose}
            left={count(shown.kind, shown.lost) - shown.found.length}
            onMore={() => {
              void show(shown.kind, shown.lost, shown.found);
            }}
          />
        </>
      )}
    </>
  );
}

/** Quem leu o ficheiro, como acabou e o que ficou por ler. */
function Summary({ view }: { view: ParsedView }) {
  const serious = view.warnings.filter(({ gap }) => gap);
  const harmless = view.warnings.filter(({ gap }) => !gap);
  return (
    <>
      <p>{text.statusOf(view.job)}</p>
      <p>
        {text.readBy(view.job)} <code className="hash">{view.job.moduleSha256}</code>
      </p>
      {serious.length > 0 && (
        <div role="alert">
          <p>{text.warnings}</p>
          <ul className="free">
            {serious.map((warning) => (
              <li key={warning.code}>{text.warning(warning)}</li>
            ))}
          </ul>
        </div>
      )}
      {harmless.length > 0 && (
        <details>
          <summary>{text.notes}</summary>
          <ul className="free">
            {harmless.map((warning) => (
              <li key={warning.code}>{text.warning(warning)}</li>
            ))}
          </ul>
        </details>
      )}
    </>
  );
}

/** O que a análise escolhida encontrou. */
function Results(props: {
  caseId: string;
  run: Run;
  view: ParsedView;
  /** As outras análises com que se pode comparar. */
  others: JobView[];
  tab: Tab | null;
  onTab: (tab: Tab) => void;
  picked: Picked;
  onPick: Pick;
  onAnalyse: ((objectId: string) => void) | null;
  onTalks: (jobId: string) => void;
  onImages: (jobId: string) => void;
}) {
  const { caseId, view, others, onPick, run } = props;
  const { job } = view;
  const comparable = KINDS.filter((kind) => text.artifactCount(view.artifacts, kind, false) > 0);
  const compare = useCallback(
    (item: ArtifactView | null, readdressed: boolean) => {
      onPick("compare", item, readdressed);
    },
    [onPick],
  );
  const tabs: { id: Tab; content: ReactNode }[] = [];
  if (view.backup)
    tabs.push({
      id: "backup",
      content: <BackupFiles caseId={caseId} view={view} run={run} onAnalyse={props.onAnalyse} />,
    });
  else if (hasRecords(job.parser))
    tabs.push({
      id: "artifacts",
      content: (
        <Found
          caseId={caseId}
          view={view}
          chosen={props.picked.artifacts?.item?.id ?? null}
          onChoose={onPick}
          onTalks={
            hasTalks(job)
              ? () => {
                  props.onTalks(job.id);
                }
              : null
          }
          run={run}
        />
      ),
    });
  if (view.images)
    tabs.push({
      id: "images",
      content: (
        <>
          <p>{text.imageCounts(view.images)}</p>
          <p>{text.imagesHint}</p>
          {hasImages(job) && (
            <button
              type="button"
              onClick={() => {
                props.onImages(job.id);
              }}
            >
              <Icon name="image" />
              {text.showImages}
            </button>
          )}
        </>
      ),
    });
  tabs.push(
    { id: "summary", content: <Summary view={view} /> },
    { id: "tables", content: <Tables caseId={caseId} view={view} run={run} /> },
  );
  if (!view.backup && hasRecords(job.parser) && others.length > 0 && comparable.length > 0)
    tabs.push({
      id: "compare",
      content: (
        <Compare
          caseId={caseId}
          jobId={job.id}
          others={others}
          kinds={comparable}
          chosen={props.picked.compare?.item?.id ?? null}
          onChoose={compare}
          run={run}
        />
      ),
    });
  return (
    <Tabs
      label={text.results}
      tabs={tabs}
      chosen={tabs.find(({ id }) => id === props.tab)?.id ?? tabs[0]?.id ?? "summary"}
      onChoose={props.onTab}
    />
  );
}

/** As análises do caso, uma por ficheiro lido, e o que cada uma encontrou. */
export function AnalysisPanel(props: {
  caseId: string;
  jobs: JobView[];
  activity: Activity | null;
  /** Pode começar e parar análises. */
  canAnalyse: boolean;
  /** Analisar um ficheiro de um backup. `null` se agora não se pode. */
  onAnalyse: ((objectId: string) => void) | null;
  run: Run;
  onCancelled: () => Promise<void>;
  /** Ver as conversas, ou as imagens, desta análise. */
  onTalks: (jobId: string) => void;
  onImages: (jobId: string) => void;
}) {
  const { caseId, jobs, activity, run } = props;
  const [jobId, setJobId] = useState<string | null>(null);
  const [tab, setTab] = useState<Tab | null>(null);
  // Por análise: a resposta que chega depois de se mudar para outra não fica ao lado dela.
  const [picks, setPicks] = useState<Record<string, Picked>>({});
  // A lista vem da mais recente para a mais antiga. Uma identificação e uma comparação têm muitas
  // partes, e o que dizem está na Evidência e nas Imagens.
  const proposed = jobs.find(({ parser }) => !inBatches(parser)) ?? jobs[0];
  const job = useChosenJob("analyses", jobs, jobId, setJobId, proposed);
  const seen = job?.id ?? "";
  const picked = picks[seen] ?? {};
  const { view, error, retry } = useJob("analyses", caseId, job, run);
  const pick = useCallback<Pick>(
    (from, item, readdressed) => {
      setPicks((last) => ({ ...last, [seen]: { ...last[seen], [from]: { item, readdressed } } }));
    },
    [seen],
  );

  const running =
    (activity?.kind === "ANALYSIS" ||
      activity?.kind === "IDENTIFICATION" ||
      activity?.kind === "COMPARISON") &&
    activity.caseId === caseId;
  // Sem outro escolhido, é o primeiro separador que se vê.
  const first: Tab = view && !view.backup && hasRecords(view.job.parser) ? "artifacts" : "summary";
  const chosen = picked[tab ?? first];
  return (
    <>
      {running && <Progress activity={activity} />}
      {running && props.canAnalyse && (
        <CredentialsForm
          title={text.cancel}
          submit={text.cancel}
          onValues={async () => {
            const failure = await run("cancel_job", { caseId });
            if (failure === null) await props.onCancelled();
            return failure;
          }}
        >
          <p>{text.cancelHint}</p>
        </CredentialsForm>
      )}
      {job === undefined ? (
        <Empty icon="analyses">
          <p>{props.canAnalyse ? text.emptyHint : text.empty}</p>
        </Empty>
      ) : (
        <Workbench
          left={{
            label: text.list,
            children: (
              <ul className="list" aria-label={text.list}>
                {jobs.map((one) => {
                  const badge = text.badge(one);
                  return (
                    <li key={one.id}>
                      <button
                        type="button"
                        aria-current={one.id === job.id ? "true" : undefined}
                        onClick={() => {
                          if (one.id === job.id) return;
                          setJobId(one.id);
                          setTab(null);
                          setPicks({});
                        }}
                      >
                        <span className="free">{text.title(one)}</span>
                        <Badge tone={badge.tone}>{badge.label}</Badge>
                      </button>
                    </li>
                  );
                })}
              </ul>
            ),
          }}
          // Só ao lado de registos. Uma nota a meio fica guardada, mesmo que ele feche.
          right={
            chosen && {
              label: text.detail,
              children: <Inspector item={chosen.item} readdressed={chosen.readdressed} />,
            }
          }
        >
          <div className="pad">
            <h5 className="free">{text.title(job)}</h5>
            {job.status === "RUNNING" && <p>{text.statusOf(job)}</p>}
            <JobAlerts job={job} />
            {error !== null && <Unread error={error} onRetry={retry} />}
            {job.status !== "RUNNING" && view === null && error === null && (
              <p role="status">{text.loading}</p>
            )}
          </div>
          {view && (
            <Results
              key={job.id}
              caseId={caseId}
              run={run}
              view={view}
              others={jobs.filter(
                ({ id, parser, status }) =>
                  id !== job.id && hasRecords(parser) && status !== "RUNNING",
              )}
              tab={tab}
              onTab={setTab}
              picked={picked}
              onPick={pick}
              onAnalyse={activity === null ? props.onAnalyse : null}
              onTalks={props.onTalks}
              onImages={props.onImages}
            />
          )}
        </Workbench>
      )}
    </>
  );
}
