-- Add standard UTM dimensions to existing ClickHouse installations.
ALTER TABLE events ADD COLUMN IF NOT EXISTS utm_source LowCardinality(String) DEFAULT '';
ALTER TABLE events ADD COLUMN IF NOT EXISTS utm_medium LowCardinality(String) DEFAULT '';
ALTER TABLE events ADD COLUMN IF NOT EXISTS utm_campaign String DEFAULT '';
ALTER TABLE events ADD COLUMN IF NOT EXISTS utm_content String DEFAULT '';
ALTER TABLE events ADD COLUMN IF NOT EXISTS utm_term String DEFAULT '';
