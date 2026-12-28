ALTER TABLE project_alert_settings
    ADD COLUMN email_recipients TEXT[] NOT NULL DEFAULT '{}',
    ADD COLUMN weekly_email_report_enabled BOOLEAN NOT NULL DEFAULT FALSE,
    ADD COLUMN monthly_email_report_enabled BOOLEAN NOT NULL DEFAULT FALSE,
    ADD COLUMN last_weekly_email_report_period TEXT,
    ADD COLUMN last_monthly_email_report_period TEXT,
    ADD COLUMN last_weekly_email_report_claimed_at TIMESTAMPTZ,
    ADD COLUMN last_monthly_email_report_claimed_at TIMESTAMPTZ;

ALTER TABLE project_alert_settings
    DROP CONSTRAINT project_alert_settings_delivery_check;

ALTER TABLE project_alert_settings
    ADD CONSTRAINT project_alert_settings_delivery_check
    CHECK (
        (
            NOT (spike_enabled OR drop_enabled OR weekly_report_enabled OR monthly_report_enabled)
            OR webhook_url IS NOT NULL
        )
        AND (
            NOT (weekly_email_report_enabled OR monthly_email_report_enabled)
            OR cardinality(email_recipients) > 0
        )
    );
