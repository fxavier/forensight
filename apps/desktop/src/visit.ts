import { useEffect, useEffectEvent, useRef, useState } from "react";

import type { JobView, ParsedView } from "./generated";
import { type Place, useNavigation } from "./menu";
import type { Run } from "./run";

/** Corre uma vez, quando se vê o ecrã pela primeira vez: abrir um caso não pede o que talvez ninguém vá ver. */
export function useFirstVisit(place: Place, load: () => void) {
  const here = useNavigation().place === place;
  const done = useRef(false);
  const arrive = useEffectEvent(load);
  useEffect(() => {
    if (!here || done.current) return;
    done.current = true;
    arrive();
  }, [here]);
}

/** O que uma análise acabada encontrou, pedido só com o ecrã à vista. A resposta de outra nunca fica no lugar desta. */
export function useJob(place: Place, caseId: string, job: JobView | undefined, run: Run) {
  const here = useNavigation().place === place;
  const [answer, setAnswer] = useState<{
    key: string;
    view: ParsedView | null;
    error: string | null;
  } | null>(null);
  const jobId = job?.id;
  const key = job === undefined || job.status === "RUNNING" ? null : `${job.id} ${job.status}`;
  const known = answer !== null && answer.key === key;
  useEffect(() => {
    if (!here || known || key === null || jobId === undefined) return;
    let wanted = true;
    let view: ParsedView | null = null;
    void run("get_job", { caseId, jobId }, (next) => {
      view = next;
    }).then((error) => {
      if (wanted) setAnswer({ key, view, error });
    });
    return () => {
      wanted = false;
    };
  }, [here, known, key, caseId, jobId, run]);
  return {
    view: known ? answer.view : null,
    error: known ? answer.error : null,
    retry: () => {
      setAnswer(null);
    },
  };
}

/**
 * A análise à vista: a escolhida, ou a proposta. A primeira que se vê fica escolhida, para outra que chegue
 * entretanto não a trocar debaixo de quem está a ler.
 */
export function useChosenJob(
  place: Place,
  jobs: JobView[],
  jobId: string | null,
  onJob: (jobId: string) => void,
  proposed: JobView | undefined,
): JobView | undefined {
  const here = useNavigation().place === place;
  const job = jobs.find(({ id }) => id === jobId) ?? proposed;
  const id = job?.id;
  useEffect(() => {
    if (here && id !== undefined && id !== jobId) onJob(id);
  }, [here, id, jobId, onJob]);
  return job;
}

/** A que tem mais. Com o mesmo, a primeira, que é a mais recente. */
export function most(jobs: JobView[], count: (job: JobView) => number): JobView | undefined {
  return jobs.reduce<JobView | undefined>(
    (best, job) => (best === undefined || count(job) > count(best) ? job : best),
    undefined,
  );
}
