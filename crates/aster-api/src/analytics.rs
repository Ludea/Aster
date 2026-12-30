use crate::{auth::bearer_token, ingestion::AppState};
use axum::{
    Json,
    extract::{Path, Query, State},
    http::{HeaderMap, StatusCode},
    response::{IntoResponse, Response},
};
use chrono::{DateTime, Datelike, Duration, NaiveDate, TimeZone, Utc};
use chrono_tz::Tz;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap};
use uuid::Uuid;

const SUMMARY_QUERY: &str = r#"
WITH
session_metrics AS (
    SELECT
        session_id,
        count() AS pageviews,
        dateDiff('second', min(occurred_at), max(occurred_at)) AS duration_seconds
    FROM events FINAL
    WHERE project_id = {project_id:UUID}
      AND device_type != 'bot'
      AND ({device:String} = '' OR device_type = {device:String})
  AND ({browser:String} = '' OR browser = {browser:String})
  AND ({os:String} = '' OR operating_system = {os:String})
  AND ({source:String} = '' OR referrer_source = {source:String})
  AND ({campaign:String} = '' OR utm_campaign = {campaign:String})
  AND ({pathname:String} = '' OR pathname = {pathname:String})
  AND ({country:String} = '' OR country_code = {country:String})
  AND ({region:String} = '' OR region = {region:String})
  AND ({city:String} = '' OR city = {city:String})
      AND occurred_at >= toDateTime({from:Date}, {timezone:String})
      AND occurred_at < toDateTime({to:Date}, {timezone:String}) + INTERVAL 1 DAY
      AND event_name = 'pageview'
      AND session_id IS NOT NULL
      AND session_id != ''
    GROUP BY session_id
),
session_summary AS (
    SELECT
        count() AS sessions,
        ifNull(avg(pageviews), 0) AS views_per_visit,
        if(count() = 0, 0, countIf(pageviews = 1) / count()) AS bounce_rate,
        ifNull(avg(duration_seconds), 0) AS visit_duration
    FROM session_metrics
)
SELECT
    count() AS events,
    countIf(event_name = 'pageview') AS pageviews,
    uniqCombined64If(distinct_id, event_name = 'pageview') AS visitors,
    any(session_summary.sessions) AS sessions,
    any(session_summary.views_per_visit) AS views_per_visit,
    any(session_summary.bounce_rate) AS bounce_rate,
    any(session_summary.visit_duration) AS visit_duration
FROM events FINAL
CROSS JOIN session_summary
WHERE project_id = {project_id:UUID}
  AND device_type != 'bot'
  AND ({device:String} = '' OR device_type = {device:String})
  AND ({browser:String} = '' OR browser = {browser:String})
  AND ({os:String} = '' OR operating_system = {os:String})
  AND ({source:String} = '' OR referrer_source = {source:String})
  AND ({campaign:String} = '' OR utm_campaign = {campaign:String})
  AND ({pathname:String} = '' OR pathname = {pathname:String})
  AND ({country:String} = '' OR country_code = {country:String})
  AND ({region:String} = '' OR region = {region:String})
  AND ({city:String} = '' OR city = {city:String})
  AND occurred_at >= toDateTime({from:Date}, {timezone:String})
  AND occurred_at < toDateTime({to:Date}, {timezone:String}) + INTERVAL 1 DAY
FORMAT JSONEachRow
"#;

const REALTIME_SUMMARY_QUERY: &str = r#"
SELECT
    uniqCombined64If(distinct_id, event_name = 'pageview') AS active_visitors,
    countIf(event_name = 'pageview') AS pageviews
FROM events FINAL
WHERE project_id = {project_id:UUID}
  AND device_type != 'bot'
  AND occurred_at >= now() - INTERVAL 5 MINUTE
FORMAT JSONEachRow
"#;

const REALTIME_PAGES_QUERY: &str = r#"
SELECT
    pathname AS value,
    count() AS pageviews,
    uniqCombined64(distinct_id) AS visitors,
    uniqCombined64If(session_id, session_id != '') AS visits,
    round(count() / sum(count()) OVER () * 100, 1) AS share
FROM events FINAL
WHERE project_id = {project_id:UUID}
  AND device_type != 'bot'
  AND event_name = 'pageview'
  AND occurred_at >= now() - INTERVAL 5 MINUTE
GROUP BY pathname
ORDER BY pageviews DESC, value ASC
LIMIT 10
FORMAT JSONEachRow
"#;

const REALTIME_SOURCES_QUERY: &str = r#"
SELECT
    referrer_source AS value,
    count() AS pageviews,
    uniqCombined64(distinct_id) AS visitors,
    uniqCombined64If(session_id, session_id != '') AS visits,
    round(count() / sum(count()) OVER () * 100, 1) AS share
FROM events FINAL
WHERE project_id = {project_id:UUID}
  AND device_type != 'bot'
  AND event_name = 'pageview'
  AND referrer_source != ''
  AND occurred_at >= now() - INTERVAL 5 MINUTE
GROUP BY referrer_source
ORDER BY pageviews DESC, value ASC
LIMIT 10
FORMAT JSONEachRow
"#;

const TIMESERIES_QUERY: &str = r#"
SELECT
    toString(toDate(occurred_at, {timezone:String})) AS date,
    countIf(event_name = 'pageview') AS pageviews,
    uniqCombined64If(distinct_id, event_name = 'pageview') AS visitors
FROM events FINAL
WHERE project_id = {project_id:UUID}
  AND device_type != 'bot'
  AND ({device:String} = '' OR device_type = {device:String})
  AND ({browser:String} = '' OR browser = {browser:String})
  AND ({os:String} = '' OR operating_system = {os:String})
  AND ({source:String} = '' OR referrer_source = {source:String})
  AND ({campaign:String} = '' OR utm_campaign = {campaign:String})
  AND ({pathname:String} = '' OR pathname = {pathname:String})
  AND ({country:String} = '' OR country_code = {country:String})
  AND ({region:String} = '' OR region = {region:String})
  AND ({city:String} = '' OR city = {city:String})
  AND occurred_at >= toDateTime({from:Date}, {timezone:String})
  AND occurred_at < toDateTime({to:Date}, {timezone:String}) + INTERVAL 1 DAY
GROUP BY toDate(occurred_at, {timezone:String})
ORDER BY toDate(occurred_at, {timezone:String})
FORMAT JSONEachRow
"#;

const TIMESERIES_HOURLY_QUERY: &str = r#"
SELECT
    toString(toUnixTimestamp(toStartOfHour(occurred_at, 'UTC'))) AS date,
    countIf(event_name = 'pageview') AS pageviews,
    uniqCombined64If(distinct_id, event_name = 'pageview') AS visitors
FROM events FINAL
WHERE project_id = {project_id:UUID}
  AND device_type != 'bot'
  AND ({device:String} = '' OR device_type = {device:String})
  AND ({browser:String} = '' OR browser = {browser:String})
  AND ({os:String} = '' OR operating_system = {os:String})
  AND ({source:String} = '' OR referrer_source = {source:String})
  AND ({campaign:String} = '' OR utm_campaign = {campaign:String})
  AND ({pathname:String} = '' OR pathname = {pathname:String})
  AND ({country:String} = '' OR country_code = {country:String})
  AND ({region:String} = '' OR region = {region:String})
  AND ({city:String} = '' OR city = {city:String})
  AND occurred_at >= toDateTime({from:Date}, {timezone:String})
  AND occurred_at < toDateTime(addDays({to:Date}, 1), {timezone:String})
GROUP BY toStartOfHour(occurred_at, 'UTC')
ORDER BY toStartOfHour(occurred_at, 'UTC')
FORMAT JSONEachRow
"#;

const RETENTION_COHORTS_QUERY: &str = r#"
WITH first_seen AS (
    SELECT distinct_id, min(occurred_at) AS first_seen_at
    FROM events FINAL
    WHERE project_id = {project_id:UUID}
      AND event_name = 'pageview'
      AND device_type != 'bot'
      AND distinct_id != ''
    GROUP BY distinct_id
), cohort_users AS (
    SELECT distinct_id, toStartOfWeek(first_seen_at, 1, {timezone:String}) AS cohort_week
    FROM first_seen
    WHERE first_seen_at >= toDateTime({from:Date}, {timezone:String})
      AND first_seen_at < toDateTime(addDays({to:Date}, 1), {timezone:String})
), cohort_sizes AS (
    SELECT cohort_week, count() AS cohort_size
    FROM cohort_users GROUP BY cohort_week
), activity AS (
    SELECT distinct_id, toStartOfWeek(occurred_at, 1, {timezone:String}) AS activity_week
    FROM events FINAL
    WHERE project_id = {project_id:UUID}
      AND event_name = 'pageview'
      AND device_type != 'bot'
      AND distinct_id != ''
      AND ({device:String} = '' OR device_type = {device:String})
      AND ({browser:String} = '' OR browser = {browser:String})
      AND ({os:String} = '' OR operating_system = {os:String})
      AND ({source:String} = '' OR referrer_source = {source:String})
      AND ({campaign:String} = '' OR utm_campaign = {campaign:String})
      AND ({pathname:String} = '' OR pathname = {pathname:String})
      AND ({country:String} = '' OR country_code = {country:String})
      AND ({region:String} = '' OR region = {region:String})
      AND ({city:String} = '' OR city = {city:String})
      AND occurred_at >= toStartOfWeek(toDateTime({from:Date}, {timezone:String}), 1, {timezone:String})
      AND occurred_at < toDateTime(addDays({to:Date}, 1), {timezone:String})
    GROUP BY distinct_id, activity_week
), cohort_periods AS (
    SELECT cohort_week, arrayJoin(range(0, 13)) AS period FROM cohort_sizes
)
SELECT
    toString(cohort_week) AS cohort,
    period,
    any(cohort_size) AS cohort_size,
    countIf(activity.distinct_id != '') AS visitors,
    round(visitors / cohort_size * 100, 1) AS retention_rate
FROM cohort_periods
INNER JOIN cohort_sizes USING (cohort_week)
INNER JOIN cohort_users USING (cohort_week)
LEFT JOIN activity
    ON activity.distinct_id = cohort_users.distinct_id
   AND activity.activity_week = addWeeks(cohort_week, period)
WHERE addWeeks(cohort_week, period) <= toStartOfWeek(toDateTime({to:Date}, {timezone:String}), 1, {timezone:String})
GROUP BY cohort_week, period
ORDER BY cohort_week DESC, period ASC
FORMAT JSONEachRow
"#;

const NEW_RETURNING_VISITORS_QUERY: &str = r#"
WITH first_seen AS (
    SELECT distinct_id, min(occurred_at) AS first_seen_at
    FROM events FINAL
    WHERE project_id = {project_id:UUID}
      AND event_name = 'pageview'
      AND device_type != 'bot'
      AND distinct_id != ''
    GROUP BY distinct_id
), period_visitors AS (
    SELECT distinct_id
    FROM events FINAL
    WHERE project_id = {project_id:UUID}
      AND event_name = 'pageview'
      AND device_type != 'bot'
      AND distinct_id != ''
      AND ({device:String} = '' OR device_type = {device:String})
      AND ({browser:String} = '' OR browser = {browser:String})
      AND ({os:String} = '' OR operating_system = {os:String})
      AND ({source:String} = '' OR referrer_source = {source:String})
      AND ({campaign:String} = '' OR utm_campaign = {campaign:String})
      AND ({pathname:String} = '' OR pathname = {pathname:String})
      AND ({country:String} = '' OR country_code = {country:String})
      AND ({region:String} = '' OR region = {region:String})
  AND ({city:String} = '' OR city = {city:String})
      AND occurred_at >= toDateTime({from:Date}, {timezone:String})
      AND occurred_at < toDateTime({to:Date}, {timezone:String}) + INTERVAL 1 DAY
    GROUP BY distinct_id
), classified AS (
    SELECT
        if(first_seen_at < toDateTime({from:Date}, {timezone:String}), 'Returning visitors', 'New visitors') AS value,
        count() AS visitors
    FROM period_visitors
    INNER JOIN first_seen USING (distinct_id)
    GROUP BY value
)
SELECT value, visitors, round(visitors / sum(visitors) OVER () * 100, 1) AS share
FROM classified
ORDER BY value ASC
FORMAT JSONEachRow
"#;

const TOP_PAGES_QUERY: &str = r#"
SELECT
    pathname AS value,
    count() AS pageviews,
    uniqCombined64(distinct_id) AS visitors,
    uniqCombined64If(session_id, session_id != '') AS visits,
    round(count() / sum(count()) OVER () * 100, 1) AS share
FROM events FINAL
WHERE project_id = {project_id:UUID}
  AND device_type != 'bot'
  AND ({device:String} = '' OR device_type = {device:String})
  AND ({browser:String} = '' OR browser = {browser:String})
  AND ({os:String} = '' OR operating_system = {os:String})
  AND ({source:String} = '' OR referrer_source = {source:String})
  AND ({campaign:String} = '' OR utm_campaign = {campaign:String})
  AND ({pathname:String} = '' OR pathname = {pathname:String})
  AND ({country:String} = '' OR country_code = {country:String})
  AND ({region:String} = '' OR region = {region:String})
  AND ({city:String} = '' OR city = {city:String})
  AND event_name = 'pageview'
  AND occurred_at >= toDateTime({from:Date}, {timezone:String})
  AND occurred_at < toDateTime({to:Date}, {timezone:String}) + INTERVAL 1 DAY
GROUP BY pathname
ORDER BY pageviews DESC, value ASC
LIMIT {limit:UInt8} OFFSET {offset:UInt32}
FORMAT JSONEachRow
"#;

const ENTRY_PAGES_QUERY: &str = r#"
WITH session_pages AS (
    SELECT
        session_id,
        argMin(pathname, tuple(occurred_at, event_id)) AS entry_page,
        argMin(distinct_id, tuple(occurred_at, event_id)) AS visitor_id,
        count() AS pageviews,
        dateDiff('second', min(occurred_at), max(occurred_at)) AS duration_seconds
    FROM events FINAL
    WHERE project_id = {project_id:UUID}
  AND device_type != 'bot'
  AND ({device:String} = '' OR device_type = {device:String})
  AND ({browser:String} = '' OR browser = {browser:String})
  AND ({os:String} = '' OR operating_system = {os:String})
  AND ({source:String} = '' OR referrer_source = {source:String})
  AND ({campaign:String} = '' OR utm_campaign = {campaign:String})
  AND ({pathname:String} = '' OR pathname = {pathname:String})
  AND ({country:String} = '' OR country_code = {country:String})
  AND ({region:String} = '' OR region = {region:String})
  AND ({city:String} = '' OR city = {city:String})
      AND occurred_at >= toDateTime({from:Date}, {timezone:String})
      AND occurred_at < toDateTime({to:Date}, {timezone:String}) + INTERVAL 1 DAY
      AND event_name = 'pageview'
      AND session_id IS NOT NULL
      AND session_id != ''
    GROUP BY session_id
)
SELECT
    entry_page AS value,
    count() AS visits,
    uniqCombined64(visitor_id) AS visitors,
    if(count() = 0, 0, countIf(pageviews = 1) / count()) AS bounce_rate,
    avg(duration_seconds) AS visit_duration
FROM session_pages
GROUP BY entry_page
ORDER BY visits DESC, value ASC
LIMIT 50
FORMAT JSONEachRow
"#;

const EXIT_PAGES_QUERY: &str = r#"
WITH session_pages AS (
    SELECT
        session_id,
        argMax(pathname, tuple(occurred_at, event_id)) AS exit_page,
        argMax(distinct_id, tuple(occurred_at, event_id)) AS visitor_id,
        count() AS pageviews,
        dateDiff('second', min(occurred_at), max(occurred_at)) AS duration_seconds
    FROM events FINAL
    WHERE project_id = {project_id:UUID}
  AND device_type != 'bot'
  AND ({device:String} = '' OR device_type = {device:String})
  AND ({browser:String} = '' OR browser = {browser:String})
  AND ({os:String} = '' OR operating_system = {os:String})
  AND ({source:String} = '' OR referrer_source = {source:String})
  AND ({campaign:String} = '' OR utm_campaign = {campaign:String})
  AND ({pathname:String} = '' OR pathname = {pathname:String})
  AND ({country:String} = '' OR country_code = {country:String})
  AND ({region:String} = '' OR region = {region:String})
  AND ({city:String} = '' OR city = {city:String})
      AND occurred_at >= toDateTime({from:Date}, {timezone:String})
      AND occurred_at < toDateTime({to:Date}, {timezone:String}) + INTERVAL 1 DAY
      AND event_name = 'pageview'
      AND session_id IS NOT NULL
      AND session_id != ''
    GROUP BY session_id
)
SELECT
    exit_page AS value,
    count() AS visits,
    uniqCombined64(visitor_id) AS visitors,
    if(count() = 0, 0, countIf(pageviews = 1) / count()) AS bounce_rate,
    avg(duration_seconds) AS visit_duration
FROM session_pages
GROUP BY exit_page
ORDER BY visits DESC, value ASC
LIMIT 50
FORMAT JSONEachRow
"#;

const TOP_REFERRERS_QUERY: &str = r#"
SELECT
    referrer_source AS value,
    count() AS pageviews,
    uniqCombined64(distinct_id) AS visitors,
    uniqCombined64If(session_id, session_id != '') AS visits,
    round(count() / sum(count()) OVER () * 100, 1) AS share
FROM events FINAL
WHERE project_id = {project_id:UUID}
  AND device_type != 'bot'
  AND ({device:String} = '' OR device_type = {device:String})
  AND ({browser:String} = '' OR browser = {browser:String})
  AND ({os:String} = '' OR operating_system = {os:String})
  AND ({source:String} = '' OR referrer_source = {source:String})
  AND ({campaign:String} = '' OR utm_campaign = {campaign:String})
  AND ({pathname:String} = '' OR pathname = {pathname:String})
  AND ({country:String} = '' OR country_code = {country:String})
  AND ({region:String} = '' OR region = {region:String})
  AND ({city:String} = '' OR city = {city:String})
  AND event_name = 'pageview'
  AND referrer_source != ''
  AND occurred_at >= toDateTime({from:Date}, {timezone:String})
  AND occurred_at < toDateTime({to:Date}, {timezone:String}) + INTERVAL 1 DAY
GROUP BY referrer_source
ORDER BY pageviews DESC, value ASC
LIMIT {limit:UInt8} OFFSET {offset:UInt32}
FORMAT JSONEachRow
"#;

const TOP_CAMPAIGNS_QUERY: &str = r#"
SELECT
    utm_source AS source,
    utm_medium AS medium,
    utm_campaign AS campaign,
    utm_content AS content,
    utm_term AS term,
    countIf(event_name = 'pageview') AS pageviews,
    uniqCombined64If(distinct_id, event_name = 'pageview') AS visitors,
    uniqCombined64If(session_id, event_name = 'pageview' AND session_id != '') AS visits,
    count() AS events
FROM events FINAL
WHERE project_id = {project_id:UUID}
  AND device_type != 'bot'
  AND ({device:String} = '' OR device_type = {device:String})
  AND ({browser:String} = '' OR browser = {browser:String})
  AND ({os:String} = '' OR operating_system = {os:String})
  AND ({source:String} = '' OR referrer_source = {source:String})
  AND ({campaign:String} = '' OR utm_campaign = {campaign:String})
  AND ({pathname:String} = '' OR pathname = {pathname:String})
  AND ({country:String} = '' OR country_code = {country:String})
  AND ({region:String} = '' OR region = {region:String})
  AND ({city:String} = '' OR city = {city:String})
  AND occurred_at >= toDateTime({from:Date}, {timezone:String})
  AND occurred_at < toDateTime({to:Date}, {timezone:String}) + INTERVAL 1 DAY
  AND (utm_source != '' OR utm_medium != '' OR utm_campaign != '' OR utm_content != '' OR utm_term != '')
GROUP BY utm_source, utm_medium, utm_campaign, utm_content, utm_term
ORDER BY pageviews DESC, source ASC, medium ASC, campaign ASC
LIMIT 50
FORMAT JSONEachRow
"#;

const CHANNELS_QUERY: &str = r#"
SELECT
    multiIf(
        lowerUTF8(utm_medium) IN ('cpc', 'ppc', 'paidsearch', 'paid-search', 'paid_search', 'sem'), 'Paid Search',
        lowerUTF8(utm_medium) IN ('paid_social', 'paid-social', 'paidsocial', 'social-paid'), 'Paid Social',
        lowerUTF8(utm_medium) IN ('email', 'e-mail'), 'Email',
        lowerUTF8(utm_medium) IN ('display', 'banner', 'cpm'), 'Display',
        lowerUTF8(utm_medium) = 'affiliate', 'Affiliate',
        multiSearchAny(lowerUTF8(referrer_source), ['chatgpt.com', 'openai.com', 'claude.ai', 'perplexity.ai', 'gemini.google.com', 'copilot.microsoft.com', 'poe.com', 'you.com']) > 0, 'AI Assistants',
        lowerUTF8(utm_medium) IN ('social', 'organic_social', 'organic-social')
            OR multiSearchAny(lowerUTF8(referrer_source), ['facebook.com', 'instagram.com', 'linkedin.com', 'reddit.com', 'tiktok.com', 'twitter.com', 'x.com', 'pinterest.com', 'youtube.com', 't.co']) > 0, 'Organic Social',
        lowerUTF8(utm_medium) IN ('organic', 'seo')
            OR multiSearchAny(lowerUTF8(referrer_source), ['google.', 'bing.', 'yahoo.', 'duckduckgo.', 'baidu.', 'yandex.', 'ecosia.', 'qwant.']) > 0, 'Organic Search',
        utm_source != '' OR utm_medium != '' OR utm_campaign != '' OR utm_content != '' OR utm_term != '', 'Other Campaigns',
        referrer_source != '', 'Referral',
        'Direct / None'
    ) AS value,
    countIf(event_name = 'pageview') AS pageviews,
    uniqCombined64If(distinct_id, event_name = 'pageview') AS visitors,
    uniqCombined64If(session_id, session_id != '') AS visits
FROM events FINAL
WHERE project_id = {project_id:UUID}
  AND device_type != 'bot'
  AND ({device:String} = '' OR device_type = {device:String})
  AND ({browser:String} = '' OR browser = {browser:String})
  AND ({os:String} = '' OR operating_system = {os:String})
  AND ({source:String} = '' OR referrer_source = {source:String})
  AND ({campaign:String} = '' OR utm_campaign = {campaign:String})
  AND ({pathname:String} = '' OR pathname = {pathname:String})
  AND ({country:String} = '' OR country_code = {country:String})
  AND ({region:String} = '' OR region = {region:String})
  AND ({city:String} = '' OR city = {city:String})
  AND occurred_at >= toDateTime({from:Date}, {timezone:String})
  AND occurred_at < toDateTime({to:Date}, {timezone:String}) + INTERVAL 1 DAY
  AND event_name = 'pageview'
GROUP BY value
ORDER BY pageviews DESC, value ASC
LIMIT 20
FORMAT JSONEachRow
"#;

const DEVICES_QUERY: &str = r#"
SELECT
    device_type AS value,
    count() AS pageviews,
    uniqCombined64(distinct_id) AS visitors,
    uniqCombined64If(session_id, session_id != '') AS visits
FROM events FINAL
WHERE project_id = {project_id:UUID}
  AND device_type != 'bot'
  AND ({device:String} = '' OR device_type = {device:String})
  AND ({browser:String} = '' OR browser = {browser:String})
  AND ({os:String} = '' OR operating_system = {os:String})
  AND ({source:String} = '' OR referrer_source = {source:String})
  AND ({campaign:String} = '' OR utm_campaign = {campaign:String})
  AND ({pathname:String} = '' OR pathname = {pathname:String})
  AND ({country:String} = '' OR country_code = {country:String})
  AND ({region:String} = '' OR region = {region:String})
  AND ({city:String} = '' OR city = {city:String})
  AND event_name = 'pageview'
  AND occurred_at >= toDateTime({from:Date}, {timezone:String})
  AND occurred_at < toDateTime({to:Date}, {timezone:String}) + INTERVAL 1 DAY
GROUP BY device_type
ORDER BY pageviews DESC, value ASC
LIMIT 50
FORMAT JSONEachRow
"#;

const BROWSERS_QUERY: &str = r#"
SELECT
    browser AS value,
    count() AS pageviews,
    uniqCombined64(distinct_id) AS visitors,
    uniqCombined64If(session_id, session_id != '') AS visits
FROM events FINAL
WHERE project_id = {project_id:UUID}
  AND device_type != 'bot'
  AND ({device:String} = '' OR device_type = {device:String})
  AND ({browser:String} = '' OR browser = {browser:String})
  AND ({os:String} = '' OR operating_system = {os:String})
  AND ({source:String} = '' OR referrer_source = {source:String})
  AND ({campaign:String} = '' OR utm_campaign = {campaign:String})
  AND ({pathname:String} = '' OR pathname = {pathname:String})
  AND ({country:String} = '' OR country_code = {country:String})
  AND ({region:String} = '' OR region = {region:String})
  AND ({city:String} = '' OR city = {city:String})
  AND event_name = 'pageview'
  AND browser != ''
  AND occurred_at >= toDateTime({from:Date}, {timezone:String})
  AND occurred_at < toDateTime({to:Date}, {timezone:String}) + INTERVAL 1 DAY
GROUP BY browser
ORDER BY pageviews DESC, value ASC
LIMIT 50
FORMAT JSONEachRow
"#;

const OPERATING_SYSTEMS_QUERY: &str = r#"
SELECT
    operating_system AS value,
    count() AS pageviews,
    uniqCombined64(distinct_id) AS visitors,
    uniqCombined64If(session_id, session_id != '') AS visits
FROM events FINAL
WHERE project_id = {project_id:UUID}
  AND device_type != 'bot'
  AND ({device:String} = '' OR device_type = {device:String})
  AND ({browser:String} = '' OR browser = {browser:String})
  AND ({os:String} = '' OR operating_system = {os:String})
  AND ({source:String} = '' OR referrer_source = {source:String})
  AND ({campaign:String} = '' OR utm_campaign = {campaign:String})
  AND ({pathname:String} = '' OR pathname = {pathname:String})
  AND ({country:String} = '' OR country_code = {country:String})
  AND ({region:String} = '' OR region = {region:String})
  AND ({city:String} = '' OR city = {city:String})
  AND event_name = 'pageview'
  AND operating_system != ''
  AND occurred_at >= toDateTime({from:Date}, {timezone:String})
  AND occurred_at < toDateTime({to:Date}, {timezone:String}) + INTERVAL 1 DAY
GROUP BY operating_system
ORDER BY pageviews DESC, value ASC
LIMIT 50
FORMAT JSONEachRow
"#;

const COUNTRIES_QUERY: &str = r#"
SELECT
    country_code AS value,
    count() AS pageviews,
    uniqCombined64(distinct_id) AS visitors,
    uniqCombined64If(session_id, session_id != '') AS visits
FROM events FINAL
WHERE project_id = {project_id:UUID}
  AND device_type != 'bot'
  AND ({device:String} = '' OR device_type = {device:String})
  AND ({browser:String} = '' OR browser = {browser:String})
  AND ({os:String} = '' OR operating_system = {os:String})
  AND ({source:String} = '' OR referrer_source = {source:String})
  AND ({campaign:String} = '' OR utm_campaign = {campaign:String})
  AND ({pathname:String} = '' OR pathname = {pathname:String})
  AND ({country:String} = '' OR country_code = {country:String})
  AND ({region:String} = '' OR region = {region:String})
  AND ({city:String} = '' OR city = {city:String})
  AND event_name = 'pageview'
  AND country_code != ''
  AND occurred_at >= toDateTime({from:Date}, {timezone:String})
  AND occurred_at < toDateTime({to:Date}, {timezone:String}) + INTERVAL 1 DAY
GROUP BY country_code
ORDER BY pageviews DESC, value ASC
LIMIT 50
FORMAT JSONEachRow
"#;

const REGIONS_QUERY: &str = r#"
SELECT concat(region, ' (', country_code, ')') AS value, count() AS pageviews, uniqCombined64(distinct_id) AS visitors,
    uniqCombined64If(session_id, session_id != '') AS visits
FROM events FINAL
WHERE project_id = {project_id:UUID}
  AND device_type != 'bot'
  AND ({device:String} = '' OR device_type = {device:String})
  AND ({browser:String} = '' OR browser = {browser:String})
  AND ({os:String} = '' OR operating_system = {os:String})
  AND ({source:String} = '' OR referrer_source = {source:String})
  AND ({campaign:String} = '' OR utm_campaign = {campaign:String})
  AND ({pathname:String} = '' OR pathname = {pathname:String})
  AND ({country:String} = '' OR country_code = {country:String})
  AND ({region:String} = '' OR region = {region:String})
  AND ({city:String} = '' OR city = {city:String})
  AND event_name = 'pageview' AND region != ''
  AND occurred_at >= toDateTime({from:Date}, {timezone:String})
  AND occurred_at < toDateTime({to:Date}, {timezone:String}) + INTERVAL 1 DAY
GROUP BY region, country_code ORDER BY pageviews DESC, value ASC LIMIT 100
FORMAT JSONEachRow
"#;

const CITIES_QUERY: &str = r#"
SELECT concat(city, ', ', region, ', ', country_code) AS value, count() AS pageviews, uniqCombined64(distinct_id) AS visitors,
    uniqCombined64If(session_id, session_id != '') AS visits
FROM events FINAL
WHERE project_id = {project_id:UUID}
  AND device_type != 'bot'
  AND ({device:String} = '' OR device_type = {device:String})
  AND ({browser:String} = '' OR browser = {browser:String})
  AND ({os:String} = '' OR operating_system = {os:String})
  AND ({source:String} = '' OR referrer_source = {source:String})
  AND ({campaign:String} = '' OR utm_campaign = {campaign:String})
  AND ({pathname:String} = '' OR pathname = {pathname:String})
  AND ({country:String} = '' OR country_code = {country:String})
  AND ({region:String} = '' OR region = {region:String})
  AND ({city:String} = '' OR city = {city:String})
  AND ({country:String} = '' OR country_code = {country:String})
  AND ({region:String} = '' OR region = {region:String})
  AND ({city:String} = '' OR city = {city:String})
  AND event_name = 'pageview' AND city != ''
  AND occurred_at >= toDateTime({from:Date}, {timezone:String})
  AND occurred_at < toDateTime({to:Date}, {timezone:String}) + INTERVAL 1 DAY
GROUP BY city, region, country_code ORDER BY pageviews DESC, value ASC LIMIT 100
FORMAT JSONEachRow
"#;

const FUNNEL_QUERY_PREFIX: &str = "WITH filtered_events AS (SELECT session_id, event_name, pathname, properties, occurred_at, row_number() OVER (PARTITION BY session_id ORDER BY occurred_at, event_id) AS event_index FROM events FINAL WHERE project_id = {project_id:UUID} AND device_type != 'bot' AND session_id IS NOT NULL AND session_id != '' AND ({device:String} = '' OR device_type = {device:String}) AND ({browser:String} = '' OR browser = {browser:String}) AND ({os:String} = '' OR operating_system = {os:String}) AND ({source:String} = '' OR referrer_source = {source:String}) AND ({campaign:String} = '' OR utm_campaign = {campaign:String}) AND ({pathname:String} = '' OR pathname = {pathname:String}) AND ({country:String} = '' OR country_code = {country:String}) AND ({region:String} = '' OR region = {region:String})
  AND ({city:String} = '' OR city = {city:String}) AND occurred_at >= toDateTime({from:Date}, {timezone:String}) AND occurred_at < toDateTime({to:Date}, {timezone:String}) + INTERVAL 1 DAY)";

#[derive(Debug, Clone)]
struct FunnelStep {
    label: String,
    event_name: String,
    pathname: String,
    property_filters: String,
    revenue_property: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum FunnelMode {
    Sequential,
    Flexible,
    Strict,
}

fn build_funnel_query(step_count: usize, mode: FunnelMode) -> String {
    let mut sql = String::from(FUNNEL_QUERY_PREFIX);
    for index in 0..step_count {
        let current = index + 1;
        if index == 0 {
            sql.push_str(&format!(
                ", step_{current} AS (SELECT session_id, min(occurred_at) AS occurred_at, min(event_index) AS event_index, min(occurred_at) AS first_occurred_at FROM filtered_events WHERE event_name = {{step_{index}_event:String}} AND ({{step_{index}_path:String}} = '' OR pathname = {{step_{index}_path:String}}) AND arrayAll(key -> JSONExtractRaw(properties, key) = JSONExtractRaw({{step_{index}_filters:String}}, key), JSONExtractKeys({{step_{index}_filters:String}})) AND ({{step_{index}_revenue:String}} = '' OR JSONHas(properties, {{step_{index}_revenue:String}})) GROUP BY session_id)"
            ));
            continue;
        }

        let previous = if mode == FunnelMode::Flexible && index == step_count - 1 {
            1
        } else {
            current - 1
        };
        let order_condition = if mode == FunnelMode::Strict {
            "candidate.event_index = previous.event_index + 1"
        } else {
            "candidate.event_index > previous.event_index"
        };
        sql.push_str(&format!(
            ", step_{current} AS (SELECT candidate.session_id, min(candidate.occurred_at) AS occurred_at, min(candidate.event_index) AS event_index, min(previous.first_occurred_at) AS first_occurred_at FROM filtered_events AS candidate INNER JOIN step_{previous} AS previous USING (session_id) WHERE candidate.event_name = {{step_{index}_event:String}} AND ({{step_{index}_path:String}} = '' OR candidate.pathname = {{step_{index}_path:String}}) AND arrayAll(key -> JSONExtractRaw(candidate.properties, key) = JSONExtractRaw({{step_{index}_filters:String}}, key), JSONExtractKeys({{step_{index}_filters:String}})) AND ({{step_{index}_revenue:String}} = '' OR JSONHas(candidate.properties, {{step_{index}_revenue:String}})) AND {order_condition} AND toDate(candidate.occurred_at, {{timezone:String}}) = toDate(previous.first_occurred_at, {{timezone:String}}) AND candidate.occurred_at <= previous.first_occurred_at + INTERVAL 24 HOUR GROUP BY candidate.session_id)"
        ));
    }

    for index in 0..step_count {
        if index > 0 {
            sql.push_str(" UNION ALL ");
        }
        let current = index + 1;
        sql.push_str(&format!(
            "SELECT {current} AS step, {{step_{index}_label:String}} AS value, count() AS sessions, if((SELECT count() FROM step_1) = 0, 0, count() / (SELECT count() FROM step_1)) AS conversion_rate FROM step_{current}"
        ));
    }
    sql.push_str(" ORDER BY step FORMAT JSONEachRow");
    sql
}

const AI_TRAFFIC_QUERY: &str = r#"
SELECT referrer_source AS value, count() AS pageviews,
       uniqCombined64(distinct_id) AS visitors
FROM events FINAL
WHERE project_id = {project_id:UUID}
  AND event_name = 'pageview' AND device_type != 'bot'
  AND referrer_source != ''
  AND arrayExists(domain -> referrer_source = domain OR endsWith(referrer_source, concat('.', domain)),
      ['chatgpt.com','chat.openai.com','claude.ai','perplexity.ai','gemini.google.com',
       'copilot.microsoft.com','you.com','poe.com','phind.com','meta.ai','mistral.ai',
       'deepseek.com','grok.com'])
  AND ({device:String} = '' OR device_type = {device:String})
  AND ({browser:String} = '' OR browser = {browser:String})
  AND ({os:String} = '' OR operating_system = {os:String})
  AND ({source:String} = '' OR referrer_source = {source:String})
  AND ({campaign:String} = '' OR utm_campaign = {campaign:String})
  AND ({pathname:String} = '' OR pathname = {pathname:String})
  AND ({country:String} = '' OR country_code = {country:String})
  AND ({region:String} = '' OR region = {region:String})
  AND ({city:String} = '' OR city = {city:String})
  AND occurred_at >= toDateTime({from:Date}, {timezone:String})
  AND occurred_at < toDateTime({to:Date}, {timezone:String}) + INTERVAL 1 DAY
GROUP BY referrer_source
ORDER BY visitors DESC, pageviews DESC, value ASC
LIMIT 50
FORMAT JSONEachRow
"#;

const QUERY_PARAMETERS_QUERY: &str = r#"
SELECT
    concat(query_parameter.1, '=', JSONExtractString(query_parameter.2)) AS value,
    count() AS pageviews,
    uniqCombined64(distinct_id) AS visitors
FROM events FINAL
ARRAY JOIN JSONExtractKeysAndValuesRaw(JSONExtractRaw(properties, 'url_query')) AS query_parameter
WHERE project_id = {project_id:UUID}
  AND event_name = 'pageview'
  AND device_type != 'bot'
  AND ({device:String} = '' OR device_type = {device:String})
  AND ({browser:String} = '' OR browser = {browser:String})
  AND ({os:String} = '' OR operating_system = {os:String})
  AND ({source:String} = '' OR referrer_source = {source:String})
  AND ({campaign:String} = '' OR utm_campaign = {campaign:String})
  AND ({pathname:String} = '' OR pathname = {pathname:String})
  AND ({country:String} = '' OR country_code = {country:String})
  AND ({region:String} = '' OR region = {region:String})
  AND ({city:String} = '' OR city = {city:String})
  AND occurred_at >= toDateTime({from:Date}, {timezone:String})
  AND occurred_at < toDateTime({to:Date}, {timezone:String}) + INTERVAL 1 DAY
GROUP BY value
ORDER BY pageviews DESC, value ASC
LIMIT 100
FORMAT JSONEachRow
"#;

const NOT_FOUND_PAGES_QUERY: &str = r#"
SELECT pathname AS value,
       count() AS events,
       uniqCombined64(distinct_id) AS visitors
FROM events FINAL
WHERE project_id = {project_id:UUID}
  AND event_name = '404'
  AND pathname != ''
  AND device_type != 'bot'
  AND ({device:String} = '' OR device_type = {device:String})
  AND ({browser:String} = '' OR browser = {browser:String})
  AND ({os:String} = '' OR operating_system = {os:String})
  AND ({source:String} = '' OR referrer_source = {source:String})
  AND ({campaign:String} = '' OR utm_campaign = {campaign:String})
  AND ({pathname:String} = '' OR pathname = {pathname:String})
  AND ({country:String} = '' OR country_code = {country:String})
  AND ({region:String} = '' OR region = {region:String})
  AND ({city:String} = '' OR city = {city:String})
  AND occurred_at >= toDateTime({from:Date}, {timezone:String})
  AND occurred_at < toDateTime({to:Date}, {timezone:String}) + INTERVAL 1 DAY
GROUP BY pathname
ORDER BY events DESC, visitors DESC, value ASC
LIMIT 100
FORMAT JSONEachRow
"#;

const CONTACT_LINKS_QUERY: &str = r#"
SELECT
    concat(
        if(event_name = 'Email Link: Click', 'Email', 'Phone'),
        ': ',
        ifNull(nullIf(JSONExtractString(properties, 'url'), ''), '(target not collected)')
    ) AS value,
    count() AS events,
    uniqCombined64(distinct_id) AS visitors
FROM events FINAL
WHERE project_id = {project_id:UUID}
  AND event_name IN ('Email Link: Click', 'Phone Link: Click')
  AND device_type != 'bot'
  AND ({device:String} = '' OR device_type = {device:String})
  AND ({browser:String} = '' OR browser = {browser:String})
  AND ({os:String} = '' OR operating_system = {os:String})
  AND ({source:String} = '' OR referrer_source = {source:String})
  AND ({campaign:String} = '' OR utm_campaign = {campaign:String})
  AND ({pathname:String} = '' OR pathname = {pathname:String})
  AND ({country:String} = '' OR country_code = {country:String})
  AND ({region:String} = '' OR region = {region:String})
  AND ({city:String} = '' OR city = {city:String})
  AND occurred_at >= toDateTime({from:Date}, {timezone:String})
  AND occurred_at < toDateTime({to:Date}, {timezone:String}) + INTERVAL 1 DAY
GROUP BY value
ORDER BY events DESC, visitors DESC, value ASC
LIMIT 100
FORMAT JSONEachRow
"#;

const SITE_SEARCH_QUERY: &str = r#"
SELECT JSONExtractString(properties, 'search_query') AS value,
       count() AS searches,
       uniqCombined64(distinct_id) AS visitors
FROM events FINAL
WHERE project_id = {project_id:UUID}
  AND event_name = 'Site Search'
  AND device_type != 'bot'
  AND ({device:String} = '' OR device_type = {device:String})
  AND ({browser:String} = '' OR browser = {browser:String})
  AND ({os:String} = '' OR operating_system = {os:String})
  AND ({source:String} = '' OR referrer_source = {source:String})
  AND ({campaign:String} = '' OR utm_campaign = {campaign:String})
  AND ({pathname:String} = '' OR pathname = {pathname:String})
  AND ({country:String} = '' OR country_code = {country:String})
  AND ({region:String} = '' OR region = {region:String})
  AND ({city:String} = '' OR city = {city:String})
  AND JSONExtractString(properties, 'search_query') != ''
  AND occurred_at >= toDateTime({from:Date}, {timezone:String})
  AND occurred_at < toDateTime({to:Date}, {timezone:String}) + INTERVAL 1 DAY
GROUP BY value
ORDER BY searches DESC, value ASC
LIMIT 50
FORMAT JSONEachRow
"#;

const JOURNEYS_QUERY: &str = r#"
WITH page_sequence AS (
    SELECT distinct_id, session_id, pathname,
        lagInFrame(pathname, 1, '') OVER (PARTITION BY session_id ORDER BY occurred_at, event_id ROWS BETWEEN UNBOUNDED PRECEDING AND UNBOUNDED FOLLOWING) AS previous_1,
        lagInFrame(pathname, 2, '') OVER (PARTITION BY session_id ORDER BY occurred_at, event_id ROWS BETWEEN UNBOUNDED PRECEDING AND UNBOUNDED FOLLOWING) AS previous_2,
        lagInFrame(pathname, 3, '') OVER (PARTITION BY session_id ORDER BY occurred_at, event_id ROWS BETWEEN UNBOUNDED PRECEDING AND UNBOUNDED FOLLOWING) AS previous_3,
        leadInFrame(pathname, 1, '') OVER (PARTITION BY session_id ORDER BY occurred_at, event_id ROWS BETWEEN UNBOUNDED PRECEDING AND UNBOUNDED FOLLOWING) AS next_1,
        leadInFrame(pathname, 2, '') OVER (PARTITION BY session_id ORDER BY occurred_at, event_id ROWS BETWEEN UNBOUNDED PRECEDING AND UNBOUNDED FOLLOWING) AS next_2,
        leadInFrame(pathname, 3, '') OVER (PARTITION BY session_id ORDER BY occurred_at, event_id ROWS BETWEEN UNBOUNDED PRECEDING AND UNBOUNDED FOLLOWING) AS next_3
    FROM events FINAL
    WHERE project_id = {project_id:UUID} AND event_name = 'pageview' AND device_type != 'bot'
      AND session_id IS NOT NULL AND session_id != ''
      AND ({device:String} = '' OR device_type = {device:String})
      AND ({browser:String} = '' OR browser = {browser:String})
      AND ({os:String} = '' OR operating_system = {os:String})
      AND ({source:String} = '' OR referrer_source = {source:String})
      AND ({campaign:String} = '' OR utm_campaign = {campaign:String})
      AND ({country:String} = '' OR country_code = {country:String})
      AND ({region:String} = '' OR region = {region:String})
  AND ({city:String} = '' OR city = {city:String})
      AND occurred_at >= toDateTime({from:Date}, {timezone:String})
      AND occurred_at < toDateTime({to:Date}, {timezone:String}) + INTERVAL 1 DAY
), journey_steps AS (
    SELECT distinct_id, session_id,
        arrayStringConcat(arrayFilter(page -> page != '',
            arraySlice(if({direction:String} = 'forward', [next_1, next_2, next_3], [previous_1, previous_2, previous_3]), 1, {depth:UInt8})
        ), if({direction:String} = 'forward', ' → ', ' ← ')) AS journey_path
    FROM page_sequence WHERE pathname = {start:String}
)
SELECT journey_path AS value, uniqCombined64(session_id) AS visits,
       uniqCombined64(distinct_id) AS visitors
FROM journey_steps WHERE journey_path != ''
GROUP BY value ORDER BY visits DESC, value ASC
LIMIT {limit:UInt8}
FORMAT JSONEachRow
"#;

const TIME_ON_PAGE_QUERY: &str = r#"
SELECT
    pathname AS value,
    sum(JSONExtractUInt(properties, 'duration_seconds')) AS total_seconds,
    round(avg(JSONExtractUInt(properties, 'duration_seconds')), 1) AS average_seconds,
    uniqCombined64(distinct_id) AS visitors,
    uniqCombined64If(session_id, session_id != '') AS visits
FROM events FINAL
WHERE project_id = {project_id:UUID}
  AND event_name = 'Time on Page'
  AND device_type != 'bot'
  AND ({device:String} = '' OR device_type = {device:String})
  AND ({browser:String} = '' OR browser = {browser:String})
  AND ({os:String} = '' OR operating_system = {os:String})
  AND ({source:String} = '' OR referrer_source = {source:String})
  AND ({campaign:String} = '' OR utm_campaign = {campaign:String})
  AND ({pathname:String} = '' OR pathname = {pathname:String})
  AND ({country:String} = '' OR country_code = {country:String})
  AND ({region:String} = '' OR region = {region:String})
  AND ({city:String} = '' OR city = {city:String})
  AND JSONExtractUInt(properties, 'duration_seconds') > 0
  AND occurred_at >= toDateTime({from:Date}, {timezone:String})
  AND occurred_at < toDateTime({to:Date}, {timezone:String}) + INTERVAL 1 DAY
GROUP BY pathname
ORDER BY total_seconds DESC, value ASC
LIMIT 50
FORMAT JSONEachRow
"#;

const SCROLL_DEPTH_QUERY: &str = r#"
SELECT
    toUInt64(JSONExtractUInt(properties, 'percent_scrolled')) AS percent,
    count() AS events,
    uniqCombined64(distinct_id) AS visitors
FROM events FINAL
WHERE project_id = {project_id:UUID}
  AND event_name = 'Scroll Depth'
  AND device_type != 'bot'
  AND ({device:String} = '' OR device_type = {device:String})
  AND ({browser:String} = '' OR browser = {browser:String})
  AND ({os:String} = '' OR operating_system = {os:String})
  AND ({source:String} = '' OR referrer_source = {source:String})
  AND ({campaign:String} = '' OR utm_campaign = {campaign:String})
  AND ({pathname:String} = '' OR pathname = {pathname:String})
  AND JSONExtractUInt(properties, 'percent_scrolled') IN (25, 50, 75, 100)
  AND occurred_at >= toDateTime({from:Date}, {timezone:String})
  AND occurred_at < toDateTime({to:Date}, {timezone:String}) + INTERVAL 1 DAY
GROUP BY percent
ORDER BY percent ASC
FORMAT JSONEachRow
"#;

const TOP_PROPERTIES_QUERY: &str = r#"
SELECT
    property AS value,
    count() AS events,
    uniqCombined64(distinct_id) AS visitors
FROM events FINAL
ARRAY JOIN JSONExtractKeys(properties) AS property
WHERE project_id = {project_id:UUID}
  AND device_type != 'bot'
  AND ({device:String} = '' OR device_type = {device:String})
  AND ({browser:String} = '' OR browser = {browser:String})
  AND ({os:String} = '' OR operating_system = {os:String})
  AND ({source:String} = '' OR referrer_source = {source:String})
  AND ({campaign:String} = '' OR utm_campaign = {campaign:String})
  AND ({pathname:String} = '' OR pathname = {pathname:String})
  AND ({country:String} = '' OR country_code = {country:String})
  AND ({region:String} = '' OR region = {region:String})
  AND ({city:String} = '' OR city = {city:String})
  AND occurred_at >= toDateTime({from:Date}, {timezone:String})
  AND occurred_at < toDateTime({to:Date}, {timezone:String}) + INTERVAL 1 DAY
GROUP BY property
ORDER BY events DESC, value ASC
LIMIT 50
FORMAT JSONEachRow
"#;

const PROPERTY_VALUES_QUERY: &str = r#"
SELECT
    JSONExtractRaw(properties, {property:String}) AS value,
    count() AS events,
    uniqCombined64(distinct_id) AS visitors
FROM events FINAL
WHERE project_id = {project_id:UUID}
  AND device_type != 'bot'
  AND ({device:String} = '' OR device_type = {device:String})
  AND ({browser:String} = '' OR browser = {browser:String})
  AND ({os:String} = '' OR operating_system = {os:String})
  AND ({source:String} = '' OR referrer_source = {source:String})
  AND ({campaign:String} = '' OR utm_campaign = {campaign:String})
  AND ({pathname:String} = '' OR pathname = {pathname:String})
  AND ({country:String} = '' OR country_code = {country:String})
  AND ({region:String} = '' OR region = {region:String})
  AND ({city:String} = '' OR city = {city:String})
  AND JSONHas(properties, {property:String})
  AND occurred_at >= toDateTime({from:Date}, {timezone:String})
  AND occurred_at < toDateTime({to:Date}, {timezone:String}) + INTERVAL 1 DAY
GROUP BY value
ORDER BY events DESC, value ASC
LIMIT 50
FORMAT JSONEachRow
"#;

const TOP_OUTBOUND_LINKS_QUERY: &str = r#"
SELECT
    JSONExtractString(properties, 'url') AS value,
    count() AS events,
    uniqCombined64(distinct_id) AS visitors
FROM events FINAL
WHERE project_id = {project_id:UUID}
  AND event_name = 'Outbound Link: Click'
  AND JSONExtractString(properties, 'url') != ''
  AND device_type != 'bot'
  AND ({device:String} = '' OR device_type = {device:String})
  AND ({browser:String} = '' OR browser = {browser:String})
  AND ({os:String} = '' OR operating_system = {os:String})
  AND ({source:String} = '' OR referrer_source = {source:String})
  AND ({campaign:String} = '' OR utm_campaign = {campaign:String})
  AND ({pathname:String} = '' OR pathname = {pathname:String})
  AND ({country:String} = '' OR country_code = {country:String})
  AND ({region:String} = '' OR region = {region:String})
  AND ({city:String} = '' OR city = {city:String})
  AND occurred_at >= toDateTime({from:Date}, {timezone:String})
  AND occurred_at < toDateTime({to:Date}, {timezone:String}) + INTERVAL 1 DAY
GROUP BY value
ORDER BY events DESC, value ASC
LIMIT {limit:UInt8} OFFSET {offset:UInt32}
FORMAT JSONEachRow
"#;

const TOP_FILE_DOWNLOADS_QUERY: &str = r#"
SELECT
    JSONExtractString(properties, 'url') AS value,
    count() AS events,
    uniqCombined64(distinct_id) AS visitors
FROM events FINAL
WHERE project_id = {project_id:UUID}
  AND event_name = 'File Download'
  AND JSONExtractString(properties, 'url') != ''
  AND device_type != 'bot'
  AND ({device:String} = '' OR device_type = {device:String})
  AND ({browser:String} = '' OR browser = {browser:String})
  AND ({os:String} = '' OR operating_system = {os:String})
  AND ({source:String} = '' OR referrer_source = {source:String})
  AND ({campaign:String} = '' OR utm_campaign = {campaign:String})
  AND ({pathname:String} = '' OR pathname = {pathname:String})
  AND ({country:String} = '' OR country_code = {country:String})
  AND ({region:String} = '' OR region = {region:String})
  AND ({city:String} = '' OR city = {city:String})
  AND occurred_at >= toDateTime({from:Date}, {timezone:String})
  AND occurred_at < toDateTime({to:Date}, {timezone:String}) + INTERVAL 1 DAY
GROUP BY value
ORDER BY events DESC, value ASC
LIMIT {limit:UInt8} OFFSET {offset:UInt32}
FORMAT JSONEachRow
"#;

const TOP_FORM_SUBMISSIONS_QUERY: &str = r#"
SELECT
    coalesce(
        nullIf(JSONExtractString(properties, 'form_name'), ''),
        nullIf(JSONExtractString(properties, 'form_id'), ''),
        nullIf(JSONExtractString(properties, 'form_action'), ''),
        '(unnamed form)'
    ) AS value,
    count() AS events,
    uniqCombined64(distinct_id) AS visitors
FROM events FINAL
WHERE project_id = {project_id:UUID}
  AND event_name = 'Form: Submission'
  AND device_type != 'bot'
  AND ({device:String} = '' OR device_type = {device:String})
  AND ({browser:String} = '' OR browser = {browser:String})
  AND ({os:String} = '' OR operating_system = {os:String})
  AND ({source:String} = '' OR referrer_source = {source:String})
  AND ({campaign:String} = '' OR utm_campaign = {campaign:String})
  AND ({pathname:String} = '' OR pathname = {pathname:String})
  AND ({country:String} = '' OR country_code = {country:String})
  AND ({region:String} = '' OR region = {region:String})
  AND ({city:String} = '' OR city = {city:String})
  AND occurred_at >= toDateTime({from:Date}, {timezone:String})
  AND occurred_at < toDateTime({to:Date}, {timezone:String}) + INTERVAL 1 DAY
GROUP BY value
ORDER BY events DESC, value ASC
LIMIT {limit:UInt8} OFFSET {offset:UInt32}
FORMAT JSONEachRow
"#;

const TOP_EVENTS_QUERY: &str = r#"
SELECT
    event_name AS value,
    count() AS events,
    uniqCombined64(distinct_id) AS visitors
FROM events FINAL
WHERE project_id = {project_id:UUID}
  AND device_type != 'bot'
  AND ({device:String} = '' OR device_type = {device:String})
  AND ({browser:String} = '' OR browser = {browser:String})
  AND ({os:String} = '' OR operating_system = {os:String})
  AND ({source:String} = '' OR referrer_source = {source:String})
  AND ({campaign:String} = '' OR utm_campaign = {campaign:String})
  AND ({pathname:String} = '' OR pathname = {pathname:String})
  AND ({country:String} = '' OR country_code = {country:String})
  AND ({region:String} = '' OR region = {region:String})
  AND ({city:String} = '' OR city = {city:String})
  AND occurred_at >= toDateTime({from:Date}, {timezone:String})
  AND occurred_at < toDateTime({to:Date}, {timezone:String}) + INTERVAL 1 DAY
GROUP BY event_name
ORDER BY events DESC, value ASC
LIMIT {limit:UInt8} OFFSET {offset:UInt32}
FORMAT JSONEachRow
"#;

const CONTENT_PERFORMANCE_QUERY: &str = r#"
SELECT
    JSONExtractString(properties, 'content') AS content,
    countIf(event_name = 'Content: Impression') AS impressions,
    countIf(event_name = 'Content: Click') AS clicks,
    uniqCombined64(distinct_id) AS visitors,
    if(impressions = 0, 0., clicks / impressions * 100.) AS ctr
FROM events FINAL
WHERE project_id = {project_id:UUID}
  AND event_name IN ('Content: Impression', 'Content: Click')
  AND JSONExtractString(properties, 'content') != ''
  AND device_type != 'bot'
  AND ({device:String} = '' OR device_type = {device:String})
  AND ({browser:String} = '' OR browser = {browser:String})
  AND ({os:String} = '' OR operating_system = {os:String})
  AND ({source:String} = '' OR referrer_source = {source:String})
  AND ({campaign:String} = '' OR utm_campaign = {campaign:String})
  AND ({pathname:String} = '' OR pathname = {pathname:String})
  AND ({country:String} = '' OR country_code = {country:String})
  AND ({region:String} = '' OR region = {region:String})
  AND ({city:String} = '' OR city = {city:String})
  AND occurred_at >= toDateTime({from:Date}, {timezone:String})
  AND occurred_at < toDateTime({to:Date}, {timezone:String}) + INTERVAL 1 DAY
GROUP BY content
ORDER BY impressions DESC, clicks DESC, content ASC
LIMIT {limit:UInt8} OFFSET {offset:UInt32}
FORMAT JSONEachRow
"#;

#[derive(Debug, Deserialize)]
#[serde(untagged)]
enum StatsDateRange {
    Preset(String),
    Custom([String; 2]),
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct StatsQueryRequest {
    site_id: String,
    date_range: StatsDateRange,
    metrics: Vec<String>,
    #[serde(default)]
    dimensions: Vec<String>,
    #[serde(default)]
    timezone: Option<String>,
    #[serde(default)]
    filters: Vec<serde_json::Value>,
    #[serde(default)]
    pagination: Option<StatsPagination>,
    #[serde(default)]
    order_by: Option<serde_json::Value>,
}

#[derive(Debug, Deserialize)]
struct StatsPagination {
    #[serde(default = "default_stats_limit")]
    limit: u16,
    #[serde(default = "default_stats_page")]
    page: u32,
}

fn default_stats_limit() -> u16 {
    100
}

fn default_stats_page() -> u32 {
    1
}

fn stats_metric_expression(metric: &str) -> Option<&'static str> {
    match metric {
        "visitors" => Some("uniqCombined64(distinct_id)"),
        "pageviews" => Some("countIf(event_name = 'pageview')"),
        "events" => Some("count()"),
        "visits" => Some("uniqCombined64If(session_id, session_id != '')"),
        "total_revenue" => Some("sumIf(JSONExtractFloat(properties, goal.4), goal.5 = 'revenue')"),
        "average_revenue" => Some("avgIf(JSONExtractFloat(properties, goal.4), goal.5 = 'revenue')"),
        _ => None,
    }
}

fn validate_stats_session_query(
    metrics: &[String],
    dimensions: &[String],
    _has_filters: bool,
) -> Result<bool, AnalyticsError> {
    let has_session_metrics = metrics
        .iter()
        .any(|metric| stats_session_metric_expression(metric).is_some());
    if has_session_metrics
        && (metrics
            .iter()
            .any(|metric| stats_session_metric_expression(metric).is_none())
            || dimensions.iter().any(|dimension| {
                !matches!(
                    dimension.as_str(),
                    "visit:source"
                        | "visit:country"
                        | "visit:device"
                        | "visit:browser"
                        | "visit:os"
                        | "visit:entry_page"
                        | "visit:exit_page"
                )
            }))
    {
        return Err(AnalyticsError::Invalid(
            "bounce_rate, visit_duration and views_per_visit must be requested together and only with visit dimensions",
        ));
    }
    Ok(has_session_metrics)
}

fn stats_session_dimension_expression(dimension: &str) -> Option<&'static str> {
    match dimension {
        "visit:source" => Some("any(referrer_source)"),
        "visit:country" => Some("any(country_code)"),
        "visit:device" => Some("any(device_type)"),
        "visit:browser" => Some("any(browser)"),
        "visit:os" => Some("any(operating_system)"),
        "visit:entry_page" => Some("argMin(pathname, tuple(occurred_at, event_id))"),
        "visit:exit_page" => Some("argMax(pathname, tuple(occurred_at, event_id))"),
        _ => None,
    }
}

fn stats_session_metric_expression(metric: &str) -> Option<&'static str> {
    match metric {
        "bounce_rate" => Some("if(count() = 0, 0., 100.0 * countIf(pageviews = 1) / count())"),
        "visit_duration" => Some("avg(duration_seconds)"),
        "views_per_visit" => Some("avg(pageviews)"),
        _ => None,
    }
}

const STATS_GOAL_MATCH_PREDICATE: &str = "((goal.5 = 'event' AND event_name = goal.2) OR (goal.5 = 'pageview' AND event_name = 'pageview' AND pathname = goal.3) OR (goal.5 = 'revenue' AND event_name = goal.2 AND JSONHas(properties, goal.4))) AND arrayAll(key -> JSONExtractRaw(properties, key) = JSONExtractRaw(goal.6, key), JSONExtractKeys(goal.6))";

fn validate_stats_revenue_query(
    metrics: &[String],
    dimensions: &[String],
    has_goal_filter: bool,
) -> Result<bool, AnalyticsError> {
    let has_revenue_metrics = metrics
        .iter()
        .any(|metric| matches!(metric.as_str(), "total_revenue" | "average_revenue"));
    if has_revenue_metrics
        && !has_goal_filter
        && !dimensions.iter().any(|dimension| dimension == "event:goal")
    {
        return Err(AnalyticsError::Invalid(
            "total_revenue and average_revenue require an event:goal dimension or filter",
        ));
    }
    Ok(has_revenue_metrics)
}

fn stats_dimension_expression(dimension: &str, property_parameter: &str) -> Option<String> {
    let expression = match dimension {
        "event:goal" => "goal.1".to_owned(),
        "event:page" => "pathname".to_owned(),
        "event:name" => "event_name".to_owned(),
        "visit:source" => "referrer_source".to_owned(),
        "visit:country" => "country_code".to_owned(),
        "visit:device" => "device_type".to_owned(),
        "visit:browser" => "browser".to_owned(),
        "visit:os" => "operating_system".to_owned(),
        _ => {
            let property = dimension.strip_prefix("event:props:")?;
            if property.is_empty() || property.len() > 128 || property.chars().any(char::is_control)
            {
                return None;
            }
            format!("JSONExtractString(properties, {{{property_parameter}:String}})")
        }
    };
    Some(expression)
}

fn stats_filter_predicate(
    operator: &str,
    expression: &str,
    placeholders: &[String],
) -> Option<String> {
    if placeholders.is_empty() {
        return None;
    }
    match operator {
        "is" => Some(format!("{expression} IN ({})", placeholders.join(", "))),
        "is_not" => Some(format!(
            "NOT ({expression} IN ({}))",
            placeholders.join(", ")
        )),
        "contains" => Some(
            placeholders
                .iter()
                .map(|placeholder| {
                    format!(
                        "positionCaseInsensitiveUTF8(toString({expression}), {placeholder}) > 0"
                    )
                })
                .collect::<Vec<_>>()
                .join(" OR "),
        ),
        _ => None,
    }
}

pub async fn stats_query(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(request): Json<StatsQueryRequest>,
) -> Result<Json<serde_json::Value>, AnalyticsError> {
    let project_id = authenticate_project(&state, &headers).await?;
    if request.site_id.trim().is_empty() || request.site_id.len() > 253 {
        return Err(AnalyticsError::Invalid(
            "site_id must contain 1 to 253 bytes",
        ));
    }
    if request.metrics.is_empty() || request.metrics.len() > 8 {
        return Err(AnalyticsError::Invalid(
            "metrics must contain between 1 and 8 entries",
        ));
    }
    if request.dimensions.len() > 4 {
        return Err(AnalyticsError::Invalid(
            "dimensions must contain at most 4 entries",
        ));
    }
    if request.filters.len() > 8 {
        return Err(AnalyticsError::Invalid(
            "filters must contain at most 8 clauses",
        ));
    }
    if request.order_by.is_some() {
        return Err(AnalyticsError::Invalid(
            "order_by is not supported by this Stats API compatibility endpoint yet",
        ));
    }

    let timezone_name = request.timezone.as_deref().unwrap_or("UTC");
    let timezone = timezone_name
        .parse::<Tz>()
        .map_err(|_| AnalyticsError::Invalid("timezone must be a valid IANA timezone"))?;
    let today = Utc::now().with_timezone(&timezone).date_naive();
    let (from, to) = match &request.date_range {
        StatsDateRange::Custom(range) => {
            let from = NaiveDate::parse_from_str(&range[0], "%Y-%m-%d")
                .map_err(|_| AnalyticsError::Invalid("date_range dates must use YYYY-MM-DD"))?;
            let to = NaiveDate::parse_from_str(&range[1], "%Y-%m-%d")
                .map_err(|_| AnalyticsError::Invalid("date_range dates must use YYYY-MM-DD"))?;
            (from, to)
        }
        StatsDateRange::Preset(preset) => match preset.as_str() {
            "day" => (today, today),
            "7d" => (today - Duration::days(6), today),
            "30d" => (today - Duration::days(29), today),
            "90d" => (today - Duration::days(89), today),
            "365d" => (today - Duration::days(364), today),
            "month" => (
                NaiveDate::from_ymd_opt(today.year(), today.month(), 1)
                    .ok_or(AnalyticsError::Invalid("invalid current month"))?,
                today,
            ),
            _ => {
                return Err(AnalyticsError::Invalid(
                    "date_range must be day, 7d, 30d, 90d, 365d, month or a [from, to] date pair",
                ));
            }
        },
    };
    if from > to {
        return Err(AnalyticsError::Invalid(
            "date_range start must be on or before its end",
        ));
    }
    if (to - from).num_days() > 364 {
        return Err(AnalyticsError::Invalid("date_range cannot exceed 365 days"));
    }

    let has_session_metrics = validate_stats_session_query(
        &request.metrics,
        &request.dimensions,
        !request.filters.is_empty(),
    )?;
    let has_goal_filter = request.filters.iter().any(|filter| {
        filter
            .get(1)
            .and_then(serde_json::Value::as_str)
            .is_some_and(|dimension| dimension == "event:goal")
    });
    let has_revenue_metrics = validate_stats_revenue_query(
        &request.metrics,
        &request.dimensions,
        has_goal_filter,
    )?;
    if has_revenue_metrics && has_session_metrics {
        return Err(AnalyticsError::Invalid(
            "revenue metrics cannot be combined with session metrics",
        ));
    }
    let uses_goal_dimension = has_revenue_metrics
        || request.dimensions.iter().any(|dimension| dimension == "event:goal")
        || has_goal_filter;
    if has_session_metrics && uses_goal_dimension {
        return Err(AnalyticsError::Invalid(
            "event:goal cannot be combined with session metrics",
        ));
    }
    let mut goal_parameter_values = Vec::<(String, String)>::new();
    let goal_array_expression = if uses_goal_dimension {
        let mut goals = state.postgres.list_goals(project_id).await?;
        if has_revenue_metrics {
            goals.retain(|goal| goal.goal_type == "revenue");
        }
        if goals.is_empty() {
            return Ok(Json(serde_json::json!({ "results": [] })));
        }
        let tuples = goals
            .iter()
            .enumerate()
            .map(|(index, goal)| {
                let values = [
                    ("name", goal.name.clone()),
                    ("event", goal.event_name.clone().unwrap_or_default()),
                    ("path", goal.pathname.clone().unwrap_or_default()),
                    ("revenue", goal.revenue_property.clone().unwrap_or_default()),
                    ("type", goal.goal_type.clone()),
                    ("filters", goal.property_filters.to_string()),
                    ("currency", goal.currency_property.clone().unwrap_or_default()),
                ];
                let placeholders = values
                    .iter()
                    .map(|(field, value)| {
                        let name = format!("stats_goal_{field}_{index}");
                        goal_parameter_values.push((name.clone(), value.clone()));
                        format!("{{{name}:String}}")
                    })
                    .collect::<Vec<_>>();
                format!("tuple({})", placeholders.join(", "))
            })
            .collect::<Vec<_>>()
            .join(", ");
        Some(format!("ARRAY JOIN [{tuples}] AS goal"))
    } else {
        None
    };
    let metric_expressions = request
        .metrics
        .iter()
        .map(|metric| {
            if has_session_metrics {
                stats_session_metric_expression(metric)
                    .ok_or(AnalyticsError::Invalid("unsupported session metric"))
            } else {
                stats_metric_expression(metric).ok_or(AnalyticsError::Invalid(
                    "unsupported metric; use visitors, pageviews, events, visits, total_revenue or average_revenue",
                ))
            }
        })
        .collect::<Result<Vec<_>, _>>()?;
    let mut dimension_parameter_names = Vec::new();
    let mut dimension_parameter_values = Vec::new();
    let dimension_expressions = request
        .dimensions
        .iter()
        .enumerate()
        .map(|(index, dimension)| {
            let parameter_name = format!("stats_dimension_property_{index}");
            let expression = if has_session_metrics {
                stats_session_dimension_expression(dimension)
                    .map(str::to_owned)
                    .ok_or(AnalyticsError::Invalid("unsupported session dimension"))?
            } else {
                stats_dimension_expression(dimension, &parameter_name)
                    .ok_or(AnalyticsError::Invalid("unsupported dimension"))?
            };
            if let Some(property) = dimension.strip_prefix("event:props:") {
                dimension_parameter_names.push(parameter_name);
                dimension_parameter_values.push(property.to_owned());
            }
            Ok(expression)
        })
        .collect::<Result<Vec<_>, AnalyticsError>>()?;

    let mut selections = Vec::new();
    let mut sql;
    if has_session_metrics {
        let session_dimensions = dimension_expressions
            .iter()
            .enumerate()
            .map(|(index, expression)| format!("{expression} AS dimension_{index}"))
            .collect::<Vec<_>>();
        let mut session_columns = vec!["session_id".to_owned()];
        session_columns.extend(session_dimensions);
        session_columns.push("count() AS pageviews".to_owned());
        session_columns.push(
            "dateDiff('second', min(occurred_at), max(occurred_at)) AS duration_seconds".to_owned(),
        );
        let dimension_columns = (0..dimension_expressions.len())
            .map(|index| format!("dimension_{index}"))
            .collect::<Vec<_>>();
        selections.extend(dimension_columns.iter().cloned());
        for (index, expression) in metric_expressions.iter().enumerate() {
            selections.push(format!("{expression} AS metric_{index}"));
        }
        sql = format!(
            "WITH matching_sessions AS (SELECT DISTINCT session_id FROM events FINAL WHERE project_id = {{project_id:UUID}} AND device_type != 'bot' AND occurred_at >= toDateTime({{from:Date}}, {{timezone:String}}) AND occurred_at < toDateTime(addDays({{to:Date}}, 1), {{timezone:String}}) AND session_id IS NOT NULL AND session_id != '' __SESSION_FILTERS__), session_metrics AS (SELECT {} FROM events FINAL INNER JOIN matching_sessions USING (session_id) WHERE project_id = {{project_id:UUID}} AND device_type != 'bot' AND occurred_at >= toDateTime({{from:Date}}, {{timezone:String}}) AND occurred_at < toDateTime(addDays({{to:Date}}, 1), {{timezone:String}}) AND event_name = 'pageview' AND session_id IS NOT NULL AND session_id != '' GROUP BY session_id) SELECT {} FROM session_metrics",
            session_columns.join(", "),
            selections.join(", ")
        );
        if !dimension_columns.is_empty() {
            sql.push_str(&format!(" GROUP BY {}", dimension_columns.join(", ")));
        }
    } else {
        for (index, expression) in dimension_expressions.iter().enumerate() {
            selections.push(format!("{expression} AS dimension_{index}"));
        }
        for (index, expression) in metric_expressions.iter().enumerate() {
            selections.push(format!("{expression} AS metric_{index}"));
            if has_revenue_metrics
                && matches!(
                    request.metrics[index].as_str(),
                    "total_revenue" | "average_revenue"
                )
            {
                selections.push(format!(
                    "uniqExactIf(JSONExtractString(properties, goal.7), goal.5 = 'revenue') AS metric_currency_count_{index}"
                ));
                selections.push(format!(
                    "anyIf(JSONExtractString(properties, goal.7), goal.5 = 'revenue') AS metric_currency_{index}"
                ));
            }
        }
        let goal_join = goal_array_expression
            .as_deref()
            .map(|join| format!(" {join}"))
            .unwrap_or_default();
        sql = format!(
            "SELECT {} FROM events FINAL{} WHERE project_id = {{project_id:UUID}} AND device_type != 'bot' AND occurred_at >= toDateTime({{from:Date}}, {{timezone:String}}) AND occurred_at < toDateTime(addDays({{to:Date}}, 1), {{timezone:String}})",
            selections.join(", "),
            goal_join
        );
        if uses_goal_dimension {
            sql.push_str(&format!(" AND ({STATS_GOAL_MATCH_PREDICATE})"));
        }
    }
    let mut filter_parameter_names = Vec::new();
    let mut filter_parameter_values = Vec::new();
    let mut session_filter_predicates = Vec::new();
    for (filter_index, filter) in request.filters.iter().enumerate() {
        let clause = filter.as_array().ok_or(AnalyticsError::Invalid(
            "each filter must be [operator, dimension, values]",
        ))?;
        if clause.len() != 3 {
            return Err(AnalyticsError::Invalid(
                "each filter must be [operator, dimension, values]",
            ));
        }
        let operator = clause[0]
            .as_str()
            .ok_or(AnalyticsError::Invalid("filter operator must be a string"))?;
        let dimension = clause[1]
            .as_str()
            .ok_or(AnalyticsError::Invalid("filter dimension must be a string"))?;
        let property_parameter = format!("stats_filter_property_{filter_index}");
        let expression = stats_dimension_expression(dimension, &property_parameter)
            .ok_or(AnalyticsError::Invalid("unsupported filter dimension"))?;
        if let Some(property) = dimension.strip_prefix("event:props:") {
            filter_parameter_names.push(property_parameter);
            filter_parameter_values.push(property.to_owned());
        }
        let values = clause[2]
            .as_array()
            .filter(|values| !values.is_empty() && values.len() <= 20)
            .ok_or(AnalyticsError::Invalid(
                "filter values must contain between 1 and 20 strings",
            ))?;
        let mut placeholders = Vec::with_capacity(values.len());
        for (value_index, value) in values.iter().enumerate() {
            let value = value.as_str().filter(|value| value.len() <= 200).ok_or(
                AnalyticsError::Invalid("filter values must be strings of at most 200 bytes"),
            )?;
            let parameter_name = format!("stats_filter_{filter_index}_{value_index}");
            placeholders.push(format!("{{{parameter_name}:String}}"));
            filter_parameter_names.push(parameter_name);
            filter_parameter_values.push(value.to_owned());
        }
        let predicate = stats_filter_predicate(operator, &expression, &placeholders).ok_or(
            AnalyticsError::Invalid("unsupported filter operator; use is, is_not or contains"),
        )?;
        if has_session_metrics {
            session_filter_predicates.push(format!("({predicate})"));
        } else {
            sql.push_str(&format!(" AND ({predicate})"));
        }
    }
    if has_session_metrics {
        let predicates = session_filter_predicates
            .iter()
            .map(|predicate| format!(" AND {predicate}"))
            .collect::<String>();
        sql = sql.replace("__SESSION_FILTERS__", &predicates);
    }
    if !has_session_metrics && !dimension_expressions.is_empty() {
        sql.push_str(&format!(" GROUP BY {}", dimension_expressions.join(", ")));
    }
    let mut ordering = vec!["metric_0 DESC".to_owned()];
    for index in 0..dimension_expressions.len() {
        ordering.push(format!("dimension_{index} ASC"));
    }
    sql.push_str(&format!(" ORDER BY {}", ordering.join(", ")));

    let pagination = request.pagination.unwrap_or(StatsPagination {
        limit: default_stats_limit(),
        page: default_stats_page(),
    });
    if !(1..=100).contains(&pagination.limit) || pagination.page == 0 || pagination.page > 10_000 {
        return Err(AnalyticsError::Invalid(
            "pagination limit must be 1–100 and page must be between 1 and 10000",
        ));
    }
    let offset = (pagination.page - 1) * u32::from(pagination.limit);
    sql.push_str(&format!(
        " LIMIT {} OFFSET {} FORMAT JSONEachRow",
        pagination.limit, offset
    ));

    let project_id = project_id.to_string();
    let from = from.format("%Y-%m-%d").to_string();
    let to = to.format("%Y-%m-%d").to_string();
    let mut parameters = vec![
        ("project_id", project_id.as_str()),
        ("from", from.as_str()),
        ("to", to.as_str()),
        ("timezone", timezone_name),
    ];
    parameters.extend(
        dimension_parameter_names
            .iter()
            .zip(dimension_parameter_values.iter())
            .map(|(name, value)| (name.as_str(), value.as_str())),
    );
    parameters.extend(
        filter_parameter_names
            .iter()
            .zip(filter_parameter_values.iter())
            .map(|(name, value)| (name.as_str(), value.as_str())),
    );
    parameters.extend(
        goal_parameter_values
            .iter()
            .map(|(name, value)| (name.as_str(), value.as_str())),
    );
    let rows = state
        .clickhouse
        .query_json::<serde_json::Value>(&sql, &parameters)
        .await?;

    let mut revenue_currency_mismatch = vec![false; metric_expressions.len()];
    let results = rows
        .into_iter()
        .map(|row| {
            let dimensions = (0..dimension_expressions.len())
                .map(|index| {
                    row.get(format!("dimension_{index}").as_str())
                        .cloned()
                        .unwrap_or(serde_json::Value::Null)
                })
                .collect::<Vec<_>>();
            let metrics = (0..metric_expressions.len())
                .map(|index| {
                    let value = row
                        .get(format!("metric_{index}").as_str())
                        .cloned()
                        .unwrap_or(serde_json::Value::Null);
                    if !matches!(
                        request.metrics[index].as_str(),
                        "total_revenue" | "average_revenue"
                    ) {
                        return value;
                    }
                    let currency_count = row
                        .get(format!("metric_currency_count_{index}").as_str())
                        .and_then(serde_json::Value::as_u64)
                        .unwrap_or_default();
                    if currency_count != 1 {
                        revenue_currency_mismatch[index] |= currency_count > 1;
                        return serde_json::Value::Null;
                    }
                    let amount = value.as_f64().unwrap_or_default();
                    let currency = row
                        .get(format!("metric_currency_{index}").as_str())
                        .and_then(serde_json::Value::as_str)
                        .unwrap_or_default();
                    stats_revenue_metric_value(amount, currency)
                })
                .collect::<Vec<_>>();
            serde_json::json!({ "dimensions": dimensions, "metrics": metrics })
        })
        .collect::<Vec<_>>();
    let mut response = serde_json::json!({ "results": results });
    let warnings = request
        .metrics
        .iter()
        .enumerate()
        .filter(|(index, metric)| {
            matches!(metric.as_str(), "total_revenue" | "average_revenue")
                && revenue_currency_mismatch[*index]
        })
        .map(|(_, metric)| {
            (
                metric.clone(),
                serde_json::json!({
                    "code": "different_currencies",
                    "warning": "Revenue is null because matching conversions use different currencies."
                }),
            )
        })
        .collect::<serde_json::Map<_, _>>();
    if !warnings.is_empty() {
        response["meta"] = serde_json::json!({ "metric_warnings": warnings });
    }
    Ok(Json(response))
}

fn stats_revenue_metric_value(amount: f64, currency: &str) -> serde_json::Value {
    let symbol = match currency {
        "USD" => "$",
        "EUR" => "€",
        "GBP" => "£",
        "JPY" => "¥",
        "CAD" => "CA$",
        "AUD" => "A$",
        "CHF" => "CHF ",
        _ => "",
    };
    let formatted = format!("{amount:.2}");
    let long = if symbol.is_empty() {
        format!("{currency} {formatted}").trim().to_owned()
    } else {
        format!("{symbol}{formatted}")
    };
    serde_json::json!({
        "value": amount,
        "currency": currency,
        "short": long,
        "long": long
    })
}

#[derive(Debug, Clone, Deserialize, Default)]
#[serde(deny_unknown_fields)]
pub struct AnalyticsQuery {
    from: Option<NaiveDate>,
    to: Option<NaiveDate>,
    limit: Option<u8>,
    offset: Option<u32>,
    device: Option<String>,
    browser: Option<String>,
    os: Option<String>,
    source: Option<String>,
    campaign: Option<String>,
    pathname: Option<String>,
    property: Option<String>,
    country: Option<String>,
    region: Option<String>,
    city: Option<String>,
    direction: Option<String>,
    depth: Option<u8>,
    steps: Option<String>,
    mode: Option<String>,
    timezone: Option<String>,
    granularity: Option<String>,
    export_limit: Option<u16>,
    export_offset: Option<u32>,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct FunnelStepMetric {
    pub step: u8,
    pub value: String,
    pub sessions: u64,
    pub conversion_rate: f64,
}

pub async fn funnel(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(query): Query<AnalyticsQuery>,
) -> Result<Json<Vec<FunnelStepMetric>>, AnalyticsError> {
    let raw_steps = query
        .steps
        .as_deref()
        .ok_or(AnalyticsError::Invalid("steps is required"))?;
    let raw_steps = raw_steps.split(',').map(str::trim).collect::<Vec<_>>();
    if !(2..=8).contains(&raw_steps.len())
        || raw_steps
            .iter()
            .any(|step| step.is_empty() || step.len() > 100)
    {
        return Err(AnalyticsError::Invalid(
            "funnel requires 2 to 8 non-empty event names or goal IDs of at most 100 bytes",
        ));
    }
    let mode = match query.mode.as_deref().unwrap_or("sequential") {
        "sequential" => FunnelMode::Sequential,
        "flexible" => FunnelMode::Flexible,
        "strict" => FunnelMode::Strict,
        _ => {
            return Err(AnalyticsError::Invalid(
                "funnel mode must be sequential, flexible or strict",
            ));
        }
    };
    let project_id = authenticate_project(&state, &headers).await?;
    let goals = if raw_steps.iter().any(|step| step.starts_with("goal:")) {
        state.postgres.list_goals(project_id).await?
    } else {
        Vec::new()
    };

    let mut steps = Vec::with_capacity(raw_steps.len());
    for raw_step in raw_steps {
        if let Some(raw_goal_id) = raw_step.strip_prefix("goal:") {
            let goal_id = Uuid::parse_str(raw_goal_id)
                .map_err(|_| AnalyticsError::Invalid("goal steps must use goal:<uuid> syntax"))?;
            let goal = goals
                .iter()
                .find(|goal| goal.id == goal_id)
                .ok_or(AnalyticsError::NotFound("funnel goal not found"))?;
            let (event_name, pathname) = if goal.goal_type == "pageview" {
                (
                    "pageview".to_owned(),
                    goal.pathname.clone().unwrap_or_default(),
                )
            } else {
                (goal.event_name.clone().unwrap_or_default(), String::new())
            };
            steps.push(FunnelStep {
                label: goal.name.clone(),
                event_name,
                pathname,
                property_filters: goal.property_filters.to_string(),
                revenue_property: goal.revenue_property.clone().unwrap_or_default(),
            });
        } else {
            steps.push(FunnelStep {
                label: raw_step.to_owned(),
                event_name: raw_step.to_owned(),
                pathname: String::new(),
                property_filters: "{}".to_owned(),
                revenue_property: String::new(),
            });
        }
    }

    let (from, to) = resolve_date_range(&query, today_in_timezone(&query)?)?;
    let project_id = project_id.to_string();
    let from = from.format("%Y-%m-%d").to_string();
    let to = to.format("%Y-%m-%d").to_string();
    let mut parameters = query_parameters(&project_id, &from, &to, &query)
        .into_iter()
        .map(|(name, value)| (name.to_owned(), value.to_owned()))
        .collect::<Vec<_>>();
    for (index, step) in steps.iter().enumerate() {
        parameters.push((format!("step_{index}_event"), step.event_name.clone()));
        parameters.push((format!("step_{index}_path"), step.pathname.clone()));
        parameters.push((
            format!("step_{index}_filters"),
            step.property_filters.clone(),
        ));
        parameters.push((
            format!("step_{index}_revenue"),
            step.revenue_property.clone(),
        ));
        parameters.push((format!("step_{index}_label"), step.label.clone()));
    }
    let parameter_refs = parameters
        .iter()
        .map(|(name, value)| (name.as_str(), value.as_str()))
        .collect::<Vec<_>>();
    let sql = build_funnel_query(steps.len(), mode);
    Ok(Json(
        state.clickhouse.query_json(&sql, &parameter_refs).await?,
    ))
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FunnelComparisonQuery {
    from: Option<NaiveDate>,
    to: Option<NaiveDate>,
    limit: Option<u8>,
    offset: Option<u32>,
    device: Option<String>,
    browser: Option<String>,
    os: Option<String>,
    source: Option<String>,
    campaign: Option<String>,
    pathname: Option<String>,
    property: Option<String>,
    country: Option<String>,
    region: Option<String>,
    city: Option<String>,
    direction: Option<String>,
    depth: Option<u8>,
    steps: Option<String>,
    mode: Option<String>,
    timezone: Option<String>,
    compare_from: Option<NaiveDate>,
    compare_to: Option<NaiveDate>,
}

impl FunnelComparisonQuery {
    fn analytics_query(&self) -> AnalyticsQuery {
        AnalyticsQuery {
            from: self.from,
            to: self.to,
            limit: self.limit,
            offset: self.offset,
            device: self.device.clone(),
            browser: self.browser.clone(),
            os: self.os.clone(),
            source: self.source.clone(),
            campaign: self.campaign.clone(),
            pathname: self.pathname.clone(),
            property: self.property.clone(),
            country: self.country.clone(),
            region: self.region.clone(),
            city: self.city.clone(),
            direction: self.direction.clone(),
            depth: self.depth,
            steps: self.steps.clone(),
            mode: self.mode.clone(),
            timezone: self.timezone.clone(),
            granularity: None,
            export_limit: None,
            export_offset: None,
        }
    }
}

#[derive(Debug, Serialize)]
pub struct FunnelComparison {
    pub current: Vec<FunnelStepMetric>,
    pub comparison: Vec<FunnelStepMetric>,
}

/// Evaluate the same funnel and filters over two explicitly selected periods.
pub async fn funnel_comparison(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(query): Query<FunnelComparisonQuery>,
) -> Result<Json<FunnelComparison>, AnalyticsError> {
    let current_from = query.from.ok_or(AnalyticsError::Invalid(
        "from and to are required for funnel comparison",
    ))?;
    let current_to = query.to.ok_or(AnalyticsError::Invalid(
        "from and to are required for funnel comparison",
    ))?;
    let compare_from = query.compare_from.ok_or(AnalyticsError::Invalid(
        "compare_from and compare_to are required for funnel comparison",
    ))?;
    let compare_to = query.compare_to.ok_or(AnalyticsError::Invalid(
        "compare_from and compare_to are required for funnel comparison",
    ))?;

    if current_from > current_to || compare_from > compare_to {
        return Err(AnalyticsError::Invalid(
            "funnel comparison date ranges are invalid",
        ));
    }

    let mut current_query = query.analytics_query();
    current_query.from = Some(current_from);
    current_query.to = Some(current_to);

    let mut comparison_query = query.analytics_query();
    comparison_query.from = Some(compare_from);
    comparison_query.to = Some(compare_to);

    let current = funnel(State(state.clone()), headers.clone(), Query(current_query))
        .await?
        .0;
    let comparison = funnel(State(state), headers, Query(comparison_query))
        .await?
        .0;

    Ok(Json(FunnelComparison {
        current,
        comparison,
    }))
}

#[derive(Debug, Serialize)]
pub struct AnalyticsSettings {
    pub timezone: String,
}

#[derive(Debug, Default, Serialize, Deserialize)]
pub struct AnalyticsSummary {
    pub events: u64,
    pub pageviews: u64,
    pub visitors: u64,
    pub sessions: u64,
    pub views_per_visit: f64,
    pub bounce_rate: f64,
    pub visit_duration: f64,
}

#[derive(Debug, Default, Serialize, Deserialize)]
pub struct RealtimeSummary {
    pub active_visitors: u64,
    pub pageviews: u64,
}

#[derive(Debug, Serialize)]
pub struct RealtimeResponse {
    pub active_visitors: u64,
    pub pageviews: u64,
    pub top_pages: Vec<TopItem>,
    pub top_sources: Vec<TopItem>,
    pub generated_at: String,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct TimeSeriesPoint {
    pub date: String,
    pub pageviews: u64,
    pub visitors: u64,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct SessionPageMetric {
    pub value: String,
    pub visits: u64,
    pub visitors: u64,
    pub bounce_rate: f64,
    pub visit_duration: f64,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct TopItem {
    pub value: String,
    pub pageviews: u64,
    pub visitors: u64,
    pub visits: u64,
    /// Percentage of pageviews attributed to this row across the full filtered report.
    pub share: f64,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct CampaignAnalytics {
    pub source: String,
    pub medium: String,
    pub campaign: String,
    pub content: String,
    pub term: String,
    pub pageviews: u64,
    pub visitors: u64,
    pub visits: u64,
    pub events: u64,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct DimensionMetric {
    pub value: String,
    pub pageviews: u64,
    pub visitors: u64,
    pub visits: u64,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct ScrollDepthMetric {
    pub percent: u64,
    pub events: u64,
    pub visitors: u64,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct TimeOnPageMetric {
    pub value: String,
    pub total_seconds: u64,
    pub average_seconds: f64,
    pub visitors: u64,
    pub visits: u64,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct JourneyMetric {
    pub value: String,
    pub visits: u64,
    pub visitors: u64,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct SiteSearchMetric {
    pub value: String,
    pub searches: u64,
    pub visitors: u64,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct AiTrafficMetric {
    pub value: String,
    pub pageviews: u64,
    pub visitors: u64,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct PropertyMetric {
    pub value: String,
    pub events: u64,
    pub visitors: u64,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct RetentionCohortMetric {
    pub cohort: String,
    pub period: u8,
    pub cohort_size: u64,
    pub visitors: u64,
    pub retention_rate: f64,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct NewReturningVisitorMetric {
    pub value: String,
    pub visitors: u64,
    pub share: f64,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct TopEvent {
    pub value: String,
    pub events: u64,
    pub visitors: u64,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct ContentPerformanceMetric {
    pub content: String,
    pub impressions: u64,
    pub clicks: u64,
    pub visitors: u64,
    pub ctr: f64,
}

#[derive(Debug, Serialize)]
pub struct GoalAnalytics {
    pub id: Uuid,
    pub name: String,
    pub goal_type: String,
    pub event_name: Option<String>,
    pub pathname: Option<String>,
    pub property_filters: serde_json::Value,
    pub revenue: Vec<GoalRevenue>,
    pub events: u64,
    pub visitors: u64,
}

#[derive(Debug, Serialize)]
pub struct GoalRevenue {
    pub currency: String,
    pub amount: f64,
}

const GOAL_PROPERTY_FILTER_PREDICATE: &str = "arrayAll(key -> JSONExtractRaw(properties, key) = JSONExtractRaw(goal.3, key), JSONExtractKeys(goal.3))";

#[derive(Debug, Deserialize)]
struct GoalCountRow {
    goal_id: String,
    events: u64,
    visitors: u64,
}

#[derive(Debug, Deserialize)]
struct GoalRevenueRow {
    goal_id: String,
    currency: String,
    amount: f64,
    events: u64,
    visitors: u64,
}

#[derive(Debug)]
pub(crate) enum AnalyticsError {
    Unauthorized,
    Forbidden,
    NotFound(&'static str),
    Invalid(&'static str),
    Storage(aster_storage::StorageError),
}

impl From<aster_storage::StorageError> for AnalyticsError {
    fn from(error: aster_storage::StorageError) -> Self {
        Self::Storage(error)
    }
}

impl IntoResponse for AnalyticsError {
    fn into_response(self) -> Response {
        let (status, message) = match self {
            Self::Unauthorized => (StatusCode::UNAUTHORIZED, "invalid API key".to_owned()),
            Self::NotFound(message) => (StatusCode::NOT_FOUND, message.to_owned()),
            Self::Forbidden => (
                StatusCode::FORBIDDEN,
                "API key does not allow analytics queries".to_owned(),
            ),
            Self::Invalid(message) => (StatusCode::BAD_REQUEST, message.to_owned()),
            Self::Storage(error) => {
                tracing::error!(%error, "analytics query failed");
                (
                    StatusCode::INTERNAL_SERVER_ERROR,
                    "analytics query failed".to_owned(),
                )
            }
        };
        (status, Json(serde_json::json!({ "error": message }))).into_response()
    }
}

async fn authenticate_manage_project(
    state: &AppState,
    headers: &HeaderMap,
) -> Result<Uuid, AnalyticsError> {
    if let Some(token) = bearer_token(headers) {
        let api_key = state
            .postgres
            .authenticate_api_key(token)
            .await?
            .ok_or(AnalyticsError::Unauthorized)?;
        if api_key.scope != "manage" {
            return Err(AnalyticsError::Forbidden);
        }
        return Ok(api_key.project_id);
    }

    let user_id = crate::auth::authenticated_user_id(state, headers)
        .await?
        .ok_or(AnalyticsError::Unauthorized)?;
    let project_id = project_id_from_query(headers)?;
    let role = state
        .postgres
        .project_member_role(project_id, user_id)
        .await?
        .ok_or(AnalyticsError::Forbidden)?;
    if !matches!(role.as_str(), "owner" | "admin" | "editor") {
        return Err(AnalyticsError::Forbidden);
    }
    Ok(project_id)
}

pub(crate) async fn authenticate_project(
    state: &AppState,
    headers: &HeaderMap,
) -> Result<Uuid, AnalyticsError> {
    if let Some(token) = bearer_token(headers) {
        if token.starts_with("ast_share_") {
            return state
                .postgres
                .authenticate_share_link(token)
                .await?
                .ok_or(AnalyticsError::Unauthorized);
        }
        if let Some(api_key) = state.postgres.authenticate_api_key(token).await? {
            if !matches!(api_key.scope.as_str(), "read" | "manage") {
                return Err(AnalyticsError::Forbidden);
            }
            return Ok(api_key.project_id);
        }
        return state
            .postgres
            .authenticate_share_link(token)
            .await?
            .ok_or(AnalyticsError::Unauthorized);
    }

    let user_id = crate::auth::authenticated_user_id(state, headers)
        .await?
        .ok_or(AnalyticsError::Unauthorized)?;
    let project_id = project_id_from_query(headers)?;
    state
        .postgres
        .project_member_role(project_id, user_id)
        .await?
        .ok_or(AnalyticsError::Forbidden)?;
    Ok(project_id)
}

fn project_id_from_query(headers: &HeaderMap) -> Result<Uuid, AnalyticsError> {
    if let Some(project_id) = headers
        .get("x-aster-project-id")
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.parse::<Uuid>().ok())
    {
        return Ok(project_id);
    }

    let uri = headers
        .get("x-aster-request-uri")
        .and_then(|value| value.to_str().ok())
        .ok_or(AnalyticsError::Unauthorized)?;
    let query = uri
        .split_once('?')
        .map(|(_, query)| query)
        .unwrap_or_default();
    url::form_urlencoded::parse(query.as_bytes())
        .find_map(|(key, value)| {
            (key == "project_id")
                .then(|| value.parse::<Uuid>().ok())
                .flatten()
        })
        .ok_or(AnalyticsError::Invalid(
            "project_id is required for browser sessions",
        ))
}

fn resolve_timezone(query: &AnalyticsQuery) -> Result<Tz, AnalyticsError> {
    query
        .timezone
        .as_deref()
        .unwrap_or("UTC")
        .parse::<Tz>()
        .map_err(|_| AnalyticsError::Invalid("timezone must be a valid IANA timezone"))
}

fn today_in_timezone(query: &AnalyticsQuery) -> Result<NaiveDate, AnalyticsError> {
    let timezone = resolve_timezone(query)?;
    Ok(Utc::now().with_timezone(&timezone).date_naive())
}

fn resolve_date_range(
    query: &AnalyticsQuery,
    today: NaiveDate,
) -> Result<(NaiveDate, NaiveDate), AnalyticsError> {
    for value in [
        query.device.as_ref(),
        query.browser.as_ref(),
        query.os.as_ref(),
        query.source.as_ref(),
        query.campaign.as_ref(),
        query.pathname.as_ref(),
        query.country.as_ref(),
        query.region.as_ref(),
        query.city.as_ref(),
    ]
    .into_iter()
    .flatten()
    {
        if value.len() > 256 {
            return Err(AnalyticsError::Invalid(
                "filter values must not exceed 256 bytes",
            ));
        }
    }

    let to = query.to.unwrap_or(today);
    let from = query.from.unwrap_or(to - Duration::days(29));
    if from > to {
        return Err(AnalyticsError::Invalid("from must be on or before to"));
    }
    if to.signed_duration_since(from).num_days() > 364 {
        return Err(AnalyticsError::Invalid("date range cannot exceed 365 days"));
    }
    Ok((from, to))
}

fn resolve_limit(limit: Option<u8>) -> Result<u8, AnalyticsError> {
    let limit = limit.unwrap_or(10);
    if !(1..=50).contains(&limit) {
        return Err(AnalyticsError::Invalid("limit must be between 1 and 50"));
    }
    Ok(limit)
}

fn resolve_offset(offset: Option<u32>) -> Result<u32, AnalyticsError> {
    let offset = offset.unwrap_or(0);
    if offset > 10_000 {
        return Err(AnalyticsError::Invalid("offset must not exceed 10000"));
    }
    Ok(offset)
}

fn query_parameters<'a>(
    project_id: &'a str,
    from: &'a str,
    to: &'a str,
    query: &'a AnalyticsQuery,
) -> [(&'static str, &'a str); 13] {
    [
        ("project_id", project_id),
        ("from", from),
        ("to", to),
        ("device", query.device.as_deref().unwrap_or("")),
        ("browser", query.browser.as_deref().unwrap_or("")),
        ("os", query.os.as_deref().unwrap_or("")),
        ("source", query.source.as_deref().unwrap_or("")),
        ("campaign", query.campaign.as_deref().unwrap_or("")),
        ("pathname", query.pathname.as_deref().unwrap_or("")),
        ("country", query.country.as_deref().unwrap_or("")),
        ("region", query.region.as_deref().unwrap_or("")),
        ("city", query.city.as_deref().unwrap_or("")),
        ("timezone", query.timezone.as_deref().unwrap_or("UTC")),
    ]
}

fn fill_timeseries(
    points: Vec<TimeSeriesPoint>,
    from: NaiveDate,
    to: NaiveDate,
) -> Vec<TimeSeriesPoint> {
    let mut points_by_date = points
        .into_iter()
        .map(|point| (point.date.clone(), point))
        .collect::<HashMap<_, _>>();
    let mut filled = Vec::with_capacity((to - from).num_days() as usize + 1);
    let mut date = from;

    loop {
        let key = date.format("%Y-%m-%d").to_string();
        filled.push(points_by_date.remove(&key).unwrap_or(TimeSeriesPoint {
            date: key,
            pageviews: 0,
            visitors: 0,
        }));

        if date == to {
            break;
        }
        date += Duration::days(1);
    }

    filled
}

fn local_midnight_utc(date: NaiveDate, timezone: Tz) -> DateTime<Utc> {
    let mut local = date.and_hms_opt(0, 0, 0).expect("midnight is valid");
    for _ in 0..=24 * 60 {
        if let Some(value) = timezone.from_local_datetime(&local).earliest() {
            return value.with_timezone(&Utc);
        }
        local += Duration::minutes(1);
    }
    unreachable!("timezone has no valid local time within a day")
}

fn fill_hourly_timeseries(
    points: Vec<TimeSeriesPoint>,
    from: NaiveDate,
    to: NaiveDate,
    timezone: Tz,
) -> Vec<TimeSeriesPoint> {
    let mut points_by_hour = points
        .into_iter()
        .filter_map(|point| {
            let timestamp = point.date.parse::<i64>().ok()?;
            Some((timestamp, point))
        })
        .collect::<HashMap<_, _>>();
    let start = local_midnight_utc(from, timezone);
    let end = local_midnight_utc(
        to.succ_opt().expect("end date must be representable"),
        timezone,
    );
    let mut filled = Vec::with_capacity((end - start).num_hours().max(0) as usize);
    let mut hour = start;

    while hour < end {
        let key = hour.timestamp();
        let date = hour
            .with_timezone(&timezone)
            .format("%Y-%m-%dT%H:%M:%S%:z")
            .to_string();
        let mut point = points_by_hour.remove(&key).unwrap_or(TimeSeriesPoint {
            date: date.clone(),
            pageviews: 0,
            visitors: 0,
        });
        point.date = date;
        filled.push(point);
        hour += Duration::hours(1);
    }

    filled
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CreateShareLinkRequest {
    expires_in_days: Option<i64>,
    name: Option<String>,
}

#[derive(Debug, Serialize)]
pub struct CreatedShareLink {
    pub id: Uuid,
    pub name: String,
    pub token: String,
    pub expires_at: chrono::DateTime<Utc>,
}

pub async fn create_share_link(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(input): Json<CreateShareLinkRequest>,
) -> Result<(StatusCode, Json<CreatedShareLink>), AnalyticsError> {
    let project_id = authenticate_manage_project(&state, &headers).await?;
    let expires_in_days = input.expires_in_days.unwrap_or(30);
    if !(1..=365).contains(&expires_in_days) {
        return Err(AnalyticsError::Invalid(
            "expires_in_days must be between 1 and 365",
        ));
    }
    let name = input.name.as_deref().unwrap_or("Shared dashboard").trim();
    if name.is_empty() || name.len() > 80 {
        return Err(AnalyticsError::Invalid("name must contain 1 to 80 bytes"));
    }
    let token = format!(
        "ast_share_{}{}",
        Uuid::new_v4().simple(),
        Uuid::new_v4().simple()
    );
    let expires_at = Utc::now() + Duration::days(expires_in_days);
    let link = state
        .postgres
        .create_share_link(project_id, name, &token, expires_at)
        .await?;
    Ok((
        StatusCode::CREATED,
        Json(CreatedShareLink {
            id: link.id,
            name: link.name,
            token,
            expires_at: link.expires_at,
        }),
    ))
}

pub async fn list_share_links(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> Result<Json<Vec<aster_storage::ShareLink>>, AnalyticsError> {
    let project_id = authenticate_manage_project(&state, &headers).await?;
    Ok(Json(state.postgres.list_share_links(project_id).await?))
}

pub async fn revoke_share_link(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(link_id): Path<Uuid>,
) -> Result<StatusCode, AnalyticsError> {
    let project_id = authenticate_manage_project(&state, &headers).await?;
    if !state
        .postgres
        .revoke_share_link(project_id, link_id)
        .await?
    {
        return Err(AnalyticsError::NotFound("share link not found"));
    }
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CreateAnnotationRequest {
    date: NaiveDate,
    label: String,
}

pub async fn annotations(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(query): Query<AnalyticsQuery>,
) -> Result<Json<Vec<aster_storage::AnalyticsAnnotation>>, AnalyticsError> {
    let project_id = authenticate_project(&state, &headers).await?;
    let (from, to) = resolve_date_range(&query, today_in_timezone(&query)?)?;
    Ok(Json(
        state
            .postgres
            .list_annotations(project_id, from, to)
            .await?,
    ))
}

pub async fn create_annotation(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(input): Json<CreateAnnotationRequest>,
) -> Result<(StatusCode, Json<aster_storage::AnalyticsAnnotation>), AnalyticsError> {
    let project_id = authenticate_manage_project(&state, &headers).await?;
    let label = input.label.trim();
    if label.is_empty() || label.len() > 160 {
        return Err(AnalyticsError::Invalid("label must contain 1 to 160 bytes"));
    }
    let annotation = state
        .postgres
        .create_annotation(project_id, input.date, label)
        .await?;
    Ok((StatusCode::CREATED, Json(annotation)))
}

pub async fn delete_annotation(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(annotation_id): Path<Uuid>,
) -> Result<StatusCode, AnalyticsError> {
    let project_id = authenticate_manage_project(&state, &headers).await?;
    if !state
        .postgres
        .delete_annotation(project_id, annotation_id)
        .await?
    {
        return Err(AnalyticsError::NotFound("annotation not found"));
    }
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct SavedSegmentFilters {
    pub device: String,
    pub browser: String,
    pub os: String,
    pub source: String,
    pub campaign: String,
    pub pathname: String,
    pub country: String,
    pub region: String,
    pub city: String,
}
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SavedSegmentRequest {
    name: String,
    filters: SavedSegmentFilters,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SavedFunnelRequest {
    name: String,
    steps: Vec<String>,
    mode: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GoalDefinitionRequest {
    name: String,
    goal_type: Option<String>,
    event_name: Option<String>,
    pathname: Option<String>,
    revenue_property: Option<String>,
    currency_property: Option<String>,
    property_filters: Option<BTreeMap<String, serde_json::Value>>,
}

struct ValidatedGoalDefinition {
    name: String,
    goal_type: String,
    event_name: Option<String>,
    pathname: Option<String>,
    revenue_property: Option<String>,
    currency_property: Option<String>,
    property_filters: serde_json::Value,
}

fn validate_segment_name(name: &str) -> Result<&str, AnalyticsError> {
    let name = name.trim();
    if name.is_empty() || name.len() > 80 {
        return Err(AnalyticsError::Invalid(
            "segment name must contain 1 to 80 bytes",
        ));
    }
    Ok(name)
}

fn validate_segment_filters(filters: &SavedSegmentFilters) -> Result<(), AnalyticsError> {
    let bounded = [
        ("device", filters.device.as_str(), 128),
        ("browser", filters.browser.as_str(), 128),
        ("os", filters.os.as_str(), 128),
        ("source", filters.source.as_str(), 512),
        ("campaign", filters.campaign.as_str(), 512),
        ("pathname", filters.pathname.as_str(), 2048),
        ("country", filters.country.as_str(), 128),
        ("region", filters.region.as_str(), 128),
        ("city", filters.city.as_str(), 128),
    ];
    if bounded.iter().any(|(_, value, max)| value.len() > *max) {
        return Err(AnalyticsError::Invalid(
            "saved segment filter values exceed their maximum length",
        ));
    }
    Ok(())
}
fn validate_goal_definition(
    input: GoalDefinitionRequest,
) -> Result<ValidatedGoalDefinition, AnalyticsError> {
    let name = input.name.trim();
    if name.is_empty() || name.len() > 120 {
        return Err(AnalyticsError::Invalid(
            "goal name must contain 1 to 120 bytes",
        ));
    }
    let filters = input.property_filters.unwrap_or_default();
    if filters.len() > 3 {
        return Err(AnalyticsError::Invalid(
            "goal property filters support at most three properties",
        ));
    }
    for (key, value) in &filters {
        if key.trim().is_empty() || key.trim() != key.as_str() || key.len() > 128 {
            return Err(AnalyticsError::Invalid(
                "goal property names must contain 1 to 128 bytes without surrounding whitespace",
            ));
        }
        match value {
            serde_json::Value::String(value) if !value.is_empty() && value.len() <= 256 => {}
            serde_json::Value::Number(value) if value.to_string().len() <= 256 => {}
            serde_json::Value::Bool(_) => {}
            _ => {
                return Err(AnalyticsError::Invalid(
                    "goal property values must be non-empty strings, numbers or booleans of at most 256 bytes",
                ));
            }
        }
    }
    let property_filters =
        serde_json::to_value(filters).expect("serializing a goal property filter map cannot fail");
    let goal_type = input.goal_type.as_deref().unwrap_or("event");
    let (event_name, pathname, revenue_property, currency_property) = match goal_type {
        "event" => {
            let event_name = input.event_name.as_deref().unwrap_or("").trim();
            if event_name.is_empty() || event_name.len() > 100 {
                return Err(AnalyticsError::Invalid(
                    "event goals require an event_name of 1 to 100 bytes",
                ));
            }
            if input.pathname.is_some()
                || input.revenue_property.is_some()
                || input.currency_property.is_some()
            {
                return Err(AnalyticsError::Invalid(
                    "event goals cannot specify pageview or revenue properties",
                ));
            }
            (Some(event_name.to_owned()), None, None, None)
        }
        "pageview" => {
            let pathname = input.pathname.as_deref().unwrap_or("").trim();
            if !pathname.starts_with('/') || pathname.len() > 2048 {
                return Err(AnalyticsError::Invalid(
                    "pageview goals require an absolute pathname of at most 2048 bytes",
                ));
            }
            if input.event_name.is_some()
                || input.revenue_property.is_some()
                || input.currency_property.is_some()
            {
                return Err(AnalyticsError::Invalid(
                    "pageview goals cannot specify event or revenue properties",
                ));
            }
            (None, Some(pathname.to_owned()), None, None)
        }
        "revenue" => {
            let event_name = input.event_name.as_deref().unwrap_or("").trim();
            let revenue_property = input.revenue_property.as_deref().unwrap_or("").trim();
            let currency_property = input
                .currency_property
                .as_deref()
                .map(str::trim)
                .filter(|value| !value.is_empty());
            if event_name.is_empty() || event_name.len() > 100 {
                return Err(AnalyticsError::Invalid(
                    "revenue goals require an event_name of 1 to 100 bytes",
                ));
            }
            if revenue_property.is_empty() || revenue_property.len() > 128 {
                return Err(AnalyticsError::Invalid(
                    "revenue goals require a revenue_property of 1 to 128 bytes",
                ));
            }
            if currency_property.is_some_and(|value| value.len() > 128) {
                return Err(AnalyticsError::Invalid(
                    "currency_property must not exceed 128 bytes",
                ));
            }
            if input.pathname.is_some() {
                return Err(AnalyticsError::Invalid(
                    "revenue goals cannot specify a pathname",
                ));
            }
            (
                Some(event_name.to_owned()),
                None,
                Some(revenue_property.to_owned()),
                currency_property.map(str::to_owned),
            )
        }
        _ => {
            return Err(AnalyticsError::Invalid(
                "goal_type must be event, pageview or revenue",
            ));
        }
    };
    Ok(ValidatedGoalDefinition {
        name: name.to_owned(),
        goal_type: goal_type.to_owned(),
        event_name,
        pathname,
        revenue_property,
        currency_property,
        property_filters,
    })
}

fn validate_saved_funnel_name(name: &str) -> Result<&str, AnalyticsError> {
    let name = name.trim();
    if name.is_empty() || name.len() > 80 {
        return Err(AnalyticsError::Invalid(
            "funnel name must contain 1 to 80 bytes",
        ));
    }
    Ok(name)
}

fn validate_saved_funnel_steps(steps: &[String]) -> Result<(), AnalyticsError> {
    if !(2..=8).contains(&steps.len())
        || steps
            .iter()
            .any(|step| step.trim().is_empty() || step.trim() != step || step.len() > 100)
    {
        return Err(AnalyticsError::Invalid(
            "saved funnel requires 2 to 8 non-empty steps of at most 100 bytes",
        ));
    }
    for step in steps {
        if let Some(raw_goal_id) = step.strip_prefix("goal:") {
            Uuid::parse_str(raw_goal_id)
                .map_err(|_| AnalyticsError::Invalid("goal steps must use goal:<uuid> syntax"))?;
        }
    }
    Ok(())
}

fn validate_saved_funnel_mode(mode: Option<&str>) -> Result<&str, AnalyticsError> {
    match mode.unwrap_or("sequential") {
        "sequential" | "flexible" | "strict" => Ok(mode.unwrap_or("sequential")),
        _ => Err(AnalyticsError::Invalid(
            "funnel mode must be sequential, flexible or strict",
        )),
    }
}

async fn validate_saved_funnel_goals(
    state: &AppState,
    project_id: Uuid,
    steps: &[String],
) -> Result<(), AnalyticsError> {
    let goal_ids = steps
        .iter()
        .filter_map(|step| step.strip_prefix("goal:"))
        .map(Uuid::parse_str)
        .collect::<Result<Vec<_>, _>>()
        .map_err(|_| AnalyticsError::Invalid("goal steps must use goal:<uuid> syntax"))?;
    if goal_ids.is_empty() {
        return Ok(());
    }
    let goals = state.postgres.list_goals(project_id).await?;
    if goal_ids
        .iter()
        .any(|goal_id| !goals.iter().any(|goal| goal.id == *goal_id))
    {
        return Err(AnalyticsError::NotFound("saved funnel goal not found"));
    }
    Ok(())
}

fn segment_filters_json(filters: SavedSegmentFilters) -> serde_json::Value {
    serde_json::json!({ "device": filters.device, "browser": filters.browser, "os": filters.os, "source": filters.source, "campaign": filters.campaign, "pathname": filters.pathname, "country": filters.country, "region": filters.region, "city": filters.city })
}
pub async fn saved_segments(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> Result<Json<Vec<aster_storage::SavedSegment>>, AnalyticsError> {
    let project_id = authenticate_project(&state, &headers).await?;
    Ok(Json(state.postgres.list_saved_segments(project_id).await?))
}
pub async fn create_saved_segment(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(input): Json<SavedSegmentRequest>,
) -> Result<(StatusCode, Json<aster_storage::SavedSegment>), AnalyticsError> {
    let project_id = authenticate_manage_project(&state, &headers).await?;
    let name = validate_segment_name(&input.name)?;
    validate_segment_filters(&input.filters)?;
    let filters = segment_filters_json(input.filters);
    let segment = state
        .postgres
        .create_saved_segment(project_id, name, &filters)
        .await?;
    Ok((StatusCode::CREATED, Json(segment)))
}
pub async fn update_saved_segment(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(segment_id): Path<Uuid>,
    Json(input): Json<SavedSegmentRequest>,
) -> Result<Json<aster_storage::SavedSegment>, AnalyticsError> {
    let project_id = authenticate_manage_project(&state, &headers).await?;
    let name = validate_segment_name(&input.name)?;
    validate_segment_filters(&input.filters)?;
    let filters = segment_filters_json(input.filters);
    let segment = state
        .postgres
        .update_saved_segment(project_id, segment_id, name, &filters)
        .await?
        .ok_or(AnalyticsError::NotFound("saved segment not found"))?;
    Ok(Json(segment))
}
pub async fn delete_saved_segment(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(segment_id): Path<Uuid>,
) -> Result<StatusCode, AnalyticsError> {
    let project_id = authenticate_manage_project(&state, &headers).await?;
    if !state
        .postgres
        .delete_saved_segment(project_id, segment_id)
        .await?
    {
        return Err(AnalyticsError::NotFound("saved segment not found"));
    }
    Ok(StatusCode::NO_CONTENT)
}

pub async fn goal_definitions(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> Result<Json<Vec<aster_storage::Goal>>, AnalyticsError> {
    let project_id = authenticate_project(&state, &headers).await?;
    Ok(Json(state.postgres.list_goals(project_id).await?))
}

pub async fn create_goal_definition(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(input): Json<GoalDefinitionRequest>,
) -> Result<(StatusCode, Json<aster_storage::Goal>), AnalyticsError> {
    let project_id = authenticate_manage_project(&state, &headers).await?;
    let goal = validate_goal_definition(input)?;
    let created = state
        .postgres
        .create_goal(
            aster_storage::NewGoal {
                project_id,
                name: &goal.name,
                goal_type: &goal.goal_type,
                event_name: goal.event_name.as_deref(),
                pathname: goal.pathname.as_deref(),
                revenue_property: goal.revenue_property.as_deref(),
                currency_property: goal.currency_property.as_deref(),
                property_filters: &goal.property_filters,
            },
            None,
        )
        .await?;
    Ok((StatusCode::CREATED, Json(created)))
}

pub async fn update_goal_definition(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(goal_id): Path<Uuid>,
    Json(input): Json<GoalDefinitionRequest>,
) -> Result<Json<aster_storage::Goal>, AnalyticsError> {
    let project_id = authenticate_manage_project(&state, &headers).await?;
    let goal = validate_goal_definition(input)?;
    let updated = state
        .postgres
        .update_goal(
            project_id,
            goal_id,
            aster_storage::NewGoal {
                project_id,
                name: &goal.name,
                goal_type: &goal.goal_type,
                event_name: goal.event_name.as_deref(),
                pathname: goal.pathname.as_deref(),
                revenue_property: goal.revenue_property.as_deref(),
                currency_property: goal.currency_property.as_deref(),
                property_filters: &goal.property_filters,
            },
        )
        .await?
        .ok_or(AnalyticsError::NotFound("goal not found"))?;
    Ok(Json(updated))
}

pub async fn delete_goal_definition(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(goal_id): Path<Uuid>,
) -> Result<StatusCode, AnalyticsError> {
    let project_id = authenticate_manage_project(&state, &headers).await?;
    if state
        .postgres
        .goal_used_by_saved_funnel(project_id, goal_id)
        .await?
    {
        return Err(AnalyticsError::Invalid(
            "goal is used by a saved funnel; remove it from the funnel before deleting the goal",
        ));
    }
    if !state.postgres.delete_goal(project_id, goal_id).await? {
        return Err(AnalyticsError::NotFound("goal not found"));
    }
    Ok(StatusCode::NO_CONTENT)
}

pub async fn saved_funnels(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> Result<Json<Vec<aster_storage::SavedFunnel>>, AnalyticsError> {
    let project_id = authenticate_project(&state, &headers).await?;
    Ok(Json(state.postgres.list_saved_funnels(project_id).await?))
}

pub async fn create_saved_funnel(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(input): Json<SavedFunnelRequest>,
) -> Result<(StatusCode, Json<aster_storage::SavedFunnel>), AnalyticsError> {
    let project_id = authenticate_manage_project(&state, &headers).await?;
    let name = validate_saved_funnel_name(&input.name)?;
    validate_saved_funnel_steps(&input.steps)?;
    validate_saved_funnel_goals(&state, project_id, &input.steps).await?;
    let mode = validate_saved_funnel_mode(input.mode.as_deref())?;
    let steps = serde_json::to_value(&input.steps)
        .expect("serializing a vector of funnel steps cannot fail");
    let funnel = state
        .postgres
        .create_saved_funnel(project_id, name, &steps, mode)
        .await?;
    Ok((StatusCode::CREATED, Json(funnel)))
}

pub async fn update_saved_funnel(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(funnel_id): Path<Uuid>,
    Json(input): Json<SavedFunnelRequest>,
) -> Result<Json<aster_storage::SavedFunnel>, AnalyticsError> {
    let project_id = authenticate_manage_project(&state, &headers).await?;
    let name = validate_saved_funnel_name(&input.name)?;
    validate_saved_funnel_steps(&input.steps)?;
    validate_saved_funnel_goals(&state, project_id, &input.steps).await?;
    let mode = validate_saved_funnel_mode(input.mode.as_deref())?;
    let steps = serde_json::to_value(&input.steps)
        .expect("serializing a vector of funnel steps cannot fail");
    let funnel = state
        .postgres
        .update_saved_funnel(project_id, funnel_id, name, &steps, mode)
        .await?
        .ok_or(AnalyticsError::NotFound("saved funnel not found"))?;
    Ok(Json(funnel))
}

pub async fn delete_saved_funnel(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(funnel_id): Path<Uuid>,
) -> Result<StatusCode, AnalyticsError> {
    let project_id = authenticate_manage_project(&state, &headers).await?;
    if !state
        .postgres
        .delete_saved_funnel(project_id, funnel_id)
        .await?
    {
        return Err(AnalyticsError::NotFound("saved funnel not found"));
    }
    Ok(StatusCode::NO_CONTENT)
}

pub async fn realtime(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> Result<Json<RealtimeResponse>, AnalyticsError> {
    let project_id = authenticate_project(&state, &headers).await?;
    let project_id = project_id.to_string();
    let parameters = [("project_id", project_id.as_str())];

    let (mut summaries, top_pages, top_sources) = tokio::try_join!(
        state
            .clickhouse
            .query_json::<RealtimeSummary>(REALTIME_SUMMARY_QUERY, &parameters),
        state
            .clickhouse
            .query_json::<TopItem>(REALTIME_PAGES_QUERY, &parameters),
        state
            .clickhouse
            .query_json::<TopItem>(REALTIME_SOURCES_QUERY, &parameters),
    )?;

    let summary = summaries.pop().unwrap_or_default();
    Ok(Json(RealtimeResponse {
        active_visitors: summary.active_visitors,
        pageviews: summary.pageviews,
        top_pages,
        top_sources,
        generated_at: Utc::now().to_rfc3339(),
    }))
}

pub async fn analytics_settings(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> Result<Json<AnalyticsSettings>, AnalyticsError> {
    let project_id = authenticate_project(&state, &headers).await?;
    let timezone = state.postgres.project_timezone(project_id).await?;
    timezone
        .parse::<Tz>()
        .map_err(|_| AnalyticsError::Invalid("project timezone is not a valid IANA timezone"))?;
    Ok(Json(AnalyticsSettings { timezone }))
}

pub async fn summary(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(query): Query<AnalyticsQuery>,
) -> Result<Json<AnalyticsSummary>, AnalyticsError> {
    let project_id = authenticate_project(&state, &headers).await?;
    let (from, to) = resolve_date_range(&query, today_in_timezone(&query)?)?;
    let project_id = project_id.to_string();
    let from = from.format("%Y-%m-%d").to_string();
    let to = to.format("%Y-%m-%d").to_string();
    let parameters = query_parameters(&project_id, &from, &to, &query);
    let mut rows = state
        .clickhouse
        .query_json::<AnalyticsSummary>(SUMMARY_QUERY, &parameters)
        .await?;
    Ok(Json(rows.pop().unwrap_or_default()))
}

pub async fn timeseries(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(query): Query<AnalyticsQuery>,
) -> Result<Json<Vec<TimeSeriesPoint>>, AnalyticsError> {
    let project_id = authenticate_project(&state, &headers).await?;
    let (from_date, to_date) = resolve_date_range(&query, today_in_timezone(&query)?)?;
    let project_id = project_id.to_string();
    let from = from_date.format("%Y-%m-%d").to_string();
    let to = to_date.format("%Y-%m-%d").to_string();
    let parameters = query_parameters(&project_id, &from, &to, &query);
    match query.granularity.as_deref().unwrap_or("day") {
        "day" => {
            let points = state
                .clickhouse
                .query_json(TIMESERIES_QUERY, &parameters)
                .await?;
            Ok(Json(fill_timeseries(points, from_date, to_date)))
        }
        "hour" => {
            if (to_date - from_date).num_days() > 30 {
                return Err(AnalyticsError::Invalid(
                    "hourly timeseries supports date ranges of at most 31 days",
                ));
            }
            let points = state
                .clickhouse
                .query_json(TIMESERIES_HOURLY_QUERY, &parameters)
                .await?;
            Ok(Json(fill_hourly_timeseries(
                points,
                from_date,
                to_date,
                resolve_timezone(&query)?,
            )))
        }
        _ => Err(AnalyticsError::Invalid("granularity must be day or hour")),
    }
}

pub async fn retention_cohorts(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(query): Query<AnalyticsQuery>,
) -> Result<Json<Vec<RetentionCohortMetric>>, AnalyticsError> {
    let project_id = authenticate_project(&state, &headers).await?;
    let (from, to) = resolve_date_range(&query, today_in_timezone(&query)?)?;
    let project_id = project_id.to_string();
    let from = from.format("%Y-%m-%d").to_string();
    let to = to.format("%Y-%m-%d").to_string();
    let parameters = query_parameters(&project_id, &from, &to, &query);
    Ok(Json(
        state
            .clickhouse
            .query_json(RETENTION_COHORTS_QUERY, &parameters)
            .await?,
    ))
}

pub async fn new_returning_visitors(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(query): Query<AnalyticsQuery>,
) -> Result<Json<Vec<NewReturningVisitorMetric>>, AnalyticsError> {
    let project_id = authenticate_project(&state, &headers).await?;
    let (from, to) = resolve_date_range(&query, today_in_timezone(&query)?)?;
    let project_id = project_id.to_string();
    let from = from.format("%Y-%m-%d").to_string();
    let to = to.format("%Y-%m-%d").to_string();
    let parameters = query_parameters(&project_id, &from, &to, &query);
    Ok(Json(
        state
            .clickhouse
            .query_json(NEW_RETURNING_VISITORS_QUERY, &parameters)
            .await?,
    ))
}

pub async fn top_pages(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(query): Query<AnalyticsQuery>,
) -> Result<Json<Vec<TopItem>>, AnalyticsError> {
    let project_id = authenticate_project(&state, &headers).await?;
    let (from, to) = resolve_date_range(&query, today_in_timezone(&query)?)?;
    let limit = resolve_limit(query.limit)?;
    let offset = resolve_offset(query.offset)?;
    let project_id = project_id.to_string();
    let from = from.format("%Y-%m-%d").to_string();
    let to = to.format("%Y-%m-%d").to_string();
    let limit = limit.to_string();
    let offset = offset.to_string();
    let mut parameters = query_parameters(&project_id, &from, &to, &query).to_vec();
    parameters.push(("limit", &limit));
    parameters.push(("offset", &offset));
    Ok(Json(
        state
            .clickhouse
            .query_json(TOP_PAGES_QUERY, &parameters)
            .await?,
    ))
}

pub async fn goals(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(query): Query<AnalyticsQuery>,
) -> Result<Json<Vec<GoalAnalytics>>, AnalyticsError> {
    let project_id = authenticate_project(&state, &headers).await?;
    let (from, to) = resolve_date_range(&query, today_in_timezone(&query)?)?;
    let goals = state.postgres.list_goals(project_id).await?;
    if goals.is_empty() {
        return Ok(Json(Vec::new()));
    }

    let event_goals = goals
        .iter()
        .filter(|goal| goal.goal_type == "event")
        .collect::<Vec<_>>();
    let pageview_goals = goals
        .iter()
        .filter(|goal| goal.goal_type == "pageview")
        .collect::<Vec<_>>();
    let revenue_goals = goals
        .iter()
        .filter(|goal| goal.goal_type == "revenue")
        .collect::<Vec<_>>();

    let project_id = project_id.to_string();
    let from = from.format("%Y-%m-%d").to_string();
    let to = to.format("%Y-%m-%d").to_string();
    let base_parameters = vec![
        ("project_id".to_owned(), project_id),
        ("from".to_owned(), from),
        ("to".to_owned(), to),
        (
            "device".to_owned(),
            query.device.clone().unwrap_or_default(),
        ),
        (
            "browser".to_owned(),
            query.browser.clone().unwrap_or_default(),
        ),
        ("os".to_owned(), query.os.clone().unwrap_or_default()),
        (
            "source".to_owned(),
            query.source.clone().unwrap_or_default(),
        ),
        (
            "campaign".to_owned(),
            query.campaign.clone().unwrap_or_default(),
        ),
        (
            "pathname".to_owned(),
            query.pathname.clone().unwrap_or_default(),
        ),
        (
            "country".to_owned(),
            query.country.clone().unwrap_or_default(),
        ),
        (
            "region".to_owned(),
            query.region.clone().unwrap_or_default(),
        ),
        ("city".to_owned(), query.city.clone().unwrap_or_default()),
        (
            "timezone".to_owned(),
            query.timezone.clone().unwrap_or_else(|| "UTC".to_owned()),
        ),
    ];

    let event_rows = if event_goals.is_empty() {
        Vec::new()
    } else {
        let goal_tuples = (0..event_goals.len())
            .map(|index| {
                format!(
                    "tuple({{goal_id_{index}:String}}, {{event_{index}:String}}, {{filters_{index}:String}})"
                )
            })
            .collect::<Vec<_>>()
            .join(", ");
        let sql = format!(
            "SELECT goal.1 AS goal_id, count() AS events, uniqCombined64(distinct_id) AS visitors \\
             FROM events FINAL ARRAY JOIN [{goal_tuples}] AS goal \\
             WHERE project_id = {{project_id:UUID}} AND device_type != 'bot' \\
             AND ({{device:String}} = '' OR device_type = {{device:String}}) \\
             AND ({{browser:String}} = '' OR browser = {{browser:String}}) \\
             AND ({{os:String}} = '' OR operating_system = {{os:String}}) \\
             AND ({{source:String}} = '' OR referrer_source = {{source:String}}) \\
             AND ({{campaign:String}} = '' OR utm_campaign = {{campaign:String}}) \\
             AND ({{pathname:String}} = '' OR pathname = {{pathname:String}}) \\
             AND ({{country:String}} = '' OR country_code = {{country:String}}) \\
             AND ({{region:String}} = '' OR region = {{region:String}}) \\
             AND ({{city:String}} = '' OR city = {{city:String}}) \\
             AND event_name = goal.2 \\
             AND {GOAL_PROPERTY_FILTER_PREDICATE} \\
             AND occurred_at >= toDateTime({{from:Date}}, {{timezone:String}}) \\
             AND occurred_at < toDateTime({{to:Date}}, {{timezone:String}}) + INTERVAL 1 DAY \\
             GROUP BY goal_id FORMAT JSONEachRow"
        );
        let mut parameters = base_parameters.clone();
        for (index, goal) in event_goals.iter().enumerate() {
            parameters.push((format!("goal_id_{index}"), goal.id.to_string()));
            parameters.push((
                format!("event_{index}"),
                goal.event_name.clone().unwrap_or_default(),
            ));
            parameters.push((
                format!("filters_{index}"),
                goal.property_filters.to_string(),
            ));
        }
        let parameter_refs = parameters
            .iter()
            .map(|(name, value)| (name.as_str(), value.as_str()))
            .collect::<Vec<_>>();
        state
            .clickhouse
            .query_json::<GoalCountRow>(&sql, &parameter_refs)
            .await?
    };

    let pageview_rows = if pageview_goals.is_empty() {
        Vec::new()
    } else {
        let goal_tuples = (0..pageview_goals.len())
            .map(|index| {
                format!(
                    "tuple({{goal_id_{index}:String}}, {{path_{index}:String}}, {{filters_{index}:String}})"
                )
            })
            .collect::<Vec<_>>()
            .join(", ");
        let sql = format!(
            "SELECT goal.1 AS goal_id, count() AS events, uniqCombined64(distinct_id) AS visitors \\
             FROM events FINAL ARRAY JOIN [{goal_tuples}] AS goal \\
             WHERE project_id = {{project_id:UUID}} AND device_type != 'bot' \\
             AND ({{device:String}} = '' OR device_type = {{device:String}}) \\
             AND ({{browser:String}} = '' OR browser = {{browser:String}}) \\
             AND ({{os:String}} = '' OR operating_system = {{os:String}}) \\
             AND ({{source:String}} = '' OR referrer_source = {{source:String}}) \\
             AND ({{campaign:String}} = '' OR utm_campaign = {{campaign:String}}) \\
             AND ({{pathname:String}} = '' OR pathname = {{pathname:String}}) \\
             AND ({{country:String}} = '' OR country_code = {{country:String}}) \\
             AND ({{region:String}} = '' OR region = {{region:String}}) \\
             AND ({{city:String}} = '' OR city = {{city:String}}) \\
             AND event_name = 'pageview' AND pathname = goal.2 \\
             AND {GOAL_PROPERTY_FILTER_PREDICATE} \\
             AND occurred_at >= toDateTime({{from:Date}}, {{timezone:String}}) \\
             AND occurred_at < toDateTime({{to:Date}}, {{timezone:String}}) + INTERVAL 1 DAY \\
             GROUP BY goal_id FORMAT JSONEachRow"
        );
        let mut parameters = base_parameters.clone();
        for (index, goal) in pageview_goals.iter().enumerate() {
            parameters.push((format!("goal_id_{index}"), goal.id.to_string()));
            parameters.push((
                format!("path_{index}"),
                goal.pathname.clone().unwrap_or_default(),
            ));
            parameters.push((
                format!("filters_{index}"),
                goal.property_filters.to_string(),
            ));
        }
        let parameter_refs = parameters
            .iter()
            .map(|(name, value)| (name.as_str(), value.as_str()))
            .collect::<Vec<_>>();
        state
            .clickhouse
            .query_json::<GoalCountRow>(&sql, &parameter_refs)
            .await?
    };

    let revenue_rows = if revenue_goals.is_empty() {
        Vec::new()
    } else {
        let goal_tuples = (0..revenue_goals.len())
            .map(|index| {
                format!(
                    "tuple({{goal_id_{index}:String}}, {{event_{index}:String}}, {{revenue_{index}:String}}, {{currency_{index}:String}}, {{filters_{index}:String}})"
                )
            })
            .collect::<Vec<_>>()
            .join(", ");
        let sql = format!(
            "SELECT goal.1 AS goal_id, \\
             if(goal.4 = '', '', JSONExtractString(properties, goal.4)) AS currency, \\
             sum(JSONExtractFloat(properties, goal.3)) AS amount, \\
             count() AS events, uniqCombined64(distinct_id) AS visitors \\
             FROM events FINAL ARRAY JOIN [{goal_tuples}] AS goal \\
             WHERE project_id = {{project_id:UUID}} AND device_type != 'bot' \\
             AND ({{device:String}} = '' OR device_type = {{device:String}}) \\
             AND ({{browser:String}} = '' OR browser = {{browser:String}}) \\
             AND ({{os:String}} = '' OR operating_system = {{os:String}}) \\
             AND ({{source:String}} = '' OR referrer_source = {{source:String}}) \\
             AND ({{campaign:String}} = '' OR utm_campaign = {{campaign:String}}) \\
             AND ({{pathname:String}} = '' OR pathname = {{pathname:String}}) \\
             AND ({{country:String}} = '' OR country_code = {{country:String}}) \\
             AND ({{region:String}} = '' OR region = {{region:String}}) \\
             AND ({{city:String}} = '' OR city = {{city:String}}) \\
             AND event_name = goal.2 AND JSONHas(properties, goal.3) \\
             AND arrayAll(key -> JSONExtractRaw(properties, key) = JSONExtractRaw(goal.5, key), JSONExtractKeys(goal.5)) \\
             AND occurred_at >= toDateTime({{from:Date}}, {{timezone:String}}) \\
             AND occurred_at < toDateTime({{to:Date}}, {{timezone:String}}) + INTERVAL 1 DAY \\
             GROUP BY goal_id, currency FORMAT JSONEachRow"
        );
        let mut parameters = base_parameters.clone();
        for (index, goal) in revenue_goals.iter().enumerate() {
            parameters.push((format!("goal_id_{index}"), goal.id.to_string()));
            parameters.push((
                format!("event_{index}"),
                goal.event_name.clone().unwrap_or_default(),
            ));
            parameters.push((
                format!("revenue_{index}"),
                goal.revenue_property.clone().unwrap_or_default(),
            ));
            parameters.push((
                format!("currency_{index}"),
                goal.currency_property.clone().unwrap_or_default(),
            ));
            parameters.push((
                format!("filters_{index}"),
                goal.property_filters.to_string(),
            ));
        }
        let parameter_refs = parameters
            .iter()
            .map(|(name, value)| (name.as_str(), value.as_str()))
            .collect::<Vec<_>>();
        state
            .clickhouse
            .query_json::<GoalRevenueRow>(&sql, &parameter_refs)
            .await?
    };

    let event_counts = event_rows
        .into_iter()
        .map(|row| (row.goal_id, (row.events, row.visitors)))
        .collect::<HashMap<_, _>>();
    let pageview_counts = pageview_rows
        .into_iter()
        .map(|row| (row.goal_id, (row.events, row.visitors)))
        .collect::<HashMap<_, _>>();
    let mut revenue_counts = HashMap::<String, Vec<GoalRevenue>>::new();
    let mut revenue_totals = HashMap::<String, (u64, u64)>::new();
    for row in revenue_rows {
        let totals = revenue_totals.entry(row.goal_id.clone()).or_default();
        totals.0 += row.events;
        totals.1 += row.visitors;
        revenue_counts
            .entry(row.goal_id)
            .or_default()
            .push(GoalRevenue {
                currency: row.currency,
                amount: row.amount,
            });
    }

    Ok(Json(
        goals
            .into_iter()
            .map(|goal| {
                let (events, visitors) = match goal.goal_type.as_str() {
                    "pageview" => pageview_counts
                        .get(&goal.id.to_string())
                        .copied()
                        .unwrap_or_default(),
                    "revenue" => revenue_totals
                        .get(&goal.id.to_string())
                        .copied()
                        .unwrap_or_default(),
                    _ => event_counts
                        .get(&goal.id.to_string())
                        .copied()
                        .unwrap_or_default(),
                };
                GoalAnalytics {
                    id: goal.id,
                    name: goal.name,
                    goal_type: goal.goal_type,
                    event_name: goal.event_name,
                    pathname: goal.pathname,
                    property_filters: goal.property_filters,
                    revenue: revenue_counts
                        .remove(&goal.id.to_string())
                        .unwrap_or_default(),
                    events,
                    visitors,
                }
            })
            .collect(),
    ))
}

pub async fn top_events(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(query): Query<AnalyticsQuery>,
) -> Result<Json<Vec<TopEvent>>, AnalyticsError> {
    let project_id = authenticate_project(&state, &headers).await?;
    let (from, to) = resolve_date_range(&query, today_in_timezone(&query)?)?;
    let limit = resolve_limit(query.limit)?;
    let offset = resolve_offset(query.offset)?;
    let project_id = project_id.to_string();
    let from = from.format("%Y-%m-%d").to_string();
    let to = to.format("%Y-%m-%d").to_string();
    let limit = limit.to_string();
    let offset = offset.to_string();
    let mut parameters = query_parameters(&project_id, &from, &to, &query).to_vec();
    parameters.push(("limit", &limit));
    parameters.push(("offset", &offset));
    Ok(Json(
        state
            .clickhouse
            .query_json(TOP_EVENTS_QUERY, &parameters)
            .await?,
    ))
}

pub async fn outbound_links(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(query): Query<AnalyticsQuery>,
) -> Result<Json<Vec<TopEvent>>, AnalyticsError> {
    let project_id = authenticate_project(&state, &headers).await?;
    let (from, to) = resolve_date_range(&query, today_in_timezone(&query)?)?;
    let limit = resolve_limit(query.limit)?;
    let offset = resolve_offset(query.offset)?;
    let project_id = project_id.to_string();
    let from = from.format("%Y-%m-%d").to_string();
    let to = to.format("%Y-%m-%d").to_string();
    let limit = limit.to_string();
    let offset = offset.to_string();
    let mut parameters = query_parameters(&project_id, &from, &to, &query).to_vec();
    parameters.push(("limit", &limit));
    parameters.push(("offset", &offset));
    Ok(Json(
        state
            .clickhouse
            .query_json(TOP_OUTBOUND_LINKS_QUERY, &parameters)
            .await?,
    ))
}

pub async fn file_downloads(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(query): Query<AnalyticsQuery>,
) -> Result<Json<Vec<TopEvent>>, AnalyticsError> {
    let project_id = authenticate_project(&state, &headers).await?;
    let (from, to) = resolve_date_range(&query, today_in_timezone(&query)?)?;
    let limit = resolve_limit(query.limit)?;
    let offset = resolve_offset(query.offset)?;
    let project_id = project_id.to_string();
    let from = from.format("%Y-%m-%d").to_string();
    let to = to.format("%Y-%m-%d").to_string();
    let limit = limit.to_string();
    let offset = offset.to_string();
    let mut parameters = query_parameters(&project_id, &from, &to, &query).to_vec();
    parameters.push(("limit", &limit));
    parameters.push(("offset", &offset));
    Ok(Json(
        state
            .clickhouse
            .query_json(TOP_FILE_DOWNLOADS_QUERY, &parameters)
            .await?,
    ))
}

pub async fn form_submissions(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(query): Query<AnalyticsQuery>,
) -> Result<Json<Vec<TopEvent>>, AnalyticsError> {
    let project_id = authenticate_project(&state, &headers).await?;
    let (from, to) = resolve_date_range(&query, today_in_timezone(&query)?)?;
    let limit = resolve_limit(query.limit)?;
    let offset = resolve_offset(query.offset)?;
    let project_id = project_id.to_string();
    let from = from.format("%Y-%m-%d").to_string();
    let to = to.format("%Y-%m-%d").to_string();
    let limit = limit.to_string();
    let offset = offset.to_string();
    let mut parameters = query_parameters(&project_id, &from, &to, &query).to_vec();
    parameters.push(("limit", &limit));
    parameters.push(("offset", &offset));
    Ok(Json(
        state
            .clickhouse
            .query_json(TOP_FORM_SUBMISSIONS_QUERY, &parameters)
            .await?,
    ))
}

pub async fn content_performance(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(query): Query<AnalyticsQuery>,
) -> Result<Json<Vec<ContentPerformanceMetric>>, AnalyticsError> {
    let project_id = authenticate_project(&state, &headers).await?;
    let (from, to) = resolve_date_range(&query, today_in_timezone(&query)?)?;
    let limit = resolve_limit(query.limit)?;
    let offset = resolve_offset(query.offset)?;
    let project_id = project_id.to_string();
    let from = from.format("%Y-%m-%d").to_string();
    let to = to.format("%Y-%m-%d").to_string();
    let limit = limit.to_string();
    let offset = offset.to_string();
    let mut parameters = query_parameters(&project_id, &from, &to, &query).to_vec();
    parameters.push(("limit", &limit));
    parameters.push(("offset", &offset));
    Ok(Json(
        state
            .clickhouse
            .query_json(CONTENT_PERFORMANCE_QUERY, &parameters)
            .await?,
    ))
}

pub async fn top_referrers(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(query): Query<AnalyticsQuery>,
) -> Result<Json<Vec<TopItem>>, AnalyticsError> {
    let project_id = authenticate_project(&state, &headers).await?;
    let (from, to) = resolve_date_range(&query, today_in_timezone(&query)?)?;
    let limit = resolve_limit(query.limit)?;
    let offset = resolve_offset(query.offset)?;
    let project_id = project_id.to_string();
    let from = from.format("%Y-%m-%d").to_string();
    let to = to.format("%Y-%m-%d").to_string();
    let limit = limit.to_string();
    let offset = offset.to_string();
    let mut parameters = query_parameters(&project_id, &from, &to, &query).to_vec();
    parameters.push(("limit", &limit));
    parameters.push(("offset", &offset));
    Ok(Json(
        state
            .clickhouse
            .query_json(TOP_REFERRERS_QUERY, &parameters)
            .await?,
    ))
}

pub async fn entry_pages(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(query): Query<AnalyticsQuery>,
) -> Result<Json<Vec<SessionPageMetric>>, AnalyticsError> {
    let project_id = authenticate_project(&state, &headers).await?;
    let (from, to) = resolve_date_range(&query, today_in_timezone(&query)?)?;
    let project_id = project_id.to_string();
    let from = from.format("%Y-%m-%d").to_string();
    let to = to.format("%Y-%m-%d").to_string();
    let parameters = query_parameters(&project_id, &from, &to, &query);
    Ok(Json(
        state
            .clickhouse
            .query_json(ENTRY_PAGES_QUERY, &parameters)
            .await?,
    ))
}

pub async fn exit_pages(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(query): Query<AnalyticsQuery>,
) -> Result<Json<Vec<SessionPageMetric>>, AnalyticsError> {
    let project_id = authenticate_project(&state, &headers).await?;
    let (from, to) = resolve_date_range(&query, today_in_timezone(&query)?)?;
    let project_id = project_id.to_string();
    let from = from.format("%Y-%m-%d").to_string();
    let to = to.format("%Y-%m-%d").to_string();
    let parameters = query_parameters(&project_id, &from, &to, &query);
    Ok(Json(
        state
            .clickhouse
            .query_json(EXIT_PAGES_QUERY, &parameters)
            .await?,
    ))
}

pub async fn devices(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(query): Query<AnalyticsQuery>,
) -> Result<Json<Vec<DimensionMetric>>, AnalyticsError> {
    let project_id = authenticate_project(&state, &headers).await?;
    let (from, to) = resolve_date_range(&query, today_in_timezone(&query)?)?;
    let project_id = project_id.to_string();
    let from = from.format("%Y-%m-%d").to_string();
    let to = to.format("%Y-%m-%d").to_string();
    let parameters = query_parameters(&project_id, &from, &to, &query);
    Ok(Json(
        state
            .clickhouse
            .query_json(DEVICES_QUERY, &parameters)
            .await?,
    ))
}

pub async fn browsers(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(query): Query<AnalyticsQuery>,
) -> Result<Json<Vec<DimensionMetric>>, AnalyticsError> {
    let project_id = authenticate_project(&state, &headers).await?;
    let (from, to) = resolve_date_range(&query, today_in_timezone(&query)?)?;
    let project_id = project_id.to_string();
    let from = from.format("%Y-%m-%d").to_string();
    let to = to.format("%Y-%m-%d").to_string();
    let parameters = query_parameters(&project_id, &from, &to, &query);
    Ok(Json(
        state
            .clickhouse
            .query_json(BROWSERS_QUERY, &parameters)
            .await?,
    ))
}

pub async fn operating_systems(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(query): Query<AnalyticsQuery>,
) -> Result<Json<Vec<DimensionMetric>>, AnalyticsError> {
    let project_id = authenticate_project(&state, &headers).await?;
    let (from, to) = resolve_date_range(&query, today_in_timezone(&query)?)?;
    let project_id = project_id.to_string();
    let from = from.format("%Y-%m-%d").to_string();
    let to = to.format("%Y-%m-%d").to_string();
    let parameters = query_parameters(&project_id, &from, &to, &query);
    Ok(Json(
        state
            .clickhouse
            .query_json(OPERATING_SYSTEMS_QUERY, &parameters)
            .await?,
    ))
}

pub async fn countries(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(query): Query<AnalyticsQuery>,
) -> Result<Json<Vec<DimensionMetric>>, AnalyticsError> {
    let project_id = authenticate_project(&state, &headers).await?;
    let (from, to) = resolve_date_range(&query, today_in_timezone(&query)?)?;
    let project_id = project_id.to_string();
    let from = from.format("%Y-%m-%d").to_string();
    let to = to.format("%Y-%m-%d").to_string();
    let parameters = query_parameters(&project_id, &from, &to, &query);
    Ok(Json(
        state
            .clickhouse
            .query_json(COUNTRIES_QUERY, &parameters)
            .await?,
    ))
}

pub async fn regions(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(query): Query<AnalyticsQuery>,
) -> Result<Json<Vec<DimensionMetric>>, AnalyticsError> {
    let project_id = authenticate_project(&state, &headers).await?;
    let (from, to) = resolve_date_range(&query, today_in_timezone(&query)?)?;
    let project_id = project_id.to_string();
    let from = from.format("%Y-%m-%d").to_string();
    let to = to.format("%Y-%m-%d").to_string();
    let parameters = query_parameters(&project_id, &from, &to, &query);
    Ok(Json(
        state
            .clickhouse
            .query_json(REGIONS_QUERY, &parameters)
            .await?,
    ))
}

pub async fn cities(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(query): Query<AnalyticsQuery>,
) -> Result<Json<Vec<DimensionMetric>>, AnalyticsError> {
    let project_id = authenticate_project(&state, &headers).await?;
    let (from, to) = resolve_date_range(&query, today_in_timezone(&query)?)?;
    let project_id = project_id.to_string();
    let from = from.format("%Y-%m-%d").to_string();
    let to = to.format("%Y-%m-%d").to_string();
    let parameters = query_parameters(&project_id, &from, &to, &query);
    Ok(Json(
        state
            .clickhouse
            .query_json(CITIES_QUERY, &parameters)
            .await?,
    ))
}

fn fill_scroll_depth(rows: Vec<ScrollDepthMetric>) -> Vec<ScrollDepthMetric> {
    let mut by_percent = rows
        .into_iter()
        .map(|row| (row.percent, row))
        .collect::<HashMap<_, _>>();

    [25, 50, 75, 100]
        .into_iter()
        .map(|percent| {
            by_percent.remove(&percent).unwrap_or(ScrollDepthMetric {
                percent,
                events: 0,
                visitors: 0,
            })
        })
        .collect()
}

const RAW_EVENTS_QUERY: &str = r#"
SELECT
    toString(event_id) AS event_id,
    event_name,
    toString(occurred_at) AS occurred_at,
    distinct_id,
    ifNull(session_id, '') AS session_id,
    hostname,
    pathname,
    referrer_source,
    page_title,
    properties,
    utm_source,
    utm_medium,
    utm_campaign,
    utm_content,
    utm_term
FROM events FINAL
WHERE project_id = {project_id:UUID}
  AND device_type != 'bot'
  AND ({device:String} = '' OR device_type = {device:String})
  AND ({browser:String} = '' OR browser = {browser:String})
  AND ({os:String} = '' OR operating_system = {os:String})
  AND ({source:String} = '' OR referrer_source = {source:String})
  AND ({campaign:String} = '' OR utm_campaign = {campaign:String})
  AND ({pathname:String} = '' OR pathname = {pathname:String})
  AND ({country:String} = '' OR country_code = {country:String})
  AND ({region:String} = '' OR region = {region:String})
  AND ({city:String} = '' OR city = {city:String})
  AND occurred_at >= toDateTime({from:Date}, {timezone:String})
  AND occurred_at < toDateTime({to:Date}, {timezone:String}) + INTERVAL 1 DAY
ORDER BY occurred_at DESC, event_id DESC
LIMIT {export_limit:UInt16} OFFSET {export_offset:UInt32}
FORMAT JSONEachRow
"#;

#[derive(Debug, Serialize, Deserialize)]
pub struct RawEvent {
    pub event_id: String,
    pub event_name: String,
    pub occurred_at: String,
    pub distinct_id: String,
    pub session_id: String,
    pub hostname: String,
    pub pathname: String,
    pub referrer_source: String,
    pub page_title: String,
    pub properties: String,
    pub utm_source: String,
    pub utm_medium: String,
    pub utm_campaign: String,
    pub utm_content: String,
    pub utm_term: String,
}

pub async fn raw_events(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(query): Query<AnalyticsQuery>,
) -> Result<Json<Vec<RawEvent>>, AnalyticsError> {
    let project_id = authenticate_project(&state, &headers).await?;
    let (from, to) = resolve_date_range(&query, today_in_timezone(&query)?)?;
    let limit = query.export_limit.unwrap_or(500);
    if !(1..=1000).contains(&limit) {
        return Err(AnalyticsError::Invalid(
            "export_limit must be between 1 and 1000",
        ));
    }
    let offset = query.export_offset.unwrap_or(0);
    if offset > 100_000 {
        return Err(AnalyticsError::Invalid(
            "export_offset must not exceed 100000",
        ));
    }

    let project_id = project_id.to_string();
    let from = from.format("%Y-%m-%d").to_string();
    let to = to.format("%Y-%m-%d").to_string();
    let limit = limit.to_string();
    let offset = offset.to_string();
    let mut parameters = query_parameters(&project_id, &from, &to, &query).to_vec();
    parameters.push(("export_limit", &limit));
    parameters.push(("export_offset", &offset));
    Ok(Json(
        state
            .clickhouse
            .query_json(RAW_EVENTS_QUERY, &parameters)
            .await?,
    ))
}

pub async fn time_on_page(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(query): Query<AnalyticsQuery>,
) -> Result<Json<Vec<TimeOnPageMetric>>, AnalyticsError> {
    let project_id = authenticate_project(&state, &headers).await?;
    let (from, to) = resolve_date_range(&query, today_in_timezone(&query)?)?;
    let project_id = project_id.to_string();
    let from = from.format("%Y-%m-%d").to_string();
    let to = to.format("%Y-%m-%d").to_string();
    let parameters = query_parameters(&project_id, &from, &to, &query);
    Ok(Json(
        state
            .clickhouse
            .query_json(TIME_ON_PAGE_QUERY, &parameters)
            .await?,
    ))
}

pub async fn scroll_depth(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(query): Query<AnalyticsQuery>,
) -> Result<Json<Vec<ScrollDepthMetric>>, AnalyticsError> {
    let project_id = authenticate_project(&state, &headers).await?;
    let (from, to) = resolve_date_range(&query, today_in_timezone(&query)?)?;
    let project_id = project_id.to_string();
    let from = from.format("%Y-%m-%d").to_string();
    let to = to.format("%Y-%m-%d").to_string();
    let parameters = query_parameters(&project_id, &from, &to, &query);
    let rows = state
        .clickhouse
        .query_json(SCROLL_DEPTH_QUERY, &parameters)
        .await?;
    Ok(Json(fill_scroll_depth(rows)))
}

pub async fn journeys(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(query): Query<AnalyticsQuery>,
) -> Result<Json<Vec<JourneyMetric>>, AnalyticsError> {
    let start = query
        .pathname
        .as_deref()
        .filter(|value| value.starts_with('/') && value.len() <= 2048)
        .ok_or(AnalyticsError::Invalid(
            "pathname must be an absolute page path of at most 2048 bytes",
        ))?;
    let direction = query.direction.as_deref().unwrap_or("forward");
    if !matches!(direction, "forward" | "backward") {
        return Err(AnalyticsError::Invalid(
            "direction must be either forward or backward",
        ));
    }
    let project_id = authenticate_project(&state, &headers).await?;
    let (from, to) = resolve_date_range(&query, today_in_timezone(&query)?)?;
    let limit = resolve_limit(query.limit)?;
    let depth = query.depth.unwrap_or(1);
    if !(1..=3).contains(&depth) {
        return Err(AnalyticsError::Invalid(
            "journey depth must be between 1 and 3",
        ));
    }
    let project_id = project_id.to_string();
    let from = from.format("%Y-%m-%d").to_string();
    let to = to.format("%Y-%m-%d").to_string();
    let limit = limit.to_string();
    let mut parameters = query_parameters(&project_id, &from, &to, &query).to_vec();
    parameters[8] = ("pathname", "");
    parameters.push(("start", start));
    parameters.push(("direction", direction));
    let depth = depth.to_string();
    parameters.push(("depth", &depth));
    parameters.push(("limit", &limit));
    Ok(Json(
        state
            .clickhouse
            .query_json(JOURNEYS_QUERY, &parameters)
            .await?,
    ))
}

pub async fn url_query_parameters(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(query): Query<AnalyticsQuery>,
) -> Result<Json<Vec<DimensionMetric>>, AnalyticsError> {
    let project_id = authenticate_project(&state, &headers).await?;
    let (from, to) = resolve_date_range(&query, today_in_timezone(&query)?)?;
    let project_id = project_id.to_string();
    let from = from.format("%Y-%m-%d").to_string();
    let to = to.format("%Y-%m-%d").to_string();
    let parameters = query_parameters(&project_id, &from, &to, &query);
    Ok(Json(
        state
            .clickhouse
            .query_json(QUERY_PARAMETERS_QUERY, &parameters)
            .await?,
    ))
}

pub async fn not_found_pages(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(query): Query<AnalyticsQuery>,
) -> Result<Json<Vec<TopEvent>>, AnalyticsError> {
    let project_id = authenticate_project(&state, &headers).await?;
    let (from, to) = resolve_date_range(&query, today_in_timezone(&query)?)?;
    let project_id = project_id.to_string();
    let from = from.format("%Y-%m-%d").to_string();
    let to = to.format("%Y-%m-%d").to_string();
    let parameters = query_parameters(&project_id, &from, &to, &query);
    Ok(Json(
        state
            .clickhouse
            .query_json(NOT_FOUND_PAGES_QUERY, &parameters)
            .await?,
    ))
}

pub async fn contact_links(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(query): Query<AnalyticsQuery>,
) -> Result<Json<Vec<TopEvent>>, AnalyticsError> {
    let project_id = authenticate_project(&state, &headers).await?;
    let (from, to) = resolve_date_range(&query, today_in_timezone(&query)?)?;
    let project_id = project_id.to_string();
    let from = from.format("%Y-%m-%d").to_string();
    let to = to.format("%Y-%m-%d").to_string();
    let parameters = query_parameters(&project_id, &from, &to, &query);
    Ok(Json(
        state
            .clickhouse
            .query_json(CONTACT_LINKS_QUERY, &parameters)
            .await?,
    ))
}

pub async fn site_search(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(query): Query<AnalyticsQuery>,
) -> Result<Json<Vec<SiteSearchMetric>>, AnalyticsError> {
    let project_id = authenticate_project(&state, &headers).await?;
    let (from, to) = resolve_date_range(&query, today_in_timezone(&query)?)?;
    let project_id = project_id.to_string();
    let from = from.format("%Y-%m-%d").to_string();
    let to = to.format("%Y-%m-%d").to_string();
    let parameters = query_parameters(&project_id, &from, &to, &query);
    Ok(Json(
        state
            .clickhouse
            .query_json(SITE_SEARCH_QUERY, &parameters)
            .await?,
    ))
}

pub async fn ai_traffic(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(query): Query<AnalyticsQuery>,
) -> Result<Json<Vec<AiTrafficMetric>>, AnalyticsError> {
    let project_id = authenticate_project(&state, &headers).await?;
    let (from, to) = resolve_date_range(&query, today_in_timezone(&query)?)?;
    let project_id = project_id.to_string();
    let from = from.format("%Y-%m-%d").to_string();
    let to = to.format("%Y-%m-%d").to_string();
    let parameters = query_parameters(&project_id, &from, &to, &query);
    Ok(Json(
        state
            .clickhouse
            .query_json(AI_TRAFFIC_QUERY, &parameters)
            .await?,
    ))
}

pub async fn properties(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(query): Query<AnalyticsQuery>,
) -> Result<Json<Vec<PropertyMetric>>, AnalyticsError> {
    let project_id = authenticate_project(&state, &headers).await?;
    let (from, to) = resolve_date_range(&query, today_in_timezone(&query)?)?;
    let project_id = project_id.to_string();
    let from = from.format("%Y-%m-%d").to_string();
    let to = to.format("%Y-%m-%d").to_string();
    let parameters = query_parameters(&project_id, &from, &to, &query);
    Ok(Json(
        state
            .clickhouse
            .query_json(TOP_PROPERTIES_QUERY, &parameters)
            .await?,
    ))
}

pub async fn property_values(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(query): Query<AnalyticsQuery>,
) -> Result<Json<Vec<PropertyMetric>>, AnalyticsError> {
    let property = query
        .property
        .as_deref()
        .filter(|value| !value.is_empty())
        .ok_or(AnalyticsError::Invalid("property is required"))?;
    if property.len() > 256 {
        return Err(AnalyticsError::Invalid(
            "property must not exceed 256 bytes",
        ));
    }

    let project_id = authenticate_project(&state, &headers).await?;
    let (from, to) = resolve_date_range(&query, today_in_timezone(&query)?)?;
    let project_id = project_id.to_string();
    let from = from.format("%Y-%m-%d").to_string();
    let to = to.format("%Y-%m-%d").to_string();
    let mut parameters = query_parameters(&project_id, &from, &to, &query).to_vec();
    parameters.push(("property", property));
    Ok(Json(
        state
            .clickhouse
            .query_json::<PropertyMetric>(PROPERTY_VALUES_QUERY, &parameters)
            .await?,
    ))
}

pub async fn channels(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(query): Query<AnalyticsQuery>,
) -> Result<Json<Vec<DimensionMetric>>, AnalyticsError> {
    let project_id = authenticate_project(&state, &headers).await?;
    let (from, to) = resolve_date_range(&query, today_in_timezone(&query)?)?;
    let project_id = project_id.to_string();
    let from = from.format("%Y-%m-%d").to_string();
    let to = to.format("%Y-%m-%d").to_string();
    let parameters = query_parameters(&project_id, &from, &to, &query);
    Ok(Json(
        state
            .clickhouse
            .query_json(CHANNELS_QUERY, &parameters)
            .await?,
    ))
}

pub async fn campaigns(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(query): Query<AnalyticsQuery>,
) -> Result<Json<Vec<CampaignAnalytics>>, AnalyticsError> {
    let project_id = authenticate_project(&state, &headers).await?;
    let (from, to) = resolve_date_range(&query, today_in_timezone(&query)?)?;
    let project_id = project_id.to_string();
    let from = from.format("%Y-%m-%d").to_string();
    let to = to.format("%Y-%m-%d").to_string();
    let parameters = query_parameters(&project_id, &from, &to, &query);
    Ok(Json(
        state
            .clickhouse
            .query_json(TOP_CAMPAIGNS_QUERY, &parameters)
            .await?,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stats_api_exposes_only_allowlisted_metrics_and_dimensions() {
        assert!(stats_metric_expression("visitors").is_some());
        assert!(stats_metric_expression("pageviews").is_some());
        assert!(stats_metric_expression("events").is_some());
        assert!(stats_metric_expression("visits").is_some());
        assert!(stats_metric_expression("total_revenue").is_some());
        assert!(stats_metric_expression("average_revenue").is_some());
        assert!(stats_metric_expression("arbitrary_sql").is_none());
        assert!(validate_stats_revenue_query(
            &["total_revenue".to_owned()],
            &["event:goal".to_owned()],
            false
        )
        .is_ok());
        assert!(validate_stats_revenue_query(
            &["average_revenue".to_owned()],
            &[],
            true
        )
        .is_ok());
        assert!(validate_stats_revenue_query(
            &["total_revenue".to_owned()],
            &[],
            false
        )
        .is_err());
        assert!(validate_stats_revenue_query(
            &["visitors".to_owned()],
            &[],
            false
        )
        .is_ok());

        assert_eq!(
            stats_dimension_expression("event:page", "property").as_deref(),
            Some("pathname")
        );
        assert_eq!(
            stats_dimension_expression("visit:country", "property").as_deref(),
            Some("country_code")
        );
        assert_eq!(
            stats_dimension_expression("event:props:plan", "property").as_deref(),
            Some("JSONExtractString(properties, {property:String})")
        );
        assert_eq!(
            stats_dimension_expression("event:goal", "property").as_deref(),
            Some("goal.1")
        );
        assert!(stats_dimension_expression("arbitrary_sql", "property").is_none());
        assert!(stats_dimension_expression("visit:entry_page", "property").is_none());
        assert_eq!(
            stats_session_dimension_expression("visit:entry_page"),
            Some("argMin(pathname, tuple(occurred_at, event_id))")
        );
        assert_eq!(
            stats_session_dimension_expression("visit:exit_page"),
            Some("argMax(pathname, tuple(occurred_at, event_id))")
        );
        assert!(stats_session_dimension_expression("event:page").is_none());
        assert!(stats_dimension_expression("event:props:", "property").is_none());
        assert!(
            stats_dimension_expression(&format!("event:props:{}", "x".repeat(129)), "property")
                .is_none()
        );
        assert!(stats_dimension_expression("event:props:bad\nkey", "property").is_none());
    }

    #[test]
    fn stats_api_supports_session_metrics_with_explicit_session_semantics() {
        assert!(stats_session_metric_expression("bounce_rate").is_some());
        assert!(stats_session_metric_expression("visit_duration").is_some());
        assert!(stats_session_metric_expression("views_per_visit").is_some());
        assert!(stats_session_metric_expression("pageviews").is_none());

        let metrics = vec!["bounce_rate".to_owned(), "visit_duration".to_owned()];
        let dimensions = vec![
            "visit:country".to_owned(),
            "visit:device".to_owned(),
            "visit:entry_page".to_owned(),
            "visit:exit_page".to_owned(),
        ];
        assert!(validate_stats_session_query(&metrics, &dimensions, false).unwrap());
        assert!(
            validate_stats_session_query(
                &["bounce_rate".to_owned(), "pageviews".to_owned()],
                &[],
                false
            )
            .is_err()
        );
        assert!(validate_stats_session_query(&metrics, &dimensions, true).unwrap());
        assert!(validate_stats_session_query(&metrics, &["event:page".to_owned()], false).is_err());
    }

    #[test]
    fn stats_api_filter_predicates_use_only_supported_operators_and_bound_values() {
        let values = vec!["{value_0:String}".to_owned(), "{value_1:String}".to_owned()];
        assert_eq!(
            stats_filter_predicate("is", "country_code", &values).as_deref(),
            Some("country_code IN ({value_0:String}, {value_1:String})")
        );
        assert_eq!(
            stats_filter_predicate("is_not", "country_code", &values).as_deref(),
            Some("NOT (country_code IN ({value_0:String}, {value_1:String}))")
        );
        assert_eq!(
            stats_filter_predicate("contains", "pathname", &values).as_deref(),
            Some(
                "positionCaseInsensitiveUTF8(toString(pathname), {value_0:String}) > 0 OR positionCaseInsensitiveUTF8(toString(pathname), {value_1:String}) > 0"
            )
        );
        assert!(stats_filter_predicate("matches", "pathname", &values).is_none());
        assert!(stats_filter_predicate("is", "pathname", &[]).is_none());
    }

    #[test]
    fn stats_api_request_defaults_to_first_page() {
        let request: StatsQueryRequest = serde_json::from_value(serde_json::json!({
            "site_id": "www.example.com",
            "date_range": "30d",
            "metrics": ["visitors", "pageviews"],
            "dimensions": ["event:page"],
            "pagination": { "limit": 20 }
        }))
        .unwrap();
        let pagination = request.pagination.unwrap();
        assert_eq!(pagination.limit, 20);
        assert_eq!(pagination.page, 1);
    }

    #[test]
    fn stats_api_accepts_preset_and_custom_date_ranges() {
        let preset: StatsDateRange = serde_json::from_str("\"30d\"").unwrap();
        assert!(matches!(preset, StatsDateRange::Preset(value) if value == "30d"));

        let custom: StatsDateRange =
            serde_json::from_str("[\"2026-01-01\",\"2026-01-31\"]").unwrap();
        assert!(
            matches!(custom, StatsDateRange::Custom(range) if range[0] == "2026-01-01" && range[1] == "2026-01-31")
        );
    }

    #[test]
    fn analytics_reports_deduplicate_retried_event_rows_at_query_time() {
        for query in [
            SUMMARY_QUERY,
            REALTIME_SUMMARY_QUERY,
            REALTIME_PAGES_QUERY,
            REALTIME_SOURCES_QUERY,
            TIMESERIES_QUERY,
            TIMESERIES_HOURLY_QUERY,
            RETENTION_COHORTS_QUERY,
            NEW_RETURNING_VISITORS_QUERY,
            TOP_PAGES_QUERY,
            ENTRY_PAGES_QUERY,
            EXIT_PAGES_QUERY,
            TOP_REFERRERS_QUERY,
            TOP_CAMPAIGNS_QUERY,
            CHANNELS_QUERY,
            DEVICES_QUERY,
            BROWSERS_QUERY,
            OPERATING_SYSTEMS_QUERY,
            COUNTRIES_QUERY,
            REGIONS_QUERY,
            CITIES_QUERY,
            AI_TRAFFIC_QUERY,
            QUERY_PARAMETERS_QUERY,
            NOT_FOUND_PAGES_QUERY,
            CONTACT_LINKS_QUERY,
            SITE_SEARCH_QUERY,
            JOURNEYS_QUERY,
            TIME_ON_PAGE_QUERY,
            SCROLL_DEPTH_QUERY,
            TOP_PROPERTIES_QUERY,
            PROPERTY_VALUES_QUERY,
            TOP_OUTBOUND_LINKS_QUERY,
            TOP_FILE_DOWNLOADS_QUERY,
            TOP_FORM_SUBMISSIONS_QUERY,
            TOP_EVENTS_QUERY,
            CONTENT_PERFORMANCE_QUERY,
            RAW_EVENTS_QUERY,
        ] {
            assert!(
                query.contains("FROM events FINAL"),
                "analytics query must use ReplacingMergeTree FINAL to collapse retry duplicates"
            );
        }

        for steps in [2, 5] {
            assert!(
                build_funnel_query(steps, FunnelMode::Sequential).contains("FROM events FINAL"),
                "generated funnel queries must also deduplicate retried events"
            );
        }
    }

    #[test]
    fn entry_and_exit_page_reports_include_session_engagement_metrics() {
        for query in [ENTRY_PAGES_QUERY, EXIT_PAGES_QUERY] {
            assert!(query.contains("count() AS pageviews"));
            assert!(query.contains(
                "dateDiff('second', min(occurred_at), max(occurred_at)) AS duration_seconds"
            ));
            assert!(query.contains("countIf(pageviews = 1) / count()) AS bounce_rate"));
            assert!(query.contains("avg(duration_seconds) AS visit_duration"));
        }
    }

    #[test]
    fn top_list_and_realtime_reports_include_unique_visit_counts() {
        for query in [
            TOP_PAGES_QUERY,
            TOP_REFERRERS_QUERY,
            REALTIME_PAGES_QUERY,
            REALTIME_SOURCES_QUERY,
        ] {
            assert!(query.contains("AS visits"));
        }
    }

    #[test]
    fn visitor_dimension_reports_include_unique_visit_counts() {
        for query in [
            CHANNELS_QUERY,
            DEVICES_QUERY,
            BROWSERS_QUERY,
            OPERATING_SYSTEMS_QUERY,
            COUNTRIES_QUERY,
            REGIONS_QUERY,
            CITIES_QUERY,
        ] {
            assert!(query.contains("AS visits"));
        }
    }

    #[test]
    fn campaign_report_counts_unique_sessions() {
        assert!(TOP_CAMPAIGNS_QUERY.contains(
            "uniqCombined64If(session_id, event_name = 'pageview' AND session_id != '') AS visits"
        ));
    }

    #[test]
    fn hourly_timeseries_skips_nonexistent_spring_forward_hour() {
        let date = NaiveDate::from_ymd_opt(2026, 3, 29).unwrap();
        let points = fill_hourly_timeseries(Vec::new(), date, date, chrono_tz::Europe::Paris);

        assert_eq!(points.len(), 23);
        assert_eq!(points[0].date, "2026-03-29T00:00:00+01:00");
        assert_eq!(points[1].date, "2026-03-29T01:00:00+01:00");
        assert_eq!(points[2].date, "2026-03-29T03:00:00+02:00");
        assert_eq!(points[22].date, "2026-03-29T23:00:00+02:00");
    }

    #[test]
    fn hourly_timeseries_keeps_both_fall_back_hours() {
        let date = NaiveDate::from_ymd_opt(2026, 10, 25).unwrap();
        let first_repeated_hour = Utc.with_ymd_and_hms(2026, 10, 25, 0, 0, 0).unwrap();
        let second_repeated_hour = Utc.with_ymd_and_hms(2026, 10, 25, 1, 0, 0).unwrap();
        let points = fill_hourly_timeseries(
            vec![
                TimeSeriesPoint {
                    date: first_repeated_hour.timestamp().to_string(),
                    pageviews: 3,
                    visitors: 2,
                },
                TimeSeriesPoint {
                    date: second_repeated_hour.timestamp().to_string(),
                    pageviews: 5,
                    visitors: 4,
                },
            ],
            date,
            date,
            chrono_tz::Europe::Paris,
        );

        assert_eq!(points.len(), 25);
        assert_eq!(points[2].date, "2026-10-25T02:00:00+02:00");
        assert_eq!(points[2].pageviews, 3);
        assert_eq!(points[3].date, "2026-10-25T02:00:00+01:00");
        assert_eq!(points[3].pageviews, 5);
        assert_eq!(points[24].date, "2026-10-25T23:00:00+01:00");
    }

    #[test]
    fn hourly_timeseries_fills_missing_hours_across_midnight() {
        let from = NaiveDate::from_ymd_opt(2026, 12, 27).unwrap();
        let to = NaiveDate::from_ymd_opt(2026, 12, 28).unwrap();
        let points = fill_hourly_timeseries(
            vec![TimeSeriesPoint {
                date: Utc
                    .with_ymd_and_hms(2026, 12, 28, 1, 0, 0)
                    .unwrap()
                    .timestamp()
                    .to_string(),
                pageviews: 3,
                visitors: 2,
            }],
            from,
            to,
            chrono_tz::UTC,
        );
        assert_eq!(points.len(), 48);
        assert_eq!(points[0].date, "2026-12-27T00:00:00+00:00");
        assert_eq!(points[25].date, "2026-12-28T01:00:00+00:00");
        assert_eq!(points[25].pageviews, 3);
        assert_eq!(points[24].pageviews, 0);
        assert_eq!(points[47].date, "2026-12-28T23:00:00+00:00");
    }

    #[test]
    fn top_page_and_referrer_reports_calculate_share_before_pagination() {
        for query in [
            TOP_PAGES_QUERY,
            TOP_REFERRERS_QUERY,
            REALTIME_PAGES_QUERY,
            REALTIME_SOURCES_QUERY,
        ] {
            assert!(query.contains("round(count() / sum(count()) OVER () * 100, 1) AS share"));
        }
        for query in [TOP_PAGES_QUERY, TOP_REFERRERS_QUERY] {
            assert!(query.contains("LIMIT {limit:UInt8} OFFSET {offset:UInt32}"));
        }
    }

    #[test]
    fn retention_cohorts_use_project_first_pageview_and_weekly_activity() {
        assert!(RETENTION_COHORTS_QUERY.contains("min(occurred_at) AS first_seen_at"));
        assert!(RETENTION_COHORTS_QUERY.contains("toStartOfWeek(first_seen_at"));
        assert!(
            RETENTION_COHORTS_QUERY.contains(
                "occurred_at >= toStartOfWeek(toDateTime({from:Date}, {timezone:String}), 1, {timezone:String})"
            ),
            "retention period zero must include the complete first cohort week"
        );
        assert!(RETENTION_COHORTS_QUERY.contains("arrayJoin(range(0, 13))"));
        assert!(
            RETENTION_COHORTS_QUERY
                .contains("activity.activity_week = addWeeks(cohort_week, period)")
        );
        assert!(
            RETENTION_COHORTS_QUERY.contains("countIf(activity.distinct_id != '') AS visitors")
        );
        assert!(
            RETENTION_COHORTS_QUERY
                .contains("round(visitors / cohort_size * 100, 1) AS retention_rate")
        );
    }

    #[test]
    fn new_returning_visitor_report_uses_first_pageview_across_project_history() {
        assert!(NEW_RETURNING_VISITORS_QUERY.contains("min(occurred_at) AS first_seen_at"));
        assert!(NEW_RETURNING_VISITORS_QUERY.contains("event_name = 'pageview'"));
        assert!(NEW_RETURNING_VISITORS_QUERY.contains("first_seen_at < toDateTime({from:Date}"));
        assert!(NEW_RETURNING_VISITORS_QUERY.contains("sum(visitors) OVER ()"));
    }

    #[test]
    fn goal_property_filter_predicate_compares_json_values_exactly() {
        assert!(GOAL_PROPERTY_FILTER_PREDICATE.contains("JSONExtractRaw(properties, key)"));
        assert!(GOAL_PROPERTY_FILTER_PREDICATE.contains("JSONExtractRaw(goal.3, key)"));
        assert!(GOAL_PROPERTY_FILTER_PREDICATE.contains("JSONExtractKeys(goal.3)"));
        assert!(STATS_GOAL_MATCH_PREDICATE.contains("goal.5 = 'event'"));
        assert!(STATS_GOAL_MATCH_PREDICATE.contains("goal.5 = 'pageview'"));
        assert!(STATS_GOAL_MATCH_PREDICATE.contains("goal.5 = 'revenue'"));
        assert!(STATS_GOAL_MATCH_PREDICATE.contains("JSONExtractKeys(goal.6)"));
    }

    #[test]
    fn goal_definition_validation_accepts_event_pageview_and_revenue_goals() {
        let event = validate_goal_definition(GoalDefinitionRequest {
            name: "Signup".to_owned(),
            goal_type: None,
            event_name: Some("signup".to_owned()),
            pathname: None,
            revenue_property: None,
            currency_property: None,
            property_filters: Some(BTreeMap::from([(
                "plan".to_owned(),
                serde_json::json!("pro"),
            )])),
        })
        .unwrap();
        assert_eq!(event.goal_type, "event");
        assert_eq!(event.event_name.as_deref(), Some("signup"));
        assert_eq!(event.property_filters["plan"], "pro");

        let pageview = validate_goal_definition(GoalDefinitionRequest {
            name: "Pricing page".to_owned(),
            goal_type: Some("pageview".to_owned()),
            event_name: None,
            pathname: Some("/pricing".to_owned()),
            revenue_property: None,
            currency_property: None,
            property_filters: None,
        })
        .unwrap();
        assert_eq!(pageview.pathname.as_deref(), Some("/pricing"));

        let revenue = validate_goal_definition(GoalDefinitionRequest {
            name: "Purchase".to_owned(),
            goal_type: Some("revenue".to_owned()),
            event_name: Some("purchase".to_owned()),
            pathname: None,
            revenue_property: Some("amount".to_owned()),
            currency_property: Some("currency".to_owned()),
            property_filters: None,
        })
        .unwrap();
        assert_eq!(revenue.revenue_property.as_deref(), Some("amount"));
        assert_eq!(revenue.currency_property.as_deref(), Some("currency"));
    }

    #[test]
    fn goal_definition_validation_rejects_invalid_goal_shapes() {
        let invalid_event = GoalDefinitionRequest {
            name: "Signup".to_owned(),
            goal_type: None,
            event_name: Some(" ".to_owned()),
            pathname: None,
            revenue_property: None,
            currency_property: None,
            property_filters: None,
        };
        assert!(validate_goal_definition(invalid_event).is_err());

        let invalid_pageview = GoalDefinitionRequest {
            name: "Pricing".to_owned(),
            goal_type: Some("pageview".to_owned()),
            event_name: None,
            pathname: Some("pricing".to_owned()),
            revenue_property: None,
            currency_property: None,
            property_filters: None,
        };
        assert!(validate_goal_definition(invalid_pageview).is_err());

        let invalid_revenue = GoalDefinitionRequest {
            name: "Purchase".to_owned(),
            goal_type: Some("revenue".to_owned()),
            event_name: Some("purchase".to_owned()),
            pathname: None,
            revenue_property: None,
            currency_property: None,
            property_filters: None,
        };
        assert!(validate_goal_definition(invalid_revenue).is_err());
    }

    #[test]
    fn saved_segment_filters_enforce_bounded_values() {
        let filters = SavedSegmentFilters {
            device: String::new(),
            browser: String::new(),
            os: String::new(),
            source: "s".repeat(513),
            campaign: String::new(),
            pathname: String::new(),
            country: String::new(),
            region: String::new(),
            city: String::new(),
        };
        assert!(validate_segment_filters(&filters).is_err());

        let valid = SavedSegmentFilters {
            source: "newsletter".to_owned(),
            ..filters
        };
        assert!(validate_segment_filters(&valid).is_ok());
    }

    #[test]
    fn saved_funnel_validation_accepts_goal_steps_and_all_modes() {
        let steps = vec![
            "pageview".to_owned(),
            "goal:00000000-0000-0000-0000-000000000001".to_owned(),
        ];
        assert!(validate_saved_funnel_name("Checkout").is_ok());
        assert!(validate_saved_funnel_steps(&steps).is_ok());
        assert_eq!(validate_saved_funnel_mode(None).unwrap(), "sequential");
        assert_eq!(
            validate_saved_funnel_mode(Some("flexible")).unwrap(),
            "flexible"
        );
        assert_eq!(
            validate_saved_funnel_mode(Some("strict")).unwrap(),
            "strict"
        );
    }

    #[test]
    fn saved_funnel_validation_rejects_invalid_names_steps_and_modes() {
        assert!(validate_saved_funnel_name(" ").is_err());
        assert!(validate_saved_funnel_name(&"x".repeat(81)).is_err());
        assert!(validate_saved_funnel_steps(&["pageview".to_owned()]).is_err());
        assert!(
            validate_saved_funnel_steps(&["pageview".to_owned(), "goal:not-a-uuid".to_owned()])
                .is_err()
        );
        assert!(validate_saved_funnel_mode(Some("unordered")).is_err());
    }

    #[test]
    fn funnel_modes_build_the_expected_step_constraints() {
        let sequential = build_funnel_query(3, FunnelMode::Sequential);
        assert!(sequential.contains("candidate.event_index > previous.event_index"));
        assert!(sequential.contains("INNER JOIN step_2 AS previous"));

        let strict = build_funnel_query(3, FunnelMode::Strict);
        assert!(strict.contains("candidate.event_index = previous.event_index + 1"));

        let flexible = build_funnel_query(4, FunnelMode::Flexible);
        assert!(flexible.contains("INNER JOIN step_1 AS previous"));
        assert!(flexible.contains("step_4 AS"));
        assert!(flexible.contains("step_3 AS"));
        assert!(flexible.contains("candidate.event_index > previous.event_index"));
    }

    #[test]
    fn analytics_query_parameters_bind_the_project_timezone() {
        let query = AnalyticsQuery {
            timezone: Some("Europe/Paris".to_owned()),
            ..AnalyticsQuery::default()
        };
        let parameters = query_parameters("project", "2026-12-01", "2026-12-28", &query);
        assert_eq!(parameters[12], ("timezone", "Europe/Paris"));
        assert_eq!(parameters[11], ("city", ""));
    }

    #[test]
    fn query_parameter_report_reads_only_pageview_url_query_properties() {
        assert!(QUERY_PARAMETERS_QUERY.contains("JSONExtractRaw(properties, 'url_query')"));
        assert!(QUERY_PARAMETERS_QUERY.contains("JSONExtractKeysAndValuesRaw"));
        assert!(QUERY_PARAMETERS_QUERY.contains("event_name = 'pageview'"));
        assert!(QUERY_PARAMETERS_QUERY.contains("country_code = {country:String}"));
        assert!(QUERY_PARAMETERS_QUERY.contains("region = {region:String}"));
        assert!(QUERY_PARAMETERS_QUERY.contains("city = {city:String}"));
    }

    #[test]
    fn city_filter_is_bound_and_applied_to_analytics_queries() {
        let query = AnalyticsQuery {
            city: Some("Paris".to_owned()),
            ..AnalyticsQuery::default()
        };
        let parameters = query_parameters("project", "2026-12-01", "2026-12-28", &query);
        assert_eq!(parameters[11], ("city", "Paris"));
        assert!(SUMMARY_QUERY.contains("city = {city:String}"));
    }

    #[test]
    fn project_timezone_accepts_iana_names_and_rejects_invalid_values() {
        let paris = AnalyticsQuery {
            timezone: Some("Europe/Paris".to_owned()),
            ..AnalyticsQuery::default()
        };
        assert_eq!(resolve_timezone(&paris).unwrap(), chrono_tz::Europe::Paris);

        let invalid = AnalyticsQuery {
            timezone: Some("Mars/Olympus".to_owned()),
            ..AnalyticsQuery::default()
        };
        assert!(resolve_timezone(&invalid).is_err());

        assert_eq!(
            resolve_timezone(&AnalyticsQuery::default()).unwrap(),
            chrono_tz::UTC
        );
    }

    #[test]
    fn channels_query_classifies_utm_and_referrer_sources() {
        for channel in [
            "Paid Search",
            "Paid Social",
            "Email",
            "Display",
            "Affiliate",
            "AI Assistants",
            "Organic Social",
            "Organic Search",
            "Other Campaigns",
            "Referral",
            "Direct / None",
        ] {
            assert!(CHANNELS_QUERY.contains(channel));
        }
        assert!(CHANNELS_QUERY.contains("GROUP BY value"));
        assert!(CHANNELS_QUERY.contains("uniqCombined64If(distinct_id, event_name = 'pageview')"));
        assert!(CHANNELS_QUERY.contains("{country:String}"));
        assert!(CHANNELS_QUERY.contains("{region:String}"));
        assert!(CHANNELS_QUERY.contains("{city:String}"));
    }

    #[test]
    fn journey_query_follows_pageview_order_and_geographic_filters() {
        assert!(JOURNEYS_QUERY.contains("leadInFrame(pathname, 3"));
        assert!(JOURNEYS_QUERY.contains("lagInFrame(pathname, 3"));
        assert!(JOURNEYS_QUERY.contains("{depth:UInt8}"));
        assert!(JOURNEYS_QUERY.contains("country_code = {country:String}"));
        assert!(JOURNEYS_QUERY.contains("region = {region:String}"));
        assert!(JOURNEYS_QUERY.contains("city = {city:String}"));
        assert!(JOURNEYS_QUERY.contains("WHERE pathname = {start:String}"));
    }

    #[test]
    fn fills_missing_scroll_depth_milestones_with_zeroes() {
        let rows = fill_scroll_depth(vec![
            ScrollDepthMetric {
                percent: 25,
                events: 12,
                visitors: 10,
            },
            ScrollDepthMetric {
                percent: 100,
                events: 3,
                visitors: 3,
            },
        ]);
        assert_eq!(
            rows.iter().map(|row| row.percent).collect::<Vec<_>>(),
            vec![25, 50, 75, 100]
        );
        assert_eq!(rows[0].events, 12);
        assert_eq!(rows[1].events, 0);
        assert_eq!(rows[2].visitors, 0);
        assert_eq!(rows[3].events, 3);
    }

    #[test]
    fn funnel_query_builds_a_sequential_chain_for_each_step() {
        let two_steps = build_funnel_query(2, FunnelMode::Sequential);
        assert!(two_steps.contains("step_1 AS"));
        assert!(two_steps.contains("step_2 AS"));
        assert!(two_steps.contains("{step_0_event:String}"));
        assert!(two_steps.contains("{step_1_event:String}"));
        assert!(two_steps.contains("country_code = {country:String}"));
        assert!(two_steps.contains("region = {region:String}"));
        assert!(two_steps.contains("city = {city:String}"));
        assert!(two_steps.contains("{step_0_filters:String}"));
        assert!(two_steps.contains("{step_0_path:String}"));
        assert!(two_steps.contains("{step_0_revenue:String}"));
        assert!(two_steps.contains("{step_1_label:String}"));

        let five_steps = build_funnel_query(5, FunnelMode::Sequential);
        assert!(five_steps.contains("step_5 AS"));
        assert!(five_steps.contains("{step_4_event:String}"));
    }

    #[test]
    fn default_range_covers_thirty_days() {
        let today = NaiveDate::from_ymd_opt(2026, 12, 27).unwrap();
        let (from, to) = resolve_date_range(&AnalyticsQuery::default(), today).unwrap();
        assert_eq!(from, today - Duration::days(29));
        assert_eq!(to, today);
    }

    #[test]
    fn rejects_inverted_or_excessive_date_ranges() {
        let today = NaiveDate::from_ymd_opt(2026, 12, 27).unwrap();
        let inverted = AnalyticsQuery {
            from: Some(today),
            to: Some(today - Duration::days(1)),
            limit: None,
            offset: None,
            device: None,
            browser: None,
            os: None,
            source: None,
            campaign: None,
            pathname: None,
            property: None,
            country: None,
            region: None,
            city: None,
            direction: None,
            depth: None,
            steps: None,
            mode: None,
            timezone: None,
            granularity: None,
            export_limit: None,
            export_offset: None,
        };
        assert!(resolve_date_range(&inverted, today).is_err());

        let excessive = AnalyticsQuery {
            from: Some(today - Duration::days(365)),
            to: Some(today),
            limit: None,
            offset: None,
            device: None,
            browser: None,
            os: None,
            source: None,
            campaign: None,
            pathname: None,
            property: None,
            country: None,
            region: None,
            city: None,
            direction: None,
            depth: None,
            steps: None,
            mode: None,
            timezone: None,
            granularity: None,
            export_limit: None,
            export_offset: None,
        };
        assert!(resolve_date_range(&excessive, today).is_err());
    }

    #[test]
    fn accepts_single_day_and_maximum_date_ranges() {
        let today = NaiveDate::from_ymd_opt(2026, 12, 27).unwrap();

        let single_day = AnalyticsQuery {
            from: Some(today),
            to: Some(today),
            limit: None,
            offset: None,
            device: None,
            browser: None,
            os: None,
            source: None,
            campaign: None,
            pathname: None,
            property: None,
            country: None,
            region: None,
            city: None,
            direction: None,
            depth: None,
            steps: None,
            mode: None,
            timezone: None,
            granularity: None,
            export_limit: None,
            export_offset: None,
        };
        assert_eq!(
            resolve_date_range(&single_day, today).unwrap(),
            (today, today)
        );

        let maximum = AnalyticsQuery {
            from: Some(today - Duration::days(364)),
            to: Some(today),
            limit: None,
            offset: None,
            device: None,
            browser: None,
            os: None,
            source: None,
            campaign: None,
            pathname: None,
            property: None,
            country: None,
            region: None,
            city: None,
            direction: None,
            depth: None,
            steps: None,
            mode: None,
            timezone: None,
            granularity: None,
            export_limit: None,
            export_offset: None,
        };
        assert_eq!(
            resolve_date_range(&maximum, today).unwrap(),
            (today - Duration::days(364), today)
        );
    }

    #[test]
    fn partial_date_ranges_use_the_expected_default_endpoint() {
        let today = NaiveDate::from_ymd_opt(2026, 12, 27).unwrap();
        let from_only = AnalyticsQuery {
            from: Some(today - Duration::days(6)),
            to: None,
            limit: None,
            offset: None,
            device: None,
            browser: None,
            os: None,
            source: None,
            campaign: None,
            pathname: None,
            property: None,
            country: None,
            region: None,
            city: None,
            direction: None,
            depth: None,
            steps: None,
            mode: None,
            timezone: None,
            granularity: None,
            export_limit: None,
            export_offset: None,
        };
        let to_only = AnalyticsQuery {
            from: None,
            to: Some(today - Duration::days(10)),
            limit: None,
            offset: None,
            device: None,
            browser: None,
            os: None,
            source: None,
            campaign: None,
            pathname: None,
            property: None,
            country: None,
            region: None,
            city: None,
            direction: None,
            depth: None,
            steps: None,
            mode: None,
            timezone: None,
            granularity: None,
            export_limit: None,
            export_offset: None,
        };

        assert_eq!(
            resolve_date_range(&from_only, today).unwrap(),
            (today - Duration::days(6), today)
        );
        assert_eq!(
            resolve_date_range(&to_only, today).unwrap(),
            (today - Duration::days(39), today - Duration::days(10))
        );
    }

    #[test]
    fn fills_timeseries_across_leap_day() {
        let from = NaiveDate::from_ymd_opt(2024, 2, 28).unwrap();
        let to = NaiveDate::from_ymd_opt(2024, 3, 1).unwrap();

        let filled = fill_timeseries(Vec::new(), from, to);

        assert_eq!(
            filled
                .iter()
                .map(|point| point.date.as_str())
                .collect::<Vec<_>>(),
            ["2024-02-28", "2024-02-29", "2024-03-01"]
        );
    }

    #[test]
    fn validates_pagination_offset() {
        assert_eq!(resolve_offset(None).unwrap(), 0);
        assert_eq!(resolve_offset(Some(0)).unwrap(), 0);
        assert_eq!(resolve_offset(Some(10_000)).unwrap(), 10_000);
        assert!(resolve_offset(Some(10_001)).is_err());
    }

    #[test]
    fn fills_missing_days_with_zeroes() {
        let from = NaiveDate::from_ymd_opt(2026, 12, 1).unwrap();
        let to = NaiveDate::from_ymd_opt(2026, 12, 3).unwrap();
        let points = vec![TimeSeriesPoint {
            date: "2026-12-02".into(),
            pageviews: 12,
            visitors: 8,
        }];

        let filled = fill_timeseries(points, from, to);

        assert_eq!(filled.len(), 3);
        assert_eq!(filled[0].date, "2026-12-01");
        assert_eq!(filled[0].pageviews, 0);
        assert_eq!(filled[0].visitors, 0);
        assert_eq!(filled[1].date, "2026-12-02");
        assert_eq!(filled[1].pageviews, 12);
        assert_eq!(filled[1].visitors, 8);
        assert_eq!(filled[2].date, "2026-12-03");
        assert_eq!(filled[2].pageviews, 0);
        assert_eq!(filled[2].visitors, 0);
    }

    #[test]
    fn fills_an_empty_timeseries() {
        let from = NaiveDate::from_ymd_opt(2026, 12, 1).unwrap();
        let to = NaiveDate::from_ymd_opt(2026, 12, 2).unwrap();

        let filled = fill_timeseries(Vec::new(), from, to);

        assert_eq!(filled.len(), 2);
        assert!(
            filled
                .iter()
                .all(|point| point.pageviews == 0 && point.visitors == 0)
        );
    }

    #[test]
    fn validates_top_item_limit() {
        assert_eq!(resolve_limit(None).unwrap(), 10);
        assert_eq!(resolve_limit(Some(50)).unwrap(), 50);
        assert!(resolve_limit(Some(0)).is_err());
        assert!(resolve_limit(Some(51)).is_err());
    }
    #[test]
    fn analytics_query_parameters_include_optional_filters() {
        let query = AnalyticsQuery {
            from: None,
            to: None,
            limit: None,
            offset: None,
            device: Some("mobile".into()),
            browser: Some("Safari".into()),
            os: Some("iOS".into()),
            source: Some("example.com".into()),
            campaign: Some("spring".into()),
            pathname: Some("/pricing".into()),
            property: None,
            country: None,
            region: None,
            city: None,
            direction: None,
            depth: None,
            steps: None,
            mode: None,
            timezone: None,
            granularity: None,
            export_limit: None,
            export_offset: None,
        };
        let parameters = query_parameters("project", "2026-01-01", "2026-01-02", &query);

        assert_eq!(parameters[3], ("device", "mobile"));
        assert_eq!(parameters[4], ("browser", "Safari"));
        assert_eq!(parameters[5], ("os", "iOS"));
        assert_eq!(parameters[6], ("source", "example.com"));
        assert_eq!(parameters[7], ("campaign", "spring"));
        assert_eq!(parameters[8], ("pathname", "/pricing"));
    }
    #[test]
    fn rejects_filter_values_over_256_bytes() {
        let query = AnalyticsQuery {
            from: None,
            to: None,
            limit: None,
            offset: None,
            device: Some("d".repeat(257)),
            browser: None,
            os: None,
            source: None,
            campaign: None,
            pathname: None,
            property: None,
            country: None,
            region: None,
            city: None,
            direction: None,
            depth: None,
            steps: None,
            mode: None,
            timezone: None,
            granularity: None,
            export_limit: None,
            export_offset: None,
        };
        assert!(
            resolve_date_range(&query, NaiveDate::from_ymd_opt(2026, 12, 27).unwrap()).is_err()
        );
    }
    #[test]
    fn summary_session_metrics_exclude_bots() {
        let session_metrics = SUMMARY_QUERY
            .split("session_metrics AS (")
            .nth(1)
            .expect("summary query contains session metrics")
            .split("),\nsession_summary AS")
            .next()
            .expect("session metrics CTE has an end");

        assert!(
            session_metrics.contains("device_type != 'bot'"),
            "session-derived KPIs must exclude bots just like the main summary"
        );
    }
}
