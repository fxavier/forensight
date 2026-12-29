import { type ReactNode, useEffect, useRef } from "react";

import { CredentialsForm } from "./form";
import type { Activity, FileTotalsView } from "./generated";
import { messages } from "./messages";
import { Progress } from "./progress";
import { Badge, Facts, Icon, type Tone } from "./ui";

const text = messages.evidence.identify;

/** Os trabalhos que leem muitos ficheiros de uma importação, ou do caso, por partes. */
type BatchKind = "IDENTIFICATION" | "DOCUMENTS" | "COMPARISON";

/** O que está a correr lê os ficheiros deste caso, por partes, e não os de outro. */
export const isInBatches = (
  caseId: string,
  activity: Activity | null,
): activity is Activity & { kind: BatchKind } =>
  (activity?.kind === "IDENTIFICATION" || activity?.kind === "DOCUMENTS" || activity?.kind === "COMPARISON") &&
  activity.caseId === caseId;

/** Uma análise de muitos ficheiros: o que ela diz está na Evidência, ou nas Imagens. */
export const readsMany = (parser: string) =>
  parser === "signature" || parser === "documents" || parser === "likeness";

/** O que se pede. Cada um devolve o erro, ou `null`. */
export interface Batches {
  onStart: (sessionId: string) => Promise<string | null>;
  onStop: () => Promise<string | null>;
}

/** Quantos, e o que isso quer dizer. */
export const told = (tone: Tone, count: number, hint: string): ReactNode => (
  <>
    <Badge tone={tone}>{text.files(count)}</Badge> <small>{hint}</small>
  </>
);

/** O que se sabe dos ficheiros. O que é zero não se mostra. */
function Totals({ files, running }: { files: FileTotalsView; running: boolean }) {
  const { identified, empty } = files;
  const types: [string, ReactNode][] = [];
  const notes: [string, ReactNode][] = [];
  const count = (to: [string, ReactNode][], name: string, value: number) => {
    if (value > 0) to.push([name, text.count(value)]);
  };
  const tell = (name: string, tone: Tone, value: number, hint: string) => {
    if (value > 0) notes.push([name, told(tone, value, hint)]);
  };
  count(types, text.identified, identified);
  // Os ilegíveis têm a sua própria linha. A meio, faltar algum é o normal.
  if (identified > 0 && !running && files.pending > files.unreadable) {
    types.push([
      text.pending,
      <>
        {text.count(files.pending)} <small>{text.pendingHint}</small>
      </>,
    ]);
  } else count(types, text.pending, files.pending);
  for (const { category, count: value } of files.categories) {
    // Os vazios têm o seu próprio total.
    if (category !== "EMPTY") count(types, text.categories.get(category) ?? category, value);
  }
  count(types, text.empty, empty);
  count(notes, text.noExtension, files.noExtension);
  tell(text.mismatched, "info", files.mismatched, text.mismatchedHint(files.mismatched));
  tell(text.encrypted, "info", files.encrypted, text.encryptedHint);
  tell(text.possible, "info", files.possible, text.possibleHint);
  if (identified > empty && files.encrypted + files.possible === 0) {
    notes.push([
      text.cipher,
      <>
        {text.notSeen}. <small>{text.notSeenHint}</small>
      </>,
    ]);
  }
  tell(text.partial, "info", files.partial, text.partialHint(files.partial));
  tell(text.unreadable, "warn", files.unreadable, text.unreadableHint(files.unreadable));
  tell(text.notOpened, "info", files.notOpened, text.notOpenedHint(files.notOpened));
  tell(text.noKey, "info", files.noKey, text.noKeyHint(files.noKey));
  const left = files.pending + files.notOpened + files.noKey;
  return (
    <>
      {identified === 0 && <p>{text.none}</p>}
      {/* No mesmo sítio dos números: um número incompleto não pode parecer completo. */}
      {identified > 0 && left > 0 && (
        <p className="partial">
          <Icon name="warn" />
          {text.incomplete}
        </p>
      )}
      {types.length > 0 && <Facts facts={types} />}
      {notes.length > 0 && <Facts facts={notes} />}
    </>
  );
}

interface BatchProps {
  caseId: string;
  sessionId: string;
  activity: Activity | null;
  /** `null` se esta pessoa não o pode fazer neste caso. */
  onStart: Batches["onStart"] | null;
  onStop: Batches["onStop"];
}

/** Um trabalho por partes: o botão que o começa, o que o para, quanto falta e, em `children`, o que já se sabe. */
export function BatchSection(
  props: BatchProps & {
    kind: BatchKind;
    /** Quantos ficheiros se podem pedir agora. */
    pending: number;
    text: Record<
      "title" | "stop" | "stopHint" | "startHint" | "startLimits" | "startWaits" | "elsewhere",
      string
    > & { start: (count: number) => string };
    children: ReactNode;
  },
) {
  const { caseId, activity, onStart, pending, text } = props;
  const title = useRef<HTMLHeadingElement>(null);
  const free = activity === null;
  const running = isInBatches(caseId, activity) && activity.kind === props.kind;
  const offered = free && pending > 0;
  // O botão que se carregou desaparece: o foco passa para o título, a não ser que já esteja noutro sítio.
  const acted = useRef(false);
  useEffect(() => {
    if (acted.current && document.activeElement === document.body) title.current?.focus();
    acted.current = false;
  }, [free, offered]);
  const act = async (work: () => Promise<string | null>) => {
    acted.current = true;
    const failure = await work();
    if (failure !== null) acted.current = false;
    return failure;
  };
  return (
    <>
      <h6 ref={title} tabIndex={-1}>
        {text.title}
      </h6>
      {/* O botão vem antes dos números e das explicações: no fim deles, ficava fora do ecrã. */}
      {running && <Progress activity={activity} />}
      {running && onStart && (
        <CredentialsForm
          untitled
          title={text.stop}
          submit={text.stop}
          onValues={() => act(props.onStop)}
        />
      )}
      {offered && onStart && (
        <CredentialsForm
          untitled
          title={text.start(pending)}
          submit={text.start(pending)}
          onValues={() => act(() => onStart(props.sessionId))}
        />
      )}
      {props.children}
      {running && onStart && <p>{text.stopHint}</p>}
      {!free && activity.caseId !== caseId && onStart && pending > 0 && <p>{text.elsewhere}</p>}
      {offered && onStart && (
        <>
          <p>{text.startHint}</p>
          <p>{text.startLimits}</p>
          <p>{text.startWaits}</p>
        </>
      )}
    </>
  );
}

/** O que os ficheiros de uma importação são, pelo conteúdo, e o botão que os identifica. */
export function Identify({ files, ...props }: BatchProps & { files: FileTotalsView }) {
  if (files.identified + files.pending + files.notOpened + files.noKey === 0) return null;
  const { caseId, activity } = props;
  const running = isInBatches(caseId, activity) && activity.kind === "IDENTIFICATION";
  return (
    <BatchSection {...props} kind="IDENTIFICATION" pending={files.pending} text={text}>
      <Totals files={files} running={running} />
    </BatchSection>
  );
}
