import { useCallback, useEffect, useRef, useState } from "react";

import type { ArtifactView, ConversationView, JobView } from "./generated";
import { Inspector, Names } from "./inspector";
import { JobAlerts, JobChoice, Missing, Unread } from "./job";
import { Picture, PicturesSwitch } from "./media";
import { hasRecords, messages } from "./messages";
import { dayOf, FileAndMark, filesOf, hasPictures, isPicture, KIND_ICON, moveFocus, Signals, WhoLine } from "./records";
import type { Run } from "./run";
import { Empty, Icon, Workbench } from "./ui";
import { most, useChosenJob, useFirstVisit, useJob } from "./visit";

const text = messages.analysis;

/** O que se diz numa conversa: mensagens e chamadas, também as recuperadas. */
const talked = ({ artifacts }: JobView) =>
  artifacts.messages + artifacts.lostMessages + artifacts.calls + artifacts.lostCalls;

export const hasTalks = (job: JobView) =>
  job.status !== "RUNNING" && hasRecords(job.parser) && talked(job) > 0;

interface TalkState {
  conversation: ConversationView;
  lost: boolean;
  found: ArtifactView[];
  /** Quantas vezes se abriu uma: a mesma outra vez também se mostra de novo. */
  turn: number;
}

/** Uma mensagem ou uma chamada. O que se sabe a mais dela está no painel ao lado. */
function Bubble(props: {
  item: ArtifactView;
  chosen: boolean;
  entry: boolean;
  onChoose: (item: ArtifactView) => void;
}) {
  const { item, chosen } = props;
  const choose = () => {
    props.onChoose(item);
  };
  return (
    <li
      className={["free", item.direction === "OUTGOING" && "out", chosen && "chosen"].filter(Boolean).join(" ")}
      onClick={choose}
    >
      <p className="from">
        <Icon name={KIND_ICON[item.kind]} />
        <span>{text.talkKind(item)}</span>
        {/* Numa mensagem enviada para um grupo, só há o grupo. */}
        {(item.number !== null || item.chat === null || item.direction !== "OUTGOING") && (
          <span>
            {text.talkWho(item)}
            <WhoLine item={{ ...item, chat: null }} />
          </span>
        )}
      </p>
      <p className="words">{text.lineOf(item)}</p>
      {filesOf(item).map(
        (media, index) =>
          media.objectId !== null &&
          isPicture(media) && <Picture key={index} objectId={media.objectId} name={text.mediaOf(media)} />,
      )}
      <Signals item={item} />
      <p className="when">
        {item.service !== null && <span>{item.service}</span>}
        <FileAndMark item={item} />
        <button
          type="button"
          className="plain"
          aria-pressed={chosen}
          tabIndex={props.entry ? 0 : -1}
          title={text.detailOf}
          onFocus={choose}
        >
          <span className="unseen">{text.detailOf}: </span>
          {item.timeMs !== null
            ? text.hour(item.timeMs)
            : item.timeRaw === null
              ? text.noTime(item.truncated)
              : text.badTime(item.timeRaw)}
        </button>
      </p>
    </li>
  );
}

/** O que se disse numa conversa, da mais antiga para a mais recente. */
function Talk(props: {
  talk: TalkState;
  chosen: ArtifactView | null;
  onChoose: (item: ArtifactView) => void;
  onMore: () => void;
}) {
  const { conversation, lost, found } = props.talk;
  const label = text.talk(conversation, lost);
  const left = text.conversationCount(conversation, lost) - found.length;
  const heading = useRef<HTMLHeadingElement>(null);
  // Leva quem lê ao princípio da conversa, e quem vê ao fim dela, que é o mais recente.
  useEffect(() => {
    heading.current?.focus();
    const pane = heading.current?.closest(".pane");
    if (pane) pane.scrollTop = pane.scrollHeight;
  }, []);
  // Vêm da mais recente para a mais antiga.
  const items = [...found].reverse();
  const entry = props.chosen?.id ?? items.at(-1)?.id;
  return (
    <div className="pad">
      {/* Fica sempre à vista: uma conversa recuperada não passa por estar na base. */}
      <div className="top-line">
        <h6 ref={heading} tabIndex={-1} className="free">
          {lost && <Icon name="lost" />}
          {label}
        </h6>
        {lost && <small>{text.lostArtifactsHint}</small>}
      </div>
      {conversation.names.length > 0 && (
        <div className="free">
          <Names of={conversation} />
        </div>
      )}
      <p className="aside">
        {lost ? null : `${text.period}: ${text.periodOf(conversation)}. `}
        {text.talkHint}
      </p>
      {hasPictures(found) && (
        <div>
          <PicturesSwitch />
        </div>
      )}
      {left > 0 && (
        <button type="button" onClick={props.onMore}>
          {text.earlier(left)}
        </button>
      )}
      <ol
        className="talk"
        aria-label={label}
        onKeyDown={(event) => {
          moveFocus(event, ".when button");
        }}
      >
        {items.flatMap((item, index) => {
          const last = items[index - 1];
          const bubble = (
            <Bubble
              key={item.id}
              item={item}
              chosen={item.id === props.chosen?.id}
              entry={item.id === entry}
              onChoose={props.onChoose}
            />
          );
          if (last !== undefined && dayOf(last) === dayOf(item)) return [bubble];
          return [
            <li key={`day ${String(item.id)}`} className="day">
              {text.day(item.timeMs)}
            </li>,
            bubble,
          ];
        })}
      </ol>
    </div>
  );
}

/** Uma pessoa ou um grupo: abre-se o que está na base, ou, à parte, o que foi recuperado. */
function Entry(props: {
  one: ConversationView;
  /** O que dela está aberto. */
  opened: { lost: boolean } | null;
  onOpen: (lost: boolean) => void;
}) {
  const { one, opened } = props;
  const names = text.sureNames(null, one.names);
  const people = text.conversationPeople(one);
  return (
    <li className={opened ? "chosen" : undefined}>
      {names !== null && <strong className="free">{names}</strong>}
      <span className="free title">{text.conversationTitle(one)}</span>
      {people !== null && <small className="free">{people}</small>}
      <small>{text.lastOf(one)}</small>
      <span className="open">
        {[false, true].map(
          (lost) =>
            text.conversationCount(one, lost) > 0 && (
              <button
                key={String(lost)}
                type="button"
                className="plain"
                aria-label={`${text.talk(one, lost)}, ${text.conversationCounts(one, lost)}`}
                aria-pressed={opened?.lost === lost}
                onClick={() => {
                  props.onOpen(lost);
                }}
              >
                <Icon name={lost ? "lost" : "message"} />
                {text.conversationCounts(one, lost)}
                {lost && ` ${text.lostShort}`}
              </button>
            ),
        )}
      </span>
    </li>
  );
}

/** As conversas de uma análise, por pessoa ou por grupo. */
function JobTalks({ caseId, job, run }: { caseId: string; job: JobView; run: Run }) {
  const jobId = job.id;
  const { view, error: unread, retry } = useJob("conversations", caseId, job, run);
  const [list, setList] = useState<{ total: number; all: ConversationView[] } | null>(null);
  const [talk, setTalk] = useState<TalkState | null>(null);
  const [chosen, setChosen] = useState<ArtifactView | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);

  const execute = async (work: () => Promise<string | null>) => {
    if (busy) return;
    setBusy(true);
    setError(await work());
    setBusy(false);
  };
  const more = (all: ConversationView[]) =>
    execute(() =>
      run("list_conversations", { caseId, jobId, skip: all.length }, (page) => {
        setList({ total: page.total, all: [...all, ...page.conversations] });
      }),
    );
  const open = (conversation: ConversationView, lost: boolean, found: ArtifactView[]) =>
    execute(() =>
      run(
        "get_conversation",
        { caseId, jobId, key: conversation.key, lost, skip: found.length },
        (page) => {
          if (found.length === 0) setChosen(page[0] ?? null);
          setTalk((before) => ({
            conversation,
            lost,
            found: [...found, ...page],
            turn: (before?.turn ?? 0) + (found.length === 0 ? 1 : 0),
          }));
        },
      ),
    );
  useFirstVisit("conversations", () => void more([]));
  const choose = useCallback((item: ArtifactView) => {
    setChosen(item);
  }, []);

  const notes = view?.artifactNotes ?? [];
  // De uma versão anterior do programa, que não as juntava.
  const old = notes.find(({ code }) => code === "NO_CONVERSATIONS");
  if (old) return <Empty icon="message"><p>{text.artifactNote(old)}</p></Empty>;
  const left = list === null ? 0 : list.total - list.all.length;
  return (
    <>
      {unread !== null && <Unread error={unread} onRetry={retry} />}
      {error !== null && <p role="alert">{error}</p>}
      <JobAlerts job={job} />
      <Missing notes={notes} />
      <Workbench
        left={{
          label: text.conversations,
          children: (
            <div className="side">
              {list === null ? (
                <button type="button" aria-disabled={busy} onClick={() => void more([])}>
                  {busy ? messages.working : text.showConversations}
                </button>
              ) : (
                <ul className="talks" aria-label={text.conversations}>
                  {list.all.map((one) => (
                    <Entry
                      key={one.key ?? ""}
                      one={one}
                      opened={talk?.conversation.key === one.key ? talk : null}
                      onOpen={(lost) => void open(one, lost, [])}
                    />
                  ))}
                </ul>
              )}
              {list !== null && left > 0 && (
                <button type="button" onClick={() => void more(list.all)}>
                  {text.more(left)}
                </button>
              )}
              <details>
                <summary>{text.aboutConversations}</summary>
                <p>{text.conversationsHint}</p>
              </details>
            </div>
          ),
        }}
        right={{ label: text.detail, children: <Inspector item={talk && chosen} /> }}
      >
        {talk ? (
          <Talk
            key={talk.turn}
            talk={talk}
            chosen={chosen}
            onChoose={choose}
            onMore={() => void open(talk.conversation, talk.lost, talk.found)}
          />
        ) : (
          <Empty icon="message">
            <p>{text.chooseTalk}</p>
          </Empty>
        )}
      </Workbench>
    </>
  );
}

/** O ecrã das conversas: de uma análise de cada vez, a que tem mais se não se escolheu outra. */
export function ConversationsPanel(props: {
  caseId: string;
  jobs: JobView[];
  jobId: string | null;
  onJob: (jobId: string) => void;
  run: Run;
}) {
  const jobs = props.jobs.filter(hasTalks);
  const job = useChosenJob("conversations", jobs, props.jobId, props.onJob, most(jobs, talked));
  if (job === undefined)
    return (
      <Empty icon="message">
        <p>{text.noTalks}</p>
      </Empty>
    );
  return (
    <>
      <JobChoice jobs={jobs} job={job} onJob={props.onJob} />
      <JobTalks key={job.id} caseId={props.caseId} job={job} run={props.run} />
    </>
  );
}
