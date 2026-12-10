//! MCP tool implementations backed by `korg-core`.
//!
//! Exposes work items, cards, reading-list links, generalized relationships,
//! proposals, programs, reports and handoffs to AI agents over MCP.
//!
//! Every tool's input schema is **derived** from the struct its handler
//! deserializes (WI #540). There are no hand-written `json!` schema literals
//! left: [`tool`] and [`tool2`] take the argument types as type parameters and
//! ask `schemars` for the schema, so a field added to a shared struct in
//! `korg-core::ops` reaches `tools/list` with zero hand-edits. The enum lists
//! inside those schemas come from `korg_core::vocab`, which is why the
//! `survey_work_items` archived-default lie and the drifted vocabularies the
//! review found (F-22) cannot recur.

use korg_core::error::{ErrorClass, ErrorCode};
use korg_core::ops;
use korg_core::repo::{
    self, CardPatch, HandoffPatch, LinkPatch, NewCard, NewHandoff, NewLink, NewProgram,
    NewProposal, NewReport, NewSchedule, NewTaggedDay, NewTaggedRange, NewWorkItem, ProgramPatch,
    ProjectPatch, ProposalPatch, RemoveTaggedDay, RemoveTaggedRange, ReportSourcePatch,
    SchedulePatch, WorkItemPatch,
};
use rmcp::handler::server::ServerHandler;
use rmcp::model::{
    CacheScope, CallToolRequestParams, CallToolResponse, CallToolResult, ContentBlock, ErrorData,
    Implementation, InitializeRequestParams, InitializeResult, JsonObject, ListToolsResult,
    PaginatedRequestParams, ProtocolVersion, ServerCapabilities, ServerInfo, Tool,
};
use rmcp::service::{RequestContext, RoleServer};
use schemars::JsonSchema;
use serde::Serialize;
use serde_json::{json, Value};
use sqlx::PgPool;
use std::borrow::Cow;

/// The MCP revisions korg-mcp actually implements (sprint 058, korg:1215).
///
/// Spelled out rather than left to rmcp's default of
/// [`ProtocolVersion::KNOWN_VERSIONS`], because that default is a claim about
/// the **SDK**, and serving it makes korg assert things about itself that only
/// the SDK knows. That is not a hypothetical: it is exactly how kaed broke
/// (korg:1212) — an rmcp that knew `2026-07-28` made kaed advertise it, a
/// Claude Code ≥2.1.227 client took the echo at its word, validated
/// `tools/list` against that revision's schema, and dropped **all** tools while
/// the session stayed up. korg escaped only because its rmcp topped out at
/// `2025-11-25`; the 1.8 → 3.1 bump in this sprint armed the same trap, which
/// is why the list and the cache metadata below had to land together.
pub const SUPPORTED_PROTOCOL_VERSIONS: &[ProtocolVersion] = &[
    ProtocolVersion::V_2024_11_05,
    ProtocolVersion::V_2025_03_26,
    ProtocolVersion::V_2025_06_18,
    ProtocolVersion::V_2025_11_25,
    ProtocolVersion::V_2026_07_28,
];

/// What korg answers when a client asks for a revision korg does not know —
/// its ceiling, and the thing a raw probe reads to learn korg's real revision.
///
/// Pinned to a korg constant rather than inherited from `ProtocolVersion::
/// LATEST` (kaed 015 D-3). `LATEST` moving underneath a server is the mechanism
/// by which this whole bug class arrives: through a dependency bump, with no
/// code change for anyone to review. Raising korg's ceiling should be an edit
/// to this line and the list above, made deliberately.
pub const FALLBACK_PROTOCOL_VERSION: ProtocolVersion = ProtocolVersion::V_2026_07_28;

/// How long a client may treat korg's tool catalogue as fresh (SEP-2549).
///
/// The catalogue is a compile-time constant — [`tools()`] builds the same list
/// on every call — so it cannot go stale while the process lives, and an hour
/// is an honest under-claim bounded by how often korg is redeployed.
pub const TOOLS_CACHE_TTL_MS: u64 = 3_600_000;

/// Whether a peer at `version` is owed the SEP-2549 cache metadata.
///
/// korg serves a newer revision than several of its clients ask for, so it owns
/// the translation in both directions: a `2025-11-25` peer is entitled to
/// `2025-11-25`'s shape, and rmcp only strips the neighbouring `resultType`
/// field for legacy peers — cache metadata is korg's to gate.
fn emits_cache_metadata(version: Option<&ProtocolVersion>) -> bool {
    version.is_some_and(|v| v.as_str() >= ProtocolVersion::V_2026_07_28.as_str())
}

#[derive(Clone)]
pub struct KorgServer {
    pub pool: PgPool,
    /// The IANA timezone day-bucketed reads (`work_item_flow`) compute in —
    /// `KORG_TIMEZONE`, threaded in by whoever mounts the server, because this
    /// surface deliberately holds no config handle of its own.
    pub timezone: String,
}

impl KorgServer {
    pub fn new(pool: PgPool, timezone: impl Into<String>) -> Self {
        Self {
            pool,
            timezone: timezone.into(),
        }
    }
}

// --- schema derivation ------------------------------------------------------

/// `schemars`'s JSON Schema for `T`, normalized into the object rmcp wants.
///
/// Normalization drops the artefacts of *how* the schema was produced —
/// `$schema`, the struct's Rust name as `title`, and the struct's doc comment
/// as a root `description` (the tool's own description carries that) — and
/// pins `additionalProperties: false`, which korg's tool surface has always
/// advertised. `required` is sorted so the output is byte-stable across
/// compilers.
fn schema_of<T: JsonSchema>() -> JsonObject {
    let mut schema = match serde_json::to_value(schemars::schema_for!(T)) {
        Ok(Value::Object(m)) => m,
        other => panic!(
            "schema for {} is not an object: {other:?}",
            type_name::<T>()
        ),
    };
    for artefact in ["$schema", "title", "description"] {
        schema.remove(artefact);
    }
    schema.insert("type".into(), json!("object"));
    schema.insert("additionalProperties".into(), json!(false));
    let properties = schema.entry("properties").or_insert_with(|| json!({}));
    if let Value::Object(properties) = properties {
        for field in properties.values_mut() {
            tidy_default(field);
        }
    }
    if let Some(Value::Array(required)) = schema.get_mut("required") {
        required.sort_by(|a, b| a.as_str().cmp(&b.as_str()));
    }
    schema
}

/// Two corrections to the `default` `schemars` reads off `#[serde(default)]`.
///
/// `Option<T>` fields default to `null`, which says nothing an omittable field
/// doesn't already say — drop it, and let the `schema_with` builder's own
/// default (page limits, for instance) stand. `Decimal` fields default to the
/// *string* `"0"` because that is how `rust_decimal` serializes, but the wire
/// type is a JSON number and the schema must advertise one.
fn tidy_default(field: &mut Value) {
    let Some(field) = field.as_object_mut() else {
        return;
    };
    if field.get("default").is_some_and(Value::is_null) {
        field.remove("default");
    }
    if field.get("type") == Some(&json!("number")) {
        if let Some(numeric) = field
            .get("default")
            .and_then(Value::as_str)
            .and_then(|s| s.parse::<f64>().ok())
        {
            // A whole number stays whole: `0`, not `0.0`.
            let numeric = if numeric.fract() == 0.0 && numeric.abs() < i64::MAX as f64 {
                json!(numeric as i64)
            } else {
                json!(numeric)
            };
            field.insert("default".into(), numeric);
        }
    }
}

fn type_name<T>() -> &'static str {
    std::any::type_name::<T>()
}

/// Merge an id selector's schema into an operation body's schema.
///
/// MCP carries the target id in the same flat argument object as the body,
/// while REST carries it in the path — so the MCP schema is the union of the
/// two derived schemas rather than a third hand-written shape.
fn merge(mut sel: JsonObject, body: JsonObject) -> JsonObject {
    let props = merged_map(sel.remove("properties"), body.get("properties").cloned());
    let mut required = merged_list(sel.remove("required"), body.get("required").cloned());
    required.sort_by(|a, b| a.as_str().cmp(&b.as_str()));

    let mut out = sel;
    out.insert("properties".into(), Value::Object(props));
    if required.is_empty() {
        out.remove("required");
    } else {
        out.insert("required".into(), Value::Array(required));
    }
    out
}

fn merged_map(a: Option<Value>, b: Option<Value>) -> serde_json::Map<String, Value> {
    let mut out = serde_json::Map::new();
    for src in [a, b].into_iter().flatten() {
        if let Value::Object(m) = src {
            out.extend(m);
        }
    }
    out
}

fn merged_list(a: Option<Value>, b: Option<Value>) -> Vec<Value> {
    let mut out = Vec::new();
    for src in [a, b].into_iter().flatten() {
        if let Value::Array(items) = src {
            for item in items {
                if !out.contains(&item) {
                    out.push(item);
                }
            }
        }
    }
    out
}

/// A tool whose whole argument object is `A`.
fn tool<A: JsonSchema>(name: &'static str, desc: &'static str) -> Tool {
    Tool::new(name, desc, schema_of::<A>())
}

/// A tool that takes an id selector `S` plus an operation body `B` — the two
/// halves the handler deserializes from the same object.
fn tool2<S: JsonSchema, B: JsonSchema>(name: &'static str, desc: &'static str) -> Tool {
    Tool::new(name, desc, merge(schema_of::<S>(), schema_of::<B>()))
}

// (There was a `NoArgs` marker here for tools taking no arguments at all.
// `list_projects` was its last user until #828 gave it `status` and `detail`,
// so every tool now derives its schema from a real argument struct.)

// --- tool descriptors -------------------------------------------------------

pub fn tools() -> Vec<Tool> {
    vec![
        tool::<NewWorkItem>("create_work_item", "Create a work item. Returns the created row (including node_id and the serial wi_number, which are the same number since the 0009 identity migration). Two SOAK fields (korg #2153) travel on this item and matter only for extended tests: `check_after` (a `YYYY-MM-DD` date -- the earliest the item's evidence can be judged) and `invalidated_if` (free text -- what state, if it changes, VOIDS the test). Both are null on ordinary work and both are REQUIRED before a program may `soaks` this item. Write `invalidated_if` as a condition somebody could check, not a hope: \"invalidated if kai's baseline is regenerated before the 09-10 nightly\" is the shape, and it is the whole difference between a soak that is watched and one that quietly rots."),
        tool::<ops::ListWorkItems>("list_work_items", "The work-item list: lean rows (wi_number, node_id, project, title, wi_type, wi_status, wi_tshirt, comment_count, has_details, has_handoff, proposal_node_id, updated -- no content/details), ordered by wi_number, as {items, total, limit, offset, omitted}. `omitted` is {closed, cut, archived} -- the rows the defaults hid, so a narrowed list can never be mistaken for the whole corpus. `updated` is when the item last changed (korg #1411): the staleness signal a sweep needs without one get_work_item per row -- wi_number already proxies creation age, this is the last-touched half. Defaults: everything not terminal (`open`, `resolved`, `done`, `parked`) and unarchived. Pass wi_status:\"all\" (or one status, including \"closed\" or \"cut\") for the rest, `project` (name) to scope to one project. There is no detail flag: reading one item in full is get_work_item, which also inlines its comments and edges."),
        tool::<ops::NodeId>("get_item", "Fetch ANY node by node_id WITHOUT knowing its kind -- the read for when you are holding a bare id and would otherwise guess. Returns {kind, item}, where `kind` is one of the nine node kinds and `item` is EXACTLY the payload that kind's typed read returns (get_item on a work item returns get_work_item's body, on a program get_program's, and so on). `kind` travels with the payload because you came here not knowing it; do not sniff it from which fields are present. isError `not_found` ONLY when the id names no node at all -- which, unlike a typed read's not_found, is unambiguous, because every kind was tried. PREFER THE TYPED READ WHEN YOU KNOW THE KIND: get_work_item, get_proposal, get_program and the rest document what you expected, so a wrong id fails where the mistake is instead of quietly returning a different kind of thing. This tool exists for the other case, and that case is real: a session burned get_work_item then get_proposal before get_program answered for node 2440, with both failures indistinguishable from a bad id."),
        tool::<ops::WorkItemSelector>("get_work_item", "Fetch a single work item by `wi_number` OR `node_id` -- for a work item they are the SAME number (the 0009 identity migration), so pass whichever you are holding; passing both is invalid_input rather than a guess. isError with code `not_found` if there is none. Comments are inlined (up to 10; `comments_truncated:true` + `comment_count` signal a longer thread — fetch the whole thread with list_comments, which returns every comment in one unpaginated array). Comments often hold the real payload (resolution rationale, decisions), so prefer this over list_work_items when you need the full state of one item. The `related` block inlines the item's edges (covers, depends_on, has_handoff, ...), each with `rel_id`, `direction`, `directed` and the edge's provenance -- `origin` and `created`, exactly as `neighbors` serves them."),
        tool2::<ops::WiNumber, WorkItemPatch>("update_work_item", "Partially update a work item by its wi_number; returns the updated row (isError with code `not_found` if the wi_number does not exist). Only the fields you pass are changed. Status lifecycle: open -> resolved (implemented; may still need a user test or PR) -> done (agent satisfied; terminal but visible in default lists) -> closed (reserved for Ken; hidden from list_work_items unless you pass wi_status \"closed\" or \"all\" -- do not set unless directed). `cut` (korg #4366) is closed's twin and equally reserved for Ken -- set it only when he directs: mechanically identical (terminal, hidden by default, counted in its own `omitted.cut`, never blocks a dependent), different reason. `closed` = finished and accepted; `cut` = decided not to do (superseded, not worth it, no longer wanted). `parked` is off that line entirely (korg #810): deferred indefinitely, still visible in the default list because the point is keeping it in view, and never finished -- a dependency on a parked item stays an unmet blocker. For nullable fields (project_id, details, sprint, area_id, parent, category, check_after, invalidated_if) pass null to clear or omit to leave unchanged. `check_after` (a `YYYY-MM-DD` date -- the earliest an item's evidence can be judged) and `invalidated_if` (free text -- what state, if it changes, VOIDS the test) are the SOAK fields (korg #2153): null on ordinary work, both REQUIRED before a program may `soaks` this item, and independently clearable, because a soak whose window moves has not stopped being invalidated by the same condition. Moving projects (project_id) clears an area that no longer belongs to the target project unless you pass a valid area_id in the same call."),
        tool::<ops::WorkItemFlow>("work_item_flow", "korg's one time-series read (#1318): daily work-item flow, one row per day in the board's timezone, oldest first, ending today -- {day, added, closed, backlog, added_durable, closed_durable} per row, plus {backlog_before, horizon, timezone, durable_after_days, generated} on the envelope. `added` counts creations, from node.created (complete for every item; creating writes no transition row, so a log-derived added would be silently zero). `closed` counts moves into a terminal status (`closed` or `cut` -- it means left the backlog; a move between the two does not count), from the transition log. `backlog` is the open (non-terminal, unarchived) count at that day's end, reconstructed from the log -- today's value equals list_work_items' `total`. The `*_durable` split is where the signal is: an item is durable once it lived (or has so far lived) more than `durable_after_days` days; everything faster is sprint-internal churn, which is 3 of every 4 closes, so the raw added/closed pair reads ~1:1 forever and says nothing about the backlog. Note `added_durable` is structurally zero for the newest `durable_after_days` days -- durability is only knowable in retrospect, so at the 10-day default a summed `added_durable` covers only the OLDEST part of the window while a summed `closed_durable` covers all of it; printing the two side by side without saying so compares unlike figures. `backlog_before` is the open count at the end of the day BEFORE `days[0]` -- the window's baseline, and the one number the series cannot supply, because every row's `backlog` is that day's END. Take the window delta as `days.last().backlog - backlog_before`, NOT as `days.last().backlog - days[0].backlog`: the latter measures one day less than the `added`/`closed` sums do and is off by the first day's own net. It is null when the window starts at `horizon` (no prior day the log can answer) -- null, never 0, since a 0 is a real backlog level. `days` defaults to 10. A window reaching past `horizon` (where the transition log begins; it was deliberately not backfilled) is CLAMPED: the series starts at the horizon and is simply shorter than asked -- days the log cannot answer are absent, never zero-filled, because a zero that means 'no data' renders exactly like 'nothing closed'. Take the series length from the response, not from the default you passed."),
        tool::<NewCard>("create_card", "Create a kanban card. Returns the created card row."),
        tool2::<ops::NodeId, CardPatch>("update_card", "Partially update a kanban card by its node_id; returns the updated card (isError with code `not_found` if that node is missing or is not a card). Projects are addressed by `project_id` here and over REST alike (get ids from list_projects) -- REST used to take a project *name* and silently create it. Only the fields you pass are changed (move status/rank, edit title/description, archive, reassign project). For nullable fields (project_id, category) pass null to clear or omit to leave unchanged."),
        tool::<ops::ListCards>("list_cards", "List cards as {items, total, limit, offset}, ordered by status, then rank, then node_id. Each row includes `comment_count`. Archived cards are EXCLUDED by default."),
        tool::<ops::NodeId>("list_comments", "List the comments on a node -- ANY kind, not just work items and cards -- oldest first. Since sprint 055 every kind's UI surface renders them, so a proposal's, program's or report's thread is here too. Unpaginated: this is the whole thread, which is what get_work_item's inlined-comment cap points you at. Each comment carries `origin` (korg #1879) -- the writer's own self-reported label, unverified, and NULL on anything written before provenance existed or by a writer that sent none. Read it as a hint about who wrote a comment, never as proof."),
        tool2::<ops::NodeId, ops::CommentBody>("add_comment", "Add a comment to a node of any kind. Returns the created comment; isError with code `not_found` if the node does not exist. Optionally pass `origin` -- self-reported provenance (korg #1879), the same convention `relate` carries: send your skill name, so a reader of the thread can tell an overseer's clearance from a leg's note. It is recorded, NOT verified -- korg is no-auth HTTP on the fleet, so this is an audit aid and never a control. Absent stores NULL, which honestly means unknown rather than anonymous."),
        tool::<ops::Id>("delete_comment", "Delete a comment by its id. Returns {deleted: bool} — false means there was no such comment."),
        tool2::<ops::Id, ops::CommentBody>("update_comment", "Edit a comment's body by its id (from list_comments). `created` is preserved; `updated` advances. `origin` (korg #1879) is re-stamped only if you send one -- an editor that identifies itself takes the stamp, because it wrote the body that is now there; an edit that sends nothing leaves the existing origin alone rather than clearing it."),
        tool::<NewLink>("create_link", "Capture a reading-list URL. Returns the created link row."),
        tool::<ops::ListLinks>("list_links", "List reading-list links as {items, total, limit, offset}, ordered by node_id. Archived links are EXCLUDED by default. Each row carries `created` and `updated`, so capture recency is readable without a second call."),
        tool2::<ops::NodeId, LinkPatch>("update_link", "Update a reading-list link in ONE transaction: disposition, read flag, tags, archived -- any combination. This is how an agent records what it decided about a captured URL (migration 0004's intended workflow), and `archived` is its lifecycle end: the disposal list_links has always excluded by default. Returns the updated link; isError `not_found` if the node is missing or is not a link; an invalid disposition changes nothing."),
        tool::<ops::NodeId>("delete_link", "Hard-delete a captured URL -- the disposal for a link that was never real (a probe, a mistyped capture). For a link that WAS real, archive it with update_link instead; delete is irreversible. REFUSES with `conflict` if the link has any relationship edge or comment, naming what points at it -- anything referenced has a history, and resolving that reference is your decision, not the database's. Returns {deleted: bool} -- false means there was no such link."),
        tool::<MarkLinkReadArgs>("mark_link_read", "DEPRECATED -- use update_link, which does this plus disposition and tags in one transaction. Marks a reading-list link read or unread; returns the updated link."),
        tool::<ops::Relate>("relate", "Create a relationship edge between any two nodes. The label reads left-to-right. The vocabulary is CLOSED -- these labels and no others: `covers` (proposal -> work item), `includes` (program -> proposal), `finding` (report -> work item), `depends_on` (dependent -> dependency), `materializes` (schedule -> work item: a schedule's generation history, normally written by materialize_schedule -- `last_wi_id` points only at the newest, the edges are the record of every one), `has_handoff` (node -> handoff; normally written by create_handoff, but relate attaches an existing handoff to another node), `has_attachment` (node -> attachment: what makes an uploaded image BELONG to something -- an attachment with no such edge is `pending` and the sweeper deletes it 24h after upload, so writing this edge rescues an image and unrelating one lets it go), and `soaks` (program -> work item: the program's terminal array of EXTENDED TESTS -- the work whose acceptance only the passage of days can satisfy, korg #2152) are DIRECTED -- orientation is meaningful, and the reverse is a distinct edge (A depends_on B plus B depends_on A is a cycle, not a duplicate). `related-to` (the two nodes are related) and `collides-with` (same contract / fold on landing -- the kfdc curator's mined collisions, korg #1002) are UNDIRECTED -- orientation is stored but meaningless, so read them symmetrically. An unregistered label is invalid_input naming the registry and the near-miss. Endpoint kinds are validated wherever the registry pins them: `covers`, `includes`, `finding`, `materializes` and `soaks` pin BOTH ends, `has_handoff` pins its right end (it must be a handoff) and `has_attachment` its right end (an attachment); `covers` additionally requires BOTH ENDS IN THE SAME PROJECT -- a proposal bundles work from one project, and cross-project work belongs to a program, the layer above proposals (korg #968). `includes` is the layer where cross-project work is legal, so it has NO same-project rule; `depends_on` across projects likewise stays legal and is the normal case, and `soaks` has none either (a program has no project at all). `soaks` carries TWO REFUSALS of its own, both invalid_input naming the cause. (1) The work item must already have `check_after` AND `invalidated_if` set -- set them with update_work_item first; this is what keeps a soak's invalidation condition from being the part everybody skips. (2) The work item must NOT still be covered by a LIVE proposal (`proposed`/`active`/`parked`) -- extracting a test out of a slice is `unrelate` the covers edge, THEN `relate` soaks, two calls on purpose, because one of them un-claims a proposal's work and that must never happen as a side effect. Exact duplicates dedup, and relating the reverse of an undirected edge returns the existing one. Optionally pass `rank` -- the position of the right endpoint within the left one, which is how a program's slices are ordered; re-relating an existing edge WITH a rank moves it in place and keeps its provenance, and re-relating without one leaves the position alone (so reordering never needs unrelate + relate). Optionally pass `origin` -- self-reported provenance (e.g. your skill name); it is recorded, not verified. Both endpoints must exist (isError `not_found`) and must differ (isError `invalid_input` -- self-edges are rejected)."),
        tool2::<ops::NodeId, ops::Neighbors>("neighbors", "List the nodes linked to a node (any kind), with labels. Returns {items, total, limit, truncated}. Each item has `rel_id` (pass to `unrelate`), `direction` (\"out\" = the queried node is the edge's left, so the label reads queried->neighbor; \"in\" = the reverse) and `directed` -- when `directed` is false the label is registry-undirected (e.g. related-to) and you MUST treat the edge as symmetric, ignoring `direction`. Each item also carries the edge's provenance: `origin` (self-reported, unverified -- e.g. \"kfdc-curator\" vs \"web\", how a curated edge stays distinguishable from a human one) and `created` (insert time); both null on an edge that predates provenance, and `origin` null when the writer sent none. Filter server-side with `label` and/or `kind` instead of pulling every edge: e.g. label=\"covers\", kind=\"workitem\" for a proposal's work items. Ordering is neighbor node_id then rel_id."),
        tool::<ops::Id>("unrelate", "Remove a relationship edge by its id (the `rel_id` from `neighbors`, or the id returned by `relate`). Returns {deleted: bool} — false means there was no such edge."),
        tool::<NewProposal>("propose_sprint", "Propose a sprint: bundle a title + summary with the work items it covers, in one call. `project` (or `project_id`) is REQUIRED, and every covered work item must be in it -- a proposal is a single-project bundle, so one from another project is invalid_input naming both projects, not a silent drop. Cross-project work is bundled by a program, the layer above proposals (korg #968). `summary` is a routing contract capped at 500 characters -- what the bundle is, why now, roughly how big -- and the analysis goes in `notes`, which is unbounded; an over-long summary is invalid_input, not a truncation. Returns the created proposal plus `covered` -- which of the given wi_numbers actually resolved. Numbers that do not resolve are dropped, so compare `covered` against your request."),
        tool::<NewReport>("create_report", "Create or replace the daily report for (source, report_date). Same-day re-runs REPLACE both the content and the finding set -- findings you omit are unlinked -- but keep the node_id (links/comments survive). `findings_linked` echoes the wi_numbers that resolved; numbers that do not resolve are dropped, so compare it against your request."),
        tool::<ops::ListReports>("list_reports", "List daily reports, newest first (summary fields only). Pass `source` to filter -- there is no report `class`, because the SOURCE value is the class (a soak scan files under `kfo-soak`). Pass `reviewed` to filter on whether somebody has acted on the report (korg #2154): omit for both (the default, so nothing an existing caller sees changes), `false` for what still wants attention, `true` for the audit view. Every row carries `reviewed`."),
        tool::<ops::NodeId>("get_report", "Fetch one report by node_id: full body plus linked finding work items, and `reviewed` -- whether somebody has acted on it (korg #2154). isError with code `not_found` if there is none."),
        tool::<ops::ReviewReport>("review_report", "Mark a report reviewed, or put it back (korg #2154). Returns the updated report; isError `not_found` if that node is not a report. ONE field, deliberately: rewriting a report's CONTENT is create_report, which upserts on (source, report_date) and replaces the finding edges with it. Mark it when you have ACTED on what it says -- done the ops action, filed the work item, judged the soak -- not when you have merely read it; the flag is what lets an operations pane stop showing a report without anyone closing or deleting it. A same-day re-run of the report RESETS this to false, because the content is new and a review of the text it replaced does not carry forward."),
        tool::<ops::ListProposals>("list_proposals", "The sprint queue: parked last, then pinned first, then rank, then node_id (a stable order -- equal ranks no longer shuffle between calls). Returns {items, omitted} -- NOT a bare array; `omitted` counts the rows the defaults hid ({done, declined, archived}), so a narrowed queue can never be mistaken for the whole corpus. Defaults: live proposals only (`proposed` + `active` + `parked`), unarchived, and the lean projection -- node_id, title, status, project, rank, pinned, covered_count, comment_count, no `summary`. Pass status:\"all\" (or one status) for the rest, detail:\"full\" for every column including `summary` and `notes`. `parked` (korg #1534) is DEFERRED INDEFINITELY, not declined and not hidden: korg keeps it in the default read on purpose and sorts it below the line -- there is no `omitted` field for it, because nothing was hidden. It is the answer for work blocked with no end date, where `declined` would say the opposite (a decision not to do it). Filter it out yourself if your surface wants only what can be started now. Reading one proposal is get_proposal, which also gives you the work items it covers."),
        tool::<ops::NodeId>("get_proposal", "Fetch one sprint proposal by node_id with everything needed to start it: the proposal fields (including `notes`, the full analysis the 500-character `summary` cannot hold), `covered` (the work items it covers -- wi_number, node_id, title, wi_status, wi_tshirt, project, comment_count -- ordered by wi_number), and inlined comments (up to 10, with `comments_truncated`). Its other edges (everything but `covers`) are inlined as `related`, each carrying the edge's provenance (`origin`, `created`) as `neighbors` serves it. This replaces the old list_proposals + neighbors + list_work_items dance. isError with code `not_found` if there is none."),
        tool2::<ops::NodeId, ProposalPatch>("update_proposal", "Partially update a sprint proposal by its node_id; returns the updated proposal (isError with code `not_found` if that node is missing or is not a proposal). Only the fields you pass are changed. Use this for status transitions (proposed -> active -> done/declined), reordering (rank), pinning, or archiving. `parked` (korg #1534) is off that line entirely: a sideways move from either live status meaning deferred until some condition fires, still live, still blocking anything that depends on it, and still visible -- sorted below the line rather than hidden. Un-parking is NOT reversible by korg: the status a row was parked out of is not recoverable from the row, so you must name the status to return it to. `summary` is capped at 500 characters (invalid_input above that) -- long-form analysis belongs in `notes`, which is unbounded; pass null to clear it."),
        tool::<NewProgram>("create_program", "Create a program -- the CROSS-project layer (korg #968). A program bundles sprint PROPOSALS, ordered, and is the sanctioned home for work that spans repos; a proposal itself is strictly single-project. It takes NO project: passing `project`/`project_id` is invalid_input, because a program filed under one repo rebuilds exactly the mis-routing that rule cured. Its `span` -- which repos it touches -- is DERIVED from the projects of the proposals it includes, so it cannot go stale when you add a slice. `slices` are proposal node_ids IN ORDER (first = slice 1), written as ranked `includes` edges; an id that is not a proposal is refused outright rather than dropped, because a program's slice list is its plan. `aim` is the routing contract capped at 500 characters -- analysis goes in `notes`, which is unbounded."),
        tool::<ops::NodeId>("get_program", "Fetch one program by node_id with the whole rollup, so a consumer NEVER crawls program -> proposals -> work items: the program fields, `span` (its derived projects), and `slices` -- the included proposals in program order, each with node_id, title, status, project, its position `rank`, `covered_count`, and one work-item count per status (open/resolved/done/closed/parked/cut -- they sum to `covered_count`). It also carries `soaks` (korg #2152) -- the program's terminal array of EXTENDED TESTS in rank order, each {node_id, wi_number, title, project, wi_status, check_after, invalidated_if, rank}. That is the whole content of a `soaking` program: by the time one may enter that state every slice is terminal, so the soaks are the only part left to render or judge. `check_after` is `YYYY-MM-DD`, the earliest the evidence can be judged; `invalidated_if` says what voids the test, and a scan should check it FIRST, before asking whether the date has arrived. Empty for the great majority of programs. Also carries inlined comments and the `related` block, where a `has_handoff` edge surfaces -- a program is precisely the kind that accrues one, and it is required context. (`includes` and `soaks` edges are NOT repeated in `related`; they are `slices` and `soaks`.) isError with code `not_found` if there is none."),
        tool::<ops::ListPrograms>("list_programs", "List programs, parked last, then pinned first then rank then node_id. Returns {items, omitted} -- NOT a bare array; `omitted` is {done, archived}, the rows the defaults hid. Defaults: live programs only (`queued` + `active` + `holding` + `soaking` + `parked`), unarchived. Pass status:\"all\" (or one status) for the rest. There is no detail flag and no project filter: a program has no project of its own (its `span` is derived and is on every row), and with a 500-character `aim` the full row is already the lean one. Four of the six statuses exist because \"active\" alone would lie in several directions. `queued` (korg #1424) means NO slice has started -- a program is born there, and korg promotes it the moment any slice does, so you may read it as a fact about the slices rather than reconstructing one. `holding` means started but nothing currently in flight -- it is the state a program spends most of its life in, and it is deliberately not collapsed into `active`. `soaking` (korg #2151) means all slice work is DONE and acceptance is waiting on extended tests that only the passage of time can satisfy -- read it as \"finished, on a clock\", and get its `soaks` array from get_program. It is LIVE and stays in every default read on purpose: a soaking program is precisely the one somebody must still act on, and moving it to a calmer panel is the consumer's job, never korg's. `parked` (korg #1535) is the one status that is NOT on the lifecycle: it means dormant with no end date, and unlike `queued` it is DECLARED rather than derived -- korg never sets or clears it, nothing promotes a parked program, and a parked program may legitimately hold `active` slices. Read it as the operator overriding what the slices imply. It stays in the default list, sorted below the line."),
        tool2::<ops::NodeId, ProgramPatch>("update_program", "Partially update a program by its node_id; returns the updated program (isError `not_found` if that node is missing or is not a program). Only the fields you pass change: title, aim, notes, status (active -> holding -> soaking -> done, plus `parked` off that line -- dormant with no end date, declared by you and never by korg, and un-parking requires naming the status to return to because korg will not guess it), rank, pinned, archived, tags. Entering `soaking` (korg #2151) is korg's ONE transition rule on a program, because unlike every other status it asserts something about the slices: it is invalid_input unless EVERY slice is terminal (`done`/`declined`) AND the program has at least one `soaks` edge to an unfinished work item. Leaving it is unconstrained in all three useful directions -- `done` is the explicit close, `holding` is a failed soak, and `active` is the new slice that fixes it (korg makes that last one itself, lifting a soaking program the moment a slice starts, exactly as it lifts a `queued` one). `aim` is capped at 500 characters. Slice membership and ORDER are not here -- use relate/unrelate with the `includes` label, passing `rank` to position a slice."),
        tool2::<ops::NodeId, ops::SetAwaiting>("set_awaiting", "Mark a node -- ANY kind: work item, proposal, program, card -- as awaiting Ken, or clear that marker. This is how an agent says \"this moves only when Ken acts\": a decision, an ops action no agent can perform, a review. Pass awaiting:true with a `note` saying what is being asked; pass awaiting:false to clear it, which you SHOULD do yourself once you have the answer rather than leaving an answered ask in the lane. Re-marking a node that is already awaiting KEEPS the original timestamp and only updates the note -- the age of an ask is what makes the lane useful, so it is not restarted. The marker is a real column, not a tag: tags are written wholesale and an unrelated tag edit would silently clear it. Clearing also happens automatically when Ken himself acts (a work item reaching `closed` or `cut`, a proposal reaching `done`/`declined`, a program reaching `done`, a card reaching `Done`/`Cut` -- the kanban is his board end to end -- and anything archived)."),
        tool::<ops::NoArgs>("list_awaiting", "Everything currently waiting on Ken, oldest ask first -- one call, every node kind. Each row carries node_id, kind, wi_number (work items), a resolved title, project, the node's OWN status, `awaiting_since` and `awaiting_note`, so a board renders the lane without a follow-up read per row. Archived nodes and ones in a state only Ken sets (closed/cut work items, `done`/`declined` proposals, done programs, `Done`/`Cut` cards) are excluded -- the lane holds live asks, never answered ones. Note that `resolved` and `done` work items DO appear: \"implemented, needs your user test\" is the canonical awaiting-Ken state."),
        tool::<ops::Search>("search", "Full-text search across the WHOLE corpus in one call (korg #1177): every node kind that carries prose -- work items, proposals, programs, cards, reports, handoffs, schedules, links -- plus one document per COMMENT, which is where the answer usually is. A resolution comment, a review verdict, a recon note: none of that is reachable by scanning titles, and title-scanning is measurably the worse tool (9/12 vs 12/12 on the frozen acceptance suite). Reach for this INSTEAD of paging list_work_items and reading rows yourself.\n\nReturns {items, total, limit, offset, omitted, relaxed, parsed}. Each item is lean and routable: node_id, comment_id (set only for comments, so \"this item matched\" is distinguishable from \"someone said this on it\"), kind, `locator` (`WI-836`, `korg:1395`, `korg:1395#comment-777` -- the spelling Ken and skills already use), title, status, project, `score`, `updated`, and a bounded `snippet` centred on the matched terms rather than the head of the document. Bodies are NOT here by design -- follow the locator with get_work_item / get_proposal / get_report when the snippet is not enough.\n\nQuery semantics: ALL terms are required. When that matches nothing the query is relaxed to ANY term and `relaxed: true` says so -- always read that flag, because a relaxed answer is a broad one and its `total` counts any-term matches (frequently most of the corpus). Quoted \"exact phrases\" and a leading `-` to exclude both work; a query carrying an exclusion is NEVER relaxed, because `foo -bar` relaxed would invert what you asked for. `parsed` shows the tsquery Postgres actually ran (stemming applied, stop words dropped), which is how you diagnose a surprising result set without guessing.\n\nScoping: by default only LIVE rows are searched -- each kind's own terminal state is excluded, matching what its list read hides (`closed`/`cut` work items, `done`/`declined` proposals, `done` programs, `Done`/`Cut` cards), and archived rows are excluded too. `omitted` is {terminal, archived}, counted as a cascade so nothing is double-counted, and it is how you know a narrow answer was narrowed. **Pass scope:\"all\" whenever you are chasing something that was decided and closed** -- which is most historical questions; the default is tuned for \"what is in flight\", not \"what did we conclude\". Narrow further with `kind` (one document kind) and `project` (a comment inherits its parent's project).\n\nRanking is fixed and deliberately not a knob. This is a LEXICAL search: it matches words, not meaning, so a query sharing no vocabulary with its answer will miss -- phrase it in the words the record would use."),
        tool::<ops::NoArgs>("get_board", "The whole board in ONE call (korg #970) -- what a dashboard needs, instead of the 17-call crawl the 2026-07-31 backlog review had to do. Takes NO arguments: it is one screen's state, and every filter it could offer is already decided by what the panels are. Returns {generated, active, queue, proposals_omitted, proposal_edges, blocked, programs, programs_omitted, awaiting, depth, reports, events, sources, due_schedules, in_flight_schedules}. `active` and `queue` are the `active` and `proposed` proposals, pinned-first-then-rank, with `parked` proposals (korg #1534) carried at the END of `queue` rather than in a bucket of their own -- they are live, so korg shows them; `status` says which they are, and a surface that wants only startable work filters on that literal, each with `summary`, a work-item rollup (covered_count plus one count per status: open/resolved/done/closed/parked/cut, which sum to it) so progress renders without a call per proposal, and `synopsis` -- the newest comment opening with the \u{27e6}curator\u{27e7} marker (korg #1003, the machine-curated line; null when none). `proposals_omitted` is the usual {done, declined, archived}. `proposal_edges` (korg #1003) are every edge whose BOTH endpoints are active/queue rows -- {left, right, label, directed (from the registry -- read undirected labels symmetrically), origin, created}, the read surface for edge provenance, which is how curated edges (origin \"kfdc-curator\") stay distinguishable from human ones. `programs` are the live programs, each with its ordered `slices` exactly as get_program returns them -- parked programs last, on the same rule as the queue. `blocked` (korg #978) is the DETERMINISTIC half of Deconfliction: every UNMET depends_on holding up a live row, one entry per (row, blocker) pair -- {proposal, via, dependent, dependent_wi_number, blocker, blocker_kind, blocker_wi_number, blocker_title, blocker_project, blocker_status, sequenced_by}. `via` is \"proposal\" when the row itself carries the edge and \"covered\" when one of its covered work items does; both count. Unfinished is derived from the vocabulary per kind, so a `done` work item does NOT block (that is the completion split, not the list-visibility one). One hop only, and an archived blocker does not block -- a row held blocked forever by something nobody will ever do is worse than one that frees up. `sequenced_by` names the live program whose ordered slices ALREADY express this dependency (kfdc #1070), so a render can drop what Operations is drawing anyway instead of showing the same data twice; null when there is none, and always null for a dependency inside ONE slice (dependent row and blocker owned by the same proposal), because no slice order expresses that. `events` (korg #977) is the ticker: the newest 20 status transitions, newest first -- {node_id, kind, wi_number, title, project, from_status, to_status, at}. A write that does not CHANGE the status produces no event, which is the whole point: `node.updated` advances on any edit, so a feed built from it would date a proposal by its last tag edit. The log starts at migration 0026 and was deliberately NOT backfilled (there was no honest history to backfill from), so an empty ticker means \"nothing has moved since the migration\", never \"nothing has ever moved\". `awaiting` is list_awaiting's lane, `depth` is per-project queue depth (every project, with its `status` and `category` -- `category` is there so a consumer can drop the permanently-active `eval` residue bucket without a second read), `reports` the newest 5, and `sources` (korg #950) is every reporting source with its `freshness` (fresh|stale|retired|unrated|on-demand) and what it `asserts` (ok|attention|problem|unknown) -- anything not `fresh` asserts `unknown`, never a last known status, which is the whole point: a stale GREEN is how korg lied about the fleet for 11 days in July 2026. `sources` is deliberately UNCAPPED where `reports` is 5 -- a cap could push a stale source off the board behind fresher ones, which inverts the failure it exists to catch. `due_schedules` (korg #1385) is what is DUE RIGHT NOW, soonest-due first: exactly `list_schedules(due_only:true)`'s rows, so due-ness keeps its single definition and the board inherits all three clauses -- active, interval elapsed, and no outstanding materialized item (a drill whose work item is already open does not nag from here). Uncapped for the same reason `sources` is: the row a cap would drop is the one that has waited longest. It exists because schedule 1112 sat due for nine days where nothing that gets looked at daily could say so. `in_flight_schedules` (korg #1644) is its other half: every schedule whose newest materialized work item is still UNFINISHED, newest firing first, each row {node_id, title, project, wi_number, wi_title, wi_status, materialized_at}. It exists because materializing ENDS due-ness -- correctly -- and the open item left behind landed in no panel at all: not in a proposal, not blocked, not awaiting, and `events` carries status changes, so being created was never one. It is a SIBLING of `due_schedules` and not a `state` discriminator folded into it, so a consumer already rendering due-ness needs no change. Unfinished is the vocabulary's set, so `parked` counts (#810). Deliberately NOT filtered to active schedules: a `once` schedule marks itself `done` as it fires, and its open item is exactly what must not vanish -- unfinished-ness is a fact about the item, so the item is what is filtered on. Uncapped, bounded by construction: a schedule leaves the block when its item is finished. There is deliberately NO counters block -- live proposals is active+queue, shipped is proposals_omitted.done, awaiting is awaiting.length, projects is depth filtered by status; a counter that can disagree with the list beside it is a bug. `generated` is Postgres's clock, the same one every timestamp here came from, so ages computed against it are right. For one proposal's covered items, one program's detail, or anything paged, use that entity's own read."),
        tool::<NewSchedule>("create_schedule", "Create a SCHEDULE -- a work-item template plus a cadence, for work that a DATE makes appear (korg #581). This is korg's answer to \"recheck this after the DST transition\" and \"the restore drill is due again\", neither of which could be filed before: prose on a done node is out of every default view, and a work item for something not due for three months makes the queue lie. `cadence` is once|weekly|fortnightly|monthly|quarterly|yearly -- `once` is not a special case, it is the cadence whose interval is ZERO, so its `anchor_at` simply IS its fire date. The set mixes two families and the distinction decides which value is right: `weekly` and `fortnightly` are whole WEEKS, so they preserve a weekday; every calendar-month cadence drifts off it (2026-08-08 is a Saturday, 2026-09-08 is a Tuesday). \"Every other Saturday\" is therefore `fortnightly`, never `monthly`. `anchor_at` is where the interval counts from: SEED IT with the real last-done date (a quarterly drill last run 2026-07-08 anchored there comes due 2026-10-08, not today). `anchor_mode` picks which event advances it -- `completed` (default; when the materialized work item reaches done/closed/cut) or `created` (at materialization). `title` and `template` may use exactly these substitutions: {YEAR}, {MONTH}, {DAY}, {DATE}, {QUARTER}; any other {PLACEHOLDER} is invalid_input rather than rendering literally into a title months from now. Creating a schedule materializes NOTHING -- korg runs no scheduler; call materialize_schedule when the work starts."),
        tool::<ops::NodeId>("get_schedule", "Fetch one schedule by node_id: its template fields, the read-time `due` predicate with `due_at`, `preview_title` (what the title renders to RIGHT NOW, so you can see what materializing would create), `outstanding` (whether its last materialized item is still open), and `materialized` -- every work item it has ever produced, newest first, which is the answer to \"when was this drill actually run?\". Also inlined comments and the `related` block. isError with code `not_found` if there is none."),
        tool::<ops::ListSchedules>("list_schedules", "List schedules, SOONEST-DUE FIRST -- the first row is the next thing that wants doing. Returns {items, omitted} -- NOT a bare array; `omitted` is {done, archived, not_due}, and `not_due` is what a due_only read hid, so \"nothing is due\" is never confusable with \"I filtered it out\". Defaults: live schedules (`active` + `paused`), unarchived. Pass due_only:true for just what is due now. `due` is computed on every read, never stored -- a stored due flag is a cached predicate over a clock, which is exactly the thing that goes stale silently. A schedule is due when it is active, its interval has elapsed since `anchor_at`, AND its last materialized work item is no longer unfinished (`open`, `resolved`, `parked`) -- while that item is unfinished, IT is the surface and the schedule does not compete with it. `parked` counts as outstanding on purpose: parking a materialized drill defers it, and re-firing the schedule would produce a duplicate of work somebody just deliberately deferred."),
        tool2::<ops::NodeId, SchedulePatch>("update_schedule", "Partially update a schedule by node_id; returns the updated schedule (isError `not_found` if that node is missing or is not a schedule). Only the fields you pass change: title, template, notes, cadence, anchor_mode, anchor_at, status, wi_type, wi_tshirt, archived, tags. Two common moves: `status:\"paused\"` stops a schedule surfacing without losing its anchor or its history, and setting `anchor_at` defers a drill (or records that you did the maintenance outside korg) without touching its cadence."),
        tool::<ops::MaterializeSchedule>("materialize_schedule", "Turn a due schedule into a real work item -- the explicit write that stands in for the daily tick korg deliberately does NOT run (#581/#950: building korg's answer to time on an unattended scheduled job would repeat the failure #950 exists to fix). Renders the template's substitutions from Postgres's clock, creates the work item in the schedule's project with its `wi_type` (default `maintenance`, so automation can find generated items as a group), writes a `materializes` edge for provenance, advances the anchor if `anchor_mode` is `created`, and marks a `once` schedule done. Refuses a schedule that is not due (pass force:true to bring one forward, e.g. a restore drill after a schema change) and ALWAYS refuses one whose last item is still open -- force does not lift that, because a second copy of a drill already in flight is not something you can want."),
        tool::<ops::NoArgs>("list_report_sources", "Every known report source and whether korg can currently BELIEVE it (korg #950) -- most-alarming first. A source that filed daily and then stopped is itself the alert: in July 2026 kmon crashed 1s into collection for 11 straight days and korg kept serving its last GREEN, so the fleet read healthy BECAUSE the thing checking it was broken. Each row carries `freshness` (fresh|stale|retired|unrated|on-demand) and `asserts` (ok|attention|problem|unknown). THE RULE: anything not `fresh` asserts `unknown` -- never the last known status, because restating a stale GREEN is the exact failure this ends. There is deliberately no last_status field to reach for. `unrated` means fewer than 3 reports so no cadence can be inferred and none was declared; declare one with set_report_source to skip that state. `on-demand` is the OPPOSITE claim and not a weaker one: somebody declared this source has NO cadence at all -- it files on an event, so its silence never means anything and more reports will never promote it. Cadence is the median gap between a source's own report_dates unless declared; grace defaults to the cadence (floor 1 day), so a daily source goes stale on the third silent day."),
        tool2::<ops::SourceName, ReportSourcePatch>("set_report_source", "Declare a report source's expected cadence, its grace window, or its retirement (korg #950). Every field is an OVERRIDE -- omit one and korg keeps deriving it from the source's own report history; pass null to clear an override back to derivation. `retired:true` is how a deliberately-ended source stops nagging WITHOUT also silencing a broken one: it is an explicit declaration, so \"we turned this off\" stays distinguishable from \"this died\", which silence alone can never do. `on_demand:true` is the fourth declaration and the one for a source with NO cadence BY DESIGN -- a report-on-change scanner, an interactive tool run when somebody runs it. It pins freshness to `on-demand`, skips inference entirely (so no amount of history can promote it) and never alerts. Reach for it instead of `retired` whenever the source has not ended, and instead of leaving it undeclared: `unrated` is honest only until inference notices a pattern, and `kyac` spent 64 days quietly earning a 2-day cadence nobody declared before korg started calling it late. `on_demand` and `cadence_days` are CONTRADICTORY claims, not two settings -- a call that would leave a source carrying both is invalid_input, including one that assembles it over two calls, and the error names which one to drop. You may declare a source BEFORE its first report -- that is how a new daily source skips the `unrated` state on day one instead of spending three days in it. Returns the source's freshness row."),
        tool::<NewHandoff>("create_handoff", "Create a handoff -- a durable, cross-machine context document -- and attach it to the work it describes in ONE call. `related_node_ids` are the nodes it belongs to (work items, a sprint proposal, a report, another handoff); each becomes a `has_handoff` edge. REQUIRED context, not optional related reading: the handoff surfaces automatically in those nodes' get_work_item/get_proposal `related` block. Rejects an empty `related_node_ids` unless you pass `allow_standalone` (so a forgotten link can't orphan it), and rejects the whole create if any id does not resolve (isError `not_found` -- no partial insert). Returns the handoff plus the owner ids linked."),
        tool::<ops::NodeId>("get_handoff", "Fetch one handoff by node_id: title, summary, full Markdown `body`, and the nodes it is attached to (`related`, both directions, capped with `related_truncated`). isError with code `not_found` if there is none. This is the authoritative read once a `has_handoff` edge points you here."),
        tool2::<ops::NodeId, HandoffPatch>("update_handoff", "Partially update a handoff by its node_id; returns the updated handoff (isError with code `not_found` if that node is missing or is not a handoff). Only the fields you pass change (title, summary, body, tags, archived). Relationship changes go through relate/unrelate, not here."),
        tool::<ops::AttachmentSelector>("get_attachment", "Fetch one image attachment by `img_id` (e.g. \"img-c2a\", the display id as it appears in a markdown token) OR `node_id` -- they are the same number, hex and decimal, so pass whichever you are holding; passing both is invalid_input rather than a guess. Returns METADATA ONLY: filename, sniffed mime, byte size, pixel dimensions, content hash, the owning node ids, and a `url` per size. Bytes never travel over MCP -- to READ an image, GET the `agent` variant's url (<=1568px, Anthropic's vision ceiling; anything larger is downscaled and the extra bytes are wasted) to a temp file and read that file natively. `state` is `pending` (no owner yet -- swept 24h after upload) or `linked`, and it is DERIVED from the has_attachment edges on every read, so it cannot disagree with them. isError with code `not_found` if there is none. Every operation on the BYTES is REST, not MCP: upload with `curl -F file=@shot.png '<korg>/api/img?owner=<node_id>'`, and discard with `DELETE <korg>/api/img/<img-id>`, which is the only path that removes the record and the blobs together."),
        tool::<ops::NodeId>("list_attachments", "Every image attached to a node -- work item, card, proposal, anything -- oldest first, as a bare array with the same metadata get_attachment returns. get_work_item already inlines this for a work item, so reach for it when you hold some other kind of node, or after attaching. An image pasted into a COMMENT belongs to the node that comment is on: a korg comment is not a node and cannot own an edge, so the node owns the image and the comment body carries the placement token. A node with no images (or no such node) is an empty array, not an error -- this is a projection of a node's edges, and that node's own read is what says whether it exists."),
        tool::<ops::ListProjects>("list_projects","Answers \"which project does this work belong to?\". Returns {items, omitted:{archived}} — NOT a bare array; `omitted` is how you know rows were filtered out rather than absent. Each item is name + description (a one-line routing contract saying what belongs here and what does not) + status, the last only when it is not `active`. Defaults: active projects only, lean projection. Pass status:\"all\" to include archived (never a correct route target — their work went to a successor), detail:\"full\" for every column including machines, src_path, gh_repo, category, notes and the created/updated timestamps."),
        tool::<ops::ProjectName>("get_project", "Fetch one project by name: every column — including `notes`, the long-form operational context the lean list omits, and `created`/`updated`, which say how stale this project's routing metadata is — plus the areas under it, so a focused read needs no follow-up list_areas. isError with code `not_found` if there is none."),
        tool::<ops::CreateProject>("create_project", "Create a project by name (idempotent — returns the existing id if it already exists). Returns its id."),
        tool2::<ops::ProjectName, ProjectPatch>("update_project", "Update a project's metadata by name (the name itself is immutable), returning the updated project: status (active|archived — those are the only two, and the question they answer is \"is this a legitimate target for new work?\"), machines, deploy_to, category, description, notes, gh_repo, src_path, starred. Omitted fields are unchanged. `description` is capped at 160 characters — it is a routing line, not a blurb; put anything longer in `notes`. `starred` marks a project hot for the week, which is what lifts it into the band at the top of korg's project rails — it orders nothing and gates nothing, and is not the `pinned` that sprint proposals and programs carry. ARCHIVING IS NOT JUST A STATUS (korg #3003): a patch setting status `archived` also clears `src_path`, `machines` and `deploy_to` in the same transaction, because all three answer \"where is the source\" and for an archived project the answer is \"nowhere\". Nothing is lost — the cleared values are appended to `notes` first — and setting any of them in the same call will not survive it. Coming back is unaffected: `update_project` is deliberately outside the refusal that stops archived projects taking new work, so setting status `active` and re-locating the row in one call works, and clears nothing."),
        tool::<ops::NoArgs>("list_tagged_days", "Every tagged day korg holds for Ken's calendar (WI 4664) -- his personal days OFF and his SPECIAL days (birthdays, anniversaries) -- as a bare array ordered by date: {id, date, yearly, kind, label, short, created}. A `yearly` row repeats on its month and day every year from its own date on. Holidays are NOT here: US federal holidays are computed by rule when the calendar is published, and a holiday is not a day off unless Ken tagged that date `off` as well. These rows feed the `kdash:calendar` record kpidash's calendar card draws; the kai publisher picks up a change within a minute. A run of dates (a vacation) is a tagged RANGE, not a run of days here: see list_tagged_ranges."),
        tool::<NewTaggedDay>("add_tagged_day", "Tag one date for Ken's calendar card (WI 4664) in ONE call. \"Tag the 27th as a day off\" is {date:\"YYYY-MM-DD\", kind:\"off\"}. \"Sam's birthday is 3 March\" is {date, kind:\"special\", label:\"Sam's birthday\", short:\"Sam\", yearly:true} -- `yearly` makes it repeat every year, so a birthday is entered once. A date that is both a day off AND a special day is two calls, one per kind; the calendar shows them as one day. `label` is required for `special` and refused for `off` (at most 31 characters); `short` is an optional tight-space label for a special day (at most 12). Dates are Ken's local calendar (America/Los_Angeles). Do NOT tag holidays: they are computed. The same tag twice is `conflict`, naming the existing id. Returns the stored row; the kai publisher puts it on the panel within a minute. For a span of dates (\"a vacation from the 28th to the 3rd\") use add_tagged_range, ONE call, not a day-off per date -- and tag days off here only when Ken asks for them as days off."),
        tool::<RemoveTaggedDay>("remove_tagged_day", "Remove tags from Ken's calendar in ONE call (WI 4664): by `id` (one row, as list_tagged_days or add_tagged_day returned it), or by `date` -- every tag on that date, including a yearly tag whose month and day it is -- narrowed with `kind` to remove only the day off or only the special day. Pass exactly one of `id` and `date`. Returns the removed rows; removing nothing is `not_found`, so a mistyped date is never a silent success. Holidays are computed and cannot be removed."),
        tool::<ops::NoArgs>("list_tagged_ranges", "Every tagged RANGE korg holds for Ken's calendar card (WI 5241) -- a run of dates the card outlines as one continuous border, such as a vacation -- as a bare array ordered by start: {id, start, end, kind, label, created}. `start` and `end` are inclusive `YYYY-MM-DD` dates (America/Los_Angeles). A range marks NOTHING as a day off: days off are tagged days (list_tagged_days), and the two are independent. These rows feed the `ranges` field of the `kdash:calendar` record; the kai publisher carries every range that overlaps its window, true dates kept, within a minute of a change."),
        tool::<NewTaggedRange>("add_tagged_range", "Mark a run of dates on Ken's calendar card in ONE call (WI 5241): the card draws one continuous border around the whole range. \"Mark a vacation from the 28th to the 3rd\" is {start:\"YYYY-MM-28\", end:<the 3rd of the next month>, kind:\"vacation\"} -- ONE range, NOT a run of add_tagged_day calls. Both ends are inclusive; a one-day range has `end` equal to `start`, and `end` before `start` is invalid_input. `kind` is `vacation` (the only kind so far). `label` is an optional name, at most 31 characters. A range does NOT mark its days as off: that remains add_tagged_day, and Ken uses a range alone for a vacation, so do not add day-offs unless he asks. Ranges may overlap. Dates are Ken's local calendar (America/Los_Angeles). The same range twice is `conflict`, naming the existing id. Returns the stored row; the kai publisher puts it on the panel within a minute."),
        tool::<RemoveTaggedRange>("remove_tagged_range", "Remove tagged ranges from Ken's calendar card in ONE call (WI 5241): by `id` (one range, as list_tagged_ranges or add_tagged_range returned it), or by `date` -- every range whose start..end includes that date -- optionally narrowed with `kind`. Pass exactly one of `id` and `date`. Returns the removed rows; removing nothing is `not_found`, so a mistyped date is never a silent success. Tagged days on the same dates are untouched."),
        tool::<ops::ProjectRef>("list_areas", "List the areas under a project (by project name), each with its `description` — what the area is for. get_project inlines the same rows, so a focused project read needs no follow-up call."),
        tool::<ops::CreateArea>("create_area", "Create an area under a project by name (idempotent — updates the description if it already exists). Returns its id."),
        tool::<ops::UpdateArea>("update_area", "Rename an area (`new_name`) and/or re-describe it (`description`; null clears), selected by project + current name. Returns the updated row. Work items keep pointing at the same area through a rename. isError `not_found` if no such area, `conflict` if the new name is already taken in that project."),
        tool::<ops::AreaRef>("delete_area", "Delete an area by project + name. An area is a label, not a record with a history, so delete is its lifecycle end — there is no archive. REFUSES with `conflict` naming the count if any work item is still filed under it; move those off first, because deleting would silently unfile them. Returns {deleted: bool} — false means there was no such area."),
    ]
}

/// `mark_link_read` is the one deprecated tool with no core counterpart worth
/// sharing — it does what `update_link` does, worse.
#[derive(serde::Deserialize, JsonSchema)]
struct MarkLinkReadArgs {
    node_id: i64,
    read: bool,
}

// --- responses --------------------------------------------------------------

fn ok_json(v: Value) -> Result<CallToolResult, ErrorData> {
    let c = ContentBlock::json(v)
        .map_err(|e| ErrorData::internal_error(format!("failed to encode response: {e}"), None))?;
    Ok(CallToolResult::success(vec![c]))
}

/// Tool errors carry the same stable `code` as REST bodies (D-5), so an agent
/// can tell "you passed a bad value" from "korg is broken" without parsing prose.
fn to_err(e: impl ErrorClass + std::fmt::Display) -> CallToolResult {
    err_with_code(e.to_string(), e.code())
}

/// Not-found for a read that resolved to nothing — an `isError` result, not a
/// successful `null` (D-6).
fn not_found(message: String) -> CallToolResult {
    err_with_code(message, ErrorCode::NotFound)
}

fn err_with_code(message: String, code: ErrorCode) -> CallToolResult {
    CallToolResult::error(vec![ContentBlock::json(
        json!({ "message": message, "code": code.as_str() }),
    )
    .expect("encode error")])
}

/// A repo result as a tool result: the entity on success, `{message, code}` on
/// failure. Every tool ends this way.
fn respond<T, E>(r: Result<T, E>) -> Result<CallToolResult, ErrorData>
where
    T: Serialize,
    E: ErrorClass + std::fmt::Display,
{
    match r {
        Ok(v) => ok_json(serde_json::to_value(v).map_err(|e| {
            ErrorData::internal_error(format!("failed to encode response: {e}"), None)
        })?),
        Err(e) => Ok(to_err(e)),
    }
}

/// A single-item read: `None` becomes an `isError` not-found, never a
/// successful `null` (D-6).
fn respond_found<T: Serialize>(
    r: anyhow::Result<Option<T>>,
    missing: impl FnOnce() -> String,
) -> Result<CallToolResult, ErrorData> {
    match r {
        Ok(Some(v)) => respond::<T, anyhow::Error>(Ok(v)),
        Ok(None) => Ok(not_found(missing())),
        Err(e) => Ok(to_err(e)),
    }
}

// --- arguments --------------------------------------------------------------

fn parse_args<T: serde::de::DeserializeOwned>(args: Option<JsonObject>) -> Result<T, ErrorData> {
    let v = Value::Object(args.unwrap_or_default());
    serde_json::from_value(v)
        .map_err(|e| ErrorData::invalid_params(format!("invalid arguments: {e}"), None))
}

/// Deserialize one argument object into both halves it carries: the id
/// selector and the operation body. The body is the same type korg-api
/// deserializes from a request body, so there is exactly one definition of it;
/// neither half declares `deny_unknown_fields`, so each ignores the other's
/// keys.
fn parse_args2<S, B>(args: Option<JsonObject>) -> Result<(S, B), ErrorData>
where
    S: serde::de::DeserializeOwned,
    B: serde::de::DeserializeOwned,
{
    let v = Value::Object(args.unwrap_or_default());
    let invalid =
        |e: serde_json::Error| ErrorData::invalid_params(format!("invalid arguments: {e}"), None);
    let selector = serde_json::from_value(v.clone()).map_err(invalid)?;
    let body = serde_json::from_value(v).map_err(invalid)?;
    Ok((selector, body))
}

// --- dispatch ---------------------------------------------------------------

impl KorgServer {
    pub async fn call(
        &self,
        name: &str,
        args: Option<JsonObject>,
    ) -> Result<CallToolResult, ErrorData> {
        let pool = &self.pool;
        match name {
            // --- work items ---
            "create_work_item" => {
                let new: NewWorkItem = parse_args(args)?;
                respond(repo::create_work_item(pool, new).await)
            }
            "list_work_items" => {
                let a: ops::ListWorkItems = parse_args(args)?;
                let (limit, offset) = repo::PageQuery {
                    limit: a.limit,
                    offset: a.offset,
                }
                .resolve_public();
                respond(
                    repo::list_work_items_lean(
                        pool,
                        a.project.as_deref(),
                        a.wi_status.as_deref(),
                        a.archived,
                        limit,
                        offset,
                    )
                    .await,
                )
            }
            // --- kind-agnostic read (#2446) ---
            "get_item" => {
                let a: ops::NodeId = parse_args(args)?;
                let kind = match repo::node_kind_of(pool, a.node_id).await {
                    Ok(Some(k)) => k,
                    // The one not-found this tool can emit, and it is
                    // unambiguous in a way the typed reads' is not: every kind
                    // was tried, so the id names no node at all.
                    Ok(None) => {
                        return Ok(not_found(format!("no node with node_id {}", a.node_id)))
                    }
                    Err(e) => return Ok(to_err(e)),
                };
                // `kind` travels with the payload rather than being left for the
                // caller to sniff from which fields happen to be present. The
                // caller reached for this tool precisely because it did not know
                // the kind; handing back a bare typed body would make it
                // reconstruct the one fact it came here missing, which is GP-13
                // in the korg+ plan and #2446's actual complaint.
                macro_rules! enveloped {
                    ($read:expr) => {
                        match $read.await {
                            Ok(Some(v)) => match serde_json::to_value(v) {
                                Ok(item) => ok_json(serde_json::json!({
                                    "kind": kind,
                                    "item": item,
                                })),
                                Err(e) => Err(ErrorData::internal_error(
                                    format!("failed to encode response: {e}"),
                                    None,
                                )),
                            },
                            // `node` says this kind, the satellite table has no
                            // row: korg's own data is inconsistent, and saying
                            // "no such node" would blame the caller for it.
                            Ok(None) => Ok(err_with_code(
                                format!(
                                    "node {} is a {kind} in `node` but has no {kind} row — \
                                     korg's data is inconsistent, not your id",
                                    a.node_id
                                ),
                                ErrorCode::Internal,
                            )),
                            Err(e) => Ok(to_err(e)),
                        }
                    };
                }
                match kind.as_str() {
                    "workitem" => enveloped!(repo::get_work_item_detail(pool, a.node_id)),
                    "card" => enveloped!(repo::get_card(pool, a.node_id)),
                    "link" => enveloped!(repo::get_link(pool, a.node_id)),
                    "sprint_proposal" => enveloped!(repo::get_proposal_detail(pool, a.node_id)),
                    "report" => enveloped!(repo::get_report(pool, a.node_id)),
                    "handoff" => enveloped!(repo::get_handoff(pool, a.node_id)),
                    "program" => enveloped!(repo::get_program_detail(pool, a.node_id)),
                    "schedule" => enveloped!(repo::get_schedule_detail(pool, a.node_id)),
                    "attachment" => enveloped!(repo::get_attachment(pool, a.node_id)),
                    // Unreachable while `get_item_covers_every_node_kind` passes
                    // — it fails the build on a kind added to NODE_KINDS without
                    // an arm here. Kept as an honest error rather than a panic,
                    // because the fence lives in a test and a test can be
                    // skipped; this is what a skipped fence should cost.
                    other => Ok(err_with_code(
                        format!(
                            "node {} has kind '{other}', which get_item has no read for — \
                             this is a korg bug, not a bad id",
                            a.node_id
                        ),
                        ErrorCode::Internal,
                    )),
                }
            }

            "get_work_item" => {
                // Either spelling of the same number (WI #966) — the read every
                // agent reaches for should not turn on which key it happens to
                // be holding.
                let a: ops::WorkItemSelector = parse_args(args)?;
                match a.resolve() {
                    // An `isError` result carrying code `invalid_input`, the way
                    // every other refusal on this surface arrives — not a
                    // protocol-level error the agent has to read differently.
                    Err(e) => Ok(to_err(e)),
                    Ok(wi_number) => {
                        respond_found(repo::get_work_item_detail(pool, wi_number).await, || {
                            format!("no work item #{wi_number}")
                        })
                    }
                }
            }
            "update_work_item" => {
                let (a, patch) = parse_args2::<ops::WiNumber, WorkItemPatch>(args)?;
                respond(repo::update_work_item(pool, a.wi_number, patch).await)
            }
            "work_item_flow" => {
                let a: ops::WorkItemFlow = parse_args(args)?;
                respond(repo::work_item_flow(pool, a.days, &self.timezone).await)
            }

            // --- cards ---
            "create_card" => {
                let new: NewCard = parse_args(args)?;
                respond(repo::create_card(pool, new).await)
            }
            "update_card" => {
                let (a, patch) = parse_args2::<ops::NodeId, CardPatch>(args)?;
                respond(repo::update_card(pool, a.node_id, patch).await)
            }
            "list_cards" => {
                let a: ops::ListCards = parse_args(args)?;
                respond(repo::list_cards(pool, a.into()).await)
            }

            // --- comments ---
            "list_comments" => {
                let a: ops::NodeId = parse_args(args)?;
                respond(repo::list_comments(pool, a.node_id).await)
            }
            "add_comment" => {
                let (a, b) = parse_args2::<ops::NodeId, ops::CommentBody>(args)?;
                respond(repo::add_comment(pool, a.node_id, &b.body, b.origin.as_deref()).await)
            }
            "update_comment" => {
                let (a, b) = parse_args2::<ops::Id, ops::CommentBody>(args)?;
                respond(repo::update_comment(pool, a.id, &b.body, b.origin.as_deref()).await)
            }
            "delete_comment" => {
                let a: ops::Id = parse_args(args)?;
                match repo::delete_comment(pool, a.id).await {
                    Ok(deleted) => ok_json(json!({ "deleted": deleted })),
                    Err(e) => Ok(to_err(e)),
                }
            }

            // --- reading-list links ---
            "create_link" => {
                let new: NewLink = parse_args(args)?;
                respond(repo::create_link(pool, new).await)
            }
            "list_links" => {
                let a: ops::ListLinks = parse_args(args)?;
                respond(repo::list_links(pool, a.into()).await)
            }
            "update_link" => {
                let (a, patch) = parse_args2::<ops::NodeId, LinkPatch>(args)?;
                respond(repo::update_link(pool, a.node_id, patch).await)
            }
            "delete_link" => {
                let a: ops::NodeId = parse_args(args)?;
                match repo::delete_link(pool, a.node_id).await {
                    Ok(deleted) => ok_json(json!({ "deleted": deleted })),
                    Err(e) => Ok(to_err(e)),
                }
            }
            "mark_link_read" => {
                let a: MarkLinkReadArgs = parse_args(args)?;
                respond(repo::mark_link_read(pool, a.node_id, a.read).await)
            }

            // --- relationships ---
            "relate" => {
                let a: ops::Relate = parse_args(args)?;
                match repo::relate(pool, a.left, a.right, &a.label, a.origin.as_deref(), a.rank)
                    .await
                {
                    Ok(id) => ok_json(json!({ "id": id })),
                    Err(e) => Ok(to_err(e)),
                }
            }
            "neighbors" => {
                let (a, q) = parse_args2::<ops::NodeId, ops::Neighbors>(args)?;
                respond(repo::neighbors(pool, a.node_id, q.into()).await)
            }
            "unrelate" => {
                let a: ops::Id = parse_args(args)?;
                match repo::unrelate(pool, a.id).await {
                    Ok(deleted) => ok_json(json!({ "deleted": deleted })),
                    Err(e) => Ok(to_err(e)),
                }
            }

            // --- daily reports ---
            "create_report" => {
                let new: NewReport = parse_args(args)?;
                respond(repo::upsert_report(pool, new).await)
            }
            "list_reports" => {
                let a: ops::ListReports = parse_args(args)?;
                respond(repo::list_reports(pool, a.source.as_deref(), a.reviewed, a.limit).await)
            }
            "review_report" => {
                let a: ops::ReviewReport = parse_args(args)?;
                respond(repo::set_report_reviewed(pool, a.node_id, a.reviewed).await)
            }
            "get_report" => {
                let a: ops::NodeId = parse_args(args)?;
                respond_found(repo::get_report(pool, a.node_id).await, || {
                    format!("no report with node_id {}", a.node_id)
                })
            }

            // --- sprint proposals ---
            "propose_sprint" => {
                let new: NewProposal = parse_args(args)?;
                respond(repo::create_proposal(pool, new).await)
            }
            "list_proposals" => {
                let a: ops::ListProposals = parse_args(args)?;
                let (status, project) = (a.status.as_deref(), a.project.as_deref());
                match a.detail.as_deref() {
                    Some("full") => {
                        respond(repo::list_proposals_full(pool, status, project, a.archived).await)
                    }
                    _ => {
                        respond(repo::list_proposals_lean(pool, status, project, a.archived).await)
                    }
                }
            }
            "get_proposal" => {
                let a: ops::NodeId = parse_args(args)?;
                respond_found(repo::get_proposal_detail(pool, a.node_id).await, || {
                    format!("no proposal with node_id {}", a.node_id)
                })
            }
            "update_proposal" => {
                let (a, patch) = parse_args2::<ops::NodeId, ProposalPatch>(args)?;
                respond(repo::update_proposal(pool, a.node_id, patch).await)
            }

            // --- programs (#968) ---
            "create_program" => {
                let new: NewProgram = parse_args(args)?;
                respond(repo::create_program(pool, new).await)
            }
            "get_program" => {
                let a: ops::NodeId = parse_args(args)?;
                respond_found(repo::get_program_detail(pool, a.node_id).await, || {
                    format!("no program with node_id {}", a.node_id)
                })
            }
            "list_programs" => {
                let a: ops::ListPrograms = parse_args(args)?;
                respond(repo::list_programs(pool, a.status.as_deref(), a.archived).await)
            }
            "update_program" => {
                let a: ops::NodeId = parse_args(args.clone())?;
                let patch: ProgramPatch = parse_args(args)?;
                respond(repo::update_program(pool, a.node_id, patch).await)
            }

            // --- the awaiting-Ken marker (#969) ---
            "set_awaiting" => {
                let a: ops::NodeId = parse_args(args.clone())?;
                let s: ops::SetAwaiting = parse_args(args)?;
                respond(repo::set_awaiting(pool, a.node_id, s.awaiting, s.note.as_deref()).await)
            }
            "list_awaiting" => respond(repo::list_awaiting(pool).await),

            // --- the board rollup (#970) ---
            "search" => {
                let a: ops::Search = parse_args(args)?;
                respond(repo::search(pool, a.into()).await)
            }
            "get_board" => respond(repo::board_rollup(pool).await),

            // --- schedules (#581) ---
            "create_schedule" => {
                let new: NewSchedule = parse_args(args)?;
                respond(repo::create_schedule(pool, new).await)
            }
            "get_schedule" => {
                let a: ops::NodeId = parse_args(args)?;
                respond_found(repo::get_schedule_detail(pool, a.node_id).await, || {
                    format!("no schedule with node_id {}", a.node_id)
                })
            }
            "list_schedules" => {
                let a: ops::ListSchedules = parse_args(args)?;
                respond(
                    repo::list_schedules(
                        pool,
                        a.status.as_deref(),
                        a.project.as_deref(),
                        a.due_only,
                        a.archived,
                    )
                    .await,
                )
            }
            "update_schedule" => {
                let a: ops::NodeId = parse_args(args.clone())?;
                let patch: SchedulePatch = parse_args(args)?;
                respond(repo::update_schedule(pool, a.node_id, patch).await)
            }
            "materialize_schedule" => {
                let a: ops::MaterializeSchedule = parse_args(args)?;
                respond(repo::materialize_schedule(pool, a.node_id, a.force).await)
            }

            // --- report-source staleness (#950) ---
            "list_report_sources" => respond(repo::list_report_sources(pool).await),
            "set_report_source" => {
                let a: ops::SourceName = parse_args(args.clone())?;
                let patch: ReportSourcePatch = parse_args(args)?;
                respond(repo::set_report_source(pool, &a.source, patch).await)
            }

            // --- handoffs ---
            "create_handoff" => {
                let new: NewHandoff = parse_args(args)?;
                respond(repo::create_handoff(pool, new).await)
            }
            "get_handoff" => {
                let a: ops::NodeId = parse_args(args)?;
                respond_found(repo::get_handoff(pool, a.node_id).await, || {
                    format!("no handoff with node_id {}", a.node_id)
                })
            }
            "update_handoff" => {
                let (a, patch) = parse_args2::<ops::NodeId, HandoffPatch>(args)?;
                respond(repo::update_handoff(pool, a.node_id, patch).await)
            }

            // --- attachments (#582/#1119) ---
            "get_attachment" => {
                let a: ops::AttachmentSelector = parse_args(args)?;
                match a.resolve() {
                    Err(e) => Ok(to_err(e)),
                    Ok(node_id) => respond_found(repo::get_attachment(pool, node_id).await, || {
                        repo::attachment_not_found(node_id)
                    }),
                }
            }
            "list_attachments" => {
                let a: ops::NodeId = parse_args(args)?;
                respond(repo::list_attachments(pool, a.node_id).await)
            }
            // There is deliberately no `delete_attachment` tool. Deleting an
            // image is a *bytes* operation — the record and the blobs have to
            // go together — and this surface has no store handle. A tool that
            // deleted only the row would strand the bytes forever, because the
            // sweeper finds orphans through the row that no longer exists.
            // `DELETE /api/img/<img-id>` is the one path that owns both, which
            // is the same REST-for-bytes split upload already lives on.

            // --- projects and areas ---
            "list_projects" => {
                let a: ops::ListProjects = parse_args(args)?;
                match a.detail.as_deref() {
                    Some("full") => {
                        respond(repo::list_projects_full(pool, a.status.as_deref()).await)
                    }
                    _ => respond(repo::list_projects_lean(pool, a.status.as_deref()).await),
                }
            }
            "get_project" => {
                let a: ops::ProjectName = parse_args(args)?;
                respond_found(repo::get_project_detail(pool, &a.name).await, || {
                    format!("no project named '{}'", a.name)
                })
            }
            "create_project" => {
                let a: ops::CreateProject = parse_args(args)?;
                match repo::create_project(pool, &a.name).await {
                    Ok(id) => ok_json(json!({ "id": id })),
                    Err(e) => Ok(to_err(e)),
                }
            }
            "update_project" => {
                let (a, patch) = parse_args2::<ops::ProjectName, ProjectPatch>(args)?;
                respond(repo::update_project_by_name(pool, &a.name, &patch).await)
            }
            "list_tagged_days" => respond(repo::list_tagged_days(pool).await),
            "add_tagged_day" => {
                let new: NewTaggedDay = parse_args(args)?;
                respond(repo::add_tagged_day(pool, new).await)
            }
            "remove_tagged_day" => {
                let sel: RemoveTaggedDay = parse_args(args)?;
                respond(repo::remove_tagged_day(pool, sel).await)
            }
            "list_tagged_ranges" => respond(repo::list_tagged_ranges(pool).await),
            "add_tagged_range" => {
                let new: NewTaggedRange = parse_args(args)?;
                respond(repo::add_tagged_range(pool, new).await)
            }
            "remove_tagged_range" => {
                let sel: RemoveTaggedRange = parse_args(args)?;
                respond(repo::remove_tagged_range(pool, sel).await)
            }
            "list_areas" => {
                let a: ops::ProjectRef = parse_args(args)?;
                respond(repo::list_areas(pool, &a.project).await)
            }
            "create_area" => {
                let a: ops::CreateArea = parse_args(args)?;
                match repo::create_area(pool, &a.project, &a.name, a.description.as_deref()).await {
                    Ok(id) => ok_json(json!({ "id": id })),
                    Err(e) => Ok(to_err(e)),
                }
            }
            "update_area" => {
                let a: ops::UpdateArea = parse_args(args)?;
                respond(
                    repo::update_area(
                        pool,
                        &a.project,
                        &a.name,
                        a.new_name.as_deref(),
                        a.description.as_ref().map(|d| d.as_deref()),
                    )
                    .await,
                )
            }
            "delete_area" => {
                let a: ops::AreaRef = parse_args(args)?;
                match repo::delete_area(pool, &a.project, &a.name).await {
                    Ok(deleted) => ok_json(json!({ "deleted": deleted })),
                    Err(e) => Ok(to_err(e)),
                }
            }

            other => Err(ErrorData::invalid_params(
                format!("unknown tool: {other}"),
                None,
            )),
        }
    }
}

impl ServerHandler for KorgServer {
    fn supported_protocol_versions(&self) -> Cow<'static, [ProtocolVersion]> {
        Cow::Borrowed(SUPPORTED_PROTOCOL_VERSIONS)
    }

    fn get_info(&self) -> ServerInfo {
        ServerInfo::new(ServerCapabilities::builder().enable_tools().build())
            .with_protocol_version(FALLBACK_PROTOCOL_VERSION)
            .with_server_info(Implementation::new("korg-mcp", env!("CARGO_PKG_VERSION")))
            .with_instructions(crate::server_instructions())
    }

    /// Override purely to render the project roster from live data (WI #674).
    ///
    /// `get_info` is synchronous, so the roster cannot be built there — but
    /// `initialize` returns a future, which is both why this override exists
    /// and why "rank at initialize" was implementable at all. Everything else
    /// is the default behaviour, `set_peer_info` included; drop that line and
    /// the peer never learns who connected.
    ///
    /// **Including the negotiation**, which rmcp 3.x added to the default
    /// `initialize` this override replaces. The Streamable-HTTP transport
    /// happens to re-negotiate on top of whatever a handler returns, so korg
    /// would answer correctly today without these two lines — but that is the
    /// transport's habit, not a contract, and inheriting a fix by luck is how
    /// the roster override quietly went stale in the first place. Repeated here
    /// so the handler is right on its own terms; `negotiate_protocol_version`
    /// is `pub(crate)` in rmcp, hence the open-coded equivalent.
    async fn initialize(
        &self,
        request: InitializeRequestParams,
        context: RequestContext<RoleServer>,
    ) -> Result<InitializeResult, ErrorData> {
        let requested = request.protocol_version.clone();
        context.peer.set_peer_info(request);
        let mut info = self.get_info();
        if SUPPORTED_PROTOCOL_VERSIONS.contains(&requested) {
            info.protocol_version = requested;
        }
        info.instructions = Some(crate::server_instructions_with_roster(&self.pool).await);
        Ok(info)
    }

    /// The one result `2026-07-28` changes the shape of.
    ///
    /// SEP-2549 puts cache metadata on *paginated* results, and korg advertises
    /// tools only — `CallToolResult` carries none in any revision — so
    /// `tools/list` is the entire surface of the upgrade. `cacheScope: public`
    /// is not a shrug: the catalogue is identical for every caller of a given
    /// build, so there is nothing user-specific to leak into a shared cache.
    ///
    /// korg has always hand-written this method (the `#[tool_handler]` macro
    /// generates it only when absent), so unlike kaed there was nothing to
    /// unpick here — just two fields to set.
    async fn list_tools(
        &self,
        _request: Option<PaginatedRequestParams>,
        context: RequestContext<RoleServer>,
    ) -> Result<ListToolsResult, ErrorData> {
        let result = ListToolsResult {
            tools: tools(),
            ..Default::default()
        };
        Ok(
            if emits_cache_metadata(context.protocol_version().as_ref()) {
                result
                    .with_ttl_ms(TOOLS_CACHE_TTL_MS)
                    .with_cache_scope(CacheScope::Public)
            } else {
                result
            },
        )
    }

    /// Every korg tool completes in the request that made it: no elicitation,
    /// no SEP-2663 tasks. So the MRTR envelope rmcp 3.x introduced is always
    /// [`CallToolResponse::Complete`], and stripping `resultType` back off for a
    /// pre-2026-07-28 peer is rmcp's job, not ours
    /// (`ServerResult::strip_result_type_for_legacy_peer`).
    async fn call_tool(
        &self,
        request: CallToolRequestParams,
        _context: RequestContext<RoleServer>,
    ) -> Result<CallToolResponse, ErrorData> {
        Ok(self.call(&request.name, request.arguments).await?.into())
    }
}
