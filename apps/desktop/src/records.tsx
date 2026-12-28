import { Fragment, type KeyboardEvent, memo, type ReactNode } from "react";

import { useMark } from "./bookmark";
import type { ArtifactKind, ArtifactView, FoundView, MediaView } from "./generated";
import { messages } from "./messages";
import { Badge, Icon, type IconName } from "./ui";

const text = messages.analysis;

/** As categorias, pela ordem em que se mostram. */
export const KINDS: ArtifactKind[] = ["MESSAGE", "CALL", "CONTACT", "MEMBER"];

export const KIND_ICON: Record<ArtifactKind, IconName> = {
  MESSAGE: "message",
  CALL: "call",
  CONTACT: "contact",
  MEMBER: "group",
};

/** Nem um nem outro têm data nem texto. */
export const isPeople = (kind: ArtifactKind | null) => kind === "MEMBER" || kind === "CONTACT";

/** Se é uma imagem, pelo que a mensagem diz. O conversor vê depois o que o ficheiro é. */
export const isPicture = ({ kind, mime }: MediaView) =>
  kind === "IMAGE" || kind === "STICKER" || (mime?.startsWith("image/") ?? false);

export const filesOf = ({ media, more }: ArtifactView): MediaView[] =>
  media === null ? [] : [media, ...more];

export const hasPictures = (found: ArtifactView[]) =>
  found.some((item) => filesOf(item).some((one) => one.objectId !== null && isPicture(one)));

const PAGE = 10;

/** As setas levam o foco de um registo ao outro: só um de cada vez se alcança com Tab. */
export function moveFocus(event: KeyboardEvent<HTMLElement>, selector: string, across = 1) {
  const all = [...event.currentTarget.querySelectorAll<HTMLElement>(selector)];
  const at = all.findIndex((one) => one === event.target);
  const steps: Partial<Record<string, number>> = {
    ArrowDown: at + across,
    ArrowUp: at - across,
    PageDown: Math.min(at + PAGE * across, all.length - 1),
    PageUp: Math.max(at - PAGE * across, 0),
    Home: 0,
    End: all.length - 1,
    ...(across > 1 && { ArrowRight: at + 1, ArrowLeft: at - 1 }),
  };
  const next = steps[event.key];
  if (at < 0 || next === undefined) return;
  event.preventDefault();
  all[next]?.focus();
}

/** O dia, neste computador: onde muda, a lista di-lo. */
export const dayOf = ({ timeMs }: ArtifactView) =>
  timeMs === null ? null : new Date(timeMs).toDateString();

/** O que muda o valor do registo, por palavras. */
export function Signals({ item, readdressed }: { item: ArtifactView; readdressed?: boolean }) {
  const signals = text.signals(item, readdressed);
  return (
    signals.length > 0 && (
      <span className="signals">
        {signals.map(({ tone, label }) => (
          <Badge key={label} tone={tone}>
            {label}
          </Badge>
        ))}
      </span>
    )
  );
}

/** O nome, se não houver dúvida dele, e sempre o número. */
export function WhoLine({ item }: { item: ArtifactView }) {
  const { names, number } = text.whoOf(item);
  const chat = text.chatOf(item);
  return (
    <>
      {names !== null && <strong>{names}</strong>}
      {number !== null && <span className={names === null ? undefined : "aside"}>{number}</span>}
      {chat !== null && <span className="aside chat">{chat}</span>}
    </>
  );
}

/** Se tem um ficheiro que se pode abrir, e se alguém o marcou. */
export function FileAndMark({ item }: { item: ArtifactView }) {
  const marked = useMark(item) !== null;
  const file = filesOf(item).find(({ objectId }) => objectId !== null);
  return (
    <>
      {file && (
        <span role="img" aria-label={text.hasFile} title={text.hasFile}>
          <Icon name={isPicture(file) ? "image" : "clip"} />
        </span>
      )}
      {marked && (
        <span role="img" className="flagged" aria-label={messages.search.marked} title={messages.search.marked}>
          <Icon name="flag" />
        </span>
      )}
    </>
  );
}

const Row = memo(function Row(props: {
  item: ArtifactView;
  /** Todas são pessoas, e não há coluna para a data. */
  people: boolean;
  application: string;
  readdressed: boolean;
  chosen: boolean;
  /** É nela que o foco entra na lista. */
  entry: boolean;
  onChoose: (item: ArtifactView) => void;
}) {
  const { item, people, chosen } = props;
  const contact = item.kind === "CONTACT";
  const signals = <Signals item={item} readdressed={props.readdressed} />;
  const name = contact ? text.contactTitle(item) : (item.chatName ?? item.chat ?? text.unknownNumber);
  const situation = contact ? text.contactState(item.state) : text.roleOf(item.state);
  const number = contact ? text.contactNumber(item.number) : <WhoLine item={{ ...item, chat: null }} />;
  const choose = () => {
    props.onChoose(item);
  };
  return (
    <tr
      role="row"
      className="record"
      aria-selected={chosen}
      tabIndex={props.entry ? 0 : -1}
      onClick={choose}
      onFocus={choose}
    >
      <td role="gridcell">
        <span role="img" aria-label={text.kindOf[item.kind]} title={text.kindOf[item.kind]}>
          <Icon name={KIND_ICON[item.kind]} />
        </span>
      </td>
      {people ? (
        <>
          <td role="gridcell">{name}</td>
          <td role="gridcell">{situation}</td>
          <td role="gridcell">{number}</td>
          <td role="gridcell">{signals}</td>
        </>
      ) : isPeople(item.kind) ? (
        <>
          <td role="gridcell" />
          <td role="gridcell">{text.kindOf[item.kind]}</td>
          <td role="gridcell">{contact ? name : number}</td>
          <td role="gridcell">
            {signals}
            <span className="line">{contact ? <>{number} · {situation}</> : `${name} · ${situation}`}</span>
          </td>
        </>
      ) : (
        <>
          <td role="gridcell">
            {item.timeMs !== null
              ? text.timeOf(item.timeMs)
              : item.timeRaw === null
                ? text.noTime(item.truncated)
                : text.badTime(item.timeRaw)}
          </td>
          <td role="gridcell">{text.wayOf(item)}</td>
          <td role="gridcell" className="person">
            <WhoLine item={item} />
          </td>
          <td role="gridcell">
            {signals}
            <span className="line">{text.lineOf(item)}</span>
          </td>
        </>
      )}
      <td role="gridcell">{props.application}</td>
      <td role="gridcell">
        <FileAndMark item={item} />
      </td>
    </tr>
  );
});

/**
 * Os registos encontrados, um por linha. Escolher um, com o rato ou com as setas, mostra tudo o que se sabe dele no
 * painel ao lado: na linha fica só o que serve para o encontrar e o que lhe muda o valor.
 */
export function Records(props: {
  /** `null` se há vários tipos juntos. */
  kind: ArtifactKind | null;
  label: string;
  found: ArtifactView[];
  /** As que na outra cópia só têm outro número ou conversa. */
  readdressed?: number[];
  /** De que base veio cada um, pelo `id`, se são de várias. */
  origins?: Map<number, FoundView>;
  chosen: number | null;
  /** Tem de ser sempre a mesma função: as linhas podem ser milhares. */
  onChoose: (item: ArtifactView) => void;
  left: number;
  onMore: () => void;
}) {
  const { kind, label, found, readdressed, origins, chosen, left } = props;
  const people = isPeople(kind);
  const columns: [string, ReactNode][] = people
    ? [
        ["name", kind === "CONTACT" ? text.contactOf : text.group],
        ["way", kind === "CONTACT" ? text.situation : text.role],
        ["who", text.number],
        ["content", text.signalsOf],
      ]
    : [
        ["date", text.date],
        ["way", text.direction],
        ["who", text.who],
        ["content", text.text],
      ];
  const entry = found.some(({ id }) => id === chosen) ? chosen : found[0]?.id;
  return (
    <div className="records" role="group" aria-label={label}>
      <table
        role="grid"
        aria-label={label}
        className={people ? "people" : undefined}
        onKeyDown={(event) => {
          moveFocus(event, ".record");
        }}
      >
        <thead role="rowgroup">
          <tr role="row">
            <th role="columnheader">
              <span className="unseen">{text.type}</span>
            </th>
            {columns.map(([key, name]) => (
              <th key={key} role="columnheader">
                {name}
              </th>
            ))}
            <th role="columnheader">{text.application}</th>
            <th role="columnheader">
              <span className="unseen">{text.fileAndMark}</span>
            </th>
          </tr>
        </thead>
        <tbody role="rowgroup">
          {found.map((item, index) => {
            const last = found[index - 1];
            const application = origins?.get(item.id)?.application ?? null;
            return (
              <Fragment key={item.id}>
                {!people && (last === undefined || dayOf(last) !== dayOf(item)) && (
                  <tr role="row" className="day">
                    <th role="rowheader" aria-colspan={7}>
                      {text.day(item.timeMs)}
                    </th>
                  </tr>
                )}
                <Row
                  item={item}
                  people={people}
                  application={
                    application === null
                      ? (item.service ?? "")
                      : (messages.search.applications[application] ?? application)
                  }
                  readdressed={readdressed?.includes(item.id) ?? false}
                  chosen={item.id === chosen}
                  entry={item.id === entry}
                  onChoose={props.onChoose}
                />
              </Fragment>
            );
          })}
        </tbody>
      </table>
      {left > 0 && (
        <button type="button" className="more" onClick={props.onMore}>
          {text.more(left)}
        </button>
      )}
    </div>
  );
}
