---
name: nestr-governance
description: Use when proposing or processing organizational change in Nestr via tensions — creating a tension, proposing role/circle/policy changes as parts, reviewing the diff, submitting for consent, and voting. The governance workflow for the `nestr tensions` commands.
---

# Nestr Governance (Tensions)

A **tension** is the gap between current reality and a desired state. In Nestr you
process tensions through governance: propose a change, the circle consents, it enacts.

First run `nestr profiles add` (OAuth or API key) — a profile pairs a **workspace**
with an **identity**. Global flags on every command: `-p/--profile`, `-o text|json`,
`--read-only` (block writes), and `--yes` (skip write confirmations; required for
agents). Full setup, env overrides, and the command map:
[shared/reference.md](https://github.com/nestr-dev/nestr-cli/blob/main/skills/shared/reference.md).

Find ids: `nestr circles list` for a circle, `nestr tensions list <circleId>` for its
tensions, and `nestr tensions mine` for the ones you created or are assigned to.

## Anatomy of a tension

```bash
nestr tensions create <circleId> --title "No one owns supplier relations" \
  --description "We missed two renewals" --feeling "anxious" --needs "reliability"
```
- **title** — the gap (current vs desired).
- **description** — observable facts.
- **feeling / needs** — optional; what it evokes and the need that is alive.

## Where does a tension belong?

- A tension one of **your roles** cares about → create it on that role.
- Something **another role** in your circle should own → create on the circle.
- A change to **how the circle is structured** → governance tension on the circle.

## Propose the change (parts)

A tension holds **parts**: the work it asks for, or the governance change it proposes.

```bash
# Ask for WORK (an operational output): no --label; --user does it, --role it is asked of
nestr tensions parts add <circleId> <tensionId> --title "Draft the Q3 budget" \
  --user <userId> --role <roleId>

# Propose a NEW role/circle/policy
nestr tensions parts add <circleId> <tensionId> --title "Supplier Steward" --label role \
  --purpose "Reliable supplier relationships" --accountability "Owning renewals"

# Propose a CHANGE to an existing role/circle (give its id)
nestr tensions parts propose-update <circleId> <tensionId> --id <roleId> --purpose "Revised purpose"

# Propose REMOVING an existing item
nestr tensions parts propose-delete <circleId> <tensionId> --id <roleId>

# Edit a part you added (before submitting)
nestr tensions parts modify <circleId> <tensionId> <partId> --title "Renamed steward"

# Manage a proposal's accountabilities/domains
nestr tensions parts children add <circleId> <tensionId> <partId> --title "X" --label accountability
```

On `propose-update` and `modify`, each list stands on its own. Passing
`--accountability` replaces the accountabilities and leaves the domains as they
are; passing `--domain` replaces the domains and leaves the accountabilities.
A list you don't pass is never dropped. The CLI only sends a list when you give
it at least one value, so to remove items use
`nestr tensions parts children delete` (it asks first; pass `--yes` once confirmed).

Review exactly what will change before you submit:

```bash
nestr tensions parts list <circleId> <tensionId>
nestr tensions parts changes <circleId> <tensionId> <partId>   # variable: old → new
```

## The consent lifecycle

```bash
nestr tensions submit <circleId> <tensionId>     # draft → proposed (notifies the circle)
nestr tensions status <circleId> <tensionId>     # watch the vote tally
nestr tensions retract <circleId> <tensionId>    # pull it back to draft to edit
nestr tensions update <circleId> <tensionId> --description "Updated facts"   # edit a drafted tension
```

When a tension is **awaiting your consent**, you vote:

```bash
nestr tensions awaiting-consent                  # what needs your vote (50 a page; --page 2)
nestr tensions vote <circleId> <tensionId> accept    # consent
nestr tensions vote <circleId> <tensionId> escalate  # object — one objection blocks consensus
```

A consent decision belongs to a person, so it is taken from the token and cannot be
cast for somebody else. Voting needs a token that names exactly one user: an OAuth
login, or a user-scoped API key. A **workspace API key names none and is refused with a
403**, as is a key naming several users. `submit` and `retract` are unaffected and still
work from a workspace key.

`nestr tensions mine` lists tensions you created or are assigned to — check it at the
start of a session and after finishing work.

## Safety

`tensions delete` and `parts remove` ask for confirmation (pass `--yes` in scripts).
`--read-only` blocks every write.
