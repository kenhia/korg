//! Tagged ranges — runs of dates on Ken's calendar card, drawn as one border
//! (WI 5241, migration 0040). The first kind is his vacation.
//!
//! A table beside `tagged_day`, not more rows in it; see the migration for why.
//! A range marks nothing `off`. This module stores and lists ranges and nothing
//! else: the publisher (`calfeed/`) reads `GET /api/tagged-ranges` and carries
//! every range that overlaps its window into `kdash:calendar`'s `ranges`.

use anyhow::Result;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use sqlx::PgPool;
use time::{Date, OffsetDateTime};

use crate::error::RepoError;
use crate::ops::schema;
use crate::vocab::TAGGED_RANGE_KINDS;

use super::common::{report_date_fmt, validate_status};
use super::TAGGED_DAY_LABEL_MAX;

/// The feed contract's label bound (kdashdata CD-30 addendum), the same 31 a
/// special day's name has; 0040's CHECK mirrors it.
pub const TAGGED_RANGE_LABEL_MAX: usize = TAGGED_DAY_LABEL_MAX;

#[derive(Debug, Clone, PartialEq, Eq, sqlx::FromRow, Serialize)]
pub struct TaggedRangeRow {
    pub id: i64,
    /// First date, inclusive, `YYYY-MM-DD`, America/Los_Angeles.
    #[serde(with = "report_date_fmt")]
    pub start: Date,
    /// Last date, inclusive, `YYYY-MM-DD`. Never before `start`.
    #[serde(with = "report_date_fmt")]
    pub end: Date,
    /// One of [`TAGGED_RANGE_KINDS`].
    pub kind: String,
    /// An optional name for the range; `None` when none was given.
    pub label: Option<String>,
    #[serde(with = "time::serde::rfc3339")]
    pub created: OffsetDateTime,
}

/// `add_tagged_range`.
#[derive(Debug, Clone, Deserialize, JsonSchema)]
pub struct NewTaggedRange {
    /// First date of the range, inclusive, `YYYY-MM-DD`, in Ken's local
    /// calendar (America/Los_Angeles).
    #[serde(with = "report_date_fmt")]
    #[schemars(schema_with = "schema::report_date")]
    pub start: Date,
    /// Last date of the range, inclusive, `YYYY-MM-DD`. The same as `start`
    /// for a one-day range; never before it.
    #[serde(with = "report_date_fmt")]
    #[schemars(schema_with = "schema::report_date")]
    pub end: Date,
    /// What the range is. `vacation` is the only kind so far.
    #[schemars(schema_with = "schema::tagged_range_kind")]
    pub kind: String,
    /// Optional name, at most 31 characters ("Winter break").
    #[serde(default)]
    #[schemars(schema_with = "schema::non_empty_opt")]
    pub label: Option<String>,
}

/// `remove_tagged_range` — by `id`, or every range covering `date`
/// (optionally narrowed by `kind`).
#[derive(Debug, Clone, Deserialize, JsonSchema)]
pub struct RemoveTaggedRange {
    /// One range, as `list_tagged_ranges` or `add_tagged_range` returned it.
    #[serde(default)]
    pub id: Option<i64>,
    /// Every range whose `start`..`end` includes this date, `YYYY-MM-DD`.
    #[serde(default, with = "report_date_fmt::option")]
    #[schemars(schema_with = "schema::optional_date")]
    pub date: Option<Date>,
    #[serde(default)]
    #[schemars(schema_with = "schema::tagged_range_kind_filter")]
    pub kind: Option<String>,
}

const COLUMNS: &str = "id, start_day AS start, end_day AS \"end\", kind, label, created";

/// Every range, by start date.
pub async fn list_tagged_ranges(pool: &PgPool) -> Result<Vec<TaggedRangeRow>> {
    Ok(sqlx::query_as::<_, TaggedRangeRow>(&format!(
        "SELECT {COLUMNS} FROM tagged_range ORDER BY start_day, end_day, id"
    ))
    .fetch_all(pool)
    .await?)
}

/// Add one range. The same range twice is `conflict`, naming the row that
/// exists. Overlapping a different range is allowed: the feed draws each.
pub async fn add_tagged_range(pool: &PgPool, new: NewTaggedRange) -> Result<TaggedRangeRow> {
    validate_status(&new.kind, &TAGGED_RANGE_KINDS, "kind")?;
    if new.end < new.start {
        return Err(RepoError::invalid(format!(
            "`end` {} is before `start` {}; a range runs forward, and a one-day range has \
             `end` equal to `start`",
            new.end, new.start
        ))
        .into());
    }
    let label = new
        .label
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());
    if let Some(l) = &label {
        let n = l.chars().count();
        if n > TAGGED_RANGE_LABEL_MAX {
            return Err(RepoError::invalid(format!(
                "`label` is {n} characters; the calendar feed allows at most \
                 {TAGGED_RANGE_LABEL_MAX}"
            ))
            .into());
        }
    }

    let inserted = sqlx::query_as::<_, TaggedRangeRow>(&format!(
        "INSERT INTO tagged_range (start_day, end_day, kind, label) VALUES ($1, $2, $3, $4) \
         ON CONFLICT DO NOTHING RETURNING {COLUMNS}"
    ))
    .bind(new.start)
    .bind(new.end)
    .bind(&new.kind)
    .bind(&label)
    .fetch_optional(pool)
    .await?;
    match inserted {
        Some(row) => Ok(row),
        None => {
            let id: i64 = sqlx::query_scalar(
                "SELECT id FROM tagged_range WHERE kind = $1 AND start_day = $2 \
                 AND end_day = $3 AND COALESCE(label, '') = COALESCE($4, '')",
            )
            .bind(&new.kind)
            .bind(new.start)
            .bind(new.end)
            .bind(&label)
            .fetch_one(pool)
            .await?;
            Err(RepoError::Conflict(format!("that range already exists as id {id}")).into())
        }
    }
}

/// Remove by id, or every range covering a date (narrowed by `kind`). Returns
/// what was removed; removing nothing is `not_found`, so a mistyped date is
/// not a silent success.
pub async fn remove_tagged_range(
    pool: &PgPool,
    sel: RemoveTaggedRange,
) -> Result<Vec<TaggedRangeRow>> {
    if let Some(k) = &sel.kind {
        validate_status(k, &TAGGED_RANGE_KINDS, "kind")?;
    }
    let removed = match (sel.id, sel.date) {
        (Some(id), None) => {
            if sel.kind.is_some() {
                return Err(RepoError::invalid("`kind` narrows a `date`, not an `id`").into());
            }
            sqlx::query_as::<_, TaggedRangeRow>(&format!(
                "DELETE FROM tagged_range WHERE id = $1 RETURNING {COLUMNS}"
            ))
            .bind(id)
            .fetch_all(pool)
            .await?
        }
        (None, Some(date)) => {
            sqlx::query_as::<_, TaggedRangeRow>(&format!(
                "DELETE FROM tagged_range \
                 WHERE ($2::text IS NULL OR kind = $2) AND start_day <= $1 AND end_day >= $1 \
                 RETURNING {COLUMNS}"
            ))
            .bind(date)
            .bind(&sel.kind)
            .fetch_all(pool)
            .await?
        }
        _ => {
            return Err(RepoError::invalid("pass exactly one of `id` or `date`").into());
        }
    };
    if removed.is_empty() {
        let what = match (sel.id, sel.date) {
            (Some(id), _) => format!("no tagged range with id {id}"),
            (_, Some(d)) => format!(
                "no {}range covers {d}",
                sel.kind.map(|k| format!("`{k}` ")).unwrap_or_default()
            ),
            _ => unreachable!(),
        };
        return Err(RepoError::not_found(what).into());
    }
    Ok(removed)
}
