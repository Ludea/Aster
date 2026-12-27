ALTER TABLE goals
    ADD COLUMN IF NOT EXISTS revenue_property TEXT;

ALTER TABLE goals
    ADD COLUMN IF NOT EXISTS currency_property TEXT;

ALTER TABLE goals
    DROP CONSTRAINT IF EXISTS goals_type_check;

ALTER TABLE goals
    ADD CONSTRAINT goals_type_check
    CHECK (goal_type IN ('event', 'pageview', 'revenue'));

ALTER TABLE goals
    DROP CONSTRAINT IF EXISTS goals_definition_check;

ALTER TABLE goals
    ADD CONSTRAINT goals_definition_check
    CHECK (
        (
            goal_type = 'event'
            AND event_name IS NOT NULL
            AND pathname IS NULL
            AND revenue_property IS NULL
            AND currency_property IS NULL
        )
        OR
        (
            goal_type = 'pageview'
            AND event_name IS NULL
            AND pathname IS NOT NULL
            AND revenue_property IS NULL
            AND currency_property IS NULL
        )
        OR
        (
            goal_type = 'revenue'
            AND event_name IS NOT NULL
            AND pathname IS NULL
            AND revenue_property IS NOT NULL
        )
    );
