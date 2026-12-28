import { useState } from "react";

import type { CellView, ParsedView, RowView, TableView } from "./generated";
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

/** Todas as linhas que se leram, tal como estão no ficheiro. */
export function Tables({ caseId, view, run }: { caseId: string; view: ParsedView; run: Run }) {
  const [shown, setShown] = useState<Shown | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);

  const show = async (table: TableView, lost: boolean, rows: RowView[]) => {
    if (busy) return;
    setBusy(true);
    setError(
      await run(
        "list_job_rows",
        { caseId, jobId: view.job.id, table: table.position, lost, after: rows.at(-1)?.id ?? 0 },
        (page) => {
          setShown({ table, lost, rows: [...rows, ...page] });
        },
      ),
    );
    setBusy(false);
  };

  return (
    <>
      {error !== null && <p role="alert">{error}</p>}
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
                          void show(table, lost, []);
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
      {shown && (
        <Rows
          shown={shown}
          onMore={() => {
            void show(shown.table, shown.lost, shown.rows);
          }}
        />
      )}
    </>
  );
}
