ALTER TABLE goals
    ADD COLUMN IF NOT EXISTS goal_type TEXT NOT NULL DEFAULT 'event';

ALTER TABLE goals
    ALTER COLUMN event_name DROP NOT NULL;

ALTER TABLE goals
    ADD COLUMN IF NOT EXISTS pathname TEXT;

ALTER TABLE goals
    ADD CONSTRAINT goals_type_check
    CHECK (goal_type IN ('event', 'pageview'));

ALTER TABLE goals
    ADD CONSTRAINT goals_definition_check
    CHECK (
        (goal_type = 'event' AND event_name IS NOT NULL AND pathname IS NULL)
        OR
        (goal_type = 'pageview' AND event_name IS NULL AND pathname IS NOT NULL)
    );
