-- Spaces with the same prefix share a sequence only within their workspace.
CREATE TABLE issue_counters (
    workspace_id uuid NOT NULL REFERENCES workspaces(id) ON DELETE CASCADE,
    prefix text NOT NULL,
    last_number bigint NOT NULL CHECK (last_number > 0),
    PRIMARY KEY (workspace_id, prefix)
);

CREATE TABLE issues (
    id uuid PRIMARY KEY,
    workspace_id uuid NOT NULL,
    space_id uuid NOT NULL,
    key text NOT NULL,
    title text NOT NULL CHECK (length(btrim(title)) BETWEEN 1 AND 250),
    status text NOT NULL CHECK (status IN ('backlog', 'todo', 'in_progress', 'done')),
    start_date date CHECK (start_date BETWEEN DATE '0001-01-01' AND DATE '9999-12-31'),
    due_date date CHECK (due_date BETWEEN DATE '0001-01-01' AND DATE '9999-12-31'),
    version bigint NOT NULL DEFAULT 1 CHECK (version > 0),
    CHECK (start_date <= due_date),
    UNIQUE (workspace_id, key),
    FOREIGN KEY (workspace_id, space_id) REFERENCES spaces(workspace_id, id) ON DELETE CASCADE
);
CREATE INDEX issues_by_space ON issues(space_id, id);
