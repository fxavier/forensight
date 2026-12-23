# ERD — Local metadata model

**Version:** 2.1. Two kinds of database, both encrypted:

- `app.db`: accounts, administrative audit and a minimal case directory.
- `cases/<caseId>/case.db`: everything about one case, encrypted with a key derived from that case's key.

There are no transactions spanning both: with WAL, a commit over attached databases is only atomic within each file ([SQLite](https://www.sqlite.org/lang_attach.html)). References from `case.db` to users are by ID, with the display name copied at the time of the event.

## app.db

```mermaid
erDiagram
  USER ||--o{ AUDIT_EVENT : performs
  USER ||--o{ WRAPPED_CASE_KEY : receives
  CASE_DIRECTORY ||--o{ WRAPPED_CASE_KEY : protected_by
  RECOVERY_RECIPIENT ||--o{ WRAPPED_CASE_KEY : receives

  USER {
    string id PK
    string username UK
    string display_name
    string role
    blob public_key
    blob wrapped_private_key
    string kdf_params
    boolean enabled
    datetime created_at
  }
  CASE_DIRECTORY {
    string id PK
    string reference UK
    string status
    datetime created_at
  }
  WRAPPED_CASE_KEY {
    string case_id PK,FK
    string recipient_id PK
    string recipient_kind
    int key_version PK
    blob wrapped_key
    datetime granted_at
    datetime revoked_at
  }
  RECOVERY_RECIPIENT {
    string id PK
    blob public_key
    datetime tested_at
  }
  AUDIT_EVENT {
    int seq PK
    string actor_id FK
    string action
    string target_type
    string target_id
    string payload_jcs
    string prev_hash
    string event_hash
    datetime occurred_at
  }
```

No password hash is stored: a successful unwrap of the user's private key is the authentication.

## case.db

```mermaid
erDiagram
  CASE_INFO ||--o{ CASE_MEMBER : has
  CASE_INFO ||--o{ DEVICE : references
  CASE_INFO ||--o{ INGEST_SESSION : contains
  DEVICE |o--o{ INGEST_SESSION : source_of
  INGEST_SESSION ||--o{ PLAN : planned_by
  PLAN ||--|{ PLAN_ITEM : contains
  PLAN ||--o{ PLAN_APPROVAL : approved_by
  INGEST_SESSION ||--o{ CLOCK_READING : measures
  INGEST_SESSION ||--o{ DEVICE_INTERACTION : logs
  INGEST_SESSION ||--o{ EVIDENCE_OBJECT : produces
  PLAN_ITEM |o--o{ EVIDENCE_OBJECT : yields
  EVIDENCE_OBJECT |o--o{ EVIDENCE_OBJECT : derived_from
  EVIDENCE_OBJECT ||--o{ ARTIFACT : parsed_into
  PROCESSING_JOB ||--o{ JOB_INPUT : reads
  EVIDENCE_OBJECT ||--o{ JOB_INPUT : used_by
  PROCESSING_JOB ||--o{ ARTIFACT : creates
  PROCESSING_JOB ||--o{ PARSER_WARNING : reports
  CUSTODY_EVENT ||--o{ CHECKPOINT : anchored_by
  EXPORT ||--|{ EXPORT_ITEM : includes
  CHECKPOINT ||--o{ EXPORT : seals

  CASE_INFO {
    string id PK
    string reference
    string process_number
    string title
    string classification
    string status
    datetime created_at
  }
  CASE_MEMBER {
    string user_id PK
    string permission
  }
  DEVICE {
    string id PK
    string platform
    string manufacturer
    string model
    string os_version
    string security_patch
    string identifier_encrypted
    string identifier_redacted
    datetime first_seen_at
  }
  INGEST_SESSION {
    string id PK
    string source_type
    string purpose
    string authorization_reference
    string device_id FK
    string operator_id
    string status
    string source_description
    datetime created_at
    datetime started_at
    datetime finished_at
  }
  PLAN {
    string id PK
    string session_id FK
    int revision
    string plan_jcs
    string plan_hash UK
    string provider_id
    string provider_version
  }
  PLAN_ITEM {
    string id PK
    string plan_id FK
    string descriptor_json
    string outcome
    string reason_code
  }
  PLAN_APPROVAL {
    string id PK
    string plan_hash FK
    string approver_id
    datetime approved_at
    datetime expires_at
    string grant_hash
    datetime grant_consumed_at
  }
  CLOCK_READING {
    string id PK
    string session_id FK
    string phase
    string device_time_raw
    string device_timezone
    datetime host_time_utc
    int uncertainty_ms
  }
  DEVICE_INTERACTION {
    int seq PK
    string session_id PK,FK
    string command
    string exit_status
    string known_impact
    datetime occurred_at
  }
  EVIDENCE_OBJECT {
    string id PK
    string session_id FK
    string plan_item_id FK
    string parent_object_id FK
    string object_group_id
    string object_type
    string source_path
    string hash_algorithm
    string hash_value
    string hash_origin
    bigint size_bytes
    int key_version
    string state
    datetime acquired_at
  }
  PROCESSING_JOB {
    string id PK
    string status
    string parser_name
    string parser_version
    string parser_module_hash
    string config_hash
    datetime started_at
    datetime finished_at
  }
  JOB_INPUT {
    string job_id PK,FK
    string evidence_object_id PK,FK
  }
  PARSER_WARNING {
    string id PK
    string job_id FK
    string code
    string location
    int detail
  }
  ARTIFACT {
    string id PK
    string evidence_object_id FK
    string processing_job_id FK
    string artifact_type
    string source_locator
    string origin
    boolean truncated
    string normalized_json
    string time_raw
    datetime time_utc
    string timezone_source
    string time_precision
  }
  CUSTODY_EVENT {
    int seq PK
    string id UK
    string payload_jcs
    string prev_hash
    string event_hash
  }
  CHECKPOINT {
    string id PK
    int custody_seq FK
    string event_hash
    string signature
    string signer_key_id
    string external_anchor
    datetime created_at
  }
  EXPORT {
    string id PK
    string kind
    string recipient
    string package_hash
    string checkpoint_id FK
    datetime created_at
  }
  EXPORT_ITEM {
    string export_id PK,FK
    string evidence_object_id PK,FK
  }
```

`BOOKMARK` and `NOTE` (FR-028) are added in 0.3, in tables that never reference back into evidence.

## Ingest session states

```mermaid
stateDiagram-v2
  [*] --> DRAFT
  DRAFT --> PLANNED: plan frozen and hashed
  PLANNED --> DRAFT: change invalidates plan
  PLANNED --> AUTHORIZED: planHash approved
  AUTHORIZED --> PLANNED: approval expired
  AUTHORIZED --> RUNNING: single-use grant consumed
  RUNNING --> COMPLETED
  RUNNING --> PARTIAL
  RUNNING --> FAILED
  RUNNING --> CANCELLING
  CANCELLING --> CANCELLED
  RUNNING --> INTERRUPTED: crash, power loss, worker death
  CANCELLING --> INTERRUPTED
  INTERRUPTED --> PARTIAL: reconciled, sealed objects exist
  INTERRUPTED --> FAILED: reconciled, nothing sealed
```

An `IMPORT` session uses the same machine with a plan generated from the user's file selection.

## Enumerations

| Field | Values |
|---|---|
| `INGEST_SESSION.source_type` | `IMPORT`, `ACQUISITION` |
| `PLAN_ITEM.outcome` | `ACQUIRED`, `PARTIAL`, `NOT_AVAILABLE`, `PERMISSION_DENIED`, `FAILED`, `CANCELLED`, `NOT_ATTEMPTED` |
| `EVIDENCE_OBJECT.state` | `STAGING`, `HASHED`, `MOVED`, `SEALED`, `QUARANTINED` |
| `EVIDENCE_OBJECT.hash_origin` | `DEVICE_AND_HOST`, `HOST_ONLY` |
| `ARTIFACT.origin` | `LIVE`, `WAL_ONLY`, `WAL_MODIFIED`, `SUPERSEDED`, `RECOVERED` |
| `EXPORT.kind` | `REPORT`, `EVIDENCE_PACKAGE`, `CASE_BACKUP` |

## Model constraints

- IDs are UUIDv7. Object IDs in the vault are random (UUIDv4), so names reveal neither content nor order.
- Vault path: `cases/<caseId>/objects/<aa>/<objectId>`. The hash lives only in the encrypted database. No deduplication across cases.
- `state = SEALED` only after the ciphertext is durable, reread, decrypted and its hash confirmed. The row update and its custody event share one transaction.
- `object_group_id` ties files that are only meaningful together, such as `db`, `-wal`, `-shm` and `-journal`.
- `CUSTODY_EVENT` and `AUDIT_EVENT`: `seq` starts at 1 without gaps; triggers reject `UPDATE`, `DELETE` and inserts that break `seq` or `prev_hash`. Triggers prevent mistakes; proof comes from the chain plus an external checkpoint.
- `event_hash = SHA-256("forensight/custody/v1\0" || JCS([caseId, seq, payload, prevHash]))`, with JCS as in [RFC 8785](https://www.rfc-editor.org/rfc/rfc8785).
- `purpose` and `authorization_reference` are optional free text. They are recorded and reported, never interpreted.
- `PLAN_ITEM.outcome` is `NOT_ATTEMPTED` from creation until execution reaches the item.
- Foreign keys enabled on every connection; `journal_mode=WAL`, `synchronous=FULL`.

## Indexes

- `INGEST_SESSION(created_at)`.
- `EVIDENCE_OBJECT(session_id, acquired_at)`, `EVIDENCE_OBJECT(hash_value)` non-unique.
- `ARTIFACT(evidence_object_id, artifact_type)`, `ARTIFACT(time_utc)`.
- FTS5 over artifact content. Allowed because `case.db` is encrypted; index tables stay inside it.

## Retention and deletion

Disposition requires elevated authorization, reason, scope, confirmation, retention checks and a permanent event in `app.db`. Destroying every copy of a case key, including the recovery copy and backups, makes that case unreadable. Secure overwriting on SSDs is not claimed.
