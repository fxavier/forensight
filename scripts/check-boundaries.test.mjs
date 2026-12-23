import assert from "node:assert/strict";
import { test } from "node:test";
import { checkDomain, checkLocal, checkUnsafe } from "./check-boundaries.mjs";

const FORBID = "#![forbid(unsafe_code)]\n";

// Metadados mínimos do Cargo. `dir` é relativo à raiz; sem `dir`, a crate vem de crates.io.
// `member: false`: crate local que não pertence ao workspace.
// `deps`: "nome" (dependência normal) ou ["nome", "dev" | "build", alvo].
function metadata(packages, { root = "/repo", sep = "/" } = {}) {
  const abs = (path) => [root, ...path.split("/")].join(sep);
  const id = (name) => `id:${name}`;
  return {
    workspace_root: root,
    workspace_members: packages.filter((p) => p.dir && p.member !== false).map((p) => id(p.name)),
    packages: packages.map(({ name, dir, targets = ["src/lib.rs"] }) => ({
      id: id(name),
      name,
      source: dir ? null : "registry+https://github.com/rust-lang/crates.io-index",
      manifest_path: dir ? abs(`${dir}/Cargo.toml`) : `/registry/${name}/Cargo.toml`,
      targets: targets.map((t) => ({ src_path: dir ? abs(`${dir}/${t}`) : `/registry/${name}/${t}` })),
    })),
    resolve: {
      nodes: packages.map(({ name, deps = [] }) => ({
        id: id(name),
        deps: deps.map((dep) => {
          const [depName, kind = null, target = null] = [dep].flat();
          return { name: depName, pkg: id(depName), dep_kinds: [{ kind, target }] };
        }),
      })),
    },
  };
}

const cases = (deps) => ({ name: "domain-cases", dir: "crates/domain/cases", deps });
const identity = (deps) => ({ name: "domain-identity", dir: "crates/domain/identity", deps });

test("domínio que só depende do domínio passa", () => {
  const m = metadata([
    cases(["domain-identity"]),
    identity(),
    { name: "app-services", dir: "crates/app-services", deps: ["domain-cases", "tokio"] },
    { name: "tokio" },
  ]);
  assert.deepEqual(checkDomain(m), []);
});

test("dependência direta proibida falha", () => {
  const violations = checkDomain(metadata([cases(["tokio"]), { name: "tokio" }]));
  assert.equal(violations.length, 1);
  assert.match(violations[0], /domain-cases -> tokio$/);
});

test("dependência indireta falha e mostra o caminho completo", () => {
  const violations = checkDomain(metadata([cases(["foo"]), { name: "foo", deps: ["tokio"] }, { name: "tokio" }]));
  assert.ok(violations.some((v) => v.endsWith("domain-cases -> foo -> tokio")), violations.join("\n"));
});

for (const kind of ["dev", "build"]) {
  test(`dependência de ${kind} proibida falha`, () => {
    const violations = checkDomain(metadata([cases([["rusqlite", kind]]), { name: "rusqlite" }]));
    assert.equal(violations.length, 1);
    assert.match(violations[0], /domain-cases -> rusqlite$/);
  });
}

test("dependência só de um sistema operativo também falha", () => {
  const violations = checkDomain(metadata([cases([["tauri", null, "cfg(windows)"]]), { name: "tauri" }]));
  assert.match(violations.join("\n"), /domain-cases -> tauri$/);
});

test("crate de platform falha, mesmo através de outra crate do domínio", () => {
  const violations = checkDomain(
    metadata([
      cases(["domain-identity"]),
      identity(["platform-keystore"]),
      { name: "platform-keystore", dir: "crates/platform/keystore" },
    ]),
  );
  assert.ok(violations.some((v) => v.endsWith("domain-cases -> domain-identity -> platform-keystore")));
  assert.ok(violations.some((v) => v.endsWith(": domain-identity -> platform-keystore")));
});

test("crate autorizada passa, mas a dependência dela não", () => {
  const allowed = new Set(["serde"]);
  const m = (deps) => metadata([cases(["serde"]), { name: "serde", deps }, { name: "tokio" }]);
  assert.deepEqual(checkDomain(m([]), allowed), []);
  const violations = checkDomain(m(["tokio"]), allowed);
  assert.equal(violations.length, 1);
  assert.match(violations[0], /domain-cases -> serde -> tokio$/);
});

test("cada pacote proibido aparece uma vez, pelo caminho mais curto", () => {
  const m = metadata([cases(["tokio", "foo"]), { name: "foo", deps: ["tokio"] }, { name: "tokio" }]);
  assert.deepEqual(
    checkDomain(m).map((v) => v.split(": ").at(-1)),
    ["domain-cases -> tokio", "domain-cases -> foo"],
  );
});

test("um ciclo por dev-dependency termina", () => {
  const m = metadata([cases(["domain-identity"]), identity([["domain-cases", "dev"]])]);
  assert.deepEqual(checkDomain(m), []);
});

test("crate local fora do workspace falha", () => {
  const m = metadata([
    { name: "vault", dir: "crates/vault", deps: ["experiencia", "serde"] },
    { name: "experiencia", dir: "spikes/x", member: false },
    { name: "serde" },
  ]);
  assert.deepEqual(checkLocal(m), ["crate local fora do workspace: experiencia (spikes/x/Cargo.toml)"]);
});

test("zero crates de domínio falha", () => {
  const m = metadata([{ name: "domain-falso", dir: "crates/domain-falso" }]);
  assert.match(checkDomain(m).join("\n"), /nenhuma crate/);
});

test("caminhos do Windows são reconhecidos", () => {
  const windows = { root: "C:\\repo", sep: "\\" };
  const m = metadata(
    [cases(["tokio"]), { name: "tokio" }, { name: "platform-usb", dir: "crates/platform/usb" }],
    windows,
  );
  assert.equal(checkDomain(m).length, 1);
  assert.deepEqual(
    checkUnsafe(m, () => "").map((v) => v.split(": ").at(-1)),
    ["domain-cases (crates/domain/cases/src/lib.rs)"],
  );
});

test("todos os ficheiros raiz de cada crate precisam do forbid", () => {
  const targets = ["src/lib.rs", "src/main.rs", "tests/a.rs", "examples/b.rs", "benches/c.rs", "build.rs"];
  const m = metadata([{ name: "vault", dir: "crates/vault", targets }]);
  assert.deepEqual(checkUnsafe(m, () => FORBID), []);
  const violations = checkUnsafe(m, () => "pub fn f() {}\n");
  assert.equal(violations.length, targets.length);
  for (const target of targets) assert.ok(violations.some((v) => v.includes(`crates/vault/${target}`)), target);
});

test("crates externas não são lidas", () => {
  const m = metadata([{ name: "vault", dir: "crates/vault", deps: ["serde"] }, { name: "serde" }]);
  const read = (path) => (path.startsWith("/registry") ? assert.fail(path) : FORBID);
  assert.deepEqual(checkUnsafe(m, read), []);
});

const vault = metadata([{ name: "vault", dir: "crates/vault" }]);
const rejected = {
  "comentário de linha": "// #![forbid(unsafe_code)]\n",
  "comentário de documentação": "//! #![forbid(unsafe_code)]\n",
  "comentário de bloco": "/*\n#![forbid(unsafe_code)]\n*/\npub fn f() {}\n",
  "comentário de bloco aninhado": "/* /* */\n#![forbid(unsafe_code)]\n*/\n",
  "texto dentro de outro atributo": '#![doc = "\n#![forbid(unsafe_code)]\n"]\n',
  "texto raw dentro de outro atributo": '#![doc = r#""]\n#![forbid(unsafe_code)]\n"#]\n',
  "atributo condicional": "#![cfg_attr(windows, forbid(unsafe_code))]\n",
  "depois de comentário de bloco: mais estrito do que o Rust": `/* a */\n${FORBID}`,
  "comentário de bloco aberto num atributo": `#![allow(dead_code /*)]\n${FORBID}*/)]\n`,
  "comentário de linha num atributo": `#![cfg_attr(any(), foo(//)]\n${FORBID}))]\n`,
  "deny em vez de forbid": "#![deny(unsafe_code)]\n",
  "atributo de um módulo interior": "mod m {\n#![forbid(unsafe_code)]\n}\n",
};
for (const [name, source] of Object.entries(rejected)) {
  test(`forbid não conta: ${name}`, () => {
    assert.equal(checkUnsafe(vault, () => source).length, 1);
  });
}

const accepted = {
  "depois de documentação": `//! Cofre.\r\n\r\n${FORBID}`,
  "depois de outro atributo": `#![allow(dead_code)]\n${FORBID}`,
};
for (const [name, source] of Object.entries(accepted)) {
  test(`forbid conta: ${name}`, () => {
    assert.deepEqual(checkUnsafe(vault, () => source), []);
  });
}

test("platform e parser-api estão isentas; os vizinhos não", () => {
  const m = metadata([
    { name: "platform-usb", dir: "crates/platform/usb" },
    { name: "parser-api", dir: "crates/parsers/parser-api" },
    { name: "parser-api-extra", dir: "crates/parsers/parser-api-extra" },
    { name: "parser-exif", dir: "crates/parsers/exif" },
  ]);
  const violations = checkUnsafe(m, () => "");
  assert.equal(violations.length, 2);
  assert.match(violations.join("\n"), /parser-api-extra[\s\S]*parser-exif/);
});
