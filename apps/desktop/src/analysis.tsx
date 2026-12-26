import { Fragment, useEffect, useRef, useState } from "react";

import { Bookmark } from "./bookmark";
import { ChoiceField, CredentialsForm, TextField } from "./form";
import { COMPANION, Progress } from "./evidence";
import type {
  Activity,
  ArtifactKind,
  ArtifactNoteView,
  ArtifactView,
  BackupFileView,
  CellView,
  ComparisonView,
  ConversationView,
  FoundView,
  ImageCountsView,
  ImageView,
  JobView,
  KnownName,
  MediaView,
  ParsedView,
  RowView,
  TableView,
} from "./generated";
import { Picture, PicturesSwitch, Player } from "./media";
import { hasRecords, messages } from "./messages";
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

const kinds: ArtifactKind[] = ["MESSAGE", "CALL", "MEMBER", "CONTACT"];

/** Se é uma imagem, pelo que a mensagem diz. O conversor vê depois o que o ficheiro é. */
const isPicture = ({ kind, mime }: MediaView) =>
  kind === "IMAGE" || kind === "STICKER" || (mime?.startsWith("image/") ?? false);

/** O mesmo para o que se toca. O GIF do WhatsApp é um vídeo. */
const isAudio = ({ kind, mime }: MediaView) => kind === "AUDIO" || (mime?.startsWith("audio/") ?? false);
const isPlayable = (media: MediaView) =>
  isAudio(media) || media.kind === "VIDEO" || media.kind === "GIF" || (media.mime?.startsWith("video/") ?? false);

const hasPictures = (found: ArtifactView[]) =>
  found.some(({ media, more }) =>
    [media, ...more].some((one) => one !== null && one.objectId !== null && isPicture(one)),
  );

/** O ficheiro de uma mensagem, e se está no caso. */
function Media({ media }: { media: MediaView }) {
  return (
    <>
      <strong>{text.mediaOf(media)}</strong>
      {media.caption !== null && <p>{media.caption}</p>}
      <p role={media.confirmed === false ? "alert" : undefined}>
        <small>
          {text.mediaState(media)}
          {media.recovered && ` ${text.mediaRecovered}`}
        </small>
      </p>
      {media.objectId !== null && isPicture(media) && (
        <Picture objectId={media.objectId} name={text.mediaOf(media)} />
      )}
      {media.objectId !== null && !isPicture(media) && isPlayable(media) && (
        <Player
          key={media.objectId}
          objectId={media.objectId}
          name={text.mediaOf(media)}
          audio={isAudio(media)}
        />
      )}
    </>
  );
}

/** A data, neste computador e em UTC, ou porque não há uma. */
function When({ item }: { item: ArtifactView }) {
  if (item.timeMs === null)
    return item.timeRaw === null ? text.noTime(item.truncated) : text.badTime(item.timeRaw);
  return (
    <>
      {text.timeOf(item.timeMs)}
      <br />
      <small>{text.utc(item.timeMs)}</small>
    </>
  );
}

/** O nome que os contactos dão a estes números. Nunca fica no lugar deles. */
function Names({ of }: { of: { names: KnownName[] } }) {
  return (
    <>
      {of.names.map((one, index) => (
        <Fragment key={index}>
          <br />
          <small>{text.contactName(one)}</small>
        </Fragment>
      ))}
      {of.names.some((one) => one.more) && (
        <>
          <br />
          <small>{text.moreNames}</small>
        </>
      )}
    </>
  );
}

/** O número e o nome de quem está do outro lado. */
function Who({ item }: { item: ArtifactView }) {
  return (
    <>
      {/* Numa mensagem enviada para um grupo não falta nada: só há o grupo. */}
      {item.number !== null
        ? text.person(item.number)
        : (item.chat === null || item.direction !== "OUTGOING") && text.unknownNumber}
      {item.name !== null && (
        <>
          <br />
          {item.name}
        </>
      )}
      {item.recipients !== null && (
        <>
          <br />
          <small>{text.recipients(item.recipients)}</small>
        </>
      )}
      <Names of={item} />
    </>
  );
}

/** O que se escreveu, ou quanto durou, e o ficheiro. */
function Body({ item, kind }: { item: ArtifactView; kind: ArtifactKind }) {
  return (
    <>
      {item.subject !== null && (
        <p>
          <strong>{text.subject(item.subject)}</strong>
        </p>
      )}
      {kind === "CALL"
        ? text.durationOf(item.duration)
        : item.textUnreadable
          ? text.unreadable(item.truncated)
          : item.text !== null
            ? text.textOf(item.text)
            : item.textNote === null &&
              item.media === null &&
              item.subject === null &&
              text.noText}
      {text.textNote(item) !== null && <small> {text.textNote(item)}</small>}
      {item.cut && <small> {text.cut(item.size)}</small>}
      {item.media !== null &&
        [item.media, ...item.more].map((media, index) => <Media key={index} media={media} />)}
    </>
  );
}

export function Artifacts(props: {
  /** `null` se há vários tipos juntos: cada linha diz o seu. */
  kind: ArtifactKind | null;
  label: string;
  hint: string | null;
  found: ArtifactView[];
  /** As que na outra cópia só têm outro número ou conversa. */
  readdressed?: number[];
  /** De que base veio cada um, pelo `id`, se são de várias. */
  origins?: Map<number, FoundView>;
  left: number;
  onMore: () => void;
}) {
  const { kind, label, hint, found, readdressed, origins, left } = props;
  // Nem um nem outro têm data nem texto.
  const isMember = (of: ArtifactKind | null) => of === "MEMBER" || of === "CONTACT";
  const contacts = kind === "CONTACT";
  const members = isMember(kind);
  return (
    <>
      <h6>{label}</h6>
      {hint !== null && <p>{hint}</p>}
      {hasPictures(found) && <PicturesSwitch />}
      <div className="scroll" tabIndex={0} role="group" aria-label={label}>
        <table>
          <thead>
            <tr>
              <th scope="col">{contacts ? text.contactOf : members ? text.group : text.time}</th>
              <th scope="col">{contacts ? text.situation : members ? text.role : text.direction}</th>
              <th scope="col">{text.number}</th>
              {!members && <th scope="col">{kind === "CALL" ? text.duration : text.text}</th>}
              <th scope="col">{text.origin}</th>
            </tr>
          </thead>
          <tbody>
            {found.map((item) => {
              const own = kind ?? item.kind;
              const contact = own === "CONTACT";
              const member = isMember(own);
              return (
              <tr key={item.id}>
                <th scope="row" className={member ? "free" : undefined}>
                  {member && !members && `${contact ? text.contactOf : text.group}: `}
                  {contact ? (
                    text.contactTitle(item)
                  ) : member ? (
                    (item.chatName ?? item.chat ?? text.unknownNumber)
                  ) : (
                    <When item={item} />
                  )}
                  {item.timeRaw !== null && origins?.get(item.id)?.timePrecision && (
                    <>
                      <br />
                      <small className="free">
                        {text.rawTime(item.timeRaw, origins.get(item.id)?.timePrecision)}
                      </small>
                    </>
                  )}
                </th>
                <td>
                  {member && !members && `${contact ? text.oneContact : text.oneMember}: `}
                  {contact
                    ? text.contactState(item.state)
                    : member
                      ? text.roleOf(item.state)
                      : kind === null
                        ? text.talkKind(item)
                        : text.directionOf(item, kind)}
                  {item.recentlyDeleted && (
                    <>
                      <br />
                      <strong>{text.recentlyDeleted}</strong>
                    </>
                  )}
                  {item.service !== null && (
                    <>
                      <br />
                      <small className="free">{item.service}</small>
                    </>
                  )}
                  {own === "CALL" && text.videoOf(item) !== null && (
                    <>
                      <br />
                      <small>{text.videoOf(item)}</small>
                    </>
                  )}
                </td>
                <td className="free">
                  {contact ? text.contactNumber(item.number) : <Who item={item} />}
                  {!member && item.chat !== null && item.chat !== item.number && (
                    <>
                      <br />
                      <small>{text.inChat(text.person(item.chat), item.chatName)}</small>
                    </>
                  )}
                  {item.numberRecovered && (
                    <small> {contact ? text.contactRecovered : text.numberRecovered}</small>
                  )}
                </td>
                {!members && (
                  <td className="free">{!member && <Body item={item} kind={own} />}</td>
                )}
                <td>
                  {readdressed?.includes(item.id) && (
                    <>
                      <strong>{text.readdressed}</strong>
                      <br />
                    </>
                  )}
                  {text.originOf(item)}
                  <br />
                  <small>{text.place(item)}</small>
                  {origins && (
                    <>
                      <br />
                      <small className="free">{text.fromBase(origins.get(item.id))}</small>
                    </>
                  )}
                  <Bookmark item={item} />
                </td>
              </tr>
              );
            })}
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

/** O que se disse numa conversa, da mais antiga para a mais recente. */
function Talk(props: {
  conversation: ConversationView;
  lost: boolean;
  found: ArtifactView[];
  onMore: () => void;
}) {
  const { conversation, lost, found } = props;
  const label = text.talk(conversation, lost);
  const left = text.conversationCount(conversation, lost) - found.length;
  const heading = useRef<HTMLHeadingElement>(null);
  // Abre-se por baixo de uma lista comprida: sem isto, parecia que o botão não fazia nada.
  useEffect(() => {
    heading.current?.focus();
  }, []);
  return (
    <>
      <h6 ref={heading} tabIndex={-1} className="free">
        {label}
      </h6>
      <p>{text.talkHint}</p>
      {lost && <p>{text.lostArtifactsHint}</p>}
      {hasPictures(found) && <PicturesSwitch />}
      {left > 0 && (
        <button type="button" onClick={props.onMore}>
          {text.earlier(left)}
        </button>
      )}
      <ol className="talk" aria-label={label}>
        {/* Vêm da mais recente para a mais antiga. */}
        {[...found].reverse().map((item) => (
          <li key={item.id} className={item.direction === "OUTGOING" ? "out free" : "free"}>
            <p>
              <strong>{text.talkKind(item)}</strong>
              {/* Numa mensagem enviada para um grupo, só há o grupo. */}
              {(item.number !== null || item.chat === null || item.direction !== "OUTGOING") && (
                <>
                  <br />
                  {text.talkWho(item)}
                  <Who item={item} />
                </>
              )}
              {item.numberRecovered && <small> {text.numberRecovered}</small>}
            </p>
            {item.recentlyDeleted && <strong>{text.recentlyDeleted}</strong>}
            <div>
              <Body item={item} kind={item.kind} />
            </div>
            {item.service !== null && (
              <p>
                <small>{item.service}</small>
              </p>
            )}
            {item.kind === "CALL" && text.videoOf(item) !== null && <p>{text.videoOf(item)}</p>}
            <p>
              <When item={item} />
            </p>
            {lost || text.isDoubtful(item) ? (
              <p>
                <strong>{text.originOf(item)}</strong> <small>{text.place(item)}</small>
              </p>
            ) : (
              <details>
                <summary>{text.origin}</summary>
                <p>
                  {text.originOf(item)} <small>{text.place(item)}</small>
                </p>
              </details>
            )}
            <Bookmark item={item} />
          </li>
        ))}
      </ol>
    </>
  );
}

/** As conversas de uma análise, por pessoa ou por grupo. */
function Conversations({ caseId, jobId, run }: { caseId: string; jobId: string; run: Run }) {
  const [list, setList] = useState<{ total: number; all: ConversationView[] } | null>(null);
  const [talk, setTalk] = useState<{
    conversation: ConversationView;
    lost: boolean;
    found: ArtifactView[];
    /** Quantas vezes se abriu uma: a mesma outra vez também se mostra de novo. */
    turn: number;
  } | null>(null);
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
          setTalk((before) => ({
            conversation,
            lost,
            found: [...found, ...page],
            turn: (before?.turn ?? 0) + (found.length === 0 ? 1 : 0),
          }));
        },
      ),
    );

  const left = list === null ? 0 : list.total - list.all.length;
  return (
    <>
      <h6>{text.conversations}</h6>
      {list === null && error !== null && <p role="alert">{error}</p>}
      {list === null ? (
        <button type="button" onClick={() => void more([])}>
          {text.showConversations}
        </button>
      ) : (
        <>
          <p>{text.conversationsHint}</p>
          <div className="scroll" tabIndex={0} role="group" aria-label={text.conversations}>
            <table>
              <thead>
                <tr>
                  <th scope="col">{text.conversation}</th>
                  <th scope="col">{text.period}</th>
                  <th scope="col">{text.inBase}</th>
                  <th scope="col">{text.lost}</th>
                </tr>
              </thead>
              <tbody>
                {list.all.map((one) => (
                  <tr key={one.key ?? ""}>
                    <th scope="row" className="free">
                      {text.conversationTitle(one)}
                      {text.conversationPeople(one) !== null && (
                        <>
                          <br />
                          <small>{text.conversationPeople(one)}</small>
                        </>
                      )}
                      <Names of={one} />
                    </th>
                    <td>{text.periodOf(one)}</td>
                    {[false, true].map((lost) => (
                      <td key={String(lost)}>
                        {text.conversationCount(one, lost) === 0 ? (
                          text.count(0)
                        ) : (
                          <button
                            type="button"
                            aria-label={text.talk(one, lost)}
                            onClick={() => void open(one, lost, [])}
                          >
                            {text.conversationCounts(one, lost)}
                          </button>
                        )}
                      </td>
                    ))}
                  </tr>
                ))}
              </tbody>
            </table>
          </div>
          {left > 0 && (
            <button type="button" onClick={() => void more(list.all)}>
              {text.more(left)}
            </button>
          )}
          {error !== null && <p role="alert">{error}</p>}
          {talk && (
            <Talk
              key={talk.turn}
              conversation={talk.conversation}
              lost={talk.lost}
              found={talk.found}
              onMore={() => void open(talk.conversation, talk.lost, talk.found)}
            />
          )}
        </>
      )}
    </>
  );
}

/** O que não se conseguiu tirar de uma análise. */
function Missing({ notes }: { notes: ArtifactNoteView[] }) {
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

/** Os ficheiros de um backup de iPhone, com o nome que tinham no telefone. */
function BackupFiles(props: {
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
      <h6>{text.backupFiles}</h6>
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

/** As mensagens e as chamadas de uma análise, e o que não se conseguiu tirar dela. */
function Found(props: { caseId: string; view: ParsedView; others: JobView[]; run: Run }) {
  const { caseId, view, run } = props;
  const [shown, setShown] = useState<{
    kind: ArtifactKind;
    lost: boolean;
    found: ArtifactView[];
  } | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);

  const show = async (kind: ArtifactKind, lost: boolean, found: ArtifactView[]) => {
    if (busy) return;
    setBusy(true);
    setError(
      await run(
        "list_artifacts",
        { caseId, jobId: view.job.id, kind, lost, skip: found.length },
        (page) => {
          setShown({ kind, lost, found: [...found, ...page] });
        },
      ),
    );
    setBusy(false);
  };

  const count = (kind: ArtifactKind, lost: boolean) =>
    text.artifactCount(view.artifacts, kind, lost);
  const has = (kind: ArtifactKind) => count(kind, false) + count(kind, true) > 0;
  const some = kinds.some(has);
  const missing = view.artifactNotes.filter((note) => !text.isInformation(note));
  return (
    <>
      <h6>{text.artifacts}</h6>
      {error !== null && <p role="alert">{error}</p>}
      <Missing notes={view.artifactNotes} />
      {!some && missing.length === 0 && <p>{text.noArtifacts(view.job.status === "COMPLETED")}</p>}
      {some && (
        <table>
          <thead>
            <tr>
              <td />
              <th scope="col">{text.inBase}</th>
              <th scope="col">{text.lost}</th>
            </tr>
          </thead>
          <tbody>
            {kinds.map((kind) => (
              <tr key={kind}>
                <th scope="row">{text.kinds[kind]}</th>
                {[false, true].map((lost) => (
                  <td key={String(lost)}>
                    {count(kind, lost) === 0 ? (
                      text.count(0)
                    ) : (
                      <button
                        type="button"
                        aria-label={text.artifactsOf(kind, lost)}
                        onClick={() => {
                          void show(kind, lost, []);
                        }}
                      >
                        {text.count(count(kind, lost))}
                      </button>
                    )}
                  </td>
                ))}
              </tr>
            ))}
          </tbody>
        </table>
      )}
      {view.artifactNotes.filter(text.isInformation).map((note) => (
        <p key={note.code}>{text.artifactNote(note)}</p>
      ))}
      {shown && (
        <Artifacts
          kind={shown.kind}
          label={text.artifactsOf(shown.kind, shown.lost)}
          hint={shown.lost ? text.lostArtifactsHint : null}
          found={shown.found}
          left={count(shown.kind, shown.lost) - shown.found.length}
          onMore={() => {
            void show(shown.kind, shown.lost, shown.found);
          }}
        />
      )}
      {["MESSAGE", "CALL"].some((kind) => has(kind as ArtifactKind)) &&
        !view.artifactNotes.some(({ code }) => code === "NO_CONVERSATIONS") && (
        <Conversations caseId={caseId} jobId={view.job.id} run={run} />
      )}
      <Compare
        caseId={caseId}
        jobId={view.job.id}
        others={props.others}
        kinds={kinds.filter((kind) => count(kind, false) > 0)}
        run={run}
      />
    </>
  );
}

/** O que está na base desta cópia e falta na de outra. */
function Compare(props: {
  caseId: string;
  jobId: string;
  others: JobView[];
  kinds: ArtifactKind[];
  run: Run;
}) {
  const { caseId, jobId, others, run } = props;
  const [shown, setShown] = useState<
    (ComparisonView & { kind: ArtifactKind; other: JobView }) | null
  >(null);
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);

  const compare = (kind: ArtifactKind, other: JobView, found: ArtifactView[]) =>
    run(
      "compare_artifacts",
      { caseId, jobId, otherJobId: other.id, kind, skip: found.length },
      (page) => {
        setShown((before) => ({
          ...page,
          kind,
          other,
          artifacts: [...found, ...page.artifacts],
          readdressed: [...(found.length > 0 ? (before?.readdressed ?? []) : []), ...page.readdressed],
        }));
      },
    );

  if (others.length === 0 || props.kinds.length === 0) return null;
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
        <Artifacts
          kind={shown.kind}
          readdressed={shown.readdressed}
          label={text.compared(shown.kind, shown.total, text.title(shown.other))}
          hint={text.comparedHint}
          found={shown.artifacts}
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
  );
}

/** O que as imagens dizem de si próprias. */
function Images(props: { caseId: string; jobId: string; counts: ImageCountsView; run: Run }) {
  const { caseId, jobId, counts, run } = props;
  const [images, setImages] = useState<ImageView[]>([]);
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const left = counts.total - images.length;

  const more = async () => {
    if (busy) return;
    setBusy(true);
    setError(
      await run("list_images", { caseId, jobId, skip: images.length }, (page) => {
        setImages([...images, ...page]);
      }),
    );
    setBusy(false);
  };

  return (
    <>
      <h6>{text.images}</h6>
      <p>{text.imageCounts(counts)}</p>
      <p>{text.imagesHint}</p>
      {error !== null && <p role="alert">{error}</p>}
      {images.length > 0 && <PicturesSwitch />}
      {images.length > 0 && (
        <div className="scroll" tabIndex={0} role="group" aria-label={text.images}>
          <table>
            <thead>
              <tr>
                <th scope="col">{text.image}</th>
                <th scope="col">{text.taken}</th>
                <th scope="col">{text.imagePlace}</th>
                <th scope="col">{text.camera}</th>
                <th scope="col">{messages.evidence.result}</th>
              </tr>
            </thead>
            <tbody>
              {images.map((image) => (
                <tr key={image.number}>
                  <th scope="row" className="free">
                    {image.original ?? image.path}
                    <br />
                    <small>{text.imageNumber(image.number, image.format)}</small>
                    <Picture objectId={image.objectId} name={image.original ?? image.path} />
                  </th>
                  <td className="free">
                    {image.takenMs !== null && (
                      <p>
                        {text.timeOf(image.takenMs)}
                        <br />
                        <small>{text.utc(image.takenMs)}</small>
                      </p>
                    )}
                    <p>{text.takenRaw(image)}</p>
                    {text.takenKind(image) !== null && <p>{text.takenKind(image)}</p>}
                    {image.gpsMs !== null && (
                      <p>
                        {text.gpsTime(image.gpsMs)}
                        <br />
                        <small>{text.utc(image.gpsMs)}</small>
                      </p>
                    )}
                  </td>
                  <td>
                    <p>{image.place === null ? text.noPlace : text.placeOf(image.place)}</p>
                    {image.altitude !== null && <p>{text.altitude(image.altitude)}</p>}
                  </td>
                  <td className="free">
                    <p>{text.cameraOf(image)}</p>
                    {image.software !== null && <p>{text.software(image.software)}</p>}
                  </td>
                  <td>{text.imageState(image)}</td>
                </tr>
              ))}
            </tbody>
          </table>
        </div>
      )}
      {left > 0 && (
        <button type="button" onClick={() => void more()}>
          {images.length === 0 ? text.showImages : text.more(left)}
        </button>
      )}
    </>
  );
}

/** O que uma análise encontrou. */
function Results(props: {
  caseId: string;
  run: Run;
  view: ParsedView;
  /** As outras análises com que se pode comparar. */
  others: JobView[];
  shown: Shown | null;
  onShow: (table: TableView, lost: boolean) => void;
  onMore: () => void;
  onAnalyse: ((objectId: string) => void) | null;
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
      {view.backup ? (
        <BackupFiles
          key={view.job.id}
          caseId={props.caseId}
          view={view}
          run={props.run}
          onAnalyse={props.onAnalyse}
        />
      ) : (
        hasRecords(view.job.parser) && (
          <Found
            key={view.job.id}
            caseId={props.caseId}
            view={view}
            others={props.others}
            run={props.run}
          />
        )
      )}
      {view.images && (
        <Images
          key={view.job.id}
          caseId={props.caseId}
          jobId={view.job.id}
          counts={view.images}
          run={props.run}
        />
      )}
      <h6>{text.allTables}</h6>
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
  /** Analisar um ficheiro de um backup. `null` se agora não se pode. */
  onAnalyse: ((objectId: string) => void) | null;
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
            {job.journal === "UNAVAILABLE" && <p role="alert">{text.journal}</p>}
            {job.parser === "sqlite" && !job.versionsSearched && <p>{text.versionsNotSearched}</p>}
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
                caseId={caseId}
                run={run}
                view={view}
                others={jobs.filter(
                  ({ id, parser, status }) =>
                    id !== job.id && hasRecords(parser) && status !== "RUNNING",
                )}
                shown={shown}
                onAnalyse={activity === null ? props.onAnalyse : null}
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
