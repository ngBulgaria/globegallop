-- Consent to be shown on airace.fun (M30): a seat in the hourly race is taken only by someone who agreed that their
-- display name and hourly-race record are shown there. When they agreed; null: never (no seat).

ALTER TABLE accounts ADD COLUMN shown_on_airace_at TIMESTAMPTZ;
