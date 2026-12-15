ALTER TABLE pages ADD COLUMN archived boolean NOT NULL DEFAULT false;
ALTER TABLE issues ADD COLUMN archived boolean NOT NULL DEFAULT false;
