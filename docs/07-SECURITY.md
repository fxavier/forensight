# Security architecture and threat model

**Version:** 2.1, aligned with ADR-013.

## 1. Security objectives

Confidentiality, integrity, provenance, availability and accountability of evidence and case metadata. Devices, imported files, USB responses, parsers and third-party components are assumed malicious or malformed.

## 2. Threat model

| Threat | Impact | Primary controls | Residual risk |
|---|---|---|---|
| Unauthorised operator | Exposure or tampering | Per-case keys, RBAC, session lock | A member can misuse content they may legitimately read |
| Administrator reading cases | Exposure | Admin role holds no case key | Admin controls the machine and could install malware |
| Insider alters custody | Loss of evidentiary trust | Hash chain, external checkpoints, independent verifier | Events after the last external checkpoint |
| Rollback of the database | Hidden events | External checkpoint; broker refuses signing regressions | Undetected if no checkpoint left the machine |
| Malware as the same OS user | Theft, key compromise | OS hardening, key lifetime limits, separate broker | **Not preventable** by this product |
| Malicious USB device | Host compromise | Unprivileged worker, bounded protocol parsing | OS driver vulnerabilities |
| Hostile file | Parser compromise or denial of service | Rust, WebAssembly sandbox, budgets, fuzzing | Sandbox escape; logic errors |
| Fabricated recovered records | False evidence | Statistical weight, structural anchor, mandatory label | Not zero; see spike 001 |
| Stolen workstation | Disclosure | Vault and database encryption, full-disk encryption | Weak passwords |
| Lost OS profile or hardware | Loss of evidence | Offline recovery key, tested; case backup | Loss of both |
| Power loss | Corrupted or falsely complete evidence | Seal journal, durable flush, reconciliation | Session may end `PARTIAL` |
| Remote wipe of device | Loss of source | Network isolation checklist before connection | Command already received |
| Supply-chain compromise | Runtime compromise | Locked dependencies, advisories, SBOM, signed builds | Compromised upstream release |
| Accidental cloud sync | Exfiltration | Warning when vault is in a synced folder | User override |

## 3. Identity and authorization

- Local accounts. Password unwraps the user's private key through Argon2id; parameters are benchmarked on minimum hardware and versioned.
- Roles: `ADMIN`, `LAB_MANAGER`, `OPERATOR`, `EXAMINER`, `REVIEWER`. Case membership is separate and is enforced by possession of the wrapped case key.
- Permissions are checked in the dispatcher for every command, never only in the UI.
- Recent reauthentication is required for approval, export and recovery.
- Policy option: plan approver must differ from operator.
- Auto-lock after inactivity discards keys in the broker. Running sessions keep only the keys of their case.
- Login throttling; no default accounts or passwords.

## 4. Cryptography and key management

```text
password ──Argon2id──► KEK ─┐
OS key store secret ────────┴─► user private key ──► CaseKey, one copy per member
offline recovery public key ─────────────────────► CaseKey, recovery copy
CaseKey ──HKDF──► K_db ──► case.db
        └─HKDF──► K_vault ──HKDF(header, objectId)──► object key ──► segments
```

- Objects use segmented AEAD: AES-256-GCM in the STREAM construction, 1 MiB segments, header and object identity bound to key derivation and associated data. A single GCM invocation is limited to 2^39−256 bits ([NIST SP 800-38D](https://csrc.nist.gov/pubs/sp/800/38/d/final)) and authenticates only at the end; segmentation removes both problems.
- Use maintained implementations. Do not design new constructions.
- Unauthenticated plaintext never leaves the vault crate.
- The OS key store binds keys to the workstation. Its loss is recoverable with the offline key; it is never the only copy.
- Recovery key: generated at bootstrap, stored outside the machine under the client's custody, and tested before the first case can be created.
- Removing a member prevents future unwraps. It does not erase keys that person already obtained; rotate the case key when required.
- `app.db` is encrypted with a key held by the OS key store. It contains no case content.
- Algorithm and version identifiers are stored with every object. No secrets in logs.

Neither vault nor disk encryption protects data while a session is unlocked on a compromised host.

## 5. Evidence integrity and chain of custody

- Seal sequence and reconciliation: `06-INTEGRATION-CONTRACTS.md`, section 7.
- Custody chain: one per case, sequence without gaps, canonical JSON, domain-separated SHA-256.
- **External checkpoint** at session seal, export and case closure: sequence, hash and signature leave the machine, at least printed on the report and included in the package.
- Optional RFC 3161 timestamp through a request file carried to a connected machine.
- Assurance statement for reports and marketing: *"tampering is detectable up to the last external checkpoint"*.
- Checkpoint signatures prove which installation signed. They do not stop the owner of the machine from rewriting later events.

## 6. Process isolation

- No elevation. Broker, acquisition and parsing are separate processes.
- Parsers run in Wasmtime with no WASI and three host functions, limited in memory, instructions and wall time.
- Platform sandboxes (AppContainer, seccomp/Landlock, macOS sandbox) are a second layer, added in 0.4.
- Tauri: minimal capabilities, strict CSP, no remote content, no arbitrary navigation.
- Child processes: absolute paths, fixed arguments, sanitized environment, verified binaries.

## 7. Storage

- Databases, WAL files, FTS indexes, previews, staging and temporary files are encrypted or do not exist. A release gate searches the disk for known plaintext.
- Crash dumps are disabled or restricted, since they may contain keys.
- Backups contain ciphertext and wrapped keys, and are verified after creation.
- Warn when the vault location appears to be a synced folder or removable media.
- Secure deletion on SSD is not claimed.

## 8. Network and telemetry

- No outbound calls and no listening ports. The official `adb` server is not used, because it listens on TCP 5037 ([Android documentation](https://developer.android.com/tools/adb)).
- Updates and parser modules are signed offline packages.
- Egress and open-port tests run in CI and in the lab.

## 9. Secure development lifecycle

- Threat model reviewed for each provider and parser.
- `unsafe` only in `platform/*` and the parser guest binding, with a documented justification.
- Safe Rust does not prevent logic errors or denial of service: spike 001 found both. Fuzzing, budgets and ground-truth comparison are mandatory for every parser.
- `cargo-deny`, secret scanning, `npm audit`, SBOM, signed artifacts, provenance attestations.
- Vulnerability handling process and declared support period.
- External penetration test before 1.0.

## 10. Scope boundary

The system extracts, analyses and reports. It does not interpret or apply law, validate authorisations, track legal deadlines or decide what may be examined or disclosed. Those decisions belong to the people operating it.

What it does provide is technical traceability: who did what, when, on which plan, with which method and result. Purpose and authorisation reference are free-text fields that are recorded and reported, never evaluated.

## 11. Operational controls

- Procedure for device isolation, seizure documentation and handover, aligned with [ISO/IEC 27037](https://www.iso.org/standard/44381.html) and [NIST SP 800-101r1](https://csrc.nist.gov/pubs/sp/800/101/r1/final).
- Named custodian for recovery keys and external checkpoints.
- Training record for operators and examiners.
- Development and support use only synthetic data or consented devices.
- Support never receives evidence. Diagnostics are exported only after redaction and review by the client.
