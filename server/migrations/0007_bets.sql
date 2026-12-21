-- Play money and bets (M30 D): a wallet for every account that bets, its bets on the hourly races, and every coin
-- moved, one row each. Coins can't be bought, sold, sent or cashed out.

-- A seat gets a number of its own, so a bet can name the person in it (no account ids leave the server).
ALTER TABLE featured_seats ADD COLUMN id BIGINT GENERATED ALWAYS AS IDENTITY UNIQUE;

CREATE TABLE wallets (
    account_id BIGINT PRIMARY KEY REFERENCES accounts (id) ON DELETE CASCADE,
    coins BIGINT NOT NULL CHECK (coins >= 0),
    -- The day (UTC) it was last topped up, or made.
    topped_on DATE NOT NULL
);

CREATE TABLE bets (
    id BIGINT GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    account_id BIGINT NOT NULL REFERENCES accounts (id) ON DELETE CASCADE,
    race_id BIGINT NOT NULL REFERENCES featured_races (id) ON DELETE CASCADE,
    kind TEXT NOT NULL CHECK (kind IN ('win', 'top3', 'exact', 'h2h')),
    -- The runners, in the bet's order: 'h3' horse number 3, 's17' whoever sits in seat 17.
    picks TEXT[] NOT NULL,
    stake BIGINT NOT NULL CHECK (stake > 0),
    -- The coefficient, locked when the bet was made, in hundredths (250: 2.50).
    coef_x100 INTEGER NOT NULL CHECK (coef_x100 >= 100),
    state TEXT NOT NULL DEFAULT 'open' CHECK (state IN ('open', 'won', 'lost', 'refunded')),
    -- What came back: the winnings, the stake refunded, or 0.
    payout BIGINT NOT NULL DEFAULT 0,
    placed_at TIMESTAMPTZ NOT NULL,
    settled_at TIMESTAMPTZ
);
CREATE INDEX bets_race ON bets (race_id, state);
CREATE INDEX bets_account ON bets (account_id, id DESC);

-- Every coin moved: + in, - out.
CREATE TABLE ledger (
    id BIGINT GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    account_id BIGINT NOT NULL REFERENCES accounts (id) ON DELETE CASCADE,
    at TIMESTAMPTZ NOT NULL,
    amount BIGINT NOT NULL,
    reason TEXT NOT NULL CHECK (reason IN ('start', 'topup', 'bet', 'win', 'refund')),
    bet_id BIGINT REFERENCES bets (id) ON DELETE CASCADE
);
CREATE INDEX ledger_account ON ledger (account_id, id);
