-- Accounts (optional email sign-in), their sessions and sign-in codes.
-- A migration that has shipped is never edited: add the next number instead.

-- Single values the server keeps for itself (the key for hashing emails, when
-- AUTH_SECRET is not set).
CREATE TABLE meta (
    key TEXT PRIMARY KEY,
    value BYTEA NOT NULL
);

CREATE TABLE accounts (
    id BIGINT GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    -- HMAC of the address; the address itself is never stored.
    email_hash BYTEA NOT NULL UNIQUE,
    display_name TEXT,
    -- The name as compared with others (lookalikes folded).
    name_key TEXT UNIQUE,
    -- The client's settings, kept as it sent them.
    settings JSON,
    created_at TIMESTAMPTZ NOT NULL,
    -- Ridden online, ever; knock-offs and falls.
    progress_m DOUBLE PRECISION NOT NULL DEFAULT 0,
    unseats BIGINT NOT NULL DEFAULT 0,
    falls BIGINT NOT NULL DEFAULT 0,
    -- Place among the players when they last left: 0 front to 1 back.
    place_share REAL
);
CREATE INDEX board_km ON accounts (progress_m DESC, id) WHERE name_key IS NOT NULL;
CREATE INDEX board_unseats ON accounts (unseats DESC, id) WHERE name_key IS NOT NULL;
CREATE INDEX board_falls ON accounts (falls DESC, id) WHERE name_key IS NOT NULL;

-- What each account did in the current week and month, by the day it began (UTC).
CREATE TABLE periods (
    span TEXT NOT NULL CHECK (span IN ('week', 'month')),
    started_on DATE NOT NULL,
    account_id BIGINT NOT NULL REFERENCES accounts (id) ON DELETE CASCADE,
    progress_m DOUBLE PRECISION NOT NULL,
    unseats BIGINT NOT NULL,
    falls BIGINT NOT NULL,
    PRIMARY KEY (span, started_on, account_id)
);
CREATE INDEX periods_account ON periods (account_id);

CREATE TABLE sessions (
    -- In the order they were made.
    id BIGINT GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    token_hash BYTEA NOT NULL UNIQUE,
    account_id BIGINT NOT NULL REFERENCES accounts (id) ON DELETE CASCADE,
    expires_at TIMESTAMPTZ NOT NULL
);
CREATE INDEX sessions_account ON sessions (account_id);

CREATE TABLE codes (
    email_hash BYTEA PRIMARY KEY,
    code_hash BYTEA NOT NULL,
    expires_at TIMESTAMPTZ NOT NULL,
    attempts INTEGER NOT NULL,
    sent_at TIMESTAMPTZ NOT NULL,
    -- Codes sent in the hour that began then.
    window_start TIMESTAMPTZ NOT NULL,
    window_count INTEGER NOT NULL
);
