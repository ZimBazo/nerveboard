ALTER TABLE issues
    ADD COLUMN assignee_id uuid,
    ADD CONSTRAINT issue_assignee_in_space
        FOREIGN KEY (space_id, assignee_id) REFERENCES space_members(space_id, user_id)
        ON DELETE SET NULL (assignee_id);

CREATE INDEX issues_by_assignee ON issues(space_id, assignee_id) WHERE assignee_id IS NOT NULL;

-- Member removal clears assignments through the foreign key. Invalidate
-- open editors for those issues just as a versioned PATCH would.
CREATE FUNCTION bump_issue_version_on_assignment() RETURNS trigger
LANGUAGE plpgsql AS $$
BEGIN
    NEW.version := OLD.version + 1;
    RETURN NEW;
END;
$$;

CREATE TRIGGER issue_assignment_version
    BEFORE UPDATE OF assignee_id ON issues
    FOR EACH ROW
    WHEN (OLD.assignee_id IS DISTINCT FROM NEW.assignee_id AND OLD.version = NEW.version)
    EXECUTE FUNCTION bump_issue_version_on_assignment();
