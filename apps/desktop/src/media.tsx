import { createContext, type ReactNode, use, useEffect, useRef, useState } from "react";

import type { PreviewView } from "./generated";
import { messages } from "./messages";
import type { Run } from "./run";

const text = messages.media;

interface Pictures {
  /** Se é para as mostrar. Começa por não: podem ser chocantes, e convertê-las demora. */
  shown: boolean;
  show: (shown: boolean) => void;
  /** Uma de cada vez: a seguinte espera pela anterior. */
  load: (objectId: string, wanted: () => boolean) => Promise<PreviewView | string | null>;
}

const Context = createContext<Pictures>({
  shown: false,
  show: () => undefined,
  load: () => Promise.resolve(null),
});

/** As imagens do caso, convertidas num processo à parte. O ficheiro original nunca chega aqui. */
export function Viewing({ caseId, run, children }: { caseId: string; run: Run; children: ReactNode }) {
  const [shown, show] = useState(false);
  const last = useRef<Promise<unknown>>(Promise.resolve());
  const load: Pictures["load"] = (objectId, wanted) => {
    const next = last.current.then(async () => {
      if (!wanted()) return null;
      let found: PreviewView | null = null;
      const failure = await run("preview_media", { caseId, objectId }, (view) => {
        found = view;
      });
      return failure ?? found;
    });
    last.current = next;
    return next;
  };
  return <Context value={{ shown, show, load }}>{children}</Context>;
}

/** Liga e desliga todas as imagens. */
export function PicturesSwitch() {
  const { shown, show } = use(Context);
  return (
    <>
      <button
        type="button"
        aria-pressed={shown}
        onClick={() => {
          show(!shown);
        }}
      >
        {shown ? text.hide : text.show}
      </button>
      {shown && <p>{text.hint}</p>}
    </>
  );
}

/** A cópia de uma imagem selada, se é para as mostrar. */
export function Picture({ objectId, name }: { objectId: string; name: string }) {
  const { shown } = use(Context);
  return shown ? <Near key={objectId} objectId={objectId} name={name} /> : null;
}

/** Só pede a imagem quando está perto de se ver, e larga-a quando se afasta: uma página pode ter centenas. */
function Near(picture: { objectId: string; name: string }) {
  const place = useRef<HTMLDivElement>(null);
  const [near, setNear] = useState(false);
  const [large, setLarge] = useState(false);
  useEffect(() => {
    const watch = new IntersectionObserver(
      (entries) => {
        setNear(entries.at(-1)?.isIntersecting ?? false);
      },
      { rootMargin: "600px 0px" },
    );
    if (place.current) watch.observe(place.current);
    return () => {
      watch.disconnect();
    };
  }, []);
  return (
    <div ref={place} className="place">
      {near && <Converted {...picture} large={large} onLarge={setLarge} />}
    </div>
  );
}

function Converted(props: {
  objectId: string;
  name: string;
  large: boolean;
  onLarge: (large: boolean) => void;
}) {
  const { objectId, name, large, onLarge } = props;
  const { load } = use(Context);
  const [found, setFound] = useState<PreviewView | string | null>(null);
  const loading = useRef(load);
  useEffect(() => {
    let wanted = true;
    void loading.current(objectId, () => wanted).then((view) => {
      if (wanted) setFound(view);
    });
    return () => {
      wanted = false;
    };
  }, [objectId]);
  if (found === null) return <p>{text.loading}</p>;
  if (typeof found === "string") return <p role="alert">{found}</p>;
  if (found.image === null) return <p role="alert">{text.failure(found.failure)}</p>;
  const { width, height, jpeg } = found.image;
  return (
    <figure>
      <button
        type="button"
        className="picture"
        aria-pressed={large}
        aria-label={`${large ? text.smaller : text.larger}: ${name}`}
        onClick={() => {
          onLarge(!large);
        }}
      >
        <img src={`data:image/jpeg;base64,${jpeg}`} alt="" />
      </button>
      <figcaption>
        <small>{text.size(width, height)}</small>
      </figcaption>
    </figure>
  );
}
