//! Sprint 104 (korg:5212, WI 5205) — edge provenance on the generic edge reads,
//! and no `sequenced_by` for a dependency inside one slice.
//!
//! 1. korg has recorded `origin`/`created` on every new edge since D-17, and
//!    served them on exactly one read: `get_board.proposal_edges`, live proposal
//!    to live proposal. Every edge touching a work item or a program had
//!    provenance korg held and would not say, so kfdc's `/order` page had to draw
//!    those as "provenance not served" (GP-13). `neighbors` and the focused
//!    reads' `related` blocks now carry both. A pre-provenance edge serves
//!    `null` for both, honestly (0016 §4).
//! 2. `blocked[].sequenced_by` names the live program whose slice order already
//!    expresses a dependency. Two work items covered by the *same* proposal sit
//!    in one slice, and no slice order says anything about them, so korg must not
//!    name the program for that pair (kfdc 028's finding).

use korg_core::repo::{
    board_rollup, create_program, create_proposal, create_work_item, get_work_item_detail,
    neighbors, node_id_for_wi, relate, related_context, NeighborQuery, NewProgram, NewProposal,
    NewWorkItem,
};
use korg_test_support::{fresh_korg, new, test_project, TEST_PROJECT};
use rust_decimal::Decimal;
use sqlx::PgPool;

async fn wi(pool: &PgPool, title: &str) -> (i64, i64) {
    let n = create_work_item(
        pool,
        NewWorkItem {
            project: Some(TEST_PROJECT.into()),
            ..new::work_item(title)
        },
    )
    .await
    .unwrap()
    .wi_number;
    (n, node_id_for_wi(pool, n).await.unwrap().unwrap())
}

async fn proposal(pool: &PgPool, title: &str, covers: Vec<i64>) -> i64 {
    create_proposal(
        pool,
        NewProposal {
            summary: format!("{title} summary"),
            rank: Decimal::ONE,
            covers,
            ..new::proposal(title)
        },
    )
    .await
    .unwrap()
    .row
    .node_id
}

// --- 1. provenance -----------------------------------------------------------

#[tokio::test]
async fn neighbors_and_related_serve_origin_and_created() {
    let (_c, pool) = fresh_korg().await;
    test_project(&pool).await;

    let (dep_wi, dependent) = wi(&pool, "dependent").await;
    let (_, curated) = wi(&pool, "curated dependency").await;
    let (_, by_hand) = wi(&pool, "human dependency").await;
    relate(
        &pool,
        dependent,
        curated,
        "depends_on",
        Some("kfdc-curator"),
        None,
    )
    .await
    .unwrap();
    relate(&pool, dependent, by_hand, "depends_on", None, None)
        .await
        .unwrap();

    let page = neighbors(&pool, dependent, NeighborQuery::default())
        .await
        .unwrap();
    let curated_row = page.items.iter().find(|n| n.node_id == curated).unwrap();
    assert_eq!(curated_row.origin.as_deref(), Some("kfdc-curator"));
    assert!(
        curated_row.created.is_some(),
        "a new edge is stamped at insert"
    );
    let hand_row = page.items.iter().find(|n| n.node_id == by_hand).unwrap();
    assert_eq!(
        hand_row.origin, None,
        "absent origin is served as null, not guessed"
    );
    assert!(hand_row.created.is_some());

    // The other end sees the same edge with the same provenance.
    let back = neighbors(&pool, curated, NeighborQuery::default())
        .await
        .unwrap();
    assert_eq!(back.items[0].origin.as_deref(), Some("kfdc-curator"));

    // The focused read's related block carries it too.
    let (related, _) = related_context(&pool, dependent, &[]).await.unwrap();
    let r = related.iter().find(|r| r.node_id == curated).unwrap();
    assert_eq!(r.origin.as_deref(), Some("kfdc-curator"));
    assert!(r.created.is_some());
    let item = get_work_item_detail(&pool, dep_wi).await.unwrap().unwrap();
    let r = item.related.iter().find(|r| r.node_id == curated).unwrap();
    assert_eq!(r.origin.as_deref(), Some("kfdc-curator"));
}

#[tokio::test]
async fn a_pre_provenance_edge_serves_null_for_both() {
    let (_c, pool) = fresh_korg().await;
    test_project(&pool).await;

    let (_, a) = wi(&pool, "a").await;
    let (_, b) = wi(&pool, "b").await;
    relate(&pool, a, b, "related-to", Some("web"), None)
        .await
        .unwrap();
    // What an edge written before 0016 looks like: both columns NULL.
    sqlx::query("UPDATE relationship SET created = NULL, origin = NULL")
        .execute(&pool)
        .await
        .unwrap();

    let page = neighbors(&pool, a, NeighborQuery::default()).await.unwrap();
    assert_eq!(page.items[0].origin, None);
    assert_eq!(page.items[0].created, None);
    let (related, _) = related_context(&pool, a, &[]).await.unwrap();
    assert_eq!(related[0].origin, None);
    assert_eq!(related[0].created, None);

    let json = serde_json::to_value(&page.items[0]).unwrap();
    assert!(json["created"].is_null() && json["origin"].is_null());
}

// --- 2. sequenced_by inside one slice -------------------------------------------

#[tokio::test]
async fn a_dependency_inside_one_slice_is_not_sequenced() {
    let (_c, pool) = fresh_korg().await;
    test_project(&pool).await;
    let (first_wi, first) = wi(&pool, "first task").await;
    let (second_wi, second) = wi(&pool, "second task, after the first").await;
    let (later_wi, later) = wi(&pool, "a task in the next slice").await;
    relate(&pool, second, first, "depends_on", None, None)
        .await
        .unwrap();
    relate(&pool, later, second, "depends_on", None, None)
        .await
        .unwrap();

    let slice_one = proposal(&pool, "slice one", vec![first_wi, second_wi]).await;
    let slice_two = proposal(&pool, "slice two", vec![later_wi]).await;
    let program = create_program(
        &pool,
        NewProgram {
            slices: vec![slice_one, slice_two],
            ..new::program("the sequence")
        },
    )
    .await
    .unwrap()
    .row
    .node_id;

    let board = board_rollup(&pool).await.unwrap();
    let inside = board
        .blocked
        .iter()
        .find(|b| b.dependent == second && b.blocker == first)
        .expect("the second task is blocked by the first");
    assert_eq!(inside.proposal, slice_one);
    assert_eq!(
        inside.sequenced_by, None,
        "both items sit in one slice — no slice order expresses this dependency"
    );

    let across = board
        .blocked
        .iter()
        .find(|b| b.dependent == later && b.blocker == second)
        .expect("the next slice's task is blocked by slice one's");
    assert_eq!(
        across.sequenced_by,
        Some(program),
        "a dependency between two slices is still the program's order, unchanged"
    );
}
