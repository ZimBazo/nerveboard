-- A card may only reference an issue in the same space, even during a move.
CREATE UNIQUE INDEX board_issue_key ON issues(id, space_id);

CREATE TABLE board_shapes (
    space_id uuid NOT NULL REFERENCES spaces(id) ON DELETE CASCADE,
    shape_id uuid NOT NULL,
    layer bigint GENERATED ALWAYS AS IDENTITY,
    author_id uuid REFERENCES users(id) ON DELETE SET NULL,
    -- Keep the ID after erasure so a late retry cannot resurrect the object.
    payload text CHECK (octet_length(payload) <= 262144),
    issue_id uuid GENERATED ALWAYS AS ((payload::jsonb #>> '{kind,issue_id}')::uuid) STORED,
    PRIMARY KEY (space_id, shape_id),
    CONSTRAINT board_issue_in_space FOREIGN KEY (issue_id, space_id)
        REFERENCES issues(id, space_id) ON DELETE CASCADE
);

CREATE INDEX board_layers ON board_shapes(space_id, layer) WHERE payload IS NOT NULL;
CREATE INDEX board_issue_cards ON board_shapes(issue_id, space_id) WHERE issue_id IS NOT NULL;
