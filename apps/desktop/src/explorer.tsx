import { useState } from "react";

import { AnalysisPanel } from "./analysis";
import { ConversationsPanel } from "./conversations";
import { Gallery } from "./gallery";
import type { Activity, ImportView, JobView } from "./generated";
import { LinksPanel } from "./links";
import { Screen, useNavigation } from "./menu";
import { hasRecords, messages } from "./messages";
import type { Run } from "./run";
import { SearchPanel } from "./search";
import { TimelinePanel } from "./timeline";
import { Empty } from "./ui";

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
  /** Resumir as imagens do caso, para se compararem, e parar. */
  onCompare: () => Promise<string | null>;
  onStop: () => Promise<string | null>;
  onCancelled: () => Promise<void>;
}) {
  const { caseId, jobs, run } = props;
  const { go } = useNavigation();
  const allowed = props.canAnalyse && props.open;
  // As conversas e as imagens são de uma análise de cada vez.
  const [talks, setTalks] = useState<string | null>(null);
  const [images, setImages] = useState<string | null>(null);
  return (
    <>
      <Screen place="search">
        {jobs.some((job) => hasRecords(job.parser) && job.status !== "RUNNING") ? (
          <SearchPanel caseId={caseId} imports={props.imports} jobs={jobs} run={run} />
        ) : (
          <Empty icon="search">
            <p>{messages.search.nothingYet}</p>
          </Empty>
        )}
      </Screen>
      <Screen place="timeline">
        <TimelinePanel caseId={caseId} imports={props.imports} run={run} />
      </Screen>
      <Screen place="links">
        <LinksPanel caseId={caseId} imports={props.imports} run={run} />
      </Screen>
      <Screen place="conversations">
        <ConversationsPanel caseId={caseId} jobs={jobs} jobId={talks} onJob={setTalks} run={run} />
      </Screen>
      <Screen place="images">
        <Gallery
          caseId={caseId}
          jobs={jobs}
          jobId={images}
          onJob={setImages}
          comparing={{
            activity: props.activity,
            onStart: allowed ? props.onCompare : null,
            onStop: props.onStop,
            among: props.imports
              .filter(({ voided }) => voided === null)
              .map(({ sessionId }) => sessionId)
              .join(),
          }}
          run={run}
        />
      </Screen>
      <Screen place="analyses">
        <AnalysisPanel
          caseId={caseId}
          jobs={jobs}
          activity={props.activity}
          canAnalyse={props.canAnalyse}
          onAnalyse={allowed ? props.onAnalyse : null}
          run={run}
          onCancelled={props.onCancelled}
          onTalks={(jobId) => {
            setTalks(jobId);
            go("conversations");
          }}
          onImages={(jobId) => {
            setImages(jobId);
            go("images");
          }}
        />
      </Screen>
    </>
  );
}
