# CLAUDE.md

This file provides guidance to Claude Code (claude.ai/code) when working with code in this repository.

ForenSight is an offline desktop platform for authorised acquisition and forensic analysis of mobile devices. First client: police, Mozambique.

## Current state

**DF-001.1, the Windows installer (DF-001.2; the final certificate is still missing, #21; proved on Windows 11 x64), DF-002, DF-005.1, the recovery key and the recovery of a case on another machine (DF-003.1), cases with their members, status and custody (DF-004.2, part of DF-004.1, and DF-005.2), and the import of files and folders, their voiding and their verification (part of DF-003.2, and DF-007), and the export of a JSON report or of an evidence package with its verifier (DF-008): the workspace, CI, the IPC protocol, a supervised broker, the encrypted `app.db`, the session, the accounts, the recovery key, one encrypted `case.db` per case with its members and custody chain, the vault with its seal journal and its reconciliation after an interruption, the verification of sealed evidence with its incidents, signed checkpoints of the custody and where they were kept, the export of a JSON report and of a signed evidence package, `forensight-verify`, the acquisition worker, and the signed component manifest that the app checks before starting the broker.** Slice 0.2 (analysis, #50) has started: a sealed SQLite database, with its WAL, is read in Wasmtime in a process of its own, and its rows, with the recovered ones apart, stay in `case.db` and show on the screen (DF-011.1, DF-011.2). SMS and calls of Android and iPhone, and the MMS of Android with all their files, are read from those rows (DF-011.3, DF-012), and so are the messages, calls and groups of WhatsApp, with the file of each message if it is in the case; an encrypted copy (`crypt14`, `crypt15`) opens with its key (DF-011.4). A backup of iPhone, encrypted or not, opens from its `Manifest.db` and shows its files by their original names (DF-011.5). Rows also come back from the older versions of a page in the `-wal` and in the `-journal`, and two copies of a database can be compared (DF-011.6). The EXIF of all the images of an import is read in one job (date, place, camera), and JSON and XML files open as property lists do (DF-011.7). What each file of an import is, whether its extension agrees and whether it shows signs of encryption are read from its bytes, when asked, in jobs that follow each other (DF-017.1). The sealed files of the whole case are listed together, filtered by import, type, name, wrong extension, encryption and identical copies, each copy with its origin; the content, once known, chooses the reader instead of the name, and custody says which did (DF-017.2). A sealed file can be marked, with a note, whether or not it was identified; the marked files of the chosen imports go to the report (`reportVersion` 1.2, `markedFiles`) and to a section of its PDF, with their hash, origin and what their bytes show, never their content (DF-017.3). Lists of known SHA-256 hashes, chosen in a native dialog, can be added to a case and no longer used, never deleted; the catalogue filters by them, and the screen and the report (version 1.3) say which list a file is in, never what it is (DF-018.3). From one image, the similar ones of the whole case are found by a 64-bit summary (dHash) made in the isolated image module, when asked, in jobs that follow each other; the screen says "similar", never "the same", which only the SHA-256 says, and counts what was not compared, as HEIC or an image on a plain background (DF-018.2). Its error rates were measured only with generated images. The search also finds, when asked, the sealed files by name, the text of the documents read and the images, each with the kind of its date; an image with an hour and no zone is counted apart, and what text was not searched is said (DF-017.5). Searches by words and by person use an index of three-letter pieces inside `case.db`, built in small batches when nothing else runs; it only chooses what to read, is not evidence, and can be made again. Very common words and words of one or two letters still read everything (DF-017.6). The text and metadata of PDF, DOCX, XLSX, PPTX and plain text, each piece with its page, sheet, slide or line, and the list of what a ZIP has inside, are read when asked from the files already identified, in jobs that follow each other; no password is tried, not even the empty one, no OCR is done, a letter that a PDF does not say is never guessed, and what was cut, is encrypted, is not recognised or is not read (DOC, XLS, PPT, RTF, ODF) is said (DF-017.4). The search was measured with 5 million messages: the empty timeline takes under 0.1 s, from totals kept when an analysis ends (DF-017.6). The messages and calls of an analysis are shown as conversations, by person or group, with the names that the contacts of the same import (Android, iPhone and WhatsApp) give to each number (part of DF-012). All the analyses of a case are searched together, by words, person, date, application and import, and with nothing to look for that is the timeline; what is found can be marked, with a note, apart from the evidence (DF-012). The messages and calls of the whole case are also counted by day and by hour, in UTC, and by who communicated with whom, and each count opens its records. The window has the open case and a search in its header, a menu on the left with the parts of that case, and a status bar; it shows one screen at a time, and the others stay mounted, only hidden. Evidence, records, conversations, images and analyses are three-pane workbenches; the rules and shared pieces are in `docs/11-UI.md`. A case opens on a summary with what it has and the next step, and equal refusals and custody events are shown together. The images of a message, of an analysis or of the evidence list show as copies converted in a process of its own; HEIC does not yet. Videos and audio open as they came, only when asked, and reach the window in parts (DF-012, ADR-025). The report has every marked record of the chosen imports, and comes out as `report.json` and as a PDF made from it (part of DF-013). An Android phone is extracted over USB, with ADB spoken directly and only reads: shared storage, memory cards, and what Android answers about SMS, MMS, calls and contacts, by parts chosen on the screen (part of DF-009 and DF-010). When it ends, the contacts, SMS and calls are analysed without being asked for, if who extracted may analyse; with the session locked, that waits until they are back. The whole extraction was tried only with a fake phone; its ADB client also passed with a real Galaxy A51, on macOS and on Windows 11 in a virtual machine, where the cable was not pulled out (#81). Only the main user of an Android is read; how many others it has is said before the plan, in the custody and in the report. An iPhone is extracted through the service of Apple of the computer, as one full backup that is sealed file by file as it arrives, and opens like an imported one (part of DF-015, ADR-026). If the operator accepts it, the program sets a temporary backup password, which brings the calls, and removes it at the end. It was tried only with a fake iPhone. Everything works for 30 days from the first account; then a signed yearly licence, checked offline, is needed to create cases and to import, and for nothing else (DF-016, ADR-024). Crates follow `docs/05-MONOREPO.md` but, except for `protocol`, `keys`, `vault`, `platform/keystore`, `platform/durability`, `platform/process`, `platform/usb`, `providers/android`, `providers/ios`, `storage-sqlite`, `app-services`, `domain/identity`, `domain/cases`, `domain/custody`, `domain/acquisition`, `domain/processing`, `package-format`, `components`, `parsers/parser-api`, `parsers/sqlite`, `parsers/structured-text`, `parsers/exif`, `parsers/image`, `parsers/signature`, `parsers/documents`, `report-pdf`, `wasm-host`, `test-support/broker`, `test-support/phone`, `test-support/iphone`, `apps/runtime`, `apps/verify` and `apps/desktop`, are empty placeholders. The spike in `spikes/` has its own Cargo workspace.

Decisions and gates (see `backlog/README.md`):
- Spike 001 is **approved**, including C10 on a GitHub Windows Server runner (`.github/workflows/spike-001.yml`). That does not certify the product: the installer and the real key store were proved on Windows 11 x64 (#21), and USB still needs a real Windows.
- ADR-014 to ADR-018 are *Accepted* (process split, key recovery, ADB transport, no Android agent in the MVP, time model). ADR-016 is conditional on spike 002.
- ADR-019 (Windows 11 x64 as the first certified platform; as amended, Windows 10 is not supported), ADR-022 (a keyless worker reads imported files), ADR-023 (who may verify a key), ADR-024 (licence), ADR-025 (how images, videos and audio are seen), ADR-026 (extraction of an iPhone by backup) and ADR-027 (analysis of files with our own parsers; IPED only as a reference, whose source is never opened; of DF-017 and DF-018, DF-017.1 to DF-017.6 and DF-018.1 to DF-018.3 are implemented) are *Accepted*. Items marked † in `docs/02-C4.md` still depend on spike 002; do not treat them as settled.
- The estimate for slice 0.1 is frozen in `backlog/ESTIMATIVA-0.1.md` (ADR-013, condition 2). Record actual days per story, whose type says whether they count as domain or rest; never edit the estimate.

**Git:** this folder has its own repository (`fxavier/forensight`). The user's home directory is also a repository, with an unrelated `origin`: if `.git` is ever missing here, git would silently use that one. Check that `git rev-parse --show-toplevel` ends in `/forensight` before any git operation.

## Commands

From the repository root. Needs rustup and Node 24 (`.nvmrc`); `rust-toolchain.toml` pins the compiler and adds the `wasm32-unknown-unknown` target, for which `crates/wasm-host/build.rs` compiles the parsers. Run `npm ci` and `npm run build` before any Cargo command: Tauri embeds the built frontend. On Windows, building SQLCipher's OpenSSL also needs Strawberry Perl, with `OPENSSL_SRC_PERL` set to its `perl.exe` when Git's perl comes first in `PATH`.

```bash
npm run lint && npm run typecheck && npm run test
cargo fmt --all -- --check
cargo clippy --workspace --all-targets --all-features --locked -- -D warnings
cargo test --workspace --all-features --locked
node scripts/check-boundaries.mjs                 # domain dependencies and #![forbid(unsafe_code)]
node --test scripts/check-boundaries.test.mjs
cargo deny --all-features --locked check          # needs cargo-deny installed
npm run tauri -- dev                              # run the app
npm run tauri -- build --no-bundle                # release binary, no installer
```

A release build needs `FORENSIGHT_COMPONENT_KEY` and a signed `components.json` in its resources (on Windows, next to it), or it never starts the broker, on purpose. Without `FORENSIGHT_LICENCE_KEY`, the public key of who issues licences, a build accepts none and only has the 30-day trial, also in development. `node scripts/build-installer.mjs` makes the installer of the system where it runs: `.exe`, `.dmg` or `.deb` (`docs/10-RELEASE.md`). Those of macOS and Linux are only for trying: neither is certified, and the first has only an ad hoc signature. `scripts/test-installer.ps1`, `scripts/test-journey.ps1` and `scripts/test-installer.sh` start the real product: run them only on a throwaway machine.

To measure an import with a large file or a folder: `FORENSIGHT_LARGE_FILE=<path> cargo test --release -p test-broker --test import -- --ignored --nocapture measure_a_large_file`.

To measure the analysis of a large database, in full or only the parser over a folder of them:

```bash
FORENSIGHT_LARGE_FILE=<path> cargo test --release -p test-broker --test import -- --ignored --nocapture measure_a_large_database
FORENSIGHT_DATABASES=<folder> cargo test --release -p wasm-host -- --ignored --nocapture measure
```

To measure the opening of a large iPhone backup, for which its two manifests are enough: `FORENSIGHT_LARGE_FILE=<folder> cargo test --release -p test-broker --test import -- --ignored --nocapture measure_a_large_backup`.

To measure the search in a large case: `FORENSIGHT_MESSAGES=5000000 cargo test --release -p app-services -- --ignored --nocapture measure_a_large_case`; the prototype of the index is `measure_a_trigram_index`.

To measure lists of hashes, in the case or only reading the file: `FORENSIGHT_HASHES=<n> FORENSIGHT_FILES=<n> cargo test --release -p storage-sqlite -- --ignored --nocapture measure_hash_lists` and `FORENSIGHT_HASHES=<n> cargo test --release -p app-services -- --ignored --nocapture measure_reading_a_hash_list`.

To measure the error rates of similar images, their time over a folder, and the search over many: `cargo test --release -p parser-image --test likeness -- --ignored --nocapture`, `FORENSIGHT_LIKENESS=1 FORENSIGHT_IMAGES=<folder> cargo test --release -p wasm-host -- --ignored --nocapture measure_images` and `cargo test --release -p storage-sqlite -- --ignored --nocapture measure_similar`.

To fuzz the SQLite parser with the 1 million cases that a release needs: `FUZZ_SQLITE=1000000 cargo test --release -p parser-sqlite --test hostile`.

To measure the EXIF of thousands of images: `FORENSIGHT_LARGE_FILE=<folder> cargo test --release -p test-broker --test import -- --ignored --nocapture measure_many_images`.

To fuzz the parser of property lists, JSON and XML, and the EXIF parser: `FUZZ_TEXT=1000000 cargo test --release -p parser-structured-text` and `FUZZ_EXIF=1000000 cargo test --release -p parser-exif`.

To measure the identification of the files of a folder, in full or only the parser: `FORENSIGHT_LARGE_FILE=<folder> cargo test --release -p test-broker --test import -- --ignored --nocapture measure_many_files` and `FORENSIGHT_FILES=<folder> cargo test --release -p wasm-host -- --ignored --nocapture measure_files`.

To fuzz the parser of signatures: `FUZZ_SIGNATURE=1000000 cargo test --release -p parser-signature`.

To fuzz the parser of documents, and to measure it over a folder, in full or only the parser: `FUZZ_DOCUMENTS=1000000 cargo test --release -p parser-documents`, `FORENSIGHT_LARGE_FILE=<folder> cargo test --release -p test-broker --test import -- --ignored --nocapture measure_many_documents` and `FORENSIGHT_FILES=<folder> cargo test --release -p wasm-host -- --ignored --nocapture measure_documents`.

To fuzz the ADB client against a hostile phone: `FUZZ_ADB=100000 cargo test --release -p provider-android`.

To fuzz the image converter, and to measure it over a folder of images: `FUZZ_IMAGE=100000 cargo test --release -p parser-image` and `FORENSIGHT_IMAGES=<folder> cargo test --release -p wasm-host -- --ignored --nocapture measure_images`.

To see a video and an audio play in a real window with the CSP of the product, without the broker (CI does it on Windows): `npm run build`, then `cargo run -p forensight-desktop --example player --features tauri/custom-protocol`.

To fuzz the verifier for longer: `FUZZ_PACKAGES=200000 cargo test --release -p forensight-verify damage -- --nocapture`.

`SEAL-002` fills the disk that holds the temporary folder, so it only runs on a small volume made for it (CI uses a tmpfs; on macOS use HFS+, because a small APFS volume refuses writes before it is full): `TMPDIR=<volume> cargo test -p test-broker --test import -- --ignored --exact --nocapture a_full_disk_leaves_the_earlier_evidence_intact`.

**Never let a test or a manual run ask the shipped `forensight-runtime` for keys:** it uses the OS key store of whoever runs it. **Nor reach a phone on the USB:** the test broker only knows the fake ones of `crates/test-support/phone` and `crates/test-support/iphone`, never the service of Apple of the machine. `crates/test-support/broker` is the same broker over a fake key store; tests that use the dispatcher belong there.

Single tests:

```bash
cargo test -p app-services version_matches_the_version_file
npm run test --workspace apps/desktop -- -t "shows the product version"
```

The version lives in `VERSION`, the root `Cargo.toml` and both `package.json` files; the first test above checks that they match. A library used by `crates/domain/*` must be listed, with its own dependencies, in `ALLOWED_IN_DOMAIN` in `scripts/check-boundaries.mjs`.

The contracts and `apps/desktop/src/generated.ts` are generated from Rust types; a test fails when they differ. Regenerate, then validate the examples:

```bash
UPDATE_CONTRACTS=1 cargo test -p protocol -p app-services -p package-format
uvx check-jsonschema --check-metaschema contracts/*.schema.json
uvx check-jsonschema --schemafile contracts/evidence-manifest.schema.json contracts/examples/evidence-manifest.json
```

Spike 001, from `spikes/001-sqlite-wal-hostil/` (needs rustup and Python 3):

```bash
./testar.sh                                                   # everything; fuzzing prints nothing for minutes
FUZZ_NATIVO=50000 FUZZ_SANDBOX=2000 ./testar.sh               # quick pass
cargo test --release -p vault --lib every_tamper_is_detected  # single test
```

`testar.sh` generates the fixtures and builds the WASM guest, so run it once before any single `runner` test.

## Architecture

Tauri 2 + React/TypeScript UI over an all-Rust local backend (ADR-013). No JVM, no Python in the MVP, no HTTP API, no listening TCP port.

| Process | Owns | Must never |
|---|---|---|
| App (Tauri host + domain crates) | Cases, RBAC, custody; only writer of SQLite | Hold vault keys |
| Broker | Keys, vault files, checkpoint signing, worker supervision | Decide authorisation or write SQLite |
| Acquisition worker | Device protocol and reading of imported files, one session per process | Receive a vault key or path |
| Parser worker | WASM parsers in Wasmtime, no WASI; imports only `size`, `read_at`, `emit` | Touch files directly |
| `forensight-verify` | Standalone check of exported packages | Depend on the product |

Broker and workers are one executable, `forensight-runtime`, with four modes: broker, `acquire`, `device` and `parse`. App ↔ broker is NDJSON over stdio; broker ↔ workers uses length-prefixed binary frames. stdout is protocol-only; logs go to stderr.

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
- `contracts/*.schema.json` are generated from Rust types in `crates/protocol`; never edit them by hand. Keep the types in step with `docs/04-ERD.md` and `docs/06-INTEGRATION-CONTRACTS.md`.
- `spikes/*/CRITERIOS.md` is frozen, with its SHA-256 recorded in the ADR. Never edit it; deviations go in `RESULTADOS.md`.
- Requirement changes also touch the traceability table in `backlog/README.md` (FR → epic → test ID). Retired IDs are not reused.
- Spike code is disposable: never a dependency, never copied into the product without review.
- Before each epic: plan, affected files, risks and tests.
- Language: domain terms in code are in English; user-facing text is Portuguese (pt-MZ) and externalised. Existing docs mix both, so follow the language of the file or section being edited.

## Agent skills

### Issue tracker

GitHub Issues in `fxavier/forensight`, via `gh`; external PRs are not a triage surface. See `docs/agents/issue-tracker.md`.

### Triage labels

The five default role names, unchanged. See `docs/agents/triage-labels.md`.

### Domain docs

Single-context; ADRs live in the single file `docs/03-ADRs.md`. See `docs/agents/domain.md`.




# Rust Engineering Guidelines

## Technology
- Language: Rust
- Package manager: Cargo
- Toolchain: exact version pinned in rust-toolchain.toml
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
- Audit dependencies with cargo-deny.
