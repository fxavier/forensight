import { useCallback, useState } from "react";

import { ChoiceField, CredentialsForm } from "./form";
import type { ArtifactKind, ArtifactView, ComparisonView, JobView } from "./generated";
import { messages } from "./messages";
import { Records } from "./records";
import type { Run } from "./run";

const text = messages.analysis;

/** O que está na base desta cópia e falta na de outra. */
export function Compare(props: {
  caseId: string;
  jobId: string;
  others: JobView[];
  kinds: ArtifactKind[];
  chosen: number | null;
  /** `readdressed` se na outra cópia há uma parecida. */
  onChoose: (item: ArtifactView | null, readdressed: boolean) => void;
  run: Run;
}) {
  const { caseId, jobId, others, run } = props;
  const [shown, setShown] = useState<
    (ComparisonView & { kind: ArtifactKind; other: JobView }) | null
  >(null);
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const { onChoose } = props;
  const readdressed = shown?.readdressed;
  const choose = useCallback(
    (item: ArtifactView) => {
      onChoose(item, readdressed?.includes(item.id) ?? false);
    },
    [onChoose, readdressed],
  );

  const compare = (kind: ArtifactKind, other: JobView, found: ArtifactView[]) =>
    run(
      "compare_artifacts",
      { caseId, jobId, otherJobId: other.id, kind, skip: found.length },
      (page) => {
        const [first] = page.artifacts;
        if (found.length === 0) onChoose(first ?? null, page.readdressed.includes(first?.id ?? -1));
        setShown((before) => ({
          ...page,
          kind,
          other,
          artifacts: [...found, ...page.artifacts],
          readdressed: [...(found.length > 0 ? (before?.readdressed ?? []) : []), ...page.readdressed],
        }));
      },
    );

  return (
    <>
      <CredentialsForm
        title={text.compare}
        submit={text.compare}
        onValues={async (values) => {
          const other = others.find(({ id }) => id === values.get("other"));
          const kind = props.kinds.find((kind) => kind === values.get("kind"));
          if (other === undefined || kind === undefined) return text.chooseBoth;
          setShown(null);
          onChoose(null, false);
          setError(null);
          return compare(kind, other, []);
        }}
      >
        <p>{text.compareHint}</p>
        <ChoiceField
          name="other"
          label={text.otherCopy}
          choose={text.chooseCopy}
          hint={text.otherCopyHint}
          options={others.map((job) => ({ id: job.id, label: text.title(job) }))}
        />
        <ChoiceField
          name="kind"
          label={text.compareKind}
          choose={text.chooseKind}
          hint={text.compareKindHint}
          options={props.kinds.map((kind) => ({ id: kind, label: text.kinds[kind] }))}
        />
      </CredentialsForm>
      {error !== null && <p role="alert">{error}</p>}
      {shown?.otherTotal === 0 && <p role="alert">{text.otherEmpty}</p>}
      {shown && !shown.otherRead && <p role="alert">{text.otherNotRead}</p>}
      {shown && shown.readdressedTotal > 0 && (
        <p role="alert">{text.readdressedTotal(shown.readdressedTotal)}</p>
      )}
      {shown && (
        <>
          <h6 className="free">{text.compared(shown.kind, shown.total, text.title(shown.other))}</h6>
          <p>{text.comparedHint}</p>
          {shown.artifacts.length > 0 && (
            <Records
              kind={shown.kind}
              readdressed={shown.readdressed}
              label={text.compared(shown.kind, shown.total, text.title(shown.other))}
              found={shown.artifacts}
              chosen={props.chosen}
              onChoose={choose}
              left={shown.total - shown.artifacts.length}
              onMore={() => {
                if (busy) return;
                setBusy(true);
                void compare(shown.kind, shown.other, shown.artifacts).then((failure) => {
                  setError(failure);
                  setBusy(false);
                });
              }}
            />
          )}
        </>
      )}
    </>
  );
}
