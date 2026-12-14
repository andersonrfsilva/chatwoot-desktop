CREATE TABLE checkpoints (
    user_id INTEGER NOT NULL,
    account_id INTEGER NOT NULL,
    conversation_id INTEGER NOT NULL,
    cursor INTEGER NOT NULL,
    saved_at INTEGER NOT NULL DEFAULT (unixepoch()),
    UNIQUE (user_id, account_id, conversation_id)
) STRICT;
PRAGMA user_version = 1;
