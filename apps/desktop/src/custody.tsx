import type { ReactNode } from "react";

import type { CustodyEntry, CustodyView } from "./generated";
import { messages } from "./messages";
import { Badge, Card } from "./ui";

const text = messages.cases;

const when = (event: CustodyEntry) =>
  event.occurredAt === null ? text.unknown : messages.dateTime(event.occurredAt);

/**
 * Eventos seguidos que dizem o mesmo, da mesma pessoa. Um telefone recusa centenas de pastas, uma por evento, e
 * escondiam os outros. Um ilegível fica sempre só, e uma linha nunca passa por cima de um que falte nem do sítio
 * onde a cadeia se parte.
 */
function runs(
  events: CustodyEntry[],
  broken: number | undefined,
): [CustodyEntry, ...CustodyEntry[]][] {
  const found: [CustodyEntry, ...CustodyEntry[]][] = [];
  for (const event of events) {
    const last = found.at(-1);
    if (
      last &&
      event.seq === last[0].seq + last.length &&
      event.seq !== broken &&
      last[0].seq !== broken &&
      event.action !== null &&
      last[0].actor === event.actor &&
      text.action(last[0]) === text.action(event)
    ) {
      last.push(event);
    } else found.push([event]);
  }
  return found;
}

/** Nem a cadeia se parte, nem lhe falta o que este computador assinou. */
export const isIntact = ({ broken, anchoring }: CustodyView) =>
  broken === null && anchoring.signed === "CONSISTENT";

/** O estado da cadeia, os pontos de controlo e os eventos. */
export function CustodyPanel(props: {
  custody: CustodyView;
  checkpoints: ReactNode;
  onEarlier: () => void;
}) {
  const { custody } = props;
  const intact = isIntact(custody);
  return (
    <div className="custody">
      <div className="columns">
        <Card
          title={text.custody}
          icon="custody"
          note={
            <Badge tone={intact ? "ok" : "bad"}>
              {intact ? text.standing.ok : text.standing.bad}
            </Badge>
          }
        >
          {!custody.broken && <p>{text.intact(custody.total)}</p>}
          {custody.events.some((event) => event.action === "CASE_RECOVERED") && (
            <p>{text.recovered}</p>
          )}
        </Card>
        {props.checkpoints}
      </div>
      <Card
        title={text.events}
        icon="report"
        note={text.shown(custody.events.length, custody.total)}
        actions={
          custody.earlier && (
            <button type="button" onClick={props.onEarlier}>
              {text.earlier}
            </button>
          )
        }
      >
        <table>
          <thead>
            <tr>
              <th scope="col">{text.event}</th>
              <th scope="col">{text.when}</th>
              <th scope="col">{text.who}</th>
              <th scope="col">{text.what}</th>
            </tr>
          </thead>
          <tbody>
            {runs(custody.events, custody.broken?.seq).map(([first, ...rest]) => {
              const last = rest.at(-1);
              return (
                <tr key={first.seq}>
                  <th scope="row">{last ? text.range(first.seq, last.seq) : first.seq}</th>
                  <td>
                    {last && when(last) !== when(first)
                      ? `${when(first)} a ${when(last)}`
                      : when(first)}
                  </td>
                  <td>{first.actor ?? text.unknown}</td>
                  <td className="free">
                    {last ? (
                      <details>
                        <summary>{text.equal(rest.length + 1, text.action(first))}</summary>
                        <ul>
                          {[first, ...rest].map((event) => (
                            <li key={event.seq}>{`${String(event.seq)}, ${when(event)}`}</li>
                          ))}
                        </ul>
                      </details>
                    ) : (
                      text.action(first)
                    )}
                  </td>
                </tr>
              );
            })}
          </tbody>
        </table>
      </Card>
    </div>
  );
}
