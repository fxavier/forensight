// Fronteiras entre crates (docs/05-MONOREPO.md):
//  1. crates/domain/* só depende de crates/domain/* e das bibliotecas puras autorizadas abaixo;
//  2. todas as crates têm `#![forbid(unsafe_code)]`, exceto as isentas.
// Uso: node scripts/check-boundaries.mjs
import { execFileSync } from "node:child_process";
import { readFileSync } from "node:fs";

// Bibliotecas puras que o domínio pode usar, pelo nome da crate. Cada entrada precisa de justificação.
// As dependências de uma crate autorizada também têm de estar aqui.
const ALLOWED_IN_DOMAIN = new Set([]);

const DOMAIN = "crates/domain/";
const UNSAFE_ALLOWED = ["crates/platform/", "crates/parsers/parser-api/"];

const slashes = (path) => path.replaceAll("\\", "/");

function relativeTo(metadata, path) {
  const root = `${slashes(metadata.workspace_root)}/`;
  const absolute = slashes(path);
  return absolute.startsWith(root) ? absolute.slice(root.length) : absolute;
}

function workspacePackages(metadata) {
  const members = new Set(metadata.workspace_members);
  return metadata.packages
    .filter((pkg) => members.has(pkg.id))
    .map((pkg) => ({ ...pkg, manifest: relativeTo(metadata, pkg.manifest_path) }));
}

// Caminho mais curto de `start` até cada pacote alcançado, por dependências normais, de build e de dev.
function pathsFrom(start, dependencies) {
  const paths = new Map([[start, [start]]]);
  // Um Map visita as entradas acrescentadas durante a iteração: é a fila da pesquisa em largura.
  for (const [id, path] of paths) {
    for (const next of dependencies.get(id)) {
      if (!paths.has(next)) paths.set(next, [...path, next]);
    }
  }
  return paths;
}

export function checkDomain(metadata, allowed = ALLOWED_IN_DOMAIN) {
  const domain = new Set(
    workspacePackages(metadata)
      .filter((pkg) => pkg.manifest.startsWith(DOMAIN))
      .map((pkg) => pkg.id),
  );
  if (domain.size === 0) return [`nenhuma crate encontrada em ${DOMAIN}`];

  const names = new Map(metadata.packages.map((pkg) => [pkg.id, pkg.name]));
  const dependencies = new Map(metadata.resolve.nodes.map((node) => [node.id, node.deps.map((dep) => dep.pkg)]));
  return [...domain].flatMap((start) =>
    [...pathsFrom(start, dependencies)]
      .filter(([id]) => !domain.has(id) && !allowed.has(names.get(id)))
      .map(([, path]) => `dependência proibida no domínio: ${path.map((id) => names.get(id)).join(" -> ")}`),
  );
}

// Atributos interiores só são válidos no topo do ficheiro, antes de qualquer item. Basta ler esse
// prefixo, saltando comentários, para não confundir código com comentários ou texto.
function innerAttributes(source) {
  let rest = source.replace(/^\uFEFF/, "").replace(/^#!(?!\s*\[).*/, "");
  const take = (pattern) => {
    const text = pattern.exec(rest)?.[0] ?? "";
    rest = rest.slice(text.length);
    return text;
  };
  const skipTrivia = () => {
    while (take(/^(\s+|\/\/.*)/) || skipBlockComment());
  };
  const skipBlockComment = () => {
    if (!take(/^\/\*/)) return false;
    // Em Rust os comentários de bloco aninham.
    for (let depth = 1; depth > 0 && rest; ) {
      const token = take(/^(\/\*|\*\/|[\s\S])/);
      depth += token === "/*" ? 1 : token === "*/" ? -1 : 0;
    }
    return true;
  };

  const attributes = [];
  for (skipTrivia(); take(/^#!\s*\[/); skipTrivia()) {
    let body = "";
    for (let depth = 1; depth > 0 && rest; ) {
      const token = take(/^(r(#*)"[\s\S]*?"\2|"(\\[\s\S]|[^"\\])*"|[\s\S])/);
      depth += token === "[" ? 1 : token === "]" ? -1 : 0;
      if (depth > 0) body += token;
    }
    attributes.push(body.replace(/\s/g, ""));
  }
  return attributes;
}

export function checkUnsafe(metadata, readSource) {
  return workspacePackages(metadata)
    .filter((pkg) => !UNSAFE_ALLOWED.some((dir) => pkg.manifest.startsWith(dir)))
    .flatMap((pkg) =>
      pkg.targets
        .filter((target) => !innerAttributes(readSource(target.src_path)).includes("forbid(unsafe_code)"))
        .map((target) => `falta #![forbid(unsafe_code)]: ${pkg.name} (${relativeTo(metadata, target.src_path)})`),
    );
}

function main() {
  // Sem --filter-platform: as dependências de todos os sistemas operativos contam.
  const args = ["metadata", "--format-version", "1", "--all-features", "--locked"];
  const options = { cwd: `${import.meta.dirname}/..`, maxBuffer: 256 * 1024 * 1024, stdio: ["ignore", "pipe", "inherit"] };
  const metadata = JSON.parse(execFileSync("cargo", args, options));
  const violations = [...checkDomain(metadata), ...checkUnsafe(metadata, (path) => readFileSync(path, "utf8"))];
  for (const violation of violations) console.error(`erro: ${violation}`);
  if (violations.length > 0) process.exitCode = 1;
  else console.log("Fronteiras entre crates respeitadas.");
}

// Num Node sem import.meta.main, correr a mais é melhor do que não verificar nada em silêncio.
if (import.meta.main ?? true) main();
