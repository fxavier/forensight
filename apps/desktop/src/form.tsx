import { type ReactNode, type SubmitEvent, useId, useState } from "react";

import { messages } from "./messages";

type Field = Pick<HTMLInputElement, "name" | "type" | "value">;

/**
 * Lê os campos e apaga logo as palavras-passe do formulário: nunca chegam ao estado do React.
 */
export function takeValues(fields: Iterable<Field>): Map<string, string> {
  const values = new Map<string, string>();
  for (const field of fields) {
    values.set(field.name, field.value);
    if (field.type === "password") field.value = "";
  }
  return values;
}

export function TextField(props: {
  name: string;
  label: string;
  hint?: string;
  /** `off` para a de outra coisa, que ninguém deve sugerir nem guardar. */
  password?: "current-password" | "new-password" | "off";
  type?: "date";
  /** O que já lá está. */
  value?: string;
  autoFocus?: boolean;
}) {
  const id = useId();
  return (
    <div className="field">
      <label htmlFor={id}>{props.label}</label>
      <input
        id={id}
        name={props.name}
        type={props.password ? "password" : (props.type ?? "text")}
        autoComplete={props.password ?? "off"}
        defaultValue={props.value}
        autoCapitalize="none"
        spellCheck={false}
        autoFocus={props.autoFocus}
        aria-describedby={props.hint && `${id}-hint`}
      />
      {props.hint && <small id={`${id}-hint`}>{props.hint}</small>}
    </div>
  );
}

export function Checkbox(props: {
  checked: boolean;
  onChange: (checked: boolean) => void;
  children: ReactNode;
}) {
  return (
    <label>
      <input
        type="checkbox"
        checked={props.checked}
        onChange={(event) => {
          props.onChange(event.currentTarget.checked);
        }}
      />{" "}
      {props.children}
    </label>
  );
}

/** Uma escolha, sem nada já escolhido: um descuido daria o caso à pessoa errada. */
export function ChoiceField(props: {
  name: string;
  label: string;
  choose: string;
  hint: string;
  options: { id: string; label: string }[];
}) {
  const id = useId();
  return (
    <div className="field">
      <label htmlFor={id}>{props.label}</label>
      <select id={id} name={props.name} aria-describedby={`${id}-hint`}>
        <option value="">{props.choose}</option>
        {props.options.map((option) => (
          <option key={option.id} value={option.id}>
            {option.label}
          </option>
        ))}
      </select>
      <small id={`${id}-hint`}>{props.hint}</small>
    </div>
  );
}

export function CredentialsForm(props: {
  title: string;
  submit: string;
  children?: ReactNode;
  /** Devolve o texto do erro, ou `null` se correu bem. */
  onValues: (values: Map<string, string>) => Promise<string | null>;
  /** Fica como está depois de correr bem, para se mudar só uma parte. */
  keep?: boolean;
  /** O botão de desistir, depois do que avança. */
  cancel?: ReactNode;
  /** O título já está à vista no painel, ou é igual ao botão: fica só para quem ouve o ecrã. */
  untitled?: boolean;
}) {
  const titleId = useId();
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);

  const submit = async (form: HTMLFormElement) => {
    const inputs = [
      ...form.querySelectorAll<HTMLInputElement | HTMLSelectElement>(
        "input, select",
      ),
    ];
    // Uma data a meio chega como vazia, e seria como não a ter escrito.
    if (inputs.some((input) => input.validity.badInput)) {
      setError(messages.badInput);
      return;
    }
    setError(null);
    setBusy(true);
    const failure = await props.onValues(takeValues(inputs));
    setBusy(false);
    setError(failure);
    if (failure === null) {
      if (!props.keep) form.reset();
    } else {
      inputs.find((input) => input.type === "password")?.focus();
    }
  };

  // `aria-disabled` e não `disabled`: o botão não perde o foco durante a espera.
  const submitButton = (
    <button type="submit" aria-disabled={busy}>
      {busy ? messages.working : props.submit}
    </button>
  );
  return (
    <form
      aria-labelledby={props.untitled ? undefined : titleId}
      aria-label={props.untitled ? props.title : undefined}
      noValidate
      onSubmit={(event: SubmitEvent<HTMLFormElement>) => {
        event.preventDefault();
        if (!busy) void submit(event.currentTarget);
      }}
    >
      {!props.untitled && <h2 id={titleId}>{props.title}</h2>}
      {props.children}
      {error !== null && <p role="alert">{error}</p>}
      {props.cancel ? (
        <div className="actions">
          {submitButton}
          {props.cancel}
        </div>
      ) : (
        submitButton
      )}
    </form>
  );
}

/** Referência estável: só foca quando o elemento aparece. */
export const focus = (element: HTMLElement | null) => {
  element?.focus();
};

/** Um segredo que só aparece uma vez, até a pessoa dizer que já o tem. */
export function OneTimeSecret(props: {
  title: string;
  secret: string;
  instructions: string;
  done: string;
  onDone: () => void;
}) {
  return (
    <div role="status">
      <h4>{props.title}</h4>
      <output tabIndex={-1} ref={focus}>
        {props.secret}
      </output>
      <p>{props.instructions}</p>
      <button type="button" onClick={props.onDone}>
        {props.done}
      </button>
    </div>
  );
}

/** Só envia uma palavra-passe nova se tiver sido escrita duas vezes da mesma maneira. */
export function withConfirmation(
  values: Map<string, string>,
  send: (password: string) => Promise<string | null>,
): Promise<string | null> {
  const password = values.get("password") ?? "";
  return password === values.get("confirmation")
    ? send(password)
    : Promise.resolve(messages.mismatch);
}
