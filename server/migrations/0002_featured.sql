-- The hourly race (M30 A): the schedule of races, one at the top of every hour, and the seats people take in them.
-- A migration that has shipped is never edited: add the next number instead.

CREATE TABLE featured_races (
    id BIGINT GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    starts_at TIMESTAMPTZ NOT NULL UNIQUE,
    laps INTEGER NOT NULL,
    lap_km INTEGER NOT NULL,
    -- The track's; secret until the race starts.
    seed BIGINT NOT NULL,
    -- planned (seats open), fixed (10 min before: the field is set), running, over (results in), void (didn't run
    -- or didn't end: the server was away).
    state TEXT NOT NULL DEFAULT 'planned' CHECK (state IN ('planned', 'fixed', 'running', 'over', 'void')),
    -- Once fixed: which horses ride, who sits in whose place, which horses made way.
    field JSON,
    results JSON
);
CREATE INDEX featured_races_state ON featured_races (state, starts_at);

CREATE TABLE featured_seats (
    race_id BIGINT NOT NULL REFERENCES featured_races (id) ON DELETE CASCADE,
    account_id BIGINT NOT NULL REFERENCES accounts (id) ON DELETE CASCADE,
    taken_at TIMESTAMPTZ NOT NULL,
    PRIMARY KEY (race_id, account_id)
);
CREATE INDEX featured_seats_account ON featured_seats (account_id);
