import { type ReactNode, type SubmitEvent, useEffect, useMemo, useRef, useState } from "react";

import { KeyPanel, UsersPanel } from "./accounts";
import { CasesPanel, type Opened } from "./cases";
import type { AppStatus, LicenceStatus, SessionStatus } from "./generated";
import { type Ask, home, isPart, Menu, Navigation, partsOf, type Place, Screen } from "./menu";
import { messages } from "./messages";
import { RecoveryPanel } from "./recovery";
import type { Run } from "./run";
import { Actions } from "./session";
import { Badge, Icon, type Tone } from "./ui";

const text = messages.shell;

const STATUS_TONE = { OPEN: "ok", CLOSED: "quiet", ARCHIVED: "quiet" } as const;
/** A partir daqui, a licença chama a atenção. */
const FEW_DAYS = 30;

/** O caso aberto, sempre à vista: em que caso se trabalha não se adivinha. */
function OpenCase({ opened, onClose }: { opened: Opened; onClose: () => void }) {
  const { number, reference, status } = opened.view;
  return (
    <div className="context">
      <Icon name="cases" />
      <strong>{number}</strong>
      <span className="name">{reference}</span>
      <Badge tone={STATUS_TONE[status]}>{messages.cases.statuses[status]}</Badge>
      <button type="button" className="plain" aria-label={text.closeCase} title={text.closeCase} onClick={onClose}>
        <Icon name="close" />
      </button>
    </div>
  );
}

function FindForm({ onFind }: { onFind: (text: string) => void }) {
  return (
    <form
      role="search"
      className="find"
      onSubmit={(event: SubmitEvent<HTMLFormElement>) => {
        event.preventDefault();
        const field = event.currentTarget.elements.namedItem("find");
        if (field instanceof HTMLInputElement) onFind(field.value);
      }}
    >
      <input
        type="search"
        name="find"
        aria-label={text.search}
        placeholder={text.searchHint}
        autoComplete="off"
        spellCheck={false}
      />
      <button type="submit" className="plain" aria-label={text.find} title={text.find}>
        <Icon name="search" />
      </button>
    </form>
  );
}

const licenceTone = ({ daysLeft }: LicenceStatus): Tone =>
  daysLeft === 0 ? "bad" : daysLeft <= FEW_DAYS ? "warn" : "quiet";

/** O que está a acontecer, à vista em todos os ecrãs. */
function StatusBar(props: { status: AppStatus; opened: Opened | null; onLicence: () => void }) {
  const { status, opened } = props;
  const { activity, licence, broker } = status;
  const intact =
    opened !== null && opened.custody.broken === null && opened.custody.anchoring.signed === "CONSISTENT";
  const name = activity && messages.evidence.activities[activity.kind].name;
  return (
    <footer className="bar" aria-label={text.status}>
      <span role="status">
        <Badge tone={broker === "active" ? "ok" : broker === "starting" ? "info" : "bad"}>
          {text.broker[broker]}
        </Badge>
      </span>
      {opened && (
        <Badge tone={intact ? "ok" : "bad"}>
          {intact ? text.custodyOk(opened.custody.total) : text.custodyBad}
        </Badge>
      )}
      {activity && (
        <span className="working">
          {messages.menu.working(name ?? "", activity.percent)}
          <progress max={100} value={activity.percent} aria-label={messages.menu.progress} />
        </span>
      )}
      <span className="gap" />
      {licence && (
        <button type="button" className="plain" onClick={props.onLicence}>
          <Badge tone={licenceTone(licence)}>{text.licence(licence)}</Badge>
        </button>
      )}
      <span>{text.zone(Intl.DateTimeFormat().resolvedOptions().timeZone)}</span>
      <span>{messages.version(status.version)}</span>
    </footer>
  );
}

/** A janela de trabalho: cabeçalho, menu, o ecrã escolhido nele e a barra de estado. */
export function Workspace(props: {
  session: SessionStatus;
  status: AppStatus;
  run: Run;
  brand: ReactNode;
  licence: ReactNode;
  notice: ReactNode;
}) {
  const { session, status, run } = props;
  const keyVerified = session.key?.verified ?? false;
  const [chosen, go] = useState<Place>(() => home(session.role, keyVerified));
  const [opened, setOpened] = useState<Opened | null>(null);
  const [asked, setAsked] = useState<Ask | null>(null);

  const caseId = opened?.view.id ?? null;
  const parts = opened ? partsOf(session.role, opened.view.status) : [];
  // O caso pode ter-se fechado, ou deixado de aceitar evidência, com esse ecrã à vista.
  const fallback = opened ? "summary" : "cases";
  const place = isPart(chosen) && !parts.includes(chosen) ? fallback : chosen;
  const main = useRef<HTMLElement>(null);
  const navigation = useMemo(
    () => ({
      place,
      go,
      asked,
      look: (ask: Omit<Ask, "turn" | "caseId">) => {
        if (caseId === null) return;
        setAsked((last) => ({ ...ask, caseId, turn: (last?.turn ?? 0) + 1 }));
        go("search");
      },
    }),
    [place, asked, caseId],
  );
  // Quem estava ao fundo de uma lista longa começa o ecrã seguinte pelo princípio.
  useEffect(() => {
    if (main.current) main.current.scrollTop = 0;
    // O botão que trouxe até aqui pode ter ficado no ecrã que se escondeu.
    if (document.activeElement?.closest("[hidden]")) main.current?.focus();
  }, [place]);
  const close = () => {
    setOpened(null);
    main.current?.focus();
  };
  return (
    <Navigation value={navigation}>
      <div className="shell">
        <header className="top">
          {props.brand}
          {opened ? (
            <OpenCase opened={opened} onClose={close} />
          ) : (
            <div className="context">{text.noCase}</div>
          )}
          {/* A chave: o que se escreveu para um caso não passa para outro. */}
          {opened && (
            <FindForm
              key={opened.view.id}
              onFind={(words) => {
                navigation.look({ text: words });
              }}
            />
          )}
          <div className="who">
            <span>
              <strong>{messages.session.title(session.displayName)}</strong>
              <small>{messages.roles[session.role]}</small>
            </span>
            <Actions run={run} lock />
          </div>
        </header>
        <Menu parts={parts} number={opened?.view.number ?? null} />
        <main ref={main} tabIndex={-1}>
          {props.notice}
          {(status.broker === "unavailable" || status.broker === "altered") && (
            <p role="alert">{messages.broker[status.broker]}</p>
          )}
          {/* Vale para as datas de tudo o que se faça agora, não só para a licença. */}
          {status.licence?.clockBehindMs != null && place !== "licence" && (
            <p role="alert">{messages.licence.clockBehind(status.licence.clockBehindMs)}</p>
          )}
          <CasesPanel
            session={session}
            activity={status.activity}
            run={run}
            opened={opened}
            setOpened={setOpened}
          />
          <Screen place="keys">
            {session.key && <KeyPanel status={session.key} run={run} />}
            <RecoveryPanel isManager={session.role === "LAB_MANAGER"} keyVerified={keyVerified} run={run} />
          </Screen>
          <Screen place="accounts">
            <UsersPanel isAdmin={session.role === "ADMIN"} keyVerified={keyVerified} run={run} />
          </Screen>
          <Screen place="licence">
            {props.licence}
          </Screen>
        </main>
        <StatusBar
          status={status}
          opened={opened}
          onLicence={() => {
            go("licence");
          }}
        />
      </div>
    </Navigation>
  );
}
