-- Add closure-critical status column to comicvine_issues
ALTER TABLE comicvine_issues ADD COLUMN is_closure_critical BOOLEAN NOT NULL DEFAULT FALSE;

-- Create index for efficient querying
CREATE INDEX idx_issues_closure_critical ON comicvine_issues (is_closure_critical);