import { convertFileSrc } from "@tauri-apps/api/core";
import { createContext, type ReactNode, type RefObject, use, useEffect, useRef, useState } from "react";

import type { OpenedMedia, PreviewView } from "./generated";
import { messages } from "./messages";
import type { Run } from "./run";
import { Badge, Icon } from "./ui";

const text = messages.media;

interface Pictures {
  /** Se é para as mostrar. Começa por não: podem ser chocantes, e convertê-las demora. */
  shown: boolean;
  show: (shown: boolean) => void;
  /** Uma de cada vez: a seguinte espera pela anterior. */
  load: (objectId: string, wanted: () => boolean) => Promise<PreviewView | string | null>;
  /** O endereço de um vídeo ou de um áudio que se pode tocar, ou porque não. */
  open: (objectId: string) => Promise<{ source: string } | { failure: string }>;
}

const Context = createContext<Pictures>({
  shown: false,
  show: () => undefined,
  load: () => Promise.resolve(null),
  open: () => Promise.resolve({ failure: text.openFailure(null) }),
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
  const open: Pictures["open"] = async (objectId) => {
    let opened: OpenedMedia | null = null as OpenedMedia | null;
    const failure = await run("open_media", { caseId, objectId }, (view) => {
      opened = view;
    });
    if (failure !== null) return { failure };
    const format = opened?.format ?? null;
    if (format === null) return { failure: text.openFailure(opened?.failure ?? null) };
    return { source: convertFileSrc(`${caseId}.${objectId}.${format}`, "forensight-media") };
  };
  return <Context value={{ shown, show, load, open }}>{children}</Context>;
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

/** A mesma cópia, pequena e sem botão: na galeria, carregar nela é escolhê-la. */
export function Thumbnail({ objectId }: { objectId: string }) {
  const { shown } = use(Context);
  const place = useRef<HTMLSpanElement>(null);
  const near = useNear(place);
  return (
    <span ref={place} className="thumb">
      {shown && near ? <Small key={objectId} objectId={objectId} /> : <Icon name="image" />}
    </span>
  );
}

function Small({ objectId }: { objectId: string }) {
  const found = useConverted(objectId);
  if (found === null) return <small>{text.loading}</small>;
  if (typeof found === "string" || found.image === null)
    return (
      <Badge tone="warn">{text.notShown}</Badge>
    );
  return <img src={`data:image/jpeg;base64,${found.image.jpeg}`} alt="" draggable={false} />;
}

/** Só pede a imagem quando está perto de se ver, e larga-a quando se afasta: uma página pode ter centenas. */
function Near(picture: { objectId: string; name: string }) {
  const place = useRef<HTMLDivElement>(null);
  const near = useNear(place);
  const [large, setLarge] = useState(false);
  return (
    <div ref={place} className="place">
      {near && <Converted {...picture} large={large} onLarge={setLarge} />}
    </div>
  );
}

function useNear(place: RefObject<HTMLElement | null>) {
  const [near, setNear] = useState(false);
  useEffect(() => {
    const watch = new IntersectionObserver(
      (entries) => {
        setNear(entries.at(-1)?.isIntersecting ?? false);
      },
      // Cada painel desliza por si: sem a segunda, só contava o que já se vê nele.
      { rootMargin: "600px 0px", scrollMargin: "600px 0px" },
    );
    if (place.current) watch.observe(place.current);
    return () => {
      watch.disconnect();
    };
  }, [place]);
  return near;
}

/** A cópia, quando chegar a vez dela, ou porque não a há. */
function useConverted(objectId: string) {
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
  return found;
}

function Converted(props: {
  objectId: string;
  name: string;
  large: boolean;
  onLarge: (large: boolean) => void;
}) {
  const { objectId, name, large, onLarge } = props;
  const found = useConverted(objectId);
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
        <img src={`data:image/jpeg;base64,${jpeg}`} alt="" draggable={false} />
      </button>
      <figcaption>
        <small>{text.size(width, height)}</small>
      </figcaption>
    </figure>
  );
}

/** Uma função fixa, para só correr quando o elemento aparece. */
const focus = (element: HTMLElement | null) => {
  element?.focus();
};

/** Num ecrã escondido não se vê onde se para. */
const pauseHidden = (video: HTMLVideoElement | null | undefined) => {
  if (video?.closest("[hidden]")) video.pause();
};

/**
 * Um vídeo ou um áudio, que só se abre quando a pessoa carrega: aqui, a janela recebe o ficheiro original.
 * `audio` é o que diz a mensagem, e pode não ser verdade: toca-se sempre como vídeo, para não esconder a imagem.
 */
export function Player({ objectId, name, audio }: { objectId: string; name: string; audio: boolean }) {
  const { open } = use(Context);
  const [opened, setOpened] = useState<{ source: string } | { failure: string } | null>(null);
  const [busy, setBusy] = useState(false);
  const [blind, setBlind] = useState(false);
  const [closed, setClosed] = useState(false);
  const around = useRef<HTMLDivElement>(null);
  // Esconde-se com o ecrã, com o separador ou com o painel onde está.
  useEffect(() => {
    const watch = new MutationObserver(() => {
      pauseHidden(around.current?.querySelector("video"));
    });
    watch.observe(document.body, { subtree: true, attributes: true, attributeFilter: ["hidden"] });
    return () => {
      watch.disconnect();
    };
  }, []);

  if (opened !== null && "source" in opened) {
    return (
      <div ref={around}>
        <video
          ref={focus}
          className={blind ? "player sound" : "player"}
          src={opened.source}
          aria-label={name}
          controls
          controlsList="nodownload"
          autoPlay
          // Pode abrir depois de se ter mudado de ecrã.
          onPlay={(event) => {
            pauseHidden(event.currentTarget);
          }}
          onContextMenu={(event) => {
            event.preventDefault();
          }}
          onLoadedMetadata={(event) => {
            setBlind(event.currentTarget.videoWidth === 0);
          }}
          onError={() => {
            setClosed(true);
            setOpened({ failure: text.notPlayed });
          }}
        />
        {blind && (audio ? <p>{text.noPicture}</p> : <p role="alert">{text.onlySound}</p>)}
        <button
          type="button"
          aria-label={`${text.close}: ${name}`}
          onClick={() => {
            setClosed(true);
            setOpened(null);
          }}
        >
          {text.close}
        </button>
      </div>
    );
  }
  const label = audio ? text.openAudio : text.openVideo;
  return (
    <div>
      <button
        type="button"
        ref={closed ? focus : undefined}
        aria-label={`${label}: ${name}`}
        disabled={busy}
        onClick={() => {
          setBusy(true);
          setBlind(false);
          void open(objectId).then((result) => {
            setOpened(result);
            setBusy(false);
          });
        }}
      >
        {label}
      </button>
      {opened === null ? (
        <p>
          <small>{text.openWarning}</small>
        </p>
      ) : (
        <p role="alert">{opened.failure}</p>
      )}
    </div>
  );
}
