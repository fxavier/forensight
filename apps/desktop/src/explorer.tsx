import { AnalysisPanel } from "./analysis";
import { Bookmarking } from "./bookmark";
import type { Activity, ImportView, JobView } from "./generated";
import { Viewing } from "./media";
import { Screen } from "./menu";
import { hasRecords, messages } from "./messages";
import type { Run } from "./run";
import { SearchPanel } from "./search";

/** Os ecrãs onde se vê o que as análises encontraram. */
export function Explorer(props: {
  caseId: string;
  jobs: JobView[];
  imports: ImportView[];
  activity: Activity | null;
  /** Esta pessoa pode analisar e marcar, se o caso estiver aberto. */
  canAnalyse: boolean;
  open: boolean;
  run: Run;
  onAnalyse: (objectId: string) => void;
  onCancelled: () => Promise<void>;
}) {
  const { caseId, jobs, run } = props;
  const allowed = props.canAnalyse && props.open;
  return (
    <Bookmarking caseId={caseId} allowed={allowed} run={run}>
      <Viewing caseId={caseId} run={run}>
        <Screen place="analyses">
          <AnalysisPanel
            caseId={caseId}
            jobs={jobs}
            activity={props.activity}
            canAnalyse={props.canAnalyse}
            onAnalyse={allowed ? props.onAnalyse : null}
            run={run}
            onCancelled={props.onCancelled}
          />
        </Screen>
        <Screen place="search">
          {jobs.some((job) => hasRecords(job.parser) && job.status !== "RUNNING") ? (
            <SearchPanel caseId={caseId} imports={props.imports} run={run} />
          ) : (
            <p>{messages.search.nothingYet}</p>
          )}
        </Screen>
      </Viewing>
    </Bookmarking>
  );
}
