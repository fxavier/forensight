import {
  type CSSProperties,
  type KeyboardEvent,
  type PointerEvent,
  type ReactNode,
  useId,
  useState,
} from "react";

import { messages } from "./messages";

const text = messages.ui;

/** Traços de 16 por 16, com a cor do texto. São decoração: o nome está sempre escrito ao lado. */
const ICONS = {
  cases: "M2 4.5h4l1.5 1.5H14v7H2z",
  accounts: "M8 8a2.5 2.5 0 1 0 0-5 2.5 2.5 0 0 0 0 5zM3 13.5c.5-2.5 2.5-3.5 5-3.5s4.5 1 5 3.5",
  keys: "M5.5 10.5a3 3 0 1 1 2.6-4.5H14v2.5h-1.5V10H10.5V8.5H8.1a3 3 0 0 1-2.6 2z",
  licence: "M3 2.5h10v11H3zM5.5 6h5M5.5 8.5h5M5.5 11h2.5",
  summary: "M2.5 2.5h4.5v5H2.5zM9 2.5h4.5v3H9zM9 7.5h4.5v6H9zM2.5 9.5h4.5v4H2.5z",
  extract: "M5 1.5h6v9H5zM8 12v3M6 13.2l2 1.8 2-1.8M7.2 9h1.6",
  evidence: "M2.5 3h11v3h-11zM3.5 6v7.5h9V6M6.5 8.5h3",
  analyses: "M7 2.5a4.5 4.5 0 1 0 0 9 4.5 4.5 0 0 0 0-9zM10.3 10.3l3.7 3.7M5 7h1l1-2 1 3.5L8.8 7H9.5",
  search: "M7 2.5a4.5 4.5 0 1 0 0 9 4.5 4.5 0 0 0 0-9zM10.3 10.3l3.7 3.7",
  timeline: "M2 13.5h12M4 13.5v-4M7 13.5v-8M10 13.5v-6M13 13.5v-10",
  links: "M4 5.5a1.8 1.8 0 1 0 0-3.6 1.8 1.8 0 0 0 0 3.6zM12 7.5a1.8 1.8 0 1 0 0-3.6 1.8 1.8 0 0 0 0 3.6zM6 14a1.8 1.8 0 1 0 0-3.6A1.8 1.8 0 0 0 6 14zM5.7 4.2l4.6 1M4.4 5.4l1.2 5M10.8 7.1l-3.6 3.8",
  report: "M3.5 1.5h6l3 3v10h-9zM9.5 1.5v3h3M5.5 8h5M5.5 10.5h5",
  custody: "M8 1.5l5.5 2v4c0 3.5-2.5 6-5.5 7-3-1-5.5-3.5-5.5-7v-4zM5.5 8l1.8 1.8L10.8 6",
  message: "M2 3h12v8H7l-3 2.5V11H2z",
  call: "M4 2l2.5 3-1.3 1.5c.8 1.8 2.2 3.2 4 4L10.8 9.2 14 11.5c-.5 1.8-1.5 2.5-3 2.3C6.5 13 3 9.5 2.2 5 2 3.5 2.5 2.5 4 2z",
  contact: "M3 2h10v12H3zM8 8a1.8 1.8 0 1 0 0-3.6A1.8 1.8 0 0 0 8 8zM5.3 11.5c.3-1.4 1.3-2 2.7-2s2.4.6 2.7 2M1.5 5H3M1.5 11H3",
  group: "M6 7.5a2 2 0 1 0 0-4 2 2 0 0 0 0 4zM2 12.5c.3-2 1.7-3 4-3s3.7 1 4 3M11 7.5a1.7 1.7 0 1 0-.8-3.2M11.5 9.5c1.5.1 2.3 1 2.5 2.5",
  image: "M2 3h12v10H2zM2 11l3.5-3.5 3 3L10.5 8.5 14 12M10.5 6.5h.01",
  file: "M3.5 1.5h6l3 3v10h-9zM9.5 1.5v3h3",
  clip: "M11.5 5.5l-5 5a1.6 1.6 0 0 1-2.3-2.3l5.3-5.3a2.7 2.7 0 0 1 3.8 3.8l-5.5 5.5a3.7 3.7 0 0 1-5.3-5.3L6.5 3",
  flag: "M3.5 14.5v-12h8.5l-2 3 2 3h-8.5",
  lost: "M2.5 8a5.5 5.5 0 1 0 1.8-4M2.5 2.5V5H5M8 5v3.2l2 1.3",
  ok: "M3 8.5l3.2 3L13 4.5",
  warn: "M8 2l6.5 11.5h-13zM8 6.5v3.2M8 11.5v.1",
  bad: "M4 4l8 8M12 4l-8 8",
  info: "M8 2a6 6 0 1 0 0 12A6 6 0 0 0 8 2zM8 7.3V11M8 5v.1",
  panel: "M2 3h12v10H2zM10 3v10",
  close: "M4 4l8 8M12 4l-8 8",
  lock: "M4 7h8v6.5H4zM5.5 7V5a2.5 2.5 0 0 1 5 0v2",
} as const;
export type IconName = keyof typeof ICONS;

export function Icon({ name }: { name: IconName }) {
  return (
    <svg className="icon" viewBox="0 0 16 16" aria-hidden="true" focusable="false">
      <path d={ICONS[name]} />
    </svg>
  );
}

export type Tone = "ok" | "warn" | "bad" | "info" | "quiet";
const TONE_ICON: Record<Exclude<Tone, "quiet">, IconName> = {
  ok: "ok",
  warn: "warn",
  bad: "bad",
  info: "info",
};

/** Um estado, por palavras e com um sinal: a cor nunca é a única coisa que o diz. */
export function Badge({ tone, children }: { tone: Tone; children: ReactNode }) {
  return (
    <span className={`badge ${tone}`}>
      {tone !== "quiet" && <Icon name={TONE_ICON[tone]} />}
      {children}
    </span>
  );
}

/** Nomes e valores, alinhados. */
export function Facts({ facts }: { facts: [string, ReactNode][] }) {
  return (
    <dl>
      {facts.map(([name, value]) => (
        <div key={name}>
          <dt>{name}</dt>
          <dd>{value}</dd>
        </div>
      ))}
    </dl>
  );
}

/** Um painel com título. O que faz fica à direita dele. */
export function Card(props: {
  title: string;
  icon?: IconName;
  /** Quantos há, ou um estado. */
  note?: ReactNode;
  actions?: ReactNode;
  children: ReactNode;
}) {
  const id = useId();
  return (
    <section className="card" aria-labelledby={id}>
      <header>
        {props.icon && <Icon name={props.icon} />}
        <h5 id={id}>{props.title}</h5>
        {props.note !== undefined && <span className="note">{props.note}</span>}
        {props.actions !== undefined && <div className="tools">{props.actions}</div>}
      </header>
      <div className="body">{props.children}</div>
    </section>
  );
}

/** Não há nada para mostrar, e porquê. */
export function Empty({ icon, children }: { icon: IconName; children: ReactNode }) {
  return (
    <div className="empty">
      <Icon name={icon} />
      {children}
    </div>
  );
}

const MIN = 160;
const MAX = 640;
const STEP = 24;

/** A divisória que muda a largura de um painel, com o rato ou com as setas. */
function Divider(props: {
  label: string;
  /** Para que lado o painel cresce. */
  grows: 1 | -1;
  width: number;
  onWidth: (width: number) => void;
}) {
  const { grows, width } = props;
  const set = (next: number) => {
    props.onWidth(Math.min(MAX, Math.max(MIN, next)));
  };
  return (
    <div
      className="divider"
      role="separator"
      aria-orientation="vertical"
      aria-label={props.label}
      aria-valuemin={MIN}
      aria-valuemax={MAX}
      aria-valuenow={width}
      tabIndex={0}
      onKeyDown={(event: KeyboardEvent) => {
        const way = event.key === "ArrowRight" ? 1 : event.key === "ArrowLeft" ? -1 : 0;
        if (way === 0) return;
        event.preventDefault();
        set(width + way * grows * STEP);
      }}
      onPointerDown={(event: PointerEvent<HTMLDivElement>) => {
        event.currentTarget.setPointerCapture(event.pointerId);
      }}
      onPointerMove={(event: PointerEvent<HTMLDivElement>) => {
        if (event.currentTarget.hasPointerCapture(event.pointerId)) set(width + event.movementX * grows);
      }}
    />
  );
}

/**
 * A bancada: o que há à esquerda, os resultados ao meio e o pormenor do escolhido à direita. Cada parte desliza
 * sozinha. Os painéis dos lados mudam de largura e o da direita pode fechar-se.
 */
export function Workbench(props: {
  left?: { label: string; children: ReactNode };
  children: ReactNode;
  right?: { label: string; children: ReactNode };
}) {
  const { left, right } = props;
  const [widths, setWidths] = useState({ left: 208, right: 304 });
  const [open, setOpen] = useState(true);
  const style = {
    "--left": `${String(widths.left)}px`,
    "--right": `${String(widths.right)}px`,
  } as CSSProperties;
  return (
    <div className="workbench" style={style}>
      {left && (
        <>
          <div className="pane left" role="group" aria-label={left.label}>
            {left.children}
          </div>
          <Divider
            label={text.resize(left.label)}
            grows={1}
            width={widths.left}
            onWidth={(width) => {
              setWidths((last) => ({ ...last, left: width }));
            }}
          />
        </>
      )}
      <div className="pane center">{props.children}</div>
      {right && open && (
        <Divider
          label={text.resize(right.label)}
          grows={-1}
          width={widths.right}
          onWidth={(width) => {
            setWidths((last) => ({ ...last, right: width }));
          }}
        />
      )}
      {right && (
        <div className={open ? "pane right" : "pane right shut"} role="group" aria-label={right.label}>
          <button
            type="button"
            className="plain fold"
            aria-expanded={open}
            onClick={() => {
              setOpen(!open);
            }}
          >
            <Icon name="panel" />
            <span>{open ? text.fold(right.label) : text.unfold(right.label)}</span>
          </button>
          {/* Fica montado: o que se está a escrever nele não se perde. */}
          <div className="inside" hidden={!open}>
            {right.children}
          </div>
        </div>
      )}
    </div>
  );
}
