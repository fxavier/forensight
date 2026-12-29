import {
  type Dispatch,
  type ReactNode,
  type SetStateAction,
  useCallback,
  useEffect,
  useRef,
  useState,
} from "react";

import { Bookmarking } from "./bookmark";
import {
  candidatesFor,
  CreateCaseForm,
  ManageCase,
  type Preparation,
  RecoverCase,
  RestoreMember,
} from "./case-forms";
import { CustodyPanel } from "./custody";
import {
  beforeAcquired,
  EvidenceAlerts,
  EvidenceBench,
  isMoving,
  pick,
  type Picked,
  pickedImport,
  VerificationPanel,
} from "./evidence";
import { Explorer } from "./explorer";
import { ImportSourceForm, LastImport } from "./import";
import { CheckpointPanel } from "./checkpoints";
import { ExportPanel, type PackageCode, surelyFailed } from "./export";
import { OneTimeSecret, focus } from "./form";
import type {
  Activity,
  CaseSummary,
  CaseView,
  CustodyView,
  ImportItemView,
  ImportView,
  JobView,
  RecoverableCases,
  SessionStatus,
  UserSummary,
} from "./generated";
import { Viewing } from "./media";
import { CaseOverview } from "./overview";
import { ANALYSTS, CREATORS, isPart, Screen, useNavigation } from "./menu";
import { messages } from "./messages";
import type { Run } from "./run";
import { Badge, Card, Empty } from "./ui";

const text = messages.cases;
function CaseDetails(props: {
  view: CaseView;
  /** O número na lista, que num caso recuperado pode ser outro. */
  listed: string;
  custody: CustodyView;
  alerts: ReactNode;
  overview: ReactNode;
  /** Os ecrãs do trabalho: extrair, evidência, análises e procura. */
  evidence: ReactNode;
  exporting: ReactNode;
  custodyPanel: ReactNode;
}) {
  const { view, custody } = props;
  return (
    <section className="panel">
      {/* O número está sempre no cabeçalho. Aqui só se vê se na lista tiver outro. */}
      <h4
        tabIndex={-1}
        ref={focus}
        className={view.number === props.listed ? "unseen" : undefined}
      >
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
      <Screen place="summary">{props.overview}</Screen>
      {props.evidence}
      <Screen place="report">{props.exporting}</Screen>
      <Screen place="custody">{props.custodyPanel}</Screen>
    </section>
  );
}

/** A lista dos casos. Um administrador só vê o número e o estado. */
function CaseTable(props: {
  cases: CaseSummary[];
  isAdmin: boolean;
  busy: boolean;
  onOpen: (caseId: string) => void;
}) {
  const { isAdmin, onOpen } = props;
  return (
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
        {props.cases.map((item) => (
          <tr
            key={item.id}
            onDoubleClick={(event) => {
              // Dois cliques no botão já o abriram.
              if (isAdmin || (event.target as Element).closest("button")) return;
              onOpen(item.id);
            }}
          >
            <th scope="row">{item.number}</th>
            <td>
              <Badge tone={item.status === "OPEN" ? "ok" : "quiet"}>
                {text.statuses[item.status]}
              </Badge>
            </td>
            {!isAdmin && (
              <>
                <td className="free">{item.header?.reference ?? text.unreadable}</td>
                <td className="free">{item.header?.title}</td>
                <td>
                  <button
                    type="button"
                    aria-label={`${text.open} ${item.number}`}
                    aria-disabled={props.busy}
                    onClick={() => {
                      onOpen(item.id);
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
  );
}

/** O caso à vista. */
export interface Opened {
  view: CaseView;
  custody: CustodyView;
  users: UserSummary[];
  imports: ImportView[];
  /** Por importação, os adquiridos que se pediram à parte: na lista vêm depois de todos os que falharam. */
  acquired: Record<string, ImportItemView[]>;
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
  /** Fica aqui: o caso volta a montar-se a cada mudança, e a escolha não se pode perder com isso. */
  const [picked, setPicked] = useState<Picked | null>(null);
  const updates = useRef(0);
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

  /** Lê páginas até ter tantos ficheiros. O que falhar fica por ler, e o botão volta a oferecê-lo. */
  const readItems = async (
    caseId: string,
    sessionId: string,
    items: ImportItemView[],
    skipped: number,
    until: number,
  ) => {
    let found = items;
    while (found.length < until) {
      let page: ImportItemView[] = [];
      const input = { caseId, sessionId, offset: skipped + found.length };
      const failure = await run("list_import_items", input, (reply) => {
        page = reply;
      });
      if (failure !== null || page.length === 0) break;
      found = [...found, ...page];
    }
    return found;
  };

  /** As páginas que já se tinham pedido da importação à vista: atualizar o caso não a encurta. */
  const refill = async (next: Omit<Opened, "shown">): Promise<Omit<Opened, "shown">> => {
    const caseId = next.view.id;
    const item = pickedImport(next.imports, picked);
    if (!item || opened?.view.id !== caseId || isMoving(item, next.view.verifying)) return next;
    const { sessionId } = item;
    const seen = opened.imports.find((other) => other.sessionId === sessionId)?.items.length ?? 0;
    const items = await readItems(caseId, sessionId, item.items, 0, Math.min(seen, item.total));
    const wanted =
      picked?.sessionId === sessionId && picked.acquired
        ? Math.max(1, opened.acquired[sessionId]?.length ?? 0)
        : 0;
    const acquired = await readItems(
      caseId,
      sessionId,
      [],
      beforeAcquired(item),
      Math.min(wanted, item.acquired),
    );
    return {
      ...next,
      imports: next.imports.map((other) => (other === item ? { ...item, items } : other)),
      acquired: acquired.length > 0 ? { [sessionId]: acquired } : {},
    };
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
    let custody: CustodyView | undefined;
    const failure =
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
      (await run("list_custody", { caseId, before: null }, (reply) => {
        custody = reply;
        // O código de um pacote que falhou não serve para nada.
        setCodes((last) =>
          last.filter(
            (code) =>
              code.caseId !== caseId || !surelyFailed(reply.events, code.seq),
          ),
        );
      }));
    if (failure !== null || !view || !custody) return failure;
    onRead(await refill({ view, custody, users, imports, acquired: {}, jobs }));
    return null;
  };

  const show = (next: Omit<Opened, "shown">) => {
    setOpened((last) => ({ ...next, shown: (last?.shown ?? 0) + 1 }));
  };

  /** Abrir um caso da lista, ou acabado de criar, leva ao resumo dele. */
  const enter = (caseId: string) =>
    read(caseId, (next) => {
      show(next);
      // Ao mesmo tempo: o foco vai para o título, que tem de já se ver.
      // Se entretanto foi para outro lado, não se traz de volta.
      go((now) => (now === "cases" || isPart(now) ? "summary" : now));
    });

  const seeImport = (from: Opened, sessionId: string) => {
    setPicked((before) => pick(from.imports, sessionId, before));
    go("evidence");
  };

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

  const showItems = (from: Opened, item: ImportView, onlyAcquired: boolean) => {
    const { sessionId } = item;
    const seen = onlyAcquired ? (from.acquired[sessionId] ?? []) : item.items;
    const offset = seen.length + (onlyAcquired ? beforeAcquired(item) : 0);
    return run("list_import_items", { caseId: from.view.id, sessionId, offset }, (page) => {
      const items = [...seen, ...page];
      extend(from, (last) =>
        onlyAcquired
          ? { ...last, acquired: { ...last.acquired, [sessionId]: items } }
          : {
              ...last,
              imports: last.imports.map((other) =>
                other.sessionId === sessionId ? { ...other, items } : other,
              ),
            },
      );
    });
  };

  /** O fim de uma importação não tira o foco nem apaga o que se está a escrever. */
  const update = async (caseId: string) => {
    const mine = ++updates.current;
    const failure = await read(caseId, (next) => {
      // Outra começou depois, e sabe mais: esta não a pode desfazer.
      if (mine !== updates.current) return;
      setOpened((last) =>
        last?.view.id === caseId ? { ...next, shown: last.shown } : last,
      );
    });
    if (failure !== null) setError(text.changedButUnseen(failure));
  };

  /** A mudança já está feita: o que falhar a seguir não pode parecer uma mudança falhada. */
  const reopen = async (caseId: string) => {
    // Entretanto pode ter-se fechado, ou aberto outro: não se traz este de volta.
    const change = (to: (last: Opened) => Opened | null) => {
      setOpened((last) => (last?.view.id === caseId ? to(last) : last));
    };
    let mine: CaseSummary[] = [];
    const failure = await run("list_cases", undefined, (next) => {
      setCases(next);
      mine = next;
    });
    const left =
      failure === null && !mine.some((item) => item.id === caseId);
    const unseen = left ? null : (failure ?? (await read(caseId, (next) => {
          change((last) => ({ ...next, shown: last.shown + 1 }));
        })));
    // Não se mostra o caso como estava antes da mudança.
    if (left || unseen !== null) change(() => null);
    setLeft(left);
    setError(unseen && text.changedButUnseen(unseen));
  };

  /** Fica-se neste ecrã, que é onde estão os totais. */
  const thenUpdate = async (caseId: string, work: Promise<string | null>) => {
    const failure = await work;
    if (failure === null) await update(caseId);
    return failure;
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

  const mayCreate = CREATORS.includes(session.role) && session.key?.verified;
  const mayRecover = session.role === "LAB_MANAGER" && session.key?.verified;
  const creating =
    mayCreate && preparation?.allowed && preparation.candidates.length > 0 ? preparation : null;
  const action = (label: string, work: () => Promise<string | null>, className?: string) => (
    <button
      type="button"
      className={className}
      aria-disabled={busy}
      onClick={() => {
        void execute(work);
      }}
    >
      {label}
    </button>
  );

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
        {creating && (
          <Card title={text.create} icon="cases">
            <CreateCaseForm
              preparation={creating}
              onCancel={() => {
                setPreparation(null);
              }}
              onValues={create}
            />
          </Card>
        )}
        {recovering && (
          <Card title={text.recover} icon="keys">
            <RecoverCase
              {...recovering}
              run={run}
              onCancel={() => {
                setRecovering(null);
              }}
              onRecovered={recovered}
            />
          </Card>
        )}
        <div className="wide">
          <Card
            title={text.heading}
            icon="cases"
            note={cases?.length}
            actions={
              <>
                {action(text.refresh, load)}
                {mayRecover && !recovering && action(text.findRecoverable, findRecoverable)}
                {mayCreate && !creating && action(text.create, prepare, "primary")}
              </>
            }
          >
            {CREATORS.includes(session.role) && !session.key?.verified && (
              <p>{text.needsVerifiedKey}</p>
            )}
            {preparation && !creating && (
              <p role="status">
                {preparation.allowed ? text.noCandidates : preparation.recovery}
              </p>
            )}
            {cases?.length === 0 && (
              <Empty icon="cases">{isAdmin ? text.noneAdmin : text.empty}</Empty>
            )}
            {cases !== null && cases.length > 0 && (
              <CaseTable
                cases={cases}
                isAdmin={isAdmin}
                busy={busy}
                onOpen={(caseId) => {
                  void execute(() => enter(caseId));
                }}
              />
            )}
          </Card>
        </div>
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
                view={opened.view}
                custody={opened.custody}
                onImport={(sessionId) => {
                  seeImport(opened, sessionId);
                }}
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
              </CaseOverview>
            }
            evidence={
              // A Evidência também mostra imagens: um só botão e uma só fila para todo o caso.
              <Shared
                caseId={opened.view.id}
                allowed={ANALYSTS.includes(session.role) && opened.view.status === "OPEN"}
                run={run}
              >
                <Screen place="evidence">
                  <EvidenceBench
                    caseId={opened.view.id}
                    run={run}
                    acquired={opened.acquired}
                    picked={picked}
                    onPick={setPicked}
                    verification={
                      <VerificationPanel
                        view={opened.view}
                        sealed={opened.imports.some((item) => item.acquired > 0)}
                        activity={activity}
                        run={run}
                        onStarted={() => reopen(opened.view.id)}
                        onCancelled={() => update(opened.view.id)}
                      />
                    }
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
                    identification={{
                      onStart: (sessionId) => {
                        const caseId = opened.view.id;
                        return thenUpdate(caseId, run("identify_files", { caseId, sessionId }));
                      },
                      onStop: () => {
                        const caseId = opened.view.id;
                        return thenUpdate(caseId, run("cancel_job", { caseId }));
                      },
                    }}
                    reading={{
                      onStart: (sessionId) => {
                        const caseId = opened.view.id;
                        return thenUpdate(caseId, run("read_documents", { caseId, sessionId }));
                      },
                      onStop: () => {
                        const caseId = opened.view.id;
                        return thenUpdate(caseId, run("cancel_job", { caseId }));
                      },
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
                    onMore={(item, onlyAcquired) => {
                      void execute(() => showItems(opened, item, onlyAcquired));
                    }}
                  />
                </Screen>
                <Explorer
                  caseId={opened.view.id}
                  jobs={opened.jobs}
                  imports={opened.imports}
                  activity={activity}
                  canAnalyse={ANALYSTS.includes(session.role)}
                  open={opened.view.status === "OPEN"}
                  run={run}
                  onAnalyse={(objectId) => {
                    void begin("start_processing", opened.view.id, objectId);
                  }}
                  onCompare={() => {
                    const caseId = opened.view.id;
                    return thenUpdate(caseId, run("compare_images", { caseId }));
                  }}
                  onStop={() => {
                    const caseId = opened.view.id;
                    return thenUpdate(caseId, run("cancel_job", { caseId }));
                  }}
                  onCancelled={() => update(opened.view.id)}
                />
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
                        onSee={(sessionId) => {
                          seeImport(opened, sessionId);
                        }}
                      />
                    </Screen>
                  )}
              </Shared>
            }
            custodyPanel={
              <CustodyPanel
                custody={opened.custody}
                onEarlier={() => {
                  void execute(() => showEarlier(opened));
                }}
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
          />
        )}
      </Screen>
    </section>
  );
}

/** O que os ecrãs do caso têm em comum: as imagens à vista e as marcas, que são as mesmas em todos. */
function Shared(props: { caseId: string; allowed: boolean; run: Run; children: ReactNode }) {
  const { caseId, allowed, run } = props;
  return (
    <Viewing caseId={caseId} run={run}>
      <Bookmarking caseId={caseId} allowed={allowed} run={run}>
        {props.children}
      </Bookmarking>
    </Viewing>
  );
}
