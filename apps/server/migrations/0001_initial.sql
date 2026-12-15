CREATE TABLE users (
    id uuid PRIMARY KEY,
    email text NOT NULL UNIQUE CHECK (email = lower(email) AND length(email) BETWEEN 3 AND 254),
    display_name text NOT NULL CHECK (length(btrim(display_name)) BETWEEN 1 AND 100),
    password_hash text NOT NULL
);

CREATE TABLE sessions (
    token_hash bytea PRIMARY KEY CHECK (octet_length(token_hash) = 32),
    user_id uuid NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    created_at timestamptz NOT NULL DEFAULT now(),
    expires_at timestamptz NOT NULL DEFAULT now() + interval '30 days'
);
CREATE INDEX sessions_user_expiry ON sessions(user_id, expires_at);

CREATE TABLE workspaces (
    id uuid PRIMARY KEY,
    name text NOT NULL CHECK (length(btrim(name)) BETWEEN 1 AND 100)
);

CREATE TABLE workspace_members (
    workspace_id uuid NOT NULL REFERENCES workspaces(id) ON DELETE CASCADE,
    user_id uuid NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    role text NOT NULL CHECK (role IN ('owner', 'admin', 'member', 'viewer')),
    PRIMARY KEY (workspace_id, user_id)
);
CREATE UNIQUE INDEX workspace_owner ON workspace_members(workspace_id) WHERE role = 'owner';
CREATE INDEX workspaces_for_user ON workspace_members(user_id, workspace_id);

CREATE TABLE spaces (
    id uuid PRIMARY KEY,
    workspace_id uuid NOT NULL REFERENCES workspaces(id) ON DELETE CASCADE,
    name text NOT NULL CHECK (length(btrim(name)) BETWEEN 1 AND 100),
    UNIQUE (workspace_id, id)
);

-- Both foreign keys share workspace_id. A space grant requires membership in
-- that same workspace, and is removed when that membership ends.
CREATE TABLE space_members (
    workspace_id uuid NOT NULL,
    space_id uuid NOT NULL,
    user_id uuid NOT NULL,
    role text NOT NULL CHECK (role IN ('owner', 'admin', 'member', 'viewer')),
    PRIMARY KEY (space_id, user_id),
    FOREIGN KEY (workspace_id, space_id) REFERENCES spaces(workspace_id, id) ON DELETE CASCADE,
    FOREIGN KEY (workspace_id, user_id) REFERENCES workspace_members(workspace_id, user_id) ON DELETE CASCADE
);
CREATE UNIQUE INDEX space_owner ON space_members(space_id) WHERE role = 'owner';
CREATE INDEX spaces_for_member ON space_members(workspace_id, user_id, space_id);

CREATE TABLE pages (
    id uuid PRIMARY KEY,
    space_id uuid NOT NULL REFERENCES spaces(id) ON DELETE CASCADE,
    title text NOT NULL CHECK (length(btrim(title)) BETWEEN 1 AND 250),
    revision bigint NOT NULL DEFAULT 0 CHECK (revision >= 0),
    snapshot bytea NOT NULL DEFAULT ''::bytea
);
CREATE INDEX pages_by_space ON pages(space_id, id);
