-- The hourly race's horses (M30 B): the stable as the files in horses/ have it, copied in at every start. A horse
-- keeps its number for good; the races' results name it by number, so its record comes from there.

CREATE TABLE horses (
    number INTEGER PRIMARY KEY CHECK (number BETWEEN 1 AND 12),
    name TEXT NOT NULL,
    strategy TEXT NOT NULL,
    settings JSON NOT NULL,
    -- When its name, strategy or settings last changed.
    changed_at TIMESTAMPTZ NOT NULL DEFAULT now()
);
