//! Sprint 105 — tagged ranges for kpidash's calendar card (WI 5241, 0040).
//!
//! The store behind `list_tagged_ranges` / `add_tagged_range` /
//! `remove_tagged_range`: one call to add, one to remove, bounds that match
//! the feed contract (kdashdata CD-30 addendum), and no silent success. Dates
//! and labels are made up; Ken's own range is data, seeded after deploy.

use korg_core::error::{ErrorClass, ErrorCode};
use korg_core::repo::{
    add_tagged_day, add_tagged_range, list_tagged_days, list_tagged_ranges, remove_tagged_range,
    NewTaggedRange, RemoveTaggedRange,
};
use korg_test_support::fresh_korg;
use serde_json::json;

fn range(v: serde_json::Value) -> NewTaggedRange {
    serde_json::from_value(v).expect("NewTaggedRange")
}

fn sel(v: serde_json::Value) -> RemoveTaggedRange {
    serde_json::from_value(v).expect("RemoveTaggedRange")
}

#[tokio::test]
async fn add_list_and_remove_round_trip() {
    let (_c, pool) = fresh_korg().await;
    let later = add_tagged_range(
        &pool,
        range(json!({"start": "2031-07-04", "end": "2031-07-12", "kind": "vacation"})),
    )
    .await
    .unwrap();
    assert_eq!(later.label, None);
    let across_new_year = add_tagged_range(
        &pool,
        range(
            json!({"start": "2030-12-28", "end": "2031-01-03", "kind": "vacation",
                     "label": "  Winter break  "}),
        ),
    )
    .await
    .unwrap();
    assert_eq!(
        across_new_year.label.as_deref(),
        Some("Winter break"),
        "trimmed"
    );

    let rows = list_tagged_ranges(&pool).await.unwrap();
    assert_eq!(
        rows.iter().map(|r| r.id).collect::<Vec<_>>(),
        vec![across_new_year.id, later.id],
        "ordered by start"
    );
    let wire = serde_json::to_value(&rows[0]).unwrap();
    assert_eq!(
        (wire["start"].as_str(), wire["end"].as_str()),
        (Some("2030-12-28"), Some("2031-01-03")),
        "the contract's names and YYYY-MM-DD on the wire"
    );

    // A range marks nothing off: tagged days are untouched.
    assert!(list_tagged_days(&pool).await.unwrap().is_empty());

    // A date inside the range reaches it, across the year boundary.
    let gone = remove_tagged_range(&pool, sel(json!({"date": "2031-01-01"})))
        .await
        .unwrap();
    assert_eq!(
        gone.iter().map(|r| r.id).collect::<Vec<_>>(),
        vec![across_new_year.id]
    );
    let gone = remove_tagged_range(&pool, sel(json!({"id": later.id})))
        .await
        .unwrap();
    assert_eq!(gone.len(), 1);
    assert!(list_tagged_ranges(&pool).await.unwrap().is_empty());
}

#[tokio::test]
async fn the_ends_are_inclusive_and_a_one_day_range_is_allowed() {
    let (_c, pool) = fresh_korg().await;
    let r = add_tagged_range(
        &pool,
        range(json!({"start": "2030-05-01", "end": "2030-05-03", "kind": "vacation"})),
    )
    .await
    .unwrap();
    for outside in ["2030-04-30", "2030-05-04"] {
        let e = remove_tagged_range(&pool, sel(json!({"date": outside})))
            .await
            .unwrap_err();
        assert_eq!(e.code(), ErrorCode::NotFound, "{outside}");
    }
    let gone = remove_tagged_range(
        &pool,
        sel(json!({"date": "2030-05-03", "kind": "vacation"})),
    )
    .await
    .unwrap();
    assert_eq!(gone[0].id, r.id);

    add_tagged_range(
        &pool,
        range(json!({"start": "2030-06-01", "end": "2030-06-01", "kind": "vacation"})),
    )
    .await
    .unwrap();
}

#[tokio::test]
async fn overlapping_ranges_coexist_and_a_date_removes_every_one_it_covers() {
    let (_c, pool) = fresh_korg().await;
    for (s, e) in [("2030-08-01", "2030-08-10"), ("2030-08-05", "2030-08-20")] {
        add_tagged_range(
            &pool,
            range(json!({"start": s, "end": e, "kind": "vacation"})),
        )
        .await
        .unwrap();
    }
    let gone = remove_tagged_range(&pool, sel(json!({"date": "2030-08-07"})))
        .await
        .unwrap();
    assert_eq!(gone.len(), 2);
}

#[tokio::test]
async fn the_same_range_twice_is_a_conflict_naming_the_row() {
    let (_c, pool) = fresh_korg().await;
    let v =
        json!({"start": "2030-03-10", "end": "2030-03-12", "kind": "vacation", "label": "Trip"});
    let first = add_tagged_range(&pool, range(v.clone())).await.unwrap();
    let e = add_tagged_range(&pool, range(v)).await.unwrap_err();
    assert!(e.to_string().contains(&first.id.to_string()), "{e}");
    assert_eq!(e.code(), ErrorCode::Conflict);
}

#[tokio::test]
async fn bounds_and_kind_rules_are_invalid_input() {
    let (_c, pool) = fresh_korg().await;
    for bad in [
        json!({"start": "2030-03-10", "end": "2030-03-12", "kind": "off"}),
        json!({"start": "2030-03-12", "end": "2030-03-10", "kind": "vacation"}),
        json!({"start": "2030-03-10", "end": "2030-03-12", "kind": "vacation", "label": "x".repeat(32)}),
    ] {
        let e = add_tagged_range(&pool, range(bad.clone()))
            .await
            .unwrap_err();
        assert_eq!(e.code(), ErrorCode::InvalidInput, "{bad}");
    }
    // Characters, not bytes: 31 non-ASCII characters fit.
    add_tagged_range(
        &pool,
        range(
            json!({"start": "2030-03-10", "end": "2030-03-12", "kind": "vacation",
                     "label": "é".repeat(31)}),
        ),
    )
    .await
    .unwrap();
}

#[tokio::test]
async fn removing_nothing_or_ambiguously_is_refused() {
    let (_c, pool) = fresh_korg().await;
    // A tagged DAY on the date is not a range, and removing ranges leaves it.
    add_tagged_day(
        &pool,
        serde_json::from_value(json!({"date": "2030-03-10", "kind": "off"})).unwrap(),
    )
    .await
    .unwrap();
    for (bad, want) in [
        (json!({"id": 999}), ErrorCode::NotFound),
        (json!({"date": "2030-03-10"}), ErrorCode::NotFound),
        (json!({}), ErrorCode::InvalidInput),
        (
            json!({"id": 1, "date": "2030-03-10"}),
            ErrorCode::InvalidInput,
        ),
        (
            json!({"id": 1, "kind": "vacation"}),
            ErrorCode::InvalidInput,
        ),
        (
            json!({"date": "2030-03-10", "kind": "off"}),
            ErrorCode::InvalidInput,
        ),
    ] {
        let e = remove_tagged_range(&pool, sel(bad.clone()))
            .await
            .unwrap_err();
        assert_eq!(e.code(), want, "{bad}");
    }
    assert_eq!(list_tagged_days(&pool).await.unwrap().len(), 1);
}
