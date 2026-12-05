# 104 — edge provenance on neighbors/related; no `sequenced_by` inside one slice

Proposal korg:5212, inserted mid-run into the 2026-12-05 low-hanging-fruit
program korg:5204. It covers WI 5205 and the `sequenced_by` finding from kfdc
sprint 028 (handoff korg:5211, "Ruling 2" and "Branch B"). Ran as a karc leg
on kai (`korg-9d616d`), under oversight.

## Premise check

- **WI 5205 holds.** `struct Neighbor` (`repo/relationships.rs`) carried
  `rel_id, node_id, kind, label, direction, directed`. It had no `origin` and
  no `created`. `get_board.proposal_edges` was the only read serving either.
- **The brief drifted on one detail, which changes nothing.** It said
  `neighbors` and `related` "share the row type". They don't: `related` is a
  separate `RelatedRef`, built by `related_context`. Both gained the fields, as
  the brief intended.
- **The `sequenced_by` finding holds.** `blocked_rows` took the blocker's
  owning proposal (`owning`). When that was the dependent's own proposal, it
  found the proposal's program on both sides and named it.
- **Consumers checked first, as the brief asked.** A grep of `~/src` on kai
  finds `sequenced_by` only in kfdc and korg. kfdc's readers are
  `curator.ts`'s `deconfliction` and `curator/hints.ts`. Both filter on
  `via === 'proposal'` and key on proposal↔proposal pairs from
  `proposal_edges`. A same-proposal blocker is a work item, so it never
  matches, and nothing kfdc renders changes. `/order` (kfdc `order.ts`)
  already diverges on exactly this case. No korg-dash reader exists on kai.
  No consumer depends on the old behaviour, so this is not a decision.

## Decisions

- **`created` is `Option` on these rows**, unlike `BoardProposalEdge.created`.
  The column is nullable by design (0016 §4), and `neighbors` sees every
  edge, pre-provenance ones included. Serving `null` there is the honest
  answer. The board's non-optional field is left alone (see below).
- **The same-slice test is `owning == proposal`.** That covers both `via`
  values. A covered item depending on a sibling is the reported case. A
  proposal depending on an item it covers itself is the degenerate one.

## What shipped

- `repo/relationships.rs`: `Neighbor` and `RelatedRef` gain
  `origin: Option<String>` and `created: Option<OffsetDateTime>` (RFC 3339 or
  `null`). `neighbors` and `related_context` select `r.origin, r.created`.
  The change is additive: nothing is renamed or removed.
- `repo/board.rs`: `sequenced_by` is `None` when the blocker's owning proposal
  is the dependent row's own.
- `tests/sprint104.rs` has three tests:
  - provenance on `neighbors` from both ends, on `related_context`, and on
    `get_work_item_detail.related`;
  - a pre-provenance edge serves `null` for both fields, including on the wire;
  - the same-slice case gets `null`, and the cross-slice case still names the
    program.

  Negative-tested: with the owner check disabled, the same-slice test fails.
  `sprint053`'s program-order cases pass unchanged.
- `docs/api.md`: "Reading edges" (example and a provenance bullet), "Related
  context", and the `blocked` table plus a same-slice paragraph.
- `korg-mcp/src/tools.rs`: the `neighbors`, `get_work_item`, `get_proposal`
  and `get_board` descriptions. `just gen` regenerated `korg.ts`, the MCP
  schema snapshot and `contract/read-shapes.json` (the `neighbors` row keys).

## Noted, not changed

- `BoardProposalEdge.created` is a non-optional `OffsetDateTime` over the same
  nullable column. A pre-provenance edge between two live proposals would make
  `get_board` fail to decode. It hasn't happened: the board reads fine in
  production. Making the field optional changes a published shape kfdc
  consumes (`string` → `string | null`), so it is a decision, not a repair.
  It is raised in the wrap-up handoff rather than landed.

  The overseer ruled "repair it, unless kfdc sorts or computes on it unguarded"
  (comment 5398). The grep found that kfdc does: `src/lib/curator.ts:142` sorts
  Deconfliction cards with `b.created.localeCompare(a.created)`. Both
  `board.ts:43` and `curator.ts:68` type the field as `created: string`. A
  `null` would throw there and take the panel down. Per the ruling, the shape
  is unchanged, and the overseer rules on it with kfdc.

## Repaired in passing

- None. The gate surfaced nothing outside this work.
