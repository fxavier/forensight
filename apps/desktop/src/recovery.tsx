import { useCallback, useEffect, useState } from "react";

import { CredentialsForm, OneTimeSecret, TextField } from "./form";
import type { RecoveryKeyStatus } from "./generated";
import { messages } from "./messages";
import type { Run } from "./run";

const text = messages.recovery;

/** `null` se ainda não houver chave; `undefined` enquanto não se souber. */
type Key = RecoveryKeyStatus | null | undefined;

function describe(key: Key) {
  if (key === undefined) return messages.working;
  if (key === null) return text.missing;
  const created = text.created(key.createdBy, key.createdAt);
  return `${created} ${key.testedAt === null ? text.untested : text.tested(key.testedAt)}`;
}

/** A chave de recuperação. Todos veem o estado; só um responsável de laboratório a gera e testa. */
export function RecoveryPanel({
  isManager,
  keyVerified,
  run,
}: {
  isManager: boolean;
  keyVerified: boolean;
  run: Run;
}) {
  const [key, setKey] = useState<Key>(undefined);
  const [error, setError] = useState<string | null>(null);
  const [code, setCode] = useState<string | null>(null);

  const load = useCallback(
    () => run("get_recovery_key", undefined, setKey).then(setError),
    [run],
  );
  useEffect(() => {
    void load();
  }, [load]);

  const create = async (password: string) => {
    // Quem ficar com o código abre todos os casos: confirma-se antes quem está ao teclado.
    const failure =
      (await run("reauthenticate", { password })) ??
      (await run("create_recovery_key", undefined, (reply) => {
        setCode(reply.code);
      }));
    if (failure === null) await load();
    return failure;
  };

  const createForm = (
    <CredentialsForm
      title={text.create}
      submit={text.create}
      onValues={(values) => create(values.get("password") ?? "")}
    >
      <p>{text.createIntro}</p>
      <TextField
        name="password"
        label={messages.password}
        password="current-password"
      />
    </CredentialsForm>
  );

  const pending = key !== undefined && !key?.testedAt;
  return (
    <section className="panel">
      <h3>{text.title}</h3>
      {error === null ? <p>{describe(key)}</p> : <p role="alert">{error}</p>}
      {isManager && pending && !keyVerified && <p>{text.needsVerifiedKey}</p>}
      {/* O teste só aparece depois de o código sair do ecrã: tem de vir da cópia guardada. */}
      {code !== null && (
        <OneTimeSecret
          title={text.code}
          secret={code}
          instructions={text.store}
          done={text.stored}
          onDone={() => {
            setCode(null);
          }}
        />
      )}
      {isManager && pending && keyVerified && code === null && (
        <>
          {key === null ? (
            createForm
          ) : (
            <>
              <CredentialsForm
                title={text.test}
                submit={text.test}
                onValues={async (values) => {
                  const failure = await run("test_recovery_key", {
                    code: values.get("code") ?? "",
                  });
                  if (failure === null) await load();
                  return failure;
                }}
              >
                <TextField name="code" label={text.code} hint={text.testHint} />
              </CredentialsForm>
              <details>
                <summary>{text.lost}</summary>
                {createForm}
              </details>
            </>
          )}
        </>
      )}
    </section>
  );
}
