CREATE TABLE page_changes (
    page_id uuid NOT NULL REFERENCES pages(id) ON DELETE CASCADE,
    change_id uuid NOT NULL,
    revision bigint NOT NULL CHECK (revision > 0),
    author_id uuid REFERENCES users(id) ON DELETE SET NULL,
    update_data bytea NOT NULL CHECK (octet_length(update_data) > 0),
    created_at timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (page_id, change_id),
    UNIQUE (page_id, revision)
);
