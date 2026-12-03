-- Accounts and their recovery codes.

CREATE TABLE accounts (
    id BIGINT GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    -- As typed.
    username TEXT NOT NULL,
    -- Lowercase, for uniqueness and lookups.
    username_key TEXT NOT NULL UNIQUE,
    password_hash TEXT NOT NULL,
    created_at TIMESTAMPTZ NOT NULL,
    login_failures INTEGER NOT NULL DEFAULT 0,
    login_locked_until TIMESTAMPTZ,
    recovery_failures INTEGER NOT NULL DEFAULT 0,
    recovery_locked_until TIMESTAMPTZ
);

CREATE TABLE recovery_codes (
    id BIGINT GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    account_id BIGINT NOT NULL REFERENCES accounts (id) ON DELETE CASCADE,
    code_hash TEXT NOT NULL,
    used BOOLEAN NOT NULL DEFAULT FALSE
);

CREATE INDEX recovery_codes_account_id ON recovery_codes (account_id);
