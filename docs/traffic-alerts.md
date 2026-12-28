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
  "webhook_url": "https://hooks.slack.com/services/..."
}
```

- Spike thresholds are integers from 1 to 1,000,000.
- Drop thresholds are integers from 0 to 1,000,000.
- The webhook must use the HTTPS Slack incoming-webhook host.
- A webhook URL is required while either alert is enabled.
- Settings are scoped to a project and cascade-delete with it.

The settings API persists alert preferences. Notification delivery and
cooldown evaluation are implemented by the alert worker separately; saving
settings alone does not send a notification.
