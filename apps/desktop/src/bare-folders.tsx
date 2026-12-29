import type { BareFoldersView } from "./generated";
import { messages } from "./messages";

const text = messages.bareFolders;

/** As pastas de um telefone que vieram sem nada. Não são falhas, mas podem ser pastas que ele não leu. */
export function BareFolders({ bare }: { bare: BareFoldersView | null }) {
  if (bare === null) return null;
  const more = bare.count - bare.paths.length;
  return (
    <>
      <p>{text.hint(bare.count)}</p>
      {bare.paths.length === 0 && <p>{text.notKept}</p>}
      {bare.paths.length > 0 && (
        <details>
          <summary>{text.which}</summary>
          <ul className="free">
            {bare.paths.map((path) => (
              <li key={path}>{path}</li>
            ))}
          </ul>
          {more > 0 && <p>{text.more(more)}</p>}
        </details>
      )}
    </>
  );
}
