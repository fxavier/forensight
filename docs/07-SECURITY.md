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
| Program files replaced or mixed between versions | Runtime compromise | The installer refuses any folder outside `Program Files`, where only an administrator writes; signed component manifest checked before each broker start | An administrator can also replace the app, which holds the key and does the check |
| Supply-chain compromise | Runtime compromise | Locked dependencies, advisories, SBOM, signed builds | Compromised upstream release |
| Accidental cloud sync | Exfiltration | Warning when vault is in a synced folder | User override |

## 3. Identity and authorization

- Local accounts. Password unwraps the user's private key through Argon2id; parameters are benchmarked on minimum hardware and versioned.
- Roles: `ADMIN`, `LAB_MANAGER`, `OPERATOR`, `EXAMINER`, `REVIEWER`. Case membership is separate: it needs a copy of the case key and being listed in the case. The copy is the cryptographic barrier. The list is checked by the app, and covers a removal whose copy was not yet revoked.
- Permissions are checked in the dispatcher for every command, never only in the UI.
- Recent reauthentication, in the last 5 minutes, is required for approval, export, generating the recovery key and recovery.
- Policy option: plan approver must differ from operator.
- Auto-lock after 10 minutes of inactivity discards keys in the broker. Every command except `get_app_status` counts as activity. Running sessions keep only the keys of their case.
- The audit records how each session ends: by the user, replaced by another login, or because the application closed. Ending a locked session proves no identity, so that event has no actor. A login with no later end means the process was killed, the machine lost power or the event could not be written.
- Login throttling: after 5 consecutive failures an account waits 30 seconds, doubling with each new failure up to 15 minutes. The count is kept in `app.db`, so restarting does not clear it. Unknown usernames wait the same way, counted only in memory. No default accounts or passwords.
- Forgotten password: an administrator resets the same account (ADR-021). This revokes the current key, ends open sessions, grants no case and issues a random, single-use temporary password valid for 24 hours. Any member of a case may *restore* a colleague who is still listed as a member; only a `LAB_MANAGER` may *add* someone new. A removed member cannot be restored. The offline recovery key is used only for cases with no other working member. Every step is audited.
- Every new public key, from account creation or reset, starts *unverified* and cannot receive any case. Another user compares its short code with the owner, in person and with the owner logged in, and marks it *verified*; whoever created or reset the account cannot do so. Without this, an administrator could reset an account, log in as that user and wait to be added or restored. One person can install the product, but no case can be created until both of its members have verified keys.
- Every case has at least two members, one of them a `LAB_MANAGER`, chosen by the creator. Removing the last manager is refused. Managers are never added automatically, so a case can be kept from a conflicted one.
- With a temporary password, on a new or reset account, the only permitted operation is setting a definitive one. The key pair is generated after that, so it is never protected by a password the administrator knows. The definitive password must differ from the temporary one.
- The temporary password is erased when it is used to log in, not when the new one is set. Leaving before setting one requires a reset. Such a session has no key to unlock again, so inactivity ends it instead of locking it. Changing the clock can shorten the 24 hours but not extend them while the application is open. Setting it back while the application is closed, or less than a minute before closing it, can add up to 24 hours each time.
- Verification happens on the owner's screen: the owner is logged in and the other person proves who they are there, with their own username and password. The session stays the owner's. Their attempts count for the same throttling as logins.
- Nobody in the chain of accounts that created or reset the owner's account can verify the key, not only the direct issuer. The verifier must also have a verified key, unless no enabled account outside that chain has one: the first verification cannot come from a verified person. **What remains:** an administrator with several accounts can verify keys alone while that exception applies. It applies at the start, whenever the only verified people are in that chain, and again if every other verified account is disabled or reset, and accounts verified that way stay verified. This can reach existing cases: an administrator can reset a member, log in as them and verify the new key with a second account. A member who still opens the case must then restore them, but may be deceived, because the reset account keeps the colleague's name. The exception can apply even while that member is verified, if they are in the chain of the reset account. The screen asks whoever restores to confirm the reset with the colleague in person and to check who verified the key. The list shows who verified each key, with their username, and when. Verifications, refusals and wrong passwords are audited; attempts blocked by throttling are not (ADR-023).
- The screen gives the same answer for an unknown name, a disabled account and a temporary password that no longer works. The audit records which one it was, so an owner whose temporary password was used first leaves a trace.
- Revoking a user key does not undo copies already made. If compromise is suspected, not just forgetting, rotate the key of every affected case.

### Permission table (0.1)

Case actions also require case membership. Commands for later releases are added with their epic.

| Commands | OPERATOR | EXAMINER | LAB_MANAGER | REVIEWER | ADMIN |
|---|:-:|:-:|:-:|:-:|:-:|
| `create_case` | ✓ | – | ✓ | – | – |
| `close_case`, `reopen_case`, `archive_case` | – | – | ✓ | – | – |
| `set_case_member` | – | – | ✓ | – | – |
| `restore_case_member` | ✓ | ✓ | ✓ | ✓ | – |
| `select_import_source`, `select_device`, `prepare_import`, `start_import`, `cancel_import`, `remove_backup_password` | ✓ | – | ✓ | – | – |
| `void_import`, `restore_voided_import` | – | – | ✓ | – | – |
| `get_case`, `list_evidence`, `list_import_items`, `list_files`, `list_hash_lists`, `get_evidence`, `verify_evidence`, `cancel_verification`, `list_jobs`, `get_job`, `list_job_rows`, `list_artifacts`, `compare_artifacts`, `list_conversations`, `search_artifacts`, `list_links`, `get_conversation`, `get_document`, `list_images`, `list_similar_images`, `preview_media`, `open_media`, `read_media`, `list_backup_files`, `list_custody`, `verify_custody` | ✓ | ✓ | ✓ | ✓ | – |
| `start_processing`, `analyse_answers`, `read_images`, `identify_files`, `read_documents`, `compare_images`, `cancel_job`, `bookmark`, `bookmark_file`, `add_hash_list`, `use_hash_list` | – | ✓ | ✓ | – | – |
| `create_checkpoint`, `anchor_checkpoint`, `save_checkpoint` | ✓ | ✓ | ✓ | – | – |
| `preview_export`, `export_package` (`REPORT`) | ✓ | ✓ | ✓ | – | – |
| `preview_export`, `export_package` (`EVIDENCE_PACKAGE`), `cancel_export` | – | ✓ | ✓ | – | – |
| `list_users`, `verify_user_key`, `get_recovery_key` | ✓ | ✓ | ✓ | ✓ | ✓ |
| `create_user`, `reset_user`, `disable_user`, `set_user_role` | – | – | – | – | ✓ |
| `create_recovery_key`, `test_recovery_key`, `list_recoverable_cases`, `recover_case_access` | – | – | ✓ | – | – |
| `install_licence` | – | – | ✓ | – | ✓ |

- `list_users` shows every role the enabled accounts, their role and key code, because members are chosen from it. Only `ADMIN` also sees disabled accounts and pending temporary passwords.
- `set_user_role` is refused for an `ADMIN` with a verified key, who otherwise could become a lab manager through another account of their own (ADR-023). They need a new account, or a reset by another administrator, after which the new key must be verified again.
- `set_user_role`, `disable_user` and `reset_user` are refused on one's own account, so there is always an administrator who can log in. Nobody can reset the only administrator: the screen asks for a second one.
- `set_password` runs only in a session started with a temporary password.
- `list_cases` is open to every role: members see their own cases, `ADMIN` sees number and status only. Opening a case one is not a member of gives the same answer as one that does not exist.
- `create_case` refuses an `ADMIN` as the second member, because that role never opens a case.
- `set_user_role` is refused while the user is the last lab manager of any case. `disable_user` is allowed, because it may be urgent, and warns which case numbers are left without a manager. Only managers who can open the case count: not one whose account is disabled, or was reset and not restored.
- Both checks read `app.db`. If a change of members was interrupted and nobody has opened the case since, they can miss that a case is losing its last manager.
- A case left without a manager gets another when one of its members is given that role.
- `set_user_role` does not turn a member of any case into an `ADMIN`, who would keep that case's key (KEY-003). They must be removed from their cases first, or use another account.
- `set_case_member` works in any status. It never leaves fewer than two members, nor a case without a lab manager who can open it.
- `restore_case_member` needs a listed member with a verified key and no working copy. Restoring is one case at a time, and never by the person themselves, who cannot open the case.
- A closed case can be archived; a closed or archived one can be reopened, always with a reason. The reason is recorded in the case's custody and not in the audit, because it may describe the case.

## 4. Cryptography and key management

```text
password ──Argon2id──► KEK ─┐
OS key store secret ────────┴─► user private key ──► CaseKey, one copy per member
offline recovery public key ─────────────────────► CaseKey, recovery copy
CaseKey ──HKDF──► K_db ──► case.db
        └─HKDF──► K_vault ──HKDF(header, objectId)──► object key ──► segments
```

- Objects use segmented AEAD: AES-256-GCM in the STREAM construction, 1 MiB segments, header and object identity bound to key derivation. A single GCM invocation is limited to 2^39−256 bits ([NIST SP 800-38D](https://csrc.nist.gov/pubs/sp/800/38/d/final)) and authenticates only at the end; segmentation removes both problems.
- An object is a 40-byte header, 8 of format and version and 32 of random salt, followed by the segments. Key and nonce come from HKDF-SHA256 with the header as salt and the object ID as information, so every object has its own key. The object name is random and its size on disk reveals the approximate size of the file.
- Use maintained implementations. Do not design new constructions.
- Unauthenticated plaintext never leaves the vault crate.
- The OS key store binds keys to the workstation. Its loss is recoverable with the offline key; it is never the only copy.
- Recovery key: generated and tested by a `LAB_MANAGER` with a verified key, never by the administrator, before the first case can be created. It is stored outside the machine under the client's custody. Who generated it and when is audited and shown when a case is created.
- The recovery private key is derived with HKDF from a random 128-bit code, the same strength as X25519. The code is shown once, in 8 groups of 4 hexadecimal characters, to be written on paper; the product writes it to no file. The test asks for the code again after it leaves the screen, and neither process keeps it. The product cannot tell whether the person typed it from paper or from another copy they made.
- The recovery copy of each case key is also kept beside its `case.db`, so the folder of the case and the code are enough on another machine. Recovery needs a `LAB_MANAGER` with a verified key and a recent password, plus a second eligible member; it is refused while any member can still open the case. It is recorded in custody and in the audit, and wrong codes in the audit. The case keeps its first recovery key: its code still opens it, and the one of the new installation does not.
- For a case created by this installation, recovery uses the copy in `app.db`, not the file. A case that came from another one is recovered again from its `recovery.json`, because this installation does not keep the public key of the other. The file can be changed by whoever writes to the folder, so a failed attempt records no case number, and a successful one records the number read from inside the case.
- Recovery does not prove where a copied folder came from. The recovery public key is in clear in `recovery.json` and the wrapped copy does not authenticate who made it, so whoever can write to the copy on its way can replace the case with a wholly forged one that the same code opens, with a custody chain that verifies. Only a checkpoint kept outside both machines shows it. The screen of a recovered case says so.
- Recovery does not disable the copy left on the old machine. If both are used, they become two different cases with the same history; only an external checkpoint shows which one it covers.
- "Never by the administrator" is about the role, not the person. An administrator with several accounts can still generate the key while the exception of ADR-023 applies, or if a verified person confirms, in good faith, a lab manager account of theirs. A lab manager who holds the code may later become an administrator. Both leave events in the audit, and the screen shows who generated the key.
- An untested recovery key can be replaced, because its code may be lost. A tested one cannot, in 0.1: replacing it means wrapping every case key again. If a tested code is lost or exposed, existing cases still open for their members, but there is no recovery.
- Each copy of a case key is wrapped with HPKE in base mode ([RFC 9180](https://www.rfc-editor.org/rfc/rfc9180): X25519, HKDF-SHA256, AES-256-GCM). The case, the version of its key, the recipient and the version of theirs are bound to the copy, so it does not open as another. Base mode does not authenticate who made the copy.
- Removing a member prevents future unwraps. It does not erase keys that person already obtained; rotate the case key when required.
- `app.db` is encrypted with a key held by the OS key store. It contains no case content.
- The password of an iPhone backup goes to the broker once, to open the keys of that backup, and is not stored, logged or put in custody. The product never tries to guess one. The keys stay in `case.db`, encrypted with AES-256-GCM under a key derived from the vault key of the case, so later analyses do not ask again and the app never sees them in clear. Whoever may analyse the case can from then on read the whole backup without the password.
- The format of Apple does not authenticate what it encrypts: that a file is the one that was imported comes from the vault, which authenticates every segment before it is decrypted a second time. That a name belongs to a file comes only from the list of the backup, and the app says when the two do not match. The broker decrypts in memory, one segment at a time, and writes no decrypted copy. It refuses a backup that asks for more than 20 million rounds of key derivation, twice what an iPhone uses, because the derivation cannot be cancelled.
- The key of an encrypted WhatsApp copy, typed or in a sealed file, goes to the broker once and is not stored, logged or put in custody. The product never tries to guess one or picks a file by itself. The copy is authenticated as a whole (AES-256-GCM) before anything in it reaches the parser. A compressed database can only be read from the start, so for the time of the analysis it stays in a file without a name in the folder of the case, encrypted under a random key that exists only in memory; the system deletes the file when the broker closes it or dies. The broker itself decompresses it, with a library in Rust without `unsafe` and a limit of 64 GiB: that is the one format of the evidence, besides the key bag and the header of the copy, that is read outside the sandbox.
- Algorithm and version identifiers are stored with every object. No secrets in logs.
- Key material is erased from memory when dropped. This does not reach copies made by JSON decoding, the pipe between the processes or the webview.

Neither vault nor disk encryption protects data while a session is unlocked on a compromised host.

## 5. Evidence integrity and chain of custody

- Seal sequence and reconciliation: `06-INTEGRATION-CONTRACTS.md`, section 7.
- Custody chain: one per case, sequence without gaps, canonical JSON, domain-separated SHA-256.
- A **checkpoint** (sequence, hash, signature) is signed at session seal, export and case closure. It becomes **anchored**, and only then external, when a user takes it off the machine, printed or on removable media, and records where it was kept.
- The signature is Ed25519 over `forensight/checkpoint/v1`, a zero byte and the canonical JSON `[caseId, seq, eventHash]`. The key is a secret of its own in the OS key store, created when first needed; each checkpoint carries its public key.
- The broker keeps every checkpoint it signed next to the case's vault files, and never signs a lower sequence, nor the same one with another hash. The app also refuses to sign over a custody that no longer has the last signed event, even if it has grown past it, and the case shows it. Whoever controls the machine can delete those files, so only a checkpoint that left it is proof.
- Failing to sign never undoes a seal or a closure: it leaves more events unanchored. Signing adds no custody event; declaring an anchor does, so at least that one is always unanchored.
- It does not sign a custody whose chain is broken, because that checkpoint could never match. If the broker's record is behind the checkpoints of the case, the case says so.
- After a custody lost what was signed, for instance because an old copy was restored, that case is never signed again. In 0.1 there is no way to accept the loss: the warning stays, and the checkpoints kept outside are the proof.
- `verify_custody` compares the case with a checkpoint file chosen in a native dialog. The signature only shows that the file was not changed since it was signed, by whatever key it carries; the result says when the case has no checkpoint of that key, because anyone can then have made the file. It tells a shorter custody from one with other events in the place of those covered.
- `add_hash_list` reads a file from outside in the app, as `verify_custody` and `install_licence` do, and not in a worker: all it accepts is 64 hexadecimal digits per line, in safe Rust and with a limit of bytes and lines, and nothing else of the file is kept, shown or interpreted. The name and the origin are what the person wrote; the program does not confirm them.
- Anchoring never blocks work. The case always shows how many events are unanchored and since when, and reports state it. The system cannot verify that the copy exists, so reports say that the user *declared* it.
- An evidence package is recorded before it leaves, with the hash of its manifest, and the signature of that event goes inside it. By default it is encrypted with a code that is shown once and kept nowhere; in clear only if the user confirms it. The broker writes it, because only it decrypts objects, to the folder of the native dialog, and deletes it if it does not reach the end; if it cannot, custody and the screen say so. The code does not survive the screen being locked: a lost code means another export.
- A report is recorded in custody after the file is written, with its SHA-256, and a checkpoint covers it. The report is in clear and holds the names of the people in the custody; the screen says so before it leaves.
- Optional RFC 3161 timestamp through a request file carried to a connected machine.
- Assurance statement for reports and marketing: *"tampering is detectable up to the last external checkpoint"*.
- Checkpoint signatures prove which installation signed. They do not stop the owner of the machine from rewriting later events.

## 6. Process isolation

- No elevation. Broker, acquisition and parsing are separate processes.
- Parsers run in Wasmtime with no WASI and three host functions, limited in memory, instructions, time and output. Each analysis has its own process, which holds no key, path or object identifier, and the broker kills it from outside when asked. The module is inside `forensight-runtime`, so the signed component manifest covers it.
- Platform sandboxes (AppContainer, seccomp/Landlock, macOS sandbox) are a second layer, added in 0.4.
- Tauri: minimal capabilities, strict CSP, no remote content, no arbitrary navigation.
- The window shows images only from `data:`, and only copies that the broker encoded from pixels; an original image never reaches it (ADR-025).
- A video or an audio does reach the window as it came, only after the person opens it and with a warning (ADR-025). It is served through the `forensight-media` scheme, which the CSP opens for `media-src` and nothing else, always with one of a fixed list of video and audio types, chosen by the first bytes and not by the name. Each part is a `read_media` command of the host, with its own check of session, role, member and voided import, so locking stops it. The window refuses every download, so the menu of the player cannot save the file without the export permission and the custody. What is on the screen can still be printed or captured, as any screen can. A malicious file that takes over the window reaches what the person reaches in the open session, and no keys.
- Child processes: absolute paths, fixed arguments, sanitized environment, verified binaries.

## 7. Storage

- Databases, WAL files, FTS indexes, previews, staging and temporary files are encrypted or do not exist. A release gate searches the disk for known plaintext.
- The search index is inside `case.db`, under the same key, and is made only while a member of the case has the vault open. It is not evidence and never decides alone what is found: a search reads what the index points at (`04`, *Search index*). Someone who can change `case.db` could hide records from a search by changing the index, as by changing the tables themselves.
- On Windows the WebView2 profile is private and its form filling is off. A WebView2 older than version 101 ignores the private profile, and the product does not check the version. Without these settings, WebView2 stored the text typed in the forms in clear, the recovery code included.
- Crash dumps are disabled or restricted, since they may contain keys.
- Backups contain ciphertext and wrapped keys, and are verified after creation.
- Warn when the vault location appears to be a synced folder or removable media.
- Secure deletion on SSD is not claimed.

### Licence (ADR-024)

- Everything works for 30 days from the first account; after that, a licence is needed to run `create_case`, `select_import_source`, `select_device`, `prepare_import` and `start_import`. No other command asks for it, so existing cases always open, verify, analyse, recover and export. The dispatcher decides, and an import that already started ends.
- A licence is a file signed with Ed25519 over `forensight/licence/v1`, a zero byte and the canonical JSON `[client, installation, validUntil]`. The app holds only the public key, given when it is built, and checks the signature each time it opens `app.db`. The private key stays with who sells licences, and is not the one of the component manifest: the build refuses it if it is.
- `installation` is a random identifier created with `app.db`. It is not secret and says nothing about the computer.
- The time that counts is the latest one the app has seen, plus what passed while it is open. It is noted every minute, written every hour and on closing. So setting the clock back never brings a deadline back, but it can slow it: with the clock kept behind, the time that passes with the app closed is not counted. The screen says that the computer already showed a later time.
- Nothing is noted before the first account, and the setup screen shows the time, so that a wrong clock can be corrected first. If the first account is created with the clock behind, the trial ends that much earlier.
- A clock set far ahead later, even by mistake, brings the deadline closer for good. Only a new licence solves it.
- It protects against carelessness, not fraud: whoever controls the computer can delete the data, and with it the accounts, or replace the app.

## 8. Network and telemetry

- No outbound calls and no listening ports. The official `adb` server is not used, because it listens on TCP 5037 ([Android documentation](https://developer.android.com/tools/adb)).
- The phone identifies this computer by an ADB key of this installation, made from a secret in the OS key store. It opens nothing of the vault. "Always allow" on the phone trusts it until someone revokes the authorisations of USB debugging there.
- An iPhone identifies this computer by certificates made from the same secret. The worker is a client of the service of Apple of this computer and opens no port; the address is fixed, and no environment variable changes it. Another program of the same user could stand in for that service. It could not open the encrypted session with the real phone, but the certificate of the phone is not checked, so it could pretend to be one: what identifies a phone is what it says of itself. The phone trusts this computer until someone resets its location and privacy.
- The temporary password of an iPhone backup (ADR-026) has 64 random bits. It is stored in `case.db`, which is encrypted, before it is set, and shown to the members of the case. It is not in the plan, the custody, the report or the logs. Whoever receives a package with that backup needs it from the operator. A password that was already in the phone is never changed: the phone only removes one that it is given.
- Nothing of an iPhone backup is written in clear: every file goes from the memory of the worker to the vault.
- The program sends an Android only reads, and asks an iPhone only for a backup and, if the operator accepted it, to set and remove a temporary backup password. The phone keeps, by itself, that it was connected and the key it accepted.
- Updates and parser modules are signed offline packages. In 0.1 an update is the signed installer, run over the old one; Windows shows who signed it, and the product does not check it by itself.
- WebView2 is started with name resolution blocked, except for `127.0.0.1`, which development uses and the CSP closes, because it contacts Microsoft by itself. A machine policy for WebView2 arguments can still change this.
- Egress and open-port tests run in CI and in the lab.

## 9. Secure development lifecycle

- Threat model reviewed for each provider and parser.
- `unsafe` only in `platform/*` and the parser guest binding, with a documented justification.
- Safe Rust does not prevent logic errors or denial of service: spike 001 found both. Fuzzing, budgets and ground-truth comparison are mandatory for every parser.
- The component manifest key and the code-signing certificate never enter the repository or CI, which uses throwaway ones. Whoever holds the manifest key can make a broker that the app accepts: `docs/10-RELEASE.md` says how to keep it.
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
