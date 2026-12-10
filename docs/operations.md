# Operations

Running the live korg instance: where it is, how it is deployed, how it is
backed up, and how to look inside it.

This file exists because none of that was written down here. The 2026-07 deep
review's first phase concluded korg had **no database backup** — and was wrong.
Backups had been running nightly since 2026-07-08; the fact simply lived in
another repo's README and a closed work item's comment (F-24). A reviewer, or an
agent, working from this repository had no way to know. So: anything an operator
needs in an emergency is written down here, in the repo, next to the code.

## The deployment

| | |
|---|---|
| Host | `kubsdb` (192.168.1.60) |
| Container | one Docker container named `korg`, network `kubsdb-net`, `--restart unless-stopped` |
| Port | `5674`, published on `127.0.0.1` and `192.168.1.60` (**not** `0.0.0.0` — `tailscale serve` owns the tailnet listener) |
| User-facing URL | `https://kubsdb.encke-wahoo.ts.net:5674/` over Tailscale |
| Database | Postgres in the `postgresql` container on the same host, database `korg` |
| Image | built on kai from committed code, pushed to the homelab docker registry `kubsdb.encke-wahoo.ts.net:5000` as `korg:<short-sha>` + `korg:latest`, pulled by kubsdb (korg #1011) |
| Run config | [`deploy/docker-compose.yml`](../deploy/docker-compose.yml), copied to `/datastore/korg/docker-compose.yml` at deploy time — the one declaration of network, ports, restart policy and env file |
| Credential | korg authenticates as the **non-superuser role `korg`**. The password reaches the container as `KORG_DB_PASSWORD` from `/etc/khomelab/secrets.env`, the per-host file k-homelab renders from the age store entry `kubsdb-korg-db-password` (korg #2547). korg holds no copy of its own: `/datastore/korg/korg.env` has held no secret since sprint 080, and the credential-free `DATABASE_URL` is in the compose file. See [Cold start](#cold-start) |

One process serves the web UI, the REST API and the MCP endpoint. Deploying is
therefore all-or-nothing — there is no way to ship a UI change without shipping
the API.

The deploy procedure itself lives in the `deploy-kubsdb` skill
(`.claude/skills/deploy-kubsdb/SKILL.md`), which is the executable version of
this section. It refuses to build from a dirty working tree and stamps every
image with the commit it was built from, so `docker inspect` on a running
container answers "what is actually deployed" (D-9).

### What is running right now

```bash
ssh kubsdb 'docker inspect korg --format "{{index .Config.Labels \"org.opencontainers.image.revision\"}}"'
```

That label is the git SHA the image was built from. An image built before this
convention landed has no label, which is itself an answer: it predates sprint
018.

### Logs

```bash
ssh kubsdb 'docker logs --tail 200 korg'
```

`KORG_LOG` sets the `tracing` filter (default `info`); `KORG_LOG=korg_api=debug`
turns on per-request detail. Changing it means recreating the container, so
prefer it for an investigation rather than as a standing setting.

### Rollback

Every build deployed since sprint 048 is a named tag in the registry, which is
where rollback targets come from:

```bash
curl -s https://kubsdb.encke-wahoo.ts.net:5000/v2/korg/tags/list

ssh kubsdb bash -s <<'EOF'
  cd /datastore/korg
  export KORG_IMAGE=kubsdb.encke-wahoo.ts.net:5000/korg:<short-sha>
  docker compose pull && docker compose up -d
EOF
```

The override is not sticky: the next deploy's plain `docker compose up -d`
returns to `latest`. Images predating the cutover are not in the registry but
survive in kubsdb's local store under their unqualified `korg:<short-sha>`
names (`ssh kubsdb 'docker images korg'`), and work as `KORG_IMAGE` values too.

Rollback is image-only: it does **not** undo a schema migration, and korg's
migrations run automatically at startup. Rolling back across a migration
boundary needs a restore (below), not a re-tag.

Not every migration is such a boundary, and it is worth knowing which before
you need to know it. A migration that only **changes data in existing columns**
can be rolled back across with a plain re-tag, because the old image reads the
same schema — 0018 (project categories) is one of these. A migration that
changes the **schema** cannot — 0017 (handoff) is one of those, and crossing it
backwards needs the dump restore. Each migration's header says which it is.

**0019 (`cn_path` → `src_path`) is a schema boundary**, and the cheapest kind:
an old image selects `cn_path` and fails against the renamed column, but the
reversal is two statements rather than a restore, because no data was destroyed.

```sql
ALTER TABLE project RENAME COLUMN src_path TO cn_path;
ALTER TABLE project DROP CONSTRAINT project_src_path_canonical;
```

Worth stating explicitly, because "schema boundary" and "needs a dump restore"
are not the same claim — 0017 needs the restore, 0019 does not. A rename that
loses nothing is reversible by renaming back; what makes it a boundary is only
that the rollback is not *automatic*.

**0020 (project `notes` + the capped `description`) is milder still.** Adding a
nullable column breaks nothing in the dangerous direction — an old image ignores
`notes`. What an old image *would* show is the six projects whose over-length
`description` moved into `notes`, rendered blank. Nothing is lost; some prose is
temporarily invisible.

```sql
UPDATE project SET description = notes, notes = NULL
 WHERE description IS NULL AND notes IS NOT NULL;
ALTER TABLE project DROP CONSTRAINT project_description_routing_line;
```

**0021 (proposal `notes` + the capped `summary`) is 0020's shape at larger
scale**: a nullable column plus a data move, so an old image ignores `notes` and
nothing breaks in the dangerous direction. What it *would* show is the 96
proposals whose summary is now its first paragraph plus a ` […]` marker — the
analysis is intact in `notes`, just not where a pre-036 image looks.

```sql
UPDATE sprint_proposal SET summary = notes, notes = NULL WHERE notes IS NOT NULL;
ALTER TABLE sprint_proposal DROP CONSTRAINT sprint_proposal_summary_routing_line;
```

That reversal restores the pre-036 corpus exactly, which is the point — but note
it also discards any routing contract written *after* the deploy (036's D-4 data
pass re-authors the live queue by hand). Rolling back across 0021 is therefore
cheap for history and lossy for whatever was authored since; take a dump first if
the pass has already run.

**0022 (single-project proposals) is a data move plus a CHECK.** The four
proposals it re-files (599, 601, 602 → their real projects; 747 → kprojects) are
plain column values an old image reads happily, so that half is not a boundary
at all. The constraint is: an image built before sprint 043 has no
project-required check of its own, so a `propose_sprint` with no project reaches
the database and comes back as a raw constraint violation in a 500 rather than
the `invalid_input` the current core returns.

```sql
ALTER TABLE node DROP CONSTRAINT node_sprint_proposal_has_project;
```

The re-filings are not reversed by that, and should not be — they corrected
mis-files. Undoing one is a hand-written `UPDATE node SET project_id = …`; the
sprint record (`sprints/043-single-project-proposals.md`) names all four.

0020 also narrows `PROJECT_STATUSES` to `active | archived`, converting
`maintenance` → `active` and `inactive` → `archived` on the way. That conversion
is **not** decoration: it was added after a rehearsal against a nightly dump
failed the migration's own postcondition with `off_vocab=3`. Production happened
to be clean at deploy time because the last three `inactive` rows had just been
archived by hand — but any database restored from a dump predating that would
have failed the migration and crash-looped the container at startup. If you ever
restore an old dump and roll forward, this is why it now just works.

**0031 (`parked` on proposals and programs) is a schema boundary that breaks
*writes*, not reads** — a shape none of the ones above has, and the reason it is
worth a paragraph. It converts `sprint_proposal.status` from the
`sprint_proposal_status` enum to `TEXT` + a CHECK. An older image keeps reading
correctly, because every read site already casts `status::text` and a cast off
`text` is a no-op; but its single write site casts *to* `::sprint_proposal_status`,
and 0031 drops the type. So a plain re-tag across this boundary looks healthy
until the first proposal status change, which then fails as `internal`.

Reversing it means recreating the type before the old image runs, and — first —
moving every `parked` row off `parked`, because the enum has no such value. Where
each row should go is **not derivable**: a proposal parked out of `proposed` and
one parked out of `active` are indistinguishable afterwards. The `transition`
rows (0026) are the record; reverse from those rather than picking a default.
0031's header carries the statement order.

The program half of the same migration is an ordinary CHECK widen — 0030's
shape, reversible by moving parked rows off the value and re-adding the old
constraint.

## Cold start

Everything above assumes a running container and a populated `/datastore/korg/`.
After a kubsdb rebuild there is neither, and three things must exist before
`docker compose up -d` can work:

| | |
|---|---|
| the `korg` **role** | `pg_dump` of a database carries no `CREATE ROLE` — roles are cluster-level, and only `pg_dumpall --roles-only` would carry them. Restoring last night's dump therefore does **not** recreate the role korg authenticates as, and every `GRANT`/`ALTER … OWNER` in the dump fails without it. |
| the `korg` **database** | Created empty; korg applies its migrations at startup. If you are restoring a dump, create it here and restore *before* starting the container. |
| `/datastore/korg/korg.env` | Mode 0600, holding `KORG_TIMEZONE` and nothing else. Needed because korg-core rejects a missing IANA zone at startup rather than guessing one. |
| `/etc/khomelab/secrets.env` | Must carry `KORG_DB_PASSWORD`, or the container starts and cannot authenticate. **Not korg's to write** — render it from kubs0 with `bin/apply kubsdb khomelab-secrets` (korg #2547). |
| `/datastore/korg/images` | The image-attachment store (sprint 056), bind-mounted to `/data/images` in the container. Docker creates it root-owned on first `up` if missing, which works — the image declares no `USER`. Nothing else needs doing, and on a host that lost `/datastore` there is nothing to restore into it yet (see Backups). |

[`deploy/cold-start.sh`](../deploy/cold-start.sh) does the first three,
idempotently. It reads the password out of k-homelab's age store to set it on
the `korg` role — but since korg #2547 it **writes the value nowhere**, and the
fourth row is k-homelab's to render, not korg's. Both take the same age-store
entry, so they cannot disagree.

```bash
ssh kubsdb 'mkdir -p /datastore/korg'
scp deploy/docker-compose.yml deploy/cold-start.sh kubsdb:/datastore/korg/

# The password travels over the pipe and nowhere else: not argv (visible in
# `ps`), not the environment (visible in /proc), not a file, not shell history.
ssh kubs0 'cd ~/k-homelab && bin/secret get kubsdb-korg-db-password' \
  | ssh kubsdb 'bash /datastore/korg/cold-start.sh'

# The per-host secrets file — korg reads KORG_DB_PASSWORD from it and will not
# authenticate without it.
ssh kubs0 'cd ~/k-homelab && bin/apply kubsdb khomelab-secrets'

ssh kubsdb 'cd /datastore/korg && docker compose pull && docker compose up -d'
```

`docker compose` reads `/etc/khomelab/secrets.env` **on the host**, as the user
running it, so that user must be in the `khomelab` group (`ken` is). One who is
not gets `env file /etc/khomelab/secrets.env not found` — a permission error
phrased as a missing one.

The `pull` is what makes this work on a host with no korg image at all. Before
sprint 048 the image reached kubsdb only as a `docker load` from a kai build,
so a rebuilt host silently needed a *fourth* thing this section never listed —
someone to run a deploy first. Pulling a registry-qualified image closes that:
cold start now needs only the registry, and the registry's blobs are restored
by k-homelab's own DR before korg's.

That is also the new dependency to know about. korg's deploy needs the
`registry` container up on kubsdb and tailscaled serving `:5000`; a kubsdb loss
that takes out `/datastore` takes out both korg and the registry, so k-homelab
restores the package store first. The blobs live in `/datastore/packages` and
are mirrored to the NAS nightly with the rest of it.

The k-homelab checkout lives on **kubs0**, which is why the first half of that
pipeline runs there. `bin/secret` decrypts with the local machine's own SSH key
— there is no passphrase to supply.

The script prints two truncated sha256 fingerprints and never the value, which is
enough to confirm the deployed credential matches the store without putting the
password in your scrollback or an agent transcript:

```bash
ssh kubs0 "cd ~/k-homelab && bin/secret get kubsdb-korg-db-password" \
  | tr -d '\n' | sha256sum | cut -c1-12
```

It also **logs in as the role** before reporting success. That check is doing
real work only because it connects through the `postgresql` container's network
name rather than loopback: kubsdb's `pg_hba.conf` trusts `127.0.0.1/32`
unconditionally, so a loopback check would succeed against any password at all.
Storing a credential and having a working one are different claims — the homelab
paid for that lesson once already.

**If the store has no value** — a genuinely fresh cluster, or a lost store —
generate one, run `cold-start.sh` with it, and write it back with `bin/secret set
kubsdb-korg-db-password` in the same sitting. A store that silently disagrees
with the cluster is worse than an empty one: it looks like a working backstop
and is not.

### What cold start does not do

It does not restore data. On a rebuilt host that lost `/datastore`, run it to put
the role and database in place, restore the newest dump from
`/gratch/backups/korg/` per [Restore](#restore), and *then* start the container
— korg's migrations will happily establish a schema against an empty database,
which is not what you want immediately before overwriting it.

The cluster-level half of this also belongs to k-homelab, because kubsdb's DR
runbook does: see that repo's `dr/kubsdb.md` step 8, and k-homelab #1005.

## Backups

**korg's database is backed up nightly.** It is not optional and it is not
something you need to set up — it already runs.

| | |
|---|---|
| What | `pg_dump --clean --if-exists` of the whole `korg` database |
| Where | `/gratch/backups/korg/korg-<YYYYMMDD>-<HHMMSS>.sql.gz` on kubsdb — `/gratch` is NAS-backed, so the dumps **survive the loss of kubsdb itself** |
| When | `korg-backup.timer`, `OnCalendar=*-*-* 03:17`, `RandomizedDelaySec=10m`, `Persistent=true` (a missed run fires at next boot) |
| Retention | 14 days, pruned by `find -mtime +14 -delete` |
| Script | `/usr/local/bin/korg-backup.sh` on kubsdb |
| Managed by | k-homelab's `korg-backup` recipe — that repo is the source of truth for the unit files; this section describes what they do |

The script refuses to keep a bad dump: it writes to a `.partial`, verifies the
gzip stream, and rejects anything under 10 KB before renaming it into place. So
a file present in `/gratch/backups/korg/` is a file that passed those checks —
absence, not corruption, is the failure mode to watch for.

**The dump is not all of korg's state.** Sprint 056 added image attachments
(#582/#1119): the metadata is in Postgres like everything else, but the *bytes*
live on kubsdb's local SSD at `/datastore/korg/images`, bind-mounted into the
container. They have their own nightly copy:

| | |
|---|---|
| What | `rsync -rlt` of `/datastore/korg/images/` — additive: a blob deleted from the store stays in the copy |
| Where | `/gratch/backups/korg/images/` on kubsdb (NAS-backed, like the dumps); the last sync's time is in `/gratch/backups/korg/.images-last-sync` |
| When | `korg-images-sync.timer`, `OnCalendar=*-*-* 03:47`, after the dump |
| Script | `/usr/local/bin/korg-images-sync.sh` on kubsdb — refuses to run if `/gratch` is not mounted, rather than "backing up" to local disk |
| Managed by | k-homelab (Images program slice 3, #1122) |

The November 2026 drill restored it byte-identical (below). The dump and the
image copy are taken half an hour apart and are not one snapshot:

- A restore from a dump reproduces every attachment *row* and every
  `has_attachment` edge. A blob uploaded after the night's sync has a row in a
  later dump and no bytes anywhere if the SSD is then lost, and korg serves a
  404 saying exactly that (`recorded but its bytes are missing from the store`)
  rather than a 500.
- `GET /api/img/stats` reports `total_bytes` as korg *believes* it — summed from
  recorded sizes. Comparing it against `du -sb /datastore/korg/images` is how you
  find the gap in either direction: bytes-without-rows are stranded blobs,
  rows-without-bytes are a store that did not come back.

### Is the backup current?

```bash
ssh kubsdb 'ls -la /gratch/backups/korg/ | tail -3; cat /gratch/backups/korg/.images-last-sync
            systemctl list-timers korg-backup.timer korg-images-sync.timer'
```

The newest dump should be from last night and should be *larger* than its
predecessors — the database only grows. A shrinking dump is worth stopping to
understand.

Check this **before** a deploy, not after. A deploy applies pending schema
migrations automatically, and the only thing that makes a bad migration
survivable is a dump from before it ran. The deploy skill's preflight does this
check for exactly that reason.

### Restore

Dumps are gzipped plain SQL taken with `--clean --if-exists`, so restoring over
an existing (including a broken) database works without dropping it first:

```bash
# Into the live database — destructive, and the last resort.
ssh kubsdb bash -s <<'EOF'
  gunzip -c /gratch/backups/korg/korg-20260723-032356.sql.gz \
    | docker exec -i postgresql psql -U postgres -d korg
EOF
```

Stop the `korg` container first (`docker stop korg`) so nothing writes during
the restore, and start it after. Note this is `psql`, not `pg_restore` — the
dumps are plain SQL, not custom-format archives, and reaching for `pg_restore`
on one produces a confusing error at the worst possible moment.

A restore rewinds the database but **not** `/datastore/korg/images`, which is
outside Postgres entirely. If the store itself was lost, copy it back from
`/gratch/backups/korg/images/` first (`rsync -rlt` the other way, with korg
stopped). Rolling back to a dump from before some uploads
leaves their blobs on disk with no rows pointing at them — harmless, invisible,
and reconcilable by comparing `GET /api/img/stats` against `du` on the store.
The reverse (rows without bytes) is the one worth noticing, and it renders as a
404 naming the problem rather than a broken image with no explanation.

Restoring into a **scratch** database is the same command with a different
target, and is what you almost always want first:

```bash
ssh kubsdb bash -s <<'EOF'
  docker exec postgresql createdb -U postgres korg_scratch
  gunzip -c /gratch/backups/korg/korg-20260723-032356.sql.gz \
    | docker exec -i postgresql psql -U postgres -d korg_scratch
  docker exec postgresql psql -U postgres -d korg_scratch -tAc \
    'select kind, count(*) from node group by kind order by kind'
EOF
```

### Restore drills

A backup nobody has restored is a hypothesis. The last verified restore was
2026-11-13 (k-homelab WI 4587, comment 4623), part of the quarterly homelab
drill: the night's dump into `korg_scratch` matched live table for table and
row for row, and the image copy came back with 0 differences against the store,
every attachment row finding its blob by sha256. The previous one was
2026-07-08 (WI #234). The homelab drill is korg schedule 1110, next due
2027-02-13. Worth repeating roughly quarterly, and worth repeating after any
change to the schema's shape — the drill costs a few minutes and is the only
thing that converts "we have dumps" into "we can recover".

## Querying the live database

Reads against production are legitimate and sometimes necessary — sprint 014's
relationship-orientation migration could only be designed correctly because the
live edge corpus was queried first, which is how 27 legacy `covers` edges
joining two *work items* were found. They invalidated the migration's stated
premise. No amount of reading the code would have surfaced them.

```bash
ssh kubsdb "docker exec postgresql psql -U korg -d korg -tAc \
  'select kind, count(*) from node group by kind order by kind'"
```

Two things that cost real time to discover, both worth knowing before you need
them:

- The Postgres container is named **`postgresql`**, not `korg-pg`. (`korg-pg` is
  a dead container on `kai`, left over from before the move.)
- **kubsdb's login shell is fish.** A bare `ssh kubsdb '…'` runs under fish,
  which mis-parses `$()`, `$$`-quoted SQL and `{{…}}`. Pipe anything non-trivial
  through `ssh kubsdb bash -s <<'EOF'` instead.

`-tAc` gives tuples-only, unaligned output, which is what you want when piping
into `sort`/`awk`/`jq`. Use the `korg` role for reads; `postgres` is the
superuser the backup and restore paths use.

**These are read paths.** Writes go through the REST or MCP API so that
validation, the vocabulary checks and the `updated` triggers all apply — a
direct `UPDATE` bypasses every invariant korg-core enforces, including the ones
recent sprints added specifically to stop silent wrong writes.

### Rehearsing a data migration

Any migration that touches existing rows should be rehearsed against a restored
dump before it goes near production. Sprint 014 did this and it is worth
promoting from a sprint note to a standing recipe:

1. Restore last night's dump into a scratch database (above).
2. Baseline the shape you expect to change — per-kind node counts, per-label
   edge counts, whatever the migration claims to touch.
3. Run the migration against the scratch database.
4. Diff the same counts. The interesting number is the one you did not predict.

Step 4 is the point. Sprint 014's rehearsal is what turned "orient the `covers`
edges" from a one-line assumption into a migration that asserts its own
postcondition and refuses to apply if it cannot reach it.

## Health and verification

`GET /api/health` is a liveness check: it proves the process is up and answering.
It does **not** prove the deploy did what you wanted — a container running last
week's image passes it happily.

`scripts/post-deploy-check.sh` is the real check. It exercises the read paths on
both transports, does an idempotent write, and diffs per-kind row counts **and
schema state** against a baseline captured before the deploy:

```bash
# Before deploying:
bash scripts/post-deploy-check.sh --baseline /tmp/korg-baseline.json

# After:
bash scripts/post-deploy-check.sh --compare /tmp/korg-baseline.json
```

The counts diff matters more than it sounds like it should. During the sprint 015
deploy it explained a +1 discrepancy that would otherwise have looked like a new
archived-rows filter dropping data; the real cause was a work item created in the
UI mid-build. Without a baseline, that is a scary unexplained number at the exact
moment you are deciding whether to roll back.

**A count is only a corpus count if nothing truncated it** (korg #1101). Three of
the seven come from bare-array reads, which have no `total` to ask for, so their
count is the array length. `/api/proposals` and `/api/projects` take no limit at
all and are honest by construction; `/api/reports` pages, defaulting to 30, and
had therefore been reporting exactly 30 for some time — a number that cannot
fall cannot detect the loss the whole compare exists for. The script now asks for
an explicit ceiling **and fails if the answer came back at it**, which is the
half that matters: asking for a big number fixes today, and the assertion is what
stops the fix from silently rotting the day the corpus outgrows it. If you see
`FAIL: the report count hit the page ceiling`, nothing is broken in production —
raise `ARRAY_CEILING`, or give that read a `total` envelope and retire it.

That is the second `post-deploy-check.sh` defect of the same family in two
sprints — #1086 was a route removed under the script's feet, #1101 a default
limit it sat below until it didn't. The shape is always: the script asserts
something about a surface, the surface moved, and nothing told anyone. Prefer a
self-check inside the script over another line in this document — a note only
helps the person who thinks to read it, and #1086's note lives under *removals*,
which is why it could not have caught #1101.

The **schema section** (WI #584) covers what no row count can see. korg applies
migrations automatically at container start, so a deploy can move schema state
while every REST total stays identical — sprint 020 shipped a migration whose
entire contract was to leave the node id sequence alone, and verifying that meant
psql over SSH by hand. The check now records the migration count and max version,
`node` min/max/count, and the `node_id_seq` state, reporting every change and
**failing** on the two that are never benign: a migration count that dropped (the
running image is older than the schema it is talking to) or a rewound sequence
(the next insert collides with an id already in use).

It reads that over SSH, so it needs the DB host — `KORG_DB_SSH`, default
`kubsdb`. Set it empty to skip the section; it also skips itself, with a note and
no failure, when the host is unreachable, so the script still runs against a
local instance. A baseline captured without schema access compares counts only
and says so.

Beyond that, verify what the *sprint* changed — that is per-sprint work no fixed
script can do for you (`sprint-ship` Phase 7).

### When a sprint removes a surface

**Sweep `scripts/` too.** Sprint 050 removed `/api/topics` and inventoried
crates, web and docs — but not `scripts/`, so `post-deploy-check.sh` kept curling
the dead route under `set -euo pipefail` and the stock script failed against
every post-050 build. That deploy ran from a hand-patched copy, and the fix
landed a sprint later as korg #1086.

One line in this checklist rather than a `docs_drift`-style fence: there is a
single call site, and a test that parses shell to find retired routes would cost
more than it protects. The pattern to look for is any script that asserts a
surface exists — a count, a curl, a grep of `tools/list`.

A baseline JSON captured before the removal still carries the retired key; the
compare loop iterates the *after* snapshot's keys, so an absent key is simply not
compared rather than reported as a loss.

## korg-pulse — the dashboard feed

`bin/korg-pulse` publishes korg's board numbers as `kdash:korg:pulse`. That is
the record behind the korg half of kpidash's korg + klams card (WI 4611,
sprint 100). The contract is kdashdata's (CD-28), pinned in `pulse/vendor/`.

- **It reads korg; it is not korg.** It calls two public REST reads,
  `/api/board` and `/api/work-items/flow?days=30`, and writes with `kdash-pub`.
  The korg service has no Redis dependency and the image does not carry the
  publisher.
- **Every number is copied.** `open` and the 30-day `history` are the flow's
  `backlog` column. The lane counts and `by_project` are the board's `awaiting`,
  `active`, `queue` (the `proposed` rows only) and `depth[].wi_total`. The
  history is reconstructed by korg from its transition log on every run, so the
  publisher stores nothing between runs.
- **A torn read is refused, not published.** If the per-project counts add up
  to more than the backlog (a write landed between the two reads), it re-reads
  once, then exits 1 and leaves the previous record to go stale.
- **Where it runs: kai**, as the systemd user timer
  `systemd/korg-pulse.{service,timer}`, every 5 minutes, declaring
  `expected_refresh_s: 300`. Keep the timer and `DEFAULT_REFRESH_S` in step.
  kai and not kubsdb, because kubsdb has no `kdash-pub`. kai has it, with
  central's auth from `/etc/khomelab/secrets.env`. k-homelab installs the units
  from this checkout through its `repo-user-timer` recipe.
- **By hand:** `just pulse-dry` prints the record live korg would produce.
  `bin/korg-pulse` publishes it once. `kdash-pub get kdash:korg:pulse` reads
  back what is live. `KORG_URL` (or `--korg`) points it at another korg.

## korg-calendar — the calendar feed

`bin/korg-calendar` publishes Ken's tagged days, merged with the US federal
holidays, and his tagged ranges as `kdash:calendar`: the record behind
kpidash's time and calendar card (WI 4664, sprint 101; ranges WI 5241, sprint
105). The contract is kdashdata's (CD-30 and its `ranges` addendum), pinned in
`calfeed/vendor/` at kdashdata `45d5cbe`.

- **The list lives in korg.** Table `tagged_day` (migration 0039), written by
  the MCP tools `add_tagged_day` and `remove_tagged_day` and read by
  `list_tagged_days` and `GET /api/tagged-days`. A tag is a day `off` or a
  named `special` day; `yearly` repeats a birthday every year from its own
  date on. Ken's own days are data and are never written into this repo.
- **Ranges live beside them.** Table `tagged_range` (migration 0040), written
  by `add_tagged_range` and `remove_tagged_range` and read by
  `list_tagged_ranges` and `GET /api/tagged-ranges`. A range is an inclusive
  `start`..`end` of kind `vacation` with an optional label; the card draws it
  as one continuous border. It marks nothing `off`. The record's `ranges`
  holds every range that overlaps the window, with its true dates even where
  they fall outside it, sorted by start, at most 16. If korg is too old to
  serve `/api/tagged-ranges` (the deploy gap — a 404, or the web shell, which
  korg's SPA fallback serves with a 200 for an unknown `/api/*` path), the
  publisher logs it and publishes no ranges rather than failing.
- **Holidays are computed, never stored.** `calfeed/us_holidays.py` derives
  the eleven federal holidays for any year, plus a `<Name> (observed)` entry
  on the Friday or Monday when a fixed-date one falls on a weekend. A holiday
  is `off: false` unless Ken also tagged that date off.
- **One entry per date.** A date's day off, holidays and special days fold
  into one entry. A special day's stored `short` wins over a holiday's. The
  window runs from the first of the current month to 92 days ahead, at most 64
  entries, all in America/Los_Angeles dates.
- **Hourly, and on change.** The kai user timer
  `systemd/korg-calendar.{service,timer}` fires every minute. The script reads
  the live record back and writes only when the window, the days or the ranges differ, or
  when the live one is nearly an hour old (`expected_refresh_s: 3600`). korg
  runs on kubsdb and cannot poke kai, so this is how a new tag shows within a
  minute. A quiet minute writes and logs nothing.
- **By hand:** `just calendar-dry` prints the record live korg would produce.
  `bin/korg-calendar` publishes if needed, and `bin/korg-calendar --force`
  publishes regardless. `kdash-pub get kdash:calendar` reads back what is live.
- **Ahead of the calendar:** `bin/korg-calendar --dry-run --today YYYY-MM-DD`
  builds the record as if it were that date (noon, Los Angeles), so a window
  rollover can be checked before it happens. `--today` is refused without
  `--dry-run`: a future-dated record is never published.

## Destructive operations

`korg-migrate --reset` runs `TRUNCATE node, project, area … CASCADE`. Read that
literally: it destroys **every** node kind — work items, cards, links, sprint
proposals, reports, handoffs, programs and schedules — not merely the entities
the legacy import creates. The import it belongs to is one-shot and long finished, so
a `--reset` against the live database is almost certainly a mistake.

It refuses to run without `KORG_RESET_CONFIRM=yes` and prints the per-kind
inventory it is about to destroy first. See [migration.md](migration.md).
