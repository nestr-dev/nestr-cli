---
name: nestr-org
description: Use when administering a Nestr organization from the terminal — workspaces and their apps, circles, roles, members, and groups. The admin/structure side of the `nestr` CLI.
---

# Nestr Org & People

`nestr` administers your Nestr organization's structure. A **workspace** holds
**circles** (nested teams); each circle holds **roles**; **users** are members who
fill roles and belong to **groups**. Most writes here are **admin-only** — a
non-admin token gets a 403.

First run `nestr profiles add` (OAuth or API key) — a profile pairs a **workspace**
with an **identity**. Global flags on every command: `-p/--profile`, `-o text|json`,
`--read-only` (block writes), and `--yes` (skip write confirmations; required for
agents). Full setup, env overrides, and the command map:
[shared/reference.md](https://github.com/nestr-dev/nestr-cli/blob/main/skills/shared/reference.md).

## Find the structure

```bash
nestr workspaces list                    # your workspaces
nestr workspaces get <id>                # one workspace
nestr workspaces use <id>                # pin this profile's active workspace
nestr circles list                       # circles in the active workspace
nestr circles get <id>                   # one circle (purpose, accountabilities, domains)
nestr roles list                         # all roles in the workspace
nestr roles get <id>                     # one role
nestr users list                         # workspace members
nestr users get <id>                     # one user
nestr groups list                        # groups
nestr groups get <id>                    # one group (by id or name)
```

Look inside a circle:

```bash
nestr circles roles <id>                 # roles in the circle
nestr circles projects <id>              # the circle's projects
nestr circles tensions <id>              # the circle's open tensions
nestr circles posts <id>                 # the circle's comments
```

These lists, `roles list`, `circles list` and `users roles` hold at most 50 rows a page.
When there are more, the text footer names the next `--page`, and `-o json` prints a
`paging` notice on stderr. Read every page before you count roles or circles:

```bash
nestr roles list --page 2                # roles 51-100
```

## Who is in a circle

`nests members` answers "who is in this circle" and "how many people are in this
team". For a circle the members are everyone filling a role in it, plus the lead and
rep links of its direct sub-circles; each person is listed once, by name. For any
other nest they are the people it is assigned to (for a role, its fillers), and the
footer says so. The total printed is always the full count, whatever the page size.
Don't derive this from `circles roles`, which misses the sub-circle links and counts a
person once per role.

```bash
nestr nests members <circleId>                        # names, and the head count
nestr nests members <circleId> --include-sub-circles  # everyone anywhere beneath it
nestr nests members <circleId> --include-suspended    # suspended people too, marked
nestr nests members <circleId> --all                  # every page, not just the first 200
nestr nests members <circleId> --limit 50 --after <cursor>   # the next page by hand
```

A page holds 200 people by default (`--limit` up to 500). When there are more, the
footer prints the `--after` cursor; with `-o json` the people are on stdout and the
meta line on stderr carries `total`, `source` (`circle` or `users`) and `next_cursor`.

## Shape the structure (admin)

```bash
nestr workspaces create --title "Acme" --governance holacracy \
  --plan starter --collaborators collaborate --app insights   # bootstrap a workspace (user-scoped token)

nestr circles create --title "Marketing" --purpose "Grow the audience"
nestr circles create --title "Content" --parent <circleId>      # a sub-circle
nestr circles update <id> --purpose "Revised purpose" \
  --accountability "Owning the editorial calendar"

nestr roles create --parent <circleId> --title "Editor" \
  --purpose "Quality of published content" --accountability "Approving drafts"
nestr roles update <id> --purpose "Revised purpose"
```

`circles update` and `roles update` **replace** accountabilities/domains when you
pass them — send the full set, not a delta.

## Templates

A template is a captured circle, role or project you can create again: what the app
offers under "Apply template". `templates list` shows what is offered where you are
creating: templates stored at that nest or above it and, for roles, the core roles
(`circle_lead`, `secretary`, `facilitator`, `rep_link`) and registered ones.

```bash
nestr templates list <circleId>                          # what you can create here
nestr templates list <circleId> --label circleplus-role  # only role templates (full label ids)
nestr nests children <templateId>                        # what a template holds
nestr nests create --parent <circleId> --template <templateId> --dry-run   # what it would create
nestr nests create --parent <circleId> --template <templateId> --title "Sales EMEA"
nestr nests create --parent <circleId> --template facilitator --follow-template
```

`--title` is optional with `--template`: the template's title and labels are used,
and a `--title` you pass replaces the title. `--label` is refused with it.
`--follow-template` switches on the new role's "follow template" setting, as the app's
switch does, so the template keeps driving the fields it locks. Creating a role or circle from a template needs the same
rights as creating it by hand; if you lack them the server says to propose it in a
governance tension instead. Over 300 items the create answers at once and finishes in
the background: re-read the new nest with `nests get <id>` until `templateRun.status`
is `done`. Every result reports how many items were created, what was skipped, and
whether each connector's tool was kept or cleared.

Capture an existing item as a template (admins only). It is a deep copy of what you
may read; credentials are never copied. `--into` is where the template is stored,
which decides where it is offered: that nest and everything beneath it.

```bash
nestr templates capture <itemId> --into <workspaceId> --dry-run        # how much it would copy
nestr templates capture <circleId> --into <workspaceId> --governance-only --title "Team blueprint"
nestr templates capture <projectId> --into <circleId> --include-users --include-comments
```

`--governance-only` keeps just the structure (roles, circles, accountabilities,
domains, policies); `--include-users` keeps who fills roles and is assigned;
`--include-comments` keeps comments. `--dry-run` writes nothing, but it is still sent as
a write, so `--read-only` blocks it. If the server answers without a template report it
does not support templates yet: the CLI then exits with an error that names any nest
the server created instead.

## Manage members (admin)

```bash
nestr users add person@example.com --full-name "New Hire"
nestr users update <id> --email new@example.com
nestr users roles <id>                   # roles a user fills
nestr users groups show <id>             # a user's groups
nestr users groups set <id> editors leads    # replace their groups
nestr users list --label legal_rep       # members carrying a people label (labels/fields show on list and get)
nestr users labels add <userId> legal_rep --field url=https://example.com/r/1   # admin by default
nestr users labels set <userId> legal_rep --field url=   # change a field value; empty clears it
nestr users labels remove <userId> legal_rep   # values are kept, hidden, and return on re-add
```

People labels (`users labels …` and `users list --label`) need a Nestr server with user
labels. Label and field writes go through the member itself (`PATCH /workspaces/:ws/users/:id`
with `labels` and `fields`, as on a nest) and need Nestr web 2026-11-17 or later; `add` and
`remove` read the member's labels first, because a write sends the whole set. An older server
makes the CLI exit with "needs a newer Nestr server".

The audit trail is read by label: who it was added to or removed from, and every field value
changed, newest first, for workspace admins. `--user` narrows it to one member. It needs Nestr
web 2026-12-03 or later.

```bash
nestr labels activity legal_rep --limit 20               # the label's trail across members
nestr labels activity legal_rep --user <userId>          # one member's trail for that label
```

```bash
nestr labels create "Legal rep" --applies-to nests,users --user-fields '[{"id":"url","code":"url","title":"Register","type":"url"}]'
nestr labels update legal_rep --reset-applies-to   # back to nests only
nestr labels create "Review" --id review --color '#ff5733' --icon eye --group flow
nestr labels delete review --yes   # takes it off every item carrying it; cannot be undone
nestr groups create "editors"
```

## Workspace apps

```bash
nestr workspaces apps                     # show which apps are on
nestr workspaces apps set insights on     # enable an app (okr | feedback | insights)
```

## Reference documents

A workspace can upload its own reference documents (a constitution, a staff handbook,
an onboarding guide) for agents to draw on. Look at the index first, search them for
the passage you need, and read a whole document only when you must: the large ones
run past half a million characters.

```bash
nestr workspaces docs list                     # each document and what it holds
nestr workspaces docs search "parental leave"  # matching passages, with offsets
nestr workspaces docs read <fileId> --offset 4100   # read on from a search hit
nestr workspaces docs read <fileId> --all      # the whole document
```

These are the organisation's own words about how it works; prefer them to general
knowledge. An empty index is an answer (nothing was uploaded), and an empty search
means "not found in the documents", not "the organisation has no position".

## Safety

Admin writes (`circles`/`roles` `create`/`update`, `templates capture`,
`nests create --template`, `users add`/`update`,
`users groups set`, `users labels add`/`set`/`remove`, `labels create`/`update`/`delete`,
`groups create`, `workspaces apps set`) are blocked by
`--read-only`. Add `-o json` to any command to pipe structured data to `jq`.
