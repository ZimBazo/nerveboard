ALTER TABLE issues
    ADD COLUMN creation_actor uuid,
    ADD COLUMN creation_request uuid,
    ADD CHECK ((creation_actor IS NULL) = (creation_request IS NULL));

CREATE UNIQUE INDEX issues_by_creation_request
    ON issues(space_id, creation_actor, creation_request)
    WHERE creation_request IS NOT NULL;
