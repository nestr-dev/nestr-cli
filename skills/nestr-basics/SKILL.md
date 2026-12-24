---
name: nestr-basics
description: Use when working with Nestr from the terminal — searching and reading nests, creating projects and subtasks, capturing to the inbox, planning the day (Today, Waiting, Due and snoozing), posting comments and updates, direct messages and support queues, and checking notifications and your open work. The everyday `nestr` CLI loop for an individual contributor.
---

# Nestr Basics

`nestr` is a fast, composable CLI for Nestr. Everything in Nestr is a **Nest**, and
what a nest *is* is set by a single **prime label** (`project`, `goal`, `role`, …) —
a nest with no prime label is a plain todo, labelled `task`. Pick a profile once (`nestr profiles add`),
then work the loop below. Add `-o json` to any command for raw JSON to pipe to `jq`.
Full setup, global flags, and the command map:
[shared/reference.md](https://github.com/nestr-dev/nestr-cli/blob/main/skills/shared/reference.md).

## Find things

```bash
nestr search "quarterly review"          # search the active workspace
nestr search "bug" --in <nestId>         # search within a nest subtree
nestr search "bug" --in <nestId> --page 2   # the next 50 of those results
nestr search "label:project completed:false" --strict   # fail on a mistyped filter
nestr nests get <id>                     # read one nest (or several: id1,id2)
nestr nests get <id> --hints             # plus its health signals (or --hints=summary)
nestr nests children <id>                # list a nest's children
nestr nests children <id> --search "label:role"   # just the children you want
```

**Counting? Use `--strict`.** Without it an unrecognised operator, label or field
filter is dropped silently and you get a real, larger answer. `--strict` turns that
into an error that names the filter.

`--hints` adds contextual signals (unfilled roles, stale work, waiting projects, …),
each with the search that finds every other nest with the same problem. On
`nests children` it defaults to `summary`; filter with `--hint-types` and
`--min-severity warning`. To count them across a whole circle, see `nestr hints` in
nestr-insights.

`search` is **workspace-scoped** — it only looks in the active workspace (or the
`--in` subtree); there is no cross-workspace search. So if a search comes back empty,
don't conclude the nest doesn't exist — it may live in a **different** workspace. List
the reachable ones and offer to look there, but **ask the user before switching**:

```bash
nestr workspaces list                    # see which workspaces this identity can reach
nestr workspaces use <id>                # switch the active workspace, then search again
```

(Or scope a single search to another workspace with the global `-w <id>` flag.)

### Deleted items

Deleted nests stay findable, but a search leaves them out unless you ask:

```bash
nestr search "deleted:true label:project"                       # only deleted items, any date
nestr search "deleted:past_30_days"                             # deleted in a window (also this_month, last_month, …)
nestr search "deleted:2026-10-10..2026-11-09 label:project"     # deleted between two days, both included
nestr search "deleted:2026-10-10.. sort:deletedAt sort-order:desc"   # since that day, newest first
nestr search "include-deleted:all quarterly review"             # live AND deleted, in one list
```

- Each deleted row shows a **DELETED** column with when it was deleted (`deletedAt`
  in `-o json`). Read dates off the rows; `updatedAt` moves on any later write.
- A bare date is **one day**: `deleted:2026-10-10` is that day only. Use
  `2026-10-10..` for "since". `_` works as the separator too (`2026-10-10_2026-11-09`).
- `deleted:true` means *only* deleted items, not "live plus deleted"; that is
  `include-deleted:`.
- If the search can't read a `deleted:` value it falls back to **live** items and says
  so in a `warning:` on stderr. Check stderr before you report the results as deleted
  ones.
- A deleted nest can't be opened by id, so the search rows are where its details are.
  Restoring happens in the Nestr app, from the banner on the item's page.

## Capture & plan

```bash
nestr inbox create "Call the supplier"   # capture to your inbox
nestr inbox list                         # see open inbox items
nestr inbox move <id> before <otherId>   # move one inbox item (before | after)
nestr plan add <id>                      # put a nest on today's plan
nestr plan today                         # see today's plan
nestr plan reorder <id> <id>             # these go to the top in this order, the rest stay as they are
nestr plan move <id> before <otherId>    # move one item on today's plan (before | after)
```

### Today, Waiting, Due and snoozing

You have three personal lists. They span all your workspaces and need an OAuth login
(`nestr auth login`); a workspace API key is refused.

| List | What is on it | Read it | Change it |
|---|---|---|---|
| **Today** | what you chose to do today: your `now` label | `nestr plan today` | `nestr plan add` / `plan remove`, `plan reorder` / `plan move` |
| **Waiting** | what you wait on others for: your `waiting` label, your open projects with status Waiting, your sent proposals | `nestr waiting` | `nestr nests label add <id> waiting` |
| **Due** | overdue, due and snoozed items, soonest first | `nestr due` | follows due dates and snoozes |

```bash
nestr waiting                                    # what you are waiting on
nestr due                                        # overdue, due today, later, snoozed
nestr due --reason snoozed                       # just what you snoozed (overdue | due | snoozed)
nestr snooze <id> --until 2026-12-21             # off Today/Waiting now, back on that day
nestr snooze <id> --until 2026-12-21T15:00       # or at a time, in your Nestr profile's time zone
nestr snooze <id> --until 2026-12-21 --label waiting   # say which list when it is on both
nestr unsnooze <id>                              # end the snooze now: it is back on its list
nestr scheduled list                             # pending snoozes and other scheduled changes
nestr scheduled move <changeId> --at 2026-12-28  # bring it back on another day (or time)
nestr scheduled cancel <changeId> --yes          # drop the snooze: it stays OFF its list
```

- **A due date never puts an item on Today**, and you never move one to hide an item. A
  due date is a deadline others may rely on. `plan today` says on stderr how many items
  are due or overdue; `nestr due` lists them. Add them to Today only when asked.
- `plan reorder` and `plan move` only take items that are on Today: a "not on your Today
  list" or "not found" answer means one of the items isn't there. Read `plan today` again
  and tell the person which one: they may have taken it off or snoozed it. Use `plan add`
  only when they want it there. The order is that of the Today list only; the items keep
  their place in their projects.
- **Snooze, don't reschedule.** "Not today", "this afternoon", "bring it back Monday" and
  "remind me next week" mean `nestr snooze`. The label the item carries (`now` or
  `waiting`) comes off now and goes back on at the day or time in `--until`. Without
  `--label` it uses whichever of `now`/`waiting` the item carries.
- **A day or a time** (`snooze --until`, `scheduled add --at`, `scheduled move --at`):
  - `YYYY-MM-DD` must be after today and means the start of that day in your time zone.
    Work out "Monday" before calling. Use a day only for a future day named without a time.
  - For a part of today ("this afternoon", "tonight") a day is refused: pick a sensible
    time later today and say which one you picked, or ask.
  - `YYYY-MM-DDTHH:mm` (seconds optional) is local time in the time zone of your Nestr
    profile, UTC when it has none. Send a time the person named as they said it; don't
    convert it. Later today is fine, the past is refused.
  - Add `Z` or an offset (`2026-12-21T15:00+02:00`) only for a moment that came with one.
  - Due changes are applied every five minutes, so 15:00 can land a few minutes later.
  - Moving a change to a day takes off the time it had.
- **Reading it back:** `at` (`date` on the Due list) is in UTC. `hasTime: true`, or `time`
  under SET FOR, means a time was chosen. Otherwise it was set for a day and `at` is only
  the start of that day in your time zone, which can read as the evening before.
- **Apply versus cancel is the one to get right.** `unsnooze` (or `scheduled apply`)
  brings the item back now. `scheduled cancel` drops the snooze and the item **stays off**
  its list. "Unsnooze", "I want it back now" and "clear the snooze" all mean apply.
- `unsnooze <id>` takes a nest or a change id. When a nest has several pending snoozes
  it lists them and asks for the change id instead of guessing.
- An item that did not come back may have a failed change (you lost access, say):
  `nestr scheduled list --status failed --nest <id>` shows it with the reason.
- `nestr scheduled add <id> --op add --label now --at <day-or-time>` puts an item on
  Today later without snoozing it; `--op remove` takes a label off then. Scheduling
  the same nest, op and label again moves the existing change.
- `now` and `waiting` can be snoozed unless you switched that off; any other personal label
  only when marked snoozable: `nestr labels personal update <labelId> --snoozable true`
  (`labels personal list` shows the flag).

## Create projects, todos & subtasks

What a nest **is** is set by one **prime label** (`project`, `goal`, `result`,
`checklist`, `meeting`, `metric`, `feedback`, `circle`, `role`, `anchor-circle`,
`tension`, `userstory`, `sprint`, `epic`, `milestone`). No prime label = a plain
todo, which the server labels `task` automatically; pass `--label task` to be
explicit, and search todos with `label:task`. There's no `project create` — `nests
create --label <prime>` makes each kind, and `--parent` nests it as a subtask.

```bash
nestr nests create --title "Fix the login bug" --parent <projectId> --label task --assignee me   # a todo, assigned to you
nestr nests create --title "Write the spec" --parent <id> --label project \
  --description "Scope, milestones, open questions" --due 2026-07-01 --assignee me   # a project
nestr nests create --title "Pre-launch checklist" --parent <projectId> --label checklist
```

- `--label project` (or any prime) is what makes it that kind — **omit it and you get a
  plain `task`-labelled todo, not a project.** A nest can carry only one prime label,
  with one exception: `userstory` implies `project`, so a story legitimately carries
  both (the server adds `project` for you). `sprint`/`epic`/`milestone` never pair with
  `project` — point a story at one with `--field userstory.sprint=<id>` (or
  `userstory.epic` / `userstory.milestone`) instead.
- `--assignee` sets who does the work (the nest's `users`). **A project or task created
  with no `--assignee` is unassigned — it shows under nobody's work.** Pass `me` for
  yourself, or a user id from `nestr users list` (repeatable for several people).
- `--purpose` is an optional one-line *why* (a project inherits its parent's if unset);
  `--description` is the body. Never put body text in `--purpose`.
- `--parent <id>` makes the new nest a child/subtask — this is how you build the tree.
- `--completed` creates it already done, for work that is finished before it is
  recorded. It is for a task, tension or meeting; a project is done through its status
  field (`--field project.status=Done`), not `--completed`.

```bash
nestr nests create --title "Renewed the domain" --parent <projectId> --completed   # log done work
```

```bash
nestr nests update <id> --completed true                # tick it off
nestr nests update <id> --due 2026-07-01                # edit a field
nestr nests update <id> --assignee <userId>             # (re)assign — `me` for yourself
nestr nests label add <id> <labelId>                    # add one label (ids/codes via `nestr labels list`)
nestr nests label remove <id> <labelId>                 # remove one label
```

`nests update --label …` **replaces** the whole label set (re-list any you want to keep);
`nests label add/remove` toggle a single label without touching the rest. `--assignee`
likewise replaces the whole assigned set.

## Dates & repeats

```bash
nestr nests update <id> --start 2026-10-05 --due 2026-10-09 --all-day   # a whole-day span
nestr nests recurrence set <id> 'FREQ=WEEKLY;BYDAY=MO'                    # repeat weekly (needs a date)
nestr nests recurrence occurrences <id>                                  # list them, with each INSTANT
nestr nests recurrence skip <id> <instant>                               # skip one week
nestr nests recurrence edit <id> <instant> --title "Sync (with guests)"  # change one occurrence
```

Occurrences past the next one are **virtual**: no nest exists until one is touched, so
`search` won't find them. Address an occurrence by the INSTANT that `occurrences` prints,
not by a date. `--start` with `--due` makes `--due` the end of the span. Details, and
`remove` vs `delete-series`, are in the shared reference under "Dates & recurrence".

## Files on a nest

Attachments hang off a nest or a comment (pass the comment id as the nest id).

```bash
nestr nests files list <nestId>                       # id, name, type, size
nestr nests files read <nestId> <fileId>              # prints a text/JSON file
nestr nests files read <nestId> <fileId> --save ./spec.pdf   # any file, to disk
nestr nests files upload <nestId> ./notes.md          # type guessed from the extension
nestr nests files upload <nestId> ./export --name data.csv --content-type text/csv
nestr nests files upload <nestId> ./shot.png --inline # for the nest's text: prints the reference to embed
nestr nests files delete <nestId> <fileId> --yes      # permanent
```

`--inline` uploads an image (PNG, JPEG, GIF or WebP) as part of the nest's text rather than as an
attachment: it stays off the attachment list, like an image pasted in Nestr. Put the printed
markdown reference (`markdown` in `-o json`) in the description where the image should show.

`read` only prints text types; anything else needs `--save` (it won't overwrite an
existing file without `--force`). `-o json` returns the file with its bytes in
`dataBase64`. Images pasted into a nest's text are not in `list`, but their ids (from
the `/file/download?id=…` reference in the content) work with `read`.

`upload` streams the file's raw bytes to a single-use upload URL that the server issues
for this one file (no base64, and the API key does not go along). A file over the
server's limit (10 MB by default) is refused before anything is sent, with the limit in
the error. An empty file is refused too. If the server refuses the URL itself (used,
expired, or the nest gone), run the command again; each run asks for a fresh URL.

## Discuss & post updates

Record progress as **comments** on the project or todo — don't rewrite the nest's
`--description` to log what happened.

```bash
nestr comments add <nestId> "Spec signed off; implementation starts Monday"   # post an update
nestr comments add <nestId> "## Status
- API **done**, deploying Friday
- blocked on auth review — see [the PR](https://example.com/pr/1)"            # markdown renders
nestr comments list <nestId>                                                  # read the thread
nestr comments list <nestId> --sort -createdAt                                # newest first
nestr comments list <nestId> --sort -createdAt --page 2                       # the next 50, in the same order
nestr comments list <nestId> --unread                                         # only what you have not read
```

Comment bodies (and `--description` / `--purpose`) render as **Markdown** in the web app
— headings, `**bold**`, `-`/`1.` lists, `> quotes`, `` `code` `` / fenced blocks, and
`[links](url)` all work (bare URLs auto-link). Write multi-point updates in Markdown
rather than one flat line.

**Pitfall — literal angle brackets are stripped.** The server runs the body through an
HTML sanitizer *before* storing it, so anything that looks like a tag — `<id>`,
`Vec<String>`, `x < y` — loses the `<…>` part. Backticks do **not** protect it (the
sanitizer runs before Markdown). Write `&lt;id&gt;` for a literal `<id>`, or rephrase
(`{id}`, "x less than y").

## Stay current

```bash
nestr notifications list                 # unread notifications
nestr notifications read                 # mark all read
nestr dm list --unread                   # conversations with something new
nestr queues threads support --unread    # support threads that have moved
```

## Direct messages & support queues

A direct-message **thread** is addressed by its id everywhere; there is no container to
look up first. These commands need an OAuth login (`nestr auth login`), not an API key.

```bash
nestr dm list                            # open threads, most recently posted first
nestr dm list --with <user> --include-closed   # one person's threads, closed ones too
nestr dm start <user> --title "Budget"   # new thread (user id, username or email)
nestr dm show <threadId> --unread        # the thread plus the posts you have not read
nestr dm posts <threadId>                # its posts, 50 a page (--page 2 for the next)
nestr dm post <threadId> "On it, back by Friday"
nestr dm mark-read <postId>              # read up to this post (works for any post)
nestr dm close <threadId>                # done: drops out of `dm list`, still readable
nestr dm reopen <threadId>
nestr dm update <threadId> --title "Q4 budget"
nestr dm update <threadId> --users <me>,<them>,<colleague>   # replaces the participant list
```

`dm update --users` sets the **whole** participant list, so read it with `dm show` first and
send it back with someone added or removed; send it without yourself to leave. It asks for
confirmation (`--yes` in scripts and agents).

A support queue is a label on DM threads. If you monitor the queue you see every thread in
it; otherwise only the ones you raised, which is how you find your own open tickets. Read
a queue thread with `nestr dm show <threadId>`.

```bash
nestr queues list                        # queues you monitor or have a thread in
nestr queues threads support             # threads in the `support` queue
nestr queues threads support --read      # only the ones you have already read
nestr work                               # your open projects + todos
nestr projects list                      # the workspace's projects, 50 a page (--page 2)
nestr activity                           # what you've done lately, across workspaces
nestr activity --user <userId>           # a colleague's (or an agent's) activity
```

`activity` needs a user-scoped (OAuth) login; a workspace API key has no user to
report on. An OAuth login granted for a workspace only gets a "single user scoped
access" error: run `nestr auth login` again and grant access to your own user account.

### A nest's activity

`nests activity` reads what happened on a nest and everything beneath it, newest first:
the same entries as the Activity tab, with `id`, `date`, `type`, `userId`, `nestId`,
`nestTitle`, `description` and `changes` (each changed field before and after). It signs
in with the active profile like every other command; never pass `--api-key` on a command
line for it (a script that watches a nest runs as long as the watch, and its arguments are
visible in `ps`).

```bash
nestr nests activity <id>                          # table, newest first
nestr nests activity <id> --limit 1 -o json        # the newest entry, as a one-element JSON array
nestr nests activity <id> --depth 0                # the nest itself only (N levels, or all)
nestr nests activity <id> --before <cursor>        # older entries: the cursor the last page printed
nestr nests activity <id> --since <entryId> -o json   # only what is newer than that entry
nestr nests activity <id> --follow --interval 60   # poll; one JSON line per new entry
```

- `--since <entryId>` pages back through the API's cursor (`links.next`) until it reaches
  that entry, at most 20 pages, so a burst bigger than one page is not cut off. If the entry
  is not found (deleted, outside `--depth`, or more than 20 pages back), nothing is printed,
  stderr says which of those it was, and the exit code is **4**. Every other error exits 1.
  On 4, start again without `--since` (for example `--limit 1`) to get a new baseline.
- `--follow` never ends on its own (Ctrl-C to stop). It prints each new entry to stdout as
  one JSON line, oldest first, whatever `-o` says. It starts after `--since` when given,
  otherwise after the newest entry at start, which is not printed.
  - A failed read (server error, rate limit, network), including the first one, is reported
    on stderr and retried. The wait doubles after each failure in a row, up to 10 minutes
    (or `--interval`, if longer), and drops back to `--interval` after a good poll. The next
    poll covers the same span, so nothing is lost or printed twice.
  - A rejected login, a refused right or a missing nest is not retried: it exits 1 with the
    error. A `--since` entry that is not found exits 4, as above.
  - If the entry it is waiting after is deleted later, it says so on stderr, prints only
    entries newer than it, and carries on.
  - When stdout is closed (`| head`, a stopped monitor), it exits quietly with 0.
  - `--interval` defaults to 120 seconds.
- With `--since` or `--follow`, `--limit` is the page size used while paging back
  (default 200, the API maximum). Filter by user or type with `jq`.

## Safety

Destructive commands (`nests delete`, `nests recurrence skip`/`delete-series`, `comments delete`, `nests files delete`, `scheduled cancel`) ask for confirmation;
pass `--yes` to skip it (required in agent/non-interactive contexts). Use
`--read-only` to hard-block every write.
