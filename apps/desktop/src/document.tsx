import { type ReactNode, useCallback, useEffect, useState } from "react";

import type { Activity, DocumentTotalsView, DocumentView, FileTotalsView } from "./generated";
import { type Batches, BatchSection, told } from "./identify";
import { messages } from "./messages";
import type { Run } from "./run";
import { Facts, Icon, type Tone } from "./ui";

const totals = messages.evidence.documents;
const text = messages.evidence.document;

/** O texto dos documentos de uma importação: o botão que o lê, e o que se leu. O que é zero não se mostra. */
export function Documents(props: {
  caseId: string;
  sessionId: string;
  files: FileTotalsView;
  documents: DocumentTotalsView;
  activity: Activity | null;
  /** `null` se esta pessoa não o pode fazer neste caso. */
  onStart: Batches["onStart"] | null;
  onStop: Batches["onStop"];
}) {
  const { files, documents: found, ...batch } = props;
  const unidentified = files.pending + files.notOpened + files.noKey;
  if (files.identified + unidentified === 0) return null;
  const facts: [string, ReactNode][] = [];
  const count = (name: string, value: number) => {
    if (value > 0) facts.push([name, totals.count(value)]);
  };
  const tell = (name: string, tone: Tone, value: number, hint: string) => {
    if (value > 0) facts.push([name, told(tone, value, hint)]);
  };
  count(totals.read, found.read);
  tell(totals.empty, "info", found.empty, totals.emptyHint);
  tell(totals.listed, "info", found.listed, totals.listedHint);
  // Os ilegíveis têm a sua própria linha. A meio, faltar algum é o normal.
  if (batch.activity?.kind !== "DOCUMENTS" && found.pending > found.unreadable) {
    facts.push([
      totals.pending,
      <>
        {totals.count(found.pending)} <small>{messages.evidence.identify.pendingHint}</small>
      </>,
    ]);
  } else count(totals.pending, found.pending);
  tell(totals.encrypted, "info", found.encrypted, totals.encryptedHint);
  tell(totals.cut, "warn", found.cut, totals.cutHint);
  tell(totals.damaged, "warn", found.damaged, totals.damagedHint);
  tell(totals.unreadable, "warn", found.unreadable, totals.unreadableHint);
  tell(totals.unsupported, "info", found.unsupported, totals.unsupportedHint);
  tell(totals.archives, "info", found.archives, totals.archivesHint);
  tell(totals.unrecognised, "info", found.unrecognised, totals.unrecognisedHint);
  return (
    <BatchSection {...batch} kind="DOCUMENTS" pending={found.pending} text={totals}>
      {unidentified > 0 && (
        <p className="partial">
          <Icon name="warn" />
          {totals.unidentified(unidentified)}
        </p>
      )}
      {facts.length > 0 ? <Facts facts={facts} /> : files.identified > 0 && <p>{totals.nothing}</p>}
    </BatchSection>
  );
}

/**
 * O texto de um ficheiro, ou o que há dentro de um ZIP, aos poucos. É sempre texto, e nunca HTML. Cada ficheiro tem o
 * seu: quem o mostra dá-lhe uma `key`.
 */
export function DocumentText({ caseId, objectId, run }: { caseId: string; objectId: string; run: Run }) {
  const [view, setView] = useState<DocumentView | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const read = useCallback(
    (after: number) =>
      run("get_document", { caseId, objectId, after }, (page) => {
        setView((last) =>
          last === null || after === 0
            ? page
            : {
                ...page,
                metadata: last.metadata,
                text: [...last.text, ...page.text],
                listed: [...last.listed, ...page.listed],
              },
        );
      }),
    [caseId, objectId, run],
  );
  useEffect(() => {
    void read(0).then(setError);
  }, [read]);

  if (error !== null && view === null) return <p role="alert">{error}</p>;
  if (view === null || view.state === "NOT_A_DOCUMENT") return null;
  const { state, format, more } = view;
  const archive = format === "ZIP";
  const parts = text.parts.get(format ?? "");
  // O que o programa reparou no ficheiro, e não o que ele diz de si.
  const noticed = view.metadata.filter(({ name }) => text.noticed.has(name));
  const own = view.metadata.filter(({ name }) => !text.noticed.has(name));
  const facts: [string, ReactNode][] = own.map(({ name, value }) => [text.metadata.get(name) ?? name, value]);
  if (parts && view.parts !== null) facts.unshift([parts, totals.count(view.parts)]);
  if (archive && state === "READ") facts.unshift([text.entries, totals.count(view.entries)]);
  const said = text.states[state];
  const limits = text.limits.get(format ?? "");
  return (
    <section aria-label={archive ? text.list : text.title}>
      <h6>{archive ? text.list : text.title}</h6>
      {said !== null && <p>{said}</p>}
      {view.cut && <p role="alert" className="caution">{text.cut}</p>}
      {view.damaged && <p role="alert" className="caution">{text.damaged}</p>}
      {view.overlaps && <p role="alert" className="caution">{text.overlaps}</p>}
      {noticed.map(({ name, value }) => (
        <p key={name + value} role="alert" className="caution">{text.noticed.get(name)?.(value)}</p>
      ))}
      {view.empty && <p>{format === "PDF" ? text.scanned : text.empty}</p>}
      {view.text.some((piece) => piece.text.includes("\uFFFD")) && (
        <p role="alert" className="caution">{text.unknownLetters}</p>
      )}
      {archive && state === "READ" && view.entries === 0 && <p>{text.emptyArchive}</p>}
      {facts.length > 0 && <Facts facts={facts} />}
      {own.length > 0 && <p>{text.metadataHint}</p>}
      {state === "READ" && format === "DOCX" && view.parts === null && !view.empty && <p>{text.noPages}</p>}
      {state === "READ" && limits && (
        <p>
          <small>{limits}</small>
        </p>
      )}
      {view.text.map((piece) => (
        <figure key={piece.id} className="passage">
          <figcaption>{text.place(piece)}</figcaption>
          <pre dir="auto" className="words">{piece.text}</pre>
        </figure>
      ))}
      {view.listed.length > 0 && (
        <ul className="entries">
          {view.listed.map((entry) => (
            <li key={entry.id}>
              <bdi>
                <code>{entry.name}</code>
              </bdi>
              <small>{text.entry(entry)}</small>
            </li>
          ))}
        </ul>
      )}
      {error !== null && <p role="alert">{error}</p>}
      {more !== null && (
        <button
          type="button"
          aria-disabled={busy}
          onClick={() => {
            if (busy) return;
            setBusy(true);
            void read(more).then((failure) => {
              setError(failure);
              setBusy(false);
            });
          }}
        >
          {text.more}
        </button>
      )}
    </section>
  );
}
