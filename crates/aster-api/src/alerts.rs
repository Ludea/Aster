use crate::ingestion::AppState;
use serde::Deserialize;
use std::time::Duration;

const SPIKE_QUERY: &str = r#"
SELECT uniqCombined64(distinct_id) AS visitors
FROM events
WHERE project_id = {project_id:UUID}
  AND event_name = 'pageview'
  AND device_type != 'bot'
  AND occurred_at >= now() - INTERVAL 5 MINUTE
FORMAT JSONEachRow
"#;

const DROP_QUERY: &str = r#"
SELECT uniqCombined64(distinct_id) AS visitors
FROM events
WHERE project_id = {project_id:UUID}
  AND event_name = 'pageview'
  AND device_type != 'bot'
  AND occurred_at >= now() - INTERVAL 12 HOUR
FORMAT JSONEachRow
"#;

#[derive(Debug, Default, Deserialize)]
struct VisitorCount {
    visitors: u64,
}

pub async fn run_worker(state: AppState) {
    let mut ticker = tokio::time::interval(Duration::from_secs(60));
    loop {
        ticker.tick().await;
        if let Err(error) = evaluate_alerts(&state).await {
            tracing::error!(%error, "traffic alert evaluation failed");
        }
    }
}

async fn evaluate_alerts(state: &AppState) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    let settings = state.postgres.list_enabled_project_alert_settings().await?;
    for alert in settings {
        let project_id = alert.project_id;
        if let Err(error) = evaluate_project_alerts(state, alert).await {
            tracing::error!(%project_id, %error, "project traffic alert evaluation failed");
        }
    }
    Ok(())
}

async fn evaluate_project_alerts(
    state: &AppState,
    alert: aster_storage::ProjectAlertSettings,
) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    let Some(webhook_url) = alert.webhook_url.as_deref() else {
        return Ok(());
    };
    let project_id = alert.project_id.to_string();
    let parameters = [("project_id", project_id.as_str())];

    if alert.spike_enabled {
        let mut rows = state
            .clickhouse
            .query_json::<VisitorCount>(SPIKE_QUERY, &parameters)
            .await?;
        let visitors = rows.pop().unwrap_or_default().visitors;
        if visitors >= alert.spike_threshold as u64
            && state
                .postgres
                .mark_alert_notified(alert.project_id, true)
                .await?
        {
            let payload = serde_json::json!({
                "text": format!(
                    ":chart_with_upwards_trend: Aster traffic spike for project {project_id}: {visitors} unique visitors in the last 5 minutes (threshold: {}).",
                    alert.spike_threshold
                )
            });
            state
                .clickhouse
                .post_slack_webhook(webhook_url, &payload)
                .await?;
        }
    }

    if alert.drop_enabled {
        let mut rows = state
            .clickhouse
            .query_json::<VisitorCount>(DROP_QUERY, &parameters)
            .await?;
        let visitors = rows.pop().unwrap_or_default().visitors;
        if visitors <= alert.drop_threshold as u64
            && state
                .postgres
                .mark_alert_notified(alert.project_id, false)
                .await?
        {
            let payload = serde_json::json!({
                "text": format!(
                    ":chart_with_downwards_trend: Aster traffic drop for project {project_id}: {visitors} unique visitors in the last 12 hours (threshold: {}).",
                    alert.drop_threshold
                )
            });
            state
                .clickhouse
                .post_slack_webhook(webhook_url, &payload)
                .await?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use uuid::Uuid;

    #[test]
    fn visitor_queries_use_distinct_real_visitors_and_exclude_bots() {
        for query in [SPIKE_QUERY, DROP_QUERY] {
            assert!(query.contains("uniqCombined64(distinct_id)"));
            assert!(query.contains("device_type != 'bot'"));
            assert!(query.contains("event_name = 'pageview'"));
        }
        assert!(SPIKE_QUERY.contains("INTERVAL 5 MINUTE"));
        assert!(DROP_QUERY.contains("INTERVAL 12 HOUR"));
    }

    #[test]
    fn alert_worker_is_project_scoped() {
        assert!(SPIKE_QUERY.contains("{project_id:UUID}"));
        assert!(DROP_QUERY.contains("{project_id:UUID}"));
    }

    #[test]
    fn project_id_is_a_uuid() {
        let id = Uuid::new_v4();
        assert_eq!(id.to_string().parse::<Uuid>().unwrap(), id);
    }
}
