# Test strategy and release validation

**Version:** 2.1, aligned with ADR-013.

## 1. Test levels

1. **Unit:** domain rules, state machine, canonicalisation, key hierarchy. No I/O.
2. **Property-based:** state machine transitions, ledger, protocol framing, normalisation.
3. **Component:** encrypted repositories, vault and seal journal, provider fakes, parsers in the sandbox.
4. **Contract:** JSON Schemas, examples, generated TypeScript types, version mismatch.
5. **Integration:** app + broker + workers with real processes and OS key store.
6. **Fault injection:** kill at every seal step, full disk, USB disconnect, clock change.
7. **Fuzzing:** every parser, WAL, protocol frames, ADB messages, package verifier.
8. **Hardware in the loop:** physical test devices.
9. **Acceptance:** complete case-to-report workflow on certified platforms.

## 2. Platform matrix

| OS | Architecture | CI | Certified from |
|---|---|---|---|
| Windows 11 | x64 | Build + full tests | 0.1 |
| Linux | x86_64 | Build + full tests | 0.4 |
| macOS | arm64, x64 | Build only, on the main branch or on demand | 0.4 |

Wine results do not count as Windows certification. Windows 10 is not supported (ADR-019, as amended).

## 3. Functional test cases

### Identity and keys
- `AUTH-001`: no command except `get_app_status`, `bootstrap` and `login` runs without a session.
- `AUTH-002`: every role × command pair matches the permission table in `07-SECURITY.md`, section 3.
- `AUTH-003`: changing the role of a case's last lab manager is refused; disabling that account succeeds with a warning. A member of a case cannot become an administrator.
- `KEY-001`: a non-member cannot decrypt a case, even with full disk access.
- `KEY-002`: full recovery on a new machine using only backup and offline key. In 0.1, before case backup exists, a manual copy of the data folder stands in for the backup.
- `KEY-003`: an administrator cannot open case content.
- `KEY-004`: no case can be created before the recovery key is tested; only a lab manager with a verified key can create it, never an administrator; an administrator with a verified key cannot change role.
- `KEY-005`: a reset account opens no case until a member restores it; any member can restore, only a lab manager can add; restoring a removed member is refused, as is any grant while the user still has a temporary password.
- `KEY-006`: an unverified key receives no case, at creation, add or restore; whoever created or reset the account, or the account that did, and so on up the chain, cannot verify its key, even after someone else resets it; an unverified person can verify only when no enabled, verified person could (ADR-023).
- `KEY-007`: a temporary password works once, expires after 24 hours and allows only setting a new one; no key pair exists before that; a reset ends open sessions and revokes the previous key version.

### Cases
- `CASE-001`: create, close, reopen with reason, archive; unique generated case number; every change in custody.
- `CASE-002`: creation without a second member or without a lab manager, or with an administrator, is refused, as is removing the last manager or one of the last two members; an interrupted change of members or status gives no access to anyone else and is reconciled; the second member need not be logged in.
- `CASE-003`: `list_cases` returns only the user's own cases; an administrator gets number and status only; `app.db` contains no reference, title or process number.

### Ingest and evidence
- `IMP-001`: import of files and folders with provenance; no device required.
- `IMP-002`: a voided import opens nowhere and enters no report or evidence package; the report declares it; objects and custody are intact; reversal works; only a lab manager can do either.
- `EVD-001`: SHA-256 matches a known fixture.
- `EVD-002`: sealed evidence cannot be modified through the application.
- `EVD-003`: verification detects altered, truncated, swapped and reordered segments.
- `SEAL-001`: killing any process at each journal step never yields false success; reconciliation converges.
- `SEAL-002`: full disk and power loss leave prior evidence intact. Full disk runs in CI; power loss is done by a person with `scripts/test-journey.ps1 -PowerCut` and `-Resume` (`docs/10-RELEASE.md`). Done once, on 2026-12-24, by powering off a Windows 11 x64 virtual machine in the middle of an import: the earlier evidence verified without incidents. After a resume, the connection audit does not prove that Windows kept the events of the last moments before the cut. The cut loses what Windows had not written, but not what a physical disk keeps in its own cache. Xavier accepted this proof for 0.1 on the same day, with that limit.
- `DB-001`: no known fixture string appears in clear on disk, including WAL, FTS, temporary files and logs. `scripts/test-journey.ps1` searches, after the whole workflow in the installed product, the user profile, `ProgramData` and the temporary folders, in UTF-8 and UTF-16. Not searched: the page file, free disk space, compressed content, files over 300 MB, files last written before the test, and files outside the product's folder that Windows does not let it read.

### Custody and export
- `CUST-001`: intact chain validates; altered, removed or inserted event is located.
- `CUST-002`: tail truncation and database rollback are detected with an external checkpoint.
- `CUST-003`: broker refuses to sign a sequence lower than the last one.
- `CUST-004`: a signed checkpoint stays unanchored until a user declares it; case and report show the count and age of unanchored events.
- `EXPORT-001`: export requires confirmation and reauthentication, and creates event and checkpoint. A package leaves with every sealed object that was chosen, or leaves no file; in clear only if confirmed; an operator exports only reports.
- `EXPORT-002`: `forensight-verify` accepts a valid package and rejects every tampered variant, on a machine without the product. Tampering includes a rewritten history joined to a genuine event whose detail is withheld, and a package without an object that its report lists as sealed.
- `REPORT-001`: report contains method, scope, free-text authorisation reference when present, item outcomes, interactions, clock offset, hashes, versions, limitations and custody.
- `REPORT-002`: same input yields identical `report.json` bytes.
- `PDF-001`: the PDF is made from the report alone, names it with its SHA-256 on every page, gives the same bytes for the same report, and keeps recovered records in a section of their own, each labelled. Tested in `crates/report-pdf` and, with the real processes, in `import/analysis.rs`.
- `PDF-002`: hostile text never stops the PDF, and a character that cannot be seen or drawn shows its code. Text from outside is never bold and its continuation lines are always further in, so it cannot pass for a line of the report.

### Device and acquisition
- `DEVICE-001`: discovery never triggers acquisition. Tested in `session/tests/device.rs`.
- `DEVICE-002`: unknown capability stays `UNKNOWN`. Other users of an Android, which are not read, are counted, or said to be unknown, in `providers/android/tests/phone.rs`; the way to the custody and the report is in `import/phone.rs`.
- `ACQ-001`: blocked without an approved plan or outside its scope; changed plan invalidates approval. The parts of a phone that were chosen, and what was left in it, are tested in `session/tests/device.rs`, and the whole way from the phone to the package in `import/phone.rs`, which also has the analyses that follow by themselves, with the session locked meanwhile, with a fake phone.
- `ACQ-002`: expired, repeated or mismatched grant rejected. Another phone on the same cable is tested in `import/phone.rs`.
- `ACQ-003`: disconnect yields `PARTIAL` or `FAILED` with an outcome per item. Tested in `import/phone.rs`, with the cable pulled out at several points.
- `ACQ-006`: the files of an iPhone are in the case before they are sealed; a backup that the phone stops, refuses or does not declare finished, or that comes without its lists, a cable pulled out, a cancellation and a process killed at each step are never `COMPLETED`, and leave no object that the case does not know. A temporary backup password is in the case before it is set, is only set on a phone that has none, and is removed after a success, a failure and a cancellation, also if the phone was locked for a while or another was connected in its place, which is asked nothing; one that could not be removed is shown, and can be removed later on request, also after the app was killed during the backup. Tested in `import/iphone.rs`, `session/tests/device.rs` and `crates/providers/ios`, with a fake iPhone over real TLS.
- `ACQ-004`: every command sent to the device appears in `DEVICE_INTERACTION`. Not done: the commands are fixed and listed in `06-INTEGRATION-CONTRACTS.md`, section 6, and each question to the system is an item of the plan, but listing and identifying are not recorded one by one.
- `ACQ-005`: device and host hashes compared; mismatch quarantines the object. Not done: the hash is calculated only here.
- `TIME-001`: clock offset recorded at start and end, preserved and presented; raw value never overwritten. Only the start is recorded, in the plan and in the report.

### Processing and search
- `PROC-001`: each artifact references exact source object, location, parser version and module hash. Tested with the real processes in `crates/test-support/broker/tests/import/analysis.rs`.
- `PROC-002`: parser crash, timeout or resource limit does not affect evidence or the app. Each limit is tested in `crates/wasm-host`; a cancelled job, a dead parser, a dead broker and a killed application, with a verification of the evidence after them, in `import/analysis.rs`; a worker that breaks the contract, in `apps/runtime/src/parse.rs`.
- `PROC-003`: death of app or broker leaves no orphan worker.
- `SQL-001`: live rows equal to official SQLite, with and without WAL; original hashes unchanged. The parser is tested in `crates/parsers/sqlite/tests/ground_truth.rs`; it only reads, and `import/analysis.rs` checks the hashes after an analysis with the real processes.
- `SQL-002`: recovered rows always labelled; false rate measured on every fixture, including databases without deletions, UTF-16, 64 KiB pages and random data. In the synthetic databases of `crates/parsers/sqlite/tests/recovery.rs`, over 99% of the rows in free pages came back and 4 of about 46,000 were invented; 784 databases without deletions gave 41 invented rows among 121,527 recovered, most of them a real text with the wrong neighbours. The rest were old copies of rows still alive, which SQLite leaves behind when it moves them: a recovered row is not always a deleted one. A row that fits two tables is given to neither, and neither is what may be an index entry. Of the rows deleted one by one inside pages in use, with nothing written after, at least 90% came back in each of 50 combinations of column types, text sizes, row numbers and order; as an application keeps writing, few do: 11% in spike 001. No real phone database was tested.
- `SQL-003`: rows that exist only in older versions of a page come back once, never as live, with the file and the byte where that version is: earlier and unconfirmed changes in the WAL, what an earlier use of it left at the end, pages of the database that the WAL replaced, and the `-journal`, with several segments and leftovers of a larger change, kept after a change (`PERSIST`) or left by one that stopped in the middle. Tested in `crates/parsers/sqlite/tests/versions.rs`, and with the real processes in `import/analysis.rs`. No `-journal` or `-wal` of a real phone was tested.
- `ART-001`: messages and calls equal to the ground truth of each fixture database, for every supported schema; an unknown schema gives a warning, never an empty result. SMS, MMS and calls of Android, and messages and calls of iPhone, are tested with the real processes in `import/analysis.rs`, in databases made with the columns of AOSP and of iLEAPP, and each reader in `crates/domain/processing`; those of WhatsApp have the columns read by ALEAPP and iLEAPP, and the public test databases of iLEAPP from a real iPhone with iOS 15 were compared by hand (32 messages, 4 calls, 4 groups); the text of `attributedBody`, against what `NSArchiver` writes on macOS. No real phone database was tested.
- `ART-002`: each WhatsApp attachment is linked to its message, or shown as missing. Tested with the real processes in `import/analysis.rs`, and in an iPhone backup in `crates/storage-sqlite`. Encrypted copies are tested with the real processes in `import/copy.rs`, over copies made by the test in the format that `wa-crypt-tools` and `WhatsApp-Chat-Exporter` open; no real copy was tested.
- `ART-003`: the messages of an older copy that a newer one no longer has are shown, and the answer says when the newer one was not read in full. Tested in `crates/app-services` and with the real processes in `import/analysis.rs`.
- `ART-004`: messages and calls of one person or group come together, by date, with the recovered ones apart, and two people never share a conversation because of a guess. Tested in `crates/domain/processing` and `crates/storage-sqlite`, and with the real processes in `import/analysis.rs`.
- `ART-005`: a number shows the names that the contacts of its own import give it, the uncertain ones marked, and never those of another import. Tested in `crates/domain/processing` and `crates/storage-sqlite`, and with the real processes in `import/analysis.rs`; the columns are those of AOSP, ALEAPP and iLEAPP, and no database of a real phone was tested.
- `REC-001`: each recovered record says how it was found, and none is shown as live.
- `IOS-001`: files of an encrypted and of an unencrypted iPhone backup equal to the originals; a wrong password is refused. Tested with the real processes in `import/backup.rs`, over a backup made by the test in the format of Apple; an independent open tool (`iphone-backup-decrypt`) opened the encrypted one and got the same files. The key derivation and the property lists are tested in `crates/keys` and `crates/parsers/structured-text`. No real iPhone backup was tested.
- `IMG-001`: date, place and camera of an image equal to what was written, in JPEG, HEIF, PNG, WebP and TIFF; an image without EXIF, a damaged one and one altered in the vault are told apart, and none hides the others. Tested in `crates/parsers/exif`, in `crates/domain/processing` and with the real processes in `import/images.rs`, over images made by Pillow and by macOS. No photo of a real phone was tested.
- `VIEW-001`: an image on the screen is a copy made from pixels: upright, reduced, over white, the same for every format, and never the file itself; one that cannot be shown says why. A converter that breaks the contract is not believed, a damaged file always ends, and nothing of it stays on the disk. A slow image does not hold the other commands; locking stops it, and it is not shown. Loading images does not put off the automatic lock. Tested in `crates/parsers/image`, `apps/runtime/src/preview.rs`, in the interface and with the real processes in `import/images.rs` and `import/backup.rs`. No photo of a real phone was tested.
- `VIEW-002`: a video or an audio opens only when asked, comes out as it was sealed, in parts, and stops with the session, the case or the import. What is not one, by its content, does not open; what the computer cannot play says so, also when it is only the picture. The window downloads nothing. Tested in `apps/desktop/src-tauri/src/media.rs`, in the interface, with the real processes in `import/images.rs` and `import/backup.rs`, and in a real window with `apps/desktop/src-tauri/examples/player`, which CI runs on Windows. No file of a real phone was tested.
- `TXT-001`: the values of a JSON and of an XML file equal to those of an independent reader (`serde_json`, `quick-xml`), and a damaged file says so and keeps what came before. Tested in `crates/parsers/structured-text` and with the real processes in `import/images.rs`.
- `LIC-001`: after the trial or the licence ends, nothing new is created, and no other command asks for a licence: existing cases still open, verify, analyse, recover and export.
- `LIC-002`: an altered, foreign or expired licence is refused, and setting the clock back does not extend it: the latest time seen counts, plus the time the app is open.
- `UI-001`: every screen of the case shows what is wrong with it; the recovered records are never mixed with the others; a choice in a table works with the arrows and says so; what was being written is not lost when the screen or the record changes; no capability that does not exist has a button. Tested in `apps/desktop/src/App.dom.test.tsx`, and the main journey by keyboard, in a real window, in `scripts/test-journey.ps1`. Contrast and layout were seen by eye, with invented data, in light and dark.
- `SEARCH-001`: search and filters over content return source and origin label, and say what could not be searched. Tested in `session/search.rs`, with the real processes in `import/analysis.rs`, and in the interface.
- `BOOK-001`: a bookmark and its note add nothing to the custody chain, keep their history, which cannot be changed or deleted, and are found again after the database is analysed anew.
- `BOOK-002`: the report has every marked record of the chosen imports, whole, with its note and origin, and nothing of what was left out: a file that is only in an import left out is `EXCLUDED`, however many there are. A mark that changes after the preview, or while the files are being written, stops the export.
- `TL-001`: timeline shows timezone source, precision and offset. Tested with `SEARCH-001`: the timeline is a search for nothing. The offset is always unknown until a device is connected (ADR-018). The counts by day and by hour are in UTC, say so, and open the records of the day; tested in the interface.
- `LINK-001`: links equal those counted by hand in a fixture; members of a group are not linked to each other; recovered records are counted apart; no two people are joined because of a guess. Tested in `crates/domain/processing/src/links.rs`, with the real processes in `import/analysis.rs`, and in the interface.

### File analysis (ADR-027; only `FILE-001` to `FILE-004`, `BOOK-003`, `SIM-001`, `HASH-001`, `DOC-001` and `DOC-002` are implemented)
- `FILE-001`: the format of each file equals that of an independent tool (`file`) over a corpus with every listed format, whatever its name; a truncated, empty or random file never gets a format it does not have; a wrong extension is `MISMATCH`, an unknown one is not. One damaged file does not stop the others. Tested in `crates/parsers/signature` (about 90 synthetic samples cut at every position of their header, fuzzing with `FUZZ_SIGNATURE`, comparison with `file` 5.41 and 5.45, whose 22 differences are explained there), in `crates/domain/processing/src/files.rs`, and with the real processes in `import/files.rs`. Missing: files of a real phone; real RAR, MP3, AMR, WebM, OGG and AVIF, which were built by hand from the specifications.
- `FILE-002`: `ENCRYPTED` only with structural proof (ZIP, OOXML, ODF, PDF, RAR, 7z), which is named; compressed media are never `POSSIBLE`; no sign is shown as "not seen", never as "not encrypted". Files of an encrypted iPhone backup that was not opened are counted, not classified. Tested in the same places, and in the interface. ZIP, 7z, DOCX and PDF were encrypted by real tools; RAR, ODF and a ZIP with an encrypted directory were built by hand. A 7z with compressed headers and an ODF with a manifest that cannot be read are `PARTIAL`: their proof is inside compressed data, and the interface does not say that they are not encrypted.
- `FILE-003`: the catalogue lists every sealed file once, with its own origin, and says how many were not identified; identical files are shown together and none is hidden; nothing of a voided import or of another case appears. Tested in `crates/storage-sqlite/src/case_db/catalog.rs` (each filter and all together, pages, copies in imports of which one is voided, a file identified more than once, the names of an iPhone backup, what cannot be compared and how many files that is, and the query plan of each filter), in `crates/app-services/src/session/tests/files.rs`, with the real processes in `import/files.rs`, and in the interface (also that the form never shows filters that are not applied, that a failure stays with its own request, and that a list already read is read again in one request). Measured with 500 000 synthetic files (`docs/12-NATIVE-ANALYSIS.md`). Missing: a real phone, and a basic computer with a mechanical disk.
- `FILE-004`: a database named as an image opens as a database, and an image without an extension is read as one; custody says whether the content or the name chose the parser. Tested in the same places: also a file with an image name that is not one is left out of `read_images`, a WhatsApp copy is still known by its name, and an analysis already made does not change.
- `BOOK-003`: a marked file reaches the JSON and the PDF with its hash, origin and note, and nothing of an import left out; the verifier accepts the previous report version and the new one, and rejects every tampered variant of both. Tested in `crates/storage-sqlite/src/case_db/bookmarks.rs` (history, open case, quarantine, voided import), in `crates/app-services/src/session/tests/exports.rs` (import left out, mark changed after the preview, a file that was not identified, roles), in `session/tests/files.rs` (a file that could not be read is not shown as untried), in `crates/report-pdf`, in `apps/verify/tests/package.rs` (every byte of the two versions changed, and a report that says what its version, its imports or the rules of a marked file do not allow), with the real processes in `import/files.rs`, and in the interface. Missing: files of a real phone.
- `DOC-001`: text of each document equals that of an independent tool over the same corpus, with page, sheet or slide; what was cut, encrypted or has no text says so. A letter that a PDF does not say is told and never guessed, and only a PDF read whole and without text is said to be possibly scanned (it may also be blank or have only drawings). Tested in `crates/parsers/documents` with files made by textutil, python-docx, openpyxl, XlsxWriter, python-pptx, Python, ditto, Info-ZIP and libarchive, each compared with another program where there is one (`tests/fixtures/make.py`); with PDF files made by ReportLab, fpdf2, matplotlib, Quartz, Chrome, qpdf and pypdf, compared with what PDFium reads (`tests/fixtures/make_pdf.py`); with the real processes in `import/documents.rs`; and in the interface. A PPTX was made and read by the same library. Missing: files written by Microsoft Office and LibreOffice, and PDF files of scanners and of public services.
- `DOC-002`: decompression bombs, entries with `..` or absolute names, circular references (also in the tables, pages and drawings of a PDF) and overlapping entries end within the limits, write nothing to the disk and do not affect other files. Tested in the same places, and fuzzed with `FUZZ_DOCUMENTS`; the worst file known fits its share of the Wasmtime limits (`crates/wasm-host`).
- `SEARCH-002`: words in file names and documents are found with the rules of `SEARCH-001`, each with its source, and what could not be searched is said. Searches over messages alone give the same as before. Tested in `session/tests/found.rs` (names, text, words split between pieces, entries of a ZIP, every reason for text not searched, person and application, pages with equal numbers and dates, a backup opened between two pages, images and structured text that are not read, voided imports), in `case_db/found.rs` and `case_db/documents.rs` (quarantine, last reading, date and name of a backup), and in the interface. Synthetic data only; no real document or phone yet.
- `SEARCH-003`: with the search index, whole or half built, the results equal those of the full scan. `session/tests/index.rs` compares generated searches (`FUZZ_SEARCH`, `FUZZ_MESSAGES`): pieces of words, one and two letters, accents, emoji, reserved characters, numbers, names, people, dates, kinds, deleted and marked records, pages. Every search of `SEARCH-002` is also repeated with the index half built and whole. An index stopped by a failure and by closing the application between batches ends equal to one made at once, position by position; one thrown away, or made with another rule, is not used and is made again; it waits for jobs, a locked session and who may open the case. Measured by hand with `measure_a_large_case` and `measure_many_documents` (`docs/04-ERD.md`, *Search index*): common words and words of one or two letters do not reach 1 s. What is read from totals and from an index of dates is compared with the full scan in `case_db/artifacts.rs`, with equal, extreme and missing dates, in running and finished analyses. Missing: the minimum hardware and real data.
- `TL-002`: an image without a time zone never gets a position in the timeline; the kind of each date is shown; file dates are off unless asked for. Tested with `SEARCH-002`, also with a camera and a satellite time that differ, and with periods.
- `OCR-001`: recognised text is always labelled, never mixed with text of documents, and names the model and its hash; no network and no download.
- `SIM-001`: false match and miss rates measured on reduced, recompressed and cropped images; the screen says "similar", never "the same". Tested in `crates/parsers/image/tests/likeness.rs` (generated scenes, conversations, pages, objects on white, walls lit from one side and stickers, each with 15 changes, and files that were cut; `measure_likeness` gives the table of `12-NATIVE-ANALYSIS.md`), `crates/storage-sqlite/src/case_db/likeness.rs` (order, limit, identical only by SHA-256, voided imports), `crates/app-services/src/session/tests/likeness.rs` (jobs, stopping, interruption, recovery after a killed application, permissions), `apps/runtime/src/likeness.rs` (a bad image only spoils itself), `crates/test-support/broker/tests/import/likeness.rs` (with the real broker and workers, also an encrypted iPhone backup) and in the interface. All images are synthetic: the rates with real photographs are not known.
- `HASH-001`: matches equal the intersection computed independently; a list with other kinds of hash is refused; files of an encrypted iPhone backup are said not to be comparable. Tested in `crates/app-services/src/session/hash_lists.rs` (what enters, what is counted, other kinds of hash, the limits, whole and byte by byte), in `crates/storage-sqlite/src/case_db/hash_lists.rs` (nothing changes or is deleted, a list no longer used, voided imports), in `session/tests/hash_lists.rs` (custody, refusals that leave nothing, roles, the report without anything of an import left out, a list changed after the preview, the same bytes twice), in `apps/verify/tests/package.rs`, in `crates/report-pdf`, with the real processes in `import/files.rs` (the intersection computed apart, and an iPhone backup), and in the interface. Measured with a million generated hashes and 100 000 files (`docs/12-NATIVE-ANALYSIS.md`). Missing: a real list, and files of a real phone.

### Operation
- `OFFLINE-001`: complete workflow with network disabled; no egress and no listening TCP port. In CI, `scripts/test-installer.ps1` starts the product with the network adapters disabled, and `scripts/test-journey.ps1` runs the complete workflow with the network on while Windows audits connections and listening ports: none may be from the app, the broker or WebView2. On 2026-12-24 the complete workflow also passed on Windows 11 x64 with no network adapter.
- `IPC-001`: malformed, oversized, out-of-order and wrong-version messages are rejected without state change.
- `BACKUP-001`: case backup restores and verifies on another machine.
- `INST-001`: install, upgrade, offline update with invalid signature rejected, uninstall preserves cases. `scripts/test-installer.ps1` covers install, reinstall, an altered broker and uninstall in CI, on machines that did not build it, with the network adapters disabled until the app works, then, in one short run without login, with the network on and Windows auditing connections, of which none may be from the app or the broker (those of WebView2 are only listed), and with a throwaway certificate: Windows Server 2025 x64 with WebView2 removed first, and Windows 11 ARM64, which emulates x64 and where installing over the app just after its first run may need a second try, because the emulation service holds the file. It also passed by hand on a clean Windows 11 x64 on 2026-12-24. `scripts/test-installer.sh` covers the same install, altered broker, reinstall and uninstall in CI for the `.deb`, on Ubuntu 22.04, and for the `.dmg`, on macOS ARM64, only in `master` or on request; there on the machine that built it, with the network on, and looking only at the connections of the app and the broker. Missing: the final certificate, and an upgrade between two versions.
- `I18N-001`: no untranslated user-facing text in pt-MZ. `scripts/test-journey.ps1` looks for the internal codes of the contract in every screen of the workflow, which it goes through with the keyboard only. It does not see screens outside the workflow, or text in another language.

## 4. Device lab

Inventory records manufacturer, exact model, chipset, OS build, patch level, lock and setup state, USB mode, provider version, expected and observed result, date and operator.

**Initial target for 0.3:** 3 manufacturers × 2 Android versions, chosen from the client's list of most frequently seized models. Only synthetic data or consented devices.

## 5. Parser validation

- Golden fixtures: valid, truncated, malformed, oversized.
- Ground truth from an independent implementation, for example official SQLite over copies.
- Hostile inputs: at least 1 million mutated executions per release for each parser, plus coverage-guided fuzzing in CI.
- Determinism: same input, module and configuration yield identical output, native and sandboxed.
- Differential comparison with an established open tool on consented device data.
- A negative control proves that each comparison can fail.

## 6. Release gates

Release is blocked by:
- open critical or high exploitable vulnerability;
- plaintext evidence on disk;
- evidence mutation;
- custody inconsistency or an undetected tampering case;
- failure of `EXPORT-002`, `SEAL-001` or `KEY-002`;
- unexpected network traffic or listening port;
- sandbox escape or orphan worker;
- a recovered record presented as live;
- secret or evidence content in logs.

## 7. Performance baselines

Targets in `01-PRD.md`, section 8. Measure ingest, parsing, search, start-up, memory and encryption overhead on the minimum hardware. Publish hardware, OS, dataset, cache state and version with each result.

Reference from spike 001: 60–80 MiB/s (warm cache) and 30 MiB of RAM on a synthetic 1 GiB database, 2 vCPU, Linux.

## 8. Current status

| Item | Status |
|---|---|
| Spike 001 | Approved: all 11 criteria; Linux, macOS (Intel) and Windows Server x64 |
| Windows 11: installer, USB, DPAPI | Installer tested in CI on Windows Server 2025 x64 and Windows 11 ARM64; complete workflow in CI on Windows Server 2025 x64, and by hand on a Windows 11 Pro 24H2 x64 virtual machine, with the real key store. USB not tested on Windows |
| Spike 002, ADB over USB | Approved with items pending: the client of the product passed with a Samsung Galaxy A51 (Android 13) on macOS and on Windows 11 in a virtual machine; the cable was pulled out only on macOS. Two other makers and a real Windows are missing (`spikes/002-adb-usb/RESULTADOS.md`) |
| Extraction of an Android phone | Tested with a fake phone, on the four systems of the CI. With a real one, only its client (spike 002): connection, list, one large file and every question. The whole extraction, from the screen to the vault, is not yet recorded |
| Extraction of an iPhone | Tested only with a fake iPhone. No real one was ever used, and it is not known which program of Apple is enough on Windows |
| Everything else in this document | Not implemented |
