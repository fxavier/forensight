import { type ReactNode, useEffect, useRef } from "react";

import { CredentialsForm } from "./form";
import type { Activity, FileTotalsView } from "./generated";
import { messages } from "./messages";
import { Progress } from "./progress";
import { Badge, Facts, Icon, type Tone } from "./ui";

const text = messages.evidence.identify;

/** O que está a correr é a identificação deste caso, e não a de outro. */
export const isIdentifying = (
  caseId: string,
  activity: Activity | null,
): activity is Activity & { kind: "IDENTIFICATION" } =>
  activity?.kind === "IDENTIFICATION" && activity.caseId === caseId;

/** O que se pede. Cada um devolve o erro, ou `null`. */
export interface Identification {
  onStart: (sessionId: string) => Promise<string | null>;
  onStop: () => Promise<string | null>;
}

/** Quantos, e o que isso quer dizer. */
const told = (tone: Tone, count: number, hint: string): ReactNode => (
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

/** O que os ficheiros de uma importação são, pelo conteúdo, e o botão que os identifica. */
export function Identify(props: {
  caseId: string;
  sessionId: string;
  files: FileTotalsView;
  activity: Activity | null;
  /** `null` se esta pessoa não o pode fazer neste caso. */
  onStart: Identification["onStart"] | null;
  onStop: Identification["onStop"];
}) {
  const { caseId, files, activity, onStart } = props;
  const title = useRef<HTMLHeadingElement>(null);
  const free = activity === null;
  const running = isIdentifying(caseId, activity);
  const offered = free && files.pending > 0;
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
  if (files.identified + files.pending + files.notOpened + files.noKey === 0) return null;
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
          title={text.start(files.pending)}
          submit={text.start(files.pending)}
          onValues={() => act(() => onStart(props.sessionId))}
        />
      )}
      <Totals files={files} running={running} />
      {running && onStart && <p>{text.stopHint}</p>}
      {!free && activity.caseId !== caseId && onStart && files.pending > 0 && <p>{text.elsewhere}</p>}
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
