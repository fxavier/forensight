import {
  type Dispatch,
  type ReactNode,
  type SetStateAction,
  useCallback,
  useEffect,
  useState,
} from "react";

import { EvidenceAlerts, EvidenceList, ImportSourceForm, LastImport, VerificationPanel } from "./evidence";
import { AnalysisPanel } from "./analysis";
import { Bookmarking } from "./bookmark";
import { Viewing } from "./media";
import { SearchPanel } from "./search";
import { CheckpointPanel } from "./checkpoints";
import { ExportPanel, type PackageCode, surelyFailed } from "./export";
import { ChoiceField, CredentialsForm, OneTimeSecret, TextField, focus } from "./form";
import type {
  Activity,
  CaseSummary,
  CaseView,
  CustodyEntry,
  CustodyView,
  ImportView,
  JobView,
  RecoverableCases,
  Role,
  SessionStatus,
  UserSummary,
} from "./generated";
import { CaseOverview } from "./overview";
import { ANALYSTS, CREATORS, isPart, Screen, useNavigation } from "./menu";
import { hasRecords, messages } from "./messages";
import type { Run } from "./run";

const text = messages.cases;

/** O que é preciso saber antes de mostrar o formulário. */
interface Preparation {
  /** Quem gerou a chave que também vai abrir o caso, ou porque ainda não se pode criar nenhum. */
  recovery: string;
  allowed: boolean;
  candidates: UserSummary[];
}

/** Quem pode ser o segundo membro. O comando volta a confirmar tudo. */
function candidatesFor(session: SessionStatus, users: UserSummary[]) {
  return users.filter(
    (user) =>
      user.enabled &&
      user.key?.verified &&
      user.key.code !== session.key?.code &&
      user.role !== "ADMIN" &&
      (session.role === "LAB_MANAGER" || user.role === "LAB_MANAGER"),
  );
}

function PersonField({
  people,
  ...props
}: {
  name: string;
  label: string;
  choose: string;
  hint: string;
  people: { id: string; name: string; role: Role }[];
}) {
  const options = people.map((person) => ({
    id: person.id,
    label: `${person.name}, ${messages.roles[person.role]}`,
  }));
  return <ChoiceField {...props} options={options} />;
}

const named = (user: UserSummary) => ({
  id: user.id,
  name: `${user.displayName} (${user.username})`,
  role: user.role,
});

function CreateCaseForm(props: {
  preparation: Preparation;
  onCancel: () => void;
  onValues: (values: Map<string, string>) => Promise<string | null>;
}) {
  const { recovery, candidates } = props.preparation;
  return (
    <CredentialsForm
      title={text.create}
      submit={text.create}
      onValues={props.onValues}
      cancel={
        <button type="button" onClick={props.onCancel}>
          {messages.users.cancel}
        </button>
      }
    >
      <p>{recovery}</p>
      <TextField
        name="reference"
        label={text.reference}
        hint={text.referenceHint}
        autoFocus
      />
      <TextField name="title" label={text.description} />
      <TextField
        name="classification"
        label={text.classification}
        hint={text.classificationHint}
      />
      <TextField name="processNumber" label={text.processNumberOptional} />
      <PersonField
        name="secondMemberId"
        label={text.secondMember}
        choose={text.choose}
        hint={text.secondMemberHint}
        people={candidates.map(named)}
      />
    </CredentialsForm>
  );
}

/** Voltar a abrir um caso com a chave de recuperação. */
function RecoverCase(props: {
  found: RecoverableCases;
  candidates: UserSummary[];
  run: Run;
  onCancel: () => void;
  onRecovered: (caseId: string) => Promise<void>;
}) {
  const { found, candidates, run } = props;
  const possible = found.cases.length > 0 && candidates.length > 0;
  const folder = (
    <>
      {found.unreadable > 0 && <p>{text.unreadableCopies(found.unreadable)}</p>}
      <p className="free">{text.recoverFolder(found.folder)}</p>
    </>
  );
  const cancel = (
    <button type="button" onClick={props.onCancel}>
      {messages.users.cancel}
    </button>
  );
  if (!possible) {
    return (
      <>
        <p role="status" tabIndex={-1} ref={focus}>
          {found.cases.length === 0 ? text.noneRecoverable : text.noCandidates}
        </p>
        {folder}
        {cancel}
      </>
    );
  }
  return (
    <CredentialsForm
      title={text.recover}
      submit={text.recover}
      cancel={cancel}
      onValues={async (values) => {
        const value = (name: string) => values.get(name) ?? "";
        const caseId = value("caseId");
        if (caseId === "") return text.chooseCase;
        if (value("secondMemberId") === "") return text.choose;
        // O código abre o caso sozinho: confirma-se antes quem está ao teclado.
        const failure =
          (await run("reauthenticate", { password: value("password") })) ??
          (await run("recover_case_access", {
            caseId,
            code: value("code"),
            secondMemberId: value("secondMemberId"),
          }));
        if (failure === null) await props.onRecovered(caseId);
        return failure;
      }}
    >
      <p tabIndex={-1} ref={focus}>
        {text.recoverIntro}
      </p>
      <ChoiceField
        name="caseId"
        label={text.caseToRecover}
        choose={text.chooseCase}
        hint={text.caseToRecoverHint}
        options={found.cases.map(({ id, number }) => ({ id, label: number }))}
      />
      <PersonField
        name="secondMemberId"
        label={text.secondMember}
        choose={text.choose}
        hint={text.secondMemberHint}
        people={candidates.map(named)}
      />
      <TextField
        name="code"
        label={messages.recovery.code}
        hint={messages.recovery.testHint}
      />
      <TextField
        name="password"
        label={messages.password}
        password="current-password"
      />
      {folder}
    </CredentialsForm>
  );
}

interface CaseActions {
  view: CaseView;
  run: Run;
  /** Mostra o caso como ficou. */
  onChanged: () => Promise<void>;
}

/** Qualquer membro devolve o acesso a um colega com a conta reposta. */
function RestoreMember({ view, run, onChanged }: CaseActions) {
  const people = view.members.filter(
    (member) => member.access === "RESTORABLE",
  );
  if (people.length === 0) return null;
  return (
    <CredentialsForm
      title={text.restoreMember}
      submit={text.restoreMember}
      onValues={async (values) => {
        const userId = values.get("userId") ?? "";
        if (userId === "") return text.choosePerson;
        const input = { caseId: view.id, userId };
        const failure = await run("restore_case_member", input);
        if (failure === null) await onChanged();
        return failure;
      }}
    >
      <PersonField
        name="userId"
        label={text.person}
        choose={text.choosePerson}
        hint={text.restoreMemberHint}
        people={people}
      />
    </CredentialsForm>
  );
}

/** Membros e estado, para o responsável de laboratório. Os comandos voltam a confirmar tudo. */
function ManageCase(props: CaseActions & { users: UserSummary[] }) {
  const { view, run } = props;
  const caseId = view.id;
  const outsiders = props.users.filter(
    (user) =>
      user.enabled &&
      user.key?.verified &&
      user.role !== "ADMIN" &&
      !view.members.some((member) => member.id === user.id),
  );
  const change = async (work: Promise<string | null>) => {
    const failure = await work;
    if (failure === null) await props.onChanged();
    return failure;
  };
  const setMember = (values: Map<string, string>, member: boolean) => {
    const userId = values.get("userId") ?? "";
    return userId === ""
      ? Promise.resolve(text.choosePerson)
      : change(run("set_case_member", { caseId, userId, member }));
  };
  const person = {
    name: "userId",
    label: text.person,
    choose: text.choosePerson,
  };
  return (
    <details>
      <summary>{text.manage}</summary>
      {outsiders.length === 0 ? (
        <p>{text.noOneToAdd}</p>
      ) : (
        <CredentialsForm
          title={text.addMember}
          submit={text.addMember}
          onValues={(values) => setMember(values, true)}
        >
          <PersonField
            {...person}
            hint={text.addMemberHint}
            people={outsiders.map(named)}
          />
        </CredentialsForm>
      )}
      <CredentialsForm
        title={text.removeMember}
        submit={text.removeMember}
        onValues={(values) => setMember(values, false)}
      >
        <PersonField
          {...person}
          hint={text.removeMemberHint}
          people={view.members}
        />
      </CredentialsForm>
      {view.status === "OPEN" ? (
        <CredentialsForm
          title={text.closeCase}
          submit={text.closeCase}
          onValues={() => change(run("close_case", { caseId }))}
        >
          <p>{text.closeCaseHint}</p>
        </CredentialsForm>
      ) : (
        <CredentialsForm
          title={text.reopenCase}
          submit={text.reopenCase}
          onValues={(values) =>
            change(
              run("reopen_case", {
                caseId,
                reason: values.get("reason") ?? "",
              }),
            )
          }
        >
          <TextField name="reason" label={text.reason} hint={text.reasonHint} />
        </CredentialsForm>
      )}
      {view.status === "CLOSED" && (
        <CredentialsForm
          title={text.archiveCase}
          submit={text.archiveCase}
          onValues={() => change(run("archive_case", { caseId }))}
        >
          <p>{text.archiveCaseHint}</p>
        </CredentialsForm>
      )}
    </details>
  );
}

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

function CaseDetails(props: {
  view: CaseView;
  /** O número na lista, que num caso recuperado pode ser outro. */
  listed: string;
  custody: CustodyView;
  alerts: ReactNode;
  overview: ReactNode;
  onEarlier: () => void;
  /** Os ecrãs do trabalho: extrair, evidência, análises e procura. */
  evidence: ReactNode;
  checkpoints: ReactNode;
  exporting: ReactNode;
  /** O que se pode fazer ao caso. */
  children: ReactNode;
  onClose: () => void;
}) {
  const { view, custody } = props;
  const facts: [string, string][] = [
    [text.reference, view.reference],
    [text.description, view.title],
    [text.classification, view.classification],
    [text.processNumber, view.processNumber ?? text.none],
    [text.status, text.statuses[view.status]],
    [text.createdAt, messages.dateTime(view.createdAt)],
    [
      text.members,
      view.members
        .map(
          (member) =>
            `${member.name}, ${messages.roles[member.role]}${text.access[member.access]}`,
        )
        .join("; "),
    ],
  ];
  return (
    <section className="panel">
      <h4 tabIndex={-1} ref={focus}>
        {text.title(view.number, props.listed)}
      </h4>
      {/* Em todos os ecrãs do caso: ninguém trabalha nele sem os ver. */}
      {custody.broken && (
        <p role="alert">{text.broken[custody.broken.kind](custody.broken.seq)}</p>
      )}
      {custody.anchoring.signed !== "CONSISTENT" && (
        <p role="alert">{messages.checkpoints.standing[custody.anchoring.signed]}</p>
      )}
      {props.alerts}
      <Screen place="summary">
        {props.overview}
        <dl>
          {facts.map(([name, value]) => (
            <div key={name}>
              <dt>{name}</dt>
              <dd>{value}</dd>
            </div>
          ))}
        </dl>
        {props.children}
        <button type="button" onClick={props.onClose}>
          {text.close}
        </button>
      </Screen>
      {props.evidence}
      <Screen place="report">{props.exporting}</Screen>
      <Screen place="custody">
        <h5>{text.custody}</h5>
        {!custody.broken && <p>{text.intact(custody.total)}</p>}
        {custody.events.some((event) => event.action === "CASE_RECOVERED") && (
          <p>{text.recovered}</p>
        )}
        {props.checkpoints}
        <h5>{text.events}</h5>
        {custody.earlier && (
          <button type="button" onClick={props.onEarlier}>
            {text.earlier}
          </button>
        )}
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
      </Screen>
    </section>
  );
}

/** O caso à vista. */
export interface Opened {
  view: CaseView;
  custody: CustodyView;
  users: UserSummary[];
  imports: ImportView[];
  jobs: JobView[];
  /** Muda quando a pessoa o abre ou muda, e não quando se atualiza sozinho. */
  shown: number;
}

export function CasesPanel({
  session,
  activity,
  run,
  opened,
  setOpened,
}: {
  session: SessionStatus;
  activity: Activity | null;
  run: Run;
  /** Está em quem mostra o menu, que muda com ele. */
  opened: Opened | null;
  setOpened: Dispatch<SetStateAction<Opened | null>>;
}) {
  const { go } = useNavigation();
  const [cases, setCases] = useState<CaseSummary[] | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const [preparation, setPreparation] = useState<Preparation | null>(null);
  const [recovering, setRecovering] = useState<{
    found: RecoverableCases;
    candidates: UserSummary[];
  } | null>(null);
  const [left, setLeft] = useState(false);
  const [codes, setCodes] = useState<PackageCode[]>([]);
  const isAdmin = session.role === "ADMIN";

  const load = useCallback(
    () => run("list_cases", undefined, setCases),
    [run],
  );
  useEffect(() => {
    void load().then(setError);
  }, [load]);

  /** Um botão de cada vez; o erro de um não fica depois do seguinte. */
  const execute = async (work: () => Promise<string | null>) => {
    if (busy) return;
    setLeft(false);
    setError(null);
    setBusy(true);
    const failure = await work();
    setBusy(false);
    setError(failure);
  };

  /** Lê tudo de novo. Só no fim substitui o que está à vista. */
  const read = async (
    caseId: string,
    onRead: (next: Omit<Opened, "shown">) => void,
  ) => {
    let view: CaseView | undefined;
    let users: UserSummary[] = [];
    let imports: ImportView[] = [];
    let jobs: JobView[] = [];
    return (
      (await run("get_case", { caseId }, (reply) => {
        view = reply;
      })) ??
      (session.role === "LAB_MANAGER"
        ? await run("list_users", undefined, (reply) => {
            users = reply;
          })
        : null) ??
      (await run("list_evidence", { caseId }, (reply) => {
        imports = reply;
      })) ??
      (await run("list_jobs", { caseId }, (reply) => {
        jobs = reply;
      })) ??
      (await run("list_custody", { caseId, before: null }, (custody) => {
        // O código de um pacote que falhou não serve para nada.
        setCodes((last) =>
          last.filter(
            (code) =>
              code.caseId !== caseId || !surelyFailed(custody.events, code.seq),
          ),
        );
        if (view) onRead({ view, custody, users, imports, jobs });
      }))
    );
  };

  const show = (next: Omit<Opened, "shown">) => {
    setOpened((last) => ({ ...next, shown: (last?.shown ?? 0) + 1 }));
  };
  const open = (caseId: string) => read(caseId, show);

  /** Abrir um caso da lista, ou acabado de criar, leva ao resumo dele. */
  const enter = (caseId: string) =>
    read(caseId, (next) => {
      show(next);
      // Ao mesmo tempo: o foco vai para o título, que tem de já se ver.
      // Se entretanto foi para outro lado, não se traz de volta.
      go((now) => (now === "cases" || isPart(now) ? "summary" : now));
    });

  const seeAnalyses = () => {
    go((now) => (now === "evidence" ? "analyses" : now));
  };

  /** Junta uma página ao que está à vista, se ainda for o mesmo. */
  const extend = (from: Opened, change: (last: Opened) => Opened) => {
    setOpened((last) =>
      last?.shown === from.shown && last.custody.total === from.custody.total
        ? change(last)
        : last,
    );
  };

  const showEarlier = (from: Opened) =>
    run(
      "list_custody",
      { caseId: from.view.id, before: from.custody.events[0]?.seq ?? null },
      (page) => {
        extend(from, (last) => ({
          ...last,
          custody: {
            ...last.custody,
            broken: page.broken,
            earlier: page.earlier,
            events: [...page.events, ...last.custody.events],
          },
        }));
      },
    );

  const showItems = (from: Opened, item: ImportView) =>
    run(
      "list_import_items",
      {
        caseId: from.view.id,
        sessionId: item.sessionId,
        offset: item.items.length,
      },
      (page) => {
        extend(from, (last) => ({
          ...last,
          imports: last.imports.map((other) =>
            other.sessionId === item.sessionId
              ? { ...other, items: [...item.items, ...page] }
              : other,
          ),
        }));
      },
    );

  /** O fim de uma importação não tira o foco nem apaga o que se está a escrever. */
  const update = async (caseId: string) => {
    const failure = await read(caseId, (next) => {
      setOpened((last) =>
        last?.view.id === caseId ? { ...next, shown: last.shown } : last,
      );
    });
    if (failure !== null) setError(text.changedButUnseen(failure));
  };

  /** A mudança já está feita: o que falhar a seguir não pode parecer uma mudança falhada. */
  const reopen = async (caseId: string) => {
    let mine: CaseSummary[] = [];
    const failure = await run("list_cases", undefined, (next) => {
      setCases(next);
      mine = next;
    });
    const left =
      failure === null && !mine.some((item) => item.id === caseId);
    const unseen = left ? null : (failure ?? (await open(caseId)));
    // Não se mostra o caso como estava antes da mudança.
    if (left || unseen !== null) setOpened(null);
    setLeft(left);
    setError(unseen && text.changedButUnseen(unseen));
  };

  /** Sem `execute`, que apagava o erro de `reopen`: nessa altura o trabalho já começou. */
  const begin = async (
    command: "verify_evidence" | "start_processing",
    caseId: string,
    objectId: string,
  ) => {
    if (busy) return;
    setLeft(false);
    setError(null);
    setBusy(true);
    const failure =
      command === "start_processing"
        ? await run(command, { caseId, objectId, password: null, keyObjectId: null })
        : await run(command, { caseId, objectId });
    if (failure === null) {
      await reopen(caseId);
      if (command === "start_processing") seeAnalyses();
    } else setError(failure);
    setBusy(false);
  };

  // Lido na altura: a chave de recuperação ou a lista podem ter mudado nos outros painéis.
  const prepare = async () => {
    let next: Preparation = {
      recovery: messages.recovery.missing,
      allowed: false,
      candidates: [],
    };
    const failure =
      (await run("get_recovery_key", undefined, (key) => {
        if (!key) return;
        next = {
          ...next,
          recovery: key.testedAt
            ? text.recovery(key.createdBy, key.createdAt)
            : messages.recovery.untested,
          allowed: key.testedAt !== null,
        };
      })) ??
      (await run("list_users", undefined, (users) => {
        next = { ...next, candidates: candidatesFor(session, users) };
      }));
    if (failure === null) setPreparation(next);
    return failure;
  };

  const findRecoverable = async () => {
    let candidates: UserSummary[] = [];
    return (
      (await run("list_users", undefined, (users) => {
        candidates = candidatesFor(session, users);
      })) ??
      (await run("list_recoverable_cases", undefined, (found) => {
        setRecovering({ found, candidates });
      }))
    );
  };

  /** Já está recuperado: o que falhar a partir daqui não pode parecer o contrário. */
  const recovered = async (caseId: string) => {
    setRecovering(null);
    setLeft(false);
    setError((await load()) ?? (await enter(caseId)));
  };

  const create = async (values: Map<string, string>) => {
    const value = (name: string) => values.get(name) ?? "";
    if (value("secondMemberId") === "") return text.choose;
    let id = "";
    const failure = await run(
      "create_case",
      {
        reference: value("reference"),
        title: value("title"),
        classification: value("classification"),
        processNumber: value("processNumber"),
        secondMemberId: value("secondMemberId"),
      },
      (reply) => {
        id = reply.id;
      },
    );
    if (failure !== null) return failure;
    // O caso já existe: o que falhar a partir daqui não pode parecer uma criação falhada.
    setPreparation(null);
    setLeft(false);
    // Sem passar por `execute`, que não faria nada se outro botão estivesse a trabalhar.
    setError((await load()) ?? (await enter(id)));
    return null;
  };

  return (
    <section className="panel">
      {error !== null && <p role="alert">{error}</p>}
      {/* Fora dos ecrãs e do caso: mudar de um para outro, ou o caso voltar a abrir-se, apagava-o. */}
      {codes.map((code) => (
        <OneTimeSecret
          key={code.code}
          title={messages.exports.code}
          secret={code.code}
          instructions={`${messages.exports.codeInstructions} (${code.file})`}
          done={messages.exports.codeDone}
          onDone={() => {
            setCodes((last) => last.filter((other) => other !== code));
          }}
        />
      ))}
      {left && (
        <p role="status" tabIndex={-1} ref={focus}>
          {text.left}
        </p>
      )}
      <Screen place="cases">
        <h3>{text.heading}</h3>
        {cases?.length === 0 && <p>{isAdmin ? text.noneAdmin : text.empty}</p>}
        {cases !== null && cases.length > 0 && (
          <table>
            <thead>
              <tr>
                <th scope="col">{text.number}</th>
                <th scope="col">{text.status}</th>
                {!isAdmin && (
                  <>
                    <th scope="col">{text.reference}</th>
                    <th scope="col">{text.description}</th>
                    <th scope="col">{text.open}</th>
                  </>
                )}
              </tr>
            </thead>
            <tbody>
              {cases.map((item) => (
                <tr key={item.id}>
                  <th scope="row">{item.number}</th>
                  <td>{text.statuses[item.status]}</td>
                  {!isAdmin && (
                    <>
                      <td>{item.header?.reference ?? text.unreadable}</td>
                      <td>{item.header?.title}</td>
                      <td>
                        <button
                          type="button"
                          aria-label={`${text.open} ${item.number}`}
                          aria-disabled={busy}
                          onClick={() => {
                            void execute(() => enter(item.id));
                          }}
                        >
                          {text.open}
                        </button>
                      </td>
                    </>
                  )}
                </tr>
              ))}
            </tbody>
          </table>
        )}
        <button
          type="button"
          aria-disabled={busy}
          onClick={() => {
            void execute(load);
          }}
        >
          {text.refresh}
        </button>
        {CREATORS.includes(session.role) &&
          (!session.key?.verified ? (
            <p>{text.needsVerifiedKey}</p>
          ) : preparation?.allowed && preparation.candidates.length > 0 ? (
            <CreateCaseForm
              preparation={preparation}
              onCancel={() => {
                setPreparation(null);
              }}
              onValues={create}
            />
          ) : (
            <>
              {preparation && (
                <p role="status">
                  {preparation.allowed
                    ? text.noCandidates
                    : preparation.recovery}
                </p>
              )}
              <button
                type="button"
                aria-disabled={busy}
                onClick={() => {
                  void execute(prepare);
                }}
              >
                {text.create}
              </button>
            </>
          ))}
        {session.role === "LAB_MANAGER" &&
          session.key?.verified &&
          (recovering ? (
            <RecoverCase
              {...recovering}
              run={run}
              onCancel={() => {
                setRecovering(null);
              }}
              onRecovered={recovered}
            />
          ) : (
            <button
              type="button"
              aria-disabled={busy}
              onClick={() => {
                void execute(findRecoverable);
              }}
            >
              {text.findRecoverable}
            </button>
          ))}
      </Screen>
      <Screen place="case">
        {opened && (
          <CaseDetails
            // Outro caso, ou o mesmo depois de mudar, volta a receber o foco.
            key={opened.shown}
            view={opened.view}
            listed={
              cases?.find((item) => item.id === opened.view.id)?.number ??
              opened.view.number
            }
            custody={opened.custody}
            alerts={
              <EvidenceAlerts view={opened.view} imports={opened.imports} activity={activity} />
            }
            overview={
              <CaseOverview
                imports={opened.imports}
                jobs={opened.jobs}
                activity={activity}
                onAnswers={() => {
                  const caseId = opened.view.id;
                  void execute(async () => {
                    const failure = await run("analyse_answers", { caseId });
                    if (failure === null) await reopen(caseId);
                    return failure;
                  });
                }}
                can={{
                  extract: CREATORS.includes(session.role) && opened.view.status === "OPEN",
                  analyse: ANALYSTS.includes(session.role) && opened.view.status === "OPEN",
                }}
              />
            }
            onEarlier={() => {
              void execute(() => showEarlier(opened));
            }}
            evidence={
              <>
                <Screen place="evidence">
                  <VerificationPanel
                    view={opened.view}
                    sealed={opened.imports.some((item) => item.acquired > 0)}
                    activity={activity}
                    run={run}
                    onStarted={() => reopen(opened.view.id)}
                    onCancelled={() => update(opened.view.id)}
                  />
                  <EvidenceList
                    imports={opened.imports}
                    unresolved={opened.view.unresolved}
                    activity={activity}
                    verifying={opened.view.verifying}
                    onVerify={(objectId) => {
                      void begin("verify_evidence", opened.view.id, objectId);
                    }}
                    onAnalyse={
                      ANALYSTS.includes(session.role) &&
                      opened.view.status === "OPEN"
                        ? (objectId) => {
                            void begin("start_processing", opened.view.id, objectId);
                          }
                        : null
                    }
                    onReadImages={(sessionId) => {
                      const caseId = opened.view.id;
                      void execute(async () => {
                        const failure = await run("read_images", { caseId, sessionId });
                        if (failure === null) {
                          await reopen(caseId);
                          seeAnalyses();
                        }
                        return failure;
                      });
                    }}
                    onOpenBackup={async (objectId, password, keyObjectId) => {
                      const caseId = opened.view.id;
                      const input = { caseId, objectId, password, keyObjectId };
                      const failure = await run("start_processing", input);
                      if (failure === null) {
                        await reopen(caseId);
                        seeAnalyses();
                      }
                      return failure;
                    }}
                    onRemovePassword={
                      CREATORS.includes(session.role)
                        ? async (sessionId) => {
                            const caseId = opened.view.id;
                            const failure = await run("remove_backup_password", { caseId, sessionId });
                            // Falhar também pode ter ficado na custódia.
                            await update(caseId);
                            return failure;
                          }
                        : null
                    }
                    voiding={
                      session.role === "LAB_MANAGER"
                        ? {
                            caseId: opened.view.id,
                            run,
                            onChanged: () => reopen(opened.view.id),
                          }
                        : null
                    }
                    onSettled={() => update(opened.view.id)}
                    onMore={(item) => {
                      void execute(() => showItems(opened, item));
                    }}
                  />
                </Screen>
                <Bookmarking
                  caseId={opened.view.id}
                  allowed={ANALYSTS.includes(session.role) && opened.view.status === "OPEN"}
                  run={run}
                >
                <Viewing caseId={opened.view.id} run={run}>
                <Screen place="analyses">
                  <AnalysisPanel
                    caseId={opened.view.id}
                    jobs={opened.jobs}
                    activity={activity}
                    canAnalyse={ANALYSTS.includes(session.role)}
                    onAnalyse={
                      ANALYSTS.includes(session.role) &&
                      opened.view.status === "OPEN"
                        ? (objectId) => {
                            void begin("start_processing", opened.view.id, objectId);
                          }
                        : null
                    }
                    run={run}
                    onCancelled={() => update(opened.view.id)}
                  />
                </Screen>
                <Screen place="search">
                  {opened.jobs.some((job) => hasRecords(job.parser) && job.status !== "RUNNING") ? (
                    <SearchPanel caseId={opened.view.id} imports={opened.imports} run={run} />
                  ) : (
                    <p>{messages.search.nothingYet}</p>
                  )}
                </Screen>
                </Viewing>
                </Bookmarking>
                {CREATORS.includes(session.role) &&
                  opened.view.status === "OPEN" && (
                    <Screen place="extract">
                      <ImportSourceForm
                        caseId={opened.view.id}
                        current={opened.imports.find(
                          (item) =>
                            item.status === "RUNNING" ||
                            item.status === "CANCELLING",
                        )}
                        activity={activity}
                        analyses={ANALYSTS.includes(session.role)}
                        run={run}
                        onStarted={() => reopen(opened.view.id)}
                        onCancelled={() => update(opened.view.id)}
                      />
                      <LastImport
                        imports={opened.imports}
                        onSee={() => {
                          go("evidence");
                        }}
                      />
                    </Screen>
                  )}
              </>
            }
            checkpoints={
              <CheckpointPanel
                caseId={opened.view.id}
                anchoring={opened.custody.anchoring}
                total={opened.custody.total}
                canAnchor={session.role !== "REVIEWER"}
                run={run}
                onChanged={() => update(opened.view.id)}
              />
            }
            exporting={
              session.role !== "REVIEWER" && (
                <ExportPanel
                  view={opened.view}
                  imports={opened.imports}
                  events={opened.custody.events}
                  activity={activity}
                  packages={session.role !== "OPERATOR"}
                  run={run}
                  onCode={(code) => {
                    setCodes((last) => [...last, code]);
                  }}
                  onChanged={() => update(opened.view.id)}
                />
              )
            }
            onClose={() => {
              setOpened(null);
            }}
          >
            <RestoreMember
              view={opened.view}
              run={run}
              onChanged={() => reopen(opened.view.id)}
            />
            {session.role === "LAB_MANAGER" && (
              <ManageCase
                view={opened.view}
                users={opened.users}
                run={run}
                onChanged={() => reopen(opened.view.id)}
              />
            )}
          </CaseDetails>
        )}
      </Screen>
    </section>
  );
}
