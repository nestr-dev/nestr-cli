---
name: nestr-agents
description: Use when setting up or operating Nestr agents and connectors from the terminal — creating an agent, running it on a nest, setting it reactive or autonomous on a cadence, capping the model its runs may use, reading AI usage per role or circle, registering connectors, binding them to a role, and handing a person the link to connect an account.
---

# Nestr Agents & Connectors

An **agent** is a bot user in the workspace. It does work when it fills a role or
is assigned to a task. A **connector** is a catalog entry for an outside tool (an
MCP server, an API or a CLI). A **connection** binds a connector to an owner, usually
a role: the access is recorded as one of the role's connectors (a governance list of
its own, next to accountabilities and domains), and a person connects an account to it
through a link.

First run `nestr profiles add` (OAuth or API key) — a profile pairs a **workspace**
with an **identity**. Global flags on every command: `-p/--profile`, `-o text|json`,
`--read-only` (block writes), and `--yes` (skip write confirmations; required for
agents). Full setup, env overrides, and the command map:
[shared/reference.md](https://github.com/nestr-dev/nestr-cli/blob/main/skills/shared/reference.md).

**Who can run what.** Commands marked *admin* need a workspace admin; they also work
with a workspace API key. Commands marked *user login* need an OAuth or user login,
because the server records who asked: a workspace API key gets a 403 there.

## Agents

```bash
nestr agents list                                   # the workspace's agents
nestr agents get <agentId>
nestr agents create --name Collab                   # admin
nestr agents create --name Helper --assistant \
  --description "Careful with anything that spends money"
nestr agents connectors <agentId>                   # what it can use, and why not
```

- `--name` is the agent's own name, not the name of the work. The work belongs to
  the role the agent fills.
- `--description` is what the agent is *like*. Its instructions belong in a skill
  nest under the role. Skills on the role's circles and on the workspace root are
  shared reference the agent can load when a task needs them, not instructions for
  the role. Placement decides who gets a skill: under a role, that role only; under
  a circle, every role below it; under the workspace root, every role in the
  workspace. Put a new skill on the role if only that role needs it, on the lowest
  circle whose roles all need it, and on the workspace root only for
  organisation-wide knowledge.
- `--assistant` makes an agent that can never fill a role, so it always acts with
  the authority of the person it helps. Put it on the task beside that person.
- `--config '<json>'` sets runtime wiring (`runtimeCallbackUrl`, `tokenTtlSeconds`).
  Leave it out for an agent that runs on Nestr's own runtime.

### Change an agent (admin)

```bash
nestr agents update <agentId> --description "Calm, and careful with money"
nestr agents update <agentId> --name Collab --web-search false
nestr agents update <agentId> --status paused       # active, paused or disabled
nestr agents update <agentId> --assistant           # never fills a role again
nestr agents update <agentId> --assignable          # an assistant may fill roles again
```

Only the flags you pass change. With no flags the CLI refuses before sending
anything. `--assistant` is refused while the agent still fills a role; the error
names the roles to unassign it from first. `--config` replaces the stored wiring as a
whole. This changes the agent, not its work: a stale *instruction* is fixed on the
skill under the role, and moving it to other work means changing the role's users.

## Run an agent now (user login)

```bash
nestr agents run <agentId> --nest <nestId>
nestr agents run <agentId> --nest <nestId> --message "Draft the Q3 summary"
```

You need assign rights on the nest, and the agent must fill or be assigned to it.
The output gives a watch link where the agent reports back. Pass it to whoever asked.

## AI usage per role

```bash
nestr agents usage                        # this month, every role you may read
nestr agents usage --month 2026-11        # a past month (YYYY-MM, UTC)
nestr agents usage --role <roleId>        # one role
nestr agents usage --circle <circleId>    # a circle and its sub-circles, with their total
nestr agents usage --mine                 # as an agent: only the roles it fills
```

Usage is in AI tokens, the credit unit (1000 per US dollar), with run counts and the
LLM tokens behind them; `-o json` adds a per-day series for each role. Circle admins
see the roles in their circle and its sub-circles, workspace admins every role, and an
agent the roles it fills; anyone else gets a 403. Roles not listed (ones you may not
read, or not asked for with `--role` or `--circle`) are summed into one "Other roles"
row. The role rows, "Other roles", "No role" (runs not tied to a role) and "Before
tracking" (runs from before usage was split by role) add up to the workspace total; the
last three are left out when empty. A run counts once it finishes, so a run still going
is not in the numbers yet.

`--circle` adds a "Circle total" row, a subtotal of the role rows above it that must not
be added to the others, and the circle's share of the workspace's AI tokens (`circle` in
`-o json`, where `shareOfWorkspace` runs from 0 to 1). You need to be an admin of that
circle or of one above it. It doesn't combine with `--role` or `--mine`. For the anchor
circle there is no circle row: its total is the workspace total.

## Reactive or autonomous

The mode is set per nest, never on the agent as a whole. Items under a nest inherit
its setting unless they set their own.

```bash
nestr agents mode get <agentId> --nest <nestId>     # mode, cadence, ceiling, and where the mode comes from
nestr agents mode set <agentId> --nest <nestId> --mode reactive
nestr agents mode set <agentId> --nest <nestId> --mode autonomous --recheck daily
nestr agents mode set <agentId> --nest <nestId> --mode autonomous \
  --recheck "FREQ=WEEKLY;BYDAY=MO,WE,FR" --start 2026-10-19T09:00:00 --tz Europe/Amsterdam
nestr agents mode set <agentId> --nest <nestId> --complexity easy   # only the ceiling
nestr agents mode clear <agentId> --nest <nestId>   # inherit again, ceiling included
```

`mode set` and `mode clear` need a user login.

- `--recheck` is required with `autonomous`: `hourly`, `daily`, `weekly`, or an RRULE.
  The most often is every 15 minutes (`FREQ=MINUTELY;INTERVAL=15`; a rule in minutes
  takes no BY parts). Each run costs credit, so pick the slowest rhythm that does the job.
- `--start` sets when the schedule starts and the time of day it runs. A time with no
  offset is read in `--tz`, which defaults to UTC.
- A cadence re-checks **one item** until it is done. For a job that should happen
  again and again, like a weekly report, use a repeating task assigned to the agent.
- `--complexity` is a ceiling on how capable a model the agent's own runs on this nest
  may use (scheduled, assigned and due work, not a person chatting with it). It never
  forces a more expensive model.
  - `easy`: always the cheapest model.
  - `medium`: the cheapest or the mid model, chosen per run.
  - `hard`: any model, chosen per run.
  - `auto`: no ceiling of its own, so one set on a role or circle above applies. With
    none there either, only scheduled runs are capped, at medium.
- To change only the ceiling, pass `--complexity` without `--mode`. Naming the mode and
  cadence again restarts the schedule. Setting a mode without `--complexity` keeps the
  ceiling already set on the nest.
- `mode get` shows the ceiling in effect, inherited or not; `mode set` shows the nest's own.

## Connectors (admin)

```bash
nestr connectors list                               # the catalog
nestr connectors templates                          # one-click vendors this deployment offers
nestr connectors register --template <templateId>
nestr connectors register --type mcp --name "Internal tools" \
  --config '{"url":"https://mcp.example.com"}' --auth-strategy oauth2
nestr connectors update <connectorId> --disable     # pause without removing bindings
nestr connectors remove <connectorId>               # asks to confirm; bindings stop resolving
```

**Use a template for a known vendor.** A hand-registered vendor needs its endpoint
guessed, and a wrong guess authorises fine and then fails every call. Without a
template, `--type` and `--name` are required. `mcp` and `api` need a `url` in
`--config`, and `cli` needs a `command`.

`--config`, `--capabilities` and `--exposure` take JSON objects. They hold no
secrets: the server refuses a header that looks like a credential.

**Shared accounts are off until a connector allows them.** The `SHARED` column in
`connectors list` says whether one shared login may stand in for everyone who
reaches the connector. While it is off, everyone connects their own account, and an
assistant uses the account of the person it helps. Only a workspace admin can turn it
on, in the app under workspace settings > Integrations. `--exposure` can turn
`allowShared` off but not on; the API refuses that with a 403.

## Give access (admin)

```bash
nestr connectors bind <connectorId> --owner-type role --owner <roleId>
nestr connectors connections list                   # who has access to what
nestr connectors connections list --include-disabled
```

**Bind to the role**, not to whoever fills it. The access then belongs to the work and
survives a change of filler. The server finds or creates the role's connector for it and
reports its id. The other owner types:

- `role-connector`: an existing connector nest on a role, when you already have its id.
- `workspace`: everyone in the workspace.
- `user` or `agent`: one person's or one agent's own account, such as their own
  mailbox. This needs the connector to allow personal owners.

## Connect an account

```bash
nestr connectors connections link <connectionId>
```

This prints a link. **Give it to a person to open.** They sign in or enter the key
there, so the secret never passes through the CLI or an agent. Don't fetch the link
yourself, and don't ask anyone for a secret. Run `connections list` afterwards to
check that it worked.

When the connector allows a shared account, `bind` and `link` also say who a shared
login would reach (everyone in the workspace or the role, people and agents counted
apart). Pass that on before the person opens the link: they should connect a
personal account just for themselves, and share only a service account. `link` prints
it on stderr, so stdout stays the bare URL.

## Held-back connectors

A role's connector can be **held back on scheduled runs** (runs nobody started, such
as an autonomous agent's cadence) until someone approves the role's latest
instructions. That happens when the instructions were edited by someone outside the
connector's audience. It is not broken: the credential is fine and manual runs still
get it.

```bash
nestr connectors connections list                   # HELD counts the waiting runs, with the approve links
nestr agents connectors <agentId>                   # SCHEDULED says "held" on those connectors
```

Under the table, `connections list` names each waiting item and its approve link,
and marks the ones you can approve yourself. Only a person releases it: someone the
connector is shared with, or a workspace admin, presses Approve on that page. A
reconnect by someone it is shared with also counts as approving. Changing the
connector's settings or its exposure doesn't help. An agent can't approve on anyone's
behalf: tell the person you're helping and give them the link.

## Remove access

```bash
nestr connectors connections revoke <connectionId>  # your own credential; the binding stays
nestr connectors connections remove <connectionId>  # admin: the binding and every credential on it
```

## Safety

Every write (`agents create`/`update`/`run`/`mode set`/`mode clear`, `connectors register`/`update`/`remove`,
`bind`, `revoke`) is blocked by `--read-only`. `remove` and `revoke` ask for
confirmation (pass `--yes` in scripts/agents). `connections link` changes nothing and
works under `--read-only`. No command takes or prints a credential. Add `-o json` for
raw output. Server hints, such as "use a template", go to stderr.
