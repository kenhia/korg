# Usage

korg unifies work items and kanban cards into one typed-node + generalized-edge
data model, served by a single `korg-api` process. Once it is running (see
[setup.md](setup.md)) you can drive it three ways: the web UI, the REST API, and
the MCP endpoint.

## Web UI

Browse to the address `korg-api` is serving (e.g. `http://<host>:8090`). The UI
covers:

- **Today** — the planning overview and the page to start from: "which sprint
  am I on" is the question it answers at a glance (the daily-plan week board it
  used to carry was removed with the slots feature in sprint 050, WI #965).
  Carries the latest daily report's status pill, a **due-schedules pill**
  (#1385 — the count of what is due right now, linking to `/schedules`, where
  you can act on it; like the Awaiting lane it renders nothing when nothing is
  due), the active proposals list (open by default) and the cards tray
  (collapsed by default — Ken, 2026-07-29). At the top sits the **Awaiting you**
  lane (#969): everything an agent has marked as moving only when Ken acts,
  oldest ask first. It renders **nothing** when the lane is empty — a panel that
  shows an empty state every day is one you learn to skip, and this one has to
  be read on the days it has rows.

  Each row answers in one gesture (#981). `reply` opens an inline box; sending
  posts the text as a comment **on the node** and clears the marker, in that
  order — a failed comment leaves the ask standing rather than losing the
  answer. The comment lands where agents read it (`get_work_item`,
  `list_comments`); the lane itself stays a flag and never stores anything.
  `clear` remains for asks that need no answer, and a status-shaped decision
  needs neither: closing or finishing the item clears its marker on its own
  (D-7). Every kind the lane renders is clickable — kinds with a page of their
  own go there, the rest to the list they live on.
- **Work Items** — create, edit, archive, set parent/area, and manage
  relationships and comments. Project selection is sticky across navigation,
  and since #1310 it is the *same* selection the Planning rail shows.
  Filters include tags (AND-combined, collapsed by default) and `Only Prop`,
  which narrows the list to the work items a sprint proposal *covers* — the
  `sprint` field is free text and usually empty, so the `covers` edges are the
  only honest answer to "what is in this sprint". List rows carry *tickers* —
  💬 with a count for comments, 📝 for a details section — so "there is more here
  than the title" is visible without opening the row. The footer's count is the
  whole collection, not a first page (WI #762): the list fetches every page, and
  on the rare occasion it stops short it says so in amber — `N of M loaded` —
  with a **Load all** beside it. A count with no such clause is complete.

  The **rail carries open counts** (#1442): a total on "All projects", a
  subtotal on each category label, and a figure per project beside the edit
  pencil. "Open" is unarchived and not `closed` — deliberately the set the
  page's own default filters show, so the number beside a project is the
  number of rows clicking it produces. It is the Planning rail's `wi_total`,
  read from the same one-statement rollup, so the two pages cannot disagree
  about how much work a project has.

  The **Project Details bar names the selected project** (#1601), in the rail's
  own category colour. The rail is long enough that a project low in a category
  scrolls out of view by the time you are reading its work items, and the name
  was previously only *inside* the collapsed block — which is where you cannot
  see it.

  **Starred projects band at the top of the rail** (#1629), above the first
  category header, on Work Items *and* Planning. A handful of projects are hot
  for a week at a time and then the set moves on; the band is the shortcut to
  them. A starred project still appears in its normal category position — the
  duplication is the point, so the rail does not reshuffle when you star
  something. The band shows only while something is starred, and only with *by
  category* on.

  The ★/☆ control sits at the right of the Project Details bar, which renders
  only here and only with a single project selected. Planning reflects the band
  but cannot change it. `starred` is a column on the project (migration 0032),
  not a browser preference, so the set is the same everywhere and agents can
  read and set it through `list_projects detail:"full"` / `update_project` — it
  orders nothing and gates nothing, and it is not the `pinned` that sprint
  proposals and programs carry.

  A **filter box sits under "All projects"** (#5071). It runs a
  case-insensitive substring match on the project name. While it has text, the
  rail is one flat alphabetical list of the matches, with no band and no
  category headers, so `home` gives `homelab-ai`, `homelab-health` and
  `k-homelab` without any scrolling. It matches only the projects the rail is
  showing, so the *show all projects* tick still decides whether non-active
  projects are included. Escape or clearing the box restores the normal rail.
  The text is not remembered across navigation.

  **A work item's own page edits in place** (#5024). `/work-items/<n>` is where
  "find by ID" and pasted links land. Its **Edit** button opens the same form
  the list uses, and Save returns to the read view without leaving the page.
- **Review completed** (`/work-items/review`) — the close-out page, reached by
  the `Review` button beside `Only Prop` rather than from the top nav. Lists
  **only** `done` and `resolved` items (a status-filtered server read, so an
  open item cannot appear however the filters are set), closes each with a
  single undoable button rather than a status dropdown, and shows the selected
  row's content, details *and* comments together. The details pane sits below
  the list, moving beside it once the window is wide enough.
- **Cards** — kanban cards with status, rank, tags, comments, and clickable
  launch links for URL fields.
- **Planning** (`/planning`, `/planning/:node_id`) — the agent-planning queue:
  `sprint_proposal` nodes (a title + summary bundled with the work items they
  cover), drag-orderable by rank, with pin-to-top. Start/Decline/Done buttons
  drive the status lifecycle; a copy icon copies a `/start-sprint
  korg:<node_id>` prompt. Each card carries its tags and `queued <date>`; the
  **title** opens the proposal's own preview, which is where its comments live —
  the pre-sprint premise check leaves its findings there, and until sprint 055
  nothing in the web app could show them.

  The **magnifier** beside pin and copy opens the proposal's own page (#1162).
  The two are different questions and korg keeps both: the pop-out is the quick
  look, and the page is where `notes` — the unbounded analysis half of the #860
  split, routinely hundreds of lines — gets a readable column instead of a
  collapsed `<details>` at `max-w-md`. The page carries the same status control,
  the **same copy button** (#1550 — kfdc's pane opens this page directly, so
  the decision to start a proposal is made here), the covered items as a list
  (each previewable, each linking into Work Items),
  the `has_handoff`/`depends_on` edges, and the comment thread. Because
  `sprint_proposal` is now a kind with a page of its own, the generic preview's
  "Open full page ↗" and the awaiting lane route to it without either being
  taught about proposals.

  The rail's **selected project is shared with Work Items** (#1310) — one
  stored scope, so bouncing between the two pages no longer means bouncing
  between two selections. Grouping mode stays per-page: a scope is where you
  are, a sort is how you are looking.
- **Programs** (`/programs`, `/programs/:node_id`) — the layer above Planning
  (#968). A program `includes` sprint proposals, ordered, and is where
  cross-project work is legal; a proposal itself stays single-project. The list
  shows each program's derived `span` — the repos its slices touch — since a
  program has no project of its own. The detail page renders slices in program
  order with each one's work-item rollup, from a **single** call: that read is
  what replaces walking program → proposals → work items. Deliberately minimal
  — kfdc's Operations panel is the real consumer.

  Each slice's rollup reads `work-complete / verified-by-you / total` (#980),
  where work-complete is `resolved + done + closed + cut` — everything agents
  consider finished — and verified is `closed + cut`, the statuses reserved for
  Ken (`cut`, #4366, is his decided-not-to-do). The two are
  separate figures because collapsing them misleads in the state that matters
  most: `N / <N / N` means all the work is done and it is waiting on Ken, which
  the old single count rendered as `0/N` and read as "not started". The bar
  encodes the same three states from the same computation, so the two cannot
  disagree. The header carries a queued/active/holding/soaking/done/parked control, so a
  program is finishable — or parked, or set soaking — from the browser rather
  than only over REST.

  Marking a program **done** is gated by a confirmation when any slice is
  unfinished (#1168), and the dialog names them: a slice is unfinished if its
  proposal has not reached `done`/`declined`, or if its work items are not all
  work-complete (`resolved + done + closed + cut` — the same completion split the
  rollup uses, so `parked` work counts as remaining). Enabled always rather
  than disabled until everything is finished, because the program that is
  genuinely over but carries a slice nobody will pick up must still close — and
  the transition is reversible, so this is a "did you mean it", not a
  destructive-action confirm. The control stays on the detail page only: a list
  row carries `slice_count` and `span` and no per-slice rollup, so a button
  there could only warn blindly, and the warning is the point.
- **Handoff pages** (`/handoffs/:node_id`) — the first per-node detail route
  (WI #621), and until sprint 044 the only one. A handoff's `has_handoff` ref opens the slide-over preview
  anywhere it appears; "Open full page ↗" on that preview navigates here (it is
  offered for any kind with a page of its own, so programs get it too), where
  the Markdown body gets a real reading width and a comment thread. The body is
  **read-only** — handoffs are authored through the API and the `handoff` skill
  — so a reviewer responds with a comment rather than editing the document.
  Not on the top nav; it is reached from the work the handoff belongs to, and
  links back to it.
- **Search** (`/search`) — full-text search over the whole corpus: every node
  kind that carries prose, plus every comment. The box sits in the **header**,
  on every page, rather than in the top nav: search is something you do *from*
  where you are, not a place you go, and a tab would put the box one click
  further from everywhere that is not it. The query lives entirely in the URL,
  so a result set is linkable and Back works.

  All terms are required; when that finds nothing the search relaxes to any
  term and **says so** — a relaxed result set is a broad one and the page will
  not let it pass for a precise one. `"quoted phrases"` and `-excluded` work,
  and a query carrying an exclusion is never relaxed. By default only live rows
  are searched (each kind's own terminal state excluded, archived excluded);
  **Search everything** turns both off, which is what most questions about a
  decision already taken need. Hits open in the same slide-over preview the
  rest of the UI uses. See [api.md](api.md#search-1177) for the contract.

### Behaviour common to every page

Eight rules hold across the UI (sprint 019, plus one each from 049, 055, 057,
074 and 082):

**Nothing fails silently.** Every mutation reports failure in a toast, and a
failed *load* renders a distinguishable "couldn't load" state with a retry —
never an empty list. The distinction matters: "there is nothing here" and "korg
is unreachable" used to look identical. Error toasts stay until dismissed;
successes fade.

**Destructive actions are split by whether they can be undone.** Deleting a
comment or removing a relationship cannot be undone from the UI, so each takes
two presses — the button arms, then commits, and disarms if you click away.
Archiving a work item or card *is* reversible, so it happens immediately and
offers an Undo in the toast instead.

**Typed text is not thrown away without asking** (#2845). Anything you have
typed and korg has not got yet — a work item in the create or edit form, a
comment you have not posted, a card's description, an unsent Commander's Call
answer — is guarded on all three ways it can be lost: leaving the page, closing
the tab, and the ways that are not navigation at all (Escape, Cancel, ← Back,
picking another project, clicking another row). The prompt is the browser's
own, because the unload one is the browser's whatever korg does and a page that
asked two different ways would be the odder thing.

It asks about *changes*, not about typing: a form you opened and left alone
does not prompt, neither does one you have just saved, and typing a word and
deleting it again leaves nothing to ask about. One-line boxes — the card
quick-add, the reading list's URL and title — are deliberately not guarded, on
the same reasoning as the two-press buttons above: a confirm that fires for a
small loss is one people learn to click through.

**Dialogs behave like dialogs.** The node preview, the card editor and the
image lightbox trap focus, close on Escape, and return focus to whatever opened
them. While one is open it owns the keyboard: page-level shortcuts stand down,
so closing a lightbox no longer also closes the work item behind it (#1121).

**Every id an agent cites is on screen, and every id resolves** (#980, #982).
Agents name things by id — `korg:979`, `#846` — and Ken reads agent output
constantly, so matching a number against a screen is a scanning task. Rows and
detail headers across programs, cards, the reading list, daily reports,
the awaiting lane and Today's trays carry
their id in one shared mono-and-muted style. The reverse direction holds too:
find-by-ID on Work Items resolves **every** node kind to its real title (a work
item navigates; anything else previews), and `crates/korg-core/tests/sprint049.rs`
fails if a kind is ever added without a `get_node_preview` arm to resolve it.

**The title is the link; the id is a handle you read, not a control** (#2444).
Ken's report was that korg seemed to have two standards for what you click. It
has one, with two exceptions that turn out to be the same rule seen from the
other side: where the title is already spoken for by a different navigation,
the id takes the affordance instead. The **Reading list**'s title *is* the
outbound URL, and a **Schedule**'s title is a rendered preview of what
materialising would create rather than a handle for the schedule — so on those
two rows the id opens the node, and it is the id because that is what find-by-ID
takes. Everywhere else — the programs list, a program's slices, its soaks and
Related lists, a proposal's covered items — the title carries the link and the
id sits beside it in the shared mono-and-muted style, because the id's job is to
be matched against agent output and retyped, not clicked. One corollary, from
the same register: a per-node destination is built from korg's own answer
(`nodePage`, or the `url` on a ref korg returned), never from a path written out
by hand.

**Every node has comments and timestamps, wherever you can preview it**
(sprint 055, closing #870's audit punch list). `add_comment`/`list_comments`
accept any node id and `created`/`updated`/`tags` exist on every kind, so the
slide-over renders all of them generically rather than per-kind. That is what
gives sprint proposals, schedules and reading-list links a comment thread — the
three kinds that had none, despite agents writing to them. A **new node type
gets a comment surface by existing**, which is the failure this rule exists to
prevent: `schedule` shipped in sprint 051 and arrived with every one of these
gaps at once.

**Comments render as Markdown** (sprint 074, #1625). Agents write them in
Markdown, so lists, emphasis and inline code display rather than showing their
punctuation. This reverses #1120/#1121's "comments render as literal text and
keep doing so", which existed to protect two things korg's renderer config
already protects: an ATX heading needs whitespace after the hashes, so a `#582`
work-item reference stays literal, and `breaks: true` keeps a single newline a
line break rather than reflowing a comment into a wall. Intraword underscores
are not emphasis either, so `snake_case` survives. What does change: `*` around
a word italicises, and `-`/`1.` at the start of a line become lists.

**Images are pasted, not uploaded** (sprint 057, #1120/#1121). Ctrl-V a
screenshot into a work item's content or details, or into any comment box, and
it uploads immediately — a placeholder holds the caret's place and becomes an
`![img-<hex>](…)` token when the bytes land, so typing never waits on an
upload. Dropping an image file on an editor does the same thing. Pasted images
are created **pending** and claimed when you save, which is what makes Cancel
free: nothing claims them, and the server sweeps them 24 hours later.

Inline images render as thumbnails that open full-resolution in a lightbox. The
📎 control and the attachment list below the body are the explicit half:
everything attached to the item, with its `img-<hex>` id, its size, and whether
any text actually places it. Discard lives *there* and nowhere else — deleting a
token from the prose only un-places the image, because placement lives in
markdown and existence lives in the attachment (`docs/api.md`, handoff D2). A
comment is not a node, so an image pasted into one belongs to the node the
comment is on and appears in that node's list.

What a *list row* shows on top of that is decided per surface, and the
exceptions are argued in `docs/node-shapes.md` rather than defaulted — a
Planning card carries `queued <date>` because the queue is rank-ordered and
nothing else says how long something has waited.

## REST API

All endpoints are unauthenticated (single-user, trusted-network posture) and
rooted at `/api`. Responses are JSON.

Path parameter names below match the router exactly, because
`crates/korg-mcp/tests/docs_drift.rs` compares this table against the route
registrations in `korg-api` and fails on either a route missing here or a row
describing a route that no longer exists.

| Method(s) | Path | Description |
| --- | --- | --- |
| `GET` | `/api/health` | Liveness check. |
| `GET` | `/api/contract/read-shapes` | korg's published read-shape contract (WI 2041): what every collection read returns, for a consumer to assert against in its own CI. Served byte-for-byte from `contract/read-shapes.json`, embedded at build time — so it describes the build this binary was made from, and a consumer can hash what it fetched against what it vendored. Needs no database. See [api.md](api.md#the-published-read-shape-contract-2041). |
| `GET`, `POST` | `/api/projects` | List or create projects. |
| `GET` | `/api/projects/recent` | Most recently used project. |
| `GET` | `/api/connectors/projects` | The v1 **project-listing connector** (WI 2874): every active project that has a `src_path` and at least one machine, as `{connector, version, generated, projects:[{name, category?, starred, locations:[{host, path, kind}]}], unlocated:[{name, host, src_path, reason}]}`. A projection of `/api/projects` with one thing added — `path` is absolute and native to its host, so a consumer never learns korg's `~/` convention or the drive-root mapping. `version` is the contract, not `contract/read-shapes.json`; within a version changes are additive only. See [api.md](api.md#the-project-listing-connector-2874). |
| `GET` | `/api/machines` | Every described host as `[{name, home}]` (WI 2919, migration 0037). `home` is what `~` expands to there; `null` means the host does not expand `~`. The connector reads it to make `~/` paths absolute. |
| `PUT` | `/api/machines/:name` | Create or replace one host's row. The body must carry `home`, an absolute path with no trailing slash, or `null`. A bad name or home is a 400. |
| `GET` | `/api/tagged-days` | Every tagged day as `[{id, date, yearly, kind, label, short, created}]`, ordered by date (WI 4664, migration 0039). The calendar publisher (`calfeed/`) reads it. Writes are the MCP tools `add_tagged_day` and `remove_tagged_day`. |
| `GET` | `/api/tagged-ranges` | Every tagged range as `[{id, start, end, kind, label, created}]`, inclusive dates, ordered by start (WI 5241, migration 0040). The calendar publisher reads it for `kdash:calendar`'s `ranges`. Its own route so `/api/tagged-days` keeps its bare-array shape. Writes are the MCP tools `add_tagged_range` and `remove_tagged_range`. |
| `PATCH` | `/api/projects/:name` | Update project metadata (everything but the name). |
| `GET` | `/api/projects/:name/plan` | A project's work items plus their `depends_on` edges, for plan/frontier views — `{items, edges, total}`. **Every** item, archived included: the handler walks the pages rather than taking the first 500 (#1391), and `total` is there so a consumer can check the payload against itself. Archived rows ride along on purpose — an archived item is still a dependency others were satisfied by, and dropping it from the graph turns a met dependency into a missing node; filtering for display is the consumer's call. |
| `GET`, `POST` | `/api/work-items` | List (`{items,total,limit,offset}`; filters `project`, `archived`, `limit`, `offset`, and `order` — `asc` by `wi_number`, the default, or `desc`, which the Work Items page walks so its 2000-row bound trims the oldest rows (WI 3763)) or create. |
| `GET` | `/api/work-items/survey` | Slim, paginated work-item projection (no content/details); filters `project`, `wi_status` (+ `all`), `archived` (tri-state since #851, excluding archived by default). Since #861 it shares the MCP `list_work_items` read, so omitting `wi_status` means everything **not terminal** rather than every status, and the response carries `omitted: {closed, cut, archived}`. |
| `GET` | `/api/work-items/flow` | Daily work-item flow (#1318): one row per day in the board's timezone — added, closed, backlog, each with its durable split, plus `backlog_before` (the open count the day before the window — the delta's baseline; null at the horizon). `days` defaults to 10; a window reaching past the transition horizon is clamped to it, and the response names the horizon — see [api.md](api.md#the-flow-series-1318). |
| `GET`, `PATCH` | `/api/work-items/:wi_number` | Fetch with inlined comments (same shape as the MCP tool), or update. |
| `GET`, `POST`, `PATCH`, `DELETE` | `/api/areas` | List, create, rename/re-describe, or delete areas (delete refuses while work items are filed under one). Selected by `{project, name}` in the body. |
| `GET`, `POST` | `/api/cards` | List cards (enveloped; filters `status`, `project`, `archived`) or create. |
| `PATCH` | `/api/cards/:node_id` | Update a card. |
| `GET`, `POST` | `/api/nodes/:node_id/comments` | List or add comments on a node of any kind. |
| `PATCH`, `DELETE` | `/api/comments/:id` | Edit or delete a comment. |
| `GET`, `POST` | `/api/links` | List links (enveloped; filters `disposition`, `read`, `archived`) or create. |
| `PATCH`, `DELETE` | `/api/links/:node_id` | Update a link: disposition, read flag, tags and archived in one transaction. `DELETE` hard-deletes an unreferenced capture and refuses (`409`) otherwise — see [disposal semantics](api.md#disposal-semantics-wi-855). |
| `POST` | `/api/relationships` | Create a generalized relationship. |
| `DELETE` | `/api/relationships/:id` | Delete a relationship. |
| `GET` | `/api/nodes/:id` | Kind-agnostic preview of any node by id (powers find-by-ID + the preview panel); 404 if none. |
| `GET` | `/api/nodes/:id/neighbors` | A node's edges: `{items,total,limit,truncated}`, optional `label`/`kind`/`limit` (see [api.md](api.md#relationships)). |
| `GET`, `POST` | `/api/proposals` | List sprint proposals (filters `status`, `project`), or propose one: project + title + summary + covered `work_item_numbers` in a single call. The project is required, and a `work_item_numbers` entry from another project is `invalid_input`. |
| `GET` | `/api/proposals/rollup` | Per-project planning weather for the Planning rail: `proposals` (live), `wi_in_proposal` and `wi_total` (both live + unarchived), plus the project's `status`. Every project, including one with three zeroes. |
| `GET`, `PATCH` | `/api/proposals/:node_id` | Proposal detail (covered work items + comments), or update status/rank/pinned/archived. |
| `GET`, `POST` | `/api/programs` | List programs (`{items, omitted}`, live by default), or create one. A program takes **no** project — it is the cross-project layer, and `span` is derived from its slices. |
| `GET`, `PATCH` | `/api/programs/:node_id` | Program detail — ordered slices with per-slice work-item rollups — or update title/aim/notes/status/rank/pinned/archived. |
| `GET`, `POST` | `/api/schedules` | List schedules (`{items, omitted}`, live by default, soonest-due first; filters `status`, `project`, `due_only`), or create one. |
| `GET`, `PATCH` | `/api/schedules/:node_id` | Schedule detail — due-ness, `preview_title`, and every work item it has materialised — or update template/cadence/anchor/status. |
| `POST` | `/api/schedules/:node_id/materialize` | Turn a due schedule into a work item. `?force=true` brings a not-yet-due one forward; it never lifts the outstanding-item refusal. |
| `GET` | `/api/report-sources` | Every reporting source with its `freshness` and what it `asserts`. Anything not `fresh` asserts `unknown`, never a last known status. |
| `PATCH` | `/api/report-sources/:source` | Declare a source's cadence, grace window, retirement or note. Every field is an override; `null` returns it to derivation. |
| `GET` | `/api/awaiting` | Everything waiting on Ken, oldest ask first, across every node kind. |
| `GET` | `/api/activity` | The **activity log** (WI 2936): what changed in korg, newest first, as `{items, total, limit, offset}`. Filters `action`, `kind`, `project`, `since` (inclusive) and `until` (exclusive), both RFC 3339, plus `limit` (default 100, max 500) and `offset`. Each event names its `target`, the `other` end of an edge, and the covering `proposal` and including `program`, resolved from the edges at read time. Status changes come from the transition log as `status_changed`. See [api.md](api.md#the-activity-log-2936). |
| `PUT` | `/api/nodes/:id/awaiting` | Set or clear the awaiting-Ken marker on any node (`{awaiting, note}`). The UI's one-click clear is this call with `awaiting: false`. |
| `GET` | `/api/search` | Full-text search over every node kind plus every comment. `q` is required; narrow with `kind`, `project`, `scope` (`live` default, `all` for the whole corpus), `archived` (`true\|false\|all`), `limit`, `offset`. Returns the paginated envelope plus `omitted`, `relaxed` (the all-terms query found nothing and this is the any-term fallback) and `parsed` (the tsquery Postgres ran). |
| `GET` | `/api/board` | The whole board in one request: active sprints with progress, the ranked queue, what is blocked and by what, programs with slices, the awaiting lane, per-project depth, newest reports, the status-transition ticker, and every reporting source's freshness. No parameters — see [api.md](api.md#the-board-rollup-970). |
| `GET` | `/api/reports` | List agent reports (filters `source`, `limit`; newest first). |
| `GET` | `/api/reports/:node_id` | One report with its findings and comments. |
| `PUT` | `/api/reports/:node_id/reviewed` | Mark a report reviewed, or put it back (`{reviewed}`). |
| `POST` | `/api/handoffs` | Create a handoff and attach it to the nodes it describes (`has_handoff` edges) in one call. |
| `GET`, `PATCH` | `/api/handoffs/:node_id` | One handoff (Markdown body + the nodes it is attached to), or update title/summary/body/tags/archived. |
| `POST` | `/api/img` | Upload an image (multipart, one file part, ≤32 MB). `?owner=<node_id>` attaches it immediately; omit it for paste-before-save. Returns the attachment metadata, including its `img-<hex>` id and a `url` per variant. |
| `GET`, `DELETE` | `/api/img/:id` | Serve the byte-exact original, or discard the attachment — record **and** blobs. `:id` is the display id (`img-c2a`), case-insensitive. |
| `GET` | `/api/img/:id/:variant` | Serve a generated variant: `thumb` (~400 px) or `agent` (≤1568 px). |
| `POST` | `/api/img/:id/link` | Attach a pending image to its owner (`{owner_node_id}`) — the save step of paste-before-save. Idempotent. |
| `GET` | `/api/img/stats` | Store accounting: count, the pending/linked split, and byte totals as korg believes them. What kmon's growth milestones read. |
| `POST` | `/api/img/sweep` | Run the pending-orphan sweep now. The same work the hourly background task does; exposed so a runbook can force it. |

### Node routes and the locator resolver (WI #1467)

Every node kind korg holds has a page of its own, and the mapping is korg's to
own rather than each consumer's to reconstruct — `crates/korg-core/src/vocab.rs`
holds the table, `every_node_kind_has_a_route` fences it against `NODE_KINDS`,
and `just gen` exports it to the web app as `NODE_ROUTES`.

| Kind | Route |
| --- | --- |
| `workitem` | `/work-items/{wi_number}` |
| `card` | `/cards/{node_id}` |
| `link` | `/reading-list/{node_id}` |
| `sprint_proposal` | `/planning/{node_id}` |
| `report` | `/daily-reports/{node_id}` |
| `handoff` | `/handoffs/{node_id}` |
| `program` | `/programs/{node_id}` |
| `schedule` | `/schedules/{node_id}` |
| `attachment` | `/attachments/{node_id}` |

A work item's `wi_number` **is** its node id (the 0009 identity migration), so
one number builds every row.

`NODE_TITLE_WORDS` sits beside it and is fenced the same way
(`every_node_kind_has_a_title_word`): the word each kind goes by in a browser
tab, so the title reads `korg — WI 1961` or `korg — proposal 1480` rather than
the node's own title (#1966). It is the id you want when a long body has
scrolled the header off screen. The web app reads the generated table rather
than keeping a copy, for the reason the route table is generated at all — a
hand-kept kind map is one korg grows out from under.

**The tab follows the node you are looking at, not the URL** (#1969). A routed
page is only one way to open a node: clicking a Work Items row, a proposal's
title on Planning, or a card on the board opens an in-page surface and changes
no URL. Those name the node too, and the tab returns to plain `korg` when the
surface closes. The rule where they overlap is **the topmost open surface owns
the title** — a slide-over opened over a detail page names the previewed node
and hands the title back on close.

That rule is enforced by two different mechanisms, which is deliberate: routed
pages and in-page panels publish a `<svelte:head>`, while the slide-over assigns
`document.title` directly. `document.title` reads the *first* `<title>` in the
document, so an overlay that published a second one would lose to the page
underneath — and only on pages that already set a title, which is the worst
place for a bug to hide. `detail-titles.spec.ts` holds that line.

**`GET /n/{node_id}`** resolves a node to its page and redirects (307), or 404s
if there is no such node. It is not under `/api` because it answers with a
redirect to a page rather than with JSON. This is the call a consumer holding a
locator cannot make for itself: `korg:1395` and `WI-836` carry an id and no
kind, so nothing outside korg can choose between `/planning/1395` and
`/work-items/1395`.

```
korg:1395               -> /n/1395               -> /planning/1395
WI-836                  -> /n/836                -> /work-items/836
korg:1395#comment-777   -> /n/1395#comment-777   -> /planning/1395#comment-777
```

The fragment needs no server support — fragments are never sent to servers, and
a browser re-applies the original one to a redirect target that carries none.
Every node page mounts the same comments component, so `#comment-<id>` is one
anchor convention across every kind.

Where korg already hands over a node reference it hands over the path too, so a
consumer need not build one: `NodePreview.url` (`GET /api/nodes/:id`) and
`SearchHit.url` (`GET /api/search`). A search hit on a *comment* is the case
worth knowing about — its `kind` is `comment` and its `node_id` is the node the
thread hangs off, whose kind the response never carried, so its `url` is the
only way to reach the comment itself. Both fields are paths, not absolute URLs:
korg answers on several hostnames and the caller already holds the one it asked
on. Both are nullable, and the correct response to `null` is to render nothing.

Example:

```bash
curl -s http://localhost:8090/api/work-items | jq
curl -sI http://localhost:8090/n/1469 | grep -i location   # -> /planning/1469
```

See [api.md](api.md) for the normative contracts: the collection-read
envelope and filters, the two-level read contract, and the relationship label
registry with its direction semantics.

### Response and error contract

Two rules hold across REST and MCP alike (WI #524, #525):

**Mutations validate, acknowledge, and return the entity.** Every create and
update checks that its target exists *and is the right kind*, then returns the
full row a read would return — no bare `{"ok": true}`. Deletes return
`{"deleted": true|false}`, so "nothing to delete" is distinguishable from
"deleted". A missing or wrong-kind target is a 404: `PATCH /api/cards/<id>`
where `<id>` is a work item's node fails and changes nothing, rather than
archiving the work item and reporting success.

**Errors are typed.** Error bodies are
`{"error": "<message>", "code": "<code>"}`, where `code` is stable and
machine-readable; MCP tool errors carry the same pair as
`{"message", "code"}` in an `isError` result.

| `code` | HTTP | Meaning |
| ------ | ---- | ------- |
| `invalid_input` | 400 | A value the caller supplied is not acceptable — unknown status, t-shirt size, `wi_type`, card status, disposition, unparseable date, a blank value where the schema says `minLength: 1` (comment body, link URL), an area outside the work item's project, an unresolvable parent, or a selector that does not resolve (unknown `project`/`project_id`/`area`/`area_id`, or an id *and* a name passed together). |
| `not_found` | 404 | The named or keyed entity does not exist — including single-item reads, which 404 rather than answering `200 null`. |
| `conflict` | 409 | Well-formed but at odds with server-enforced state (frozen past, stale reorder). |
| `internal` | 500 | A genuine server fault. Only this class should ever be retried blindly. |

Blank required text is checked in korg-core too (sprint 020). The `CHECK`
constraints on `comment.body` and `link.url` always rejected it, but the failure
surfaced as an `sqlx` error — so a caller who sent an empty string was told
`internal` and shown the raw constraint violation, i.e. "korg has a problem,
retry", for input that would never be accepted.

Vocabularies are validated in korg-core, so an unknown value comes back as a
400 naming the whole allowed set rather than a 500 carrying raw Postgres text:

- node `kind`: `workitem`, `card`, `link`, `sprint_proposal`, `report`, `handoff`, `program`, `schedule`, `attachment`
- `wi_status`: `open`, `resolved`, `done`, `closed`, `parked`, `cut`
- `wi_type`: `task`, `bug`, `chore`, `feature`, `research`, `tweak`, `brainstorm`, `maintenance`
- `wi_tshirt`: `XS`, `S`, `M`, `L`, `XL`, `Huge`, `Unknown`
- card `status`: `Backlog`, `Research`, `OnDeck`, `Active`, `Done`, `Cut`
- link `disposition`: `Unread`, `Done`, `Revisit`, `Summarized`, `VaultSaved`
- proposal `status`: `proposed`, `active`, `done`, `declined`, `parked`
- program `status`: `queued`, `active`, `holding`, `soaking`, `done`, `parked`
- report `status`: `ok`, `attention`, `problem`
- project `status`: `active`, `archived`
- project `category`: `AI`, `Dashboard`, `EVAL`, `Fun`, `Infrastructure`, `Ops`, `Other`, `Tools`
- schedule `cadence`: `once`, `weekly`, `fortnightly`, `monthly`, `quarterly`, `yearly`
- schedule `anchor_mode`: `completed`, `created`
- schedule `status`: `active`, `paused`, `done`
- schedule substitutions: `YEAR`, `MONTH`, `DAY`, `DATE`, `QUARTER`
- source `freshness`: `fresh`, `stale`, `retired`, `unrated`, `on-demand`
- source `asserts`: `ok`, `attention`, `problem`, `unknown`
- activity `action`: `created`, `edited`, `status_changed`, `comment_added`, `comment_edited`, `comment_deleted`, `related`, `unrelated`, `attached`, `detached`
- tagged day `kind`: `off`, `special`
- tagged range `kind`: `vacation`

## MCP endpoint

The MCP server is mounted inside `korg-api` at `POST /mcp` using rmcp's
Streamable-HTTP transport in **stateless JSON mode** — each POST is an
independent JSON-RPC request/response, so no SSE session needs to be managed.
Host validation is disabled, matching the REST API's no-auth posture on a
trusted network.

Point any MCP client at:

```
http://<host>:8090/mcp
```

The full tool list, by category, is the
[tool catalogue](api.md#tool-catalogue) in api.md — the one place it is written
down, drift-tested against the code.

List the available tools with a raw request:

```bash
curl -s -X POST http://localhost:8090/mcp \
  -H 'content-type: application/json' \
  -H 'accept: application/json, text/event-stream' \
  -H 'mcp-protocol-version: 2025-06-18' \
  -d '{"jsonrpc":"2.0","id":1,"method":"tools/list","params":{}}' | jq
```

### MCP protocol revisions

korg implements `2024-11-05`, `2025-03-26`, `2025-06-18`, `2025-11-25` and
`2026-07-28`. The list lives in `korg_mcp::tools::SUPPORTED_PROTOCOL_VERSIONS`
and is stated explicitly rather than left to rmcp's default, which advertises
every revision the *SDK* knows — a claim about the SDK, not about korg.

`2026-07-28` requires SEP-2549 cache metadata on paginated results. korg
advertises tools only, so `tools/list` is the whole of it: a peer that
negotiated `2026-07-28` gets `ttlMs` (one hour — the catalogue is fixed per
build) and `cacheScope: "public"`, and a peer on an older revision gets neither,
because it is entitled to its own revision's shape.

**This matters more than it looks.** A server that advertises `2026-07-28`
without emitting those fields does not fail loudly — a Claude Code ≥2.1.227
client validates `tools/list`, fails, and registers **zero tools** while the
session stays up with its instructions delivered. kaed lost its whole tool
surface that way (korg:1212). So the supported list, the ceiling and the two
fields are one change; never move one without the others.

A raw probe reads korg's real ceiling from outside — ask for a version it
cannot know and read what comes back:

```bash
curl -s -X POST http://localhost:8090/mcp \
  -H 'content-type: application/json' \
  -H 'accept: application/json, text/event-stream' \
  -H 'mcp-protocol-version: 9999-12-31' \
  -d '{"jsonrpc":"2.0","id":1,"method":"initialize","params":{
        "protocolVersion":"9999-12-31","capabilities":{},
        "clientInfo":{"name":"probe","version":"0"}}}' | jq -r .result.protocolVersion
```

Note that `2026-07-28` uses the inline lifecycle (no session id) and requires
per-request `_meta` plus SEP-2243 headers, so the simple `tools/list` curl above
works only at older revisions. `crates/korg-api/tests/mcp_protocol.rs` drives
the conformant shape and documents it. Because rmcp's own *client* cannot make
such a request, those wire tests are necessary but not sufficient: the real
acceptance gate is a fresh Claude Code session enumerating korg's tools and
completing a call.

## Work-item status lifecycle

Statuses are validated server-side (WI #285): `open`, `resolved`, `done`,
`closed` — anything else is rejected on create/update.

| Status | Set by | Meaning | Default list visibility |
|--------|--------|---------|------------------------|
| `open` | anyone | not started / in progress | visible |
| `resolved` | agent (or Ken) | implemented; may still need a user test or PR | visible |
| `done` | agent (or Ken) | agent satisfied with the implementation | visible |
| `closed` | **Ken only** (or at his direction) | out of sight unless searched for | hidden (filter unchecked) |

Typical flows: `open → resolved → done` (agent lifecycle), `→ closed` when
Ken sweeps; straight `open → done` for small verified agent work.

## Project metadata

Projects carry lifecycle metadata (WI #246): `status` (`active | archived`),
`machines` (which hosts the working copy lives on), `src_path` (where on that
host), `deploy_to` (where it deploys), `category`, `description` and `notes`.
The Work Items rail shows only active projects unless "show all" is checked,
and the ✎ control opens an edit panel (everything editable except the name).
Agents: `update_project` MCP tool / `PATCH /api/projects/:name`.

`status` was four values until WI #828 narrowed it to two. `maintenance` and
`inactive` both held **zero rows** and neither had semantics distinct from
`archived`, and an unused vocabulary value is a standing invitation to invent a
meaning nobody agreed. The status answers one question — *is this a legitimate
target for new work?* — and that has two answers. Since sprint 038 the server
answers it too: creating in, or moving into, an archived project is
`invalid_input` naming the status, rather than a silent mis-file (WI #884). Where `archived` covers both
*superseded* (`kwi`/`kcard` → korg) and *dormant* (`trt-llm-explore`), the
difference lives in the `description` prose, because both filter identically.

**`description` is a routing contract, capped at 160 characters.** One line,
first clause task-shaped ("harness conventions and sprint layout", not "a
repository containing…"), plus a boundary where a sibling project plausibly
claims the same work: "Not X — that's ‹project›." Written for an agent with no
prior context deciding where a work item goes. Longer prose — deploy topology,
build commands, house conventions — goes in **`notes`**, which is unbounded and
returned only by `get_project` and REST, never by the lean `list_projects` or
the instructions roster.

`category` is a **closed vocabulary** (WI #678):
`AI | Dashboard | EVAL | Fun | Infrastructure | Ops | Other | Tools`. `EVAL`
marks harness residue — the `eval` project is where evaluation runs file it, per
[eval-convention.md](eval-convention.md). `Tools` (WI #1505) is the homelab's
own instruments, as distinct from the `Infrastructure` they run on. It was free
text
until migration 0018 and had drifted to `ai`/`AI`/`tooling`/`infra`/`fun`/NULL;
`update_project` now validates it the way every other vocabulary is validated,
and the edit panel offers a select rather than a text box. `null` is still
legal — `create_project` takes only a name, so a project starts uncategorised.

The rail **colors each project by its category**, replacing a hash of the
project name that put 20 of 31 projects within 12 degrees of another. Only
active projects are colored; archived and uncategorised ones render with no
color, which doubles as a signal that a project is not live. A **by category** checkbox groups the rail under category
headings; the default stays alphabetical. Adding a category means one entry in
korg-core's `PROJECT_CATEGORIES` plus its hue in `CATEGORY_HUE`
(`web/src/lib/domain.ts`) — the map is typed over the generated vocabulary, so
the build fails until the hue exists.

**Writes take a project by name or by id** (WI #575): pass either `project`
(the name) or `project_id`, never both — and likewise `area` or `area_id`.
Names are resolved, never created, and an unknown one is a 400 that names
`list_projects` as the remedy. Full rules in
[api.md](api.md#selecting-a-project-or-an-area).

### Reading projects: three tiers, three questions (WI #828)

Routing a work item used to be done from agent memory rather than from korg —
`list_projects` returned every column of every row, so every consumer paid the
widest question regardless of the narrow one it asked.

| Tier | Surface | Question |
|---|---|---|
| 1 | the MCP `instructions` roster | "what projects exist" |
| 2 | `list_projects`, lean default | "does this belong here?" |
| 3 | `get_project(name)` | "tell me everything about this one" |

```
list_projects(status?: "active"|"archived"|"all", detail?: "lean"|"full")
  -> {items, omitted: {archived: N}}
```

Defaults are **active only, lean**: `name`, `description`, and `status` only
when it is not `active`. Roughly a 5× smaller payload than the old shape, and
the saving is the field projection rather than the row filter.

It returns an envelope rather than a bare array — a deliberate exception to the
convention in [api.md](api.md#collection-read-shapes) — because `omitted` is
what stops an agent concluding "there is no such project" from "you did not ask
for archived ones". `detail:"full"` restores every column including `notes` and
the `created`/`updated` timestamps, so a maintenance pass makes one call rather
than one per project.

Those timestamps arrived late (WI #905). The columns have existed since 0001
and migration 0013 has advanced `updated` on every write since #529, but
`ProjectRow` never selected them — so the two reads that promise "every
column" returned ten of twelve, and projects were the last kind whose recency
an agent could not read. They stay out of the lean tier: a timestamp answers
*when*, not *does this belong here?*.

**`list_proposals` joined this shape in WI #852**, for the same reason and with
the same two knobs. Over MCP it defaults to the live queue (`proposed` +
`active` + `parked`, unarchived) and a lean projection without `summary`;
`status:"all"` and `detail:"full"` are the escape hatches, and `omitted` is
`{done, declined, archived}` — `parked` gets no field there because it is live
and nothing hid it. It measured ~46k tokens unfiltered, 71% of it `done` proposals no
caller had ever wanted. `GET /api/proposals` is unchanged — the Planning page
renders those summaries.

**`list_work_items` joined it in WI #861**, with the same two ideas and one more:
the lean projection is now the *only* MCP projection (the full tier is
`get_work_item`), and the row filter is `wi_status`, which defaults to everything
not terminal. `omitted` is `{closed, cut, archived}`. `survey_work_items` was a
deprecated alias for it and was deleted in sprint 038 (WI #871) once its last
caller moved; `GET /api/work-items` still returns full rows, because the Work
Items page searches `content` in the browser.

**The object shape changed underneath both proposals reads in WI #860**:
`summary` is a ≤500-character routing contract (CHECK-enforced by migration
0021, `invalid_input` above it) and the analysis lives in `notes`, unbounded and
returned by `get_proposal`, `detail:"full"` and REST. The migration moved every
over-cap summary verbatim rather than truncating it — see `docs/api.md`.

Tier 1 is rendered from live data at `initialize`, so every new agent session
gets a current roster with no restart: korg is a long-running HTTP server that
can go weeks between deploys, and anything baked at process start goes
arbitrarily stale. It lists **names only** — anything in `instructions` is paid
by 100% of sessions, while descriptions only earn their tokens in a routing
session. It fails open: if the query errors, the instructions ship without a
roster rather than failing `initialize`.

## Comments

Comments are editable (WI #232): ✎ in the UI, `update_comment` MCP tool,
`PATCH /api/comments/:id`. `created` is preserved; `updated` advances.

## Reports

A **report** is one automated agent's writeup for one day: `source` (the
reporter's id, e.g. `kmon`), `report_date`, a `status` of `ok | attention |
problem`, a one-line `summary` for the list view, a markdown `body`, an optional
`model`, an `escalated` flag, and a set of **findings** — work items the run
turned up, linked by the `finding` edge (see the
[label registry](api.md#label-registry)).

`create_report` is an **upsert keyed on `(source, report_date)`**. A re-run the
same day replaces the body *and* the finding set — findings you omit are
unlinked — while keeping the same `node_id`, so comments and any links made to
the report survive the re-run (D-7). The response echoes `findings_linked`:
`wi_number`s that did not resolve are dropped silently, so compare it against
what you asked for.

Reads are symmetric across transports: `list_reports` / `GET /api/reports`
(newest first, summary fields only, optional `source` and `reviewed` filters) and
`get_report` / `GET /api/reports/:node_id` (full body plus the linked finding
work items).

Writing a report is MCP-only by design — there is no `POST /api/reports`.
Reports are written by agents, which speak MCP; the REST side exists so the UI
and `curl` can read them.

**`reviewed`** (#2154) is the exception, and deliberately: it is not part of the
report, it is a record that somebody **acted on** it, so the browser owns the
gesture. `review_report` / `PUT /api/reports/:node_id/reviewed` sets it, every
report row and `board.reports[]` carry it, and `list_reports` filters on it
three ways (omit for both, `false` for what still wants attention, `true` for
the audit view). A same-day re-run of the report **resets it to false**: the
content is new, and a review of the text it replaced does not carry forward.
There is deliberately no report *classification* alongside it — `list_reports`
already filters by `source`, so the source value is the class.

## Data model in brief

Everything is a **node** sharing one surrogate id space, so any kind can link to
any other through a single generalized `relationship` edge:

- **work item** — keeps a stable, user-facing serial `wi_number` (referenced by
  external project docs) that is *not* the primary key column, though since the
  0009 identity migration it holds the **same value** as the node id. Both
  spellings therefore address the same row, and `get_work_item` accepts either
  (#966) — passing both is `invalid_input`, not a guess.
- **card** — kanban card (status, rank, tags).
- **link** — reading-list URL.
- **sprint_proposal** — an agent-planning proposal (title, a ≤500-char `summary`
  routing contract, unbounded `notes` for the analysis, status, drag-orderable
  `rank`, `pinned`); covers work items via the same `relationship` mechanism,
  label `covers`, rather than a dedicated join table. **Single-project** since
  sprint 043: a project is required, and every covered work item is in it —
  cross-project work is bundled by a program, the layer above proposals.

Cross-cutting attributes (project, category, tags, archived, timestamps) live on
`node`. Projects are a unified taxonomy; areas stay project-scoped; tags and
category are shared across kinds.

## Importing existing kwi / kcard data

If you are migrating from the legacy `kwi` and `kcard` tools, see the
[migration guide](migration.md).
