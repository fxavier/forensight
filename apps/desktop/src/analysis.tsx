import { useState } from "react";

import { CredentialsForm } from "./form";
import { Progress } from "./evidence";
import type {
  Activity,
  CellView,
  JobView,
  ParsedView,
  RowView,
  TableView,
} from "./generated";
import { messages } from "./messages";
import type { Run } from "./run";

const text = messages.analysis;

/** As linhas à vista: as vivas ou as outras, nunca juntas. */
interface Shown {
  table: TableView;
  lost: boolean;
  rows: RowView[];
}

const total = (table: TableView, lost: boolean) =>
  lost ? table.lost : table.live;

function Cell({ value }: { value: CellView }) {
  return (
    <td className="free">
      {text.cell(value)}
      {value.cut && <small> {text.cut(value.size)}</small>}
    </td>
  );
}

function Rows(props: { shown: Shown; onMore: () => void }) {
  const { table, lost, rows } = props.shown;
  const width = Math.max(
    table.columns?.length ?? 0,
    ...rows.map((row) => row.values.length),
  );
  const columns = Array.from(
    { length: width },
    (_, index) => table.columns?.[index] ?? text.value(index + 1),
  );
  const left = total(table, lost) - rows.length;
  const hidden = Math.max(
    table.hiddenColumns,
    ...rows.map((row) => row.hiddenValues),
  );
  return (
    <>
      <h6>{text.rowsOf(table, lost)}</h6>
      {lost && <p>{text.lostHint}</p>}
      {hidden > 0 && <p>{text.hidden(hidden)}</p>}
      <div className="scroll" tabIndex={0} role="group" aria-label={text.rowsOf(table, lost)}>
        <table>
          <thead>
            <tr>
              <th scope="col">{text.row}</th>
              <th scope="col">{text.origin}</th>
              {columns.map((column, index) => (
                <th key={index} scope="col">
                  {column}
                </th>
              ))}
            </tr>
          </thead>
          <tbody>
            {rows.map((row) => (
              <tr key={row.id}>
                <th scope="row">{row.number ?? text.noNumber}</th>
                <td>
                  {text.originOf(row)}
                  <br />
                  <small>{text.place(row)}</small>
                </td>
                {row.values.map((value, index) => (
                  <Cell key={index} value={value} />
                ))}
              </tr>
            ))}
          </tbody>
        </table>
      </div>
      {left > 0 && (
        <button type="button" onClick={props.onMore}>
          {text.more(left)}
        </button>
      )}
    </>
  );
}

/** O que uma análise encontrou. */
function Results(props: {
  view: ParsedView;
  shown: Shown | null;
  onShow: (table: TableView, lost: boolean) => void;
  onMore: () => void;
}) {
  const { view, shown } = props;
  const serious = view.warnings.filter(({ gap }) => gap);
  const harmless = view.warnings.filter(({ gap }) => !gap);
  return (
    <>
      <p>
        {text.readBy(view.job)}{" "}
        <code className="hash">{view.job.moduleSha256}</code>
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
      {view.tables.length === 0 ? (
        <p>{text.noTables}</p>
      ) : (
        <table>
          <thead>
            <tr>
              <th scope="col">{text.table}</th>
              <th scope="col">{text.live}</th>
              <th scope="col">{text.lost}</th>
            </tr>
          </thead>
          <tbody>
            {view.tables.map((table) => (
              <tr key={String(table.position)}>
                <th scope="row" className="free">
                  {text.tableName(table)}
                </th>
                {[false, true].map((lost) => (
                  <td key={String(lost)}>
                    {total(table, lost) === 0 ? (
                      text.count(0)
                    ) : (
                      <button
                        type="button"
                        aria-label={text.rowsOf(table, lost)}
                        onClick={() => {
                          props.onShow(table, lost);
                        }}
                      >
                        {text.count(total(table, lost))}
                      </button>
                    )}
                  </td>
                ))}
              </tr>
            ))}
          </tbody>
        </table>
      )}
      {shown && <Rows shown={shown} onMore={props.onMore} />}
    </>
  );
}

/** As análises do caso e o que cada uma encontrou. */
export function AnalysisPanel(props: {
  caseId: string;
  jobs: JobView[];
  activity: Activity | null;
  /** Pode começar e parar análises. */
  canAnalyse: boolean;
  run: Run;
  onCancelled: () => Promise<void>;
}) {
  const { caseId, jobs, activity, run } = props;
  const [view, setView] = useState<ParsedView | null>(null);
  const [shown, setShown] = useState<Shown | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);

  const execute = async (work: () => Promise<string | null>) => {
    if (busy) return;
    setError(null);
    setBusy(true);
    const failure = await work();
    setBusy(false);
    setError(failure);
  };

  const open = (jobId: string) =>
    execute(() =>
      run("get_job", { caseId, jobId }, (next) => {
        setView(next);
        setShown(null);
      }),
    );

  const show = (jobId: string, table: TableView, lost: boolean, rows: RowView[]) =>
    execute(() =>
      run(
        "list_job_rows",
        { caseId, jobId, table: table.position, lost, after: rows.at(-1)?.id ?? 0 },
        (page) => {
          setShown({ table, lost, rows: [...rows, ...page] });
        },
      ),
    );

  const running =
    activity?.kind === "ANALYSIS" &&
    jobs.some(({ status }) => status === "RUNNING");
  return (
    <>
      <h5>{text.heading}</h5>
      {error !== null && <p role="alert">{error}</p>}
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
      {jobs.length === 0 && (
        <p>{props.canAnalyse ? text.emptyHint : text.empty}</p>
      )}
      {jobs.map((job) => {
        const opened = view?.job.id === job.id;
        return (
          <section key={job.id} className="wide">
            <h6 className="free">{text.title(job)}</h6>
            <p
              role={
                job.status === "RUNNING" || (job.status === "COMPLETED" && !job.gaps)
                  ? undefined
                  : "alert"
              }
            >
              {text.statusOf(job)}
            </p>
            {job.wal === "UNAVAILABLE" && <p role="alert">{text.walUnavailable}</p>}
            {job.journal && <p>{text.journal}</p>}
            {job.status !== "RUNNING" && (
              <button
                type="button"
                aria-expanded={opened}
                aria-label={`${opened ? text.close : text.open} ${text.title(job)}`}
                onClick={() => {
                  if (opened) setView(null);
                  else void open(job.id);
                }}
              >
                {opened ? text.close : text.open}
              </button>
            )}
            {opened && (
              <Results
                view={view}
                shown={shown}
                onShow={(table, lost) => {
                  void show(job.id, table, lost, []);
                }}
                onMore={() => {
                  if (shown) {
                    void show(job.id, shown.table, shown.lost, shown.rows);
                  }
                }}
              />
            )}
          </section>
        );
      })}
    </>
  );
}
