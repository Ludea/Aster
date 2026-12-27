-- Store browser and operating-system versions for visitor reports.
ALTER TABLE events ADD COLUMN IF NOT EXISTS browser_version LowCardinality(String) DEFAULT '';
ALTER TABLE events ADD COLUMN IF NOT EXISTS operating_system_version LowCardinality(String) DEFAULT '';
