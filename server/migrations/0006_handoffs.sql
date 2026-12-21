-- One account on both sites (M30 C): a sign-in handed from one site to the other. The site you are signed in on
-- makes a one-time token for the other site, good for a minute; that site trades it for a session of its own.
-- Only the token's hash is kept. Never in a backup (backup.sh).
CREATE TABLE handoffs (
    token_hash BYTEA PRIMARY KEY,
    account_id BIGINT NOT NULL REFERENCES accounts (id) ON DELETE CASCADE,
    -- The host name of the site it may be used on.
    site TEXT NOT NULL,
    expires_at TIMESTAMPTZ NOT NULL
);
CREATE INDEX handoffs_expires ON handoffs (expires_at);
