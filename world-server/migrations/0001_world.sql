-- The world's map: one world row, its chunks, and its colonists. Chunk
-- and colonist data are the sim's save records (a format version byte,
-- then the encoded data). u64 values are stored in BIGINT with the same
-- bits.

CREATE TABLE world (
    -- Only one row.
    id BOOLEAN PRIMARY KEY DEFAULT TRUE CHECK (id),
    seed BIGINT NOT NULL,
    width INTEGER NOT NULL,
    height INTEGER NOT NULL,
    tick BIGINT NOT NULL,
    -- Random numbers, the next colonist id, pending commands, the path
    -- search queue.
    state BYTEA NOT NULL
);

CREATE TABLE chunks (
    -- In chunks.
    x INTEGER NOT NULL,
    y INTEGER NOT NULL,
    tiles BYTEA NOT NULL,
    PRIMARY KEY (x, y)
);

CREATE TABLE colonists (
    id BIGINT PRIMARY KEY,
    record BYTEA NOT NULL
);
