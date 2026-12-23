import { renderToStaticMarkup } from "react-dom/server";
import { describe, expect, it } from "vitest";

import { StatusView } from "./App";

describe("StatusView", () => {
  it("shows the product version once loaded", () => {
    const html = renderToStaticMarkup(
      <StatusView 
        state={{
          kind: "loaded",
          status: { version: "9.8.7", broker: "active" },
        }}
      />,
    );

    expect(html).toMatch(/<main[ >]/);
    expect(html).toMatch(/<h1[^>]*>ForenSight<\/h1>/);
    expect(html).toContain("Versão 9.8.7");
  });

  it.each([
    ["starting", "a arrancar"],
    ["active", "ativo"],
    ["unavailable", "indisponível"],
  ] as const)("announces the broker as %s", (broker, text) => {
    const html = renderToStaticMarkup(
      <StatusView
        state={{ kind: "loaded", status: { version: "9.8.7", broker } }}
      />,
    );

    expect(html).toMatch(
      new RegExp(`role="status"[^>]*>Serviço de evidência: ${text}`),
    );
  });

  it("says that it is loading", () => {
    const html = renderToStaticMarkup(
      <StatusView state={{ kind: "loading" }} />,
    );

    expect(html).toContain("A carregar a versão…");
  });

  it("announces the failure instead of a version", () => {
    const html = renderToStaticMarkup(<StatusView state={{ kind: "error" }} />);

    expect(html).toMatch(
      /role="alert"[^>]*>Não foi possível obter a versão da aplicação\./,
    );
    expect(html).not.toContain("Versão ");
  });
});
