// @vitest-environment jsdom
import { act } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vitest";

import { App } from "./App";
import type {
  ArtifactView,
  BookmarkFileInput,
  BookmarkInput,
  FoundView,
  SearchInput,
  SearchView,
  ComparisonView,
  ConversationView,
  BackupFilesView,
  Activity,
  AppStatus,
  CaseMember,
  CaseSummary,
  CaseView,
  CommandError,
  CustodyComparison,
  CustodyView,
  DeviceView,
  PrepareImportInput,
  Exported,
  ExportPreview,
  DocumentInput,
  DocumentTotalsView,
  DocumentView,
  FileTotalsView,
  ImportPlanView,
  ImageView,
  ImportView,
  IncidentView,
  JobView,
  LinksInput,
  LinksView,
  LinkView,
  MediaView,
  NotComparedView,
  ParsedView,
  RecoverableCases,
  RecoveryKeyStatus,
  Role,
  RowView,
  UserSummary,
  FileIdentityView,
  FilesInput,
  FilesView,
  FileView,
  HashListView,
  SimilarImageView,
  SimilarView,
} from "./generated";
import { errorText } from "./run";

const { invoke } = vi.hoisted(() => ({
  invoke:
    vi.fn<(command: string, args?: { input: unknown }) => Promise<unknown>>(),
}));
vi.mock("@tauri-apps/api/core", () => ({
  invoke,
  convertFileSrc: (path: string, scheme: string) => `${scheme}://localhost/${path}`,
}));

let locked = false;
let installed = true;
let licence: AppStatus["licence"] = null;
let role: Role = "ADMIN";
let users: UserSummary[] = [];
let verified = true;
let offline = false;
let recovery: RecoveryKeyStatus | null = null;
let unreadable = false;
let cases: CaseSummary[] = [];
let recoverable: RecoverableCases["cases"] = [];
let unreadableCopies = 0;
let slowList: Promise<unknown> | null = null;
let members: CaseMember[] = [];
let withoutManager: string[] = [];
let custody: CustodyView;
let anchoring: CustodyView["anchoring"];
let comparison: CustodyComparison | null = null;
let rejected: ImportPlanView["rejectedItems"] = [];
let moreItems: ImportView["items"] = [];
let activity: Activity | null = null;
let incidents = 0;
let verifying = false;
let exporting = false;
let unrecorded: number | null = null;
let verifications: CaseView["verifications"] = [];
let imports: ImportView[] = [];
let jobs: JobView[] = [];
let parsed: ParsedView | null = null;
let backupFiles: BackupFilesView = { total: 0, files: [] };
let images: ImageView[] = [];
let documents: DocumentView[] = [];
let similar: SimilarView | Promise<SimilarView> | null = null;
let rows: RowView[] = [];
let artifacts: ArtifactView[] = [];
const nothing: SearchView = {
  total: 0,
  lostTotal: 0,
  undated: 0,
  unread: 0,
  anonymous: 0,
  partial: [],
  gaps: [],
  repeated: 0,
  files: null,
  revision: null,
  found: [],
};
let searched = nothing;
const unlinked: LinksView = {
  total: 0,
  counts: { messages: 0, calls: 0 },
  nobody: 0,
  noContact: 0,
  undated: 0,
  lostTotal: 0,
  copies: 0,
  days: [],
  daysLeft: 0,
  hours: Array.from({ length: 24 }, () => ({ messages: 0, calls: 0 })),
  links: [],
  found: [],
  partial: [],
  gaps: [],
  repeated: 0,
};
let linked: (input: LinksInput) => LinksView | Promise<LinksView> = () => unlinked;
let conversations: ConversationView[] = [];
let copies: ComparisonView;
let chosen = true;
let exportCode: string | null = null;
let exportPdf: Exported["pdf"] = null;
let unresolved: number | null = 0;
let signed = true;
let exportPreview: ExportPreview;
let phone: DeviceView | null;
let root: Root;

const status = (): AppStatus => ({
  version: "9.8.7",
  broker: "active",
  storage: installed ? "ready" : "setupRequired",
  activity,
  licence,
  session: !installed ? null : {
    displayName: "Ana",
    role,
    locked,
    passwordRequired: false,
    key: { code: "1a2b-3c4d-5e6f-7a8b", verified },
  },
});

const imported = (
  status: ImportView["status"],
  item: Partial<ImportView["items"][0]> = {},
): ImportView => ({
  sessionId: "i1",
  status,
  sourceDescription: "Telemóvel",
  purpose: null,
  authorizationReference: "12/B",
  operator: "Ana (ana)",
  createdAt: "2026-12-23T09:50:00Z",
  finishedAt: null,
  planHash: "sha256:abc",
  total: 1,
  acquired: 0,
  failed: 0,
  problems: [],
  items: [
    {
      path: "/origem/chat.db",
      original: null,
      sizeBytes: 2048,
      outcome: "NOT_ATTEMPTED",
      reasonCode: null,
      evidence: null,
      ...item,
    },
  ],
  bareFolders: null,
  backups: [],
  backupPassword: null,
  copies: [],
  keyFiles: [],
  answers: [],
  images: 0,
  unreadImages: 0,
  files: null,
  documents: null,
  voided: null,
});

function button(text: string) {
  const found = [...document.querySelectorAll("button")].find(
    (item) => item.textContent === text,
  );
  if (!found) throw new Error(`no button ${text}`);
  return found;
}

/** As listas de hashes do caso. */
let hashLists: HashListView[] = [];
const NO_FILES: FilesView = { total: 0, unidentified: 0, incomparable: null, files: [] };
/** O que o catálogo responde a cada pedido. */
let listFiles: (input: FilesInput) => FilesView | Promise<FilesView> = () => NO_FILES;

const calls = (command: string) =>
  invoke.mock.calls.filter(([name]) => name === command).length;

/** Acaba a conversão da imagem «slow», que fica à espera. */
let converted: () => void = () => undefined;

/** O jsdom não desenha: são os testes que dizem o que está perto de se ver. */
const watched = new Map<Element, (near: boolean) => void>();
class Observer {
  constructor(private readonly report: IntersectionObserverCallback) {}
  observe(element: Element) {
    watched.set(element, (isIntersecting) => {
      this.report([{ isIntersecting } as IntersectionObserverEntry], this as unknown as IntersectionObserver);
    });
  }
  disconnect() {
    watched.clear();
  }
}

beforeEach(async () => {
  vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
  vi.stubGlobal("IntersectionObserver", Observer);
  watched.clear();
  vi.useFakeTimers();
  locked = false;
  installed = true;
  licence = null;
  role = "ADMIN";
  verified = true;
  offline = false;
  recovery = null;
  unreadable = false;
  cases = [];
  recoverable = [];
  unreadableCopies = 0;
  slowList = null;
  members = [
    { id: "1", name: "Ana (ana)", role: "LAB_MANAGER", access: "ACTIVE" },
  ];
  withoutManager = [];
  activity = null;
  documents = [];
  incidents = 0;
  verifying = false;
  exporting = false;
  unrecorded = null;
  verifications = [];
  rejected = [];
  moreItems = [];
  unresolved = 0;
  signed = true;
  exportPreview = { custodySeq: 7, marks: 0, included: [], excluded: [], unanchored: 3 };
  imports = [];
  jobs = [];
  linked = () => unlinked;
  parsed = null;
  rows = [];
  chosen = true;
  phone = null;
  exportCode = null;
  exportPdf = null;
  comparison = null;
  anchoring = {
    unanchored: 1,
    since: "2026-12-23T09:30:00Z",
    signed: "CONSISTENT",
    checkpoints: [],
  };
  custody = {
    events: [
      {
        seq: 1,
        action: "CASE_CREATED",
        actor: "Ana (ana)",
        occurredAt: "2026-12-23T09:30:00Z",
        detail: null,
        objectId: null,
        coverage: null,
        fileLeft: false,
      },
    ],
    broken: null,
    total: 1,
    earlier: false,
    anchoring,
  };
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
  listFiles = () => NO_FILES;
  hashLists = [];
  invoke.mockReset();
  invoke.mockImplementation((command, args) => {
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
    if (command === "list_recoverable_cases") {
      return Promise.resolve({
        folder: "/dados",
        cases: recoverable,
        unreadable: unreadableCopies,
      });
    }
    if (command === "list_cases") return slowList ?? Promise.resolve(cases);
    if (command === "create_case") {
      cases = [
        {
          id: "c1",
          number: "FS-2026-0001",
          status: "OPEN",
          header: { reference: "Praia", title: "Furto" },
        },
      ];
      return Promise.resolve({ id: "c1", number: "FS-2026-0001" });
    }
    if (command === "get_case") {
      return Promise.resolve({
        id: "c1",
        number: "FS-2026-0001",
        status: cases[0]?.status,
        reference: "Praia",
        title: "Furto",
        classification: "Interno",
        processNumber: null,
        createdAt: "2026-12-23T09:30:00Z",
        members,
        unresolved,
        incidents,
        verifying,
        exporting,
        unrecorded,
        verifications,
      });
    }
    if (command === "list_custody") return Promise.resolve(custody);
    if (command === "save_checkpoint") {
      return Promise.resolve(chosen ? { file: "checkpoint-1.json" } : null);
    }
    if (command === "preview_export") return Promise.resolve(exportPreview);
    if (command === "export_package") {
      return Promise.resolve(
        chosen
          ? { file: "relatorio.json", sha256: "ab12", pdf: exportPdf, signed, code: exportCode }
          : null,
      );
    }
    if (command === "verify_custody") return Promise.resolve(comparison);
    if (command === "create_checkpoint") {
      custody = {
        ...custody,
        anchoring: {
          ...anchoring,
          checkpoints: [
            {
              id: "k1",
              seq: 1,
              eventHash: "sha256:abc",
              createdAt: "2026-12-23T10:00:00Z",
              anchor: null,
            },
          ],
        },
      };
      return Promise.resolve(null);
    }
    if (command === "list_import_items") return Promise.resolve(moreItems);
    if (command === "list_hash_lists") return Promise.resolve(hashLists);
    if (command === "list_files") return Promise.resolve(listFiles((args as { input: FilesInput }).input));
    if (command === "list_evidence") return Promise.resolve(imports);
    if (command === "list_jobs") return Promise.resolve(jobs);
    if (command === "get_job") return Promise.resolve(parsed);
    if (command === "list_job_rows") return Promise.resolve(rows);
    if (command === "list_artifacts") return Promise.resolve(artifacts);
    if (command === "list_conversations")
      return Promise.resolve({ total: conversations.length + 1, conversations });
    if (command === "get_conversation") return Promise.resolve(artifacts);
    if (command === "compare_artifacts") return Promise.resolve(copies);
    if (command === "search_artifacts") return Promise.resolve(searched);
    if (command === "list_links") return Promise.resolve(linked((args as { input: LinksInput }).input));
    if (command === "bookmark" || command === "bookmark_file") {
      const { marked, note } = (args as { input: BookmarkInput | BookmarkFileInput }).input;
      const mark = { note: note || null, by: "Ana (ana)", at: "2026-12-26T10:00:00Z" };
      return Promise.resolve(marked ? mark : null);
    }
    if (command === "list_images") return Promise.resolve(images);
    if (command === "get_document") {
      const { after } = (args as { input: DocumentInput }).input;
      return Promise.resolve(documents[after] ?? { ...unread, state: "NOT_A_DOCUMENT" });
    }
    if (command === "list_similar_images") return Promise.resolve(similar);
    if (command === "open_media") {
      const known = JSON.stringify(args).includes("v1");
      return Promise.resolve({ format: known ? "mp4" : null, failure: known ? null : "UNKNOWN_FORMAT" });
    }
    if (command === "preview_media") {
      const { objectId } = (args as { input: { objectId: string } }).input;
      const image = { width: 4000, height: 3000, jpeg: "/9j/AAAA" };
      if (objectId === "slow")
        return new Promise((resolve) => {
          converted = () => {
            resolve({ image: { ...image, jpeg: "/9j/BBBB" }, failure: null });
          };
        });
      return Promise.resolve(
        objectId === "bad" ? { image: null, failure: "UNKNOWN_FORMAT" } : { image, failure: null },
      );
    }
    if (command === "list_backup_files") return Promise.resolve(backupFiles);
    if (command === "select_import_source") {
      return Promise.resolve(
        chosen
          ? { selectionId: "s1", name: "chat.db", files: 1, sizeBytes: 2048, device: null }
          : null,
      );
    }
    if (command === "select_device") {
      return phone === null
        ? Promise.reject(Object.assign(new Error(), { code: "DEVICE_NOT_AUTHORISED" }))
        : Promise.resolve({
            selectionId: "s2",
            name: "samsung SM-A515F",
            files: 12,
            sizeBytes: 5000,
            device: phone,
          });
    }
    if (command === "prepare_import") {
      return Promise.resolve({
        planHash: "sha256:abc",
        temporaryPassword: (args as { input: PrepareImportInput }).input.temporaryPassword,
        path: "/origem/chat.db",
        files: 1,
        sizeBytes: 2048,
        groups: 0,
        rejected: rejected.length * 75,
        rejectedItems: rejected,
        sourceDescription: "Telemóvel",
        purpose: null,
        authorizationReference: "12/B",
        device: phone && {
          ...phone,
          areas: phone.areas.map((item) => ({
            ...item,
            chosen: (args as { input: PrepareImportInput }).input.areas.includes(item.area),
          })),
        },
      });
    }
    if (command === "start_import") {
      activity = { kind: "IMPORT", percent: 0, caseId: "c1" };
      imports = [imported("RUNNING")];
      return Promise.resolve(null);
    }
    if (command === "verify_evidence") {
      activity = { kind: "VERIFICATION", percent: 0, caseId: "c1" };
      verifying = true;
      return Promise.resolve(null);
    }
    if (command === "create_user" || command === "reset_user") {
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
    if (command === "disable_user") {
      users = users.slice(1);
      return Promise.resolve({ casesWithoutManager: withoutManager });
    }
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
  await press("Chaves");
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
  expect(document.querySelector("[role=alert]")).toBeNull();
});

it("says which cases are left without a manager", async () => {
  withoutManager = ["FS-2026-0001", "FS-2026-0007"];
  users = [...users, ...users, ...users].map((user, index) => ({
    ...user,
    id: String(index),
  }));
  await press("Atualizar");
  await press("Desativar");
  await press("Confirmar desativação");
  expect(document.querySelector("[role=alert]")?.textContent).toContain(
    "FS-2026-0001, FS-2026-0007",
  );
  // Nem desativar outra conta nem mudar um perfil apaga o aviso.
  withoutManager = [];
  await press("Desativar");
  await press("Confirmar desativação");
  expect(calls("disable_user")).toBe(2);
  expect(document.body.textContent).toContain("FS-2026-0007");
  await press("Mudar perfil");
  expect(document.body.textContent).toContain("FS-2026-0007");
  await press("Já anotei estes casos");
  expect(document.body.textContent).not.toContain("FS-2026-0007");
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

const person = (
  id: string,
  username: string,
  role: Role,
  verified: boolean,
): UserSummary => ({
  id,
  username,
  displayName: username,
  role,
  enabled: true,
  key: { code: `code-${id}`, verified },
  verification: null,
  temporaryPasswordExpiresAt: null,
});

it("creates a case with an eligible second member and opens its custody", async () => {
  role = "OPERATOR";
  users = [
    person("2", "rui", "LAB_MANAGER", true),
    person("3", "eva", "LAB_MANAGER", false),
    person("4", "ivo", "EXAMINER", true),
    person("5", "noa", "ADMIN", true),
  ];
  await wait(2000);
  await press("Criar caso");
  expect(document.body.textContent).toContain("Ainda não existe. Sem ela");
  expect(document.querySelector("[name=reference]")).toBeNull();

  recovery = {
    createdBy: "Eva (eva)",
    createdAt: "2026-12-23T09:30:00Z",
    testedAt: null,
  };
  await press("Criar caso");
  expect(document.querySelector("[name=reference]")).toBeNull();
  recovery = { ...recovery, testedAt: "2026-12-23T09:40:00Z" };
  await press("Criar caso");

  const form = document.querySelector("[name=reference]")?.closest("form");
  if (!form) throw new Error("no form");
  expect(form.textContent).toContain("Foi gerada por Eva (eva), em");
  const options = [...form.querySelectorAll("option")];
  expect(options.map((option) => option.value)).toEqual(["", "2"]);
  const written = {
    reference: "Praia",
    title: "Furto",
    classification: "Interno",
  };
  for (const [name, value] of Object.entries(written)) {
    const field = form.querySelector<HTMLInputElement>(`[name=${name}]`);
    if (!field) throw new Error(`no field ${name}`);
    field.value = value;
  }
  const submit = () =>
    act(async () => {
      form.requestSubmit();
      await vi.advanceTimersByTimeAsync(0);
    });
  await submit();
  expect(form.querySelector("[role=alert]")).not.toBeNull();
  expect(calls("create_case")).toBe(0);
  const member = form.querySelector("select");
  if (!member) throw new Error("no member field");
  member.value = "2";
  // A lista ainda está a ser lida quando o caso é criado: o resultado aparece na mesma.
  let finish: (value: unknown) => void = () => undefined;
  slowList = new Promise((resolve) => {
    finish = resolve;
  });
  await press("Casos");
  await press("Atualizar casos");
  slowList = null;
  await submit();
  await act(async () => {
    finish([]);
    await vi.advanceTimersByTimeAsync(0);
  });
  expect(invoke).toHaveBeenCalledWith("create_case", {
    input: {
      reference: "Praia",
      title: "Furto",
      classification: "Interno",
      processNumber: "",
      secondMemberId: "2",
    },
  });
  expect(document.querySelector("[name=reference]")).toBeNull();
  expect(document.activeElement?.textContent).toBe("Caso FS-2026-0001");
  expect(document.body.textContent).toContain("Caso criado");
  expect(document.body.textContent).toContain("1 evento, sem alterações");
});

it("shows where the custody of a case was altered", async () => {
  role = "REVIEWER";
  cases = [
    { id: "c1", number: "FS-2026-0001", status: "OPEN", header: null },
  ];
  custody = {
    events: [{ seq: 1, action: null, actor: null, occurredAt: "ontem", detail: null, objectId: null, coverage: null, fileLeft: false }],
    broken: { seq: 1, kind: "ALTERED" },
    total: 1,
    earlier: false,
    anchoring,
  };
  await wait(2000);
  await press("Atualizar casos");
  expect(document.body.textContent).toContain("Não foi possível abrir este");
  expect(document.body.textContent).not.toContain("Criar caso");
  await press("Abrir");
  expect(document.querySelector("[role=alert]")?.textContent).toContain(
    "o evento 1 foi alterado",
  );
  expect(document.body.textContent).toContain("ontem");
  expect(document.body.textContent).not.toContain("sem alterações detetadas");
});

it("lets a manager recover a case with the code and a recent password", async () => {
  await openCase("OPERATOR");
  expect(document.body.textContent).not.toContain("para recuperar");
  await openCase("LAB_MANAGER");
  unreadableCopies = 1;
  await press("Procurar casos para recuperar");
  expect(document.body.textContent).toContain("Não há aqui nenhum caso");
  expect(document.body.textContent).toContain("Há mais 1 caso");
  expect(document.body.textContent).toContain("em /dados");
  await press("Cancelar");

  recoverable = [{ id: "c1", number: "FS-2026-0001" }];
  await press("Procurar casos para recuperar");
  const submit = "Recuperar caso";
  await press(submit);
  expect(formOf(submit).textContent).toContain("Escolha o caso");
  fill(submit, "caseId", "c1");
  await press(submit);
  expect(calls("recover_case_access")).toBe(0);
  fill(submit, "secondMemberId", "2");
  fill(submit, "code", "0123 4567");
  fill(submit, "password", "frase");
  await press(submit);
  expect(invoke).toHaveBeenCalledWith("reauthenticate", {
    input: { password: "frase" },
  });
  expect(invoke).toHaveBeenCalledWith("recover_case_access", {
    input: { caseId: "c1", code: "0123 4567", secondMemberId: "2" },
  });
  expect(document.activeElement?.textContent).toBe("Caso FS-2026-0001");
  expect(document.querySelector("[name=code]")).toBeNull();
  expect(document.body.textContent).not.toContain("Este caso foi recuperado");

  // Com outro caso daqui com o mesmo número, e o evento na custódia.
  cases = cases.map((item) => ({ ...item, number: "FS-2026-0001-R2" }));
  custody = {
    ...custody,
    events: custody.events.map((event) => ({
      ...event,
      action: "CASE_RECOVERED",
    })),
  };
  await press("Atualizar casos");
  await press("Abrir");
  expect(document.activeElement?.textContent).toBe(
    "Caso FS-2026-0001 (na lista: FS-2026-0001-R2)",
  );
  expect(document.body.textContent).toContain("Este caso foi recuperado");
});

it("shows an administrator only the number and state of each case", async () => {
  cases = [
    { id: "c1", number: "FS-2026-0001", status: "OPEN", header: null },
  ];
  await press("Atualizar casos");
  expect(document.body.textContent).toContain("FS-2026-0001");
  expect(document.body.textContent).not.toContain("Não foi possível abrir");
  expect([...document.querySelectorAll("button")].map((b) => b.textContent)).not.toContain(
    "Abrir",
  );
});

/** Formulário com este botão de submissão. */
function formOf(submit: string) {
  const form = button(submit).closest("form");
  if (!form) throw new Error(`no form ${submit}`);
  return form;
}

function fill(submit: string, name: string, value: string) {
  const field = formOf(submit).querySelector<HTMLInputElement>(
    `[name=${name}]`,
  );
  if (!field) throw new Error(`no field ${name}`);
  field.value = value;
}

const choices = (submit: string) =>
  [...formOf(submit).querySelectorAll("option")].map((option) => option.value);

const openCase = async (as: Role) => {
  role = as;
  cases = [
    {
      id: "c1",
      number: "FS-2026-0001",
      status: "OPEN",
      header: { reference: "Praia", title: "Furto" },
    },
  ];
  users = [
    person("1", "ana", "LAB_MANAGER", true),
    person("2", "rui", "OPERATOR", true),
    person("3", "eva", "EXAMINER", false),
    person("4", "noa", "ADMIN", true),
    { ...person("5", "ivo", "REVIEWER", true), enabled: false },
  ];
  await press("Casos");
  await wait(2000);
  await press("Atualizar casos");
  await press("Abrir");
};

/** Os ecrãs à vista: os outros ficam montados, mas nem o teclado nem um leitor de ecrã lá chegam. */
const visible = () =>
  [...document.querySelectorAll<HTMLElement>("main .screen:not(:has(.screen))")]
    .filter((item) => item.closest("[hidden]") === null)
    .map((item) => item.textContent)
    .join("\n");
/** Escolhe uma linha dos ficheiros da importação à vista, pelo caminho. */
const pickFile = (path: string) =>
  act(() => {
    const row = [...document.querySelectorAll<HTMLElement>(".files tbody tr")].find(
      (item) => item.querySelector("td")?.textContent === path,
    );
    if (!row) throw new Error(`no file ${path}`);
    row.click();
    return Promise.resolve();
  });
/** Escolhe uma importação na lista da evidência, pela ordem. */
const pickImport = (index: number) =>
  act(() => {
    const found = document.querySelectorAll<HTMLElement>(".pane.left .source:not(.all)")[index];
    if (!found) throw new Error(`no import ${String(index)}`);
    found.click();
    return Promise.resolve();
  });
const menu = () => [...document.querySelectorAll("nav button")].map((item) => item.textContent);

/** Os registos da lista que está à vista, sem os separadores dos dias. */
const records = () =>
  [...document.querySelectorAll<HTMLElement>("tr.record")].filter((row) => row.closest("[hidden]") === null);
const choose = (index: number) =>
  act(async () => {
    records()[index]?.click();
    await vi.advanceTimersByTimeAsync(0);
  });

/** O botão com este texto no ecrã que está à vista: os outros também podem ter um. */
const pressHere = (text: string) =>
  act(async () => {
    const here = [...document.querySelectorAll("main button")].filter(
      (item): item is HTMLButtonElement => item.textContent === text && item.closest("[hidden]") === null,
    );
    if (!here[0]) throw new Error(`no button ${text}`);
    here[0].click();
    await vi.advanceTimersByTimeAsync(0);
  });

it("shows one screen at a time and only the parts that a person can use", async () => {
  const general = ["Casos", "Contas", "Chaves", "Licença"];
  expect(menu()).toEqual(general);
  imports = [sealed()];
  await openCase("REVIEWER");
  const read = ["Evidência", "Artefactos e pesquisa", "Linha do tempo", "Ligações", "Conversas", "Imagens", "Análises por ficheiro"];
  expect(menu()).toEqual([...general, "Resumo do caso", ...read, "Cadeia de custódia"]);
  expect(document.querySelector("[aria-current=page]")?.textContent).toBe("Resumo do caso");
  expect(visible()).toContain("Furto");
  expect(visible()).not.toContain("Lista de ficheiros");
  await press("Evidência");
  expect(visible()).toContain("Lista de ficheiros");
  expect(visible()).not.toContain("Furto");
  const main = document.querySelector("main");
  if (!main) throw new Error("no main");
  main.scrollTop = 900;
  await press("Contas");
  expect(main.scrollTop).toBe(0);
  expect(visible()).toContain("Utilizadores");
  expect(visible()).not.toContain("Lista de ficheiros");

  await openCase("LAB_MANAGER");
  expect(menu()).toContain("Extrair e importar");
  expect(menu()).toContain("Relatório e exportação");
  const close = document.querySelector<HTMLElement>("[aria-label='Fechar esta vista']");
  await act(async () => {
    close?.click();
    await Promise.resolve();
  });
  expect(menu()).toEqual(general);
  expect(visible()).toContain("Criar caso");
});

it("keeps what was being written when another screen is seen", async () => {
  await openCase("OPERATOR");
  await press("Extrair e importar");
  await press("Importar ficheiro");
  fill("Continuar: rever o plano", "sourceDescription", "Telemóvel");
  await press("Cadeia de custódia");
  expect(visible()).not.toContain("Descrever a origem");
  await press("Extrair e importar");
  expect(visible()).toContain("Descrever a origem");
  const field = formOf("Continuar: rever o plano").querySelector<HTMLInputElement>("[name=sourceDescription]");
  expect(field?.value).toBe("Telemóvel");
});

it("goes to the analyses when one starts", async () => {
  imports = [{ ...sealed(), answers: [{ objectId: "o3", path: "content://sms" }] }];
  await openCase("LAB_MANAGER");
  await press("Evidência");
  await press("Analisar: Mensagens SMS");
  expect(document.querySelector("[aria-current=page]")?.textContent).toBe("Análises por ficheiro");
});

it("starts where a person has something to do", async () => {
  expect(document.querySelector("[aria-current=page]")?.textContent).toBe("Contas");
  await press("Bloquear");
  verified = false;
  role = "OPERATOR";
  locked = false;
  await wait(2000);
  expect(document.querySelector("[aria-current=page]")?.textContent).toBe("Chaves");
});

it("starts the first administrator where accounts are created", async () => {
  await press("Bloquear");
  verified = false;
  locked = false;
  await wait(2000);
  expect(document.querySelector("[aria-current=page]")?.textContent).toBe("Contas");
  expect(visible()).toContain("Criar conta");
});

it("shows what is wrong with a case on every one of its screens", async () => {
  unresolved = 1;
  custody = { ...custody, broken: { kind: "ALTERED", seq: 1 }, anchoring: { ...anchoring, signed: "REGRESSED" } };
  imports = [{ ...sealed(), backupPassword: { password: "x", state: "MAYBE_ON" } }];
  await openCase("OPERATOR");
  const alerts = () =>
    [...document.querySelectorAll("[role=alert]")].filter((item) => item.closest("[hidden]") === null).length;
  for (const part of menu().slice(4)) {
    await press(part);
    // Na evidência, também o da própria importação, que diz como tirar a palavra-passe.
    expect(alerts(), part).toBe(part === "Evidência" ? 5 : 4);
  }
});

it("says what a case has and what comes next", async () => {
  await openCase("OPERATOR");
  expect(visible()).toContain("ImportaçõesNenhuma");
  expect(visible()).toContain("Ainda não se analisou nada");
  await press("Extrair ou importar");
  expect(visible()).toContain("Importar ficheiro");

  const phone = {
    ...sealed(),
    status: "PARTIAL" as const,
    total: 313,
    acquired: 3,
    failed: 310,
    problems: [
      { reasonCode: "PERMISSION_DENIED", count: 309 },
      { reasonCode: null, count: 1 },
    ],
    answers: [
      { objectId: "sms", path: "content://sms" },
      { objectId: "calls", path: "content://call_log/calls" },
    ],
    copies: [{ objectId: "copy", path: "msgstore.db.crypt15" }],
    images: 2,
  };
  const counts = analysis().artifacts;
  const sms = analysis({ objectId: "sms", parser: "content", artifacts: { ...counts, messages: 1200, lostMessages: 5 } });
  imports = [phone];
  // A mais recente primeiro: a anterior do mesmo ficheiro não conta outra vez.
  jobs = [sms, { ...sms, id: "j0" }];
  await openCase("LAB_MANAGER");
  expect(visible()).toContain("1, com 3 ficheiros selados");
  expect(visible()).toMatch(/Mensagens1.?200/);
  expect(visible()).toContain("Recuperados5");
  expect(visible()).toContain("Imagens2");
  expect(visible()).toContain("ChamadasNenhuma no que já se analisou");
  await press("Analisar o que falta");
  expect(invoke).toHaveBeenCalledWith("analyse_answers", { input: { caseId: "c1" } });
  await press("Evidência");
  expect(visible()).toContain("309 itens: sem permissão para ler; 1 item: motivo desconhecido");

  jobs = [...jobs, analysis({ id: "j2", objectId: "calls", parser: "content" })];
  await openCase("LAB_MANAGER");
  await press("Abrir a cópia do WhatsApp");
  jobs = [...jobs, analysis({ id: "j3", objectId: "copy", status: "INTERRUPTED" })];
  await openCase("LAB_MANAGER");
  expect(visible()).toContain("Abrir a cópia do WhatsApp");
  jobs = [...jobs, analysis({ id: "j4", objectId: "copy" })];
  await openCase("LAB_MANAGER");
  await press("Ver conversas e resultados");
  expect(document.querySelector("[aria-current=page]")?.textContent).toBe("Artefactos e pesquisa");
  // A quem não analisa, não se diz para analisar.
  jobs = [];
  await openCase("REVIEWER");
  expect(visible()).toContain("ainda não se leram nela");

  // Enquanto corre outra coisa, nenhum botão serviria.
  activity = { kind: "ANALYSIS", percent: 5, caseId: "c1" };
  await openCase("LAB_MANAGER");
  expect(visible()).toContain("Há um trabalho a correr");
  expect(visible()).not.toContain("Analisar o que falta");
});

it("never lets a failed analysis hide what another one found", async () => {
  const none = analysis().artifacts;
  const good = analysis({ id: "j1", artifacts: { ...none, messages: 1200, lostMessages: 5 } });
  const stopped = analysis({ id: "j2", status: "INCOMPLETE", stopReason: "COPY_KEY_WRONG" });
  imports = [{ ...sealed(), acquired: 1, copies: [{ objectId: "o1", path: "msgstore.db.crypt15" }] }];
  // Com a chave errada não se leu nada: nem há zeros, nem está feito.
  jobs = [stopped];
  await openCase("LAB_MANAGER");
  expect(visible()).toContain("Ainda não se analisou nada");
  expect(visible()).toContain("Abrir a cópia do WhatsApp");
  jobs = [stopped, good];
  await openCase("LAB_MANAGER");
  expect(visible()).toMatch(/Mensagens1.?200/);
  expect(visible()).not.toContain("não leram tudo");
  // Só uma parte: conta, e diz-se.
  jobs = [{ ...good, status: "INCOMPLETE" }];
  await openCase("LAB_MANAGER");
  expect(visible()).toMatch(/Mensagens1.?200/);
  expect(visible()).toContain("não leram tudo");

  // Abrir um backup de iPhone só lê a lista dos ficheiros.
  imports = [{ ...sealed(), acquired: 1, backups: [{ objectId: "o1", path: "Manifest.db" }] }];
  jobs = [analysis()];
  await openCase("LAB_MANAGER");
  expect(visible()).toContain("Ainda não se analisou nada");
  expect(visible()).toContain("só lê a lista dos ficheiros");
  await press("Escolher o que analisar no backup");
  expect(document.querySelector("[aria-current=page]")?.textContent).toBe("Análises por ficheiro");

  imports = [{ ...sealed(), acquired: 1, voided: { by: "Ana (ana)", at: "2026-12-23T10:00:00Z", reason: "engano" } }];
  jobs = [];
  await openCase("LAB_MANAGER");
  expect(visible()).toContain("Nenhuma; 1 anulada");
});

it("puts equal events of the custody together, and keeps each one", async () => {
  const [first] = custody.events;
  if (!first) throw new Error("no event");
  const refused = { ...first, action: "EVIDENCE_ITEM_FAILED", detail: "PERMISSION_DENIED" };
  custody = {
    ...custody,
    total: 5,
    events: [
      first,
      { ...refused, seq: 2 },
      { ...refused, seq: 3 },
      { ...refused, seq: 4, actor: "rui (rui)" },
      { ...refused, seq: 5, detail: "SOURCE_CHANGED", actor: "rui (rui)" },
    ],
  };
  await openCase("REVIEWER");
  await press("Cadeia de custódia");
  const rows = [...document.querySelectorAll("main .screen:not([hidden]) tbody tr")]
    .filter((row) => row.closest("[hidden]") === null)
    .map((row) => row.querySelector("th")?.textContent);
  expect(rows).toEqual(["1", "2 a 3", "4", "5"]);
  expect(visible()).toContain("2 eventos iguais. ");
  expect([...document.querySelectorAll("td li")]).toHaveLength(2);

  // Um que falta, e o sítio onde a cadeia se parte, ficam sempre à vista.
  const late = { ...refused, occurredAt: "2027-01-09T09:30:00Z" };
  custody = {
    ...custody,
    broken: { kind: "ALTERED", seq: 6 },
    events: [first, refused, late, late, late, late].map((event, index) => ({
      ...event,
      seq: [1, 2, 3, 5, 6, 7][index] ?? 0,
    })),
  };
  await openCase("REVIEWER");
  await press("Cadeia de custódia");
  const now = [...document.querySelectorAll("main tbody tr")]
    .filter((row) => row.closest("[hidden]") === null)
    .map((row) => [row.querySelector("th")?.textContent, row.querySelector("td")?.textContent]);
  expect(now.map(([seq]) => seq)).toEqual(["1", "2 a 3", "5", "6", "7"]);
  expect(now[1]?.[1]).toMatch(/23\/12\/26.* a .*0?9\/0?1\/27/);
});

it("keeps the code of a package in sight until it is written down", async () => {
  imports = [{ ...sealed(), acquired: 1 }];
  await openCase("LAB_MANAGER");
  await press("Relatório e exportação");
  await act(async () => {
    formOf("Ver o que sai").querySelector<HTMLInputElement>("input[type=checkbox]")?.click();
    await vi.advanceTimersByTimeAsync(0);
  });
  await press("Ver o que sai");
  exportCode = "0123 4567";
  fill("Escolher a pasta e exportar", "password", "frase");
  await press("Escolher a pasta e exportar");
  const shown = () => {
    const code = [...document.querySelectorAll("output")].find((item) => item.textContent === "0123 4567");
    return code !== undefined && code.closest("[hidden]") === null;
  };
  await press("Evidência");
  expect(shown()).toBe(true);
  await press("Verificar todo o caso");
  expect(shown()).toBe(true);
  await press("Contas");
  expect(shown()).toBe(true);

  // Falhou um pacote, mas não se sabe se foi este: os eventos desde que começou já não se veem todos.
  const [first] = custody.events;
  if (!first) throw new Error("no event");
  const failed = { ...first, action: "PACKAGE_EXPORT_FAILED", detail: "CANCELLED" };
  custody = { ...custody, total: 400, events: [{ ...failed, seq: 400 }] };
  await openCase("LAB_MANAGER");
  expect(shown()).toBe(true);
  // Este é que falhou de certeza, e o código não serve para nada.
  custody = {
    ...custody,
    events: [first, { ...first, action: "PACKAGE_EXPORT_STARTED", seq: 8 }, { ...failed, seq: 9 }],
  };
  await openCase("LAB_MANAGER");
  expect(shown()).toBe(false);
});

it("never leaves the focus on a screen that was hidden", async () => {
  imports = [sealed()];
  await openCase("OPERATOR");
  await press("Extrair e importar");
  button("Ver a evidência").focus();
  await press("Ver a evidência");
  expect(document.activeElement?.tagName).toBe("MAIN");
});

it("lets a manager choose who enters and leaves a case", async () => {
  await openCase("LAB_MANAGER");
  expect(choices("Incluir membro")).toEqual(["", "2"]);
  await press("Incluir membro");
  expect(formOf("Incluir membro").textContent).toContain("Escolha uma pessoa");
  await press("Retirar membro");
  expect(calls("set_case_member")).toBe(0);

  fill("Incluir membro", "userId", "2");
  members = [...members, { id: "2", name: "rui (rui)", role: "OPERATOR", access: "ACTIVE" }];
  const [created] = custody.events;
  if (!created) throw new Error("no event");
  const added = { action: "CASE_MEMBER_ADDED", detail: "rui (rui)" };
  custody.events = [created, { ...created, ...added, seq: 2 }];
  await press("Incluir membro");
  expect(invoke).toHaveBeenCalledWith("set_case_member", {
    input: { caseId: "c1", userId: "2", member: true },
  });
  expect(document.body.textContent).toContain("Membro incluído: rui (rui)");
  expect(document.body.textContent).toContain("Não há mais ninguém");
  expect(document.activeElement?.textContent).toBe("Caso FS-2026-0001");

  // Quem se retira a si próprio deixa de ver o caso, sem que pareça um erro.
  expect(choices("Retirar membro")).toEqual(["", "1", "2"]);
  fill("Retirar membro", "userId", "1");
  cases = [];
  await press("Retirar membro");
  expect(invoke).toHaveBeenCalledWith("set_case_member", {
    input: { caseId: "c1", userId: "1", member: false },
  });
  expect(document.body.textContent).not.toContain("Caso FS-2026-0001");
  expect(document.querySelector("[role=alert]")).toBeNull();
  expect(document.activeElement?.textContent).toContain("Retirou-se do caso");
});

it("does not present a change that was made as a failure", async () => {
  await openCase("LAB_MANAGER");
  slowList = Promise.reject(new Error("offline"));
  await press("Fechar caso");
  expect(calls("close_case")).toBe(1);
  expect(document.querySelector("[role=alert]")?.textContent).toContain(
    "A mudança foi feita",
  );
  expect(document.body.textContent).not.toContain("Caso FS-2026-0001");
});

it("offers only what the state of the case allows", async () => {
  await openCase("LAB_MANAGER");
  const offered = () =>
    ["Fechar caso", "Reabrir caso", "Arquivar caso"].filter((name) =>
      [...document.querySelectorAll("button")].some(
        (item) => item.textContent === name,
      ),
    );
  const [item] = cases;
  if (!item) throw new Error("no case");
  expect(offered()).toEqual(["Fechar caso"]);
  cases = [{ ...item, status: "CLOSED" }];
  await press("Fechar caso");
  expect(invoke).toHaveBeenCalledWith("close_case", {
    input: { caseId: "c1" },
  });
  expect(offered()).toEqual(["Reabrir caso", "Arquivar caso"]);
  cases = [{ ...item, status: "ARCHIVED" }];
  await press("Arquivar caso");
  expect(calls("archive_case")).toBe(1);
  expect(offered()).toEqual(["Reabrir caso"]);
  fill("Reabrir caso", "reason", "Prova nova");
  cases = [item];
  await press("Reabrir caso");
  expect(invoke).toHaveBeenCalledWith("reopen_case", {
    input: { caseId: "c1", reason: "Prova nova" },
  });
  expect(offered()).toEqual(["Fechar caso"]);
});

it("does not offer to manage a case to other members", async () => {
  await openCase("OPERATOR");
  expect(document.body.textContent).toContain("Caso criado");
  expect(document.body.textContent).not.toContain("Gerir caso");
});

it("resets an account only after saying what is lost", async () => {
  expect(document.body.textContent).not.toContain("Só há um administrador");
  await press("Repor palavra-passe");
  expect(calls("reset_user")).toBe(0);
  expect(document.body.textContent).toContain("perde o acesso a todos");
  await press("Confirmar reposição");
  expect(invoke).toHaveBeenCalledWith("reset_user", { input: { userId: "2" } });
  expect(document.querySelector("output")?.textContent).toBe("aaaa-bbbb");
  expect(document.body.textContent).toContain("temporária de Rui");
  expect(calls("list_users")).toBe(2);
  // Enquanto esta não for copiada, outra não a pode substituir.
  expect(document.body.textContent).not.toContain("Repor palavra-passe");
  await press("Já a copiei");
  expect(document.body.textContent).toContain("Repor palavra-passe");
});

it("lets any member restore a colleague whose account was reset", async () => {
  const rui: CaseMember = {
    id: "2",
    name: "rui (rui)",
    role: "LAB_MANAGER",
    access: "NONE",
  };
  const own = members;
  members = [...own, rui];
  await openCase("REVIEWER");
  expect(document.body.textContent).toContain("ainda sem chave verificada");
  expect(document.body.textContent).not.toContain("Restaurar acesso");

  members = [...own, { ...rui, access: "RESTORABLE" }];
  await press("Abrir");
  expect(choices("Restaurar acesso")).toEqual(["", "2"]);
  await press("Restaurar acesso");
  expect(calls("restore_case_member")).toBe(0);
  fill("Restaurar acesso", "userId", "2");
  members = [...own, { ...rui, access: "ACTIVE" }];
  await press("Restaurar acesso");
  expect(invoke).toHaveBeenCalledWith("restore_case_member", {
    input: { caseId: "c1", userId: "2" },
  });
  expect(document.body.textContent).not.toContain("Restaurar acesso");
});

it("asks for a second administrator while there is only one", async () => {
  const warning = "Só há um administrador";
  users = [person("1", "ana", "ADMIN", true)];
  await press("Atualizar");
  expect(document.body.textContent).toContain(warning);
  // Uma conta desativada não o pode repor.
  const other = person("2", "noa", "ADMIN", true);
  // Nem uma que ainda não tem chave.
  for (const unable of [
    { ...other, enabled: false },
    { ...other, key: null, verification: null },
  ]) {
    users = [person("1", "ana", "ADMIN", true), unable];
    await press("Atualizar");
    expect(document.body.textContent).toContain(warning);
  }
  users = [person("1", "ana", "ADMIN", true), other];
  await press("Atualizar");
  expect(document.body.textContent).not.toContain(warning);
});

it("imports a file only after its plan is confirmed", async () => {
  await openCase("OPERATOR");
  await press("Extrair e importar");
  expect(document.body.textContent).toContain("Ainda não foi importado");
  await press("Importar ficheiro");
  expect(document.body.textContent).toContain("chat.db (1 ficheiro, 2048 bytes)");
  fill("Continuar: rever o plano", "sourceDescription", "Telemóvel");
  fill("Continuar: rever o plano", "authorizationReference", "12/B");
  await press("Continuar: rever o plano");

  // A interface identifica a escolha e o plano, e nunca indica um caminho.
  expect(invoke).toHaveBeenCalledWith("select_import_source", {
    input: { folder: false },
  });
  expect(invoke).toHaveBeenCalledWith("prepare_import", {
    input: {
      caseId: "c1",
      selectionId: "s1",
      sourceDescription: "Telemóvel",
      purpose: "",
      authorizationReference: "12/B",
      areas: [],
      temporaryPassword: false,
    },
  });
  expect(document.activeElement?.textContent).toContain("Confirme que é isto");
  for (const seen of ["/origem/chat.db", "12/B", "Não indicada", "sha256:abc"]) {
    expect(document.body.textContent).toContain(seen);
  }
  expect(calls("start_import")).toBe(0);
  await press("Confirmar e importar");
  expect(invoke).toHaveBeenCalledWith("start_import", {
    input: { caseId: "c1", planHash: "sha256:abc" },
  });
  expect(document.body.textContent).toContain("A importar");
  expect(document.body.textContent).toContain("não feche a aplicação");
  expect(document.body.textContent).not.toContain("Confirmar e importar");
});

it("shows the end of an import by itself, without taking the focus", async () => {
  activity = { kind: "IMPORT", percent: 0, caseId: "c1" };
  imports = [imported("RUNNING")];
  await openCase("OPERATOR");
  const before = calls("list_evidence");
  await wait(6000);
  // Cada comando conta como atividade: perguntar sempre impedia o bloqueio automático.
  expect(calls("list_evidence")).toBe(before);

  button("Evidência").focus();
  activity = null;
  imports = [
    imported("COMPLETED", {
      outcome: "ACQUIRED",
      evidence: {
        objectId: "o1",
        quarantined: false,
        sha256: "ab".repeat(32),
        acquiredAt: "2026-12-23T09:55:00Z",
        identity: null,
        unreadable: false,
        incident: null,
        bookmark: null,
      },
    }),
  ];
  await wait(4000);
  expect(calls("list_evidence")).toBe(before + 1);
  expect(document.body.textContent).toContain("Selada");
  expect(document.activeElement).toBe(button("Evidência"));
  await pickFile("/origem/chat.db");
  expect(document.body.textContent).toContain("ab".repeat(32));
  expect(document.body.textContent).toContain("Importar ficheiro");
});

it("never calls something sealed when it is not", async () => {
  const quarantined = {
    objectId: "o1",
    quarantined: true,
    sha256: null,
    acquiredAt: "2026-12-23T09:55:00Z",
    identity: null,
    unreadable: false,
    incident: null,
    bookmark: null,
  };
  imports = [
    imported("FAILED", {
      reasonCode: "INTEGRITY_CHECK_FAILED",
      evidence: quarantined,
    }),
    { ...imported("INTERRUPTED"), sessionId: "i2" },
    {
      ...imported("FAILED", { reasonCode: "SOURCE_CHANGED" }),
      sessionId: "i3",
    },
  ];
  await openCase("OPERATOR");
  for (const [index, said] of [
    "ficou em quarentena",
    "Interrompida antes de acabar",
    "o ficheiro mudou",
  ].entries()) {
    await pickImport(index);
    const listed = document.querySelector(".files tbody")?.textContent;
    expect(listed).toContain(said);
    await pickFile("/origem/chat.db");
    expect(document.body.textContent).not.toContain("Selada");
    // Nem se oferece verificar o que não foi selado.
    expect(document.querySelector("button[aria-label^='Verificar ']")).toBeNull();
  }
});

it("lets only the manager void an import, with a reason, and undo it", async () => {
  const done = { ...imported("COMPLETED", { outcome: "ACQUIRED" }), acquired: 1 };
  const nothing = { ...imported("FAILED"), sessionId: "i2" };
  imports = [done, nothing];
  await openCase("OPERATOR");
  expect(document.body.textContent).not.toContain("Anular a importação");

  await openCase("LAB_MANAGER");
  // Só a que tem alguma coisa selada.
  expect(document.body.textContent.match(/Anular a importação:/g)).toHaveLength(1);
  fill("Anular a importação", "reason", "Pasta errada");
  const voided = { by: "rui (rui)", at: "2026-12-23T10:00:00Z", reason: "Pasta errada" };
  imports = [{ ...done, voided }, nothing];
  await press("Anular a importação");
  expect(invoke).toHaveBeenCalledWith("void_import", {
    input: { caseId: "c1", sessionId: "i1", reason: "Pasta errada" },
  });
  const text = document.body.textContent;
  expect(text).toContain("por rui (rui)");
  expect(text).toContain("Motivo: Pasta errada");
  // O resultado original continua à vista.
  expect(text).toContain("Completa");

  imports = [done, nothing];
  await press("Desfazer a anulação");
  expect(invoke).toHaveBeenCalledWith("restore_voided_import", {
    input: { caseId: "c1", sessionId: "i1" },
  });
  expect(document.body.textContent).not.toContain("Importação anulada em");

  // O que o backend ainda recusaria não se oferece: a correr, ou interrompida e por conciliar.
  imports = [{ ...imported("RUNNING"), acquired: 1 }];
  await openCase("LAB_MANAGER");
  expect(document.body.textContent).not.toContain("Anular a importação");
  imports = [{ ...imported("INTERRUPTED"), acquired: 1 }];
  unresolved = null;
  await openCase("LAB_MANAGER");
  expect(document.body.textContent).not.toContain("Anular a importação");
  unresolved = 0;
  await openCase("LAB_MANAGER");
  expect(document.body.textContent).toContain("Anular a importação");
});

it("extracts only the chosen parts of a phone, and says what stays in it", async () => {
  await openCase("OPERATOR");
  await press("Extrair de um telefone");
  expect(document.querySelector("[role=alert]")?.textContent).toContain("Permitir depuração USB");

  phone = {
    manufacturer: "samsung",
    model: "SM-A515F",
    androidVersion: "13",
    securityPatch: "2023-08-01",
    serial: "R58",
    clockMs: 1_790_000_060_000,
    workstationClockMs: 1_790_000_000_000,
    otherUsers: 0,
    bareFolders: null,
    areas: [
      { area: "RECORDS", files: 7, sizeBytes: 0, rejected: 0, chosen: true },
      { area: "WHATSAPP", files: 5, sizeBytes: 5000, rejected: 0, chosen: true },
      { area: "MEDIA", files: 0, sizeBytes: 0, rejected: 0, chosen: true },
      { area: "OTHER", files: 0, sizeBytes: 0, rejected: 3, chosen: true },
    ],
    iphone: null,
  };
  await press("Extrair de um telefone");
  const seen = document.body.textContent;
  for (const fact of ["samsung SM-A515F", "Android 13", "R58", "diferença de 60 segundos"]) {
    expect(seen).toContain(fact);
  }
  expect(seen).not.toContain("além do principal");
  // Tudo escolhido, e o que não existe não se oferece.
  const boxes = () => [...formOf("Continuar: rever o plano").querySelectorAll<HTMLInputElement>("[type=checkbox]")];
  expect(boxes().map((box) => box.checked)).toEqual([true, true, true]);
  const tick = (index: number) =>
    act(() => {
      boxes()[index]?.click();
      return Promise.resolve();
    });
  await tick(0);
  await tick(1);
  await tick(2);
  await press("Continuar: rever o plano");
  expect(calls("prepare_import")).toBe(0);
  expect(document.body.textContent).toContain("Escolha pelo menos uma parte");
  await tick(0);
  await press("Continuar: rever o plano");
  expect(calls("prepare_import")).toBe(1);
  expect(invoke).toHaveBeenCalledWith("prepare_import", {
    input: {
      caseId: "c1",
      selectionId: "s2",
      sourceDescription: "",
      purpose: "",
      authorizationReference: "",
      areas: ["RECORDS"],
      temporaryPassword: false,
    },
  });
  const left = document.querySelector("form [role=alert]")?.textContent;
  expect(left).toContain("Escolheu deixar no telefone");
  expect(left).toContain("WhatsApp");
  expect(left).toContain("itens que não se podem ler: 3");
  expect(left).not.toContain("chamadas");
  // Só a quem pode analisar se diz que a análise vem a seguir.
  const follows = "são analisados sem ser preciso pedir";
  expect(document.body.textContent).not.toContain(follows);
  await openCase("LAB_MANAGER");
  await press("Extrair de um telefone");
  await press("Continuar: rever o plano");
  expect(document.body.textContent).toContain(follows);
});

it("shows what an extraction brought when an analysis follows it at once", async () => {
  activity = { kind: "IMPORT", percent: 90, caseId: "c1" };
  imports = [{ ...sealed(), status: "RUNNING", acquired: 0 }];
  await openCase("LAB_MANAGER");
  const lists = () => vi.mocked(invoke).mock.calls.filter(([name]) => name === "list_evidence").length;
  const before = lists();
  imports = [{ ...sealed(), status: "PARTIAL" }];
  activity = { kind: "ANALYSIS", percent: 0, caseId: "c1" };
  await wait(2000);
  expect(lists()).toBe(before + 1);
  activity = { kind: "ANALYSIS", percent: 50, caseId: "c1" };
  await wait(4000);
  expect(lists()).toBe(before + 1);
});

it("can cancel an analysis that started by itself after nothing was running", async () => {
  activity = { kind: "IMPORT", percent: 90, caseId: "c1" };
  imports = [{ ...sealed(), status: "RUNNING", acquired: 0 }];
  await openCase("LAB_MANAGER");
  imports = [{ ...sealed(), status: "PARTIAL" }];
  activity = null;
  await wait(2000);
  activity = { kind: "ANALYSIS", percent: 0, caseId: "c1" };
  jobs = [analysis({ status: "RUNNING", finishedAt: null })];
  await wait(2000);
  await press("Análises por ficheiro");
  await press("Cancelar a análise");
  expect(invoke).toHaveBeenCalledWith("cancel_job", { input: { caseId: "c1" } });
});

it("says when a phone has other users, before and in the plan", async () => {
  await openCase("OPERATOR");
  for (const [otherUsers, said] of [
    [1, "mais 1 utilizador ou perfil além"],
    [2, "mais 2 utilizadores ou perfis além"],
    [null, "não disse se tem outros utilizadores"],
  ] as const) {
    phone = {
      manufacturer: "samsung",
      model: "SM-A515F",
      androidVersion: "13",
      securityPatch: "2023-08-01",
      serial: "R58",
      clockMs: null,
      workstationClockMs: null,
      otherUsers,
      bareFolders: { count: 309, paths: ["/storage/emulated/0/Vazia/"] },
      areas: [{ area: "RECORDS", files: 7, sizeBytes: 0, rejected: 0, chosen: true }],
      iphone: null,
    };
    const warned = () =>
      [...document.querySelectorAll("form [role=alert]")].some((item) => item.textContent.includes(said));
    await press("Extrair de um telefone");
    expect(warned()).toBe(true);
    expect(document.body.textContent).toContain("309 pastas do telefone vieram sem nada");
    await press("Continuar: rever o plano");
    expect(document.body.textContent).toContain("Confirmar e importar");
    expect(warned()).toBe(true);
    await press("Cancelar");
  }
});

it("extracts the whole backup of an iPhone, and says what comes without a password", async () => {
  await openCase("OPERATOR");
  phone = {
    manufacturer: "Apple",
    model: "iPhone12,1",
    androidVersion: "",
    securityPatch: "",
    serial: "F2",
    clockMs: null,
    workstationClockMs: 1_790_000_000_000,
    otherUsers: null,
    bareFolders: null,
    areas: [],
    iphone: { iosVersion: "17.5.1", encryptsBackup: false, usedBytes: 20_000_000_000 },
  };
  await press("Extrair de um telefone");
  const seen = document.body.textContent;
  for (const fact of ["Apple iPhone12,1", "iOS 17.5.1", "deixa de fora o registo de chamadas", "pode pedir o código"]) {
    expect(seen).toContain(fact);
  }
  expect(seen).not.toContain("O que se extrai");
  expect(seen).not.toContain("além do principal");
  await press("Continuar: rever o plano");
  expect(calls("prepare_import")).toBe(1);
  expect(document.body.textContent).toContain("Um backup completo do iPhone");
  // Pôr uma palavra-passe no telefone é uma escolha, e nunca vem escolhida.
  const asked = () => invoke.mock.calls.filter(([name]) => name === "prepare_import").at(-1)?.[1];
  expect(asked()).toMatchObject({ input: { temporaryPassword: false } });

  const box = () => document.querySelector<HTMLInputElement>("form [type=checkbox]");
  for (const [round, checked] of [true, false].entries()) {
    await press("Cancelar");
    await press("Extrair de um telefone");
    expect(box()?.checked).toBe(false);
    if (checked) act(() => box()?.click());
    await press("Continuar: rever o plano");
    expect(asked()).toMatchObject({ input: { temporaryPassword: checked } });
    expect(document.body.textContent.includes("Vai pôr-se no iPhone"), String(round)).toBe(checked);
  }

  await press("Cancelar");
  phone = { ...phone, iphone: { iosVersion: "17.5.1", encryptsBackup: true, usedBytes: null } };
  await press("Extrair de um telefone");
  expect(document.querySelector("form [role=alert]")?.textContent).toContain("já tem uma palavra-passe");
  expect(box()).toBeNull();
});

it("offers to analyse what the phone answered, but not its description", async () => {
  const object = {
    objectId: "o1",
    sha256: "ab",
    acquiredAt: "2026-12-26T10:00:00Z",
    identity: null,
    unreadable: false,
    quarantined: false,
    incident: null,
    bookmark: null,
  };
  const phoneItem = (path: string) =>
    imported("COMPLETED", { path, outcome: "ACQUIRED", evidence: object }).items;
  imports = [
    {
      ...imported("COMPLETED"),
      items: [...phoneItem("content://sms"), ...phoneItem("shell://getprop")],
    },
  ];
  await openCase("LAB_MANAGER");
  const labels = () =>
    [...document.querySelectorAll("button[aria-label^=Analisar]")].map((item) =>
      item.getAttribute("aria-label"),
    );
  await pickFile("shell://getprop");
  expect(labels()).toEqual([]);
  expect(document.querySelector("button[aria-label='Verificar shell://getprop']")).not.toBeNull();
  await pickFile("content://sms");
  expect(labels()).toEqual(["Analisar content://sms"]);
  expect(document.body.textContent).toContain("Mensagens SMS (content://sms)");
});

it("offers the messages of a phone beside a list that starts with what failed", async () => {
  imports = [
    {
      ...imported("CANCELLED"),
      answers: [
        { objectId: "o5", path: "content://com.android.contacts/data" },
        { objectId: "o3", path: "content://sms" },
      ],
    },
  ];
  await openCase("OPERATOR");
  expect(document.body.textContent).not.toContain("Analisar: Contactos");
  await openCase("LAB_MANAGER");
  const first = button("Analisar: Contactos");
  // Num painel próprio, que não desce com a lista.
  expect(first.closest(".pane")?.querySelector("table")).toBeNull();
  expect(first.closest("[hidden]")).toBe(first.closest(".screen"));
  await press("Analisar: Mensagens SMS");
  expect(invoke).toHaveBeenCalledWith("start_processing", {
    input: { caseId: "c1", objectId: "o3", password: null, keyObjectId: null },
  });
});

it("puts the button that goes on before the one that gives up", async () => {
  await openCase("OPERATOR");
  await press("Importar ficheiro");
  const buttons = () => {
    const form = button("Cancelar").closest("form");
    return [...(form?.querySelectorAll("button") ?? [])].map((item) => item.textContent);
  };
  expect(buttons()).toEqual(["Continuar: rever o plano", "Cancelar"]);
  fill("Continuar: rever o plano", "sourceDescription", "Telemóvel");
  await press("Continuar: rever o plano");
  expect(buttons()).toEqual(["Confirmar e importar", "Cancelar"]);
});

it("lets go of a choice and does nothing when none is made", async () => {
  chosen = false;
  await openCase("OPERATOR");
  await press("Importar ficheiro");
  expect(document.querySelector("[name=sourceDescription]")).toBeNull();
  chosen = true;
  await press("Importar ficheiro");
  await press("Cancelar");
  expect(document.querySelector("[name=sourceDescription]")).toBeNull();
  expect(calls("prepare_import")).toBe(0);
});

it("shows what a folder cannot give before the confirmation", async () => {
  await openCase("OPERATOR");
  rejected = [
    { path: "/origem/link", reasonCode: "SOURCE_NOT_A_FILE" },
    { path: "/origem/fechada/", reasonCode: "PERMISSION_DENIED" },
  ];
  await press("Importar pasta");
  expect(invoke).toHaveBeenCalledWith("select_import_source", {
    input: { folder: true },
  });
  await press("Continuar: rever o plano");
  const alert = document.querySelector("[role=alert]")?.textContent;
  expect(alert).toContain("150 itens não vão ser importados");
  expect(alert).toContain("/origem/link: é um atalho");
  expect(alert).toContain("/origem/fechada/: sem permissão para ler");
  expect(alert).toContain("E mais 148");
});

it("shows the progress and cancels only the import of the open case", async () => {
  activity = { kind: "IMPORT", percent: 41, caseId: "c1" };
  imports = [imported("COMPLETED")];
  await openCase("OPERATOR");
  expect(document.querySelector("progress")?.value).toBe(41);
  expect(document.body.textContent).toContain("41%");
  expect(document.body.textContent).not.toContain("Cancelar a importação");

  const warning = "Não feche a aplicação antes disso";
  imports = [imported("RUNNING")];
  await press("Abrir");
  expect(document.body.textContent).not.toContain(warning);
  const backupPassword = { password: "abcd-ef01-2345-6789", state: "ON" } as const;
  imports = [{ ...imported("CANCELLING"), backupPassword }];
  await press("Cancelar a importação");
  // Cancelada, ainda falta tirá-la do telefone.
  expect(document.body.textContent).toContain(warning);
  expect(invoke).toHaveBeenCalledWith("cancel_import", {
    input: { caseId: "c1" },
  });
  expect(document.body.textContent).toContain("A cancelar");
  expect(document.body.textContent).not.toContain("Cancelar a importação");
  activity = null;
  imports = [imported("CANCELLED")];
  await wait(4000);
  expect(document.body.textContent).toContain("Cancelada");
  expect(document.body.textContent).toContain("não se chegou a tentar");
});

const sealed = (incident: IncidentView | null = null) =>
  imported("COMPLETED", {
    outcome: "ACQUIRED",
    evidence: {
      objectId: "o1",
      quarantined: false,
      sha256: "ab".repeat(32),
      acquiredAt: "2026-12-23T09:55:00Z",
      identity: null,
      unreadable: false,
      bookmark: null,
      incident,
    },
  });

const checked = (
  changes: Partial<CaseView["verifications"][0]> = {},
): CaseView["verifications"][0] => ({
  path: null,
  result: "COMPLETED",
  total: 3,
  checked: 3,
  failed: 0,
  quarantined: 0,
  verifiedBy: "Noa (noa)",
  startedAt: "2026-12-23T10:00:00Z",
  finishedAt: "2026-12-23T10:05:00Z",
  ...changes,
});

it("shows what is unanchored until someone declares where a checkpoint is", async () => {
  await openCase("EXAMINER");
  const seen = () => document.body.textContent;
  expect(seen()).toContain("1 evento por ancorar, desde");
  await press("Assinar um ponto de controlo agora");
  expect(seen()).toContain("Até ao evento 1, assinado em");
  expect(seen()).toContain("Ainda não foi declarado fora deste computador");
  // Já está assinado até ao fim.
  expect(seen()).not.toContain("Assinar um ponto de controlo agora");

  chosen = false;
  await press("Guardar em ficheiro");
  expect(seen()).not.toContain("Guardado como");
  chosen = true;
  await press("Guardar em ficheiro");
  expect(invoke).toHaveBeenCalledWith("save_checkpoint", {
    input: { caseId: "c1", checkpointId: "k1" },
  });
  expect(seen()).toContain("Guardado como checkpoint-1.json");
  // Guardar o ficheiro não é declarar que saiu daqui.
  expect(seen()).toContain("Ainda não foi declarado fora deste computador");

  const field = document.querySelector<HTMLInputElement>("[name=location]");
  if (!field) throw new Error("no location");
  field.value = "Cofre 2";
  const [checkpoint] = custody.anchoring.checkpoints;
  if (!checkpoint) throw new Error("no checkpoint");
  const anchor = { location: "Cofre 2", by: "Ana (ana)", at: "2026-12-23T11:00:00Z" };
  custody = {
    ...custody,
    total: 2,
    anchoring: { ...anchoring, checkpoints: [{ ...checkpoint, anchor }] },
  };
  await press("Declarar");
  expect(invoke).toHaveBeenCalledWith("anchor_checkpoint", {
    input: { caseId: "c1", checkpointId: "k1", location: "Cofre 2" },
  });
  expect(seen()).toContain("Ana (ana) declarou");
  expect(seen()).toContain("que o guardou em: Cofre 2");
  expect(document.querySelector("[name=location]")).toBeNull();
});

it("warns when the custody is not the one that was signed", async () => {
  custody = { ...custody, anchoring: { ...anchoring, signed: "REGRESSED" } };
  await openCase("REVIEWER");
  const alerts = () =>
    [...document.querySelectorAll("[role=alert]")].map((item) => item.textContent);
  expect(alerts()[0]).toContain("já não tem o último ponto");
  // Quem revê compara, mas não assina nem declara.
  expect(document.body.textContent).not.toContain("Assinar um ponto");
  const compare = "Comparar com um ponto de controlo guardado";
  comparison = { result: "TRUNCATED", seq: 5, total: 1, knownSigner: false };
  await press(compare);
  expect(alerts()[1]).toContain("cobre 5 eventos e a custódia só tem 1");
  expect(alerts()[2]).toContain("uma chave que o caso não conhece");
  comparison = { result: "DIFFERENT", seq: 5, total: 9, knownSigner: true };
  await press(compare);
  expect(alerts()[1]).toContain("Foi alterada ou substituída");
  comparison = { result: "MATCHES", seq: 5, total: 9, knownSigner: true };
  await press(compare);
  expect(alerts()).toHaveLength(1);
  expect(document.body.textContent).toContain("não cobre os que vieram depois");
});

it("verifies the whole case for any member and shows what it found", async () => {
  await openCase("REVIEWER");
  const seen = () => document.body.textContent;
  expect(seen()).toContain("Ainda não foi feita nenhuma verificação");
  // Sem evidência selada, não há o que verificar.
  expect(seen()).not.toContain("Verificar todo o caso");
  imports = [{ ...sealed(), acquired: 1 }];
  await press("Abrir");
  await press("Verificar todo o caso");
  expect(invoke).toHaveBeenCalledWith("verify_evidence", {
    input: { caseId: "c1", objectId: null },
  });
  expect(seen()).toContain("Há uma verificação a correr: 0%");
  expect(seen()).toContain("não feche a aplicação");
  expect(seen()).not.toContain("Verificar todo o caso");

  activity = null;
  verifying = false;
  incidents = 1;
  verifications = [checked({ failed: 1, quarantined: 2 })];
  imports = [
    {
      ...sealed({
        reasonCode: "ALTERED",
        detectedBy: "Noa (noa)",
        detectedAt: "2026-12-23T10:03:00Z",
      }),
      acquired: 1,
    },
  ];
  await wait(4000);
  expect(document.querySelector("[role=alert]")?.textContent).toContain(
    "1 objeto selado não passou",
  );
  expect(seen()).toContain("3 objetos de 3; 1 com incidente; 2 em quarentena não");
  expect(seen()).toContain("Selada, com um incidente");
  await pickFile("/origem/chat.db");
  expect(seen()).toContain("já não é o que foi selado");
});

it("verifies one object, and never shows a stopped check as complete", async () => {
  imports = [{ ...sealed(), acquired: 1 }];
  await openCase("EXAMINER");
  const seen = () => document.body.textContent;
  await pickFile("/origem/chat.db");
  await press("Verificar");
  expect(invoke).toHaveBeenCalledWith("verify_evidence", {
    input: { caseId: "c1", objectId: "o1" },
  });
  expect(document.activeElement?.textContent).toBe("Caso FS-2026-0001");
  await press("Cancelar a verificação");
  expect(invoke).toHaveBeenCalledWith("cancel_verification", {
    input: { caseId: "c1" },
  });
  activity = null;
  verifying = false;
  verifications = [
    checked({ result: "CANCELLED", checked: 0 }),
    checked({ result: "INTERRUPTED", checked: 1, startedAt: "2026-12-23T09:59:00Z" }),
    checked({ path: "/origem/chat.db", total: 1, checked: 1, startedAt: "2026-12-23T09:58:00Z" }),
  ];
  await wait(4000);
  expect(seen()).toContain("cancelada, só chegou a 0 objetos de 3.");
  expect(seen()).toContain("interrompida, só chegou a 1 objeto de 3; sem incidentes.");
  expect(seen()).toContain("1 objeto de 1; sem incidentes.");
});

it("does not offer to stop the verification of another case", async () => {
  activity = { kind: "VERIFICATION", percent: 12, caseId: "c1" };
  imports = [{ ...sealed(), acquired: 1 }];
  await openCase("OPERATOR");
  await press("Extrair e importar");
  expect(visible()).toContain("Há uma verificação a correr: 12%");
  expect(document.querySelector("footer")?.textContent).toContain("A verificar: 12%");
  expect(document.body.textContent).not.toContain("Cancelar a verificação");
  expect(document.body.textContent).not.toContain("Importar ficheiro");
});

it("shows the end of an import that ended while the case was being opened", async () => {
  imports = [imported("RUNNING")];
  invoke.mockClear();
  await openCase("OPERATOR");
  const reads = () =>
    invoke.mock.calls.filter(([command]) => command === "list_evidence").length;
  expect(reads()).toBe(2);
  // Uma vez só, e não a cada desenho.
  await wait(6000);
  expect(reads()).toBe(2);
});

it("says what an interruption left, and what could not be settled", async () => {
  const [item] = imported("PARTIAL").items;
  if (!item) throw new Error("no file");
  imports = [
    { ...imported("PARTIAL"), total: 1, acquired: 1, failed: 0 },
    {
      ...imported("FAILED"),
      sessionId: "i2",
      items: [{ ...item, outcome: "FAILED", reasonCode: "INTERRUPTED", evidence: null }],
    },
  ];
  unresolved = 2;
  await openCase("REVIEWER");
  const seen = () => document.body.textContent;
  expect(seen()).toContain("foi interrompida, mas todos os ficheiros ficaram selados");
  await pickImport(1);
  expect(seen()).toContain("pararam antes de este ficheiro ficar selado");
  expect(seen()).toContain("2 objetos do cofre estão por apurar");
  unresolved = null;
  await press("Abrir");
  expect(seen()).toContain("Não se conseguiu ver se ficou alguma coisa por apurar");
  unresolved = 0;
  await press("Abrir");
  expect(seen()).not.toContain("por apurar");
});

it("reads long lists in pages, without losing what is on the screen", async () => {
  const [file] = imported("PARTIAL").items;
  if (!file) throw new Error("no file");
  imports = [{ ...imported("PARTIAL"), total: 3, acquired: 1, failed: 2 }];
  const [event] = custody.events;
  if (!event) throw new Error("no event");
  custody = {
    events: [{ ...event, seq: 2, action: "CASE_CLOSED" }],
    broken: null,
    total: 2,
    earlier: true,
    anchoring,
  };
  // A correr, a ordem ainda muda.
  const [ended] = imports;
  if (!ended) throw new Error("no import");
  for (const status of ["RUNNING", "CANCELLING"] as const) {
    imports = [{ ...ended, status }];
    await (status === "RUNNING" ? openCase("REVIEWER") : press("Abrir"));
    expect(document.body.textContent).toContain("Faltam 2, que pode ver quando");
    expect(document.body.textContent).not.toContain("Mostrar mais");
  }
  imports = [ended];
  await press("Abrir");
  expect(document.body.textContent).toContain("1 ficheiro selado de 3; 2 com problemas");
  moreItems = [2, 3].map((name) => ({ ...file, path: `/origem/${String(name)}` }));
  await press("Mostrar mais (faltam 2)");
  expect(invoke).toHaveBeenCalledWith("list_import_items", {
    input: { caseId: "c1", sessionId: "i1", offset: 1 },
  });
  custody = { events: [event], broken: null, total: 2, earlier: false, anchoring };
  await press("Mostrar eventos anteriores");
  expect(invoke).toHaveBeenCalledWith("list_custody", {
    input: { caseId: "c1", before: 2 },
  });
  const text = document.body.textContent;
  for (const seen of ["/origem/chat.db", "/origem/2", "/origem/3", "2 eventos"]) {
    expect(text).toContain(seen);
  }
  expect(text.indexOf("Caso criado")).toBeLessThan(text.indexOf("Caso fechado"));
  expect(text).not.toContain("Mostrar mais");
  expect(text).not.toContain("Mostrar eventos anteriores");
});

it("offers imports only to who can make them, in an open case", async () => {
  await openCase("OPERATOR");
  expect(document.body.textContent).toContain("Importar ficheiro");
  role = "EXAMINER";
  await wait(2000);
  expect(document.body.textContent).not.toContain("Importar ficheiro");
  role = "OPERATOR";
  cases = cases.map((item) => ({ ...item, status: "CLOSED" }));
  await wait(2000);
  await press("Abrir");
  expect(document.body.textContent).toContain("Evidência");
  expect(document.body.textContent).not.toContain("Importar ficheiro");
});

it("never lets an older check stand for one that was not recorded", async () => {
  unrecorded = 1;
  verifications = [checked()];
  const [event] = custody.events;
  if (!event) throw new Error("no event");
  const coverage = { checked: 1, total: 1, quarantined: 0 };
  custody = {
    ...custody,
    events: [
      { ...event, action: "INTEGRITY_INCIDENT", detail: "ALTERED", objectId: "o7" },
      { ...event, seq: 2, action: "VERIFICATION_PASSED", objectId: "o8", coverage },
    ],
  };
  await openCase("REVIEWER");
  expect(document.querySelector("[role=alert]")?.textContent).toContain(
    "a última verificação não ficou registada",
  );
  expect(document.querySelector("[role=alert]")?.textContent).toContain(
    "1 objeto não estava como foi selado",
  );
  const seen = document.body.textContent;
  expect(seen).toContain("no objeto o7");
  expect(seen).toContain("só o objeto o8, 1 de 1 verificados");
});

it("does not join pages while the case is being verified", async () => {
  imports = [{ ...sealed(), acquired: 1, total: 3 }];
  activity = { kind: "VERIFICATION", percent: 1, caseId: "c1" };
  verifying = true;
  await openCase("REVIEWER");
  expect(document.body.textContent).not.toContain("Mostrar mais");
  activity = null;
  verifying = false;
  await wait(4000);
  expect(document.body.textContent).toContain("Mostrar mais");
});

it("shows what a report leaves out before asking for the password", async () => {
  const done = { ...imported("COMPLETED", { outcome: "ACQUIRED" }), acquired: 1 };
  const other = { ...done, sessionId: "i2", sourceDescription: "Pen" };
  const voided = {
    ...done,
    sessionId: "i3",
    sourceDescription: "Engano",
    voided: { by: "rui", at: "2026-12-23T10:00:00Z", reason: "x" },
  };
  imports = [done, other, voided];
  await openCase("REVIEWER");
  expect(document.body.textContent).not.toContain("Ver o que sai");

  await openCase("OPERATOR");
  const boxes = document.querySelectorAll<HTMLInputElement>("form:not(.filters) [type=checkbox]");
  expect([...boxes].map((box) => box.checked)).toEqual([true, true]);
  await act(() => {
    boxes[1]?.click();
    return Promise.resolve();
  });
  const item = (sessionId: string, sourceDescription: string) => ({
    sessionId,
    sourceDescription,
    createdAt: done.createdAt,
    total: 1,
    acquired: 1,
    marked: 3,
    markedLost: 1,
    markedFiles: 2,
  });
  exportPreview = {
    custodySeq: 7,
    marks: 4,
    included: [{ ...item("i1", "Telemóvel"), exclusion: null }],
    excluded: [
      { ...item("i2", "Pen"), exclusion: "NOT_SELECTED" },
      { ...item("i3", "Engano"), exclusion: "VOIDED" },
    ],
    unanchored: 3,
  };
  await press("Ver o que sai");
  expect(invoke).toHaveBeenCalledWith("preview_export", {
    input: { caseId: "c1", kind: "REPORT", sessionIds: ["i1"] },
  });
  expect(document.body.textContent).toContain("3 registos marcados, 1 deles recuperados, 2 ficheiros marcados");
  expect(document.body.textContent).toContain("Foi anulada");
  expect(document.body.textContent).toContain("Não foi escolhida");
  expect(calls("export_package")).toBe(0);

  // Fechar o diálogo sem escolher a pasta não é um erro nem uma exportação.
  chosen = false;
  fill("Escolher a pasta e exportar", "password", "frase");
  await press("Escolher a pasta e exportar");
  expect(invoke).toHaveBeenCalledWith("reauthenticate", {
    input: { password: "frase" },
  });
  expect(document.body.textContent).not.toContain("guardado como");

  chosen = true;
  signed = false;
  exportPdf = { file: "relatorio.pdf", sha256: "cd34" };
  fill("Escolher a pasta e exportar", "password", "frase");
  await press("Escolher a pasta e exportar");
  expect(invoke).toHaveBeenCalledWith("export_package", {
    input: { caseId: "c1", kind: "REPORT", sessionIds: ["i1"], custodySeq: 7, marks: 4, clear: false },
  });
  expect(document.body.textContent).toContain("guardado como relatorio.json");
  expect(document.body.textContent).toContain("ab12");
  expect(document.body.textContent).toContain("está em relatorio.pdf. SHA-256 do PDF: cd34");
  expect(document.body.textContent).toContain("não se conseguiu assinar");
});

/** Assinala a caixa com este texto. */
const tick = (label: string) =>
  act(() => {
    const found = [...document.querySelectorAll("label")].find((item) =>
      item.textContent.includes(label),
    );
    if (!found) throw new Error(`no label ${label}`);
    found.click();
    return Promise.resolve();
  });

const ended = (
  action: string,
  detail: string,
  objectId: string | null = null,
  fileLeft = false,
) => {
  const [created] = custody.events;
  if (!created) throw new Error("no event");
  custody = {
    ...custody,
    events: [...custody.events, { ...created, seq: 9, action, detail, objectId, fileLeft }],
  };
};

it("shows the code of a package once and says how it ended", async () => {
  imports = [{ ...imported("COMPLETED", { outcome: "ACQUIRED" }), acquired: 1 }];
  await openCase("OPERATOR");
  expect(document.body.textContent).toContain("Ver o que sai");
  expect(document.body.textContent).not.toContain("Incluir os ficheiros");
  // Não pode cancelar o pacote de outra pessoa, mas continua a poder exportar um relatório.
  exporting = true;
  await openCase("OPERATOR");
  expect(document.body.textContent).toContain("Ver o que sai");
  expect(document.body.textContent).not.toContain("Cancelar a exportação");
  exporting = false;

  await openCase("EXAMINER");
  await tick("Incluir os ficheiros");
  await press("Ver o que sai");
  expect(invoke).toHaveBeenCalledWith("preview_export", {
    input: { caseId: "c1", kind: "EVIDENCE_PACKAGE", sessionIds: ["i1"] },
  });

  // Em claro só depois de o confirmar, e voltar atrás esquece-o.
  expect(document.body.textContent).toContain("O pacote sai cifrado");
  await tick("Exportar sem cifra");
  expect(document.body.textContent).toContain("Sem cifra, quem tiver o pacote");
  await press("Voltar à escolha");
  await press("Ver o que sai");
  expect(document.body.textContent).toContain("O pacote sai cifrado");

  exportPreview = {
    ...exportPreview,
    included: [
      {
        sessionId: "i1",
        sourceDescription: "Telemóvel",
        createdAt: "2026-12-23T09:50:00Z",
        total: 1,
        acquired: 1,
        marked: 0,
        markedFiles: 0,
        markedLost: 0,
        exclusion: null,
      },
    ],
  };
  await press("Voltar à escolha");
  await press("Ver o que sai");
  exportCode = "0123 4567";
  exporting = true;
  fill("Escolher a pasta e exportar", "password", "frase");
  await press("Escolher a pasta e exportar");
  expect(invoke).toHaveBeenCalledWith("export_package", {
    input: {
      caseId: "c1",
      kind: "EVIDENCE_PACKAGE",
      sessionIds: ["i1"],
      custodySeq: 7,
      marks: 0,
      clear: false,
    },
  });
  expect(document.querySelector("output")?.textContent).toBe("0123 4567");
  // Ainda não se sabe se vai sair.
  expect(document.body.textContent).not.toContain("guardado como");
  await press("Cancelar a exportação");
  expect(invoke).toHaveBeenCalledWith("cancel_export", {
    input: { caseId: "c1" },
  });

  // Acabou sem que se chegasse a ver o trabalho a correr.
  exporting = false;
  ended("PACKAGE_EXPORTED", "pacote");
  await wait(2000);
  expect(document.body.textContent).toContain("Pacote guardado como relatorio.json");
  expect(document.querySelector("output")?.textContent).toBe("0123 4567");
  await press("Já o escrevi");
  expect(document.body.textContent).not.toContain("0123 4567");
});

it("says why a package did not leave", async () => {
  imports = [{ ...imported("COMPLETED", { outcome: "ACQUIRED" }), acquired: 1 }];
  await openCase("LAB_MANAGER");
  await tick("Incluir os ficheiros");
  await press("Ver o que sai");
  await tick("Exportar sem cifra");
  fill("Escolher a pasta e exportar", "password", "frase");
  exporting = true;
  activity = { kind: "EXPORT", percent: 30, caseId: "c1" };
  await press("Escolher a pasta e exportar");
  expect(invoke).toHaveBeenCalledWith("export_package", {
    input: expect.objectContaining({ clear: true }) as unknown,
  });
  await wait(2000);
  expect(document.body.textContent).toContain("30%");
  exporting = false;
  activity = null;
  ended("PACKAGE_EXPORT_FAILED", "ALTERED", "o1");
  await wait(2000);
  const alerts = [...document.querySelectorAll("[role=alert]")];
  const alert = alerts.map((item) => item.textContent).join();
  expect(alert).toContain("não ficou nenhum ficheiro");
  expect(alert).toContain("no objeto o1");
  expect(document.body.textContent).not.toContain("guardado como");
});

it.each([
  ["PACKAGE_EXPORT_FAILED", "apague relatorio.json à mão"],
  ["PACKAGE_EXPORT_STARTED", "não ficou registado"],
])("never hides a file that may have stayed: %s", async (action, said) => {
  imports = [{ ...imported("COMPLETED", { outcome: "ACQUIRED" }), acquired: 1 }];
  await openCase("LAB_MANAGER");
  await tick("Incluir os ficheiros");
  await press("Ver o que sai");
  fill("Escolher a pasta e exportar", "password", "frase");
  exporting = true;
  await press("Escolher a pasta e exportar");
  exporting = false;
  ended(action, "NOT_WRITTEN", null, true);
  await wait(2000);
  const alerts = [...document.querySelectorAll("[role=alert]")];
  const alert = alerts.map((item) => item.textContent).join();
  expect(alert).toContain(said);
  expect(alert).not.toContain("não ficou nenhum ficheiro");
});

const analysis = (changes: Partial<JobView> = {}): JobView => ({
  id: "j1",
  objectId: "o1",
  path: "/origem/chat.db",
  original: null,
  images: 0,
  files: 0,
  status: "COMPLETED",
  stopReason: null,
  parser: "sqlite",
  parserVersion: "0.1.0",
  moduleSha256: "cd".repeat(32),
  wal: "INCLUDED",
  journal: "NONE",
  versionsSearched: true,
  gaps: false,
  artifacts: { messages: 0, lostMessages: 0, calls: 0, lostCalls: 0, members: 0, lostMembers: 0, contacts: 0, lostContacts: 0 },
  startedBy: "Ana (ana)",
  startedAt: "2026-12-23T10:00:00Z",
  finishedAt: "2026-12-23T10:01:00Z",
  ...changes,
});

it("lets only those who may analyse start and stop an analysis", async () => {
  const first = sealed();
  const [item] = first.items;
  if (!item) throw new Error("no file");
  imports = [
    { ...first, items: [item, { ...item, path: "/origem/chat.db-wal" }] },
  ];
  await openCase("OPERATOR");
  expect(document.body.textContent).not.toContain("Analisar");
  await openCase("EXAMINER");
  const starts = () =>
    [...document.querySelectorAll("button")]
      .filter((item) => item.textContent === "Analisar")
      .map((item) => item.getAttribute("aria-label"));
  // O `-wal` vai com a sua base, e não sozinho.
  await pickFile("/origem/chat.db-wal");
  expect(starts()).toEqual([]);
  await pickFile("/origem/chat.db");
  expect(starts()).toEqual(["Analisar /origem/chat.db"]);
  activity = { kind: "ANALYSIS", percent: 40, caseId: "c1" };
  jobs = [analysis({ status: "RUNNING", finishedAt: null })];
  await press("Analisar");
  expect(invoke).toHaveBeenCalledWith("start_processing", {
    input: { caseId: "c1", objectId: "o1", password: null, keyObjectId: null },
  });
  await wait(2000);
  await press("Análises por ficheiro");
  expect(document.body.textContent).toContain("já leu 40%");
  // Os resultados só se abrem quando acaba.
  expect(document.querySelectorAll("[role=tab]")).toHaveLength(0);
  expect(calls("get_job")).toBe(0);
  await press("Cancelar a análise");
  expect(invoke).toHaveBeenCalledWith("cancel_job", { input: { caseId: "c1" } });
  activity = null;
  jobs = [analysis({ status: "INCOMPLETE", stopReason: "CANCELLED" })];
  await wait(4000);
  expect(document.body.textContent).toContain(
    "Incompleta: alguém cancelou. O que se vê aqui não é tudo.",
  );
});

it("never mixes recovered rows with the ones in the database", async () => {
  const table = {
    position: 0,
    name: "sms",
    previous: false,
    columns: ["_id", "body"],
    hiddenColumns: 0,
    live: 1,
    lost: 51,
  };
  const lost = { ...table, position: null, name: null, columns: null, live: 0, lost: 1 };
  parsed = {
    images: null,
    job: analysis({ gaps: true, journal: "UNAVAILABLE", versionsSearched: false }),
    tables: [table, lost],
    warnings: [
      { code: "WAL_INVALID_TAIL", count: 1, detail: 3, gap: false },
      { code: "BAD_CELL", count: 2, detail: 0, gap: true },
    ],
    artifacts: { messages: 0, lostMessages: 0, calls: 0, lostCalls: 0, members: 0, lostMembers: 0, contacts: 0, lostContacts: 0 },
    backup: null,
    artifactNotes: [],
  };
  jobs = [parsed.job, analysis({ id: "j2", wal: "UNAVAILABLE", status: "INTERRUPTED" })];
  const row = (changes: Partial<RowView>): RowView => ({
    id: 7,
    origin: "LIVE",
    number: "1",
    page: 2,
    offset: 40,
    truncated: false,
    version: null,
    stillLive: null,
    values: [
      { kind: "NULL", text: "", cut: false, size: 0 },
      { kind: "TEXT", text: "olá", cut: false, size: 4 },
    ],
    hiddenValues: 0,
    ...changes,
  });
  await openCase("REVIEWER");
  const seen = () => document.body.textContent;
  const alerts = () =>
    [...document.querySelectorAll("[role=alert]")].map((item) => item.textContent).join();
  const jobsOf = () => [...document.querySelectorAll<HTMLButtonElement>("[aria-label='Ficheiros analisados'] button")];
  const pick = (index: number) =>
    act(async () => {
      jobsOf()[index]?.click();
      await vi.advanceTimersByTimeAsync(0);
    });
  await press("Análises por ficheiro");
  // Sem abrir nenhuma, já se sabe quais não leram tudo.
  expect(jobsOf().map((item) => item.textContent)).toEqual([
    expect.stringContaining("Com avisos"),
    expect.stringContaining("Incompleta"),
  ]);
  await pick(1);
  expect(alerts()).toContain("a aplicação ou o serviço de evidência pararam a meio");
  expect(alerts()).toContain("Podem faltar as últimas mensagens");
  await pick(0);
  // Chegar ao fim não é ter lido tudo.
  expect(alerts()).toContain("Terminada, mas não se conseguiu ler tudo");
  expect(seen()).toContain("«-journal», que não se leu");
  expect(seen()).toContain("Volte a analisar para as procurar");
  expect(seen()).toContain("cd".repeat(32));
  expect(seen()).toContain("Não se encontraram aqui mensagens, chamadas nem contactos");
  // O que é normal num telefone não é um alarme.
  expect(alerts()).toContain("não se leu (2 vezes)");
  expect(alerts()).not.toContain("é de uma utilização anterior");
  expect(seen()).toContain("é de uma utilização anterior");

  rows = [row({})];
  const show = async (label: string) => {
    const found = document.querySelector<HTMLButtonElement>(
      `button[aria-label="${label}"]`,
    );
    await act(async () => {
      found?.click();
      await Promise.resolve();
    });
  };
  await show("sms: linhas na base");
  expect(invoke).toHaveBeenCalledWith("list_job_rows", {
    input: { caseId: "c1", jobId: "j1", table: 0, lost: false, after: 0 },
  });
  expect(seen()).toContain("olá");
  expect(seen()).toContain("(vazio)");
  expect(seen()).not.toContain("Mostrar mais");

  rows = [row({ id: 9, origin: "RECOVERED", number: "5", stillLive: false })];
  await show("sms: apagadas ou antigas");
  expect(seen()).not.toContain("Na base.");
  expect(seen()).toContain("Recuperada de espaço que a base já não usa: não se encontrou na base uma linha com este número de linha.");
  rows = [
    row({
      id: 10,
      origin: "RECOVERED",
      stillLive: true,
      truncated: true,
      version: { place: "JOURNAL", offset: 512 },
    }),
  ];
  await press("Mostrar mais (faltam 50)");
  expect(invoke).toHaveBeenCalledWith("list_job_rows", {
    input: { caseId: "c1", jobId: "j1", table: 0, lost: true, after: 9 },
  });
  expect(seen()).toContain("no ficheiro «-journal»: ainda há na base uma linha com este número");
  expect(seen()).toContain("na versão que começa no byte 512 do ficheiro «-journal»");
  expect(seen()).toContain("Falta uma parte.");
  expect(seen()).toContain("não se encontrou na base uma linha");

  rows = [row({ id: 11, origin: "RECOVERED", number: "3", stillLive: null })];
  await show("Não se sabe de que tabela: apagadas ou antigas");
  expect(invoke).toHaveBeenCalledWith("list_job_rows", {
    input: { caseId: "c1", jobId: "j1", table: null, lost: true, after: 0 },
  });
  expect(seen()).toContain("não se sabe se ainda está na base");
  expect(seen()).toContain("Valor 2");
});

const message = (changes: Partial<ArtifactView> = {}): ArtifactView => ({
  id: 1,
  kind: "MESSAGE",
  direction: "INCOMING",
  state: null,
  recentlyDeleted: false,
  number: "+258841234567",
  numberRecovered: false,
  service: null,
  timeRaw: "1700000000000",
  timeMs: 1_700_000_000_000,
  duration: null,
  text: "olá \ufffc",
  textUnreadable: false,
  cut: false,
  size: 4,
  chat: null,
  chatName: null,
  name: null,
  video: null,
  media: null,
  more: [],
  subject: null,
  recipients: null,
  textNote: null,
  names: [],
  table: "sms",
  origin: "LIVE",
  rowNumber: "1",
  page: 2,
  offset: 40,
  truncated: false,
  version: null,
  stillLive: null,
  bookmark: null,
  ...changes,
});

it("shows messages and calls, and says what it could not take from the rows", async () => {
  parsed = {
    images: null,
    job: analysis(),
    tables: [],
    warnings: [],
    artifacts: { messages: 51, lostMessages: 1, calls: 1, lostCalls: 0, members: 1, lostMembers: 0, contacts: 2, lostContacts: 0 },
    backup: null,
    artifactNotes: [
      { code: "UNKNOWN_LAYOUT", subject: "calls", count: 1 },
      { code: "COPIES_HIDDEN", subject: "", count: 12 },
    ],
  };
  jobs = [parsed.job];
  await openCase("REVIEWER");
  const seen = () => document.body.textContent;
  artifacts = [
    message({ recentlyDeleted: true }),
    message({ id: 2, direction: "OUTGOING", state: "NOT_SENT", text: null, textUnreadable: true }),
  ];
  // Entra-se já com as primeiras à vista.
  await press("Análises por ficheiro");
  const alert = [...document.querySelectorAll("[role=alert]")].map((found) => found.textContent);
  expect(alert.join()).toContain("A tabela «calls» é de uma versão que ainda não se conhece");
  expect(alert.join()).not.toContain("12 linhas");
  expect(seen()).toContain("12 linhas recuperadas são cópias");

  const show = async (label: string) => {
    const found = document.querySelector<HTMLButtonElement>(`button[aria-label="${label}"]`);
    await act(async () => {
      found?.click();
      await Promise.resolve();
    });
  };
  await show("Mensagens: na base");
  expect(invoke).toHaveBeenCalledWith("list_artifacts", {
    input: { caseId: "c1", jobId: "j1", kind: "MESSAGE", lost: false, skip: 0 },
  });
  expect(seen()).toContain("olá [anexo]");
  expect(seen()).toContain("2023-11-14 22:13:20.000 UTC");
  expect(seen()).toContain("Apagada no telefone, que ainda a guarda");
  const row = (index: number) => records()[index]?.textContent;
  // O que muda o valor vê-se logo na linha, sem a escolher.
  expect(row(0)).toContain("Apagada há pouco no telefone");
  expect(row(1)).toContain("De saída");
  expect(row(1)).toContain("o envio falhou");
  expect(row(1)).toContain("Texto por ler");
  await choose(1);
  // O que não saiu do telefone não aparece como enviado.
  expect(seen()).toContain("Mensagem: de saída: o envio falhou");
  expect(seen()).not.toContain("Enviada");
  // Um texto que não se leu não passa por vazio.
  expect(seen()).toContain("Tem um texto que não se conseguiu ler.");
  await press("Mostrar mais (faltam 49)");
  expect(invoke).toHaveBeenCalledWith("list_artifacts", {
    input: { caseId: "c1", jobId: "j1", kind: "MESSAGE", lost: false, skip: 2 },
  });

  artifacts = [
    message({
      origin: "RECOVERED",
      stillLive: false,
      timeMs: null,
      timeRaw: "77",
      numberRecovered: true,
    }),
  ];
  await show("Mensagens: apagadas ou antigas");
  expect(records()[0]?.textContent).toMatch(/Recuperada.*Número incerto/);
  expect(seen()).toContain("Recuperada de espaço que a base já não usa: não se encontrou na base");
  expect(seen()).toContain("data impossível: 77");
  expect(seen()).toContain("O número veio de uma linha apagada");
  expect(seen()).not.toContain("Na base.");

  artifacts = [
    message({ origin: "RECOVERED", truncated: true, timeMs: null, timeRaw: null, text: null, textUnreadable: true }),
  ];
  await show("Mensagens: apagadas ou antigas");
  // O que estava na parte que falta não passa por não existir.
  expect(seen()).not.toContain("sem data");
  expect(seen()).toContain("Pode ter um texto");

  artifacts = [message({ kind: "CALL", text: null, state: "MISSED", duration: 3725, number: null })];
  await show("Chamadas: na base");
  expect(seen()).toContain("Chamada: recebida: não atendida");
  expect(seen()).toContain("01:02:05");
  expect(seen()).toContain("não se sabe");

  // WhatsApp: a conversa, a pessoa e o ficheiro.
  const media: MediaView = {
    kind: "IMAGE",
    path: "Media/WhatsApp Images/a.jpg",
    name: null,
    caption: "vê isto",
    mime: "image/jpeg",
    size: null,
    recovered: false,
    state: "MISSING",
    objectId: null,
    file: null,
    confirmed: null,
  };
  const group = { chat: "120@g.us", chatName: "Família", number: null, text: null };
  artifacts = [
    message({ ...group, number: "841@s.whatsapp.net", name: "Ana", media }),
    message({
      ...group,
      id: 2,
      direction: "OUTGOING",
      media: { ...media, state: "PRESENT", file: "/caso/b.jpg", confirmed: false },
    }),
  ];
  await show("Mensagens: na base");
  expect(records()[0]?.textContent).toContain("Ficheiro em falta");
  expect(records()[1]?.textContent).toContain("Ficheiro não condiz");
  expect(seen()).toContain("841");
  expect(seen()).not.toContain("@s.whatsapp.net");
  expect(seen()).toContain("Conversa: Família (120@g.us)");
  expect(seen()).toContain("Imagem: a.jpg");
  expect(seen()).toContain("vê isto");
  expect(seen()).toContain("Em falta: não está neste caso");
  await choose(1);
  expect(seen()).toContain("o conteúdo não é o que a mensagem diz");
  expect(seen()).not.toContain("(sem texto)");
  // Quem envia para um grupo não tem um destinatário por saber.
  expect(seen()).not.toContain("não se sabe");
  // Uma MMS com vários ficheiros mostra-os todos.
  artifacts = [
    message({ subject: "Festa", text: null, media, more: [{ ...media, kind: "VIDEO", path: "x/v.3gp" }] }),
  ];
  await show("Mensagens: na base");
  expect(seen()).toContain("Assunto: Festa");
  expect(seen()).toContain("Imagem: a.jpg");
  expect(seen()).toContain("Vídeo: v.3gp");
  // O que não se encontrou não passa por não existir.
  artifacts = [message({ text: null, textNote: "UNKNOWN", recipients: "84, 85" })];
  await show("Mensagens: na base");
  expect(seen()).toContain("não se sabe se tinha texto ou ficheiros");
  expect(seen()).not.toContain("(sem texto)");
  expect(seen()).toContain("Enviada a várias pessoas: 84, 85");

  // O nome dos contactos fica junto do número, e diz-se de onde vem e se é certo.
  const known = { number: "84", name: "Ana", own: false, uncertain: false, path: "contacts2.db", elsewhere: false, more: false };
  artifacts = [
    message({
      number: "84, 1@s.whatsapp.net",
      names: [known, { number: "1@s.whatsapp.net", name: "zé", own: true, uncertain: true, path: "wa.db", elsewhere: true, more: true }],
    }),
  ];
  await show("Mensagens: na base");
  expect(seen()).toContain("84, 1");
  expect(seen()).toContain("Nos contactos (84): Ana");
  expect(seen()).toContain("Nome que deu a si próprio no WhatsApp (1): zé, num contacto apagado");
  expect(seen()).toContain("Em wa.db, e noutro ficheiro da mesma importação.");
  expect(seen()).toContain("Há mais nomes para estes números");

  const person = { kind: "CONTACT", direction: null, timeMs: null, timeRaw: null, text: null } as const;
  artifacts = [
    message({ ...person, name: "Rui", number: "85", state: "CONTACT_DELETED" }),
    message({ ...person, id: 99, name: null, number: null, chatName: "zé" }),
  ];
  await show("Contactos, por número: na base");
  expect(seen()).toContain("Rui");
  expect(seen()).toContain("apagado no telefone, que ainda o guarda");
  expect(seen()).toContain("no WhatsApp, deu a si próprio o nome «zé»");
  await choose(1);
  expect(seen()).toContain("sem número nem email");
  expect(seen()).not.toContain("sem data");

  artifacts = [message({ ...group, kind: "MEMBER", number: "841@s.whatsapp.net", state: "ADMIN", timeMs: null, timeRaw: null })];
  await show("Pessoas dos grupos: na base");
  expect(seen()).toContain("administrador");
  expect(seen()).not.toContain("sem data");

  // Um identificador não é um número, e o que não se sabe da chamada é dito.
  artifacts = [message({ ...group, kind: "CALL", number: "99@lid, 841@s.whatsapp.net", service: "WhatsApp" })];
  await show("Chamadas: na base");
  expect(seen()).toContain(
    "99 (identificador do WhatsApp, e não um número de telefone), 841",
  );
  expect(seen()).toContain("Não se sabe se teve vídeo");
});

it("shows pictures only when asked, one at a time, and says why one is missing", async () => {
  parsed = {
    images: null,
    job: analysis(),
    tables: [],
    warnings: [],
    artifacts: { messages: 5, lostMessages: 0, calls: 0, lostCalls: 0, members: 0, lostMembers: 0, contacts: 0, lostContacts: 0 },
    backup: null,
    artifactNotes: [],
  };
  jobs = [parsed.job];
  const media = (objectId: string | null, kind = "IMAGE"): MediaView => ({
    kind,
    path: "x/a.jpg",
    name: null,
    caption: null,
    mime: null,
    size: null,
    recovered: false,
    state: objectId === null ? "MISSING" : "PRESENT",
    objectId,
    file: objectId,
    confirmed: true,
  });
  artifacts = [
    message({ id: 1, media: media("o1"), more: [media("bad")] }),
    message({ id: 2, media: media(null) }),
    message({ id: 3, media: media("v1", "VIDEO") }),
  ];
  await openCase("REVIEWER");
  await press("Análises por ficheiro");
  const asked = () =>
    vi.mocked(invoke).mock.calls.filter(([command]) => command === "preview_media").map(([, args]) => args);
  // Podem ser chocantes: só a pedido.
  expect(asked()).toEqual([]);
  // O logótipo, no título, não conta.
  const pictures = () => [...document.querySelectorAll<HTMLImageElement>("section figure img")].map((image) => image.src);
  expect(pictures()).toEqual([]);
  await press("Mostrar as imagens");
  const scroll = (near: boolean) =>
    act(async () => {
      for (const report of watched.values()) report(near);
      await vi.advanceTimersByTimeAsync(0);
    });
  // Nem todas de uma vez: só as que estão perto de se ver.
  expect(watched.size).toBe(2);
  expect(asked()).toEqual([]);
  await scroll(true);
  expect(asked()).toEqual([
    { input: { caseId: "c1", objectId: "o1" } },
    { input: { caseId: "c1", objectId: "bad" } },
  ]);
  expect(pictures()).toEqual(["data:image/jpeg;base64,/9j/AAAA"]);
  expect(document.body.textContent).toContain("O original tem 4000 × 3000 pontos");
  expect(document.body.textContent).toContain("O HEIC do iPhone ainda não se mostra");
  // Ao longe, larga-se.
  await scroll(false);
  expect(pictures()).toEqual([]);
  await scroll(true);
  expect(pictures()).toHaveLength(1);
  await press("Esconder as imagens");
  expect(pictures()).toEqual([]);
});

it("shows the picture of an evidence file, only when asked", async () => {
  const file = (path: string, objectId: string, quarantined = false) => ({
    path,
    original: null,
    sizeBytes: 2048,
    outcome: "ACQUIRED" as const,
    reasonCode: null,
    evidence: {
      objectId,
      quarantined,
      sha256: "ab",
      acquiredAt: "2026-12-23T10:00:00Z",
      identity: null,
      unreadable: false,
      incident: null,
      bookmark: null,
    },
  });
  const files = [
    file("/origem/a.JPG", "o1"),
    file("/origem/b.heic", "bad"),
    file("/origem/chat.db", "o3"),
    file("/origem/c.jpg", "o4", true),
  ];
  imports = [{ ...sealed(), total: 4, acquired: 4, items: files }];
  const [first] = imports;
  if (!first) throw new Error("no import");
  const voided = { by: "Ana (ana)", at: "2026-12-23T11:00:00Z", reason: "engano" };
  imports = [first, { ...first, sessionId: "i0", sourceDescription: "Anulada", voided }];
  await openCase("REVIEWER");
  await press("Evidência");
  const place = () => document.querySelector(".detail .place");
  const choose = async (index: number) => {
    act(() => {
      document.querySelectorAll<HTMLElement>(".files tbody tr")[index]?.click();
    });
    await act(async () => {
      const shown = place();
      if (shown) watched.get(shown)?.(true);
      await vi.advanceTimersByTimeAsync(0);
    });
  };
  const offered = () => document.querySelector(".detail button[aria-pressed]:not(.source, .picture)")?.textContent;

  await choose(0);
  expect(offered()).toBe("Mostrar as imagens");
  expect(calls("preview_media")).toBe(0);
  await press("Mostrar as imagens");
  await choose(0);
  expect(document.querySelector<HTMLImageElement>(".detail figure img")?.src).toBe("data:image/jpeg;base64,/9j/AAAA");
  // Outro ficheiro não fica com a imagem do anterior.
  await choose(1);
  expect(document.querySelector(".detail figure")).toBeNull();
  expect(document.body.textContent).toContain("O HEIC do iPhone ainda não se mostra");
  // O que não é imagem, ou está em quarentena, não a oferece.
  for (const index of [2, 3]) {
    await choose(index);
    expect(offered()).toBeUndefined();
  }
  // Nem o que veio de uma importação anulada.
  act(() => {
    document.querySelectorAll<HTMLElement>(".sources .source")[1]?.click();
  });
  await choose(0);
  expect(document.querySelector(".detail h5.free")?.textContent).toBe("a.JPG");
  expect(offered()).toBeUndefined();
  expect(calls("preview_media")).toBe(2);
});

it("never leaves a picture under the name of another file, and skips those passed over", async () => {
  const file = (path: string, objectId: string, original: string | null = null) => ({
    path,
    original,
    sizeBytes: 2048,
    outcome: "ACQUIRED" as const,
    reasonCode: null,
    evidence: {
      objectId,
      quarantined: false,
      sha256: "ab",
      acquiredAt: "2026-12-23T10:00:00Z",
      identity: null,
      unreadable: false,
      incident: null,
      bookmark: null,
    },
  });
  const files = [
    file("/origem/a.jpg", "o1"),
    file("/origem/b.jpg", "slow"),
    file("/origem/c.jpg", "o3"),
    // Num backup de iPhone, só o nome que tinha no telefone diz que é uma imagem.
    file("ab/abcdef", "o4", "Media/DCIM/d.jpg"),
  ];
  imports = [{ ...sealed(), total: 4, acquired: 4, items: files }];
  await openCase("REVIEWER");
  await press("Evidência");
  const settle = () =>
    act(async () => {
      await vi.advanceTimersByTimeAsync(0);
    });
  const near = async () => {
    const place = document.querySelector(".detail .place");
    act(() => {
      if (place) watched.get(place)?.(true);
    });
    await settle();
  };
  const choose = async (index: number) => {
    act(() => {
      document.querySelectorAll<HTMLElement>(".files tbody tr")[index]?.click();
    });
    await near();
  };
  const shown = () => document.querySelector<HTMLImageElement>(".detail figure img")?.src.slice(-4);
  const asked = () =>
    invoke.mock.calls
      .filter(([command]) => command === "preview_media")
      .map(([, args]) => (args as { input: { objectId: string } }).input.objectId);

  await choose(0);
  await press("Mostrar as imagens");
  await near();
  expect(shown()).toBe("AAAA");
  await choose(1);
  // Ainda não há a do segundo, e a do primeiro já não se vê.
  expect(document.querySelector(".detail h5.free")?.textContent).toBe("b.jpg");
  expect(shown()).toBeUndefined();

  // Passa-se pelo terceiro antes de chegar a vez dele: já não se pede.
  await choose(2);
  await choose(3);
  expect(asked()).toEqual(["o1", "slow"]);
  converted();
  await settle();
  expect(asked()).toEqual(["o1", "slow", "o4"]);
  expect(document.querySelector(".detail h5.free")?.textContent).toBe("d.jpg");
  expect(shown()).toBe("AAAA");

  await press("Esconder as imagens");
  expect(shown()).toBeUndefined();
});

it("opens a video only when asked, and says when it cannot", async () => {
  parsed = {
    images: null,
    job: analysis(),
    tables: [],
    warnings: [],
    artifacts: { messages: 2, lostMessages: 0, calls: 0, lostCalls: 0, members: 0, lostMembers: 0, contacts: 0, lostContacts: 0 },
    backup: null,
    artifactNotes: [],
  };
  jobs = [parsed.job];
  const media = (objectId: string, kind: string): MediaView => ({
    kind,
    path: "x/a",
    name: null,
    caption: null,
    mime: null,
    size: null,
    recovered: false,
    state: "PRESENT",
    objectId,
    file: objectId,
    confirmed: true,
  });
  artifacts = [
    message({ id: 1, media: media("v1", "VIDEO") }),
    message({ id: 2, media: media("a1", "AUDIO") }),
    message({ id: 3, media: media("d1", "DOCUMENT") }),
  ];
  await openCase("REVIEWER");
  await press("Análises por ficheiro");
  const asked = () => vi.mocked(invoke).mock.calls.filter(([command]) => command === "open_media");
  const player = () => document.querySelector("video");
  expect(document.body.textContent).toContain("é menos seguro");
  expect([asked().length, player()]).toEqual([0, null]);

  await press("Abrir o vídeo");
  expect(asked()).toHaveLength(1);
  expect(player()?.getAttribute("src")).toBe("forensight-media://localhost/c1.v1.mp4");
  // Guardar é exportar: o menu de quem toca não o pode fazer.
  expect(player()?.getAttribute("controlslist")).toBe("nodownload");
  expect(player()?.dispatchEvent(new MouseEvent("contextmenu", { bubbles: true, cancelable: true }))).toBe(false);
  // Sem imagem, di-lo: pode ser este computador que não a mostra.
  expect(document.body.textContent).not.toContain("Só se ouve o som");
  await act(async () => {
    player()?.dispatchEvent(new Event("loadedmetadata"));
    await Promise.resolve();
  });
  expect(document.body.textContent).toContain("Só se ouve o som");
  // Num ecrã escondido não toca, nem que só comece depois de se sair dele.
  await press("Análises por ficheiro");
  const pause = vi.spyOn(HTMLMediaElement.prototype, "pause").mockReturnValue();
  const play = () =>
    act(async () => {
      player()?.dispatchEvent(new Event("play"));
      await Promise.resolve();
    });
  await play();
  expect(pause).not.toHaveBeenCalled();
  await press("Contas");
  expect(pause).toHaveBeenCalledTimes(1);
  await play();
  expect(pause).toHaveBeenCalledTimes(2);
  // Nem com o painel dele fechado, nem noutro separador.
  await press("Análises por ficheiro");
  await pressHere("Esconder: Pormenor do registo");
  expect(pause).toHaveBeenCalledTimes(3);
  await pressHere("Mostrar: Pormenor do registo");
  pause.mockRestore();
  await press("Fechar");
  expect(player()).toBeNull();
  // Noutro separador não há registo nenhum ao lado: o vídeo fecha-se.
  await press("Abrir o vídeo");
  await press("Tabelas em bruto");
  expect(player()).toBeNull();
  await press("Artefactos");

  // O computador não tem como o tocar.
  await press("Abrir o vídeo");
  await act(async () => {
    player()?.dispatchEvent(new Event("error"));
    await Promise.resolve();
  });
  expect(player()).toBeNull();
  expect(document.body.textContent).toContain("não consegue tocar este ficheiro");

  await choose(1);
  await press("Abrir o áudio");
  expect(player()).toBeNull();
  expect(document.body.textContent).toContain("não é um vídeo nem um áudio");
});

it("shows a conversation in order, with the deleted ones apart", async () => {
  parsed = {
    images: null,
    job: analysis({ artifacts: { ...analysis().artifacts, messages: 3, lostMessages: 1, calls: 1 } }),
    tables: [],
    warnings: [],
    artifacts: { messages: 3, lostMessages: 1, calls: 1, lostCalls: 0, members: 0, lostMembers: 0, contacts: 0, lostContacts: 0 },
    backup: null,
    artifactNotes: [],
  };
  jobs = [parsed.job];
  const one: ConversationView = {
    key: "=+258841234567",
    address: "+258841234567",
    uncertain: false,
    name: "Ana",
    people: ["841234567"],
    names: [{ number: "+258841234567", name: "Ana Sitoe", own: false, uncertain: false, path: "contacts2.db", elsewhere: false, more: false }],
    peopleTotal: 7,
    messages: 3,
    calls: 1,
    lostMessages: 1,
    lostCalls: 0,
    firstMs: 1_700_000_000_000,
    lastMs: 1_700_000_060_000,
  };
  conversations = [
    one,
    { ...one, key: "#7", address: null, name: null, people: ["84", "85"], peopleTotal: 2 },
    { ...one, key: "?85", address: "85", uncertain: true, name: null, people: [], peopleTotal: 0 },
    { ...one, key: null, uncertain: true, address: null, name: null, names: [], people: [], peopleTotal: 0, firstMs: null },
  ];
  await openCase("REVIEWER");
  const seen = () => document.body.textContent;
  await press("Conversas");
  expect(invoke).toHaveBeenCalledWith("list_conversations", { input: { caseId: "c1", jobId: "j1", skip: 0 } });
  const row = (index: number) =>
    document.querySelectorAll('ul[aria-label="Conversas"] > li')[index]?.textContent;
  expect(row(0)).toContain("Ana SitoeAna (+258841234567)Números: 841234567 e mais 6");
  expect(row(0)).toContain("3 mensagens e 1 chamada1 mensagem recuperadas");
  // O número que o Android dá à conversa não se mostra.
  expect(row(1)).toContain("84, 85");
  expect(row(1)).toContain("um destes números pode ser o deste telefone");
  expect(seen()).not.toContain("#7");
  expect(row(2)).toContain("85: não se sabe se a dois ou num grupo");
  expect(row(3)).toMatch(/^Sem número nem conversa que se saiba ao certo/);

  const open = async (label: string) => {
    await act(async () => {
      document.querySelector<HTMLButtonElement>(`button[aria-label^="${label}"]`)?.click();
      await Promise.resolve();
    });
  };
  artifacts = [
    message({ id: 2, text: null, kind: "CALL", direction: "OUTGOING", duration: 61, service: "FaceTime" }),
    message({ id: 3, text: "ao grupo", direction: "OUTGOING", number: null, chat: "1@g.us" }),
    message({ id: 1, text: "primeira" }),
  ];
  await open("Ana (+258841234567): na base");
  expect(invoke).toHaveBeenCalledWith("get_conversation", {
    input: { caseId: "c1", jobId: "j1", key: "=+258841234567", lost: false, skip: 0 },
  });
  const items = () => [...document.querySelectorAll(".talk li:not(.day)")].map((item) => item.textContent);
  // De onde vem o nome diz-se ao abrir.
  expect(seen()).toContain("Nos contactos (+258841234567): Ana Sitoe");
  // Lê-se de cima para baixo, da mais antiga para a mais recente.
  expect(items()[0]).toContain("Mensagem: recebida");
  expect(items()[0]).toContain("primeira");
  // Para um grupo não falta ninguém.
  expect(items()[1]).toContain("ao grupo");
  expect(items()[1]).not.toContain("Para:");
  expect(items()[2]).toContain("Chamada: feita");
  expect(items()[2]).toContain("00:01:01");
  expect(items()[2]).toContain("Com: +258841234567");
  expect(items()[2]).toContain("FaceTime");
  const focused = () => document.activeElement?.textContent;
  expect(focused()).toBe("Ana (+258841234567): na base");
  // A mesma outra vez também leva lá.
  document.querySelector<HTMLButtonElement>("button")?.focus();
  expect(focused()).not.toContain("Ana");
  await open("Ana (+258841234567): na base");
  expect(focused()).toBe("Ana (+258841234567): na base");
  await press("Mostrar anteriores (faltam 1)");
  expect(invoke).toHaveBeenCalledWith("get_conversation", {
    input: { caseId: "c1", jobId: "j1", key: "=+258841234567", lost: false, skip: 3 },
  });

  // A de um telefone que pode ser falsa diz-se logo, sem abrir nada.
  artifacts = [message({ page: 0, truncated: true }), message({ page: 3, truncated: true })];
  await open("Ana (+258841234567): na base");
  expect(items().map((item) => item.includes("Pode ser falsa"))).toEqual([false, true]);

  artifacts = [message({ origin: "RECOVERED", stillLive: false, text: "apagada" })];
  await open("Ana (+258841234567): apagadas ou antigas");
  expect(items()).toHaveLength(1);
  expect(items()[0]).toContain("Recuperada");
  expect(seen()).toContain("Recuperada de espaço que a base já não usa");
  expect(seen()).toContain("Podem ter erros: confirme cada uma");

  await press("Mostrar mais (faltam 1)");
  expect(invoke).toHaveBeenCalledWith("list_conversations", {
    input: { caseId: "c1", jobId: "j1", skip: 4 },
  });
  // Uma análise antiga não as juntava: di-lo aqui e lá.
  parsed = { ...parsed, artifactNotes: [{ code: "NO_CONVERSATIONS", subject: "", count: 1 }] };
  await openCase("REVIEWER");
  await press("Conversas");
  expect(visible()).toContain("não juntava as mensagens em conversas");
  expect(document.querySelector('ul[aria-label="Conversas"]')).toBeNull();
  await press("Análises por ficheiro");
  expect(visible()).toContain("não juntava as mensagens em conversas");
  expect(visible()).not.toContain("Ver as conversas");
});

it("searches the whole case and says when, from where and what it left out", async () => {
  jobs = [analysis()];
  imports = [sealed()];
  const found = (changes: Partial<ArtifactView>, second = false): FoundView => ({
    type: "RECORD",
    path: "/origem/mmssms.db",
    application: "ANDROID",
    timePrecision: second ? "SECOND" : "MILLISECOND",
    artifact: message(changes),
  });
  searched = {
    total: 3,
    lostTotal: 1,
    undated: 2,
    unread: 4,
    anonymous: 5,
    partial: ["/origem/msgstore.db"],
    gaps: ["/origem/outra.db"],
    repeated: 1,
    files: null,
    revision: null,
    found: [found({ id: 1 }), found({ id: 2, kind: "CALL", duration: 61, text: null }, true)],
  };
  await openCase("REVIEWER");
  const seen = () => document.body.textContent;
  expect(calls("search_artifacts")).toBe(0);
  await press("Artefactos e pesquisa");
  // A cronologia aparece sem ser pedida, e sem tirar o foco a quem chega.
  expect(calls("search_artifacts")).toBe(1);
  expect(visible()).toContain("Na base: 3");
  expect(document.activeElement?.textContent).not.toBe("Na base: 3");
  fill("Procurar", "from", "2023-11-15");
  fill("Procurar", "to", "2023-11-14");
  await press("Procurar");
  expect(seen()).toContain("O primeiro dia é depois do último");
  expect(calls("search_artifacts")).toBe(1);
  fill("Procurar", "to", "2023-11-15");
  fill("Procurar", "text", "olá");
  // Uma data a meio não é o mesmo que nenhuma.
  const from = formOf("Procurar").querySelector("[name=from]");
  if (!from) throw new Error("no date");
  const validity = vi.spyOn(from as HTMLInputElement, "validity", "get");
  validity.mockReturnValue({ badInput: true } as ValidityState);
  await press("Procurar");
  expect(seen()).toContain("está incompleta ou não existe");
  expect(calls("search_artifacts")).toBe(1);
  validity.mockRestore();
  await press("Procurar");
  const input = {
    caseId: "c1",
    text: "olá",
    person: "",
    fromMs: new Date(2023, 10, 15).getTime(),
    untilMs: new Date(2023, 10, 16).getTime(),
    application: null,
    sessionId: null,
    kind: null,
    lost: false,
    marked: false,
    skip: 0,
  };
  expect(invoke).toHaveBeenCalledWith("search_artifacts", { input });
  expect(document.activeElement?.textContent).toBe("Na base: 3");
  expect(seen()).toContain("Telefone Android: /origem/mmssms.db");
  expect(seen()).toContain("Na base: 1700000000000 (a base conta frações do segundo)");
  await choose(1);
  expect(seen()).toContain("Na base: 1700000000000 (a base conta segundos)");
  expect(seen()).toContain("Chamada: recebida");
  expect(seen()).toContain("00:01:01");
  expect(seen()).toContain("O desvio do relógio do telefone é desconhecido");
  expect(seen()).toContain("/origem/msgstore.db");
  expect(seen()).toContain("4 sem as palavras que procurou");
  expect(seen()).toContain("2 sem data ficaram de fora");
  expect(seen()).toContain("1 análise ficou de fora");
  expect(seen()).toContain("5 ficaram de fora porque não se sabe ao certo de quem são");
  expect(seen()).toContain("/origem/outra.db");
  expect(seen()).toContain("Mensagens e chamadas, com «olá», desde 15/11/2023, até 15/11/2023");
  // O que se escreveu fica, para se mudar só uma parte.
  expect(formOf("Procurar").querySelector<HTMLInputElement>("[name=text]")?.value).toBe("olá");

  searched = { ...searched, found: [found({ id: 3 })] };
  await press("Mostrar mais (faltam 1)");
  expect(invoke).toHaveBeenCalledWith("search_artifacts", { input: { ...input, skip: 2 } });
  expect(records()).toHaveLength(3);

  searched = { ...searched, found: [found({ id: 4, origin: "RECOVERED", stillLive: false })] };
  await press("Ver as apagadas ou antigas (1)");
  expect(invoke).toHaveBeenCalledWith("search_artifacts", { input: { ...input, lost: true } });
  expect(document.activeElement?.textContent).toBe("Apagadas ou antigas: 1");
  expect(seen()).toContain("Podem ter erros: confirme cada uma");
  expect(records()).toHaveLength(1);

  // Uma página de outros resultados não se junta a estes.
  searched = { ...searched, total: 60 };
  await press("Ver as que estão na base (3)");
  searched = { ...searched, total: 61 };
  await press("Mostrar mais (faltam 59)");
  expect(seen()).toContain("Procure outra vez");
});

it("marks what is found, with a note, and only for those who may", async () => {
  jobs = [analysis()];
  const mark = { note: "antiga", by: "Rui (rui)", at: "2026-12-26T09:00:00Z" };
  const one = { type: "RECORD", path: "/a.db", application: null, timePrecision: null } as const;
  searched = { ...nothing, total: 1, found: [{ ...one, artifact: message({ bookmark: mark }) }] };
  await openCase("REVIEWER");
  await press("Artefactos e pesquisa");
  const seen = () => document.body.textContent;
  expect(seen()).toContain("Marcado. antiga");
  expect(seen()).not.toContain("Mudar a nota");

  await openCase("EXAMINER");
  fill("Procurar", "text", "x");
  await press("Artefactos e pesquisa");
  await press("Marcados");
  expect(seen()).toContain("Só os marcados, com «x»");
  await press("Mudar a nota");
  expect(formOf("Guardar").querySelector("input")?.value).toBe("antiga");
  fill("Guardar", "note", "nova");
  await press("Guardar");
  expect(invoke).toHaveBeenCalledWith("bookmark", {
    input: { caseId: "c1", artifactId: 1, marked: true, note: "nova" },
  });
  expect(seen()).toContain("Marcado. nova");
  expect(seen()).toContain("Por Ana (ana)");

  // Cada um com o seu tipo, e a lista começa de novo se as marcas mudarem.
  searched = {
    ...nothing,
    total: 5,
    found: [
      { ...one, artifact: message({ bookmark: mark }) },
      { ...one, artifact: message({ id: 2, kind: "CONTACT", chatName: "Aninha", text: null }) },
      { ...one, artifact: message({ id: 3, kind: "MEMBER", chatName: "Obra", state: "ADMIN" }) },
    ],
  };
  await press("Procurar");
  const rows = records().map((row) => row.textContent);
  const names = records().map((row) => row.querySelector("[role=img]")?.getAttribute("aria-label"));
  expect(names).toEqual(["Mensagem", "Contacto", "Pessoa de um grupo"]);
  expect(rows[1]).toContain("Aninha");
  expect(rows[1]).toContain("Contacto");
  expect(rows[2]).toContain("Obra");
  expect(rows[2]).toContain("administrador");
  expect(records()[0]?.querySelector("[aria-label=Marcados]")).not.toBeNull();
  const asked = () =>
    vi.mocked(invoke).mock.calls.filter(([command]) => command === "search_artifacts").at(-1)?.[1];
  // Mudar só a nota não muda a lista.
  await press("Mudar a nota");
  await press("Guardar");
  await press("Mostrar mais (faltam 2)");
  expect(asked()).toMatchObject({ input: { skip: 3 } });
  await press("Procurar");
  await press("Tirar a marca");
  expect(records()[0]?.querySelector("[aria-label=Marcados]")).toBeNull();
  expect(seen()).toContain("Sem marca.");
  await press("Mostrar mais (faltam 2)");
  expect(asked()).toMatchObject({ input: { marked: true, skip: 0 } });
  expect(seen()).toContain("a lista voltou ao princípio");
  await press("Mostrar mais (faltam 2)");
  expect(asked()).toMatchObject({ input: { skip: 3 } });
});

/** O que se pediu na última pesquisa. */
const lastSearch = () =>
  invoke.mock.calls.filter(([command]) => command === "search_artifacts").at(-1)?.[1];
const pressIn = (group: string, name: string) =>
  act(async () => {
    [...document.querySelectorAll<HTMLButtonElement>(`[role=group][aria-label="${group}"] button`)]
      .filter((item) => item.textContent.startsWith(name))
      .at(name.startsWith("Mensagens") ? 0 : -1)
      ?.click();
    await vi.advanceTimersByTimeAsync(0);
  });
const found = (changes: Partial<ArtifactView>): FoundView & { type: "RECORD" } => ({
  type: "RECORD",
  path: "/a.db",
  application: "WHATSAPP",
  timePrecision: null,
  artifact: message(changes),
});

it("keeps the filters when a category is chosen, and never mixes what was recovered", async () => {
  jobs = [
    analysis({ artifacts: { ...analysis().artifacts, messages: 7, calls: 2, lostCalls: 3, members: 4 } }),
    // Do mesmo ficheiro só conta uma análise, como no resumo.
    analysis({ id: "j0", artifacts: { ...analysis().artifacts, messages: 5 } }),
  ];
  searched = { ...nothing, total: 1, lostTotal: 3, found: [found({ id: 1 })] };
  await openCase("REVIEWER");
  await press("Artefactos e pesquisa");
  const side = () => document.querySelector("[role=group][aria-label=Categorias]")?.textContent;
  expect(side()).toContain("Na baseMensagens e chamadas9Mensagens7Chamadas2Contactos, por número0Pessoas dos grupos4");
  expect(side()).toContain("Recuperado (apagado ou antigo)Mensagens e chamadas3Mensagens0Chamadas3");
  fill("Procurar", "text", "olá");
  // O último «Chamadas» é o do recuperado.
  await pressIn("Categorias", "Chamadas");
  expect(lastSearch()).toMatchObject({ input: { text: "olá", kind: "CALL", lost: true, marked: false, skip: 0 } });
  expect(visible()).toContain("Apagadas ou antigas: 3");
  const chosen = document.querySelectorAll("[aria-label=Categorias] [aria-current=true]");
  expect([...chosen].map((item) => item.textContent)).toEqual(["Chamadas3"]);
  // Procurar outra vez fica na mesma categoria, e limpar tira só os filtros.
  await press("Procurar");
  expect(lastSearch()).toMatchObject({ input: { text: "olá", kind: "CALL", lost: true } });
  await press("Limpar filtros");
  expect(lastSearch()).toMatchObject({ input: { text: "", kind: "CALL", lost: true } });
  expect(formOf("Procurar").querySelector<HTMLInputElement>("[name=text]")?.value).toBe("");
});

it("answers what is asked in the header once, and after a search that is still running", async () => {
  jobs = [analysis()];
  searched = { ...nothing, total: 1, found: [found({ id: 1 })] };
  await openCase("REVIEWER");
  const ask = (words: string) =>
    act(async () => {
      const field = document.querySelector<HTMLInputElement>("[name=find]");
      if (!field) throw new Error("no search");
      field.value = words;
      field.form?.requestSubmit();
      await vi.advanceTimersByTimeAsync(0);
    });
  await ask("Ana");
  expect(document.querySelector("[aria-current=page]")?.textContent).toBe("Artefactos e pesquisa");
  // Só o que se pediu, sem a cronologia antes.
  expect(calls("search_artifacts")).toBe(1);
  expect(lastSearch()).toMatchObject({ input: { text: "Ana", kind: null, lost: false } });
  expect(formOf("Procurar").querySelector<HTMLInputElement>("[name=text]")?.value).toBe("Ana");
  await press("Evidência");
  await press("Artefactos e pesquisa");
  expect(calls("search_artifacts")).toBe(1);
  await ask("Ana");
  expect(calls("search_artifacts")).toBe(2);

  // O ecrã volta a montar-se: o pedido antigo não se repete, e vê-se a cronologia.
  await openCase("REVIEWER");
  await press("Artefactos e pesquisa");
  expect(calls("search_artifacts")).toBe(3);
  expect(lastSearch()).toMatchObject({ input: { text: "" } });

  // Com uma a meio, o pedido espera por ela.
  const real = invoke.getMockImplementation();
  let finish: (view: SearchView) => void = () => undefined;
  invoke.mockImplementation((command, args) =>
    command === "search_artifacts"
      ? new Promise((resolve) => {
          finish = resolve;
        })
      : (real?.(command, args) ?? Promise.resolve(null)),
  );
  await press("Procurar");
  await ask("Rui");
  expect(calls("search_artifacts")).toBe(4);
  await act(async () => {
    finish(searched);
    await vi.advanceTimersByTimeAsync(0);
  });
  expect(calls("search_artifacts")).toBe(5);
  expect(lastSearch()).toMatchObject({ input: { text: "Rui" } });
});

it("moves between records with the arrows and shows all about the chosen one", async () => {
  jobs = [analysis()];
  const day = 86_400_000;
  const at = 1_700_000_000_000;
  searched = {
    ...nothing,
    total: 3,
    found: [
      found({ id: 1, text: "um", timeMs: at }),
      found({ id: 2, text: "dois", timeMs: at - day, origin: "RECOVERED" }),
      found({ id: 3, text: "três", timeMs: null, timeRaw: null }),
    ],
  };
  await openCase("EXAMINER");
  await press("Artefactos e pesquisa");
  expect(document.querySelectorAll("tr.day")).toHaveLength(3);
  const state = () => records().map((row) => [row.getAttribute("aria-selected"), row.tabIndex]);
  // Um só entra na ordem do Tab.
  expect(state()).toEqual([["true", 0], ["false", -1], ["false", -1]]);
  const key = (name: string) =>
    act(async () => {
      document.activeElement?.dispatchEvent(new KeyboardEvent("keydown", { key: name, bubbles: true }));
      await Promise.resolve();
    });
  act(() => {
    records()[0]?.focus();
  });
  await key("ArrowDown");
  expect(document.activeElement).toBe(records()[1]);
  expect(state()).toEqual([["false", -1], ["true", 0], ["false", -1]]);
  const detail = () => document.querySelector("[role=group][aria-label='Pormenor do registo'] .inspector")?.textContent;
  expect(detail()).toContain("dois");
  expect(detail()).toContain("Recuperada de espaço");
  await key("End");
  expect(detail()).toContain("sem data");
  await key("Home");
  expect(detail()).toContain("um");

  // Uma nota a meio espera por quem a escreve, e não prende as setas.
  await press("Marcar");
  const note = formOf("Guardar").querySelector("input");
  act(() => {
    if (!note) throw new Error("no note");
    note.value = "a meio";
    note.dispatchEvent(new Event("input", { bubbles: true }));
  });
  await choose(1);
  expect(document.querySelector("[name=note]")).toBeNull();
  act(() => {
    records()[1]?.focus();
  });
  await key("ArrowUp");
  expect(document.querySelector<HTMLInputElement>("[name=note]")?.value).toBe("a meio");
  expect(document.activeElement).toBe(records()[0]);
  await press("Cancelar");
  await choose(1);
  await choose(0);
  expect(document.querySelector("[name=note]")).toBeNull();
});

it("shows the conversations of the analysis that has more, and never those of another", async () => {
  const counts = analysis().artifacts;
  jobs = [
    analysis({ id: "j3", path: "/vazia.db" }),
    analysis({ id: "j2", path: "/pouca.db", artifacts: { ...counts, calls: 1 } }),
    analysis({ id: "j1", path: "/muita.db", artifacts: { ...counts, messages: 9 } }),
  ];
  parsed = { images: null, job: analysis(), tables: [], warnings: [], artifacts: counts, backup: null, artifactNotes: [] };
  conversations = [];
  await openCase("REVIEWER");
  await press("Conversas");
  const select = [...document.querySelectorAll("select")].find((item) => item.closest("[hidden]") === null);
  if (!select) throw new Error("no choice");
  expect([...select.options].map(({ value }) => value)).toEqual(["j2", "j1"]);
  expect(select.value).toBe("j1");
  expect(calls("list_conversations")).toBe(1);
  await act(async () => {
    select.value = "j2";
    select.dispatchEvent(new Event("change", { bubbles: true }));
    await vi.advanceTimersByTimeAsync(0);
  });
  expect(invoke).toHaveBeenLastCalledWith("get_app_status");
  expect(invoke).toHaveBeenCalledWith("list_conversations", { input: { caseId: "c1", jobId: "j2", skip: 0 } });

  jobs = [];
  await openCase("REVIEWER");
  await press("Conversas");
  expect(visible()).toContain("Ainda não há mensagens nem chamadas analisadas");
  await press("Imagens");
  expect(visible()).toContain("Ainda não se leu a data, o local e a câmara");
  await press("Artefactos e pesquisa");
  expect(visible()).toContain("Ainda não há mensagens, chamadas nem contactos para procurar");
});

it("compares two copies without promising that what is missing was deleted", async () => {
  parsed = {
    images: null,
    job: analysis(),
    tables: [],
    warnings: [],
    artifacts: { messages: 2, lostMessages: 0, calls: 0, lostCalls: 0, members: 0, lostMembers: 0, contacts: 0, lostContacts: 0 },
    backup: null,
    artifactNotes: [],
  };
  const other = analysis({ id: "j2", path: "/recente/chat.db" });
  jobs = [
    parsed.job,
    other,
    analysis({ id: "j3", status: "RUNNING" }),
    analysis({ id: "j4", parser: "plist" }),
  ];
  await openCase("REVIEWER");
  await press("Análises por ficheiro");
  await press("Comparar");
  const options = (name: string) =>
    [...document.querySelectorAll<HTMLOptionElement>(`select[name=${name}] option`)].map(
      ({ value }) => value,
    );
  expect(options("other")).toEqual(["", "j2"]);
  // Só o que esta cópia tem.
  expect(options("kind")).toEqual(["", "MESSAGE"]);
  await press("Comparar com outra cópia");
  expect(document.body.textContent).toContain("Escolha a outra cópia e o que comparar.");

  const choose = (name: string, value: string) => {
    const select = document.querySelector<HTMLSelectElement>(`select[name=${name}]`);
    if (!select) throw new Error(`no ${name}`);
    select.value = value;
  };
  const compare = async (found: Partial<ComparisonView>) => {
    copies = {
      total: 51,
      otherTotal: 9,
      otherRead: true,
      readdressedTotal: 0,
      readdressed: [],
      artifacts: [message()],
      ...found,
    };
    choose("other", "j2");
    choose("kind", "MESSAGE");
    await press("Comparar com outra cópia");
  };
  const input = { caseId: "c1", jobId: "j1", otherJobId: "j2", kind: "MESSAGE" };
  await compare({});
  expect(invoke).toHaveBeenCalledWith("compare_artifacts", { input: { ...input, skip: 0 } });
  const seen = () => document.body.textContent;
  expect(seen()).toContain("Mensagens desta cópia sem igual na base de «/recente/chat.db");
  expect(seen()).toContain("Podem ter sido apagadas ou alteradas, ou nunca ter chegado");
  expect(document.querySelector("[role=alert]")).toBeNull();
  await press("Mostrar mais (faltam 50)");
  expect(invoke).toHaveBeenCalledWith("compare_artifacts", { input: { ...input, skip: 1 } });

  await compare({ otherRead: false, otherTotal: 0, readdressedTotal: 1, readdressed: [1] });
  const alerts = [...document.querySelectorAll("[role=alert]")].map((found) => found.textContent);
  expect(alerts.join()).toContain("O que aqui parece faltar pode estar lá");
  expect(alerts.join()).toContain("A outra cópia não tem nenhuma na base");
  expect(alerts.join()).toContain("esta pode ser a mesma, e não ter sido apagada");
  expect(seen()).toContain("Há uma parecida na outra cópia");
});

it("shows the temporary password of a backup, and warns when it may still be in the phone", async () => {
  const first = { ...sealed(), backups: [{ objectId: "o9", path: "iphone://1/Manifest.db" }] };
  const password = "abcd-ef01-2345-6789";
  for (const state of ["OFF", "MAYBE_ON"] as const) {
    imports = [{ ...first, backupPassword: { password, state } }];
    await openCase("EXAMINER");
    expect(document.body.textContent).toContain(password);
    expect(document.body.textContent.includes("pode ter ficado no iPhone")).toBe(state === "MAYBE_ON");
    // Já está no caso: não se pede.
    expect(document.querySelector("[name=password]")).toBeNull();
  }
  await press("Abrir o backup");
  expect(invoke).toHaveBeenCalledWith("start_processing", {
    input: { caseId: "c1", objectId: "o9", password: null, keyObjectId: null },
  });
});

it("removes a password left in the iPhone, for those who may extract", async () => {
  const button = "Tirar a palavra-passe agora";
  const left = { password: "abcd-ef01-2345-6789", state: "MAYBE_ON" } as const;
  imports = [{ ...sealed(), backupPassword: left }];
  await openCase("EXAMINER");
  expect(document.body.textContent).not.toContain(button);
  await openCase("OPERATOR");
  imports = [{ ...sealed(), backupPassword: { ...left, state: "OFF" } }];
  await press(button);
  expect(invoke).toHaveBeenCalledWith("remove_backup_password", {
    input: { caseId: "c1", sessionId: "i1" },
  });
  expect(document.body.textContent).not.toContain(button);
});

it("opens an iPhone backup and shows its files with their names", async () => {
  const path = "/origem/iphone/Manifest.db";
  const first = sealed();
  imports = [{ ...first, backups: [{ objectId: "o9", path }] }];
  await openCase("REVIEWER");
  expect(document.body.textContent).not.toContain("Abrir o backup");
  await openCase("EXAMINER");
  expect(document.body.textContent).toContain("em /origem/iphone.");
  const field = document.querySelector<HTMLInputElement>("[name=password]");
  if (!field) throw new Error("no password field");
  field.value = "segredo";
  jobs = [analysis({ path, status: "INCOMPLETE", stopReason: "PASSWORD_WRONG" })];
  await press("Abrir o backup");
  expect(invoke).toHaveBeenCalledWith("start_processing", {
    input: { caseId: "c1", objectId: "o9", password: "segredo", keyObjectId: null },
  });
  expect(document.body.textContent).toContain("a palavra-passe não é a deste backup");
  expect(document.body.innerHTML).not.toContain("segredo");

  parsed = {
    images: null,
    job: analysis({ path }),
    tables: [],
    warnings: [],
    artifacts: { messages: 0, lostMessages: 0, calls: 0, lostCalls: 0, members: 0, lostMembers: 0, contacts: 0, lostContacts: 0 },
    backup: { encrypted: true, files: 60, lostFiles: 2 },
    artifactNotes: [{ code: "BACKUP_FILES_MISSING", subject: "", count: 1 }],
  };
  jobs = [parsed.job];
  // Um backup sem cifra não precisa dela.
  await press("Abrir o backup");
  expect(invoke).toHaveBeenCalledWith("start_processing", {
    input: { caseId: "c1", objectId: "o9", password: null, keyObjectId: null },
  });
  await press("Análises por ficheiro");
  const seen = () => document.body.textContent;
  expect(seen()).toContain("Backup cifrado, aberto com a palavra-passe que foi dada, com 60 ficheiros.");
  expect(seen()).toContain("1 ficheiro da lista não está selado");
  // A lista de um backup não tem mensagens: dizer que não se encontraram enganava.
  expect(seen()).not.toContain("Não se encontraram aqui mensagens");

  const file = {
    id: 1,
    domain: "HomeDomain",
    path: "Library/SMS/sms.db",
    objectId: "o7",
    sizeBytes: 4096,
    modifiedMs: 1_709_210_096_000,
    origin: "LIVE",
  };
  backupFiles = {
    total: 60,
    files: [file, { ...file, id: 2, path: "Library/x.db", objectId: null, sizeBytes: null }],
  };
  await press("Mensagens");
  const asked = { caseId: "c1", jobId: "j1", search: "Library/SMS/sms.db", lost: false };
  expect(invoke).toHaveBeenCalledWith("list_backup_files", { input: { ...asked, skip: 0 } });
  expect(seen()).toContain("60 ficheiros com «Library/SMS/sms.db» no nome.");
  expect(seen()).toContain("Não está nesta importação");
  await press("Mostrar mais (faltam 58)");
  expect(invoke).toHaveBeenCalledWith("list_backup_files", { input: { ...asked, skip: 2 } });
  await press("Já não estavam na lista (2)");
  expect(invoke).toHaveBeenCalledWith("list_backup_files", {
    input: { ...asked, search: "", lost: true, skip: 0 },
  });
  expect(seen()).toContain("o conteúdo normalmente já não está cá");
  const analyse = document.querySelector<HTMLButtonElement>(
    'button[aria-label="Analisar Library/SMS/sms.db"]',
  );
  await act(async () => {
    analyse?.click();
    await vi.advanceTimersByTimeAsync(0);
  });
  expect(invoke).toHaveBeenCalledWith("start_processing", {
    input: { caseId: "c1", objectId: "o7", password: null, keyObjectId: null },
  });
});

it("opens an encrypted WhatsApp copy only with one key that a person gave", async () => {
  imports = [
    {
      ...sealed(),
      copies: [{ objectId: "o7", path: "/w/msgstore.db.crypt15" }],
      keyFiles: [{ objectId: "o8", path: "/w/key" }],
    },
  ];
  await openCase("REVIEWER");
  expect(document.body.textContent).not.toContain("Abrir a cópia");
  await openCase("EXAMINER");
  const digits = "ab".repeat(32);
  const choose = (name: string, value: string) => {
    const select = document.querySelector<HTMLSelectElement>(`select[name=${name}]`);
    if (!select) throw new Error(`no ${name}`);
    select.value = value;
  };
  choose("copy", "o7");
  await press("Abrir a cópia");
  expect(document.body.textContent).toContain("uma das duas coisas, e só uma");
  fill("Abrir a cópia", "key", digits);
  await press("Abrir a cópia");
  expect(invoke).toHaveBeenCalledWith("start_processing", {
    input: { caseId: "c1", objectId: "o7", password: digits, keyObjectId: null },
  });
  choose("copy", "o7");
  choose("keyFile", "o8");
  await press("Abrir a cópia");
  expect(invoke).toHaveBeenCalledWith("start_processing", {
    input: { caseId: "c1", objectId: "o7", password: null, keyObjectId: "o8" },
  });
});

const totals = (changes: Partial<FileTotalsView> = {}): FileTotalsView => ({
  identified: 0,
  pending: 0,
  unreadable: 0,
  notOpened: 0,
  noKey: 0,
  empty: 0,
  noExtension: 0,
  mismatched: 0,
  encrypted: 0,
  possible: 0,
  partial: 0,
  categories: [],
  ...changes,
});
/** Os totais à vista: cada nome com o seu valor. */
const facts = () =>
  new Map(
    [...document.querySelectorAll("dl > div")].map((row) => [
      row.querySelector("dt")?.textContent,
      row.querySelector("dd")?.textContent,
    ]),
  );

it("identifies the files of an import by content, and follows it to the end", async () => {
  const some = { ...sealed(), files: totals({ pending: 9 }) };
  imports = [some];
  const start = "Identificar 9 ficheiros pelo conteúdo";
  const seen = () => document.body.textContent;
  await openCase("REVIEWER");
  expect(seen()).toContain("Ainda não se identificou nenhum ficheiro");
  expect(seen()).not.toContain(start);
  await openCase("EXAMINER");
  await press("Evidência");
  expect(seen()).toContain("espera que a mesma pessoa volte");
  expect(seen()).toContain("Só corre um trabalho de cada vez");
  // Logo a seguir ao título: no fim das explicações, ficava fora do ecrã.
  expect(formOf(start).previousElementSibling?.textContent).toBe("Tipos de ficheiro, pelo conteúdo");

  activity = { kind: "IDENTIFICATION", percent: 0, caseId: "c1" };
  // Já se tinha analisado uma base: a que corre é a primeira.
  const running = analysis({ id: "j2", parser: "signature", files: 3, status: "RUNNING" });
  jobs = [running, analysis()];
  button(start).focus();
  await press(start);
  expect(invoke).toHaveBeenCalledWith("identify_files", { input: { caseId: "c1", sessionId: "i1" } });
  // Fica-se no ecrã dos totais, e o foco não se perde com o botão.
  expect(document.querySelector("[aria-current=page]")?.textContent).toContain("Evidência");
  expect(document.activeElement?.textContent).toBe("Tipos de ficheiro, pelo conteúdo");
  expect(seen()).not.toContain(start);
  expect(document.querySelector(".bar")?.textContent).toContain("A identificar ficheiros: 0%");
  expect(seen()).toContain("Há uma identificação de ficheiros a correr: 0%");
  expect(seen()).toContain("o resto espera que a mesma pessoa volte");
  // Bloquear a sessão não deixa isto a correr até ao fim.
  expect(seen()).not.toContain("Pode continuar a trabalhar, bloquear a sessão");

  // Os totais mudam a meio, sem ler tudo a cada consulta.
  const reads = calls("list_evidence");
  activity = { kind: "IDENTIFICATION", percent: 4, caseId: "c1" };
  await wait(2000);
  activity = { kind: "IDENTIFICATION", percent: 8, caseId: "c1" };
  await wait(2000);
  expect(calls("list_evidence")).toBe(reads);
  imports = [{ ...some, files: totals({ identified: 3, pending: 6, categories: [{ category: "IMAGE", count: 3 }] }) }];
  // Entre duas partes, nenhuma está a correr.
  jobs = [{ ...running, status: "COMPLETED" }, analysis()];
  activity = { kind: "IDENTIFICATION", percent: 34, caseId: "c1" };
  await wait(2000);
  expect(calls("list_evidence")).toBe(reads + 1);
  expect(facts().get("Imagens")).toBe("3");
  expect(seen()).toContain("Estes números ainda não são de todos os ficheiros.");
  expect(button("Parar a identificação")).toBeTruthy();

  imports = [{ ...some, files: totals({ identified: 9, categories: [{ category: "IMAGE", count: 9 }] }) }];
  activity = null;
  await wait(2000);
  expect(facts().get("Identificados")).toBe("9");
  expect(facts().has("Por identificar")).toBe(false);
  expect(seen()).not.toContain("Estes números ainda não são de todos os ficheiros.");
  expect(seen()).not.toContain("Parar a identificação");
});

it("says which folders of a phone came with nothing", async () => {
  imports = [{ ...sealed(), bareFolders: { count: 501, paths: ["/storage/emulated/0/Vazia/"] } }];
  await openCase("REVIEWER");
  await press("Evidência");
  const seen = document.body.textContent;
  expect(seen).toContain("501 pastas do telefone vieram sem nada");
  expect(seen).toContain("/storage/emulated/0/Vazia/");
  expect(seen).toContain("E mais 500, que saem no relatório");
});

it("stops an identification without losing what was read", async () => {
  imports = [{ ...sealed(), files: totals({ identified: 3, pending: 6 }) }];
  activity = { kind: "IDENTIFICATION", percent: 40, caseId: "c1" };
  jobs = [analysis({ parser: "signature", files: 9, status: "RUNNING" })];
  await openCase("REVIEWER");
  expect(document.body.textContent).toContain("Há uma identificação de ficheiros a correr: 40%");
  expect(document.body.textContent).not.toContain("Parar a identificação");
  await openCase("EXAMINER");
  expect(document.body.textContent).toContain("Pedir outra vez continua");
  expect(formOf("Parar a identificação").previousElementSibling?.querySelector("progress")).toBeTruthy();
  invoke.mockClear();
  activity = null;
  await press("Parar a identificação");
  expect(invoke).toHaveBeenCalledWith("cancel_job", { input: { caseId: "c1" } });
  expect(button("Identificar 6 ficheiros pelo conteúdo")).toBeTruthy();
});

it("never takes the identification of another case for one of this case", async () => {
  imports = [{ ...sealed(), files: totals({ identified: 3, pending: 6 }) }];
  // Neste também já se identificou, e uma parte ficou a dizer que corre.
  jobs = [analysis({ parser: "signature", files: 3, status: "RUNNING" })];
  activity = { kind: "IDENTIFICATION", percent: 40, caseId: "c2" };
  await openCase("EXAMINER");
  const seen = () => document.querySelector("main")?.textContent;
  expect(seen()).not.toContain("Parar a identificação");
  expect(seen()).not.toContain("Cancelar a análise");
  expect(seen()).not.toContain("Identificar 6 ficheiros");
  expect(seen()).toContain("Está a correr um trabalho noutro caso. Só depois de ele acabar");
  const reads = calls("list_evidence");
  activity = { kind: "IDENTIFICATION", percent: 60, caseId: "c2" };
  await wait(2000);
  expect(calls("list_evidence")).toBe(reads);
  // Uma identificação deste caso reconhece-se mesmo sem nenhuma parte na lista.
  jobs = [];
  activity = { kind: "IDENTIFICATION", percent: 60, caseId: "c1" };
  await openCase("EXAMINER");
  expect(button("Parar a identificação")).toBeTruthy();
  expect(seen()).not.toContain("noutro caso");
});

it("says what a file left behind by a finished request means", async () => {
  const why = "o leitor falhou com eles, ou parou antes de lá chegar";
  const left = { identified: 3, pending: 6, unreadable: 1 };
  imports = [{ ...sealed(), files: totals({ pending: 6 }) }];
  await openCase("REVIEWER");
  expect(facts().get("Por identificar")).toBe("6");
  imports = [{ ...sealed(), files: totals(left) }];
  await openCase("REVIEWER");
  expect(facts().get("Por identificar")).toContain(why);
  // A meio, ainda faltam por não se ter chegado lá.
  activity = { kind: "IDENTIFICATION", percent: 40, caseId: "c1" };
  await wait(2000);
  expect(facts().get("Por identificar")).toBe("6");
});

it("opens the analyses on the last one that is not an identification", async () => {
  imports = [sealed()];
  jobs = [
    analysis({ id: "j9", parser: "signature", files: 5000 }),
    analysis({ id: "j8", parser: "signature", files: 5000 }),
    analysis({ id: "j1" }),
  ];
  await openCase("REVIEWER");
  await press("Análises por ficheiro");
  expect(invoke).toHaveBeenCalledWith("get_job", { input: { caseId: "c1", jobId: "j1" } });
  expect(invoke).not.toHaveBeenCalledWith("get_job", { input: { caseId: "c1", jobId: "j9" } });
});

it("offers no identification while something else runs, nor in a closed case or a voided import", async () => {
  const start = "Identificar 1 ficheiro pelo conteúdo";
  const some = { ...sealed(), files: totals({ pending: 1 }) };
  const shown = () => document.body.textContent.includes(start);
  imports = [some];
  await openCase("OPERATOR");
  expect(shown()).toBe(false);
  await openCase("EXAMINER");
  expect(shown()).toBe(true);
  // Uma análise de uma base não é uma identificação.
  activity = { kind: "ANALYSIS", percent: 10, caseId: "c1" };
  jobs = [analysis({ status: "RUNNING" }), analysis({ id: "j0", parser: "signature", files: 2 })];
  await wait(2000);
  expect(shown()).toBe(false);
  expect(document.body.textContent).not.toContain("A identificar ficheiros");
  expect(document.body.textContent).not.toContain("Parar a identificação");
  activity = null;
  cases = cases.map((item) => ({ ...item, status: "CLOSED" }));
  await wait(2000);
  expect(shown()).toBe(false);

  imports = [{ ...some, files: null, voided: { reason: "engano", by: "Ana (ana)", at: "2026-12-26T10:00:00Z" } }];
  await openCase("EXAMINER");
  expect(shown()).toBe(false);
  expect(document.body.textContent).not.toContain("Tipos de ficheiro");
});

const read = (changes: Partial<DocumentTotalsView> = {}): DocumentTotalsView => ({
  read: 0,
  listed: 0,
  empty: 0,
  encrypted: 0,
  cut: 0,
  damaged: 0,
  pending: 0,
  unreadable: 0,
  unsupported: 0,
  archives: 0,
  unrecognised: 0,
  structured: 0,
  ...changes,
});

it("reads the documents of an import, and says what stays unread", async () => {
  const some = {
    ...sealed(),
    files: totals({ identified: 20, pending: 3 }),
    documents: read({ pending: 6, unsupported: 2, archives: 1, unrecognised: 7 }),
  };
  imports = [some];
  const start = "Ler 6 documentos";
  const seen = () => document.body.textContent;
  await openCase("REVIEWER");
  expect(seen()).not.toContain(start);
  expect(facts().get("DOC, XLS, PPT, RTF e ODF")).toContain("2 ficheiros");
  expect(facts().get("Outros arquivos e aplicações")).toContain("1 ficheiro");
  expect(facts().get("Não reconhecidos")).toContain("7 ficheiros Não se sabe o que são. Podem ser texto noutra codificação, como Windows-1252");
  // O que falha sempre fica aqui, mesmo que não se tenha lido mais nenhum.
  expect(facts().get("Por ler")).toContain("o leitor falhou com eles");
  expect(seen()).toContain("3 ficheiros desta importação ainda não se identificaram pelo conteúdo");
  await openCase("EXAMINER");
  await press("Evidência");
  activity = { kind: "DOCUMENTS", percent: 20, caseId: "c1" };
  jobs = [analysis({ id: "j2", parser: "documents", files: 6, status: "RUNNING" }), analysis()];
  button(start).focus();
  await press(start);
  expect(invoke).toHaveBeenCalledWith("read_documents", { input: { caseId: "c1", sessionId: "i1" } });
  expect(document.activeElement?.textContent).toBe("Texto dos documentos");
  expect(seen()).toContain("Há uma leitura de documentos a correr: 20%");
  expect(facts().get("Por ler")).toBe("6");
  // Não é a identificação que corre.
  expect(seen()).not.toContain("Parar a identificação");
  expect(button("Parar a leitura")).toBeTruthy();

  imports = [
    {
      ...some,
      files: totals({ identified: 23 }),
      documents: read({ read: 5, empty: 1, listed: 1, encrypted: 1, cut: 1, damaged: 2 }),
    },
  ];
  activity = null;
  await wait(2000);
  expect(facts().get("Lidos")).toBe("5");
  expect(facts().get("Sem texto nenhum")).toContain("1 ficheiro");
  expect(facts().get("Arquivos ZIP listados")).toContain("Nada se abre");
  expect(facts().get("Com palavra-passe")).toContain("não se tenta nenhuma palavra-passe");
  expect(facts().get("Lidos até ao limite")).toContain("falta uma parte");
  expect(facts().get("Com partes estragadas")).toContain("2 ficheiros");
  expect(seen()).not.toContain("ainda não se identificaram");
  // Ler o texto não é a análise que se propõe.
  await press("Análises por ficheiro");
  expect(invoke).toHaveBeenCalledWith("get_job", { input: { caseId: "c1", jobId: "j1" } });
});

/** Escolhe o primeiro ficheiro da evidência. */
const openFile = () =>
  act(async () => {
    document.querySelector<HTMLElement>(".files tbody tr")?.click();
    await vi.advanceTimersByTimeAsync(0);
  });
const unread: DocumentView = {
  state: "PENDING",
  format: null,
  jobId: null,
  cut: false,
  damaged: false,
  overlaps: false,
  empty: false,
  parts: null,
  entries: 0,
  metadata: [],
  text: [],
  listed: [],
  more: null,
};

it("shows the text of a document as text, with where it comes from, and never as HTML", async () => {
  const piece = (id: number, text: string) => ({ id, kind: "PAGE", part: id, name: null, text });
  imports = [sealed()];
  documents[0] = {
    ...unread,
    state: "READ",
    format: "DOCX",
    parts: 3,
    cut: true,
    metadata: [{ name: "CREATOR", value: "<b>Rui</b>" }],
    text: [piece(1, "<img src=x onerror=alert(1)>olá"), piece(2, "dois")],
    more: 2,
  };
  documents[2] = { ...unread, state: "READ", format: "DOCX", text: [piece(3, "três")] };
  await openCase("REVIEWER");
  await press("Evidência");
  await openFile();
  const passages = () => [...document.querySelectorAll(".passage")].map((one) => one.textContent);
  expect(passages()).toEqual(["Página 1<img src=x onerror=alert(1)>olá", "Página 2dois"]);
  expect(document.querySelector(".passage img")).toBeNull();
  expect(facts().get("Autor")).toBe("<b>Rui</b>");
  expect(facts().get("Páginas")).toBe("3");
  expect(document.body.textContent).toContain("leu-se até ao limite, e falta o resto");
  await press("Mostrar mais");
  expect(invoke).toHaveBeenCalledWith("get_document", { input: { caseId: "c1", objectId: "o1", after: 2 } });
  expect(passages()).toHaveLength(3);
  expect(facts().get("Autor")).toBe("<b>Rui</b>");
  expect(document.body.textContent).not.toContain("Mostrar mais");
});

it("warns about what the programs do not show in a document", async () => {
  imports = [sealed()];
  const metadata = [
    { name: "TITLE", value: "Contas" },
    { name: "TRAILING_BYTES", value: "9" },
    { name: "OTHER_DOCUMENT", value: "xl/workbook.xml" },
  ];
  documents = [{ ...unread, state: "READ", format: "DOCX", metadata }];
  await openCase("REVIEWER");
  await press("Evidência");
  await openFile();
  const alerts = [...document.querySelectorAll("[role=alert]")].map((alert) => alert.textContent);
  expect(alerts).toEqual([
    expect.stringContaining("9 bytes a mais"),
    expect.stringContaining("outro documento dentro (xl/workbook.xml)"),
  ]);
  expect(document.body.textContent).not.toContain("TRAILING_BYTES");
  expect(document.body.textContent).toContain("Contas");
});

it("says when a PDF may be scanned, and which letters nobody knows", async () => {
  imports = [sealed()];
  const show = async (changes: Partial<DocumentView>) => {
    documents = [{ ...unread, state: "READ", format: "PDF", parts: 1, ...changes }];
    await openCase("REVIEWER");
    await press("Evidência");
    await openFile();
    return document.body.textContent;
  };
  const piece = (text: string) => ({ id: 1, kind: "PAGE", part: 1, name: null, text });
  const scanned = await show({ empty: true });
  expect(scanned).toContain("Pode ser digitalizado");
  expect(scanned).toContain("não foi lido por OCR");
  const damaged = await show({ damaged: true });
  expect(damaged).not.toContain("Pode ser digitalizado");
  const letters = "Há letras que o ficheiro não diz quais são";
  expect(await show({ text: [piece("a\uFFFD")] })).toContain(letters);
  expect(await show({ text: [piece("a")] })).not.toContain(letters);
  const others = await show({
    text: [
      { id: 1, kind: "FIELD", part: 2, name: "nome", text: "a" },
      { id: 2, kind: "LINK", part: 1, name: null, text: "b" },
      { id: 4, kind: "LINK_TEXT", part: 3, name: null, text: "d" },
      { id: 3, kind: "OUTLINE", part: null, name: null, text: "c" },
    ],
  });
  expect(others).toContain("Campo preenchido, «nome», página 2");
  expect(others).toContain("Endereço de uma ligação, página 1");
  expect(others).toContain("Descrição de uma ligação, página 3");
  expect(others).toContain("Marcadores");
  // De outro formato não se diz que é digitalizado.
  expect(await show({ format: "DOCX", empty: true })).not.toContain("digitalizado");
  // O que se lê das duas maneiras, e o programa só mostra de uma.
  for (const format of ["DOCX", "PPTX"])
    expect(await show({ format })).toContain("escrita de duas maneiras");
});

it("lists what a ZIP has, and says why a file has no text", async () => {
  imports = [sealed()];
  const entry = { id: 1, name: "foto[U+202E]gpj.exe", guessed: true, size: 9, packed: 5, modified: "2026-03-14 09:26:52", encrypted: true };
  documents = [{ ...unread, state: "READ", format: "ZIP", entries: 1, overlaps: true, listed: [entry] }];
  await openCase("REVIEWER");
  await press("Evidência");
  await openFile();
  expect(document.querySelector(".entries li")?.textContent).toBe(
    "foto[U+202E]gpj.exe9 bytes; 5 bytes no arquivo; 2026-03-14 09:26:52; com palavra-passe; nome com letras adivinhadas",
  );
  expect(document.body.textContent).toContain("Há ficheiros a ocupar o mesmo espaço");
  for (const [state, said] of [
    ["NOT_IDENTIFIED", "Ainda não se sabe o que este ficheiro é"],
    ["ENCRYPTED", "não se tenta nenhuma, nem a vazia"],
    ["UNSUPPORTED", "DOC, XLS, PPT, RTF ou ODF"],
    ["PENDING", "o leitor falhou com este ficheiro"],
    ["UNRECOGNISED", "Pode ser texto noutra codificação, como Windows-1252"],
  ] as const) {
    documents = [{ ...unread, state }];
    await openCase("REVIEWER");
    await press("Evidência");
    await openFile();
    expect(document.body.textContent).toContain(said);
  }
  // O que se leu de uma importação anulada não se mostra, nem se pergunta.
  imports = [{ ...sealed(), voided: { reason: "engano", by: "Ana (ana)", at: "2026-12-26T10:00:00Z" } }];
  invoke.mockClear();
  await openCase("REVIEWER");
  await press("Evidência");
  await openFile();
  expect(document.body.textContent).toContain("/origem/");
  expect(invoke).not.toHaveBeenCalledWith("get_document", expect.anything());
});

it("says what the files are without claiming more than was seen", async () => {
  const all = totals({
    identified: 40,
    pending: 2,
    unreadable: 2,
    notOpened: 7,
    noKey: 1,
    empty: 4,
    noExtension: 5,
    mismatched: 1,
    encrypted: 3,
    possible: 6,
    partial: 1,
    categories: [
      { category: "IMAGE", count: 30 },
      { category: "VIDEO", count: 3 },
      { category: "DATABASE", count: 2 },
      { category: "UNKNOWN", count: 6 },
      { category: "EMPTY", count: 4 },
    ],
  });
  imports = [{ ...sealed(), files: all }];
  // Quem só pode ver também os vê.
  await openCase("REVIEWER");
  const of = (name: string) => facts().get(name) ?? "";
  expect(of("Identificados")).toBe("40");
  // Só os que não se leram: nenhum fez falhar o leitor.
  expect(of("Por identificar")).toBe("2");
  expect(of("Imagens")).toBe("30");
  expect(of("Vídeos, e som em MP4 ou 3GP")).toBe("3");
  expect(of("Bases de dados e listas de propriedades")).toBe("2");
  expect(of("Não reconhecidos")).toBe("6");
  expect(of("Vazios")).toBe("4");
  expect(facts().has("EMPTY")).toBe(false);
  expect(of("Sem extensão")).toBe("5");
  expect(of("Extensão diferente")).toContain("1 ficheiro A extensão não condiz com o conteúdo.");
  expect(of("Cifrados")).toContain("3 ficheiros");
  expect(of("Possível cifra")).toContain("6 ficheiros");
  expect(of("Possível cifra")).toContain("Pode ser cifra, ou só compressão.");
  expect(of("Vistos em parte")).toContain("1 ficheiro");
  expect(of("Não se leram")).toContain("voltam a tentar-se quando se pedir outra vez");
  expect(of("Backup por abrir")).toContain("por abrir ou incompleto. Sem o abrir, não se sabe se estão cifrados");
  expect(of("Sem chave")).toContain("não há chave para o ler aqui");
  // Zero não faz uma linha.
  expect(facts().has("Áudio")).toBe(false);
  expect(facts().has("Cifra")).toBe(false);

  imports = [{ ...sealed(), files: totals({ identified: 2, categories: [{ category: "TEXT", count: 2 }] }) }];
  await openCase("REVIEWER");
  expect([...facts().keys()].slice(-3)).toEqual(["Identificados", "Texto", "Cifra"]);
  expect(of("Cifra")).toBe("Sem sinais vistos. Não quer dizer que não haja.");
  expect(document.body.textContent).not.toMatch(/não cifrad|suspeit|fals[oa]/i);
});

it("does not lose the messages of a database whose file was also identified", async () => {
  const none = analysis().artifacts;
  const first = { ...sealed(), acquired: 1, copies: [{ objectId: "o1", path: "/w/msgstore.db.crypt15" }] };
  imports = [first];
  // Da mais recente para a mais antiga.
  const read = analysis({ id: "j1", artifacts: { ...none, messages: 5 } });
  const signature = analysis({ id: "j2", parser: "signature", files: 9 });
  jobs = [signature, read];
  await openCase("EXAMINER");
  await press("Resumo do caso");
  const found = () =>
    [...document.querySelectorAll(".categories .category")].map((item) => item.textContent);
  expect(found()).toContain("Mensagens5");
  // Identificar também não é abrir a cópia.
  jobs = [signature];
  await openCase("EXAMINER");
  await press("Resumo do caso");
  expect(document.body.textContent).toContain("Há uma cópia do WhatsApp por abrir.");
});

it("names an identification by how many files it read", async () => {
  imports = [sealed()];
  parsed = {
    job: analysis({ parser: "signature", files: 5000, gaps: true, wal: "NONE" }),
    tables: [
      { position: 0, name: "files", previous: false, columns: ["file", "format"], hiddenColumns: 0, live: 5000, lost: 0 },
    ],
    warnings: [{ code: "FILE_UNREADABLE", count: 2, detail: 0, gap: true }],
    artifacts: analysis().artifacts,
    backup: null,
    artifactNotes: [],
    images: null,
  };
  jobs = [parsed.job];
  await openCase("REVIEWER");
  await press("Análises por ficheiro");
  const seen = () => document.body.textContent;
  expect(seen()).toContain(`Identificação de ${new Intl.NumberFormat("pt-PT").format(5000)} ficheiros`);
  expect(seen()).toContain("pelo leitor de formatos de ficheiro 0.1.0");
  expect(seen()).toContain("Um ficheiro não se conseguiu ler do cofre, e os outros leram-se. Verifique a integridade dele (2 vezes).");
  expect(seen()).not.toContain("Não se encontraram aqui mensagens");
  await press("Tabelas em bruto");
  expect(document.querySelector("[aria-label*=files]")?.textContent).toBe(new Intl.NumberFormat("pt-PT").format(5000));
});

it("reads all the images of an import at once and says what each one tells", async () => {
  imports = [{ ...sealed(), unreadImages: 1200 }];
  await openCase("REVIEWER");
  expect(document.body.textContent).not.toContain("Ler data, local e câmara");
  await openCase("EXAMINER");
  parsed = {
    job: analysis({ parser: "exif", images: 1200, gaps: true }),
    tables: [],
    warnings: [{ code: "IMAGE_UNREADABLE", count: 1, detail: 0, gap: true }],
    artifacts: { messages: 0, lostMessages: 0, calls: 0, lostCalls: 0, members: 0, lostMembers: 0, contacts: 0, lostContacts: 0 },
    backup: null,
    artifactNotes: [],
    images: { total: 1200, dated: 2, placed: 1, withCamera: 2, bare: 1197, damaged: 1 },
  };
  jobs = [parsed.job];
  await press(`Ler data, local e câmara de ${new Intl.NumberFormat("pt-PT").format(1200)} imagens`);
  expect(invoke).toHaveBeenCalledWith("read_images", { input: { caseId: "c1", sessionId: "i1" } });
  await press("Análises por ficheiro");
  const seen = () => document.body.textContent;
  expect(seen()).toContain("1 com local");
  expect(seen()).toContain("Uma imagem não se conseguiu ler do cofre");
  // São imagens, e não uma base sem mensagens.
  expect(seen()).not.toContain("Não se encontraram aqui mensagens");

  const photo: ImageView = {
    objectId: "o1",
    path: "/origem/a.jpg",
    original: null,
    number: 7,
    state: "READ",
    format: "JPEG",
    tags: 20,
    takenRaw: "2025:03:07 18:21:05",
    takenKind: "ORIGINAL",
    takenOffset: "+02:00",
    takenMs: 1_741_364_465_000,
    gpsMs: null,
    place: { latitude: "-25.970094", longitude: "32.582439" },
    altitude: "47",
    make: "samsung",
    model: "SM-A155F",
    software: null,
  };
  const none = { takenRaw: null, takenKind: null, takenOffset: null, takenMs: null, place: null };
  const bare = { ...photo, ...none, altitude: null, make: null, model: null, tags: 0 };
  images = [
    photo,
    { ...photo, number: 8, takenKind: "MODIFIED", takenOffset: null, takenMs: null, place: null },
    { ...bare, number: 9 },
    { ...bare, number: 10, state: "UNREADABLE", format: null },
  ];
  await pressHere("Ver as imagens");
  expect(document.querySelector("[aria-current=page]")?.textContent).toBe("Imagens");
  expect(invoke).toHaveBeenCalledWith("list_images", {
    input: { caseId: "c1", jobId: "j1", skip: 0 },
  });
  const tiles = () => [...document.querySelectorAll<HTMLButtonElement>("ul[aria-label=Imagens] button")];
  const detail = async (index: number) => {
    await act(async () => {
      tiles()[index]?.click();
      await Promise.resolve();
    });
    return document.querySelector("[role=group][aria-label='Pormenor da imagem']")?.textContent;
  };
  // Só a pedido, e só as que estão perto de se ver.
  expect(calls("preview_media")).toBe(0);
  expect(tiles()[0]?.textContent).toContain("Com local");
  expect(tiles()[3]?.textContent).toContain("Com problema");
  const first = await detail(0);
  expect(first).toContain("n.º 7, JPEG");
  expect(first).toContain("-25.970094, 32.582439");
  expect(first).toContain("2025:03:07 18:21:05 +02:00");
  expect(first).toContain("2025-03-07 16:21:05.000 UTC");
  expect(first).toContain("samsung SM-A155F");
  // Sem o fuso, não se dá uma hora deste computador.
  const second = await detail(1);
  expect(second).toContain("Não diz o fuso horário");
  expect(second).toContain("pode não ser a da fotografia");
  expect(second).not.toContain("Neste computador");
  const third = await detail(2);
  expect(third).toContain("Sem EXIF");
  expect(third).toContain("sem local");
  expect(await detail(3)).toContain("Não se conseguiu ler do cofre");
  await press("Mostrar as imagens");
  expect(calls("preview_media")).toBe(0);
  await act(async () => {
    for (const [element, report] of watched) report(element.closest("li") === tiles()[0]?.closest("li"));
    await vi.advanceTimersByTimeAsync(0);
  });
  expect(calls("preview_media")).toBe(1);
  expect(tiles()[0]?.querySelector("img")).not.toBeNull();
  await press("Esconder as imagens");
  expect(tiles()[0]?.querySelector("img")).toBeNull();
  images = [];
  await press(`Mostrar mais (faltam ${new Intl.NumberFormat("pt-PT").format(1196)})`);
  expect(invoke).toHaveBeenCalledWith("list_images", {
    input: { caseId: "c1", jobId: "j1", skip: 4 },
  });
});

it("installs a licence and shows why one was refused", async () => {
  licence = {
    installation: "1A2B-3C4D-5E6F-7A8B-9C0D",
    client: null,
    endsMs: Date.UTC(2027, 0, 25),
    daysLeft: 0,
    clockBehindMs: null,
  };
  await wait(2000);
  const answer = invoke.getMockImplementation();
  let refused = true;
  invoke.mockImplementation((command, args) => {
    if (command !== "install_licence") return answer?.(command, args) ?? Promise.resolve(null);
    if (refused) {
      return Promise.reject(
        Object.assign(new Error(), {
          code: "LICENCE_OF_ANOTHER_INSTALLATION",
          retryAfterSeconds: null,
        }),
      );
    }
    licence = licence && { ...licence, client: "Polícia", daysLeft: 366 };
    return Promise.resolve(null);
  });
  await press("Instalar licença…");
  expect(document.body.textContent).toContain("Esta licença é de outra instalação");
  refused = false;
  await press("Instalar licença…");
  expect(document.body.textContent).not.toContain("Esta licença é de outra instalação");
  expect(document.querySelector("aside [role=status]")?.textContent).toContain("Licença de Polícia");
});

it("shows the clock before the first account, and follows it", async () => {
  installed = false;
  vi.setSystemTime(new Date(2026, 11, 26, 10, 0));
  await wait(2000);
  expect(document.body.textContent).toContain("Este computador marca 26/12/26, 10:00.");
  vi.setSystemTime(new Date(2027, 0, 5, 11, 30));
  await wait(1000);
  expect(document.body.textContent).toContain("Este computador marca 05/01/27, 11:30.");
});

const selected = () =>
  [...document.querySelectorAll(".files tr[aria-selected=true]")].map(
    (row) => row.querySelector("td")?.textContent,
  );

it("chooses a file with the arrows and keeps it when the list is read again", async () => {
  const first = sealed();
  const [item] = first.items;
  if (!item) throw new Error("no file");
  const items = ["a.db", "b.db", "c.db"].map((name) => ({ ...item, path: `/origem/${name}` }));
  imports = [{ ...first, items, total: 3, acquired: 3 }];
  await openCase("EXAMINER");
  await press("Evidência");
  // Sem ficheiro escolhido, vê-se a importação.
  expect(selected()).toEqual([]);
  const importShown = () => document.querySelector(".pane.right [hidden]") === null;
  expect(importShown()).toBe(true);
  const key = (name: string) =>
    act(() => {
      document.activeElement?.dispatchEvent(new KeyboardEvent("keydown", { key: name, bubbles: true }));
      return Promise.resolve();
    });
  const stops = document.querySelectorAll<HTMLElement>(".files tbody tr[tabindex='0']");
  expect(stops).toHaveLength(1);
  stops[0]?.focus();
  await key("Enter");
  expect(selected()).toEqual(["/origem/a.db"]);
  await key("ArrowDown");
  await key("ArrowDown");
  await key("ArrowDown");
  expect(selected()).toEqual(["/origem/c.db"]);
  await key("ArrowUp");
  expect(selected()).toEqual(["/origem/b.db"]);
  expect(document.activeElement?.querySelector("td")?.textContent).toBe("/origem/b.db");
  expect(importShown()).toBe(false);

  // Uma verificação encontrou um incidente: a ordem mudou, e o ficheiro é o mesmo.
  const incident = { reasonCode: "ALTERED", detectedBy: "Noa (noa)", detectedAt: "2026-12-23T10:03:00Z" };
  const evidence = item.evidence && { ...item.evidence, incident };
  imports = [
    { ...first, total: 3, acquired: 3, items: [items[1], items[0], items[2]].flatMap((file, index) => (file ? [index === 0 ? { ...file, evidence } : file] : [])) },
  ];
  activity = { kind: "ANALYSIS", percent: 5, caseId: "c1" };
  await wait(2000);
  expect(selected()).toEqual(["/origem/b.db"]);
  expect(document.querySelector(".pane.right")?.textContent).toContain("já não é o que foi selado");
  await press("Ver a importação");
  expect(selected()).toEqual([]);
  expect(importShown()).toBe(true);
});

it("finds what was acquired behind thousands that failed", async () => {
  const [file] = sealed().items;
  if (!file) throw new Error("no file");
  const refused = { ...file, path: "/origem/fechada", outcome: "FAILED", reasonCode: "PERMISSION_DENIED", evidence: null };
  const item = { ...sealed(), status: "PARTIAL" as const, total: 5000, acquired: 2, failed: 4998, items: [refused] };
  imports = [item];
  await openCase("REVIEWER");
  moreItems = [{ ...file, path: "/origem/boa.db" }];
  await press("Só os adquiridos (2)");
  const asked = { caseId: "c1", sessionId: "i1" };
  expect(invoke).toHaveBeenCalledWith("list_import_items", { input: { ...asked, offset: 4998 } });
  const listed = () => document.querySelector(".files tbody")?.textContent;
  expect(listed()).toContain("/origem/boa.db");
  expect(listed()).not.toContain("/origem/fechada");
  await pickFile("/origem/boa.db");
  await press("Mostrar mais (faltam 1)");
  expect(invoke).toHaveBeenCalledWith("list_import_items", { input: { ...asked, offset: 4999 } });

  // Quando o caso se atualiza sozinho, nem a lista nem a escolha se perdem.
  activity = { kind: "ANALYSIS", percent: 5, caseId: "c1" };
  await wait(2000);
  expect(selected()).toEqual(["/origem/boa.db"]);
  expect(document.querySelectorAll(".files tbody tr")).toHaveLength(2);
  // A correr uma verificação, a ordem muda: vê-se só a primeira página, com o que está errado.
  activity = { kind: "VERIFICATION", percent: 5, caseId: "c1" };
  verifying = true;
  await wait(2000);
  expect(listed()).toContain("/origem/fechada");
  expect(document.body.textContent).not.toContain("Só os adquiridos");
});

it("opens an import from the summary, and chooses a new one by itself", async () => {
  const old = { ...sealed(), sessionId: "i0", sourceDescription: "Pen", acquired: 1 };
  imports = [{ ...sealed(), acquired: 1 }, old];
  await openCase("LAB_MANAGER");
  const pressed = () =>
    [...document.querySelectorAll(".source[aria-pressed=true] strong")].map((item) => item.textContent);
  expect(pressed()).toEqual(["Telemóvel"]);
  const [, pen] = document.querySelectorAll<HTMLElement>(".dashboard .source");
  await act(() => {
    pen?.click();
    return Promise.resolve();
  });
  expect(document.querySelector("[aria-current=page]")?.textContent).toBe("Evidência");
  expect(pressed()).toEqual(["Pen"]);
  // O caso volta a montar-se a cada mudança, e a escolha fica.
  await press("Verificar todo o caso");
  expect(pressed()).toEqual(["Pen"]);
  imports = [{ ...sealed(), sessionId: "i2", sourceDescription: "Nova" }, ...imports];
  activity = null;
  verifying = false;
  await wait(2000);
  expect(pressed()).toEqual(["Nova"]);
});

it("takes each kind of record from the summary to the explorer", async () => {
  const none = analysis().artifacts;
  imports = [{ ...sealed(), acquired: 1 }];
  jobs = [analysis({ artifacts: { ...none, messages: 1200, lostMessages: 5, lostCalls: 2, calls: 3 } })];
  await openCase("EXAMINER");
  const category = async (text: string, asked: { kind: string | null; lost: boolean }) => {
    await press("Resumo do caso");
    const found = [...document.querySelectorAll<HTMLElement>("button.category")].find(
      (item) => item.textContent === text,
    );
    if (!found) throw new Error(`no category ${text}`);
    await act(() => {
      found.click();
      return Promise.resolve();
    });
    expect(document.querySelector("[aria-current=page]")?.textContent).toBe("Artefactos e pesquisa");
    const last = invoke.mock.calls.filter(([command]) => command === "search_artifacts").at(-1);
    expect(last?.[1]?.input).toMatchObject({ caseId: "c1", marked: false, ...asked });
  };
  // Os recuperados nunca se juntam aos que estão nas bases.
  await category("Chamadas3", { kind: "CALL", lost: false });
  await category("Recuperados7", { kind: null, lost: true });
  await category("Mensagens5", { kind: "MESSAGE", lost: true });
  await category("Chamadas2", { kind: "CALL", lost: true });
  await press("Resumo do caso");
  expect(visible()).not.toContain("Contactos, por número0");
});

it("says how the case stands without promising more than it knows", async () => {
  await openCase("REVIEWER");
  expect(visible()).toContain("Ainda não foi feita nenhuma verificação");
  expect(visible()).toContain("Último ponto guardado foraNenhum declarado");
  expect(visible()).toContain("detetáveis até ao último ponto de controlo guardado fora deste computador");
  expect(visible()).toContain("1 evento, sem alterações detetadas");
  custody = { ...custody, anchoring: { ...anchoring, signed: "UNKNOWN" } };
  unrecorded = 0;
  await openCase("REVIEWER");
  expect(visible()).not.toContain("sem alterações detetadas");
  expect(visible()).toContain("A última não ficou registada");
});

it("opens a case with two clicks on its row, but not for an administrator", async () => {
  await openCase("OPERATOR");
  await press("Casos");
  const before = calls("get_case");
  const twice = () =>
    act(async () => {
      document
        .querySelector(".wide tbody td")
        ?.dispatchEvent(new MouseEvent("dblclick", { bubbles: true }));
      await vi.advanceTimersByTimeAsync(0);
    });
  await twice();
  expect(calls("get_case")).toBe(before + 1);
  expect(document.querySelector("[aria-current=page]")?.textContent).toBe("Resumo do caso");
  role = "ADMIN";
  await press("Casos");
  await wait(2000);
  await twice();
  expect(calls("get_case")).toBe(before + 1);
});

it("asks to see again what leaves when the choice changes", async () => {
  imports = [{ ...sealed(), acquired: 1 }];
  await openCase("EXAMINER");
  await tick("Incluir os ficheiros");
  await press("Ver o que sai");
  await tick("Exportar sem cifra");
  await tick("Telemóvel");
  expect(document.body.textContent).not.toContain("Escolher a pasta e exportar");
  await tick("Telemóvel");
  expect(document.body.textContent).not.toContain("Escolher a pasta e exportar");
  await press("Ver o que sai");
  expect(document.body.textContent).toContain("O pacote sai cifrado");
});

it("says in which step of an import one is", async () => {
  await openCase("OPERATOR");
  const step = () => document.querySelector("[aria-current=step]")?.textContent;
  expect(step()).toBe("Escolher a origem");
  await press("Importar pasta");
  expect(step()).toBe("Descrever");
  await press("Continuar: rever o plano");
  expect(step()).toBe("Rever o plano");
  await press("Confirmar e importar");
  expect(step()).toBe("Importar");
  // O trabalho é outro: não é passo nenhum desta importação.
  imports = [];
  activity = { kind: "ANALYSIS", percent: 1, caseId: "c1" };
  await openCase("OPERATOR");
  expect(step()).toBeUndefined();
});

const none: JobView["artifacts"] = { messages: 0, lostMessages: 0, calls: 0, lostCalls: 0, members: 0, lostMembers: 0, contacts: 0, lostContacts: 0 };
const viewOf = (job: JobView): ParsedView => ({ images: null, job, tables: [], warnings: [], artifacts: job.artifacts, backup: null, artifactNotes: [] });
/** Várias análises: cada uma responde por si. `slow` fica com as respostas que o teste dá quando quiser. */
const answering = (all: JobView[], slow?: { command: string; caseId?: string; answers: ((value: unknown) => void)[] }) => {
  const real = invoke.getMockImplementation();
  invoke.mockImplementation((command, args) => {
    const input = args?.input as { jobId?: string; caseId?: string } | undefined;
    if (command === slow?.command && (slow.caseId ?? input?.caseId) === input?.caseId)
      return new Promise((resolve) => {
        slow.answers.push(resolve);
      });
    const job = all.find(({ id }) => id === input?.jobId);
    if (command === "get_job" && job) return Promise.resolve(viewOf(job));
    return real?.(command, args) ?? Promise.resolve(null);
  });
};
const later = (work: () => void) =>
  act(async () => {
    work();
    await vi.advanceTimersByTimeAsync(0);
  });
const current = () => document.querySelector(".list button[aria-current=true]")?.textContent;
const inspected = () =>
  [...document.querySelectorAll<HTMLElement>(".inspector")]
    .filter((item) => item.closest("[hidden]") === null)
    .map((item) => item.textContent)
    .join("|");

it("never shows a record of one analysis beside another", async () => {
  const a = analysis({ id: "jA", path: "/A.db", artifacts: { ...none, messages: 1 } });
  const b = analysis({ id: "jB", path: "/B.db" });
  jobs = [a, b];
  const slow = { command: "list_artifacts", answers: [] as ((value: unknown) => void)[] };
  answering(jobs, slow);
  await openCase("EXAMINER");
  await press("Análises por ficheiro");
  expect(slow.answers).toHaveLength(1);
  await later(() => {
    [...document.querySelectorAll<HTMLElement>(".list button")].find((item) => item.textContent.startsWith("/B.db"))?.click();
  });
  expect(current()).toContain("/B.db");
  await later(() => {
    slow.answers[0]?.([message({ text: "só de A" })]);
  });
  expect(inspected()).not.toContain("só de A");
});

it("keeps the analysis on the screen when another one arrives by itself", async () => {
  const a = analysis({ id: "jA", path: "/A.db", artifacts: { ...none, messages: 1 } });
  const other = analysis({ id: "jO", path: "/O.db", artifacts: { ...none, messages: 1 } });
  const b = analysis({ id: "jB", path: "/B.db" });
  jobs = [a, other];
  artifacts = [message({ text: "só de A" })];
  answering([a, b, other]);
  await openCase("EXAMINER");
  await press("Análises por ficheiro");
  expect(inspected()).toContain("só de A");
  await press("Comparar");
  jobs = [{ ...b, status: "RUNNING" }, a, other];
  activity = { kind: "ANALYSIS", percent: 5, caseId: "c1" };
  await wait(2000);
  jobs = [b, a, other];
  activity = null;
  await wait(2000);
  expect([...document.querySelectorAll(".list button")].filter((item) => item.textContent.startsWith("/B.db"))).toHaveLength(1);
  expect(current()).toContain("/A.db");
  expect(document.querySelectorAll("[role=tabpanel]:not([hidden])")).toHaveLength(1);
});

it("keeps an open conversation when an analysis with more of them arrives, and says what is missing", async () => {
  const a = analysis({ id: "jA", path: "/A.db", artifacts: { ...none, calls: 3 }, gaps: true, wal: "UNAVAILABLE" });
  const b = analysis({ id: "jB", path: "/B.db", artifacts: { ...none, messages: 90 } });
  jobs = [a];
  parsed = { ...viewOf(a), artifactNotes: [{ code: "BACKUP_FILES_MISSING", subject: "", count: 1 }] };
  artifacts = [message({ text: "conversa de A" })];
  conversations = [
    { key: "k", address: "84", uncertain: false, name: null, people: [], names: [{ number: "84", name: "talvez Rui", own: false, uncertain: true, path: "wa.db", elsewhere: false, more: false }], peopleTotal: 0, messages: 1, calls: 0, lostMessages: 0, lostCalls: 0, firstMs: 1, lastMs: 2 },
  ];
  await openCase("EXAMINER");
  await press("Conversas");
  // Um nome de que há dúvida não aparece como certo.
  expect(document.querySelector(".talks li")?.textContent).not.toContain("talvez Rui");
  const alerts = () =>
    [...document.querySelectorAll<HTMLElement>("main [role=alert]")].filter((item) => item.closest("[hidden]") === null);
  // Leu-se em parte, falta o `-wal`, e falta um ficheiro do backup.
  expect(alerts()).toHaveLength(3);
  await later(() => {
    document.querySelector<HTMLElement>(".talks .open button")?.click();
  });
  expect(visible()).toContain("conversa de A");
  jobs = [b, a];
  activity = { kind: "VERIFICATION", percent: 5, caseId: "c1" };
  await wait(2000);
  expect(document.querySelectorAll(".pick option").length).toBeGreaterThan(1);
  expect(visible()).toContain("conversa de A");
});

it("says in every screen that the clock of the computer went back", async () => {
  licence = { installation: "1", client: "Polícia", endsMs: Date.UTC(2028, 0, 25), daysLeft: 200, clockBehindMs: Date.UTC(2027, 5, 1) };
  await openCase("LAB_MANAGER");
  const warned = () =>
    [...document.querySelectorAll<HTMLElement>("[role=alert]")].filter(
      (item) => item.closest("[hidden]") === null && item.textContent.startsWith("Este computador já marcou"),
    ).length;
  expect(warned()).toBe(1);
  await press("Cadeia de custódia");
  expect(warned()).toBe(1);
  await press("Licença");
  expect(warned()).toBe(1);
});

it("goes back to the import with the focus in it", async () => {
  imports = [{ ...sealed(), acquired: 1 }];
  await openCase("EXAMINER");
  await press("Evidência");
  await pickFile(imports[0]?.items[0]?.path ?? "");
  act(() => {
    button("Ver a importação").focus();
  });
  await press("Ver a importação");
  expect(document.activeElement?.textContent).toContain("Finalidade");
  expect(document.activeElement?.closest(".pane.right")).not.toBeNull();
});

it("does not take one file for another with the same path", async () => {
  const first = sealed();
  const [file] = first.items;
  if (!file?.evidence) throw new Error("no file");
  const one = { ...file, path: "/igual", evidence: { ...file.evidence, objectId: "oA", sha256: "aaaa" } };
  const two = { ...file, path: "/igual", evidence: { ...file.evidence, objectId: "oB", sha256: "bbbb" } };
  const bad = { ...file, path: "/mau", outcome: "FAILED" as const, reasonCode: "PERMISSION_DENIED" as const, evidence: null };
  imports = [{ ...first, total: 3, acquired: 2, failed: 1, items: [bad, one, two] }];
  moreItems = [one, two];
  await openCase("EXAMINER");
  await press("Evidência");
  await later(() => {
    document.querySelectorAll<HTMLElement>(".files tbody tr")[2]?.click();
  });
  const detail = () => document.querySelector(".pane.right")?.textContent;
  expect(detail()).toContain("bbbb");
  await press("Só os adquiridos (2)");
  expect(document.querySelectorAll(".files tbody tr")).toHaveLength(2);
  expect(detail()).toContain("bbbb");

  // Um que falhou também pode ter o caminho de um adquirido, e não passa por ele.
  imports = [{ ...first, total: 2, acquired: 1, failed: 1, items: [{ ...bad, path: "/igual" }, two] }];
  moreItems = [two];
  await openCase("EXAMINER");
  await press("Evidência");
  await press("Só os adquiridos (1)");
  await later(() => {
    document.querySelector<HTMLElement>(".files tbody tr")?.click();
  });
  expect(detail()).toContain("bbbb");
  await press("Todos (2)");
  expect(document.querySelectorAll(".files tbody tr")).toHaveLength(2);
  expect(detail()).toContain("bbbb");
});

it("does not bring back a case that was closed, or replaced, while it was being read", async () => {
  imports = [{ ...sealed(), acquired: 1 }];
  const top = () => document.querySelector(".context")?.textContent;
  const slow = { command: "list_custody", caseId: "c1", answers: [] as ((value: unknown) => void)[] };
  const finish = () =>
    later(() => {
      slow.answers.splice(0).forEach((answer) => {
        answer(custody);
      });
    });
  await openCase("EXAMINER");
  const real = invoke.getMockImplementation();
  answering([], slow);
  await press("Verificar todo o caso");
  await later(() => {
    document.querySelector<HTMLElement>("[aria-label='Fechar esta vista']")?.click();
  });
  expect(slow.answers.length).toBeGreaterThan(0);
  await finish();
  expect(menu()).not.toContain("Evidência");

  if (real) invoke.mockImplementation(real);
  verifying = false;
  activity = null;
  await openCase("EXAMINER");
  cases = [...cases, { id: "c2", number: "FS-2026-0002", status: "OPEN", header: { reference: "Outro", title: "Outro" } }];
  await press("Atualizar casos");
  answering([], slow);
  const both = invoke.getMockImplementation();
  invoke.mockImplementation(async (command, args) => {
    const reply = await both?.(command, args);
    const { caseId } = (args?.input ?? {}) as { caseId?: string };
    return command === "get_case" && caseId === "c2" ? { ...(reply as CaseView), id: "c2", number: "FS-2026-0002" } : reply;
  });
  await press("Verificar todo o caso");
  await later(() => {
    document.querySelector<HTMLElement>("[aria-label='Abrir FS-2026-0002']")?.click();
  });
  expect(top()).toContain("FS-2026-0002");
  await finish();
  expect(top()).toContain("FS-2026-0002");
});

it("lets the images of an analysis be asked for again, and says what is missing in them", async () => {
  const job = analysis({ parser: "exif", images: 3, gaps: true });
  jobs = [job];
  parsed = { ...viewOf(job), warnings: [{ code: "IMAGE_UNREADABLE", count: 1, detail: 0, gap: true }] };
  const real = invoke.getMockImplementation();
  invoke.mockImplementation((command, args) =>
    command === "get_job"
      ? Promise.reject(Object.assign(new Error(), { code: "INTERNAL_ERROR", retryAfterSeconds: null }))
      : (real?.(command, args) ?? Promise.resolve(null)),
  );
  await openCase("EXAMINER");
  await press("Imagens");
  expect(visible()).not.toContain("Aguarde…");
  const alerts = () =>
    [...document.querySelectorAll<HTMLElement>("main [role=alert]")].filter((item) => item.closest("[hidden]") === null).length;
  expect(alerts()).toBe(2);
  if (real) invoke.mockImplementation(real);
  await pressHere("Tentar outra vez");
  expect(visible()).toContain("Uma imagem não se conseguiu ler do cofre");
  expect(alerts()).toBe(2);
});

it("does not offer to analyse what was voided, nor to mark in a closed case", async () => {
  const voided = { by: "Ana (ana)", at: "2026-12-23T10:00:00Z", reason: "engano" };
  const path = sealed().items[0]?.path ?? "";
  const offers = (label: string) =>
    [...document.querySelectorAll("button")].filter((item) => item.textContent === label).length;
  imports = [{ ...sealed(), acquired: 1 }];
  await openCase("EXAMINER");
  await press("Evidência");
  await pickFile(path);
  expect(offers("Analisar")).toBe(1);
  imports = [{ ...sealed(), acquired: 1, voided }];
  await openCase("EXAMINER");
  await press("Evidência");
  await pickFile(path);
  expect(offers("Verificar")).toBe(1);
  expect(offers("Analisar")).toBe(0);

  const job = analysis({ artifacts: { ...none, messages: 1 } });
  jobs = [job];
  parsed = viewOf(job);
  artifacts = [message({ textNote: "RECOVERED" }), message({ id: 2, textNote: "PARTIAL" })];
  await openCase("EXAMINER");
  await press("Análises por ficheiro");
  expect(offers("Marcar")).toBeGreaterThan(0);
  expect(visible()).toContain("Texto incerto");
  expect(visible()).toContain("Pode faltar conteúdo");
  cases = cases.map((item) => ({ ...item, status: "CLOSED" }));
  await press("Casos");
  await press("Atualizar casos");
  await press("Abrir");
  await press("Análises por ficheiro");
  expect(inspected()).not.toBe("");
  expect(offers("Marcar")).toBe(0);
});

/** Os dias que estes registos têm, a contar de 1970. */
const dayOf = (date: string) => Date.parse(`${date}T00:00:00Z`) / 86_400_000;
const bars = () =>
  [...document.querySelectorAll<HTMLButtonElement>("button.column")].filter((bar) => bar.closest("[hidden]") === null);
const pick = (index: number) =>
  act(async () => {
    bars()[index]?.click();
    await vi.advanceTimersByTimeAsync(0);
  });
const asked = (command: string) => invoke.mock.calls.filter(([name]) => name === command).at(-1)?.[1]?.input;

it("counts by month, opens the days of one and then the records of a day, all in UTC", async () => {
  jobs = [analysis()];
  imports = [sealed()];
  const all = [
    { day: dayOf("2026-03-01"), counts: { messages: 40, calls: 0 } },
    { day: dayOf("2026-03-31"), counts: { messages: 2, calls: 1 } },
    { day: dayOf("2026-08-10"), counts: { messages: 0, calls: 5 } },
  ];
  linked = ({ fromMs, untilMs }) => {
    const days = all.filter(
      ({ day }) => (fromMs === null || day * 86_400_000 >= fromMs) && (untilMs === null || day * 86_400_000 < untilMs),
    );
    const counts = { messages: 0, calls: 0 };
    for (const one of days) {
      counts.messages += one.counts.messages;
      counts.calls += one.counts.calls;
    }
    return { ...unlinked, counts, days, undated: 7, lostTotal: 3, copies: 1, daysLeft: 0, repeated: 1 };
  };
  await openCase("REVIEWER");
  expect(calls("list_links")).toBe(0);
  await press("Linha do tempo");
  expect(asked("list_links")).toEqual({
    caseId: "c1",
    sessionId: null,
    application: null,
    fromMs: null,
    untilMs: null,
    link: null,
    skip: 0,
  });
  expect(visible()).toContain("Na base: 42 mensagens e 6 chamadas");
  expect(visible()).toContain("7 sem data: contaram, mas não têm dia nem hora");
  expect(visible()).toContain("3 apagadas ou antigas não contaram aqui");
  expect(visible()).toContain("1 tem um registo igual noutra base do caso");
  expect(visible()).toContain("1 análise ficou de fora");
  expect(visible()).toContain("O desvio do relógio do telefone é desconhecido");
  // De março a agosto: um mês sem nada também tem a sua coluna.
  expect(bars().map((bar) => bar.getAttribute("aria-label"))).toEqual([
    "março de 2026: 42 mensagens e 1 chamada",
    "abril de 2026: 0 mensagens e 0 chamadas",
    "maio de 2026: 0 mensagens e 0 chamadas",
    "junho de 2026: 0 mensagens e 0 chamadas",
    "julho de 2026: 0 mensagens e 0 chamadas",
    "agosto de 2026: 0 mensagens e 5 chamadas",
  ]);
  // Só uma se alcança com o Tab; às outras chega-se com as setas.
  expect(bars().map((bar) => bar.tabIndex)).toEqual([0, -1, -1, -1, -1, -1]);
  act(() => {
    bars()[0]?.focus();
    bars()[0]?.dispatchEvent(new KeyboardEvent("keydown", { key: "ArrowRight", bubbles: true }));
  });
  expect(document.activeElement).toBe(bars()[1]);
  // Um período sem nada não tem o que mostrar.
  await pick(1);
  expect(calls("list_links")).toBe(1);

  await pick(0);
  expect(asked("list_links")).toMatchObject({ fromMs: Date.UTC(2026, 2, 1), untilMs: Date.UTC(2026, 3, 1) });
  const shownForm = () => formOf("Contar");
  expect(shownForm().querySelector<HTMLInputElement>("[name=from]")?.value).toBe("2026-03-01");
  expect(shownForm().querySelector<HTMLInputElement>("[name=to]")?.value).toBe("2026-03-31");
  expect(bars()).toHaveLength(31);
  expect(visible()).toContain("7 sem data: não contaram, porque se pediram datas");

  searched = { ...nothing, total: 3, found: [found({ id: 1, text: "bom dia" }), found({ id: 2 })] };
  await pick(30);
  expect(asked("search_artifacts")).toEqual({
    caseId: "c1",
    text: "",
    person: "",
    fromMs: Date.UTC(2026, 2, 31),
    untilMs: Date.UTC(2026, 3, 1),
    application: null,
    sessionId: null,
    kind: null,
    lost: false,
    marked: false,
    skip: 0,
  });
  expect(document.activeElement?.textContent).toBe("31 de março de 2026, em UTC: 3");
  expect(bars()[30]?.getAttribute("aria-pressed")).toBe("true");
  expect(records()).toHaveLength(2);
  expect(visible()).toContain("bom dia");
  expect(visible()).not.toContain("mudaram entretanto");
  searched = { ...nothing, total: 4, found: [found({ id: 3 })] };
  await pressHere("Mostrar mais (faltam 1)");
  expect(asked("search_artifacts")).toMatchObject({ skip: 2 });
  expect(visible()).toContain("mudaram entretanto");

  await pressHere("Limpar filtros");
  expect(bars()).toHaveLength(6);
  expect(records()).toHaveLength(0);
  expect(shownForm().querySelector<HTMLInputElement>("[name=from]")?.value).toBe("");

  // Escolher um mês não traz os dias que se tinham deixado de fora.
  fill("Contar", "from", "2026-03-15");
  await pressHere("Contar");
  expect(bars()[0]?.getAttribute("aria-label")).toBe("março de 2026: 2 mensagens e 1 chamada");
  await pick(0);
  expect(asked("list_links")).toMatchObject({ fromMs: Date.UTC(2026, 2, 15), untilMs: Date.UTC(2026, 3, 1) });
});

it("does not put the records of a day under a count that was asked for meanwhile", async () => {
  imports = [sealed()];
  linked = () => ({
    ...unlinked,
    counts: { messages: 1, calls: 0 },
    days: [{ day: dayOf("2026-03-01"), counts: { messages: 1, calls: 0 } }],
  });
  await openCase("REVIEWER");
  await press("Linha do tempo");
  let answer: (view: SearchView) => void = () => undefined;
  searched = new Promise<SearchView>((done) => {
    answer = done;
  }) as unknown as SearchView;
  await pick(0);
  await pressHere("Limpar filtros");
  await act(async () => {
    answer({ ...nothing, total: 1, found: [found({ id: 1 })] });
    await vi.advanceTimersByTimeAsync(0);
  });
  expect(records()).toHaveLength(0);
  searched = nothing;
});

it("shows who communicated with whom and the records that prove it", async () => {
  jobs = [analysis()];
  imports = [sealed()];
  const link = (person: string | null, other: string, changes: Partial<LinkView> = {}): LinkView => ({
    link: { sessionId: "s1", application: "WHATSAPP", person, other },
    group: false,
    name: null,
    names: [],
    counts: { messages: 3, calls: 0 },
    outgoing: 1,
    incoming: 1,
    firstMs: 1_700_000_000_000,
    lastMs: null,
    ...changes,
  });
  const many = [
    link(null, "+258841234567", {
      counts: { messages: 9, calls: 2 },
      outgoing: 6,
      incoming: 4,
      names: [
        {
          number: "+258841234567",
          name: "Exemplo",
          own: false,
          uncertain: false,
          path: "/contacts2.db",
          elsewhere: false,
          more: false,
        },
      ],
    }),
    link("+258840000001", "1234@g.us", { group: true, name: "Grupo" }),
    ...Array.from({ length: 20 }, (_, index) => link(null, `+2588200000${String(index + 10)}`)),
  ];
  const view: LinksView = {
    ...unlinked,
    total: 23,
    counts: { messages: 80, calls: 2 },
    nobody: 4,
    noContact: 6,
    undated: 777,
    links: many,
    days: [{ day: dayOf("2026-03-01"), counts: { messages: 9, calls: 2 } }],
  };
  linked = (input) => {
    if (input.link !== null)
      return {
        ...view,
        total: 1,
        counts: { messages: 9, calls: 2 },
        nobody: 0,
        links: [many[0] ?? link(null, "")],
        found: [found({ id: input.skip + 1, text: `registo ${String(input.skip)}` })],
      };
    return input.skip === 0 ? view : { ...view, links: [link(null, "+258829999999")] };
  };
  await openCase("REVIEWER");
  await press("Ligações");
  const rows = () => [...document.querySelectorAll<HTMLElement>(".ties tbody tr")];
  expect(visible()).toContain("23 ligações");
  expect(visible()).toContain("4 sem pessoa conhecida");
  expect(visible()).toContain("6 não são comunicações");
  expect(visible()).toContain("777 sem data");
  // Em UTC, como os dias que se pedem.
  expect(rows()[0]?.textContent).toContain("14/11/23, 22:13");
  expect(rows()[0]?.textContent).toContain("Este telefone Exemplo (+258841234567)");
  expect(rows()[1]?.textContent).toContain("+258840000001");
  expect(rows()[1]?.textContent).toContain("Grupo (1234@g.us)");
  expect(visible()).toContain("Sem se saber o sentido1");
  act(() => {
    rows()[0]?.focus();
    rows()[0]?.dispatchEvent(new KeyboardEvent("keydown", { key: "ArrowDown", bubbles: true }));
  });
  expect(document.activeElement).toBe(rows()[1]);
  expect(rows()[1]?.getAttribute("aria-selected")).toBe("true");
  expect(visible()).toContain("Contam só as mensagens desta pessoa para o grupo");
  await pressHere("Mostrar mais (faltam 1)");
  expect(asked("list_links")).toMatchObject({ skip: 22 });
  expect(rows()).toHaveLength(23);

  // O desenho diz quantas deixou de fora, e escolher nele é escolher na tabela.
  await pressHere("Desenho");
  expect(document.querySelectorAll(".tie")).toHaveLength(20);
  expect(visible()).toContain("As 20 ligações com mais registos. Ficaram de fora 3, que estão na tabela.");
  act(() => {
    document.querySelector(".tie")?.dispatchEvent(new MouseEvent("click", { bubbles: true }));
  });
  await pressHere("Tabela");
  expect(rows()[0]?.getAttribute("aria-selected")).toBe("true");

  await pressHere("Ver os registos (11)");
  expect(asked("list_links")).toMatchObject({ link: many[0]?.link, skip: 0 });
  expect(document.activeElement?.textContent).toBe("Este telefone e Exemplo (+258841234567)");
  expect(visible()).toContain("Na base: 9 mensagens e 2 chamadas");
  expect(visible()).toContain("777 sem data");
  expect(records()).toHaveLength(1);
  await pressHere("Mostrar mais (faltam 10)");
  expect(asked("list_links")).toMatchObject({ skip: 1 });
  expect(records()).toHaveLength(2);
  await pressHere("Voltar às ligações");
  expect(document.activeElement?.textContent).toBe("23 ligações");
  expect(rows()[0]?.getAttribute("aria-selected")).toBe("true");

  // Uma análise que acabou entretanto muda as contas: não se junta uma página de outras.
  linked = (input) => ({ ...view, counts: { messages: 81, calls: 2 }, links: input.skip === 0 ? many : [] });
  await pressHere("Limpar filtros");
  linked = () => ({ ...view, counts: { messages: 90, calls: 2 }, links: [link(null, "+258829999999")] });
  await pressHere("Mostrar mais (faltam 1)");
  expect(visible()).toContain("mudaram entretanto");
  expect(rows()).toHaveLength(22);

  // Contou, mas de ninguém que se conheça: diz-se, e não que não há nada analisado.
  linked = () => ({ ...unlinked, counts: { messages: 500, calls: 0 }, nobody: 500 });
  await pressHere("Limpar filtros");
  expect(visible()).toContain("500 sem pessoa conhecida");
  expect(visible()).toContain("não prova que alguém comunicou");
  expect(visible()).not.toContain("Ainda não há mensagens");
});

const known = (changes: Partial<FileIdentityView> = {}): FileIdentityView => ({
  category: "IMAGE",
  format: "JPEG",
  mime: "image/jpeg",
  partial: false,
  encryption: "NOT_SEEN",
  proof: null,
  nameMatch: "MATCH",
  ...changes,
});

/** O campo de um filtro da evidência. */
const filterField = (name: string) => {
  const found = document.querySelector<HTMLInputElement>(`form.filters [name=${name}]`);
  if (!found) throw new Error(`no filter ${name}`);
  return found;
};

/** O último pedido ao catálogo. */
const lastFiles = () => invoke.mock.calls.filter(([name]) => name === "list_files").at(-1)?.[1];

it("finds files of the whole case by what they are, and says what it could not look at", async () => {
  const first = sealed();
  const [item] = first.items;
  if (!item?.evidence) throw new Error("no file");
  const evidence = item.evidence;
  const file = (entry: number, name: string, changes: Partial<FileView> = {}): FileView => ({
    entry,
    sessionId: "i1",
    item: {
      ...item,
      path: `/origem/${name}`,
      evidence: { ...evidence, objectId: `f${String(entry)}`, identity: known(), unreadable: false },
    },
    copies: 0,
    incomparable: null,
    hashLists: [],
    ...changes,
  });
  const hidden = file(1, "semnome", { copies: 1 });
  const odd = file(2, "conta.pdf", { sessionId: "i2" });
  if (odd.item.evidence) {
    odd.item.evidence.identity = known({ nameMatch: "MISMATCH", encryption: "ENCRYPTED", category: "ARCHIVE", format: "ZIP", mime: "application/zip" });
  }
  listFiles = ({ copiesOf, after }) =>
    copiesOf !== null
      ? { total: 2, unidentified: 0, incomparable: null, files: [hidden, { ...hidden, entry: 9, sessionId: "i2", item: { ...hidden.item, path: "/outra/igual", evidence: { ...evidence, objectId: "f9" } } }] }
      : { total: 2, unidentified: 3, incomparable: null, files: after === 0 ? [hidden] : [odd] };
  imports = [first, { ...first, acquired: 1, sessionId: "i2", sourceDescription: "Cartão" }];
  await openCase("REVIEWER");
  await press("Evidência");
  expect(calls("list_files")).toBe(0);

  await press("Todas as importações");
  const asked = { caseId: "c1", sessionId: null, category: null, name: "", mismatched: false, encryption: null, copied: false, hashLists: null, copiesOf: null };
  expect(lastFiles()).toEqual({ input: { ...asked, after: 0, limit: 1 } });
  const shown = () => document.querySelector(".pane.center")?.textContent ?? "";
  expect(shown()).toContain("2 ficheiros encontrados");
  expect(shown()).toContain("Faltam identificar 3 ficheiros");
  expect(shown()).toContain("1 cópia");
  await press("Mostrar mais (faltam 1)");
  expect(lastFiles()).toEqual({ input: { ...asked, after: 1, limit: 1 } });
  expect(shown()).toContain("Extensão diferente");
  expect(shown()).toContain("Cifrado");
  expect(shown()).toContain("Cartão");
  expect(document.querySelectorAll(".files tbody tr")).toHaveLength(2);

  // O conteúdo diz que é uma imagem, sem o nome o dizer. As cópias vêm com a sua origem.
  await pickFile("/origem/semnome");
  await wait(300);
  const right = () => document.querySelector(".pane.right")?.textContent ?? "";
  expect(right()).toContain("JPEG (image/jpeg)");
  expect(document.querySelector(".detail button[aria-pressed]")).not.toBeNull();
  expect(right()).toContain("Há outro ficheiro igual a este no caso");
  expect(right()).toContain("/outra/igual");
  expect(right()).toContain("Cartão");
  expect(right()).not.toContain("Analisar");

  filterField("name").value = "conta";
  filterField("category").value = "ARCHIVE";
  filterField("encryption").value = "ENCRYPTED";
  filterField("mismatched").checked = true;
  filterField("copied").checked = true;
  await press("Procurar");
  expect(lastFiles()).toEqual({
    input: { ...asked, name: "conta", category: "ARCHIVE", encryption: "ENCRYPTED", mismatched: true, copied: true, after: 0, limit: 1 },
  });
  await press("Limpar filtros");
  expect(filterField("name").value).toBe("");
  expect(filterField("copied").checked).toBe(false);
  expect(lastFiles()).toEqual({ input: { ...asked, after: 0, limit: 1 } });

  // Dentro de uma importação, o filtro é só dela, e sem ele volta a lista de sempre.
  await pickImport(1);
  const before = calls("list_files");
  expect(shown()).toContain("Lista de ficheiros");
  await press("Procurar");
  expect(calls("list_files")).toBe(before + 1);
  expect(lastFiles()).toEqual({ input: { ...asked, sessionId: "i2", after: 0, limit: 1 } });
  await press("Limpar filtros");
  expect(shown()).toContain("Lista de ficheiros");
});

it("never says that a file has no copies when it could not compare it", async () => {
  const item = sealed();
  const [file] = item.items;
  if (!file) throw new Error("no file");
  imports = [item];
  for (const [incomparable, says] of [
    [null, "Não há outro ficheiro igual"],
    ["ENCRYPTED_BACKUP", "backup cifrado de iPhone"],
    ["UNOPENED_BACKUP", "por abrir"],
  ] as const) {
    listFiles = () => ({
      total: 1,
      unidentified: 0,
      incomparable: null,
      files: [{ entry: 1, sessionId: "i1", item: file, copies: 0, incomparable, hashLists: [] }],
    });
    await openCase("REVIEWER");
    await press("Evidência");
    await pickFile("/origem/chat.db");
    await wait(300);
    const text = document.querySelector(".pane.right")?.textContent ?? "";
    expect(text).toContain(says);
    expect(text.includes("Não há outro ficheiro igual")).toBe(incomparable === null);
  }
});

it("marks a file with a note, whether or not it was identified, and only for those who may", async () => {
  const item = sealed();
  const evidence = item.items[0]?.evidence;
  if (!evidence) throw new Error("no file");
  const mark = { note: "antiga", by: "Rui (rui)", at: "2026-12-29T09:00:00Z" };
  imports = [{ ...item, items: item.items.map((file) => ({ ...file, evidence: { ...evidence, bookmark: mark } })) }];
  const right = () => document.querySelector(".pane.right")?.textContent ?? "";
  const flags = () => document.querySelectorAll(".files [aria-label=Marcados]").length;
  const open = async (role: Parameters<typeof openCase>[0]) => {
    await openCase(role);
    await press("Evidência");
    await pickFile("/origem/chat.db");
  };
  await open("REVIEWER");
  expect(right()).toContain("Marcado. antiga");
  expect(right()).toContain("Por identificar");
  expect(right()).not.toContain("Mudar a nota");
  expect(flags()).toBe(1);

  await open("EXAMINER");
  await press("Mudar a nota");
  fill("Guardar", "note", "nova");
  await press("Guardar");
  expect(invoke).toHaveBeenCalledWith("bookmark_file", {
    input: { caseId: "c1", objectId: "o1", marked: true, note: "nova" },
  });
  expect(right()).toContain("Marcado. nova");
  expect(right()).toContain("Por Ana (ana)");
  await press("Tirar a marca");
  expect(right()).toContain("Sem marca.");
  expect(flags()).toBe(0);
  expect(calls("bookmark")).toBe(0);

  // De uma importação anulada não se vê nem se põe.
  imports = imports.map((one) => ({ ...one, voided: { by: "Rui (rui)", at: mark.at, reason: "Engano" } }));
  await open("EXAMINER");
  expect(right()).toContain("SHA-256");
  expect(right()).not.toContain("Marcado");
  expect(flags()).toBe(0);
});

/** Com ficheiros selados, há o que filtrar. */
const filled = (): ImportView => ({ ...sealed(), acquired: 1 });
/** Um ficheiro dela no catálogo. */
const listed = (entry: number): FileView => {
  const [item] = sealed().items;
  if (!item) throw new Error("no file");
  return { entry, sessionId: "i1", item: { ...item, path: `/origem/${String(entry)}` }, copies: 0, incomparable: null, hashLists: [] };
};
const listing = () => document.querySelector(".pane.center")?.textContent ?? "";

it("says how many files the search for copies cannot compare, with or without results", async () => {
  imports = [filled()];
  await openCase("REVIEWER");
  await press("Evidência");
  for (const [files, incomparable, says] of [
    [[], 2, "Não se podem comparar 2 ficheiros"],
    [[listed(1)], 1, "Não se pode comparar 1 ficheiro"],
    [[listed(1)], 0, null],
  ] as const) {
    listFiles = () => ({ total: files.length, unidentified: 0, incomparable, files: [...files] });
    filterField("copied").checked = true;
    await press("Procurar");
    expect(listing()).toContain(files.length === 0 ? "Nenhum ficheiro serve" : "1 ficheiro encontrado");
    if (says === null) expect(listing()).not.toContain("comparar");
    else expect(listing()).toContain(says);
  }
});

it("finds the files of a list of hashes and never says what they are", async () => {
  const list = (id: string, name: string, changes: Partial<HashListView> = {}): HashListView => ({
    id,
    name,
    version: null,
    origin: "Laboratório",
    sha256: "ab12",
    hashes: 1200,
    repeated: 3,
    invalid: 2,
    addedBy: "Rui (rui)",
    addedAt: "2026-12-29T09:00:00Z",
    used: true,
    ...changes,
  });
  const old = list("h1", "Antiga", { version: "2025" });
  hashLists = [old, list("h2", "Nova"), list("h3", "Largada", { used: false })];
  const within = [{ id: "h1", name: "Antiga", version: "2025" }];
  listFiles = ({ hashLists: wanted }) => ({
    ...NO_FILES,
    total: 1,
    incomparable: wanted && 4,
    files: [{ ...listed(1), hashLists: within }],
  });
  imports = [filled()];
  const left = () => document.querySelector(".pane.left")?.textContent ?? "";
  const right = () => document.querySelector(".pane.right")?.textContent ?? "";
  await openCase("REVIEWER");
  await press("Evidência");
  // Quem só vê sabe das listas, e não as muda.
  expect(left()).toContain("Antiga (2025): 1200 hashes");
  expect(left()).toContain("3 linhas repetidas. 2 linhas que não são um SHA-256");
  expect(left()).toContain("Já não se usa");
  expect(left()).not.toContain("Deixar de usar");
  expect(left()).not.toContain("Juntar uma lista");
  const choices = [...document.querySelectorAll("form.filters [name=hashList] option")];
  expect(choices.map((option) => option.textContent)).toEqual(["Todas", "Os que estão numa lista qualquer", "Antiga (2025)", "Nova"]);

  filterField("hashList").value = "ANY";
  await press("Procurar");
  expect(lastFiles()).toMatchObject({ input: { hashLists: ["h1", "h2"] } });
  filterField("hashList").value = "h1";
  await press("Procurar");
  expect(lastFiles()).toMatchObject({ input: { hashLists: ["h1"] } });
  expect(listing()).toContain("Na lista Antiga (2025)");
  expect(listing()).toContain("Não se podem comparar 4 ficheiros");
  await pickFile("/origem/1");
  await wait(300);
  expect(right()).toContain("Está na lista Antiga (2025).");
  expect(right()).not.toContain("nenhuma lista");

  await openCase("EXAMINER");
  await press("Evidência");
  filterField("hashList").value = "h1";
  await press("Procurar");
  await pickFile("/origem/1");
  hashLists = [{ ...old, used: false }, list("h2", "Nova")];
  listFiles = () => ({ ...NO_FILES, total: 1, files: [listed(1)] });
  await press("Deixar de usar");
  expect(invoke).toHaveBeenCalledWith("use_hash_list", { input: { caseId: "c1", listId: "h1", used: false } });
  // Um filtro por uma lista que já não se usa não fica posto.
  expect(lastFiles()).toMatchObject({ input: { hashLists: null } });
  expect(filterField("hashList").value).toBe("");
  await wait(300);
  expect(right()).toContain("Não está em nenhuma lista em uso. Isso não diz nada sobre o ficheiro.");
});

it("keeps the filter chosen while a list of hashes was being added, and never one that leaves it out", async () => {
  const list = (id: string): HashListView => ({
    id, name: id, version: null, origin: "X", sha256: "ab12", hashes: 1, repeated: 0, invalid: 0, addedBy: "Rui (rui)", addedAt: "2026-12-29T09:00:00Z", used: true,
  });
  const submit = "Escolher o ficheiro da lista";
  const base = invoke.getMockImplementation();
  for (const [chosen, left] of [
    ["ANY", null],
    ["h2", ["h2"]],
  ] as const) {
    hashLists = [list("h1"), list("h2")];
    imports = [filled(), { ...filled(), sessionId: "i2" }];
    let done: () => void = () => undefined;
    invoke.mockImplementation((command, args) =>
      command === "add_hash_list" || !base
        ? new Promise((resolve) => {
            done = () => {
              hashLists = [...hashLists, list("h3")];
              resolve(list("h3"));
            };
          })
        : base(command, args),
    );
    await openCase("EXAMINER");
    await press("Evidência");
    await press(submit);
    // Enquanto se guarda, escolhe-se outra importação e um filtro.
    await pickImport(1);
    filterField("hashList").value = chosen;
    await press("Procurar");
    done();
    await wait(0);
    expect(lastFiles()).toMatchObject({ input: { sessionId: "i2", hashLists: left } });
    expect(filterField("hashList").value).toBe(left === null ? "" : chosen);
  }
});

it("shows a list of hashes that came in while the screen was made again", async () => {
  const list: HashListView = { id: "h3", name: "Tardia", version: null, origin: "X", sha256: "ab12", hashes: 1, repeated: 0, invalid: 0, addedBy: "Rui (rui)", addedAt: "2026-12-29T09:00:00Z", used: true };
  imports = [filled()];
  await openCase("EXAMINER");
  await press("Evidência");
  const base = invoke.getMockImplementation();
  let done: () => void = () => undefined;
  invoke.mockImplementation((command, args) =>
    command === "add_hash_list" || !base
      ? new Promise((resolve) => {
          done = () => {
            hashLists = [list];
            // O caso relê-se do processo, e nunca vem o mesmo objeto.
            imports = [filled()];
            resolve(list);
          };
        })
      : base(command, args),
  );
  await press("Escolher o ficheiro da lista");
  const before = document.querySelector(".pane.left");
  await press("Verificar todo o caso");
  expect(document.querySelector(".pane.left")).not.toBe(before);
  done();
  await wait(0);
  expect(document.querySelector(".pane.left")?.textContent).toContain("Tardia");
});

it("always shows how many lines of a list of hashes were refused", async () => {
  imports = [filled()];
  await openCase("EXAMINER");
  await press("Evidência");
  const base = invoke.getMockImplementation();
  const list: HashListView = { id: "h1", name: "Nova", version: null, origin: "X", sha256: "ab12", hashes: 1, repeated: 0, invalid: 999_999, addedBy: "Ana (ana)", addedAt: "2026-12-29T09:00:00Z", used: true };
  invoke.mockImplementation((command, args) => {
    if (command !== "add_hash_list" && base) return base(command, args);
    hashLists = [list];
    return Promise.resolve(list);
  });
  await press("Escolher o ficheiro da lista");
  const says = /Nova: 1 hash\. 999\s999 linhas não serviram/;
  const seen = (selector: string) => [...document.querySelectorAll(`.pane.left ${selector}`)].map((one) => one.textContent).join("|");
  expect(seen("summary")).toMatch(says);
  expect(seen("[role=status]")).toMatch(says);
});

it("says why a list of hashes was refused, and what to look for in it", () => {
  const kind = errorText({ code: "HASH_LIST_OF_ANOTHER_KIND", retryAfterSeconds: null });
  expect(kind).toContain("Basta uma");
  expect(kind).toContain("SHA-256 cortado");
  const none = errorText({ code: "INVALID_HASH_LIST", retryAfterSeconds: null });
  expect(none).toContain("sha256sum");
  expect(none).toContain("MD5");
});

it("says that a file cannot be compared with the lists of hashes", async () => {
  hashLists = [
    { id: "h1", name: "Nova", version: null, origin: "X", sha256: "ab12", hashes: 1, repeated: 0, invalid: 0, addedBy: "Rui (rui)", addedAt: "2026-12-29T09:00:00Z", used: true },
  ];
  imports = [filled()];
  for (const [incomparable, says] of [
    ["ENCRYPTED_BACKUP", "Não se pode comparar com as listas."],
    ["UNOPENED_BACKUP", "Se estiver, não se pode comparar com as listas."],
  ] as const) {
    listFiles = () => ({ ...NO_FILES, total: 1, files: [{ ...listed(1), item: filled().items[0] ?? listed(1).item, incomparable }] });
    await openCase("REVIEWER");
    await press("Evidência");
    await pickFile("/origem/chat.db");
    await wait(300);
    const right = document.querySelector(".pane.right")?.textContent ?? "";
    expect(right).toContain(says);
    expect(right).not.toContain("nenhuma lista");
  }
});

it("adds a list of hashes, and keeps what was written when nothing came in", async () => {
  imports = [filled()];
  await openCase("EXAMINER");
  await press("Evidência");
  const submit = "Escolher o ficheiro da lista";
  const rest = invoke.getMockImplementation();
  let answer: () => Promise<unknown> = () => Promise.resolve(null);
  invoke.mockImplementation((command, args) => 
    command === "add_hash_list" || !rest ? answer() : rest(command, args),
  );
  fill(submit, "name", "Nova");
  fill(submit, "origin", "Laboratório");
  const written = () => document.querySelector<HTMLInputElement>(".pane.left input[name=name]")?.value;
  const before = calls("list_hash_lists");
  await press(submit);
  expect(invoke).toHaveBeenCalledWith("add_hash_list", {
    input: { caseId: "c1", name: "Nova", version: "", origin: "Laboratório" },
  });
  expect(written()).toBe("Nova");
  answer = () => Promise.reject(Object.assign(new Error(), { code: "HASH_LIST_OF_ANOTHER_KIND", retryAfterSeconds: null }));
  await press(submit);
  expect(document.querySelector(".pane.left")?.textContent).toContain("como MD5 ou SHA-1");
  expect(written()).toBe("Nova");
  expect(calls("list_hash_lists")).toBe(before);

  const list: HashListView = { id: "h1", name: "Nova", version: null, origin: "Laboratório", sha256: "ab12", hashes: 1, repeated: 0, invalid: 0, addedBy: "Ana (ana)", addedAt: "2026-12-29T09:00:00Z", used: true };
  answer = () => {
    hashLists = [list];
    return Promise.resolve(list);
  };
  await press(submit);
  expect(document.querySelector(".pane.left")?.textContent).toContain("Nova: 1 hash");
  expect(written()).toBe("");
  expect(document.querySelector("form.filters [name=hashList]")).not.toBeNull();
});

it("never shows filters that are not applied", async () => {
  const first = filled();
  imports = [first, { ...first, sessionId: "i2" }];
  await openCase("REVIEWER");
  await press("Evidência");
  const filter = async () => {
    filterField("name").value = "conta";
    filterField("mismatched").checked = true;
    await press("Procurar");
    // Quem procura continua a ver o que pediu, no mesmo formulário.
    expect(filterField("name").value).toBe("conta");
    expect(lastFiles()).toMatchObject({ input: { name: "conta", mismatched: true } });
  };
  const cleared = () => {
    expect(filterField("name").value).toBe("");
    expect(filterField("mismatched").checked).toBe(false);
  };
  await press("Todas as importações");
  await filter();
  await press("Todas as importações");
  expect(lastFiles()).toMatchObject({ input: { name: "", mismatched: false } });
  cleared();
  await pickImport(0);
  await filter();
  await pickImport(0);
  expect(listing()).toContain("Lista de ficheiros");
  cleared();
});

it("keeps the failure of one search away from the next", async () => {
  imports = [filled()];
  await openCase("REVIEWER");
  await press("Evidência");
  const failure = () => document.querySelector(".pane.center [role=alert]");
  listFiles = () => Promise.reject(Object.assign(new Error(), { code: "INTERNAL_ERROR", retryAfterSeconds: null }));
  await press("Procurar");
  expect(failure()).not.toBeNull();
  // Sem nada para dizer, não fica um título vazio.
  expect(document.querySelector(".pane.center h5:not([hidden])")).toBeNull();

  let answer: (view: FilesView) => void = () => undefined;
  listFiles = () => new Promise((resolve) => (answer = resolve));
  await press("Procurar");
  expect(failure()).toBeNull();
  expect(document.querySelector(".pane.center h5:not([hidden])")?.textContent).toContain("Aguarde");
  answer({ ...NO_FILES, total: 1, files: [listed(1)] });
  await wait(0);
  expect(listing()).toContain("1 ficheiro encontrado");
  expect(listing()).not.toContain("Aguarde");
});

it("reads again in one request all that was in sight, and says that it is working", async () => {
  activity = { kind: "IDENTIFICATION", percent: 0, caseId: "c1" };
  imports = [filled()];
  const all = Array.from({ length: 130 }, (_, index) => listed(index + 1));
  const page = ({ after, limit }: FilesInput): FilesView => ({
    ...NO_FILES,
    total: all.length,
    files: all.filter((file) => file.entry > after).slice(0, Math.max(limit, 50)),
  });
  listFiles = page;
  await openCase("REVIEWER");
  await press("Evidência");
  await press("Procurar");
  await press("Mostrar mais (faltam 80)");
  expect(document.querySelectorAll(".files tbody tr")).toHaveLength(100);

  let answer: () => void = () => undefined;
  listFiles = (input) =>
    new Promise((resolve) => {
      answer = () => {
        resolve(page(input));
      };
    });
  const before = calls("list_files");
  imports = [filled()];
  activity = { kind: "IDENTIFICATION", percent: 30, caseId: "c1" };
  await wait(2000);
  expect(calls("list_files")).toBe(before + 1);
  expect(lastFiles()).toMatchObject({ input: { after: 0, limit: 100 } });
  // O que já se via continua à vista, e o botão diz que agora não faz nada.
  expect(document.querySelectorAll(".files tbody tr")).toHaveLength(100);
  expect(listing()).toContain("Aguarde");
  expect(button("Mostrar mais (faltam 30)").getAttribute("aria-disabled")).toBe("true");
  await press("Mostrar mais (faltam 30)");
  expect(calls("list_files")).toBe(before + 1);

  answer();
  await wait(0);
  expect(calls("list_files")).toBe(before + 1);
  expect(document.querySelectorAll(".files tbody tr")).toHaveLength(100);
  expect(listing()).not.toContain("Aguarde");
  listFiles = page;
  await press("Mostrar mais (faltam 30)");
  expect(document.querySelectorAll(".files tbody tr")).toHaveLength(130);
});

/** Um ficheiro selado, com este nome. */
const stored = (entry: number, path: string, original: string | null = null): FileView => {
  const [item] = sealed().items;
  if (!item?.evidence) throw new Error("no file");
  const evidence = { ...item.evidence, objectId: `f${String(entry)}`, identity: known() };
  return {
    entry,
    sessionId: "i1",
    item: { ...item, path, original, evidence },
    copies: 0,
    incomparable: null,
    hashLists: [],
  };
};
const snapped: ImageView = {
  objectId: "f7",
  path: "/origem/praia.jpg",
  original: null,
  number: 1,
  state: "READ",
  format: "JPEG",
  tags: 3,
  takenRaw: "2025:03:07 18:21:05",
  takenKind: "ORIGINAL",
  takenOffset: "+02:00",
  takenMs: 1_741_364_465_000,
  gpsMs: null,
  place: null,
  altitude: null,
  make: null,
  model: null,
  software: null,
};
const noFiles = {
  total: 0,
  withoutZone: 0,
  withoutDate: 0,
  imagesUnread: 0,
  imagesUnsupported: 0,
  unidentified: 0,
  unreadable: 0,
  documents: null,
};

it("joins images and files to the timeline only when asked, and says what each date is", async () => {
  jobs = [analysis()];
  imports = [sealed()];
  searched = { ...nothing, total: 1, found: [found({ id: 7, text: "olá" })] };
  await openCase("EXAMINER");
  await press("Artefactos e pesquisa");
  const input = () => (lastSearch() as { input: SearchInput }).input;
  expect(input()).not.toHaveProperty("include");
  const pressed = () =>
    [...document.querySelectorAll('[role=group][aria-label="Juntar"] button')].map((one) =>
      one.getAttribute("aria-pressed"),
    );
  expect(pressed()).toEqual(["false", "false"]);

  const praia = stored(7, "/origem/praia.jpg");
  const ms = snapped.takenMs ?? 0;
  searched = {
    ...searched,
    files: {
      ...noFiles,
      total: 4,
      withoutZone: 2,
      withoutDate: 1,
      imagesUnread: 3,
      imagesUnsupported: 5,
      unidentified: 6,
      unreadable: 7,
    },
    found: [
      { type: "FILE", file: stored(8, "/b/00ab", "HomeDomain/nota.txt"), timeMs: ms + 1 },
      // Os três têm o mesmo número: são coisas diferentes.
      { type: "FILE", file: praia, timeMs: ms },
      { type: "IMAGE", file: praia, timeMs: ms, image: { ...snapped, gpsMs: ms - 3_600_000 } },
      found({ id: 7, text: "olá" }),
    ],
  };
  await pressIn("Juntar", "Imagens");
  expect(input()).toMatchObject({ include: ["RECORDS", "IMAGES"], skip: 0 });
  await pressIn("Juntar", "Ficheiros");
  expect(input()).toMatchObject({ include: ["RECORDS", "IMAGES", "FILES"] });
  expect(pressed()).toEqual(["true", "true"]);
  expect(visible()).toContain("Na base: 1; Imagens e ficheiros: 4");
  expect(visible()).toContain("2 imagens têm uma hora sem fuso");
  expect(visible()).toContain("1 imagem lida não diz quando foi tirada");
  expect(visible()).toContain("3 imagens estão por ler");
  expect(visible()).toContain("5 imagens são de um formato de que não se lê a data");
  expect(visible()).toContain("6 ficheiros estão por identificar, e pode haver imagens");
  expect(visible()).toContain("Não se conseguiram ler 7 ficheiros");

  const cells = () => records().map((row) => [...row.children].slice(2, 4).map((cell) => cell.textContent));
  expect(cells().slice(0, 3)).toEqual([
    ["Modificado", "nota.txt"],
    ["Modificado", "praia.jpg"],
    ["Tirada", "praia.jpg"],
  ]);
  expect(records().filter((row) => row.getAttribute("aria-selected") === "true")).toHaveLength(1);
  expect(visible()).toContain("A data de modificação que o backup de iPhone diz");
  await choose(1);
  expect(visible()).toContain("A data de modificação que o ficheiro tinha na origem");
  // As duas horas, e não se escolhe uma.
  await choose(2);
  expect(records()[2]?.textContent).toContain("Hora dos satélites");
  expect(visible()).toContain("não são iguais");
  expect(visible()).toContain("2025:03:07 18:21:05 +02:00, no relógio da câmara");
  expect(visible()).toContain("2025-03-07 15:21:05.000 UTC");
  // O que se marca é o objeto no cofre.
  await press("Marcar");
  fill("Guardar", "note", "esta");
  await press("Guardar");
  expect(invoke).toHaveBeenCalledWith("bookmark_file", {
    input: { caseId: "c1", objectId: "f7", marked: true, note: "esta" },
  });
  await choose(3);
  expect(visible()).toContain("Mensagem: recebida");
  searched = { ...searched, found: [{ type: "FILE", file: stored(9, "/origem/z"), timeMs: null }] };
  await press("Mostrar mais (faltam 1)");
  expect(input()).toMatchObject({ skip: 4, include: ["RECORDS", "IMAGES", "FILES"] });

  // Sem fuso, só na lista delas, com a hora que lá está.
  searched = {
    ...nothing,
    files: { ...noFiles, total: 1, withoutZone: 1 },
    found: [
      { type: "IMAGE", file: praia, timeMs: null, image: { ...snapped, takenOffset: null, takenMs: null } },
    ],
  };
  await press("Ver essas imagens");
  expect(input()).toMatchObject({ include: ["IMAGES_WITHOUT_ZONE"], skip: 0 });
  expect(records()[0]?.textContent).toMatch(/^2025:03:07 18:21:05Tirada.*Sem fuso/);
  expect(visible()).toContain("Não diz o fuso horário");
  expect(document.querySelector("[aria-label=Categorias] [aria-current=true]")?.textContent).toBe(
    "Imagens com hora sem fuso",
  );
  expect(visible()).not.toContain("Na base:");
});

it("shows where the words are in a document, and which text was not searched", async () => {
  jobs = [analysis()];
  imports = [sealed()];
  searched = { ...nothing, total: 1, found: [found({ id: 1 })] };
  await openCase("REVIEWER");
  await press("Artefactos e pesquisa");
  fill("Procurar", "text", "armazém");
  await press("Procurar");
  expect(visible()).toContain("Não se procurou nos nomes dos ficheiros");

  const totals: DocumentTotalsView = {
    read: 5,
    listed: 7,
    empty: 1,
    encrypted: 2,
    cut: 3,
    damaged: 0,
    pending: 4,
    unreadable: 1,
    unsupported: 0,
    archives: 0,
    unrecognised: 0,
    structured: 8,
  };
  searched = {
    ...nothing,
    files: { ...noFiles, total: 1, unidentified: 9, unreadable: 2, documents: totals },
    found: [
      {
        type: "DOCUMENT",
        file: stored(3, "/origem/contas.xlsx"),
        timeMs: null,
        place: { kind: "SHEET", part: 2, name: "Março" },
        excerpt: "entregar no ARMAZÉM",
      },
    ],
  };
  await pressIn("Categorias", "Nomes e documentos");
  expect(lastSearch()).toMatchObject({ input: { text: "armazém", include: ["FILES"] } });
  expect(records()[0]?.textContent).toContain("Folha 2, «Março»: entregar no ARMAZÉM");
  const missing = [...document.querySelectorAll("main .caution dl > div")].map((one) => one.textContent);
  expect(missing).toEqual([
    "Por identificar9",
    "Não se conseguiram ler3",
    "Por ler3",
    "Sem texto nenhum1",
    "Com palavra-passe2",
    "Lidos até ao limite3",
    "JSON, XML, listas de propriedades (plist) e bases SQLite: não se procurou no que têm dentro8",
    "ZIP: só se procurou nos nomes do que têm dentro7",
  ]);
  // O texto todo só se pede quando se quer.
  expect(calls("get_document")).toBe(0);
  await press("Ler o texto do ficheiro");
  expect(calls("get_document")).toBe(1);

  // Um ficheiro não é de ninguém: diz-se, e não se mostra um zero.
  fill("Procurar", "person", "Ana");
  searched = nothing;
  await press("Procurar");
  expect(visible()).toContain("não se sabe de que pessoa são");
  expect(document.querySelector("main .found h6")?.textContent).toBe(
    "Não se procurou em imagens nem em ficheiros",
  );
  expect(visible()).not.toContain("Imagens e ficheiros: 0");
  expect(visible()).toContain("Tire a pessoa e a aplicação dos filtros");
  expect(visible()).not.toContain("Nada com estes filtros");
  expect(visible()).not.toContain("escreva-o em «Pessoa»");

  // Procurou-se, e não há: agora o zero é verdade, e não se fala de registos.
  fill("Procurar", "person", "");
  searched = { ...nothing, undated: 2, files: noFiles, revision: "1" };
  await press("Procurar");
  expect(visible()).toContain("Imagens e ficheiros: 0");
  expect(visible()).toContain("Nenhuma imagem e nenhum ficheiro com estes filtros");
  expect(visible()).toContain("2 resultados sem data certa ficaram de fora");
  expect(visible()).not.toContain("na base ou apagadas");
  expect(visible()).not.toContain("escreva-o em «Pessoa»");
});

it("does not join a page of files whose order or total changed meanwhile", async () => {
  jobs = [analysis()];
  imports = [sealed()];
  searched = { ...nothing, total: 1, found: [found({ id: 1 })] };
  await openCase("REVIEWER");
  await press("Artefactos e pesquisa");
  const files = (total: number, revision: string, id: number): SearchView => ({
    ...nothing,
    files: { ...noFiles, total },
    revision,
    found: [{ type: "FILE", file: stored(id, `/origem/${String(id)}`), timeMs: id }],
  });
  searched = files(3, "a", 3);
  await pressIn("Categorias", "Nomes e documentos");
  // Mais ficheiros, ou os mesmos por outra ordem.
  for (const other of [files(4, "a", 2), files(3, "b", 2)]) {
    searched = other;
    await press("Mostrar mais (faltam 2)");
    expect(visible()).toContain("mudaram entretanto");
    expect(records()).toHaveLength(1);
  }
  searched = files(3, "a", 2);
  await press("Mostrar mais (faltam 2)");
  expect(visible()).not.toContain("mudaram entretanto");
  expect(records()).toHaveLength(2);
});

it("shows the raw time of the camera when the satellites give the place in the order", async () => {
  jobs = [analysis()];
  imports = [sealed()];
  const ms = 1_741_364_464_000;
  const image = { ...snapped, takenOffset: null, takenMs: null, gpsMs: ms };
  searched = {
    ...nothing,
    files: { ...noFiles, total: 1 },
    found: [{ type: "IMAGE", file: stored(7, "/origem/praia.jpg"), timeMs: ms, image }],
  };
  await openCase("REVIEWER");
  await press("Artefactos e pesquisa");
  expect(records()[0]?.textContent).toContain("Hora da câmara, sem fuso: 2025:03:07 18:21:05");
  expect(records()[0]?.textContent).toContain("Satélites");
});

it("tells a file that could not be read from one that was not tried", async () => {
  const first = sealed();
  const [item] = first.items;
  if (!item?.evidence) throw new Error("no file");
  item.evidence.identity = null;
  for (const [unreadable, wanted, other] of [
    [true, "Não se conseguiu ler", "Por identificar"],
    [false, "Por identificar", "Não se conseguiu ler"],
  ] as const) {
    item.evidence.unreadable = unreadable;
    imports = [first];
    await openCase("REVIEWER");
    await press("Evidência");
    await pickFile(item.path);
    expect(document.querySelector(".files .kinds")?.textContent).toBe(wanted);
    const kind = [...document.querySelectorAll(".detail dl > div")].find((one) =>
      one.textContent.startsWith("Tipo"),
    );
    expect(kind?.textContent).toContain(wanted);
    expect(kind?.textContent).not.toContain(other);
  }
});

/** Um caso com uma imagem já lida, e ela escolhida. */
const openImage = async (role: Role) => {
  imports = [sealed()];
  jobs = [analysis({ parser: "exif", images: 2 })];
  parsed = {
    job: jobs[0] ?? analysis(),
    tables: [],
    warnings: [],
    artifacts: { messages: 0, lostMessages: 0, calls: 0, lostCalls: 0, members: 0, lostMembers: 0, contacts: 0, lostContacts: 0 },
    backup: null,
    artifactNotes: [],
    images: { total: 1, dated: 0, placed: 0, withCamera: 0, bare: 1, damaged: 0 },
  };
  images = [
    {
      objectId: "o1", path: "/origem/a.jpg", original: null, number: 1, state: "READ", format: "JPEG", tags: 0,
      takenRaw: null, takenKind: null, takenOffset: null, takenMs: null, gpsMs: null, place: null,
      altitude: null, make: null, model: null, software: null,
    },
  ];
  await openCase(role);
  await press("Imagens");
};

const nothingMissing: NotComparedView = {
  flat: 0,
  unsupported: 0,
  failed: 0,
  pending: 0,
  unreadable: 0,
  noKey: 0,
  unidentified: 0,
};

const alike = (changes: Partial<SimilarView> = {}): SimilarView => ({
  state: "READ",
  compared: 4,
  missing: nothingMissing,
  limit: 10,
  total: 0,
  images: [],
  ...changes,
});

const similarCard = () => document.querySelector<HTMLElement>("[role=group][aria-label='Pormenor da imagem']")?.textContent ?? "";

// SIM-001
it("shows similar images as similar, with their distance and origin, and says what was not compared", async () => {
  await openImage("REVIEWER");
  expect(calls("list_similar_images")).toBe(0);
  const one = { sessionId: "i1", source: "Telemóvel", importedAt: "2026-12-23T10:00:00Z" };
  similar = alike({
    total: 3,
    images: [
      { ...one, objectId: "o2", path: "/origem/igual.jpg", original: null, distance: 0, identical: true },
      { ...one, objectId: "o3", path: "/origem/pequena.jpg", original: "CameraRollDomain/b.jpg", distance: 0, identical: false },
    ],
    missing: { flat: 2, unsupported: 5, failed: 1, pending: 3, unreadable: 1, noKey: 6, unidentified: 7 },
  });
  await press("Procurar parecidas no caso");
  expect(invoke).toHaveBeenCalledWith("list_similar_images", { input: { caseId: "c1", objectId: "o1", skip: 0 } });
  const found = [...document.querySelectorAll(".similar > li")].map((item) => item.textContent);
  expect(found[0]).toContain("Cópia idêntica (mesmo SHA-256)");
  // A distância zero não faz delas a mesma.
  expect(found[1]).toContain("Parecida");
  expect(found[1]).not.toContain("idêntica");
  expect(found[1]).toContain("Distância: 0 em 64");
  expect(found[1]).toContain("Importação «Telemóvel»");
  expect(found[1]).toContain("CameraRollDomain/b.jpg");
  expect(similarCard()).toContain("Parecida não quer dizer a mesma");
  for (const missing of [
    "2 imagens por comparar",
    "1 imagem que não se conseguiu ler do cofre",
    "5 imagens de um formato que não se sabe abrir, como o HEIC",
    "1 imagem estragada",
    "2 imagens quase todas da mesma cor",
    "6 imagens de um backup cifrado de iPhone, sem a chave no caso",
    "7 ficheiros por identificar",
  ])
    expect(similarCard()).toContain(missing);
  // Quem só lê não manda comparar.
  expect(similarCard()).not.toContain("Comparar 3 imagens do caso");
  await press("Mostrar mais (faltam 1)");
  expect(invoke).toHaveBeenCalledWith("list_similar_images", { input: { caseId: "c1", objectId: "o1", skip: 2 } });
});

it("compares the images of the case, can stop, and refreshes when it ends", async () => {
  await openImage("EXAMINER");
  similar = alike({ state: null, compared: 0, missing: { ...nothingMissing, pending: 9 } });
  await press("Procurar parecidas no caso");
  expect(similarCard()).toContain("Esta imagem ainda não se comparou.");
  expect(similarCard()).not.toContain("Nenhuma das imagens");
  activity = { kind: "COMPARISON", percent: 12, caseId: "c1" };
  await press("Comparar 9 imagens do caso");
  expect(invoke).toHaveBeenCalledWith("compare_images", { input: { caseId: "c1" } });
  expect(similarCard()).toContain("Há uma comparação de imagens a correr: 12%");
  await press("Parar a comparação");
  expect(invoke).toHaveBeenCalledWith("cancel_job", { input: { caseId: "c1" } });
  similar = alike({ state: "FLAT", compared: 8, missing: { ...nothingMissing, flat: 1 } });
  activity = null;
  await wait(2000);
  expect(calls("list_similar_images")).toBe(2);
  expect(similarCard()).toContain("Esta imagem não se compara: é quase toda da mesma cor");
  expect(similarCard()).not.toContain("Parar a comparação");
  expect(similarCard()).toContain("em Evidência, com o filtro «Cópias idênticas»");
});

const near = (objectId: string): SimilarImageView => ({
  sessionId: "i1", source: "Telemóvel", importedAt: "2026-12-23T10:00:00Z",
  objectId, path: `/origem/${objectId}.jpg`, original: null, distance: 3, identical: false,
});

it("asks again when the comparison ends in the middle of another request", async () => {
  await openImage("EXAMINER");
  similar = alike({ total: 2, images: [near("o2")] });
  activity = { kind: "COMPARISON", percent: 90, caseId: "c1" };
  await wait(2000);
  await press("Procurar parecidas no caso");
  let answer: (page: SimilarView) => void = () => undefined;
  similar = new Promise((resolve) => {
    answer = resolve;
  });
  await press("Mostrar mais (faltam 1)");
  activity = null;
  await wait(2000);
  expect(calls("list_similar_images")).toBe(2);
  similar = alike({ compared: 9, total: 1, images: [near("o7")] });
  await act(async () => {
    answer(alike({ total: 2, missing: null, images: [near("o3")] }));
    await vi.advanceTimersByTimeAsync(0);
  });
  expect(calls("list_similar_images")).toBe(3);
  expect(similarCard()).toContain("o7.jpg");
  expect(similarCard()).not.toContain("o2.jpg");
});

it("starts the list of similar images again when it changed between two pages", async () => {
  await openImage("REVIEWER");
  similar = alike({ total: 3, images: [near("o2")], missing: { ...nothingMissing, pending: 5 } });
  await press("Procurar parecidas no caso");
  similar = alike({ total: 3, missing: null, images: [near("o3")] });
  await press("Mostrar mais (faltam 2)");
  // A página seguinte não diz o que falta, e o que a primeira disse fica.
  expect(document.querySelectorAll(".similar > li")).toHaveLength(2);
  expect(similarCard()).toContain("5 imagens por comparar");

  similar = alike({ compared: 5, total: 3, images: [near("o4")] });
  await press("Mostrar mais (faltam 1)");
  const skips = invoke.mock.calls
    .filter(([command]) => command === "list_similar_images")
    .map(([, args]) => (args as { input: { skip: number } }).input.skip);
  expect(skips).toEqual([0, 1, 2, 0]);
  expect(document.querySelectorAll(".similar > li")).toHaveLength(1);
  expect(similarCard()).toContain("o4.jpg");
});

it("says that what is not an image, or has no key, will not be compared", async () => {
  await openImage("EXAMINER");
  similar = alike({ state: "NOT_AN_IMAGE" });
  await press("Procurar parecidas no caso");
  expect(similarCard()).toContain("o conteúdo dele não é o de uma imagem que se saiba comparar");
  expect(similarCard()).not.toContain("ainda não se comparou");
});

it("forgets the similar images when the imports that count change", async () => {
  await openImage("EXAMINER");
  similar = alike({ total: 1, images: [near("o2")] });
  await press("Procurar parecidas no caso");
  expect(similarCard()).toContain("o2.jpg");
  activity = { kind: "COMPARISON", percent: 90, caseId: "c1" };
  await wait(2000);
  imports = [{ ...sealed(), voided: { by: "Ana (ana)", at: "2026-12-23T10:00:00Z", reason: "engano" } }];
  activity = null;
  await wait(2000);
  expect(similarCard()).not.toContain("o2.jpg");
  expect(similarCard()).toContain("Procurar parecidas no caso");
});
