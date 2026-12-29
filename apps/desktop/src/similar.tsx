import { useEffect, useEffectEvent, useRef, useState } from "react";

import { CredentialsForm } from "./form";
import type { Activity, SimilarImageView, SimilarView } from "./generated";
import { Picture } from "./media";
import { messages } from "./messages";
import { Progress } from "./progress";
import type { Run } from "./run";
import { Badge, Card, Facts } from "./ui";

const text = messages.similar;

/** O que se pode mandar fazer. Cada um devolve o erro, ou `null`. */
export interface Comparing {
  activity: Activity | null;
  /** `null` se esta pessoa não o pode fazer neste caso. */
  onStart: (() => Promise<string | null>) | null;
  onStop: () => Promise<string | null>;
}

/** O que ficou por comparar: o que não se encontrou aqui pode estar lá. */
function Missing({ view }: { view: SimilarView }) {
  const missing = text.missing(view);
  return missing.length === 0 ? null : (
    <div role="note">
      <p className="partial">{text.incomplete}</p>
      <ul>
        {missing.map((one) => (
          <li key={one}>{one}</li>
        ))}
      </ul>
    </div>
  );
}

function Found({ image }: { image: SimilarImageView }) {
  const name = image.original ?? image.path;
  return (
    <li>
      <Picture objectId={image.objectId} name={name} />
      <p className="free">{name}</p>
      <p>
        {image.identical ? (
          <Badge tone="ok">{text.identical}</Badge>
        ) : (
          <Badge tone="info">{text.alike}</Badge>
        )}{" "}
        {text.distance(image.distance)}
      </p>
      <p>
        <small>{text.origin(image)}</small>
      </p>
    </li>
  );
}

/** As imagens do caso parecidas com esta. Só se procuram quando alguém o pede. */
export function Similar(props: {
  caseId: string;
  objectId: string;
  comparing: Comparing;
  run: Run;
}) {
  const { caseId, objectId, run } = props;
  const { activity, onStart, onStop } = props.comparing;
  const [view, setView] = useState<SimilarView | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const running = activity?.kind === "COMPARISON" && activity.caseId === caseId;

  const load = async (skip: number) => {
    if (busy) return;
    setBusy(true);
    setError(
      await run("list_similar_images", { caseId, objectId, skip }, (page) => {
        setView((last) => (skip > 0 && last ? { ...page, images: [...last.images, ...page.images] } : page));
      }),
    );
    setBusy(false);
  };
  // Acabou de se comparar: o que se vê já não é tudo.
  const again = useEffectEvent(() => {
    if (view !== null) void load(0);
  });
  const before = useRef(running);
  useEffect(() => {
    if (before.current && !running) again();
    before.current = running;
  }, [running]);

  return (
    <Card title={text.title} icon="image">
      {error !== null && <p role="alert">{error}</p>}
      {view === null ? (
        <>
          <p>{text.hint}</p>
          <button type="button" aria-disabled={busy} onClick={() => void load(0)}>
            {text.search}
          </button>
        </>
      ) : (
        <>
          <p role="status">{text.found(view)}</p>
          {view.images.length > 0 && <p>{text.caution}</p>}
          <Missing view={view} />
          {running && <Progress activity={activity} />}
          {running && onStart && (
            <CredentialsForm untitled title={text.stop} submit={text.stop} onValues={onStop} />
          )}
          {activity === null && onStart && view.pending > 0 && (
            <>
              <CredentialsForm
                keep
                untitled
                title={text.start(view.pending)}
                submit={text.start(view.pending)}
                onValues={onStart}
              />
              <p>{text.startHint}</p>
            </>
          )}
          {view.images.length > 0 && (
            <ul className="similar" aria-label={text.title}>
              {view.images.map((image) => (
                <Found key={image.objectId} image={image} />
              ))}
            </ul>
          )}
          {view.images.length < view.total && (
            <button type="button" aria-disabled={busy} onClick={() => void load(view.images.length)}>
              {messages.analysis.more(view.total - view.images.length)}
            </button>
          )}
          <details>
            <summary>{text.about}</summary>
            <Facts facts={text.counts(view)} />
            <p>{text.method(view.limit)}</p>
          </details>
        </>
      )}
    </Card>
  );
}
