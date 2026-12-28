ALTER TABLE project_alert_settings
    ADD COLUMN last_weekly_report_claimed_at TIMESTAMPTZ,
    ADD COLUMN last_monthly_report_claimed_at TIMESTAMPTZ;
