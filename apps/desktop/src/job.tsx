import { useId } from "react";

import type { ArtifactNoteView, JobView } from "./generated";
import { messages } from "./messages";
import { Badge } from "./ui";

const text = messages.analysis;

/** De que análise é o que se vê, e se ela leu tudo. */
export function JobChoice(props: {
  jobs: JobView[];
  job: JobView;
  onJob: (jobId: string) => void;
}) {
  const { jobs, job } = props;
  const id = useId();
  const badge = text.badge(job);
  return (
    <div className="pick">
      <label htmlFor={id}>{text.whichJob}</label>
      <select
        id={id}
        value={job.id}
        onChange={(event) => {
          props.onJob(event.currentTarget.value);
        }}
      >
        {jobs.map((one) => (
          <option key={one.id} value={one.id}>
            {text.title(one)}
          </option>
        ))}
      </select>
      <Badge tone={badge.tone}>{badge.label}</Badge>
    </div>
  );
}

/** Uma análise que não se conseguiu abrir. */
export function Unread({ error, onRetry }: { error: string; onRetry: () => void }) {
  return (
    <>
      <p role="alert">{error}</p>
      <button type="button" onClick={onRetry}>
        {text.again}
      </button>
    </>
  );
}

/** O que pode faltar numa análise. */
export function JobAlerts({ job }: { job: JobView }) {
  const whole = job.status === "RUNNING" || (job.status === "COMPLETED" && !job.gaps);
  return (
    <>
      {!whole && <p role="alert">{text.statusOf(job)}</p>}
      {job.wal === "UNAVAILABLE" && <p role="alert">{text.walUnavailable}</p>}
      {job.journal === "UNAVAILABLE" && <p role="alert">{text.journal}</p>}
      {job.parser === "sqlite" && !job.versionsSearched && <p>{text.versionsNotSearched}</p>}
    </>
  );
}

/** O que não se conseguiu tirar de uma análise. */
export function Missing({ notes }: { notes: ArtifactNoteView[] }) {
  const missing = notes.filter((note) => !text.isInformation(note));
  return (
    missing.length > 0 && (
      <ul role="alert" className="free">
        {missing.map((note) => (
          <li key={note.code + note.subject}>{text.artifactNote(note)}</li>
        ))}
      </ul>
    )
  );
}
