use crate::ingestion::AppState;
use chrono::{Datelike, Duration as ChronoDuration, NaiveDate, Timelike, Utc, Weekday};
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

const REPORT_SUMMARY_QUERY: &str = r#"
SELECT
    countIf(event_name = 'pageview') AS pageviews,
    uniqCombined64If(distinct_id, event_name = 'pageview') AS visitors,
    count() AS events
FROM events
WHERE project_id = {project_id:UUID}
  AND device_type != 'bot'
  AND occurred_at >= toDateTime({from:String}, 'UTC')
  AND occurred_at < toDateTime({to:String}, 'UTC')
FORMAT JSONEachRow
"#;

const REPORT_TOP_PAGES_QUERY: &str = r#"
SELECT pathname AS value, count() AS pageviews
FROM events
WHERE project_id = {project_id:UUID}
  AND device_type != 'bot'
  AND event_name = 'pageview'
  AND occurred_at >= toDateTime({from:String}, 'UTC')
  AND occurred_at < toDateTime({to:String}, 'UTC')
GROUP BY pathname
ORDER BY pageviews DESC, value ASC
LIMIT 5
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
struct ReportSummary {
    pageviews: u64,
    visitors: u64,
    events: u64,
}

#[derive(Debug, Default, Deserialize)]
struct ReportPage {
    value: String,
    pageviews: u64,
}

struct ReportWindow<'a> {
    weekly: bool,
    period: &'a str,
    from: NaiveDate,
    to: NaiveDate,
}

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
        if let Err(error) = evaluate_project_alerts(state, alert.clone()).await {
            tracing::error!(%project_id, %error, "project traffic alert evaluation failed");
        }
        if let Err(error) = evaluate_scheduled_reports(state, &alert, Utc::now()).await {
            tracing::error!(%project_id, %error, "project scheduled report delivery failed");
        }
    }
    Ok(())
}

async fn evaluate_scheduled_reports(
    state: &AppState,
    alert: &aster_storage::ProjectAlertSettings,
    now: chrono::DateTime<Utc>,
) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    let slack_enabled = alert.weekly_report_enabled || alert.monthly_report_enabled;
    let email_enabled = alert.weekly_email_report_enabled || alert.monthly_email_report_enabled;
    if !slack_enabled && !email_enabled {
        return Ok(());
    }
    if now.hour() < 9 {
        return Ok(());
    }

    let today = now.date_naive();
    if let Some(webhook_url) = alert.webhook_url.as_deref() {
        if alert.weekly_report_enabled
            && let Some((from, to, period)) = weekly_report_range(today)
        {
            deliver_scheduled_report(
                state,
                alert.project_id,
                webhook_url,
                true,
                &period,
                from,
                to,
            )
            .await?;
        }

        if alert.monthly_report_enabled
            && let Some((from, to, period)) = monthly_report_range(today)
        {
            deliver_scheduled_report(
                state,
                alert.project_id,
                webhook_url,
                false,
                &period,
                from,
                to,
            )
            .await?;
        }
    }

    if email_enabled {
        let api_key = state.email_api_key.as_deref().ok_or_else(|| {
            std::io::Error::other(
                "scheduled email reports are enabled but ASTER_EMAIL_API_KEY is not configured",
            )
        })?;
        let from_address = state.email_from.as_deref().ok_or_else(|| {
            std::io::Error::other(
                "scheduled email reports are enabled but ASTER_EMAIL_FROM is not configured",
            )
        })?;
        if alert.weekly_email_report_enabled
            && let Some((from, to, period)) = weekly_report_range(today)
        {
            deliver_scheduled_email_report(
                state,
                alert,
                api_key,
                from_address,
                ReportWindow {
                    weekly: true,
                    period: &period,
                    from,
                    to,
                },
            )
            .await?;
        }

        if alert.monthly_email_report_enabled
            && let Some((from, to, period)) = monthly_report_range(today)
        {
            deliver_scheduled_email_report(
                state,
                alert,
                api_key,
                from_address,
                ReportWindow {
                    weekly: false,
                    period: &period,
                    from,
                    to,
                },
            )
            .await?;
        }
    }
    Ok(())
}

fn weekly_report_range(today: NaiveDate) -> Option<(NaiveDate, NaiveDate, String)> {
    if today.weekday() != Weekday::Mon {
        return None;
    }
    let from = today - ChronoDuration::days(7);
    let period = from.format("%Y-%m-%d").to_string();
    Some((from, today, period))
}

fn monthly_report_range(today: NaiveDate) -> Option<(NaiveDate, NaiveDate, String)> {
    if today.day() != 1 {
        return None;
    }
    let to = NaiveDate::from_ymd_opt(today.year(), today.month(), 1)?;
    let previous_month = to - ChronoDuration::days(1);
    let from = NaiveDate::from_ymd_opt(previous_month.year(), previous_month.month(), 1)?;
    let period = from.format("%Y-%m").to_string();
    Some((from, to, period))
}

async fn deliver_scheduled_email_report(
    state: &AppState,
    alert: &aster_storage::ProjectAlertSettings,
    api_key: &str,
    from_address: &str,
    window: ReportWindow<'_>,
) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    let ReportWindow {
        weekly,
        period,
        from,
        to,
    } = window;
    if !state
        .postgres
        .claim_email_report_delivery(alert.project_id, weekly, period)
        .await?
    {
        return Ok(());
    }

    let delivery: Result<(), Box<dyn std::error::Error + Send + Sync>> = async {
        let project_id_string = alert.project_id.to_string();
        let from_string = format!("{from} 00:00:00");
        let to_string = format!("{to} 00:00:00");
        let parameters = [
            ("project_id", project_id_string.as_str()),
            ("from", from_string.as_str()),
            ("to", to_string.as_str()),
        ];
        let mut summaries = state
            .clickhouse
            .query_json::<ReportSummary>(REPORT_SUMMARY_QUERY, &parameters)
            .await?;
        let summary = summaries.pop().unwrap_or_default();
        let pages = state
            .clickhouse
            .query_json::<ReportPage>(REPORT_TOP_PAGES_QUERY, &parameters)
            .await?;
        let label = if weekly { "Weekly" } else { "Monthly" };
        let subject = format!("Aster {label} analytics report — {from} to {to}");
        let top_pages_text = if pages.is_empty() {
            "No pageviews recorded.".to_owned()
        } else {
            pages
                .iter()
                .map(|page| format!("{} — {} pageviews", page.value, page.pageviews))
                .collect::<Vec<_>>()
                .join("\n")
        };
        let top_pages_html = if pages.is_empty() {
            "<li>No pageviews recorded.</li>".to_owned()
        } else {
            pages
                .iter()
                .map(|page| {
                    format!(
                        "<li><code>{}</code> — {} pageviews</li>",
                        escape_html(&page.value),
                        page.pageviews
                    )
                })
                .collect::<Vec<_>>()
                .join("\n")
        };
        let text = format!(
            "{label} Aster analytics report\nPeriod: {from} to {to} (end exclusive)\nPageviews: {}\nUnique visitors: {}\nEvents: {}\n\nTop pages\n{top_pages_text}",
            summary.pageviews, summary.visitors, summary.events
        );
        let html = format!(
            "<h1>{label} Aster analytics report</h1><p>Period: {from} to {to} (end exclusive)</p><ul><li>Pageviews: {}</li><li>Unique visitors: {}</li><li>Events: {}</li></ul><h2>Top pages</h2><ol>{top_pages_html}</ol>",
            summary.pageviews, summary.visitors, summary.events
        );
        state
            .clickhouse
            .send_email(
                api_key,
                from_address,
                &alert.email_recipients,
                &subject,
                &html,
                &text,
            )
            .await?;
        Ok(())
    }
    .await;

    if let Err(error) = delivery {
        state
            .postgres
            .release_email_report_delivery_claim(alert.project_id, weekly, period)
            .await?;
        return Err(error);
    }

    state
        .postgres
        .mark_email_report_sent(alert.project_id, weekly, period)
        .await?;
    Ok(())
}

fn escape_html(value: &str) -> String {
    value
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&#39;")
}

async fn deliver_scheduled_report(
    state: &AppState,
    project_id: uuid::Uuid,
    webhook_url: &str,
    weekly: bool,
    period: &str,
    from: NaiveDate,
    to: NaiveDate,
) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    if !state
        .postgres
        .claim_report_delivery(project_id, weekly, period)
        .await?
    {
        return Ok(());
    }

    let delivery: Result<(), Box<dyn std::error::Error + Send + Sync>> = async {
        let project_id_string = project_id.to_string();
        let from_string = format!("{from} 00:00:00");
        let to_string = format!("{to} 00:00:00");
        let parameters = [
            ("project_id", project_id_string.as_str()),
            ("from", from_string.as_str()),
            ("to", to_string.as_str()),
        ];
        let mut summaries = state
            .clickhouse
            .query_json::<ReportSummary>(REPORT_SUMMARY_QUERY, &parameters)
            .await?;
        let summary = summaries.pop().unwrap_or_default();
        let pages = state
            .clickhouse
            .query_json::<ReportPage>(REPORT_TOP_PAGES_QUERY, &parameters)
            .await?;
        let label = if weekly { "Weekly" } else { "Monthly" };
        let top_pages = if pages.is_empty() {
            "No pageviews recorded.".to_owned()
        } else {
            pages
                .iter()
                .map(|page| format!("{} — {} pageviews", page.value, page.pageviews))
                .collect::<Vec<_>>()
                .join("\n")
        };
        let payload = serde_json::json!({
            "text": format!(
                "*{label} Aster report* ({from} to {to}, end exclusive)\n*Pageviews:* {}  |  *Visitors:* {}  |  *Events:* {}\n*Top pages*\n{top_pages}",
                summary.pageviews, summary.visitors, summary.events
            ),
            "mrkdwn": false
        });
        state
            .clickhouse
            .post_slack_webhook(webhook_url, &payload)
            .await?;
        Ok(())
    }
    .await;

    if let Err(error) = delivery {
        state
            .postgres
            .release_report_delivery_claim(project_id, weekly, period)
            .await?;
        return Err(error);
    }

    state
        .postgres
        .mark_report_sent(project_id, weekly, period)
        .await?;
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
            if let Err(error) = state
                .clickhouse
                .post_slack_webhook(webhook_url, &payload)
                .await
            {
                state
                    .postgres
                    .release_alert_notification(alert.project_id, true)
                    .await?;
                return Err(Box::new(error));
            }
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
            if let Err(error) = state
                .clickhouse
                .post_slack_webhook(webhook_url, &payload)
                .await
            {
                state
                    .postgres
                    .release_alert_notification(alert.project_id, false)
                    .await?;
                return Err(Box::new(error));
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use uuid::Uuid;

    #[test]
    fn email_report_html_escapes_untrusted_page_paths() {
        assert_eq!(
            escape_html("<script>alert('x')</script>&\""),
            "&lt;script&gt;alert(&#39;x&#39;)&lt;/script&gt;&amp;&quot;"
        );
    }

    #[test]
    fn weekly_report_covers_the_previous_monday_to_monday() {
        let monday = NaiveDate::from_ymd_opt(2026, 12, 28).unwrap();
        let (from, to, period) = weekly_report_range(monday).unwrap();
        assert_eq!(from.to_string(), "2026-12-21");
        assert_eq!(to.to_string(), "2026-12-28");
        assert_eq!(period, "2026-12-21");
        assert!(weekly_report_range(monday + ChronoDuration::days(1)).is_none());
    }

    #[test]
    fn monthly_report_handles_year_boundaries() {
        let first = NaiveDate::from_ymd_opt(2027, 1, 1).unwrap();
        let (from, to, period) = monthly_report_range(first).unwrap();
        assert_eq!(from.to_string(), "2026-12-01");
        assert_eq!(to.to_string(), "2027-01-01");
        assert_eq!(period, "2026-12");
        assert!(monthly_report_range(first + ChronoDuration::days(1)).is_none());
    }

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
