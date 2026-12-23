// @vitest-environment jsdom
import { act } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vitest";

import { App } from "./App";
import type { AppStatus, CommandError } from "./generated";

const { invoke } = vi.hoisted(() => ({
  invoke: vi.fn<(command: string) => Promise<unknown>>(),
}));
vi.mock("@tauri-apps/api/core", () => ({ invoke }));

let locked = false;
let root: Root;

const status = (): AppStatus => ({
  version: "9.8.7",
  broker: "active",
  storage: "ready",
  session: { displayName: "Ana", locked },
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
  invoke.mockReset();
  invoke.mockImplementation((command) => {
    if (command === "get_app_status") return Promise.resolve(status());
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
    return Promise.resolve(null);
  });
  root = createRoot(document.body.appendChild(document.createElement("div")));
  await act(async () => {
    root.render(<App />);
    await Promise.resolve();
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
