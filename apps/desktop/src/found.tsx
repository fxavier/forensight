import { Fragment, type ReactNode, useState } from "react";

import { Bookmark } from "./bookmark";
import { DocumentText } from "./document";
import type { EvidenceView, ImportItemView } from "./generated";
import { ImageDates } from "./gallery";
import { Picture, PicturesSwitch } from "./media";
import { messages } from "./messages";
import { dateKind, differ, type FoundFile } from "./records";
import type { Run } from "./run";
import { Badge, Card, Facts, Icon, type Tone } from "./ui";

const text = messages.evidence;
const own = messages.search.files;

/** Só pelo nome, para oferecer o botão: o que o ficheiro é, vê-o quem o converte, e di-lo se não o souber mostrar. */
const PICTURE = /\.(jpe?g|png|webp|gif|bmp|hei[cf]|hif|avif|tiff?|dng)$/i;

/** O que se marca de um ficheiro é o objeto no cofre. */
export const markable = ({ objectId, bookmark }: NonNullable<ImportItemView["evidence"]>) => ({
  id: objectId,
  bookmark,
});

/** Se se oferece ver como imagem: pelo conteúdo, se já se sabe o que é, e senão pelo nome. */
export function isPicture(file: ImportItemView): boolean {
  const identity = file.evidence?.identity;
  if (identity && identity.format !== "UNKNOWN") return identity.category === "IMAGE";
  return PICTURE.test(file.original ?? file.path);
}

/** O que o conteúdo diz de um ficheiro. */
export function identityFacts({ identity, unreadable }: EvidenceView): [string, ReactNode][] {
  const { identify, catalogue } = text;
  if (!identity)
    return [
      [
        catalogue.kind,
        unreadable ? (
          <Fragment key="unreadable">
            <Badge tone="warn">{catalogue.unreadable}</Badge> <small>{catalogue.unreadableHint}</small>
          </Fragment>
        ) : (
          catalogue.unknown
        ),
      ],
    ];
  const known = !["UNKNOWN", "EMPTY"].includes(identity.format);
  const facts: [string, ReactNode][] = [
    [
      catalogue.kind,
      known
        ? `${catalogue.format(identity.format)} (${identity.mime})`
        : catalogue.format(identity.format),
    ],
  ];
  const tell = (name: string, tone: Tone, label: string, hint: string) => {
    facts.push([
      name,
      <Fragment key={name}>
        <Badge tone={tone}>{label}</Badge> <small>{hint}</small>
      </Fragment>,
    ]);
  };
  if (identity.nameMatch === "MISMATCH")
    tell(catalogue.name, "info", identify.mismatched, identify.mismatchedHint(1));
  if (identity.encryption === "ENCRYPTED")
    tell(identify.cipher, "info", catalogue.encrypted, identify.encryptedHint);
  else if (identity.encryption === "POSSIBLE")
    tell(identify.cipher, "info", identify.possible, identify.possibleHint);
  else if (identity.format !== "EMPTY")
    facts.push([
      identify.cipher,
      <Fragment key="cipher">
        {identify.notSeen}. <small>{identify.notSeenHint}</small>
      </Fragment>,
    ]);
  if (identity.partial) tell(catalogue.partial, "info", identify.partial, identify.partialHint(1));
  return facts;
}

/** Uma imagem, um ficheiro ou um documento que se encontrou, com tudo o que se sabe dele. */
export function FileInspector(props: {
  caseId: string;
  found: FoundFile;
  /** De que importação veio. */
  origin: string;
  run: Run;
}) {
  const { caseId, found, origin, run } = props;
  const [reading, setReading] = useState(false);
  const { item } = found.file;
  const { evidence } = item;
  const path = item.original ?? item.path;
  if (evidence === null) return null;
  const facts: [string, ReactNode][] = [
    ...(item.original === null ? [] : ([[text.original, item.original]] as [string, string][])),
    [text.pathOf, <code key="path">{text.query(item.path)}</code>],
    [text.size, text.bytes(item.sizeBytes)],
    [
      "SHA-256",
      <code key="hash" className="hash">
        {evidence.sha256}
      </code>,
    ],
    [text.catalogue.import, origin],
    ...identityFacts(evidence),
  ];
  if (evidence.incident) facts.push([text.incidentName, text.incident(evidence.incident)]);
  return (
    <div className="inspector">
      <h5 className="free">
        <Icon name={found.type === "IMAGE" ? "image" : "file"} />
        {text.nameOf(path)}
      </h5>
      {isPicture(item) && (
        <>
          <PicturesSwitch />
          <Picture objectId={evidence.objectId} name={path} />
        </>
      )}
      {found.type === "DOCUMENT" && (
        <Card title={own.where} icon="file">
          <p>{text.document.place(found.place)}</p>
          <p className="free words" dir="auto">
            {found.excerpt}
          </p>
        </Card>
      )}
      <Card title={messages.bookmarks.heading} icon="flag">
        <Bookmark item={markable(evidence)} />
      </Card>
      <Card title={messages.analysis.dates}>
        {found.type === "IMAGE" ? (
          <>
            {differ(found.image) && <p className="caution">{own.twoTimes}</p>}
            <ImageDates image={found.image} />
          </>
        ) : found.timeMs === null ? (
          <p>{messages.analysis.noTime(false)}</p>
        ) : (
          <>
            <p>{dateKind(found)}</p>
            <Facts
              facts={[
                [messages.analysis.here, messages.analysis.timeOf(found.timeMs)],
                [messages.analysis.inUtc, messages.analysis.utc(found.timeMs)],
              ]}
            />
            <p>
              <small>{item.original === null ? own.ownDate : own.phoneDate}</small>
            </p>
          </>
        )}
      </Card>
      <Card title={messages.analysis.source} icon="evidence">
        <Facts facts={facts} />
      </Card>
      {found.type !== "IMAGE" &&
        (reading ? (
          <DocumentText caseId={caseId} objectId={evidence.objectId} run={run} />
        ) : (
          // Com as setas passa-se por muitos: só se lê o que se pedir.
          <button
            type="button"
            onClick={() => {
              setReading(true);
            }}
          >
            {own.whole}
          </button>
        ))}
    </div>
  );
}
