import { createContext, type Dispatch, type ReactNode, type SetStateAction, use } from "react";

import type { Activity, CaseStatus, Role } from "./generated";
import { messages } from "./messages";

const text = messages.menu;

/** Quem recebe evidência, e quem a analisa. O dispatcher volta a confirmar tudo. */
export const CREATORS: Role[] = ["OPERATOR", "LAB_MANAGER"];
export const ANALYSTS: Role[] = ["EXAMINER", "LAB_MANAGER"];

export type General = "cases" | "accounts" | "keys";
/** As partes de um caso aberto. */
export type Part =
  | "summary"
  | "extract"
  | "evidence"
  | "analyses"
  | "search"
  | "report"
  | "custody";
export type Place = General | Part;

const GENERAL: General[] = ["cases", "accounts", "keys"];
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
  parts.push("evidence", "analyses", "search");
  if (role !== "REVIEWER") parts.push("report");
  parts.push("custody");
  return parts;
}

const Current = createContext<{ place: Place; go: Dispatch<SetStateAction<Place>> }>({
  place: "cases",
  go: () => undefined,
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

export function Menu(props: {
  parts: Part[];
  /** O número do caso aberto. */
  number: string | null;
  activity: Activity | null;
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
            {text.places[item]}
          </button>
        </li>
      ))}
    </ul>
  );
  const working = props.activity && messages.evidence.activities[props.activity.kind].name;
  return (
    <nav aria-label={text.label}>
      {list(GENERAL)}
      {props.number !== null && (
        <>
          <h2>{messages.cases.title(props.number, props.number)}</h2>
          {list(props.parts)}
        </>
      )}
      {/* Vê-se de qualquer ecrã que há trabalho a correr. */}
      {props.activity && (
        <p>
          {text.working(working ?? "", props.activity.percent)}
          <progress max={100} value={props.activity.percent} aria-label={text.progress} />
        </p>
      )}
    </nav>
  );
}
