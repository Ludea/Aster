ALTER TABLE project_alert_settings
    ADD COLUMN weekly_report_enabled BOOLEAN NOT NULL DEFAULT FALSE,
    ADD COLUMN monthly_report_enabled BOOLEAN NOT NULL DEFAULT FALSE,
    ADD COLUMN last_weekly_report_period TEXT,
    ADD COLUMN last_monthly_report_period TEXT;
