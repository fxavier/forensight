// @vitest-environment jsdom
import { act } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vitest";

import { App } from "./App";
import type {
  AppStatus,
  CommandError,
  RecoveryKeyStatus,
  Role,
  UserSummary,
} from "./generated";

const { invoke } = vi.hoisted(() => ({
  invoke:
    vi.fn<(command: string, args?: { input: unknown }) => Promise<unknown>>(),
}));
vi.mock("@tauri-apps/api/core", () => ({ invoke }));

let locked = false;
let role: Role = "ADMIN";
let users: UserSummary[] = [];
let verified = true;
let offline = false;
let recovery: RecoveryKeyStatus | null = null;
let unreadable = false;
let root: Root;

const status = (): AppStatus => ({
  version: "9.8.7",
  broker: "active",
  storage: "ready",
  session: {
    displayName: "Ana",
    role,
    locked,
    passwordRequired: false,
    key: { code: "1a2b-3c4d-5e6f-7a8b", verified },
  },
});

function button(text: string) {
  const found = [...document.querySelectorAll("button")].find(
    (item) => item.textContent === text,
  );
  if (!found) throw new Error(`no button ${text}`);
  return found;
}

const calls = (command: string) =>
  invoke.mock.calls.filter(([name]) => name === command).length;

beforeEach(async () => {
  vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
  vi.useFakeTimers();
  locked = false;
  role = "ADMIN";
  verified = true;
  offline = false;
  recovery = null;
  unreadable = false;
  users = [
    {
      id: "2",
      username: "rui",
      displayName: "Rui",
      role: "OPERATOR",
      enabled: true,
      key: null,
      verification: null,
      temporaryPasswordExpiresAt: null,
    },
  ];
  invoke.mockReset();
  invoke.mockImplementation((command) => {
    if (command === "get_app_status") {
      return offline
        ? Promise.reject(new Error("offline"))
        : Promise.resolve(status());
    }
    if (command === "list_users") return Promise.resolve(users);
    if (command === "get_recovery_key") {
      return unreadable
        ? Promise.reject(new Error("unreadable"))
        : Promise.resolve(recovery);
    }
    if (command === "create_recovery_key") {
      recovery = {
        createdBy: "Ana (ana)",
        createdAt: "2026-12-23T09:30:00Z",
        testedAt: null,
      };
      return Promise.resolve({ code: "0123-4567" });
    }
    if (command === "test_recovery_key" && recovery) {
      recovery = { ...recovery, testedAt: "2026-12-23T09:40:00Z" };
      return Promise.resolve(null);
    }
    if (command === "create_user") {
      return Promise.resolve({ temporaryPassword: "aaaa-bbbb" });
    }
    if (command === "lock" && locked) {
      const error: CommandError = {
        code: "SESSION_LOCKED",
        retryAfterSeconds: null,
      };
      // O contrato do Tauri: um comando falha com o valor de `CommandError`.
      // eslint-disable-next-line @typescript-eslint/prefer-promise-reject-errors
      return Promise.reject(error);
    }
    locked = command === "lock";
    if (command === "disable_user") users = [];
    if (command === "verify_user_key") verified = true;
    return Promise.resolve(null);
  });
  root = createRoot(document.body.appendChild(document.createElement("div")));
  await act(async () => {
    root.render(<App />);
    await vi.advanceTimersByTimeAsync(0);
  });
});

afterEach(() => {
  act(() => {
    root.unmount();
  });
  document.body.replaceChildren();
  vi.useRealTimers();
  vi.unstubAllGlobals();
});

const wait = (ms: number) =>
  act(async () => {
    await vi.advanceTimersByTimeAsync(ms);
  });

const press = (text: string) =>
  act(async () => {
    button(text).click();
    await vi.advanceTimersByTimeAsync(0);
  });

function type(name: string, value: string) {
  const forms = [...document.querySelectorAll("form")];
  const field = forms
    .find((form) => form.textContent.includes("Nome da pessoa"))
    ?.querySelector<HTMLInputElement>(`[name=${name}]`);
  if (!field) throw new Error(`no field ${name}`);
  field.value = value;
}

it("shows a temporary password once", async () => {
  type("displayName", "Eva");
  type("username", "eva");
  type("role", "EXAMINER");
  await press("Criar conta");

  expect(invoke).toHaveBeenCalledWith("create_user", {
    input: { displayName: "Eva", username: "eva", role: "EXAMINER" },
  });
  expect(document.querySelector("output")?.textContent).toBe("aaaa-bbbb");
  expect(document.body.textContent).toContain("temporária de Eva");
  expect(calls("list_users")).toBe(2);
  expect(document.activeElement?.tagName).toBe("OUTPUT");

  // Uma consulta falhada avisa, mas não apaga o que só aparece uma vez.
  vi.spyOn(console, "error").mockImplementation(() => undefined);
  offline = true;
  await wait(2000);
  expect(document.querySelector("[role=alert]")).not.toBeNull();
  expect(document.querySelector("output")?.textContent).toBe("aaaa-bbbb");
  offline = false;
  await wait(2000);
  expect(document.querySelector("[role=alert]")).toBeNull();

  await press("Já a copiei");
  expect(document.body.textContent).not.toContain("aaaa-bbbb");
});

it.each(["Terminar sessão", "Bloquear"])(
  "does not keep the old screen after %s",
  async (leave) => {
    vi.spyOn(console, "error").mockImplementation(() => undefined);
    offline = true;
    await press(leave);
    expect(document.querySelector("[role=alert]")).not.toBeNull();
    expect(document.body.textContent).not.toContain("1a2b-3c4d");
  },
);

it("reads the list again once the key is verified", async () => {
  verified = false;
  await wait(2000);
  const before = calls("list_users");
  await press("Confirmar a chave");

  expect(calls("verify_user_key")).toBe(1);
  expect(document.body.textContent).toContain("Já pode receber casos");
  expect(calls("list_users")).toBe(before + 1);
});

it("tests the stored copy of the recovery key, never the one on screen", async () => {
  expect(document.body.textContent).toContain("não se podem criar casos");
  expect(document.body.textContent).not.toContain("Gerar chave");
  role = "LAB_MANAGER";
  await wait(2000);
  await press("Gerar chave de recuperação");

  expect(calls("reauthenticate")).toBe(1);
  expect(document.querySelector("output")?.textContent).toBe("0123-4567");
  expect(document.querySelector("[name=code]")).toBeNull();

  await press("Já o escrevi em papel");
  expect(document.body.textContent).not.toContain("0123-4567");
  const field = document.querySelector<HTMLInputElement>("[name=code]");
  if (!field) throw new Error("no field");
  expect(document.activeElement).toBe(field);
  field.value = "0123 4567";
  await press("Testar a cópia guardada");
  expect(invoke).toHaveBeenCalledWith("test_recovery_key", {
    input: { code: "0123 4567" },
  });
  expect(document.activeElement?.getAttribute("role")).toBe("status");
  expect(document.activeElement?.textContent).toContain("Testada em");
  expect(document.body.textContent).not.toContain("Gerar chave");
});

it("never offers another recovery key without knowing the current one", async () => {
  role = "LAB_MANAGER";
  await wait(2000);
  unreadable = true;
  await press("Gerar chave de recuperação");
  await press("Já o escrevi em papel");
  expect(document.body.textContent).not.toContain("Gerar chave");

  unreadable = false;
  await press("Atualizar");
  expect(document.querySelector("[name=code]")).not.toBeNull();
  // Quem perdeu o código tem de poder gerar outra.
  await press("Gerar chave de recuperação");
  expect(calls("create_recovery_key")).toBe(2);
});

it("does not offer the recovery key to an unverified manager", async () => {
  role = "LAB_MANAGER";
  verified = false;
  await wait(2000);
  expect(document.body.textContent).toContain("Para a gerar ou testar");
  expect(document.body.textContent).not.toContain("Gerar chave");
});

it("asks for confirmation before disabling an account", async () => {
  await press("Desativar");
  expect(calls("disable_user")).toBe(0);
  await press("Cancelar");
  await press("Desativar");
  await press("Confirmar desativação");

  expect(invoke).toHaveBeenCalledWith("disable_user", {
    input: { userId: "2" },
  });
  expect(document.querySelector("tbody")?.textContent).toBe("");
});

it("offers account management only to the administrator", async () => {
  expect(document.body.textContent).toContain("Sem palavra-passe válida");
  role = "OPERATOR";
  await act(async () => {
    await vi.advanceTimersByTimeAsync(2000);
  });

  expect(document.querySelector("tbody")?.textContent).toContain("Rui");
  expect(document.body.textContent).toContain("Ainda sem chave");
  expect(document.querySelector("form, details")).toBeNull();
});

it("does not read the list again on every status poll", async () => {
  await act(async () => {
    await vi.advanceTimersByTimeAsync(10_000);
  });
  expect(calls("get_app_status")).toBeGreaterThan(4);
  // Ler a lista conta como atividade e impediria o bloqueio por inatividade.
  expect(calls("list_users")).toBe(1);
});

it("ignores a second click while a command is running", async () => {
  // Dois eventos separados, antes de haver resposta ao primeiro.
  for (let click = 0; click < 2; click++) {
    act(() => {
      button("Bloquear").click();
    });
  }
  await act(async () => {
    await vi.advanceTimersByTimeAsync(0);
  });

  expect(calls("lock")).toBe(1);
  expect(document.body.textContent).toContain("Ana");
  expect(document.querySelector("[role=alert]")).toBeNull();
});

it("does not carry an error over to the next screen", async () => {
  // A sessão bloqueou sozinha e o ecrã ainda não sabe.
  locked = true;
  await act(async () => {
    button("Bloquear").click();
    await vi.advanceTimersByTimeAsync(0);
  });
  expect(document.querySelector("input[type=password]")).not.toBeNull();
  expect(document.querySelector("[role=alert]")).toBeNull();

  locked = false;
  await act(async () => {
    await vi.advanceTimersByTimeAsync(2000);
  });
  expect(button("Bloquear")).toBeDefined();
  expect(document.querySelector("[role=alert]")).toBeNull();
});
