-- What is kept of a featured race beside its results (M36). Neither names a person or an account: riders are told apart
-- by their place, and featured_results says whose place it was, until that account or its records are deleted.
-- A migration that has shipped is never edited: add the next number instead.

-- How each race went, rider by rider (server/src/summary.rs), for good.
CREATE TABLE featured_summaries (
    race_id BIGINT PRIMARY KEY REFERENCES featured_races (id) ON DELETE CASCADE,
    summary JSON NOT NULL
);

-- The last races, to be ridden again (shared/src/recording.rs): older ones are deleted. Never in a backup (backup.sh).
CREATE TABLE featured_recordings (
    race_id BIGINT PRIMARY KEY REFERENCES featured_races (id) ON DELETE CASCADE,
    -- How the game rode when it was made (golden.rs RIDING): under other rules it would go another way.
    riding BIGINT NOT NULL,
    data BYTEA NOT NULL
);
