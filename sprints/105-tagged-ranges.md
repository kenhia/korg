# 105 — tagged ranges: storage, MCP add/list/remove, REST read, publisher emits `ranges`

Proposal korg:5244, slice 2 of program korg:5246 (the vacation border on
Ken's calendar card). It covers WI 5241. The contract is kdashdata's
`kdash:calendar` `ranges` addendum (CD-30), shipped by slice 1 at kdashdata
`32f674a` and vendored here from `45d5cbe` (sprint 035, which scrubbed personal
dates from it and changed no field) (handoff korg:5249, overseer carry-forward comment 5442). This sprint
ran as a karc leg on kai (`korg-ae2b05`), under oversight.

## Premise check

- **WI 5241 holds.** korg had no range storage, tool or REST read, and
  `calfeed/korg_calendar.py` emitted no `ranges`. Slice 1 has landed: kdashdata
  `origin/main` carries `32f674a`, whose schema defines
  `ranges: [{start, end, kind, label?}]` with `kind` the closed enum
  `vacation`, `label` 1..31 and never null, at most 16, sorted by start, and
  every range overlapping `[from, to]`. Those are the field names used here,
  per the carry-forward comment, not the WI's text.

## Decisions

- **A new table, `tagged_range` (migration 0040), not more rows in
  `tagged_day`.** A range has two dates and no `yearly`. Its kinds are not a
  day's kinds, and the feed carries it in a different field. Folding it in
  would need a nullable end date, a CHECK tying that column to one kind and
  forbidding it on the other two, and a list read whose rows mean two things.
  Columns are `start_day`/`end_day` because `END` is reserved in SQL; the wire
  names are the contract's `start`/`end`. CHECKs mirror the contract (kind
  `vacation`, label 1..31, `start_day <= end_day`), so a stored range is never
  one the reader skips. Overlap is allowed, as the contract allows it. The
  16-range cap is the publisher's, because it caps one window, not what korg
  remembers.
- **Three MCP tools, one call each, shaped like the tagged-day trio.**
  `add_tagged_range` returns `conflict` for a duplicate and names the id. An
  `end` before `start` is `invalid_input`. `remove_tagged_range` takes an
  `id`, or a `date` that removes every range covering it, optionally narrowed
  by `kind`. Removing nothing is `not_found`. The descriptions tell an agent
  that "a vacation from the 28th to the 3rd" is one range and not a run of
  day-offs, and that a range marks nothing off. The tagged-day tool
  descriptions and the server instructions' calendar paragraph point at
  ranges too. Vocabulary `TAGGED_RANGE_KINDS` (`vacation`) is new, and so is
  the catalogue category "Tagged ranges".
- **REST: its own route, `GET /api/tagged-ranges`, not a field on
  `/api/tagged-days`.** That route is a published bare array. Wrapping it to
  carry ranges would break its shape for every reader that already holds it,
  and a second route costs the publisher one more request a minute.
- **The publisher** reads both routes. It emits `ranges` on every record,
  `[]` when there are none, carrying every range that overlaps `[from, to]`
  with true dates, sorted by start, at most 16. `label` is omitted when
  absent. A range added or removed is a change, so it publishes within a
  minute. A live record from before ranges existed has no key, which compares
  equal to `[]`, so it is not rewritten early. **A korg without
  `/api/tagged-ranges` publishes no ranges and logs to stderr.** The
  publisher runs from kai's checkout, and korg runs from kubsdb's image, so
  for the minutes between `git pull` and the deploy the route can be missing.
  "Missing" was first coded as a 404. A live `--dry-run` against the
  pre-deploy image showed otherwise: korg's SPA fallback answers an unknown
  `/api/*` path with `index.html` and a **200**, and `json.load` crashed on
  it. An HTML content type now counts as missing too. Any other error, and
  any other non-JSON body, still fails the run.
- **`--today YYYY-MM-DD`, only with `--dry-run`.** It sets `ts` to noon Los
  Angeles on that date, so `ts` and the window agree. That matters to the
  overseer's chained check, which passes the record to kpidash's
  `render_calendar live`. Without `--dry-run` it is refused, so a
  future-dated record can never be published.
- **korg-gate: no change of policy.** The fence forces a ruling on every new
  tool. `list_tagged_ranges` goes to `READ_TOOLS`, as every `list_*` must.
  `add_tagged_range` and `remove_tagged_range` go to `REFUSED_TOOLS`, the
  default for an unruled write. Ken's 2026-11-27 yes (WI 4676) named the
  day tools. Whether it extends to ranges is a GP-17 call, raised to the
  overseer rather than taken here. The gate's tool count is 39 (28 reads and
  11 writes).
- **Re-vendored** `kdash-calendar.schema.json` and `jsonschema_mini.py` from
  kdashdata `45d5cbe` (overseer comment 5451), not `32f674a`, whose schema
  text named a person's real dates; the validator gained `minItems`. The suite now also asserts
  that every `x-counterexamples` record fails the validator, so the range
  counterexamples bite here as well.

## What shipped

- `crates/korg-core/migrations/0040_tagged_range.sql`,
  `crates/korg-core/src/repo/tagged_ranges.rs`, and `TAGGED_RANGE_KINDS` plus
  its schema helpers.
- MCP `list_tagged_ranges`, `add_tagged_range` and `remove_tagged_range`
  (63 tools), and REST `GET /api/tagged-ranges`.
- `calfeed/korg_calendar.py`: `ranges`, `read_ranges` and `--today`.
- Tests: `crates/korg-core/tests/sprint105.rs` (the store),
  dispatch/read-shape fixtures, the gate fence, and calfeed's `Ranges`,
  `ReadRanges` and the `--today` cases. Two mutations were checked by hand:
  dropping the overlap filter fails 4 calfeed tests, and dropping the
  range-change comparison fails 1.
- Docs: api.md catalogue and shapes, usage.md REST row and vocabulary,
  gate.md, operations.md's calendar section, and the README tool count.

## Not in this slice

A web UI. Duet access, per the gate decision above. Any change to tagged
days themselves. Seeding Ken's range, which is the overseer's job after the
ship.

## Repaired in passing

- **An unknown `/api/*` path answered 200 with the web shell.** korg's SPA
  fallback (WI 284) caught every unmatched path, `/api/` included, so a REST
  client asking for a route this image lacks got `index.html` and a 200. The
  publisher's live dry run against the pre-deploy image hit exactly that. No
  client route lives under `/api/`, so `spa_fallback` now answers `/api/` and
  `/api/*rest` with a 404 and korg's JSON error envelope (`code: not_found`),
  ahead of the shell. Deep links elsewhere still get the shell with a 200.
  Proven by `spa_tests::deep_links_serve_shell_with_200`, extended, in
  `just check`. The publisher keeps its HTML check for the one deploy where
  the old image is still answering.

## Filed

- **WI 5264**, a decision: kai's `korg-calendar` timer runs whatever kai's
  korg checkout holds, so during this sprint it ran the half-built publisher
  against production and failed 10 consecutive minutes, 20:09–20:19 PST,
  writing nothing. Choosing between a lock-aware skip, an installed copy
  (k-homelab's contract) and accepting it is a ruling, not a repair.

## Deployed

2026-12-09 20:42 PST (2026-12-10 04:42 UTC), by `deploy-kubsdb` from merged main
`a05e06c` (PR #115). The image is `kubsdb.encke-wahoo.ts.net:5000/korg:a05e06cfb2c9`
plus `latest`, and the running revision label matches the build. The rollback
target is `korg:8c013c3583bf` (sprint 104), which is in the registry. Rolling
back leaves `tagged_range` in place, harmless to the older image.

Verified live, everything from kai:
- `post-deploy-check.sh --compare` passed with no count going down.
  `_sqlx_migrations` max is 40, and `tagged_range` exists and is empty.
- `GET /api/tagged-ranges` returns `[]` (200, application/json).
  `GET /api/no-such-route` returns 404 `{"code":"not_found",…}`. `/plan`
  still returns 200 (the shell).
- Deployed `/mcp` `tools/list` returns 63 tools, the three range tools
  among them. `list_tagged_ranges`, `add_tagged_range` and
  `remove_tagged_range` each worked in one call.
- Round trip with a made-up range (2026-12-28..2027-01-06, label
  "korg 105 test"):
  - Added at 04:42:53 UTC. The kai timer published it at 04:43:04 (`changed
    … ranges=1`), and `kdash-pub get kdash:calendar` showed it.
  - Removed at 04:43:13. The live `ranges` was `[]` by 04:44:13.
  - A second remove returns `not_found`. No test range is left.
- The `--today` trigger: with that range present,
  `bin/korg-calendar --dry-run --today 2027-01-01` printed from=2027-01-01,
  to=2027-04-03, ts=1798833600, and the range with start 2026-12-28. It
  validated against the vendored schema with no errors.
- Ken's own range was not seeded; that is the overseer's step.
