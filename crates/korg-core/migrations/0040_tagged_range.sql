-- 0040_tagged_range.sql — WI 5241, proposal korg:5244 (sprint 105).
--
-- Date ranges for Ken's calendar card, beside the tagged days of 0039. The
-- first use is his vacation, which kpidash outlines as one continuous
-- stair-step border (program korg:5246). The publisher (`calfeed/`) carries
-- every range that overlaps its window into `kdash:calendar`'s `ranges` field,
-- the CD-30 addendum kdashdata landed at 32f674a.
--
-- A NEW TABLE, not more rows in `tagged_day`. A range is a different fact: it
-- has two dates and no `yearly`, its kinds are not a day's kinds, and the feed
-- carries it in a different field. Folding it into `tagged_day` would mean a
-- nullable `end`, a CHECK that tied `end` to the new kind and forbade it on
-- the old two, and a list read whose rows mean two things. Two small tables
-- are cheaper than one table with a split personality. Not a node kind, for
-- 0039's reason unchanged: no comments, edges, lifecycle or searchable title.
-- Removal is a DELETE.
--
-- A range is INDEPENDENT of days off. It marks nothing `off`: that remains a
-- `tagged_day` row, and Ken deliberately chose the range alone for this
-- vacation.
--
-- Bounds mirror the feed contract: `kind` is the contract's closed enum
-- (`vacation`), a label is 1..31 characters, and `start_day <= end_day`, so a
-- stored row can never produce a range the panel's reader would skip. Ranges
-- may overlap (the contract draws each on its own). The feed's 16-range cap is
-- the publisher's to apply, not the table's: it caps what overlaps one window,
-- not what korg remembers.
--
-- `start_day`/`end_day`, not `start`/`end`: `END` is reserved in SQL. The wire
-- names are `start` and `end`, the contract's.
--
-- DDL ONLY. Ken's range is DATA, written after deploy through
-- `add_tagged_range`. It never appears in this repo.
--
-- ROLLBACK: `DROP TABLE tagged_range`. An older image never reads it; keeping
-- it across a rollback is harmless and saves re-seeding.
--
-- Re-appliable: every statement is guarded.

CREATE TABLE IF NOT EXISTS tagged_range (
    id BIGSERIAL PRIMARY KEY,
    -- Inclusive, America/Los_Angeles.
    start_day DATE NOT NULL,
    end_day DATE NOT NULL,
    kind TEXT NOT NULL
        CONSTRAINT tagged_range_kind_check CHECK (kind IN ('vacation')),
    label TEXT NULL
        CONSTRAINT tagged_range_label_len CHECK (label IS NULL OR char_length(label) BETWEEN 1 AND 31),
    created TIMESTAMPTZ NOT NULL DEFAULT now(),
    CONSTRAINT tagged_range_ordered CHECK (start_day <= end_day)
);

-- The same range twice is one range. `COALESCE` because NULL labels never
-- collide in a plain unique index.
CREATE UNIQUE INDEX IF NOT EXISTS tagged_range_unique
    ON tagged_range (kind, start_day, end_day, COALESCE(label, ''));

COMMENT ON TABLE tagged_range IS
    'Date ranges on Ken''s calendar card (WI 5241), published as kdash:calendar '
    '`ranges`. Inclusive start_day..end_day; independent of tagged_day `off`.';

-- Postcondition: structural only. A fresh install has no rows.
DO $$
BEGIN
    IF NOT EXISTS (SELECT 1 FROM information_schema.tables
                    WHERE table_name = 'tagged_range') THEN
        RAISE EXCEPTION 'tagged_range postcondition failed: table missing';
    END IF;
    IF NOT EXISTS (SELECT 1 FROM pg_indexes
                    WHERE indexname = 'tagged_range_unique') THEN
        RAISE EXCEPTION 'tagged_range postcondition failed: unique index missing';
    END IF;
END $$;
