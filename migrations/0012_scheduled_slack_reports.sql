ALTER TABLE project_alert_settings
    ADD COLUMN weekly_report_enabled BOOLEAN NOT NULL DEFAULT FALSE,
    ADD COLUMN monthly_report_enabled BOOLEAN NOT NULL DEFAULT FALSE,
    ADD COLUMN last_weekly_report_period TEXT,
    ADD COLUMN last_monthly_report_period TEXT;

ALTER TABLE project_alert_settings
    ADD CONSTRAINT project_alert_settings_delivery_check
    CHECK (
        NOT (spike_enabled OR drop_enabled OR weekly_report_enabled OR monthly_report_enabled)
        OR webhook_url IS NOT NULL
    );
