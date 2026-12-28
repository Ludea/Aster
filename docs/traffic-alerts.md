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
  "monthly_report_enabled": false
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
