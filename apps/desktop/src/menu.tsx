import { createContext, type Dispatch, type ReactNode, type SetStateAction, use } from "react";

import type { ArtifactKind, CaseStatus, Role } from "./generated";
import { messages } from "./messages";
import { Icon, type IconName } from "./ui";

const text = messages.menu;

/** Quem recebe evidência, e quem a analisa. O dispatcher volta a confirmar tudo. */
export const CREATORS: Role[] = ["OPERATOR", "LAB_MANAGER"];
export const ANALYSTS: Role[] = ["EXAMINER", "LAB_MANAGER"];

export type General = "cases" | "accounts" | "keys" | "licence";
/** As partes de um caso aberto. */
export type Part =
  | "summary"
  | "extract"
  | "evidence"
  | "search"
  | "timeline"
  | "links"
  | "conversations"
  | "images"
  | "analyses"
  | "report"
  | "custody";
export type Place = General | Part;

/** Os que têm um desenho com outro nome. */
const ICONS: Partial<Record<Place, IconName>> = { conversations: "message", images: "image" };
const iconOf = (place: Place): IconName =>
  ICONS[place] ?? (place as Exclude<Place, "conversations" | "images">);

const GENERAL: General[] = ["cases", "accounts", "keys", "licence"];
export const isPart = (place: Place): place is Part =>
  !(GENERAL as Place[]).includes(place);

/** Onde se começa. Sem a chave verificada, só quem administra tem que fazer: criar as contas. */
export function home(role: Role, keyVerified: boolean): Place {
  if (role === "ADMIN") return "accounts";
  return keyVerified ? "cases" : "keys";
}

export function partsOf(role: Role, status: CaseStatus): Part[] {
  const parts: Part[] = ["summary"];
  if (CREATORS.includes(role) && status === "OPEN") parts.push("extract");
  parts.push("evidence", "search", "timeline", "links", "conversations", "images", "analyses");
  if (role !== "REVIEWER") parts.push("report");
  parts.push("custody");
  return parts;
}

/** O que se pede ao explorador de artefactos a partir de outro sítio. O que falta fica sem filtro. */
export interface Ask {
  /** O caso a que pertence: noutro não vale. */
  caseId: string;
  text?: string;
  kind?: ArtifactKind;
  lost?: boolean;
  marked?: boolean;
  /** Muda a cada pedido: o mesmo outra vez também conta. */
  turn: number;
}

const Current = createContext<{
  place: Place;
  go: Dispatch<SetStateAction<Place>>;
  asked: Ask | null;
  /** Leva ao explorador, já com isto pedido. */
  look: (ask: Omit<Ask, "turn" | "caseId">) => void;
}>({
  place: "cases",
  go: () => undefined,
  asked: null,
  look: () => undefined,
});
export const Navigation = Current.Provider;
export const useNavigation = () => use(Current);

/**
 * Um ecrã. Os outros ficam montados, só escondidos: mudar de um para outro não apaga o que se está a escrever nem
 * o que se abriu.
 */
export function Screen(props: { place: Place | "case"; children: ReactNode }) {
  const { place } = useNavigation();
  const shown = props.place === "case" ? isPart(place) : place === props.place;
  return (
    <div className="screen" hidden={!shown}>
      {props.children}
    </div>
  );
}

export function Menu({ parts, number }: {
  parts: Part[];
  /** O número do caso aberto. */
  number: string | null;
}) {
  const { place, go } = useNavigation();
  const list = (places: Place[]) => (
    <ul>
      {places.map((item) => (
        <li key={item}>
          <button
            type="button"
            aria-current={item === place ? "page" : undefined}
            onClick={() => {
              go(item);
            }}
          >
            <Icon name={iconOf(item)} />
            {text.places[item]}
          </button>
        </li>
      ))}
    </ul>
  );
  return (
    <nav aria-label={text.label}>
      <h2>{messages.shell.general}</h2>
      {list(GENERAL)}
      {number !== null && (
        <>
          <h2>{messages.cases.title(number, number)}</h2>
          {list(parts)}
        </>
      )}
    </nav>
  );
}
