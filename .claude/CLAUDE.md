# CLAUDE.md

This file provides guidance to Claude Code (claude.ai/code) when working with code in this repository.

ForenSight is an offline desktop platform for authorised acquisition and forensic analysis of mobile devices. First client: police, Mozambique.

## Current state

**Documentation only (baseline 2.1); there is no application code, `Cargo.toml` or `package.json` yet.** `docs/05-MONOREPO.md` describes the target layout, not what exists. When DF-001 lands, add the real build, lint and test commands (including a single test) here.

Gates before DF-001 (see `backlog/README.md`):
- Spike 001 criterion C10 must pass on real Windows; Wine does not count. The spike's code and its `testar-windows.ps1` are referenced but are not in this folder.
- ADR-014 to ADR-019 are still *Proposed* (process split, key recovery, ADB transport, Android agent, time model, certified platform). Other docs already assume them, sometimes marked †. Do not treat them as settled.
- The estimate for slice 0.1 must be recorded (ADR-013, condition 2).

**Git:** unless this folder has since been given its own repository, the enclosing repo is the user's home directory and its `origin` is an unrelated project. Check `git rev-parse --show-toplevel` before any git operation.

## Commands

Validate the contracts:

```bash
uvx check-jsonschema --check-metaschema contracts/*.schema.json
uvx check-jsonschema --schemafile contracts/evidence-manifest.schema.json contracts/examples/evidence-manifest.json
```

## Architecture

Tauri 2 + React/TypeScript UI over an all-Rust local backend (ADR-013). No JVM, no Python in the MVP, no HTTP API, no listening TCP port.

| Process | Owns | Must never |
|---|---|---|
| App (Tauri host + domain crates) | Cases, RBAC, custody; only writer of SQLite | Hold vault keys |
| Broker | Keys, vault files, checkpoint signing, worker supervision | Decide authorisation or write SQLite |
| Acquisition worker | Device protocol, one session per process | Receive a vault key or path |
| Parser worker | WASM parsers in Wasmtime, no WASI; imports only `size`, `read_at`, `emit` | Touch files directly |
| `forensight-verify` | Standalone check of exported packages | Depend on the product |

Broker and workers are one executable, `forensight-runtime`, with three modes. App ↔ broker is NDJSON over stdio; broker ↔ workers uses length-prefixed binary frames. stdout is protocol-only; logs go to stderr.

Rules that span several documents:
- **Two database kinds:** `app.db` (accounts, admin audit) and one encrypted `case.db` per case. No transaction spans both.
- **State and custody together:** a state change and its custody event share one `case.db` transaction.
- **Sealing** is a journalled sequence across broker and app (`docs/06`, section 7). A crash at any step must reconcile on startup and never report false success.
- **Plan → approval → grant:** approval covers the plan's hash, so any change invalidates it. Grants are single use.
- **Vault object names are random IDs, not hashes,** and there is no deduplication across cases (ADR-006, as amended).
- **`domain/*` crates are pure:** no Tauri, SQLite, Tokio or `platform/*`. `unsafe` is allowed only in `platform/*` and the parser guest binding.
- Every command goes through the dispatcher's session and permission check; the UI never decides permissions or supplies filesystem paths.

## Product boundaries

- No lock bypass, exploits, privilege escalation or stealth installation (ADR-009).
- The system does not interpret or apply law. Purpose and authorisation reference are optional free text, never validated and never blocking (ADR-020).
- Capability (what a method supports) and outcome (what happened to an item) are separate enums. `UNKNOWN` is never shown as supported; anything skipped or unreadable produces a warning.
- Recovered records are always labelled and never mixed with live ones.
- The custody claim is exactly "tampering is detectable up to the last external checkpoint". Do not word it more strongly.

## Working with the documents

- Read ADR *Amended* and *Superseded* notes, not just the original decision: ADR-004 is superseded, and Java references in ADR-005 and ADR-012 no longer apply.
- `docs/09-ARCHITECTURE-REVIEW.md` and `docs/_historico/` are historical records, not current guidance.
- `contracts/*.json` are hand-written and authoritative until DF-002 generates them from Rust types in `crates/protocol`. Keep them in step with `docs/04-ERD.md` and `docs/06-INTEGRATION-CONTRACTS.md`.
- `spikes/*/CRITERIOS.md` is frozen, with its SHA-256 recorded in the ADR. Never edit it; deviations go in `RESULTADOS.md`.
- Requirement changes also touch the traceability table in `backlog/README.md` (FR → epic → test ID). Retired IDs are not reused.
- Spike code is disposable: never a dependency, never copied into the product without review.
- Before each epic: plan, affected files, risks and tests.
- Language: domain terms in code are in English; user-facing text is Portuguese (pt-MZ) and externalised. Existing docs mix both, so follow the language of the file or section being edited.




# Rust Engineering Guidelines

## Technology
- Language: Rust
- Package manager: Cargo
- Toolchain: stable
- Edition: 2024

## Architecture
- Prefer simple, modular architecture.
- Separate business logic from infrastructure.
- Use explicit module boundaries.
- Avoid unnecessary abstractions.
- Prefer composition over complex inheritance-like patterns.

## Code Quality
- Follow idiomatic Rust.
- Avoid unnecessary cloning.
- Handle errors using Result and ?.
- Avoid unwrap() and expect() in production code.
- Prefer explicit types where they improve readability.
- Document public APIs.

## Testing
- Unit tests for business logic.
- Integration tests for external boundaries.
- Test edge cases and failure scenarios.
- Run cargo test before completion.

## Quality Gates
- cargo fmt --all -- --check
- cargo clippy --all-targets --all-features -- -D warnings
- cargo test --all-targets

## Security
- Validate external inputs.
- Avoid unsafe Rust unless justified.
- Never hardcode secrets.
- Audit dependencies with cargo audit.
