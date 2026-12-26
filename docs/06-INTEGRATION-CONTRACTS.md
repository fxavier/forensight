# Integration contracts

**Version:** 2.1. Machine-readable schemas in `contracts/`. The former OpenAPI file described an HTTP transport the product does not have; it is archived in `docs/_historico/`.

## 1. Contract principles

- Rust types in `crates/protocol` are the source; JSON Schemas and TypeScript types are generated from them, and a test fails on drift. Regenerate with `UPDATE_CONTRACTS=1 cargo test -p protocol -p app-services`; never edit the generated files.
- Raw evidence never travels in JSON messages. There are two exceptions, both for the screen (ADR-025): the reduced copy of an image, made from pixels (`media.preview`), and the parts of a video or an audio that the person opened (`media.read`).
- stdout is protocol-only for child processes; logs go to stderr.
- Every request carries `requestId`, `protocolVersion` and `correlationId`.
- Unknown major versions are rejected. Unknown optional fields are ignored on events and rejected on requests.
- Credentials, full device identifiers and evidence content never appear in logs.

## 2. UI ↔ app process (Tauri commands)

| Area | Commands |
|---|---|
| Session | `get_app_status`, `bootstrap`, `login`, `set_password`, `logout`, `lock`, `reauthenticate` |
| Users | `list_users`, `create_user`, `set_user_role`, `disable_user`, `reset_user`, `verify_user_key` |
| Recovery | `get_recovery_key`, `create_recovery_key`, `test_recovery_key`, `list_recoverable_cases`, `recover_case_access` |
| Cases | `list_cases`, `create_case`, `get_case`, `close_case`, `reopen_case`, `archive_case`, `set_case_member`, `restore_case_member` |
| Import | `select_import_source`, `select_device`, `prepare_import`, `start_import`, `cancel_import`, `void_import`, `restore_voided_import` |
| Evidence | `list_evidence`, `list_import_items`, `get_evidence`, `verify_evidence`, `cancel_verification` |
| Custody | `list_custody`, `verify_custody`, `create_checkpoint`, `save_checkpoint`, `anchor_checkpoint` |
| Processing | `start_processing`, `read_images`, `cancel_job`, `list_jobs`, `get_job`, `list_job_rows`, `list_artifacts`, `compare_artifacts`, `list_conversations`, `get_conversation`, `list_images`, `preview_media`, `list_backup_files`, `search_artifacts`, `bookmark` |
| Export | `preview_export`, `export_package`, `cancel_export` |
| Licence | `install_licence` |

Rules:
- The UI cannot supply filesystem paths, shell commands or URLs. `select_import_source` opens a native dialog in the host and return an opaque reference. `save_checkpoint`, `verify_custody` and `export_package` also open one, and return only the name of the file, its hash, the one-time code of an encrypted package or the result of the comparison. The plan shown for confirmation includes the path, which the host already holds.
- `get_case` also settles what an interruption left in the vault (section 7). `unresolved` counts the objects it could not settle, or is `null` if it could not ask, which includes any time other work is running. It also gives the last verifications, how many objects ever failed one, and `unrecorded` when the last one could not be written to `case.db`: that warning lives in memory until a whole check is recorded. A failure the broker reported just before it died or the application closed may not reach the case, whose verification then ends as interrupted.
- `list_recoverable_cases` gives the cases in the data folder that nobody can open in this installation, and the path of that folder, only to be shown, and `unreadable`, how many more have a missing or damaged copy of the key: on another machine the user puts the folder of the case there, with the application closed. `recover_case_access` takes the code and a second member, under the same rules as `create_case`. A wrong code is `RECOVERY_CODE_WRONG` and is audited; a damaged copy is `CASE_UNREADABLE`; a case that someone can still open is `CASE_CHANGED`. That includes a case that went to another machine and came back: whoever still holds a copy of its key here opens it and adds the others. Members without an account here leave the case, and custody records their identifiers.
- `prepare_import` returns the plan and its hash. `start_import` confirms that hash: a plan prepared again, by someone else, for another case or already used is `PLAN_CHANGED`.
- A case cannot be closed or archived while it receives an import or an analysis: `IMPORT_RUNNING`.
- `void_import` marks an import that is no longer running, with a reason, in a case in any status; `restore_voided_import` removes the mark. The outcome, the objects and the custody stay, and the evidence can still be verified. `list_evidence` gives the mark in `voided`. `export_package` leaves out what comes from a voided import. `start_processing`, `read_images`, `list_jobs`, `get_job`, `list_job_rows`, `list_artifacts`, `search_artifacts`, `list_images`, `preview_media` and `list_backup_files` treat its objects as if they did not exist. The other commands that open content do not exist yet, and `get_evidence` must refuse it or leave it out; only a `CASE_BACKUP` keeps it.
- `select_import_source` takes a file or a folder, up to 500 000 items, and does not follow links. What cannot be imported (a link, a special file, a folder that cannot be listed, a name that is not Unicode or that Windows would change) stays in the plan with its reason, in `rejected`: the hash covers it, the operator sees it before confirming, and it makes the session `PARTIAL`. An empty subfolder leaves no trace.
- `select_device` looks at the one Android phone connected by USB and acquires nothing: it gives the same opaque reference as `select_import_source`, with what the phone says of itself, both clocks and, in `areas`, how many files and bytes there are, and how many files and folders cannot be read (`rejected`), in `RECORDS` (answers of the system: SMS, MMS, calls, contacts, properties and packages), `WHATSAPP`, `MEDIA` and `OTHER`. It waits for the person who has to accept on the screen of the phone, up to two minutes, without holding the other commands. `prepare_import` takes the chosen `areas`, empty for anything that is not a phone; what was left out is in the plan, those included, so the hash covers it, in custody and in the report. A folder that could not be opened stays in the plan as rejected whenever any area with files was chosen. From there on it is an import like the others, and its `source_type` is `ACQUISITION`. The size of an answer is `0` in the plan and known only once sealed. The errors are `DEVICE_NOT_FOUND`, `SEVERAL_DEVICES`, `DEVICE_NOT_AUTHORISED`, `DEVICE_BUSY`, `DEVICE_NO_ACCESS` and `DEVICE_LOST`.
- `cancel_import` answers once the request is in custody, with who made it. If that cannot be recorded, the import stops anyway and the answer is the error. An import that already ended is not an error.
- `list_evidence` gives each import with its totals and first items, those not acquired before the others; `list_import_items` gives the rest in pages. That order changes with each result, so the screen only asks for more pages after an import or a verification of that case ends. `list_custody` gives pages too, the latest first, and verifies the whole chain each time.
- `verify_evidence` checks one sealed object, or every one when `objectId` is `null`, in a case in any status. It answers once started. Quarantined objects are left out and counted. It never says it is complete unless it reached every object. `cancel_verification` stops it; any member can.
- `start_processing` analyses one sealed object of an open case, and answers once started. If the same folder of the same import has a `<name>-wal` or a `<name>-journal`, they go with it; if one exists but was not sealed, the job says `UNAVAILABLE`. An object that is not sealed in this case, or whose import was voided, is `NOTHING_TO_ANALYSE`. What was read is written to `case.db` as it arrives and stays even if the analysis stops, but the job is `COMPLETED` only if the module reached its end, its end record arrived and everything was written; otherwise it is `INCOMPLETE`, with the reason. Only the start and the end go to custody, as `ANALYSIS_STARTED` and `ANALYSIS_COMPLETED` (with the SHA-256 of the whole output) or `ANALYSIS_INCOMPLETE`. `cancel_job` stops it, and an analysis that already ended is not an error.
- `list_jobs` and `get_job` give the analyses, with the tables and the warnings of one of them. `list_job_rows` gives the rows of a table in pages, either those that are in the database or those that are not (`lost`), never both; `table` is `null` for the rows of no known table. `stillLive` says whether a live row has the same number, so a recovered one may be only an old copy of it; it is `null`, never `false`, when the table is not known or no longer has that name, or when some live rows may not have been read, as with a damaged or unsealed WAL, or a `-journal` that was not read or shows that the phone stopped in the middle of a change. `version` says in which older version of a page a recovered row was found, and is `null` when it was in the database as it opens. `gaps` says that a job left something unread even if it reached its end.
- When a job ends, the app reads the messages and calls from its rows (`crates/domain/processing`), without going back to the evidence: `sms`, `pdu` (MMS, with `addr` and `part`) and `calls` of Android, `message` and `ZCALLRECORD` of iPhone, and the messages, calls and groups of WhatsApp: `msgstore.db` before and after its change of 2022, `ChatStorage.sqlite` and `CallHistory.sqlite`. Contacts are read from `contacts2.db` of Android, `AddressBook.sqlitedb` of iPhone, and `wa.db` and `ContactsV2.sqlite` of WhatsApp, one record for each number or email, and one for each person without any. `names` gives, beside each number of a message, a call or a conversation, the names that the contacts of the same import give it, at most four (`more` says that there are others), each with the file it is from (`path`, and `elsewhere` if another file of the import gives the same name), because an import can hold two phones; it never replaces the number, `own` marks the name that the person chose, and `uncertain` one from a deleted contact or whose link to the number came from a deleted row. A message type or a call result that no reference tool knows is shown as unknown. An `@lid` address hides a phone number: on Android it is replaced when `jid_map` has the number; on iPhone, whose `LID.sqlite` is not read, it stays, even when `ContactsV2.sqlite` gives it a name, and the screen says that it is not a phone number. The other people of an Android group call are not read. A table with one of these names but without the columns it needs is reported in `artifactNotes`, never as an empty list; so are the answers of a phone about MMS, whose rows are kept but not yet shown as messages. `get_job` counts what was found, and `list_artifacts` gives the messages or the calls in pages, the latest first, those in the database or the others, never both. A text that could not be read says so (`textUnreadable`), and `textNote` says that the text of an MMS came from a deleted row, may lack a part, or could not be looked for, which is not the same as having no text. Delivery and read reports are not messages, and an MMS that the phone has not downloaded says so (`NOT_DOWNLOADED`); a deleted notice says only that a notice was found (`NOTICE_ONLY`), because Android deletes it after the download. A part that no message shows, because its message is no longer found or has other content now, is shown alone (`PART_ONLY`); a deleted part equal to one already shown is counted as a copy. `more` holds the files of a message after the first. The file of a message (`media`) is looked for in the sealed evidence of the case, first by its SHA-256 and then by its path in the phone, with the import of the database before the others. It is `PRESENT`, with `confirmed` false if it has the name but not the content that the message says, and `null` if that cannot be told, as in an encrypted iPhone backup; `MISSING`; or `AMBIGUOUS`, if different files have that name.
- `search_artifacts` looks in every analysis of the case, and with nothing to look for it is the timeline: messages and calls (or, if asked with `kind`, contacts or the people of groups), the latest first and those without a date last, those in the database or the others (`lost`), never both, with the total of each. `text` is words that must all appear, also inside other words, without accents or case, in the text, subject, files, numbers and the names kept in that database. `person` is a whole number, which only finds itself (with `+`, `00` or neither), a part of one, or a name, also looked for in the contacts of the same import, never of another. The dates are instants in UTC; the interface turns days of this computer into them. `application` is that of the database, told by its tables. Each result has its database, its raw time and the unit it is counted in. The time is counted in UTC by the database, and the offset of the phone's clock is unknown (ADR-018). What was left out is said: `undated`, `unread` (text missing or not readable, so the words may be there), `anonymous` (not known whose it is, so it may be of that person), `partial` (databases not wholly read, those of the contacts included when a name is looked for), `gaps` (others with warnings, mostly about deleted rows) and `repeated` (analyses of a database of which a more complete or later one is used).
- `bookmark` marks one message, call, contact or person of a group, with an optional note of up to 2000 characters, or removes the mark, in an open case. It changes neither the evidence nor the analysis and is not in the custody chain, which is about the evidence; `BOOKMARK` only grows, so who changed what, and when, stays. Every view of an artifact has its `bookmark`, and `search_artifacts` with `marked` gives only those, of every kind, also from analyses that a later one replaced: a message marked in two analyses of the same database comes twice. What comes from a voided import can neither be marked nor seen.
- `list_conversations` gives, in pages, the people and groups of one analysis, those with something in the database first and the latest first, and `get_conversation` gives the messages and calls of one of them together, by `key`, those in the database or the others (`lost`), never both. A conversation is the one that the application keeps: the `thread_id` of Android, the chat of iPhone and of WhatsApp. Where the application keeps none, as in the calls, it is the number, and only numbers that are surely the same are joined (`84 123 4567` and `+258841234567`): one person may have two conversations, but two people never share one because of a guess. `people` holds the other numbers seen in it, so what was joined can be checked. A live message is not put in a conversation, nor given a name, by a deleted row; and a message whose chat could not be found is never shown as private: its conversation is `uncertain`. `key` is `null` for what has neither conversation nor number that can be trusted. Conversations are not joined across analyses. An analysis made before migration 013 has none, and `artifactNotes` says so (`NO_CONVERSATIONS`).
- `compare_artifacts` gives, in pages, the messages, calls, group members or contacts in the database of one analysis (`jobId`) that have no equal in the database of another (`otherJobId`). Two are equal when direction, number, chat, time, text and kind of file are the same; the state is not compared, because it changes, except in contacts, where the name counts too. Recovered ones count on neither side. `otherRead` is false when the other copy may hold more than was read, and `otherTotal` is how many it has: what is missing was deleted, changed or never there, and the answer does not say which. `readdressed` marks those whose time, direction, text and kind of file are in the other copy with another number or chat, because WhatsApp can change the address of a whole chat.
- An iPhone backup is opened by `start_processing` on its `Manifest.db`, which `list_evidence` gives in `backups` when the `Manifest.plist` of the same folder is sealed too; giving a `password` for anything else, except a WhatsApp copy, is `NOT_A_BACKUP`. Without the password of an encrypted one, or with another, the job ends as `PASSWORD_NEEDED` or `PASSWORD_WRONG`. Custody says that a password was given (`passwordGiven`), and nothing keeps it. The files of the list get back the domain and the path they had on the phone: `list_backup_files` gives them in pages, by part of the name, without regard to case or accents, those in the list or those found in space it no longer uses (`lost`), never both, and `original` gives that name in the evidence and in the analyses. From then on `start_processing` of a file of an encrypted backup reads it decrypted, and finds its `-wal` and `-journal` by the original name. What the list has and the import does not is counted in `artifactNotes`, as are the names that do not give the SHA-1 the iPhone puts on the disk (`BACKUP_NAMES_MISMATCH`), and a list that was not read whole (`BACKUP_LIST_PARTIAL`). A `-wal` is said not to exist only by a list read whole; otherwise, and for a file whose backup was not opened, the job says `UNAVAILABLE`. A `Manifest.plist` that cannot be understood does not stop the job: the `Manifest.db` is read as any database, with `BACKUP_NOT_OPENED`. A backup made before iOS 10 has no `Manifest.db` and is not read.
- An encrypted copy of WhatsApp on Android (`.crypt14` or `.crypt15`) is opened by `start_processing` on it, with the 64 digits of its key in `password`, or with a key file sealed in the same case in `keyObjectId`; `list_evidence` gives in `copies` the databases, and in `keyFiles` what has the name and the size of a key. The app never picks one. Without a key the job ends as `COPY_KEY_NEEDED`; with one that does not open the copy, or with a damaged copy, which cannot be told apart, as `COPY_KEY_WRONG`; and as `NOT_A_COPY` if it is something else. Custody says that a key was given (`keyGiven`) or which file (`keyFile`), and the SHA-256 of the database that was inside, which another tool must reach with the same key; the pages in the results are those of that database. A copy protected by a password or a passkey does not open: its key is with WhatsApp.
- The name of a file, the one it had on the phone if it is known, says what reads it: `.plist`, `.json`, `.xml`, the images (`.jpg`, `.jpeg`, `.heic`, `.heif`, `.hif`, `.avif`, `.png`, `.webp`, `.tif`, `.tiff`, `.dng`), and anything else as a SQLite database. What is inside only the parser sees, and it says so when it is something else.
- `read_images` reads the EXIF of the images of one import that were not read yet, all in one job, as many as fit in one request to the broker (about 5000, or 3000 of an encrypted backup); `list_evidence` gives in `unreadImages` how many are left, and asking again reads the next ones. An image that is damaged, or that cannot be read from the vault, never stops the others: `state` says `PARTIAL`, `UNKNOWN` (not an image, in spite of its name) or `UNREADABLE`, and only the last one is asked for again. Custody records the first image, how many there were, and the SHA-256 of the list of their identifiers and hashes, one `<objectId> <sha256>` per line, in the order of the job.
- `get_job` counts the images of a job in `images`, and `list_images` gives them in pages, those with a place first. `takenRaw` is the time of the clock of the camera, as it is in the image, and `takenKind` the field it came from; `takenMs` is in UTC and exists only when the image gives the time zone. `gpsMs` is the time of the satellites, always UTC. `place` needs both coordinates and both hemispheres, and is `null` at 0, 0, which is what is written without a fix. All of it comes from one block of EXIF, the one of the main image: a file may hold others, and mixing them would give an hour or a place that none of them says. `null` always means that the image does not say it, or that it cannot be understood. `number` is the one of the image in the tables of the job, where every field of the EXIF is. The metadata of videos and XMP are not read.
- `preview_media` gives a copy of one sealed image, `{width, height, jpeg}`, with the size of the original and the copy in base64, at most 1600 pixels wide or high, upright, over white, and only the first frame of an animation. The original never reaches the window (ADR-025). `failure` says why there is none: `UNKNOWN_FORMAT` (JPEG, PNG, WebP, GIF and BMP are known; HEIC is not), `DAMAGED`, `TOO_LARGE`, `FAILED`, `ALTERED`, `MISSING`, `UNREADABLE` or `KEY_MISSING`. A JPEG that was cut short shows what it has. It works in a case in any status, also while something else runs, stores nothing and adds nothing to the custody chain. If the session is locked meanwhile, the answer is `SESSION_LOCKED`.
- `open_media` says whether the window can try to play a sealed file: `{format, failure}`. `format` comes from the first bytes: `3gp`, `aac`, `amr`, `caf`, `flac`, `mov`, `mp3`, `mp4`, `ogg`, `wav` or `webm`. `failure` is as in `preview_media`. The window then asks for `forensight-media://localhost/<caseId>.<objectId>.<format>` (`http://forensight-media.localhost/…` on Windows), and the host answers each request, always with `206` and at most 512 KiB, by running `read_media`, which is not a command of the window. Whether it plays depends on the system: WebView2 has no AMR, and HEVC needs an extension: without it only the sound plays, and the screen says so.
- Imports, reconciliations, verifications, analyses and exports of a package run one at a time, in any case: `IMPORT_RUNNING`.
- `get_app_status` gives what is running (`IMPORT`, `RECOVERY`, `VERIFICATION`, `ANALYSIS` or `EXPORT`) and its percentage, or `null`. It does not count as activity, so the screen can wait for the end without defeating the automatic lock. Neither do `preview_media` and `read_media`, which the screen sends by itself; no other command is like them. So a long video locks the session in the middle, if nothing else is done.
- `preview_export` takes the imports the user chose and gives what goes in, what stays out and why (`NOT_SELECTED`, `RUNNING`, `VOIDED`), and the last custody event. A voided import stays out even if chosen. It also counts the marked records of each import, and gives the last change of any mark in `marks`, because marks are not in the custody chain. `export_package` confirms both numbers: if the case changed since the preview, the answer is `CASE_CHANGED`. For a `REPORT` it writes the `.json` and its PDF to the folder of the native dialog, never over another file, then records `REPORT_EXPORTED` with the name and SHA-256 of both and the choice, and signs a checkpoint. If one cannot be written or the event cannot be recorded, both are deleted; if the checkpoint cannot be signed, the export stands and `signed` is `false`. If the app is killed between the file and the event, the file stays without an event: custody never says that something left when it did not, but such a file has no record. In 0.1 `kind` is `REPORT` or `EVIDENCE_PACKAGE`.
- `export_package` of an `EVIDENCE_PACKAGE` works the other way round: it first records `PACKAGE_EXPORT_STARTED`, with the hash of the manifest, and signs it, because that signature goes inside the package (section 11). It answers once the broker started adding the objects, with the name of the file, the hash of the manifest and, unless `clear` is `true`, the code that opens it, which is shown once and kept nowhere. `clear` is the explicit confirmation that the package leaves without encryption. The end is recorded as `PACKAGE_EXPORTED` or `PACKAGE_EXPORT_FAILED`, with the reason and the object that caused it, and leaves no file if it failed. If the file could not be deleted, as when the drive was pulled out, or if it is not known whether the file is of this export, the event says so in `fileLeft` and the app asks the person to delete it. It is refused, before anything is recorded, if the custody is broken (`CUSTODY_BROKEN`) or if the choice has no sealed object (`NOTHING_TO_EXPORT`). It goes on if the session locks or ends. `cancel_export` stops it; any member who may export packages can. If the app and the broker are killed together, or only the app while a slow drive takes more than 3 s to stop, an incomplete file may stay at the destination, which the verifier rejects, and custody shows a start with no end.
- `get_app_status` gives in `licence`, once there is an account, the identifier of the installation, the client (`null` in the trial), when it ends, the days left (a day that began counts, and `0` is over) and, if the clock is more than a day behind the latest time seen, that time. Without a valid trial or licence, `create_case`, `select_import_source`, `select_device`, `prepare_import` and `start_import` are `LICENCE_REQUIRED`.
- `install_licence` opens a native dialog and keeps the chosen licence in place of the previous one, audited with the client and the last day. A file that is not a licence, or was changed, is `INVALID_LICENCE`; the others are `LICENCE_OF_ANOTHER_INSTALLATION`, `LICENCE_EXPIRED` and `LICENCE_SHORTER`, for one that ends before the one installed. A licence that ends before the trial does not shorten it.
- All commands require a session except `get_app_status`, `bootstrap` and `login`.
- `approve_plan`, `export_package`, `create_recovery_key` and `recover_case_access` require recent reauthentication.
- Progress reaches the UI through `get_app_status`, which the screen polls every 2 seconds: the window has no permission to listen to events. The broker sends it to the app at most 4 times per second. For an import it counts each byte twice, once read from the source and once reread from the vault.

## 3. App process ↔ broker

Transport: child process stdin/stdout, NDJSON, one UTF-8 object per line, at most 1 MiB.

Lifecycle:
1. The app launches the broker by absolute path, with the data folder as its only argument (`forensight-runtime broker <folder>`), after checking it against the signed component manifest.
   - `components.json`, next to the programs, holds the product version and the name, size and SHA-256 of each file, signed with Ed25519 over `"forensight/components/v1\0" || JCS([productVersion, files])`. The public key is built into the app.
   - The check runs before every start, including restarts, and the file stays open until the process exists; on Windows nobody can write to it meanwhile.
   - Only `forensight-runtime` is checked. If it or the manifest is missing or differs, or the version is another, the broker never starts, the refusal goes to the audit if `app.db` is open, or else to stderr, and the state is `altered` until the app is opened again. A file that cannot be read at that moment counts as a failed start and is tried again.
   - The other files in the manifest are for whoever checks an installation by hand. A release build with no key refuses too. Only a debug build with no key skips the check.
2. The app sends `hello` with its product version and a random nonce; the broker answers with its own and repeats the app's nonce. Any other message before it, or an invalid message at any time, closes the channel.
3. `vault.unlock` carries the password once. Argon2id runs in the broker, which keeps the user's private key open until `vault.lock`. The answer carries no keys: each case is opened when needed with `case.open`, which returns the key of its `case.db`, never a vault key.
4. The broker emits `heartbeat` every 5 s. After 3 misses the app treats it as dead. The heartbeat goes one way only: the broker learns of the app's death from EOF.
5. On broker death, running sessions become `INTERRUPTED` and the app records the event before restarting it, at most 3 times per minute. Until `app.db` exists (DF-005.1) the record is a line on stderr.
6. On app death the broker sees EOF, cancels workers, completes or rolls back the current journal step and exits.

| Request | Purpose |
|---|---|
| `storage.unlock` | Returns the `app.db` key, and never a vault key. The key is created only when the app says there is no `app.db` yet; if it is missing for an existing database, the answer is `KEY_UNAVAILABLE` |
| `user.create_key` | Generates a user's key pair, protected by the password and by a secret in the OS key store |
| `vault.unlock`, `vault.lock` | Session keys. A wrong password is `NOT_AUTHENTICATED`; unlocking again is how the app reauthenticates |
| `vault.check` | Checks another user's password without changing the open key. Used by the person who verifies a key in its owner's session |
| `user.issue_password`, `user.check_password` | Generates a temporary password with its Argon2id verifier; checks one. Neither opens nor creates a key |
| `recovery.create_key`, `recovery.check_key` | Generates the recovery key and returns its public key and code; checks a code against the public key. The broker keeps neither |
| `recovery.open_case` | Opens the recovery copy of a case with the code and wraps the case key for other people. Answers like `case.create_key`, needs no open session and keeps nothing. A wrong code is `NOT_AUTHENTICATED`; a copy that is not of this case and version, `INTEGRITY_CHECK_FAILED` |
| `case.create_key` | Generates a case key and wraps one copy per recipient, members and recovery key, with HPKE. Returns the copies, in the same order, and the key of `case.db`; the case key never leaves the broker |
| `case.open` | Unwraps the session user's copy and returns the key of `case.db`. `NOT_AUTHENTICATED` without an open session key; `INTEGRITY_CHECK_FAILED` if the copy is for another case, version or person, or was changed |
| `case.grant` | Unwraps the session user's copy and wraps the case key for one more person. Same errors as `case.open`. Whether that person may receive it is the app's decision. Restoring a colleague uses the same request; revoking a copy needs no broker |
| `device.scan` | `{scanId}`. Starts looking at the phone connected by USB, and gives up on any earlier look. Answers at once. The worker stays connected afterwards, so the phone does not ask twice, until the import, another scan or `vault.lock` |
| `device.part` | `{scanId, offset}`: `{text, done, failure}`, the next piece, at most 256 KiB, of one JSON per line: first what the phone says of itself, then each item. `failure`, only with `done`, is `NOT_FOUND`, `SEVERAL_DEVICES`, `NOT_AUTHORISED`, `BUSY`, `NO_ACCESS`, `LOST`, `OTHER_DEVICE`, `TOO_MANY_FILES` or `WORKER_FAILED`. Not asking for 30 s abandons the scan |
| `ingest.plan_part` | `{sessionId, offset, text}`: a piece of the canonical plan, which may not fit in one message. Offset 0 starts again; a piece out of place discards the others. At most 256 MiB in total |
| `ingest.cancel` | Stops the session. The item being read is discarded and ends as `CANCELLED`; one already being confirmed is finished; the rest stays `NOT_ATTEMPTED`. Items the plan already rejects are reported first, so they keep their reason. It takes effect when the next block arrives: a source disk that stops answering delays it |
| `ingest.start` | Import or acquisition, with a grant, for the plan already sent, and the session user's copy of the case key. Answers at once; the rest arrives as events with the same `correlationId`. One at a time |
| `object.commit` | Confirms that `case.db` recorded the result of these objects: `{caseId, objectIds}` |
| `object.verify` | `{verifyId, caseId, caseKeyVersion, wrappedKey}`. Rereads sealed objects and compares each with the hash and size in `case.db`. The list, `[{objectId, sha256, sizeBytes}]`, goes before it with `ingest.plan_part`, with `verifyId` as the session. Answers at once; `ingest.cancel` stops it, even in the middle of an object, and `ingest.finished` carries the `verifyId`. Not while anything else runs |
| `parse.start` | `{jobId, caseId, caseKeyVersion, wrappedKey, parser, sources}`. Analyses sealed objects, `sources` being `[{objectId, sizeBytes}, ...]` in the order the parser expects, `null` for one that does not exist. For `exif` they are all images: one that is missing or altered is told to the parser as unreadable, and does not end the job. A source of an encrypted iPhone backup also has `cipher`, `{keys, fileKey}`, and the parser gets it decrypted; `keys` is `null` when they are those of the encrypted source before it. `backup`, `{manifest, password}`, asks to open one first: its `Manifest.db` is the only source, and `manifest` is the `Manifest.plist`, read by the plist parser in a process of its own. Answers at once with `{parserVersion, moduleSha256}`, which identify every result; `ingest.cancel` stops it, even in the middle of a loop, by killing the process, and `ingest.finished` carries the `jobId`; only the key derivation of an encrypted backup, which takes seconds, ends before it stops. Not while anything else runs |
| `media.preview` | `{caseId, caseKeyVersion, wrappedKey, source}`, with `source` as in `parse.start`. Converts one image in the parser worker and answers with `{image, failure}`, as in `preview_media`. It takes at most 25 s for an image. Images are converted one at a time, beside a job, and the answer comes later: the broker goes on with other requests. `vault.lock` stops them, and answers only when no process and no key is left from them; what was still waiting gets `NOT_AUTHENTICATED` |
| `media.read` | `{file, offset}`, with `file` as the whole of `media.preview`. Gives `{part, failure}`, and `part` is `{size, bytes}`: the size of the file and up to 512 KiB in base64 from that byte, decrypted, also from an encrypted backup. Empty only from the end on. Each part is authenticated before it leaves, but the file is not compared with its hash: that is what `object.verify` is for |
| `checkpoint.sign` | Signs `{caseId, seq, eventHash}` and returns `{publicKey, signature}`. Needs no open session, because an import may end with it locked. `CHECKPOINT_REGRESSION` for a `seq` lower than the last one signed, or the same with another hash; the same position again returns the same signature |
| `checkpoint.last` | `{caseId}`: the last position signed for a case, `{last: {seq, eventHash}}`, or `null`. `INTEGRITY_CHECK_FAILED` if the broker's record of it was changed |
| `package.begin` | `{packageId, caseId, caseKeyVersion, wrappedKey, path, sealed, files}`. Creates the file of a package, never over another one, and declares the name and size of the five files that go before the objects. Returns `{code}`, `null` if the package is in clear. `STORAGE_UNAVAILABLE` if the file cannot be created |
| `package.part` | `{packageId, text}`: the content of those files, one after the other. Anything out of place discards the package |
| `package.write` | `{packageId}`. Adds the objects and finishes the file. The list goes before it with `ingest.plan_part`, as in `object.verify`. Answers at once; `ingest.cancel` stops it, or discards a package that was only begun. Not while anything else runs |
| `journal.pending` | `{caseId}`: up to 1000 objects of a case whose journal is still open, whether each is complete, whether there are more, and how many entries cannot be read |
| `journal.resume` | Finishes and rereads the complete objects it lists, with the session user's copy of the case key. Answers at once; each result arrives as in an import, and `ingest.finished` carries its `resumeId` instead of a session. Not while an import runs |

| Event | Meaning |
|---|---|
| `ingest.objects_ready` | These objects are in the vault, reread, with their hash confirmed: `{objects: [{sessionId, planItemId, objectId, sha256, sizeBytes}]}` |
| `ingest.item_finished` | An item ended without a sealed object: `{sessionId, planItemId, reasonCode, quarantinedObjectId}` |
| `object.verified` | One object was reread: `{verifyId, objectId, failure}`. `failure` is `null`, `ALTERED`, `MISSING` or `UNREADABLE` (the disk failed, so it is not known whether it changed). An object left halfway has no event |
| `parse.output` | `{jobId, more, data}`: the next piece of what the parser said, in base64, at most 512 KiB. `more` says that the block continues in the next event |
| `parse.finished` | `{jobId, stop, backup, copy}`. `stop` is `null` if the module reached its end; otherwise `CRASHED`, `MEMORY`, `INSTRUCTIONS`, `TIME`, `OUTPUT`, `WORKER_FAILED` or `CANCELLED`, or, for the object, `ALTERED`, `MISSING` or `UNREADABLE`; or, for an iPhone backup, `NOT_A_BACKUP`, `PASSWORD_NEEDED`, `PASSWORD_WRONG` or `KEY_MISSING`; or, for a WhatsApp copy, `COPY_KEY_NEEDED`, `COPY_KEY_WRONG`, `NOT_A_COPY`, or `NOT_STORED` if the disk could not hold the database. `copy` has the `sha256` and `sizeBytes` of the database that was in one, or is `null`. `backup` is `null` unless one was opened; its `keys` are those of the backup, encrypted under the case key so that only the broker can use them again, or `null` if the backup is not encrypted. `ingest.finished` comes next |
| `package.finished` | `{packageId, failure, objectId, sizeBytes, fileLeft}`. `failure` is `null` if the package is complete and durable; otherwise there is no file, unless `fileLeft` says it could not be deleted: `ALTERED`, `MISSING` or `UNREADABLE` for the object in `objectId`, `CANCELLED`, or `NOT_WRITTEN` if the destination failed. `ingest.finished` comes next, with the `packageId` |
| `ingest.progress` | `{sessionId, doneBytes, totalBytes}`, at most 4 per second |
| `ingest.finished` | Nothing more to expect from this session. The app computes its outcome from what it recorded |

The app sends the `ack` of an event after recording its result in `case.db`.

**Backpressure:** each stream has a window of 64 unacknowledged events; the sender blocks when it is full. The receiver answers with `ack`, which confirms every event of that `correlationId` up to `sequence`. Heartbeats need no `ack` and do not count. Progress events may be coalesced, outcomes may not: progress is only sent while less than half of the window is used, so it never delays an outcome.

**Idempotency:** repeating a `requestId` with the same content returns the original response; with other content it is a protocol violation. The broker remembers the last 256 responses, up to 8 MiB in total. Requests that carry secrets (`storage.unlock`, `device.part`, `package.begin`, `parse.start`, `media.preview` and `media.read`, which carry content, every `recovery.*`, `user.*` and `vault.*` except `vault.lock`) are never remembered: a repetition is executed again. `user.create_key` and `user.issue_password` then give another result, but change no state in the broker, so the app simply keeps the last answer.

## 4. Execution grant

Created by the app after checking session, permission and plan approval (for an import, the operator's confirmation). The pipe already authenticates the peer, so the grant is not signed; its hash is recorded in custody.

```json
{
  "grantId": "0194f2c0-7a8a-7b00-a000-0000000000aa",
  "sessionId": "0194f2c0-7a8a-7b00-a000-000000000003",
  "caseId": "0194f2c0-7a8a-7b00-a000-000000000005",
  "planHash": "sha256:9f86d081884c7d659a2feaa0c55ad015a3bf4f1b2b0b822cd15d6c15b0f00a08",
  "providerId": "android.adb.usb",
  "deviceRef": "device-local-ref",
  "expiresAt": "2026-12-23T11:30:00Z"
}
```

- Single use. The broker rejects a repeated `grantId`, an expired grant or a plan whose hash differs. It remembers used grants while it runs; after a restart, a grant lasts at most until its expiry, 5 minutes for an import, and the app never sends one twice.
- `ingest.start` carries the grant; the hash is checked over the whole plan received in parts. There is no separate `scope`: the plan is the only source.
- An import uses the reserved `providerId` `import.local` and no `deviceRef`. Its plan holds the absolute paths chosen in the native dialog, and a database chosen alone brings its `-wal`, `-shm` and `-journal`; the UI shows them but only sends back an opaque reference. The acquisition worker opens the files and streams their bytes to the broker (ADR-022).
- A phone uses `android.adb.usb`. Its plan has a `device`, with what the phone said, the clock of the workstation and what was left out, and `deviceRef` is made from the SHA-256 of its maker, model and serial number, because cheap phones repeat serial numbers. The broker refuses a grant whose `deviceRef` is not that of the plan (`GRANT_INVALID`), and the worker refuses any other phone; one without a serial number is only read while the first connection lasts. A plan without a `device` has no such field, so the hash of older plans does not change.

## 5. Message envelopes

Request:

```json
{
  "protocolVersion": "1.0",
  "kind": "request",
  "type": "checkpoint.sign",
  "requestId": "0194f2c0-7a8a-7b00-a000-000000000001",
  "correlationId": "0194f2c0-7a8a-7b00-a000-000000000002",
  "payload": { "caseId": "0194f2c0-7a8a-7b00-a000-000000000005", "seq": 42, "eventHash": "sha256:9f86d081884c7d659a2feaa0c55ad015a3bf4f1b2b0b822cd15d6c15b0f00a08" }
}
```

A response has `kind: "response"`, the same `requestId` and either `payload` or `error: { code, retryable, detail }`.

Event:

```json
{
  "protocolVersion": "1.0",
  "kind": "event",
  "type": "ingest.item_finished",
  "correlationId": "0194f2c0-7a8a-7b00-a000-000000000002",
  "sequence": 12,
  "occurredAt": "2026-12-23T09:30:00Z",
  "payload": { "sessionId": "0194f2c0-7a8a-7b00-a000-000000000003", "planItemId": "0194f2c0-7a8a-7b00-a000-0000000000b1", "reasonCode": "PERMISSION_DENIED", "quarantinedObjectId": null }
}
```

`sequence` starts at 1 per correlation ID, without gaps. A gap is a protocol error.

Acknowledgement:

```json
{ "protocolVersion": "1.0", "kind": "ack", "correlationId": "0194f2c0-7a8a-7b00-a000-000000000002", "sequence": 12 }
```

## 6. Broker ↔ workers

Workers move bytes, so they use length-prefixed binary frames: 1 byte type (1 control, 2 data), 4 bytes little-endian length, at most 1 MiB of payload. Control frames contain the JSON envelopes above; data frames contain raw bytes for one open object.

A worker never receives a vault path or key.

For an import the broker sends one `item.read` request per file, with the plan item. An item the plan already rejects is never sent. The worker answers with data frames and then a response whose `failure` is a reason code or `null`. The worker refuses links and anything that is not a regular file, and a file whose size or modification time is not the confirmed one, before and after reading. The broker refuses more bytes than the plan says, and believes the worker only about the file: a reason code about storage or integrity counts as `WORKER_FAILED`.

For a phone there is one worker, in the mode `device`, for the whole session. `device.open` gives it 32 bytes from which it makes the ADB key of this installation, which is not a key of the vault, and the `deviceRef` it must find; while it waits for the person it sends empty data frames, so the broker can give up. `device.list` streams the items, and `item.read` is as above. It asks only for reads: listing, attributes and content of files, and the fixed commands `getprop`, `date +%s`, `pm list packages -f -i` and `content query` over `content://sms`, `content://mms`, `content://mms/part`, `content://call_log/calls` and `content://com.android.contacts/data`, all in `crates/providers/android/src/phone.rs`. Nothing from the plan ever becomes part of a command. When the phone stops answering, the item ends as `DEVICE_UNAVAILABLE` and the rest stays `NOT_ATTEMPTED`; the import is never `COMPLETED`.

The answer of `content query` has no escapes: a text with a line that imitates another row cannot be told apart. So the longest free text is always the last column, and the first line of the sealed object says which columns were asked for. The last two lines are counts: the bytes of errors the phone wrote, and the lines of a second question that asks only for numbers, which no text can imitate. The parser says `CONTENT_AMBIGUOUS` when a row holds what looks like another, when a text holds what looks like the next column, or when there are more rows than counted; and `CONTENT_INCOMPLETE` when there are fewer, or there were errors. The answer is read twice: a forged row is only found out further on, so every row that may be forged, and the one that lost its end to it, is known before any is given, and each comes out as `truncated`. A message that arrives between the two questions also gives a warning. The other commands end with `forensight-end` and their exit status. An answer without its end, or with a failed command, is not sealed: the item fails as `SOURCE_UNREADABLE`. A text that is exactly `NULL` cannot be told from no value.

A worker ends when its stdin closes, even in the middle of a read. On Windows a Job Object also ends it with the broker.

## 7. Seal sequence

Files are sealed in batches of up to 64 files or 16 MiB; a larger file goes alone. Most of the time of a small file is waiting for the disk, so each step is done for the whole batch and waited for once, and no step begins before the previous one is durable.

The journal is one append-only file per batch, `cases/<caseId>/journal/<objectId of the first>`, not encrypted: it holds identifiers and states, never a name, path or hash. It starts with one line per object and `STAGING`; each later line is a state and an object, and a line cut before the object counts for none. A journal from before batches, with one object and states alone, is still read.

1. Broker writes the journal, and only then ciphertext to staging: `STAGING`.
2. Hash and size computed while writing; compared with the device hash when available. One wait makes all the contents durable, and another records `HASHED`. An item that fails leaves the batch without affecting the others.
3. Atomic move of each object into the case namespace, and one wait that makes the moves durable, before `MOVED` is written. On Windows each move waits on its own.
4. Broker opens each object again, rereads it from disk, decrypts, rehashes and emits `ingest.objects_ready`. If the check fails the object is `QUARANTINED` and never offered as evidence.
5. App writes the evidence rows as `SEALED` and one custody event per object, all in one transaction.
6. App sends `object.commit`; the broker marks the objects `CLOSED`, and removes the journal when none is left.

Only `CLOSED` and the removal of the journal do not wait for the disk: if a power cut loses either, reconciliation repeats the step. Waiting once for many files depends on the system handing them to the disk first without emptying its cache: `fsync` on macOS, `NtFlushBuffersFileEx` with `FLUSH_FLAGS_NO_SYNC` on Windows. On Linux, or on a Windows volume that does not support it, every file waits.

**Reconciliation** needs the case key, so it happens when a member opens the case (`get_case`) and no import is running, not at startup. Until then the import shows as `INTERRUPTED`. The app asks for `journal.pending` and compares it with `case.db`:

| Vault | `case.db` | Result |
|---|---|---|
| any | object recorded | committed |
| incomplete (`STAGING`) | item without outcome | item `FAILED`, reason `INTERRUPTED`; the bytes stay in `staging`, and custody has the object ID |
| complete | item without outcome, or failed because of the disk | `journal.resume`: moved if needed, reread, and then `SEALED` or `QUARANTINED` |
| incomplete (`STAGING`) | item with an outcome | committed: only the journal was missing |
| complete | item with another outcome | kept, and shown to the user as unresolved |
| any | item unknown, or unreadable journal | kept, and shown to the user as unresolved |

An interrupted session with nothing left to settle becomes `PARTIAL` if it has sealed objects, otherwise `FAILED`; never `COMPLETED`, even with every item sealed. A `FAILED` session that turns out to have a sealed object becomes `PARTIAL`. Custody records the person who opened the case, and `recovered: true` on each result. An object that cannot be read now is tried again only after the broker restarts; meanwhile its session stays `INTERRUPTED` and the screen says so.

A batch cut before `HASHED` leaves every item of it that had no outcome yet as `INTERRUPTED`, including one the broker had not begun to read; custody then has the ID reserved for its object, of which there may be no bytes. After it, each object is settled on its own, one per event, so that one the app cannot record does not hold back the others.

The app never deletes a sealed or incomplete object by itself. Only the broker removes what it was writing, when the read fails, is cancelled or does not fit on the disk, before any result is reported.

## 8. Provider interface

Conceptual contract:

```rust
pub trait AcquisitionProvider: Send + Sync {
    fn id(&self) -> &'static str;
    fn version(&self) -> &'static str;
    fn discover<'a>(&'a self, cancel: &'a CancellationToken)
        -> BoxFuture<'a, Result<Vec<DeviceDescriptor>, ProviderError>>;
    fn assess<'a>(&'a self, device: &'a DeviceDescriptor)
        -> BoxFuture<'a, Result<CapabilityReport, ProviderError>>;
    fn plan<'a>(&'a self, device: &'a DeviceDescriptor, scope: AcquisitionScope)
        -> BoxFuture<'a, Result<AcquisitionPlan, ProviderError>>;
    fn execute<'a>(&'a self, plan: &'a AcquisitionPlan, cx: &'a mut AcquisitionContext)
        -> BoxFuture<'a, Result<AcquisitionOutcome, ProviderError>>;
}
```

`AcquisitionContext` offers `log_interaction`, `read_clock`, `open_object`, `finish_item` and cancellation. The provider cannot choose output paths.

**Capability status:** `SUPPORTED`, `SUPPORTED_WITH_LIMITATIONS`, `NOT_SUPPORTED`, `NOT_AVAILABLE`, `PERMISSION_REQUIRED`, `PERMISSION_DENIED`, `DEVICE_LOCKED`, `UNKNOWN`. Each includes evidence source, provider version, device facts and validation date. `UNKNOWN` is never rendered as supported.

**Item outcome:** see `PLAN_ITEM.outcome` in `04-ERD.md`.

**Session outcome:** `COMPLETED` when every item is `ACQUIRED`; `PARTIAL` when at least one object was sealed and some item was not acquired; `FAILED` when nothing was sealed; `CANCELLED` when cancellation was acknowledged and left some item `CANCELLED` or `NOT_ATTEMPTED`: a cancellation that arrives after every item was attempted changes nothing. Sealed objects are always kept.

## 9. Parser host interface

WebAssembly module, no WASI, three imports: `size(src)`, `read_at(src, off, ptr, len)`, `emit(ptr, len)`. Limits per job: linear memory, fuel and wall time. The host treats all output as untrusted and rejects malformed blocks. This interface was exercised in spike 001. The output format of the SQLite parser is in `crates/parsers/sqlite/src/wire.rs`: first every table with its column names (twice when the WAL changed it: as it is and as it was; the sources are the database, its `-wal` and its `-journal`, in this order), then rows with their table number, origin and location, and numbered warnings, and last an end record. Output without the end record was cut short and must be reported as incomplete. The parser of property lists, JSON and XML (`crates/parsers/structured-text`) uses the same format: one table, `plist`, `json` or `xml`, with a row per value and the columns `path`, `type` and `value`, and page 0, because these files have no pages. The position of the source says the format: 0, 1 or 2, or 3 for an answer of `content query`, whose table has the name of its address (`content://sms`) and the columns that were asked for. It reads files up to 24 MiB, but a single value above about 12 MiB can exceed the memory of the module, and the job then ends as incomplete; it keeps what comes before the point where one is damaged. In XML, the path counts each element among all its siblings, from 1 (`smses[1]/sms[17]/@body`); text of spaces only is left out, and UTF-16 and the binary XML of Android are not read. ISO-8859-1 and Windows-1252 are converted; letters in any other encoding give `TEXT_ENCODING`. In JSON, a `/` in a name is written `\/` in the path. The EXIF parser (`crates/parsers/exif`) takes any number of images and gives two tables: `images`, with a row per image (`image`, `format`, `tags`, `state`), and `exif`, with a row per field (`image`, `block`, `group`, `tag`, `name`, `value`; `block` is 1 for the EXIF of the main image). `image` counts from 1, and is also the page of a warning. Fractions stay as they are (`1/50`).

Output goes straight to `case.db`, in events of bounded size (`parse.output`) held back by the acknowledgement window, and in transactions of about 4 MiB. It is not stored in the vault: a second copy of the content of a phone would double the disk it takes, and it can be made again from the sealed object with the same module.

Broker and parser worker speak in the frames of section 6. The broker sends `parse.run` with the parser and the size of each source, and nothing else: the worker does not know which objects they are. The worker asks for one segment of 1 MiB at a time with `segment.read` (`{source, index}`), answered by a data frame with bytes the vault has already authenticated, and keeps the last 64 in memory. Each block of output is one or more data frames, whose first byte says whether the block continues. The answer to `parse.run` comes last, with why it stopped. Any other message, a segment that does not exist or more output than the limit ends the job as `WORKER_FAILED`.

The image converter (`crates/parsers/image`) emits one block: the width and height of the original and of the result, as four little-endian `u32`, and three bytes per pixel; or one byte, 1 for an unknown format, 2 for a damaged file and 3 for one that is too large. The broker believes only a block with the size it announces, and encodes the JPEG itself. One worker converts the images of a case one after the other, each with fresh memory in the module, until an image of another case is asked for, the session is locked or ends, or something fails. Its limits are 512 MiB of memory, 2 × 10¹¹ instructions and 20 s for each image.

Limits of a job over `n` bytes: 64 MiB of memory, 20 000 `n` + 10¹¹ instructions, 600 s + `n` / 131 072 s of execution, without the waits, and 4 `n` + 256 MiB of output. The broker kills a worker that takes four times that long, waits included. An ordinary database takes about 100 instructions per byte. The parser has a budget of its own that ends first, with a warning and without losing what it had read.

## 10. Evidence manifest

Schema: `contracts/evidence-manifest.schema.json`. Example: `contracts/examples/evidence-manifest.json`.

## 11. Export package

A ZIP without compression containing, in this order, `manifest.json`, `checkpoint.json`, `custody.jsonl`, `report.json`, `VERIFY.txt` and the sealed objects of the chosen imports, as `objects/<objectId>`: the original names may be hostile and are only in the report. Schemas: `contracts/package-manifest.schema.json` and `contracts/report.schema.json`. `report.json` is canonical JSON without generation time, so the same input yields the same bytes. The PDF is a rendering and is not the reference.

`records` holds every marked record of the chosen imports, whole, with the note, who marked it, where it is in the database, and its files, without their content; `analyses` says which databases they came from, who read them and whether they were read whole. Records that were recovered have `live` false and come after the others. A file of a message that is in an import left out is only `EXCLUDED`. `reportVersion` is `1.1` since `records` exists; no version 1.0 was ever delivered.

The PDF (`crates/report-pdf`) goes with a `REPORT`, beside its `.json`, and never inside a package. It is made from the report and nothing else, and has the name and SHA-256 of the `.json` on every page. It has the marked records and a summary of the rest: the full list of files and the custody chain are only in the `.json`. It has no generation time, so the same report gives the same bytes. It draws Latin, Greek, Cyrillic and emoji; any other character, and any that is invisible or changes the order of the text, shows its code, such as `[U+202E]`. A text longer than 20,000 characters is cut, and says so.

`report.json` (types in `crates/package-format`) holds the case, the chosen imports with their method, plan hash, versions and the outcome of every item, the imports left out and why, every verification and incident, the last declared anchor, the number of unanchored events and what the report does not prove, in `limitations`. It also holds the whole custody chain, even when broken, which `custody.broken` says. An event of an import that was left out keeps its place and hashes, has only the SHA-256 of its `detail`, and says so in `withheld`: `eventHash` covers that SHA-256, so the chain is still checked from start to end. The same goes for an event about one object of such an import, and, when something was left out and the chain is broken, for every event from the break on, because an altered event no longer says which import it belongs to. A verification of the whole case counts the objects left out too; `limitations` says so, and says if a verification could not be recorded. A report on its own is not signed: whoever receives it compares its SHA-256 with the one the exporter gives by another channel, or with the custody of the case. It is not encrypted.

What proves what:
- `checkpoint.json` signs the last event of `custody.jsonl`, in the format of `save_checkpoint`.
- That event is `PACKAGE_EXPORT_STARTED` and holds the SHA-256 of `manifest.json`.
- `manifest.json` holds the size and SHA-256 of `report.json`, `VERIFY.txt` and every object.
- `custody.jsonl` has one event per line: those of `custody.events` in the report, with the same details withheld, and the one of this export.

A quarantined object is never packaged, and the report says it is quarantined. An object that no longer matches what the case recorded stops the export. The verifier requires every object that the report lists as `SEALED`, and no other. An import cannot be voided while a package of its case is being written: whoever voids it waits or cancels the export.

Objects are exported in clear only after explicit confirmation, in a `.zip` that any program opens. Otherwise the package is a `.fsp`: the whole ZIP, names included, encrypted with AES-256-GCM in segments of 1 MiB (STREAM), with a key derived by HKDF from a random 128-bit code. The product generates the code, so nobody chooses a weak one. A recipient key would need the recipient to have one before the export, which nobody has yet.

`forensight-verify <package> [--checkpoint <file>] [--extrair <new folder>]` reads the package once, from start to end, and accepts only the exact bytes the format allows: every header, order and size is recomputed. No text file may exceed 256 MiB, and the product does not export a larger one (`TOO_MANY_OBJECTS`). The whole custody always goes in, so a case with some 400,000 events, by extrapolation, has no package, only reports. Each file of an import that goes in takes about twice as much, in the custody and in the list of items: some 200,000, by estimate, and the plan of an import with more than 150,000 files warns of it. It exits with 0 if the package is valid, 1 if it is rejected, with the reason in Portuguese, and 2 if it could not check. It does not prove who signed: the recipient compares the SHA-256 of the manifest, which the product shows to the exporter, received by another channel, or a checkpoint kept from before the export.

## 12. Error codes

`DEVICE_NOT_FOUND`, `DEVICE_DISCONNECTED`, `PERMISSION_REQUIRED`, `PERMISSION_DENIED`, `UNSUPPORTED_DEVICE`, `UNSUPPORTED_METHOD`, `NOT_AUTHENTICATED`, `NOT_AUTHORIZED`, `REAUTHENTICATION_REQUIRED`, `OUT_OF_SCOPE`, `PLAN_CHANGED`, `GRANT_INVALID`, `GRANT_CONSUMED`, `CANCELLED`, `STORAGE_FULL`, `STORAGE_UNAVAILABLE`, `KEY_UNAVAILABLE`, `INTEGRITY_CHECK_FAILED`, `CUSTODY_BROKEN`, `CHECKPOINT_REGRESSION`, `PARSER_TIMEOUT`, `PARSER_RESOURCE_LIMIT`, `PARSER_PROTOCOL_VIOLATION`, `PROTOCOL_VERSION_MISMATCH`, `PROTOCOL_VIOLATION`, `INTERNAL_ERROR`.

These are the codes between processes. The UI gets its own closed list, `CommandErrorCode` in `crates/app-services`, generated into TypeScript; it adds states that only the app knows, such as `SESSION_LOCKED`, `THROTTLED` and `APP_IN_USE`.

User messages are actionable and never leak secrets, paths or device content.

## 13. Versioning

- Breaking changes require a new major protocol version. Minor versions add optional fields and event types.
- CI validates every example in `contracts/examples/` against its schema. The name up to the first dot selects the schema.
- App and runtime ship together; mixed versions are refused at `hello`.
