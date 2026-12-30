# Monorepo structure

**Version:** 2.1, aligned with ADR-013.

```text
forensight/
├── apps/
│   ├── desktop/                  # Tauri 2 + React + TypeScript
│   │   ├── src/                  # UI, feature folders
│   │   └── src-tauri/            # host: commands, lifecycle, broker client wiring
│   │       └── capabilities/
│   ├── runtime/                  # forensight-runtime: broker | acquire | device | parse
│   └── verify/                   # forensight-verify: standalone CLI
├── crates/
│   ├── domain/                   # pure rules; no I/O, no Tauri, no SQLite
│   │   ├── identity/
│   │   ├── cases/
│   │   ├── acquisition/          # plans and state machine
│   │   ├── evidence/
│   │   ├── custody/              # ledger, canonicalisation, checkpoints
│   │   ├── processing/
│   │   ├── search/
│   │   └── reporting/
│   ├── app-services/             # use cases, dispatcher, permission checks
│   ├── storage-sqlite/           # encrypted repositories, migrations
│   ├── protocol/                 # IPC types, framing, schema generation
│   ├── vault/                    # segmented AEAD, seal journal
│   ├── keys/                     # key hierarchy, recovery
│   ├── package-format/           # export package, shared with verify
│   ├── report-pdf/               # the PDF of a report; pure, with its own fonts (OFL)
│   ├── components/               # signed component manifest and licence: check, and the tool that signs them
│   ├── providers/
│   │   ├── provider-api/
│   │   ├── android/              # ADB, spoken directly; only reads
│   │   └── ios/                  # a backup asked to an iPhone, through the service of Apple
│   ├── parsers/                  # compiled to wasm32-unknown-unknown
│   │   ├── parser-api/           # guest binding, and the count of the memory in use; the only unsafe outside platform/
│   │   ├── sqlite/
│   │   ├── structured-text/      # JSON, XML, plist
│   │   ├── exif/
│   │   ├── image/
│   │   ├── signature/            # what a file is, from its bytes
│   │   └── documents/            # text of PDF, DOCX, XLSX, PPTX and plain text; list of a ZIP
│   ├── wasm-host/                # Wasmtime embedding and limits
│   ├── test-support/             # never shipped
│   │   ├── broker/               # the real broker over a fake key store
│   │   ├── iphone/               # a fake iPhone, at the other end of the service of Apple
│   │   └── phone/                # a fake Android phone, at the other end of the cable
│   └── platform/                 # unsafe allowed here and in parser-api
│       ├── keystore/
│       ├── usb/
│       ├── durability/
│       └── process/              # children die with their parent
├── contracts/                    # JSON Schemas and validated examples
├── fuzz/
├── test-fixtures/
│   ├── synthetic/
│   └── device-lab-manifests/
├── packaging/
│   ├── windows/
│   ├── macos/
│   └── linux/
├── docs/
├── backlog/
├── spikes/                       # disposable; never a dependency
├── scripts/
├── .claude/CLAUDE.md             # build and test commands added in DF-001
├── .github/workflows/
├── Cargo.toml
├── rust-toolchain.toml
├── package.json
├── VERSION
└── README.md
```

## Ownership boundaries

### Presentation
- Calls allowlisted Tauri commands through generated TypeScript types.
- Never decides permissions or evidence state.

### Domain crates and app services
- Source of truth for cases, users, sessions, custody and processing metadata.
- `domain/*` depends only on other `domain/*` crates and pure libraries. CI rejects any dependency on Tauri, SQLite, Tokio or `platform/*`.
- `storage-sqlite` is the only code that writes to databases.

### Broker
- Only holder of vault keys and only reader or writer of vault files.
- Validates grants, supervises workers, signs checkpoints.
- Never decides whether a user is authorised, nor writes to SQLite.

### Acquisition worker
- Implements provider protocols. Receives one grant and no vault key.
- Reports every device command before executing it.
- Reads the files of an import, so the broker never opens hostile files (ADR-022). Rejects symbolic links and anything that is not a regular file or folder.

### Parser worker
- Reads bytes supplied by the broker, which it has already decrypted and authenticated, and returns what the parser said. It never knows which object it is reading.
- Parsers import only host functions for read, size and emit. No WASI.

### Verifier
- Depends only on `package-format`, `domain/custody` and hashing or signature crates, so it can be audited in isolation.

## Build and versioning

- `VERSION` is the product version. `rust-toolchain.toml` pins the compiler.
- Every IPC message carries `protocolVersion`. App and runtime versions are pinned together in a signed component manifest (`components.json`), checked against a key built into the app.
- Parser modules are identified by the SHA-256 of their `.wasm`, recorded in each job. `crates/wasm-host/build.rs` compiles them for `wasm32-unknown-unknown` and puts them inside `forensight-runtime`: the hash changes with the compiler and with the source, and there is no separate file to replace.
- Wasmtime follows its LTS line.
- Migrations are forward-only; rollback is restore from backup.
- Locked dependencies: `Cargo.lock`, npm lockfile. `cargo-deny` checks licences and advisories; `cargo-vet` or equivalent for new crates.
- SBOM and signed binaries from 0.1. `scripts/build-installer.mjs` makes the installer of the system where it runs (Windows, macOS or Linux; only the first is certified), from the configuration in `apps/desktop/src-tauri/installer/`; `docs/10-RELEASE.md` says how to publish.
- Never ship `test-broker` or `forensight-components`.

## Conventions

- **Rust:** `#![forbid(unsafe_code)]` everywhere except `platform/*` and the parser guest binding, where each block carries a `SAFETY` comment. `unwrap`, `expect`, `panic` and unchecked indexing are denied in parsers, protocol and vault. `overflow-checks = true` in release.
- **Async:** Tokio in runtime and host only. Providers use boxed futures or an enum, because `async fn` in traits is not usable through `dyn`.
- **Errors:** typed per crate; stable codes at IPC and UI boundaries.
- **TypeScript:** strict mode; DTOs generated from Rust types, never hand-written.
- **Parsers:** structured warnings; malformed or skipped records are never dropped silently.
- **Naming:** domain terms in English in code; user-facing text in Portuguese, externalised.
