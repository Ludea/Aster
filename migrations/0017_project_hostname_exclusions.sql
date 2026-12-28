ALTER TABLE project_internal_traffic_settings
    ADD COLUMN excluded_hostnames TEXT[] NOT NULL DEFAULT '{}';
