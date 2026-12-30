import { Fragment, type ReactNode } from "react";

import { Bookmark } from "./bookmark";
import type { ArtifactKind, ArtifactView, FoundRecordView, KnownName, MediaView } from "./generated";
import { Picture, PicturesSwitch, Player } from "./media";
import { messages } from "./messages";
import { filesOf, hasPictures, isPeople, isPicture, KIND_ICON, Signals } from "./records";
import { Card, Empty, Facts, Icon } from "./ui";

const text = messages.analysis;

/** O que se toca. O GIF do WhatsApp é um vídeo. */
const isAudio = ({ kind, mime }: MediaView) => kind === "AUDIO" || (mime?.startsWith("audio/") ?? false);
const isPlayable = (media: MediaView) =>
  isAudio(media) || media.kind === "VIDEO" || media.kind === "GIF" || (media.mime?.startsWith("video/") ?? false);

/** O ficheiro de uma mensagem, e se está no caso. */
function Media({ media }: { media: MediaView }) {
  return (
    <div className="free">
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
    </div>
  );
}

/** O nome que os contactos dão a estes números. Nunca fica no lugar deles. */
export function Names({ of }: { of: { names: KnownName[] } }) {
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
  const note = text.textNote(item);
  return (
    <>
      {item.subject !== null && (
        <p className="free">
          <strong>{text.subject(item.subject)}</strong>
        </p>
      )}
      <div className="free words">
        {kind === "CALL"
          ? `${text.duration}: ${text.durationOf(item.duration)}`
          : item.textUnreadable
            ? text.unreadable(item.truncated)
            : item.text !== null
              ? text.textOf(item.text)
              : item.textNote === null &&
                item.media === null &&
                item.subject === null &&
                text.noText}
        {item.cut && <small> {text.cut(item.size)}</small>}
      </div>
      {note !== null && <p>{note}</p>}
      {hasPictures([item]) && <PicturesSwitch />}
      {filesOf(item).map((media, index) => (
        <Media key={index} media={media} />
      ))}
    </>
  );
}

/** A data, neste computador, em UTC e como está na base, ou porque não há uma. */
function Dates({ item, found }: { item: ArtifactView; found: FoundRecordView | undefined }) {
  return (
    <>
      {item.timeMs === null ? (
        <p>{item.timeRaw === null ? text.noTime(item.truncated) : text.badTime(item.timeRaw)}</p>
      ) : (
        <Facts
          facts={[
            [text.here, text.timeOf(item.timeMs)],
            [text.inUtc, text.utc(item.timeMs)],
          ]}
        />
      )}
      {item.timeRaw !== null && (item.timeMs !== null || found?.timePrecision) && (
        <p className="free">
          {found?.timePrecision ? text.rawTime(item.timeRaw, found.timePrecision) : text.rawAlone(item.timeRaw)}
        </p>
      )}
      <details>
        <summary>{messages.search.aboutClock}</summary>
        <p>{messages.search.clock}</p>
      </details>
    </>
  );
}

/** Tudo o que se sabe do registo escolhido. */
export function Inspector(props: {
  item: ArtifactView | null;
  /** De que base veio, se a lista é de várias. */
  found?: FoundRecordView;
  /** Há uma parecida na outra cópia. */
  readdressed?: boolean;
}) {
  const { item, found, readdressed } = props;
  if (item === null)
    return (
      <Empty icon="info">
        <p>{text.chooseRecord}</p>
      </Empty>
    );
  const contact = item.kind === "CONTACT";
  const people = isPeople(item.kind);
  const place = text.place(item);
  const origin: [string, ReactNode][] = [[text.origin, text.originOf(item)]];
  if (found) origin.push([text.base, text.fromBase(found)]);
  origin.push([text.table, item.table], [text.row, item.rowNumber ?? text.noNumber]);
  if (place !== "") origin.push([text.position, place]);
  const video = item.kind === "CALL" ? text.videoOf(item) : null;
  return (
    // Outro registo começa do princípio: um vídeo aberto não passa para ele.
    <div className="inspector" key={item.id}>
      <h5 className="free">
        <Icon name={KIND_ICON[item.kind]} />
        {contact ? text.contactTitle(item) : people ? text.kindOf[item.kind] : text.talkKind(item)}
      </h5>
      <Signals item={item} readdressed={readdressed} />
      {item.recentlyDeleted && <strong>{text.recentlyDeleted}</strong>}
      {readdressed && <strong>{text.readdressed}</strong>}
      {(item.service !== null || video !== null) && (
        <p className="free">{[item.service, video].filter((part) => part !== null).join(". ")}</p>
      )}
      {!people && (
        <Card title={text.content} icon="message">
          <Body item={item} kind={item.kind} />
        </Card>
      )}
      <Card title={messages.bookmarks.heading} icon="flag">
        <Bookmark item={item} />
      </Card>
      <Card title={contact ? text.number : text.participants} icon="contact">
        {item.kind === "MEMBER" && (
          <Facts
            facts={[
              [text.group, item.chatName ?? item.chat ?? text.unknownNumber],
              [text.role, text.roleOf(item.state)],
            ]}
          />
        )}
        {contact && <Facts facts={[[text.situation, text.contactState(item.state)]]} />}
        <div className="free">{contact ? text.contactNumber(item.number) : <Who item={item} />}</div>
        {!people && item.chat !== null && item.chat !== item.number && (
          <p className="free">{text.inChat(text.person(item.chat), item.chatName)}</p>
        )}
        {item.numberRecovered && <p>{contact ? text.contactRecovered : text.numberRecovered}</p>}
      </Card>
      {!people && (
        <Card title={text.dates}>
          <Dates item={item} found={found} />
        </Card>
      )}
      <Card title={text.source} icon="evidence">
        <Facts facts={origin} />
      </Card>
    </div>
  );
}
