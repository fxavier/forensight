# Domain Docs

How the engineering skills should consume this repo's domain documentation when exploring the codebase.

## Layout

Single-context: one `CONTEXT.md` at the repo root, and every ADR in one file, `docs/03-ADRs.md`.

## Before exploring, read these

- **`CONTEXT.md`** at the repo root. If it doesn't exist, proceed silently; `/domain-modeling` creates it when terms get resolved.
- **`docs/03-ADRs.md`**: the ADRs that touch the area you're about to work in, including their *Status*, *Amended* and *Superseded* notes.
- **`docs/04-ERD.md`** for entity, state and enum names. `CONTEXT.md` must not redefine them.
- `docs/09-ARCHITECTURE-REVIEW.md` and `docs/_historico/` are historical records. Do not use them as guidance.

## Writing ADRs

Where a skill says `docs/adr/`, use `docs/03-ADRs.md`. Append the next number as a `## ADR-NNN — Title` section in the style of the existing ones. Do not create `docs/adr/`.

New ADRs start as `Proposed`. Only the user moves one to `Accepted`. Never rewrite an accepted decision: add an *Amended* note or a new ADR that supersedes it.

## Use the glossary's vocabulary

When your output names a domain concept, use the term as defined in `CONTEXT.md`. If the concept isn't there, either reconsider the term or note the gap for `/domain-modeling`.

## Flag ADR conflicts

If your output contradicts an existing ADR, surface it explicitly rather than silently overriding it:

> _Contradicts ADR-006 (random vault object names), but worth reopening because…_
