-- Each account's Noise public key, registered at sign-up and replaced by
-- logging in or recovering from another device.

ALTER TABLE accounts
    ADD COLUMN public_key BYTEA CHECK (octet_length(public_key) = 32);
