import { describe, expect, it, vi } from "vitest";

import type { CommandError } from "./generated";
import { takeValues } from "./form";
import { errorText, type Run } from "./run";
import { bootstrapWith } from "./session";

const field = (name: string, type: string, value: string) => ({
  name,
  type,
  value,
});

describe("takeValues", () => {
  it("clears the passwords and keeps the rest of the form", () => {
    const username = field("username", "text", "ana");
    const password = field("password", "password", "segredo");

    const values = takeValues([username, password]);

    expect(values.get("username")).toBe("ana");
    expect(values.get("password")).toBe("segredo");
    expect(username.value).toBe("ana");
    expect(password.value).toBe("");
  });
});

describe("bootstrapWith", () => {
  const values = (confirmation: string) =>
    new Map([
      ["username", "ana"],
      ["displayName", "Ana"],
      ["password", "segredo"],
      ["confirmation", confirmation],
    ]);

  it("does not create an account with a mistyped password", async () => {
    const run = vi.fn<Run>();

    expect(await bootstrapWith(run, values("segredos"))).toContain(
      "não são iguais",
    );
    expect(run).not.toHaveBeenCalled();
  });

  it("sends the password once, without the confirmation", async () => {
    const run = vi.fn<Run>().mockResolvedValue(null);

    expect(await bootstrapWith(run, values("segredo"))).toBeNull();
    expect(run).toHaveBeenCalledExactlyOnceWith("bootstrap", {
      username: "ana",
      displayName: "Ana",
      password: "segredo",
    });
  });
});

describe("errorText", () => {
  it.each([
    [1, "dentro de 1 segundo."],
    [30, "dentro de 30 segundos."],
    [61, "dentro de 2 minutos."],
    [900, "dentro de 15 minutos."],
  ])("says how long to wait after %i seconds", (seconds, text) => {
    const error: CommandError = {
      code: "THROTTLED",
      retryAfterSeconds: seconds,
    };
    expect(errorText(error)).toContain(text);
  });

  it("does not show an error that is not from a command", () => {
    expect(errorText("command login not found")).toBe(
      "Ocorreu um erro inesperado. Feche a aplicação e volte a abri-la.",
    );
  });
});
