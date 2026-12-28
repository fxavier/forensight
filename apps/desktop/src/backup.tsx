import { useState } from "react";

import { COMPANION } from "./evidence";
import { CredentialsForm, TextField } from "./form";
import type { BackupFileView, ParsedView } from "./generated";
import { Missing } from "./job";
import { messages } from "./messages";
import type { Run } from "./run";

const text = messages.analysis;

/** Os ficheiros de um backup de iPhone, com o nome que tinham no telefone. */
export function BackupFiles(props: {
  caseId: string;
  view: ParsedView;
  run: Run;
  onAnalyse: ((objectId: string) => void) | null;
}) {
  const { caseId, view, run, onAnalyse } = props;
  const [shown, setShown] = useState<{
    search: string;
    lost: boolean;
    total: number;
    files: BackupFileView[];
  } | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);

  const show = async (search: string, lost: boolean, files: BackupFileView[]) => {
    if (busy) return;
    setBusy(true);
    const failure = await run(
      "list_backup_files",
      { caseId, jobId: view.job.id, search, lost, skip: files.length },
      (page) => {
        setShown({ search, lost, total: page.total, files: [...files, ...page.files] });
      },
    );
    setError(failure);
    setBusy(false);
  };

  if (view.backup === null) return null;
  const { encrypted, files, lostFiles } = view.backup;
  const left = shown === null ? 0 : shown.total - shown.files.length;
  const label = shown === null ? "" : text.backupShown(shown.search, shown.lost, shown.total);
  return (
    <>
      <p>{text.backupSummary(encrypted, files)}</p>
      <Missing notes={view.artifactNotes} />
      {error !== null && <p role="alert">{error}</p>}
      <CredentialsForm
        title={text.findFiles}
        submit={text.find}
        onValues={async (values) => {
          await show(values.get("search") ?? "", false, []);
          return null;
        }}
      >
        <TextField name="search" label={text.fileName} hint={text.fileNameHint} />
      </CredentialsForm>
      <p>
        {text.shortcuts.map(([name, search]) => (
          <button
            key={search}
            type="button"
            onClick={() => {
              void show(search, false, []);
            }}
          >
            {name}
          </button>
        ))}
        {lostFiles > 0 && (
          <button
            type="button"
            onClick={() => {
              void show("", true, []);
            }}
          >
            {text.lostFiles(lostFiles)}
          </button>
        )}
      </p>
      {shown && <p role="status">{label}</p>}
      {shown?.lost && <p>{text.lostFilesHint}</p>}
      {shown && shown.files.length > 0 && (
        <div className="scroll" tabIndex={0} role="group" aria-label={label}>
          <table>
            <thead>
              <tr>
                <th scope="col">{messages.evidence.file}</th>
                <th scope="col">{text.domain}</th>
                <th scope="col">{text.modified}</th>
                <th scope="col">{text.size}</th>
                <th scope="col">{messages.evidence.result}</th>
              </tr>
            </thead>
            <tbody>
              {shown.files.map(({ id, path, domain, objectId, sizeBytes, modifiedMs }) => (
                <tr key={id}>
                  <th scope="row" className="free">
                    {path}
                  </th>
                  <td className="free">{domain}</td>
                  <td>{modifiedMs === null ? text.unknownNumber : text.timeOf(modifiedMs)}</td>
                  <td>{sizeBytes === null ? text.unknownNumber : text.bytes(sizeBytes)}</td>
                  <td>
                    {objectId === null
                      ? sizeBytes === 0
                        ? text.fileEmpty
                        : text.fileMissing
                      : onAnalyse &&
                        !COMPANION.test(path) && (
                          <button
                            type="button"
                            aria-label={`${text.analyse} ${path}`}
                            onClick={() => {
                              onAnalyse(objectId);
                            }}
                          >
                            {text.analyse}
                          </button>
                        )}
                  </td>
                </tr>
              ))}
            </tbody>
          </table>
        </div>
      )}
      {shown && left > 0 && (
        <button
          type="button"
          onClick={() => {
            void show(shown.search, shown.lost, shown.files);
          }}
        >
          {text.more(left)}
        </button>
      )}
    </>
  );
}
