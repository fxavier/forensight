import { ChoiceField, CredentialsForm, TextField, focus } from "./form";
import type { CaseView, RecoverableCases, Role, SessionStatus, UserSummary } from "./generated";
import { messages } from "./messages";
import type { Run } from "./run";

const text = messages.cases;

/** O que é preciso saber antes de mostrar o formulário. */
export interface Preparation {
  /** Quem gerou a chave que também vai abrir o caso, ou porque ainda não se pode criar nenhum. */
  recovery: string;
  allowed: boolean;
  candidates: UserSummary[];
}

/** Quem pode ser o segundo membro. O comando volta a confirmar tudo. */
export function candidatesFor(session: SessionStatus, users: UserSummary[]) {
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

export function CreateCaseForm(props: {
  preparation: Preparation;
  onCancel: () => void;
  onValues: (values: Map<string, string>) => Promise<string | null>;
}) {
  const { recovery, candidates } = props.preparation;
  return (
    <CredentialsForm
      untitled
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
export function RecoverCase(props: {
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
      untitled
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
export function RestoreMember({ view, run, onChanged }: CaseActions) {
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
export function ManageCase(props: CaseActions & { users: UserSummary[] }) {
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
