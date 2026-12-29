# Traffic alert settings

Aster stores per-project traffic alert thresholds and a Slack incoming webhook.
The settings are managed with the control-plane admin token; a project analytics
read key cannot modify notification destinations.

## Read settings

```http
GET /api/v1/admin/projects/{project_id}/alerts
Authorization: Bearer $ASTER_ADMIN_TOKEN
```

A project without saved settings returns the defaults: spike and drop alerts are
disabled, the spike threshold is 10 active visitors, and the 12-hour drop
threshold is 1 unique visitor.

## Update settings

```http
PUT /api/v1/admin/projects/{project_id}/alerts
Authorization: Bearer $ASTER_ADMIN_TOKEN
Content-Type: application/json

{
  "spike_enabled": true,
  "spike_threshold": 10,
  "drop_enabled": true,
  "drop_threshold": 1,
  "webhook_url": "https://hooks.slack.com/services/...",
  "weekly_report_enabled": true,
  "monthly_report_enabled": false,
  "email_recipients": ["analytics@example.com"],
  "weekly_email_report_enabled": true,
  "monthly_email_report_enabled": false
}
```

- Spike thresholds are integers from 1 to 1,000,000.
- Drop thresholds are integers from 0 to 1,000,000.
- The webhook must use the HTTPS Slack incoming-webhook host.
- A webhook URL is required while an alert or scheduled report is enabled.
- Settings are scoped to a project and cascade-delete with it.

The API persists alert preferences. A background worker checks each enabled
project once per minute: spike alerts use unique pageview visitors in the last
five minutes, and drop alerts use unique pageview visitors in the last twelve
hours. Slack notifications are suppressed for twelve hours per alert type and
project. The worker starts with the API process; no separate scheduler is needed.

## Scheduled reports

Set `weekly_report_enabled` to receive the previous Monday-to-Monday
summary on Mondays, or `monthly_report_enabled` to receive the previous
calendar month's summary on the first day of each month. The worker sends
reports from 09:00 UTC onward on the scheduled day. Each report includes
pageviews, unique visitors, total events and the top five pages.

The same Slack incoming webhook is used for reports and traffic alerts.
Delivery periods are recorded per project, so repeated worker runs and
multiple API replicas do not send the same report twice. The reporting
window's end date is exclusive.

## Scheduled email reports

Aster can deliver the same weekly and monthly analytics summaries by email
through the Resend API. Configure both environment variables on the API
service:

- `ASTER_EMAIL_API_KEY`: Resend API key.
- `ASTER_EMAIL_FROM`: verified sender address, optionally with a display name
  (for example, `Aster <analytics@example.com>`).

Both variables must be set together. The API key is never stored in PostgreSQL;
only the project recipient addresses and delivery preferences are persisted.
The API sends over HTTPS to the fixed Resend endpoint.

Set `email_recipients` to up to 20 addresses and enable
`weekly_email_report_enabled` and/or `monthly_email_report_enabled`.
Email reports are sent on the same schedule and contain the same metrics as
Slack reports. Email delivery has independent per-project period claims, so
enabling both channels sends one report to each channel. Failed provider
requests release the claim for retry; abandoned claims expire after five
minutes. The Resend API must accept the request for the period to be marked
as delivered.

Email report settings can be managed with the same admin endpoint as Slack
settings. Omitting `email_recipients` or either email-enabled flag preserves
the existing value; pass an empty recipient array to clear the list when
email reports are disabled.


## Dashboard notification settings

Project Owners, Admins and Editors can manage traffic alerts and scheduled
reports from **Report settings** in the authenticated dashboard. The dashboard
uses the signed-in OIDC session; a project read key or a shared dashboard link
cannot change notification destinations.

The panel supports Slack spike/drop alerts, weekly and monthly Slack reports,
and weekly/monthly email reports. Clearing the Slack webhook removes the stored
destination when all Slack alert and report options are disabled. Email
recipients can be entered one per line; the API validates and de-duplicates
addresses before saving.
