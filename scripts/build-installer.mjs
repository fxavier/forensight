// Faz o instalador de Windows. Corre só em Windows, na máquina de quem publica: a CI não tem segredos,
// e lá usa chaves que deita fora.
//
//   FORENSIGHT_COMPONENT_KEY_FILE  chave do manifesto de componentes (forensight-components nova-chave)
//   FORENSIGHT_LICENCE_KEY         chave PÚBLICA de quem passa licenças (forensight-components chave-publica)
//   FORENSIGHT_CERT_THUMBPRINT     certificado de assinatura, em Cert:\CurrentUser\My
//   FORENSIGHT_TIMESTAMP_URL       opcional; sem ele, a assinatura deixa de valer com o certificado
//
// O resultado fica em target/installer/.
import { execFileSync } from "node:child_process";
import { createHash } from "node:crypto";
import { copyFileSync, mkdirSync, readdirSync, readFileSync, renameSync, rmSync, writeFileSync } from "node:fs";
import { join } from "node:path";

const root = join(import.meta.dirname, "..");
const output = join(root, "target/installer");
const files = join(output, "files");
const release = join(root, "target/release");

const { FORENSIGHT_COMPONENT_KEY_FILE: keyFile, FORENSIGHT_CERT_THUMBPRINT: thumbprint } = process.env;
const licenceKey = process.env.FORENSIGHT_LICENCE_KEY;
const timestampUrl = process.env.FORENSIGHT_TIMESTAMP_URL ?? null;
if (process.platform !== "win32") throw new Error("O instalador só se faz em Windows.");
if (!keyFile) throw new Error("Falta FORENSIGHT_COMPONENT_KEY_FILE.");
if (!/^[0-9a-f]{64}$/.test(licenceKey ?? "")) throw new Error("Falta FORENSIGHT_LICENCE_KEY, a chave pública das licenças.");
if (!/^[0-9A-Fa-f]{40}$/.test(thumbprint ?? "")) throw new Error("Falta FORENSIGHT_CERT_THUMBPRINT.");
if (!timestampUrl) console.warn("AVISO: sem carimbo temporal, a assinatura deixa de valer quando o certificado expirar.");

// Uma máquina limpa não tem o runtime do Visual C++: vai dentro de cada executável.
// Só a ferramenta que assina sabe onde está a chave.
const env = { ...process.env, RUSTFLAGS: "-C target-feature=+crt-static" };
delete env.FORENSIGHT_COMPONENT_KEY_FILE;
const run = (command, args, options = {}) => {
  console.log(`> ${command} ${args.join(" ")}`);
  return execFileSync(command, args, { cwd: root, env, stdio: ["ignore", "inherit", "inherit"], ...options });
};
const npm = (args, options) => run("npm", args, { shell: true, ...options });

const sign = (path) => {
  const script = `$ErrorActionPreference = "Stop"
$given = @{ FilePath = $env:SIGN_PATH; HashAlgorithm = "SHA256" }
$given.Certificate = Get-Item "Cert:\\CurrentUser\\My\\$env:FORENSIGHT_CERT_THUMBPRINT"
if ($env:FORENSIGHT_TIMESTAMP_URL) { $given.TimestampServer = $env:FORENSIGHT_TIMESTAMP_URL }
$done = Set-AuthenticodeSignature @given
if ($done.Status -ne "Valid") { throw $done.StatusMessage }`;
  run("powershell", ["-NoProfile", "-Command", script], { env: { ...env, SIGN_PATH: path } });
};

rmSync(output, { recursive: true, force: true });
mkdirSync(files, { recursive: true });

const shipped = ["forensight-runtime", "forensight-verify"];
run("cargo", ["build", "--release", "--locked", ...[...shipped, "components"].flatMap((name) => ["-p", name])]);
for (const name of shipped) {
  copyFileSync(join(release, `${name}.exe`), join(files, `${name}.exe`));
  sign(join(files, `${name}.exe`));
}

// Um SBOM por executável, e o da interface. Só o que entra no produto, sem dependências de teste.
const crates = { "apps/desktop/src-tauri": "forensight-desktop", "apps/runtime": "forensight-runtime", "apps/verify": "forensight-verify" };
for (const [folder, name] of Object.entries(crates)) {
  const options = ["--format", "json", "--spec-version", "1.5", "--override-filename", `sbom-${name}`];
  run("cargo", ["cyclonedx", "--manifest-path", `${folder}/Cargo.toml`, "--no-build-deps", ...options]);
}
// Escreve um ao lado de cada Cargo.toml do workspace: só interessam os que se escolheram.
const written = execFileSync("git", ["ls-files", "--others", "--exclude-standard", "--", "*/sbom-*.json"], { cwd: root, encoding: "utf8" });
for (const path of written.split("\n").filter(Boolean)) {
  const own = Object.entries(crates).find(([folder, name]) => path === `${folder}/sbom-${name}.json`);
  if (own) renameSync(join(root, path), join(files, `sbom-${own[1]}.json`));
  else rmSync(join(root, path));
}
const interfaceSbom = npm(["sbom", "--sbom-format", "cyclonedx", "--omit", "dev"], { stdio: ["ignore", "pipe", "inherit"] });
writeFileSync(join(files, "sbom-interface.json"), interfaceSbom);

// Só depois de assinados: a assinatura muda o ficheiro.
const components = join(release, "forensight-components.exe");
const names = readdirSync(files);
const expected = [...shipped.map((name) => `${name}.exe`), "sbom-interface.json", ...Object.values(crates).map((name) => `sbom-${name}.json`)];
if (names.toSorted().join() !== expected.toSorted().join()) throw new Error(`Ficheiros inesperados: ${names.join(", ")}`);
run(components, ["assinar", keyFile, files, ...names]);
env.FORENSIGHT_COMPONENT_KEY = execFileSync(components, ["chave-publica", keyFile], { encoding: "utf8" }).trim();
if (env.FORENSIGHT_COMPONENT_KEY === licenceKey) throw new Error("A chave das licenças não pode ser a do manifesto de componentes.");

const signing = "target/installer/signing.json";
writeFileSync(join(root, signing), JSON.stringify({ bundle: { windows: { certificateThumbprint: thumbprint, timestampUrl, tsp: timestampUrl !== null } } }));
const config = ["apps/desktop/src-tauri/installer/tauri.json", signing].flatMap((path) => ["--config", join(root, path)]);
npm(["run", "tauri", "--", "build", "--bundles", "nsis", ...config]);

const bundles = join(release, "bundle/nsis");
const version = readFileSync(join(root, "VERSION"), "utf8").trim();
const name = `ForenSight_${version}_x64-setup.exe`;
copyFileSync(join(bundles, name), join(output, name));
const sha256 = createHash("sha256").update(readFileSync(join(output, name))).digest("hex");
writeFileSync(join(output, `${name}.sha256`), `${sha256}  ${name}\n`);
console.log(`\n${join(output, name)}\nSHA-256: ${sha256}`);
