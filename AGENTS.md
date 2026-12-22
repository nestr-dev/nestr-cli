# AGENTS.md

Guidance for AI agents and contributors working **on** nestr-cli. End-user usage
(install, commands, flags) is in [README.md](README.md); the full command map is
[skills/shared/reference.md](skills/shared/reference.md). This file covers what
those don't: the dev loop, conventions, and gotchas.

## Hard rule: no PII in commits, PRs or code

**Treat every commit message, PR title and description, code comment, test fixture, and issue or review comment as public and permanent.** Never put a real person's or customer's identity in one: no names, no company names, no email addresses, no phone numbers, no account, workspace or thread ids belonging to a real user.

**This repo is public, so anything pushed here is world-readable the moment it lands.** The rule holds in a private repo too. Repos get opened, forks and mirrors keep what you pushed, and a force-push does not reach anyone's existing clone. A private repo is a delay, not a boundary.

Refer to people by role instead: "a customer", "a workspace admin", "the PR author", "a teammate". The specifics belong in the Nestr project, the support thread, or the ticket, which is where the people who need them already look. Link to that rather than restating it.

The same rule covers the work you cite as motivation. "A customer asked for read-only API access" is the right amount of detail for a PR description; naming the customer and their company is not, and it is the most common way this leaks.

## What this is

A Rust CLI (binary `nestr`, library crate `nestr_cli`) over the Nestr REST API — a
fast, scriptable companion to the hosted Nestr MCP. Covers the everyday loop, org &
people, governance tensions, graph links, insights, export, webhooks, and agents &
connectors. (`replaceNest` is intentionally not yet wired up.)

## Dev loop

Toolchain is pinned in `rust-toolchain.toml` (1.94.1 + clippy + rustfmt). Before pushing:

```sh
cargo test
cargo clippy --all-targets -- -D warnings
cargo fmt --check
```

CI (`.github/workflows/{test,lint}.yml`) runs on PRs to `main`: tests on
Linux/macOS/Windows, lint (fmt + clippy + cargo-audit) on Linux. Tests are hermetic —
integration tests under `tests/<group>.rs` mock the API with `wiremock`; no live server
is needed.

`claude-code-review.yml` runs a Claude review on every non-draft, same-repo,
non-Dependabot PR and ends with a formal APPROVE or REQUEST_CHANGES. It needs the
`ANTHROPIC_API_KEY` repo secret and uses this file for conventions.

## Gotcha: doc commands are tested

`tests/skill_accuracy.rs` extracts every `nestr …` command from the ` ```bash `/
` ```sh `/ ` ```shell ` fences in `skills/**/*.md` **and** `README.md`, then runs
`nestr <subcommand-path> --help`. Any command example you put in a doc must resolve
to a real subcommand path or `cargo test` fails. Non-`nestr` lines (curl, cargo,
cosign, …) are ignored.

## Layout

- `src/main.rs` — clap (derive) CLI definition + dispatch. `src/lib.rs` — exports.
- `src/commands/<group>.rs` — one module per command group, declared in
  `src/commands/mod.rs`. Shared `GlobalArgs` and `resolve_client()` live in `mod.rs`.
- `src/api_client.rs` — reqwest wrapper; OAuth profiles get reactive 401-refresh via
  `with_refresh` (bearer in a shared cell). `src/oauth.rs` — PKCE login.
  `src/keyring_store.rs` — OS keyring (file fallback on musl, which has no backend).
- `src/config.rs` — TOML profiles under `~/.nestr` (`config.toml` +
  `profiles/<name>.toml`; `NESTR_HOME` overrides the base dir).
- `src/render.rs` — text (`tabled`/`colored`) + json output. `src/views.rs` — `*View`
  structs. `src/safety.rs` — write confirmation, `--read-only`/`NESTR_READ_ONLY`,
  agent-mode detection. `src/validation.rs`, `src/error.rs`.

## Conventions

- **API envelopes are inconsistent.** Responses arrive as `{status,data}`, a bare
  array, or a bare object — deserialize per-endpoint and unwrap. `-o json` always
  prints the unwrapped data; keep both `-o text` and `-o json` working for every command.
- **API notices go to stderr, automatically.** `NestrClient::request` pulls
  `warnings` / `searchWarnings` / `appliedDefaults` / top-level `hints` out of every
  enveloped response (`src/notices.rs`) and prints them to stderr (text lines, or one
  JSON object per response under `-o json`). A new command gets this for free through
  `resolve_client`; don't print these keys yourself. Tests read `client.notices()`.
- **A cut-off list says so.** Any list on a paged route takes `--limit`/`--page`
  (`PageArgs`) and ends with `Paging::emit` (`src/paging.rs`; `render::output_*` do it
  from `meta`): a footer in text, a `paging` notice on stderr under `-o json`. Pass
  `meta` on; never drop it. Call `stable_order` where the server applies no sort of its
  own, or pages repeat and miss rows. Add the command to the table in `tests/paging.rs`.
- **Profiles = workspace + identity.** Resolution precedence: CLI flags > env
  (`NESTR_PROFILE` / `NESTR_API_KEY` / `NESTR_HOST`) > profile > defaults.
- **OAuth install identity.** Each profile carries a random `client_instance_id`
  (UUID v4, minted on first OAuth login, reused after), sent on the authorize URL with
  `client_consumer`/`client_version`, so the server can tell installs apart. It must stay
  stable per profile: a new id makes the next login look like a new install (the old
  session is left behind), and not sending it brings back "login on machine B signs out
  machine A".
- **Writes go through `safety::confirm`** and must honour `--read-only`; in
  agent/non-interactive mode they require `--yes`.
- **Responses are buffered fully in memory** (no size cap) before parsing/render.
  Fine for a short-lived CLI against a trusted host; a hostile or misconfigured server
  could make a single invocation allocate large amounts. Known limitation.

## Adding a command group

1. `src/commands/<group>.rs` — `fetch_*`/action fns taking a `&NestrClient` (keep them
   pure and testable) plus the command runner.
2. Declare the module in `src/commands/mod.rs` and add the subcommand in `src/main.rs`.
3. Add `*View` structs in `views.rs` and a renderer in `render.rs`.
4. `tests/<group>.rs` — wiremock tests asserting the unwrap/mapping for each response shape.
5. Update the matching `skills/*/SKILL.md` and `skills/shared/reference.md`, and keep
   `skill_accuracy` green.

## Release

Before a release, build the binary and run the live smoke test against production
with your own profile: `cargo build --release && scripts/smoke-live.sh target/release/nestr`.
It forces `NESTR_READ_ONLY=1`, runs read-only commands only, and prints PASS/FAIL per
command. The hermetic tests can't tell what the production server supports; this
can. A clean "needs a newer Nestr server" refusal passes; a parse error or a printed
web page fails. It isn't run in CI.

main is protected, so a release goes through a PR. From an up-to-date, clean `main`:

```sh
scripts/release.sh --dry-run patch   # or minor | major | X.Y.Z; changes nothing
scripts/release.sh patch
```

The script bumps `Cargo.toml` and `Cargo.lock`, opens a `release/vX.Y.Z` PR with a
changelog since the last tag, and arms squash auto-merge (the repo must allow
auto-merge). Every release needs two people. Run the script as a repo admin, because
only users who can bypass the `v*` tag ruleset can push the tag. Someone else approves
the PR. Once it merges, the script tags the merge commit and pushes the tag. If it stops
early (a failed required check, a timeout), finish once the PR merges with
`git fetch origin main && git tag -a vX.Y.Z -m vX.Y.Z <merge-commit-sha> && git push origin vX.Y.Z`.
`scripts/release_test.sh` tests it; CI runs that and ShellCheck.

`.github/workflows/release.yml` runs on the `v*` tag. `verify-version` refuses a tag
whose commit isn't on `main` or doesn't equal `Cargo.toml`'s `version`. It builds 5
targets, publishes SHA-256 checksums + a keyless cosign signature + a CycloneDX SBOM,
then updates the Homebrew formula in `nestr-dev/homebrew-tap` (the `homebrew` job,
`environment: release`, which holds `HOMEBREW_TAP_TOKEN`). A tag push is the only
trigger. To retry a failed release, use **Re-run jobs** on that tag's run in Actions.
`install.sh` is the artifact-naming contract — rename an archive in one, change the
other. crates.io, nix, and shell completions are intentionally **not** wired up.

## Specs

Design docs and phase plans are **not in this repo** — they live in the private sibling
checkout `../nestr-cli-specs` (`specs/`, `plans/`). Read them for rationale before large changes.

## Licensing & commits

Apache-2.0, `Copyright 2026 Nestr`, derived from
[coralogix/cx-cli](https://github.com/coralogix/cx-cli) (see `NOTICE`); no per-file
headers. **Commit messages and PR descriptions carry no AI attribution** — no
"Co-Authored-By", no "Generated with …".
