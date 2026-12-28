import { useCallback, useEffect, useId, useState } from "react";

import { CredentialsForm, OneTimeSecret, TextField } from "./form";
import type { KeyStatus, Role, UserSummary } from "./generated";
import { messages } from "./messages";
import type { Run } from "./run";
import { Badge, Card, type Tone } from "./ui";

/** A chave do dono da sessão e a sua verificação presencial. */
export function KeyPanel({ status, run }: { status: KeyStatus; run: Run }) {
  return (
    <section className="panel keys">
      <Card
        title={messages.key.title}
        icon="keys"
        note={
          <Badge tone={status.verified ? "ok" : "warn"}>
            {status.verified ? messages.users.verified : messages.users.unverified}
          </Badge>
        }
      >
        <p>
          {messages.key.code}: <code>{status.code}</code>
        </p>
        <p>{status.verified ? messages.key.verified : messages.key.unverified}</p>
        {!status.verified && (
          <details>
            <summary>{messages.key.verify}</summary>
            <CredentialsForm
              untitled
              title={messages.key.verify}
              submit={messages.key.submit}
              onValues={(values) =>
                run("verify_user_key", {
                  username: values.get("username") ?? "",
                  password: values.get("password") ?? "",
                })
              }
            >
              <p>{messages.key.verifyIntro(status.code)}</p>
              <TextField name="username" label={messages.username} />
              <TextField
                name="password"
                label={messages.password}
                password="current-password"
              />
            </CredentialsForm>
          </details>
        )}
      </Card>
    </section>
  );
}

/** Só está em ordem uma conta ativa com a chave verificada. */
const keyTone = (user: UserSummary): Tone =>
  !user.enabled ? "quiet" : user.key?.verified ? "ok" : "warn";

function keyText(user: UserSummary, isAdmin: boolean) {
  if (!user.enabled) return messages.users.disabled;
  if (user.key) {
    return user.key.verified
      ? messages.users.verified
      : messages.users.unverified;
  }
  if (!isAdmin) return messages.users.noKey;
  return user.temporaryPasswordExpiresAt === null
    ? messages.users.noPassword
    : messages.users.pending(user.temporaryPasswordExpiresAt);
}

function RoleField({ value }: { value?: Role }) {
  const id = useId();
  return (
    <div className="field">
      <label htmlFor={id}>{messages.users.role}</label>
      <select id={id} name="role" defaultValue={value ?? "OPERATOR"}>
        {Object.entries(messages.roles).map(([role, name]) => (
          <option key={role} value={role}>
            {name}
          </option>
        ))}
      </select>
    </div>
  );
}

/** Os valores vêm das opções de `RoleField`; o comando recusa qualquer outro. */
const roleOf = (values: Map<string, string>) => values.get("role") as Role;

/** Uma ação que só corre depois de um segundo clique. */
function Confirmed(props: {
  title: string;
  submit: string;
  hint?: string;
  onConfirm: () => Promise<string | null>;
}) {
  const [confirming, setConfirming] = useState(false);
  if (!confirming) {
    return (
      <button
        type="button"
        onClick={() => {
          setConfirming(true);
        }}
      >
        {props.title}
      </button>
    );
  }
  return (
    <CredentialsForm
      title={props.title}
      submit={props.submit}
      onValues={async () => {
        const failure = await props.onConfirm();
        if (failure === null) setConfirming(false);
        return failure;
      }}
    >
      {props.hint && <p>{props.hint}</p>}
      <button
        type="button"
        onClick={() => {
          setConfirming(false);
        }}
      >
        {messages.users.cancel}
      </button>
    </CredentialsForm>
  );
}

function ManageUser({
  user,
  canReset,
  run,
  onDisabled,
  onReset,
}: {
  user: UserSummary;
  canReset: boolean;
  run: Run;
  onDisabled: (casesWithoutManager: string[]) => void;
  onReset: (temporaryPassword: string) => void;
}) {
  return (
    <details>
      <summary aria-label={`${messages.users.manage} ${user.displayName}`}>
        {messages.users.manage}
      </summary>
      <CredentialsForm
        // Depois de mudar, o campo volta a mostrar o perfil atual.
        key={user.role}
        title={messages.users.changeRole}
        submit={messages.users.changeRole}
        onValues={(values) =>
          run("set_user_role", { userId: user.id, role: roleOf(values) })
        }
      >
        <p>{messages.users.changeRoleHint}</p>
        <RoleField value={user.role} />
      </CredentialsForm>
      {canReset && (
        <Confirmed
          title={messages.users.reset}
          submit={messages.users.confirmReset}
          hint={messages.users.resetHint}
          onConfirm={() =>
            run("reset_user", { userId: user.id }, (reply) => {
              onReset(reply.temporaryPassword);
            })
          }
        />
      )}
      <Confirmed
        title={messages.users.disable}
        submit={messages.users.confirmDisable}
        onConfirm={() =>
          run("disable_user", { userId: user.id }, (reply) => {
            onDisabled(reply.casesWithoutManager);
          })
        }
      />
    </details>
  );
}

export function UsersPanel({
  isAdmin,
  keyVerified,
  run,
}: {
  isAdmin: boolean;
  /** Se a chave do dono da sessão está verificada. Quando muda, a lista também mudou. */
  keyVerified: boolean;
  run: Run;
}) {
  const [users, setUsers] = useState<UserSummary[]>([]);
  const [error, setError] = useState<string | null>(null);
  const [orphans, setOrphans] = useState<string[]>([]);
  const [created, setCreated] = useState<{
    name: string;
    password: string;
  } | null>(null);

  const load = useCallback(
    () => run("list_users", undefined, setUsers).then(setError),
    [run],
  );
  useEffect(() => {
    void load();
  }, [load, keyVerified]);

  /** Depois de uma mudança, a lista é lida de novo. */
  const change: Run = async (command, input, onReply) => {
    const failure = await run(command, input, onReply);
    if (failure === null) await load();
    return failure;
  };

  return (
    <section className="panel">
      {error !== null && <p role="alert">{error}</p>}
      {orphans.length > 0 && (
        <div role="alert">
          <p>{messages.users.withoutManager(orphans)}</p>
          {/* Só a pessoa sabe se já tratou de cada caso. */}
          <button
            type="button"
            onClick={() => {
              setOrphans([]);
            }}
          >
            {messages.users.withoutManagerSeen}
          </button>
        </div>
      )}
      <div className="wide">
        <Card
          title={messages.users.title}
          icon="accounts"
          note={users.length}
          actions={
            <button
              type="button"
              onClick={() => {
                void load();
              }}
            >
              {messages.users.refresh}
            </button>
          }
        >
          {isAdmin &&
            // Sem chave, ainda não entrou ou já não consegue: não pode repor ninguém.
            users.filter((user) => user.enabled && user.role === "ADMIN" && user.key)
              .length === 1 && <p>{messages.users.oneAdministrator}</p>}
          <table>
            <thead>
              <tr>
                <th scope="col">{messages.users.name}</th>
                <th scope="col">{messages.username}</th>
                <th scope="col">{messages.users.role}</th>
                <th scope="col">{messages.users.key}</th>
                {isAdmin && <th scope="col">{messages.users.manage}</th>}
              </tr>
            </thead>
            <tbody>
              {users.map((user) => (
                <tr key={user.id}>
                  <th scope="row">{user.displayName}</th>
                  <td>{user.username}</td>
                  <td>{messages.roles[user.role]}</td>
                  <td>
                    <Badge tone={keyTone(user)}>{keyText(user, isAdmin)}</Badge>
                    {user.verification &&
                      ` ${messages.users.verifiedBy(user.verification.by, user.verification.at)}`}
                    {user.key && (
                      <>
                        <br />
                        <code>{user.key.code}</code>
                      </>
                    )}
                  </td>
                  {isAdmin && (
                    <td>
                      {user.enabled && (
                        <ManageUser
                          user={user}
                          // Outra palavra-passe tomaria o lugar da que ainda está por copiar.
                          canReset={created === null}
                          run={change}
                          onDisabled={(numbers) => {
                            // Um aviso anterior não se perde por desativar outra conta.
                            setOrphans((known) => [
                              ...new Set([...known, ...numbers]),
                            ]);
                          }}
                          onReset={(password) => {
                            setCreated({ name: user.displayName, password });
                          }}
                        />
                      )}
                    </td>
                  )}
                </tr>
              ))}
            </tbody>
          </table>
        </Card>
      </div>
      {created && (
        <OneTimeSecret
          // Outra conta volta a receber o foco.
          key={created.password}
          title={messages.users.created(created.name)}
          secret={created.password}
          instructions={messages.users.deliver}
          done={messages.users.delivered}
          onDone={() => {
            setCreated(null);
          }}
        />
      )}
      {isAdmin && !created && (
        <Card title={messages.users.create} icon="accounts">
          <CredentialsForm
            untitled
            title={messages.users.create}
            submit={messages.users.create}
            onValues={(values) => {
              const name = values.get("displayName") ?? "";
              return change(
                "create_user",
                {
                  displayName: name,
                  username: values.get("username") ?? "",
                  role: roleOf(values),
                },
                (reply) => {
                  setCreated({ name, password: reply.temporaryPassword });
                },
              );
            }}
          >
            <TextField name="displayName" label={messages.displayName} />
            <TextField
              name="username"
              label={messages.username}
              hint={messages.usernameHint}
            />
            <RoleField />
          </CredentialsForm>
        </Card>
      )}
    </section>
  );
}
