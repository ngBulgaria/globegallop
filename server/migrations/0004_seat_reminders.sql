-- Seat reminders (M30 A2): one email when the hourly race's room opens, for those who asked when taking their seat.
-- The address is the only one the database ever holds, and only until that email is sent: the row is deleted then,
-- with the seat, or when the race is gone. backup.sh leaves this table's rows out of every backup.

CREATE TABLE seat_reminders (
    race_id BIGINT NOT NULL,
    account_id BIGINT NOT NULL,
    email TEXT NOT NULL,
    -- The site the seat was taken on, for the link (https://host).
    site TEXT NOT NULL,
    PRIMARY KEY (race_id, account_id),
    FOREIGN KEY (race_id, account_id) REFERENCES featured_seats (race_id, account_id) ON DELETE CASCADE
);
