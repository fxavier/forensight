// Fronteiras entre crates (docs/05-MONOREPO.md):
//  1. crates/domain/* só depende de crates/domain/* e das bibliotecas puras autorizadas abaixo;
//  2. todas as crates têm `#![forbid(unsafe_code)]`, exceto as isentas;
//  3. nenhuma dependência local fica fora do workspace.
// Uso: node scripts/check-boundaries.mjs
import { execFileSync } from "node:child_process";
import { readFileSync } from "node:fs";

// Bibliotecas puras que o domínio pode usar, pelo nome da crate. Cada entrada precisa de justificação.
// As dependências de uma crate autorizada também têm de estar aqui.
const ALLOWED_IN_DOMAIN = new Set([
  // Cadeia de custódia: o conteúdo de um evento é JSON, sem leitura de ficheiros nem rede.
  "serde_json",
  "itoa", // serde_json: inteiros para texto
  "memchr", // serde_json: procura em bytes
  "zmij", // serde_json: frações para texto
  "serde", // serde_json: modelo de dados
  "serde_core", // serde: os traits
  "serde_derive", // serde: só na compilação
  "proc-macro2", // serde_derive: só na compilação
  "quote", // serde_derive: só na compilação
  "syn", // serde_derive: só na compilação
  "unicode-ident", // serde_derive: só na compilação
  // Cadeia de custódia: SHA-256 da RustCrypto, a mesma crate do protocolo.
  "sha2",
  "digest", // sha2: os traits
  "crypto-common", // sha2: os traits
  "block-buffer", // sha2: blocos incompletos
  "hybrid-array", // sha2: arrays de tamanho fixo
  "typenum", // sha2: tamanhos no sistema de tipos
  "const-oid", // sha2: constantes que identificam algoritmos
  "cfg-if", // sha2: compilação condicional
  // Ativadas no `digest` pelas cifras do broker, que usam o mesmo sha2; sem I/O.
  "ctutils", // digest: comparação em tempo constante
  "cmov", // ctutils: a instrução que a faz
  "zeroize", // digest: apaga memória
  "cpufeatures", // sha2: deteta as instruções SHA do processador
  "rand_core", // crypto-common e signature: só os traits, ativados pela chave ADB do broker; sem fonte de acaso
  "libc", // cpufeatures: a mesma deteção em ARM; não é usada para I/O
  // Checkpoints: Ed25519 da mesma família que o X25519 do broker, sem gerar chaves nem ler nada.
  "ed25519-dalek",
  "ed25519", // ed25519-dalek: o formato da assinatura
  "signature", // ed25519: os traits
  "subtle", // ed25519-dalek: comparação em tempo constante
  "curve25519-dalek", // ed25519-dalek: a curva
  "curve25519-dalek-derive", // curve25519-dalek: só na compilação
  "fiat-crypto", // curve25519-dalek: aritmética verificada
  "rustc_version", // curve25519-dalek: só na compilação
  "semver", // rustc_version: só na compilação
]);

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

// O forbid tem de estar numa linha própria, antes de qualquer código. Antes dele só se aceitam linhas
// vazias, comentários `//` e atributos simples: mais estrito do que o Rust, para nunca aceitar a mais.
const FORBID_UNSAFE = /^(?:(?:\/\/.*|#!\[[^\]"/\n]*\])?\r?\n)*#!\[forbid\(unsafe_code\)\](?:\r?\n|$)/;

// Uma crate local fora do workspace, como as de spikes/, escaparia a todas as outras verificações.
export function checkLocal(metadata) {
  const members = new Set(metadata.workspace_members);
  return metadata.packages
    .filter((pkg) => pkg.source === null && !members.has(pkg.id))
    .map((pkg) => `crate local fora do workspace: ${pkg.name} (${relativeTo(metadata, pkg.manifest_path)})`);
}

export function checkUnsafe(metadata, readSource) {
  return workspacePackages(metadata)
    .filter((pkg) => !UNSAFE_ALLOWED.some((dir) => pkg.manifest.startsWith(dir)))
    .flatMap((pkg) =>
      pkg.targets
        .filter((target) => !FORBID_UNSAFE.test(readSource(target.src_path)))
        .map((target) => `falta #![forbid(unsafe_code)]: ${pkg.name} (${relativeTo(metadata, target.src_path)})`),
    );
}

function main() {
  // Sem --filter-platform: as dependências de todos os sistemas operativos contam.
  const args = ["metadata", "--format-version", "1", "--all-features", "--locked"];
  const options = { cwd: `${import.meta.dirname}/..`, maxBuffer: 256 * 1024 * 1024, stdio: ["ignore", "pipe", "inherit"] };
  const metadata = JSON.parse(execFileSync("cargo", args, options));
  const violations = [
    ...checkDomain(metadata),
    ...checkLocal(metadata),
    ...checkUnsafe(metadata, (path) => readFileSync(path, "utf8")),
  ];
  for (const violation of violations) console.error(`erro: ${violation}`);
  if (violations.length > 0) process.exitCode = 1;
  else console.log("Fronteiras entre crates respeitadas.");
}

// Num Node sem import.meta.main, correr a mais é melhor do que não verificar nada em silêncio.
if (import.meta.main ?? true) main();
