-- The featured races' results one row each (records and leaderboards read these, not the JSON of every race), an
-- index an account's deletion needs, and no names of people in the races' JSON: a name is looked up when shown, so
-- it goes with its account.
-- A migration that has shipped is never edited: add the next number instead.

-- Filled from the results of the races so far when the server starts (Featured::keep_results).
CREATE TABLE featured_results (
    race_id BIGINT NOT NULL REFERENCES featured_races (id) ON DELETE CASCADE,
    -- From 1, in race order.
    place INTEGER NOT NULL,
    -- The horse's number; null: a person rode.
    horse INTEGER,
    -- The person's account; null: a horse, or the account is gone.
    account_id BIGINT REFERENCES accounts (id) ON DELETE SET NULL,
    PRIMARY KEY (race_id, place)
);
CREATE INDEX featured_results_horse ON featured_results (horse, race_id) WHERE horse IS NOT NULL;
CREATE INDEX featured_results_account ON featured_results (account_id, race_id) WHERE account_id IS NOT NULL;

-- Deleting an account deletes its bets, and each bet its ledger rows: found by this, not by reading the whole ledger.
CREATE INDEX ledger_bet ON ledger (bet_id);

UPDATE featured_races SET results = (
    SELECT json_agg(CASE WHEN l.line->>'account' IS NULL THEN l.line ELSE (l.line::jsonb - 'name')::json END ORDER BY l.n)
    FROM json_array_elements(results) WITH ORDINALITY AS l(line, n)
)
WHERE json_typeof(results) = 'array' AND json_array_length(results) > 0;

UPDATE featured_races SET field = jsonb_set(field::jsonb, '{seats}', (
    SELECT jsonb_agg(s.seat::jsonb - 'name' ORDER BY s.n)
    FROM json_array_elements(field->'seats') WITH ORDINALITY AS s(seat, n)
))::json
WHERE json_typeof(field->'seats') = 'array' AND json_array_length(field->'seats') > 0;
