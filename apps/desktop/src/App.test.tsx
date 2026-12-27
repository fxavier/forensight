import { renderToStaticMarkup } from "react-dom/server";
import { describe, expect, it } from "vitest";

import { StatusView } from "./App";
import type { AppStatus, LicenceStatus, SessionStatus } from "./generated";
import type { Run } from "./run";

const run: Run = () => Promise.resolve(null);

function view(status: Partial<AppStatus>) {
  const loaded: AppStatus = {
    version: "9.8.7",
    broker: "active",
    storage: "ready",
    session: null,
    activity: null,
    licence: null,
    ...status,
  };
  return renderToStaticMarkup(
    <StatusView state={{ kind: "loaded", status: loaded, stale: false }} run={run} />,
  );
}

const session = (changes: Partial<SessionStatus>): SessionStatus => ({
  displayName: "Ana Sitoe",
  role: "OPERATOR",
  locked: false,
  passwordRequired: false,
  key: { code: "1a2b-3c4d-5e6f-7a8b", verified: true },
  ...changes,
});

const inputs = (html: string) => html.match(/<input [^>]*>/g) ?? [];

const attribute = (tag: string, name: string) =>
  new RegExp(` ${name}="([^"]*)"`).exec(tag)?.[1] ?? "";

/** Cada campo tem de ter uma etiqueta ligada a ele. */
function labels(html: string) {
  return inputs(html).map((input) => {
    expect(html).toContain(`<label for="${attribute(input, "id")}">`);
    return attribute(input, "name");
  });
}

describe("StatusView", () => {
  it("shows the product version once loaded", () => {
    const html = view({});

    expect(html).toMatch(/<main[ >]/);
    // O título é o logótipo: quem não o vê ouve o nome do produto.
    expect(html).toMatch(/<h1>.*<img [^>]*alt="ForenSight".*<\/h1>/);
    // A CSP não deixa carregar imagens de outro sítio.
    expect(attribute(html, "src")).toMatch(/^data:image\/png;base64,/);
    expect(attribute(html, "srcSet")).toMatch(/^data:image\/png;base64,/);
    expect(html).toContain("Versão 9.8.7");
  });

  it.each([
    ["starting", "a arrancar"],
    ["active", "ativo"],
    ["unavailable", "indisponível"],
    ["altered", "não arrancou. Um ficheiro do programa falta"],
  ] as const)("announces the broker as %s", (broker, text) => {
    expect(view({ broker })).toMatch(
      new RegExp(`role="status"[^>]*>Serviço de evidência: ${text}`),
    );
  });

  it("says that it is loading", () => {
    const html = renderToStaticMarkup(
      <StatusView state={{ kind: "loading" }} run={run} />,
    );

    expect(html).toContain("A carregar a versão…");
  });

  it("announces the failure instead of a version", () => {
    const html = renderToStaticMarkup(
      <StatusView state={{ kind: "error" }} run={run} />,
    );

    expect(html).toMatch(
      /role="alert"[^>]*>Não foi possível obter a versão da aplicação\./,
    );
    expect(html).not.toContain("Versão ");
  });

  it("asks for the first administrator, without suggesting credentials", () => {
    const html = view({ storage: "setupRequired" });

    expect(html).toContain("Criar a conta de administrador");
    expect(labels(html)).toEqual([
      "displayName",
      "username",
      "password",
      "confirmation",
    ]);
    expect(html).not.toMatch(/value=|placeholder=/);
    expect(html).toMatch(/<button type="submit"/);
  });

  it("asks who is entering", () => {
    const html = view({});

    expect(labels(html)).toEqual(["username", "password"]);
    const [username = "", password = ""] = inputs(html);
    expect(username).toMatch(/autofocus/i);
    expect(attribute(password, "type")).toBe("password");
  });

  it("asks only for the password of a locked session", () => {
    const html = view({ session: session({ locked: true }) });

    expect(html).toContain("A sessão de Ana Sitoe está bloqueada");
    expect(labels(html)).toEqual(["password"]);
    expect(html).toContain("Terminar sessão");
    expect(html).not.toContain(">Bloquear<");
  });

  it("lets an active session be locked or ended", () => {
    const html = view({ session: session({}) });

    expect(html).toContain("Sessão de Ana Sitoe");
    expect(html).toContain(">Bloquear<");
    expect(html).toContain(">Terminar sessão<");
    expect(labels(html)).toEqual([]);
  });

  it("only lets a temporary password be replaced", () => {
    const html = view({
      session: session({ passwordRequired: true, key: null }),
    });

    expect(html).toContain("Definir a sua palavra-passe");
    expect(html).toContain("se sair antes disso");
    expect(labels(html)).toEqual(["password", "confirmation"]);
    expect(html).toContain("Terminar sessão");
    expect(html).not.toMatch(/>Bloquear<|<table/);
  });

  it("offers to verify only a key that is not verified yet", () => {
    const key = { code: "1a2b-3c4d-5e6f-7a8b", verified: false };
    const html = view({ session: session({ key }) });

    expect(html).toContain(key.code);
    expect(labels(html)).toEqual(["username", "password"]);
    expect(view({ session: session({}) })).toContain(key.code);
  });

  it.each([
    ["inUse", "já está aberta"],
    ["keyUnavailable", "não entregou a chave"],
    ["unreadable", "danificada"],
    ["newer", "versão mais recente"],
    ["unavailable", "Não foi possível usar a base de dados"],
  ] as const)("explains %s and offers no form", (storage, text) => {
    const html = view({ storage });

    expect(html).toMatch(new RegExp(`role="alert"[^>]*>[^<]*${text}`));
    expect(labels(html)).toEqual([]);
  });
});

/** LIC-001: o que o ecrã diz do período experimental e da licença. */
describe("the licence", () => {
  const show = (changes: Partial<LicenceStatus>, own: Partial<SessionStatus> | null = null) =>
    view({
      session: own && session(own),
      licence: {
        installation: "1A2B-3C4D-5E6F-7A8B-9C0D",
        client: null,
        endsMs: Date.UTC(2027, 0, 25),
        daysLeft: 12,
        clockBehindMs: null,
        ...changes,
      },
    });

  it.each([
    [{}, "status", "Período experimental: faltam 12 dias."],
    [{ daysLeft: 1 }, "status", "Período experimental: falta 1 dia."],
    [{ daysLeft: 0 }, "alert", "O período experimental terminou em"],
    [{ client: "Polícia", daysLeft: 31 }, "status", "Licença de Polícia, até"],
    [{ client: "Polícia", daysLeft: 30 }, "status", "acaba dentro de 30 dias"],
    [{ client: "Polícia", daysLeft: 0 }, "alert", "A licença de Polícia terminou em"],
    [{ clockBehindMs: Date.UTC(2027, 0, 1) }, "alert", "Este computador já marcou"],
  ])("says %o", (changes, role, text) => {
    expect(show(changes)).toMatch(new RegExp(`role="${role}">[^<]*${text}`));
  });

  it("offers to install one only to who may, with the session open", () => {
    const offered = (own: Partial<SessionStatus> | null) =>
      show({}, own).includes("Instalar licença");
    expect(offered({ role: "ADMIN" })).toBe(true);
    expect(offered({ role: "LAB_MANAGER" })).toBe(true);
    expect(offered(null)).toBe(false);
    expect(offered({ role: "OPERATOR" })).toBe(false);
    expect(offered({ role: "ADMIN", locked: true })).toBe(false);
    expect(offered({ role: "ADMIN", passwordRequired: true, key: null })).toBe(false);
    expect(show({}, { role: "ADMIN" })).toContain("1A2B-3C4D-5E6F-7A8B-9C0D");
  });
});
