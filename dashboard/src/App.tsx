import { useEffect, useState } from "react";
import "./styles.css";

type Health = {
  status: string;
  service: string;
  version: string;
};

type DashboardProps = {
  apiBaseUrl?: string;
  /** Read-scoped project key; never pass the administrator token here. */
  analyticsKey?: string;
};

type AnalyticsSummary = {
  events: number;
  pageviews: number;
  visitors: number;
  sessions: number;
};

type TimeSeriesPoint = {
  date: string;
  pageviews: number;
  visitors: number;
};

type TopItem = {
  value: string;
  pageviews: number;
  visitors: number;
};

type TopEvent = {
  value: string;
  events: number;
  visitors: number;
};

type GoalMetric = {
  id: string;
  name: string;
  event_name: string;
  events: number;
  visitors: number;
};

type AnalyticsData = {
  summary: AnalyticsSummary;
  previousSummary: AnalyticsSummary;
  timeseries: TimeSeriesPoint[];
  topPages: TopItem[];
  topReferrers: TopItem[];
  topEvents: TopEvent[];
  goals: GoalMetric[];
};

function formatCount(value: number): string {
  return new Intl.NumberFormat().format(value);
}

function formatComparison(current: number, previous: number) {
  if (previous === 0) {
    return current === 0
      ? { label: "No change", trend: "flat" as const }
      : { label: "New", trend: "up" as const };
  }
  const change = ((current - previous) / previous) * 100;
  return {
    label: `${change > 0 ? "+" : ""}${change.toFixed(1)}%`,
    trend:
      change > 0
        ? ("up" as const)
        : change < 0
          ? ("down" as const)
          : ("flat" as const),
  };
}

function MetricCard({
  label,
  value,
  previousValue,
  detail,
}: {
  label: string;
  value: number;
  previousValue: number;
  detail: string;
}) {
  const comparison = formatComparison(value, previousValue);
  return (
    <article className="metric-card">
      <p className="panel-label">{label}</p>
      <strong>{formatCount(value)}</strong>
      <span>{detail}</span>
      <span className={`metric-comparison ${comparison.trend}`}>
        {comparison.label} <span className="comparison-caption">vs previous period</span>
      </span>
    </article>
  );
}

function TopList({
  title,
  items,
  rangeLabel,
}: {
  title: string;
  items: TopItem[];
  rangeLabel: string;
}) {
  return (
    <section className="analytics-card">
      <div className="card-heading">
        <h3>{title}</h3>
        <span>{rangeLabel}</span>
      </div>
      {items.length > 0 ? (
        <ol className="top-list">
          {items.map((item, index) => (
            <li key={item.value}>
              <span className="rank">{index + 1}</span>
              <span className="top-value" title={item.value}>
                {item.value}
              </span>
              <span className="top-count">{formatCount(item.pageviews)}</span>
            </li>
          ))}
        </ol>
      ) : (
        <p className="empty-state">No data for this period yet.</p>
      )}
    </section>
  );
}

function TopEventsList({ items, rangeLabel }: { items: TopEvent[]; rangeLabel: string }) {
  return (
    <section className="analytics-card">
      <div className="card-heading">
        <h3>Top events</h3>
        <span>{rangeLabel}</span>
      </div>
      {items.length > 0 ? (
        <ol className="top-list">
          {items.map((item, index) => (
            <li key={item.value}>
              <span className="rank">{index + 1}</span>
              <span className="top-value" title={item.value}>
                {item.value}
              </span>
              <span className="top-count">{formatCount(item.events)}</span>
            </li>
          ))}
        </ol>
      ) : (
        <p className="empty-state">No events for this period yet.</p>
      )}
    </section>
  );
}

function GoalList({ items, rangeLabel }: { items: GoalMetric[]; rangeLabel: string }) {
  return (
    <section className="analytics-card">
      <div className="card-heading">
        <h3>Goal conversions</h3>
        <span>{rangeLabel}</span>
      </div>
      {items.length > 0 ? (
        <ol className="top-list">
          {items.map((item, index) => (
            <li key={item.id}>
              <span className="rank">{index + 1}</span>
              <span className="top-value" title={`${item.name} (${item.event_name})`}>
                {item.name}
                <small className="goal-event">{item.event_name}</small>
              </span>
              <span className="top-count">{formatCount(item.events)}</span>
            </li>
          ))}
        </ol>
      ) : (
        <p className="empty-state">No goals configured for this project yet.</p>
      )}
    </section>
  );
}

export default function Dashboard({ apiBaseUrl, analyticsKey }: DashboardProps = {}) {
  const [health, setHealth] = useState<Health | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [analytics, setAnalytics] = useState<AnalyticsData | null>(null);
  const [analyticsError, setAnalyticsError] = useState<string | null>(null);
  const [analyticsLoading, setAnalyticsLoading] = useState(false);
  const [rangeDays, setRangeDays] = useState(30);
  const apiBase = (apiBaseUrl ?? import.meta.env.VITE_ASTER_API_BASE_URL ?? "").replace(/\/+$/, "");
  const projectApiKey = analyticsKey ?? import.meta.env.VITE_ASTER_ANALYTICS_READ_KEY ?? "";

  useEffect(() => {
    const controller = new AbortController();
    fetch(`${apiBase}/health`, { signal: controller.signal })
      .then((response) => {
        if (!response.ok) throw new Error(`API returned HTTP ${response.status}`);
        return response.json() as Promise<Health>;
      })
      .then(setHealth)
      .catch((cause: unknown) => {
        if (cause instanceof DOMException && cause.name === "AbortError") return;
        setError(cause instanceof Error ? cause.message : "API unavailable");
      });
    return () => controller.abort();
  }, [apiBase]);

  useEffect(() => {
    if (!projectApiKey) {
      setAnalytics(null);
      setAnalyticsError(null);
      setAnalyticsLoading(false);
      return;
    }

    const controller = new AbortController();
    const today = new Date();
    const from = new Date(
      Date.UTC(today.getUTCFullYear(), today.getUTCMonth(), today.getUTCDate()),
    );
    from.setUTCDate(from.getUTCDate() - (rangeDays - 1));
    const query = `?from=${from.toISOString().slice(0, 10)}&to=${today.toISOString().slice(0, 10)}`;
    const previousTo = new Date(from);
    previousTo.setUTCDate(previousTo.getUTCDate() - 1);
    const previousFrom = new Date(previousTo);
    previousFrom.setUTCDate(previousFrom.getUTCDate() - (rangeDays - 1));
    const previousQuery = new URLSearchParams({
      from: previousFrom.toISOString().slice(0, 10),
      to: previousTo.toISOString().slice(0, 10),
    }).toString();
    const headers = { Authorization: `Bearer ${projectApiKey}` };
    const getJson = async <T,>(path: string): Promise<T> => {
      const response = await fetch(`${apiBase}/api/v1/analytics/${path}`, {
        headers,
        signal: controller.signal,
      });
      if (!response.ok) {
        throw new Error(`Analytics API returned HTTP ${response.status}`);
      }
      return response.json() as Promise<T>;
    };

    setAnalyticsLoading(true);
    setAnalytics(null);
    setAnalyticsError(null);
    void Promise.all([
      getJson<AnalyticsSummary>(`summary${query}`),
      getJson<AnalyticsSummary>(`summary?${previousQuery}`),
      getJson<TimeSeriesPoint[]>(`timeseries${query}`),
      getJson<TopItem[]>(`top-pages${query}&limit=10`),
      getJson<TopItem[]>(`top-referrers${query}&limit=10`),
      getJson<TopEvent[]>(`top-events${query}&limit=10`),
      getJson<GoalMetric[]>(`goals${query}`),
    ])
      .then(
        ([summary, previousSummary, timeseries, topPages, topReferrers, topEvents, goals]) => {
          setAnalytics({
            summary,
            previousSummary,
            timeseries,
            topPages,
            topReferrers,
            topEvents,
            goals,
          });
        },
      )
      .catch((cause: unknown) => {
        if (cause instanceof DOMException && cause.name === "AbortError") return;
        setAnalyticsError(cause instanceof Error ? cause.message : "Analytics data unavailable");
      })
      .finally(() => {
        if (!controller.signal.aborted) setAnalyticsLoading(false);
      });

    return () => controller.abort();
  }, [apiBase, projectApiKey, rangeDays]);

  const maxPageviews = Math.max(
    1,
    ...(analytics?.timeseries.map((point) => point.pageviews) ?? []),
  );

  return (
    <main className="aster-dashboard">
      <header className="topbar">
        <div className="brand" aria-label="Aster analytics">
          <span className="brand-mark">✳</span>
          <span>aster</span>
        </div>
        <span className="environment">PRODUCT ANALYTICS</span>
      </header>
      <section className="welcome">
        <p className="eyebrow">PRIVACY-FIRST ANALYTICS</p>
        <h1>
          Understand your product.
          <br />
          <span>Respect your users.</span>
        </h1>
        <p className="intro">
          Privacy-first analytics for web and native applications. Your data, without cross-site
          tracking.
        </p>
      </section>
      <section className="status-panel" aria-live="polite">
        <div>
          <p className="panel-label">BACKEND STATUS</p>
          <strong>{health ? "API connected" : error ? "API unavailable" : "Connecting…"}</strong>
          <p className="muted">
            {health
              ? `${health.service} · v${health.version}`
              : (error ?? "Checking the Aster API")}
          </p>
        </div>
        <span className={`status-dot ${health ? "online" : error ? "offline" : "pending"}`} />
      </section>

      <section className="analytics-section">
        <div className="section-heading">
          <div>
            <p className="eyebrow">OVERVIEW</p>
            <h2>Product analytics</h2>
          </div>
          <div className="range-controls" role="group" aria-label="Analytics date range">
            {[7, 30, 90, 365].map((days) => (
              <button
                className={rangeDays === days ? "range-button active" : "range-button"}
                key={days}
                onClick={() => setRangeDays(days)}
                type="button"
                aria-pressed={rangeDays === days}
              >
                {days}D
              </button>
            ))}
          </div>
        </div>

        {!projectApiKey ? (
          <div className="analytics-notice">
            <strong>Connect a project</strong>
            <p>
              Pass a read-scoped project key through the <code>analyticsKey</code> prop to load
              analytics. Never use the administrator token in a browser.
            </p>
          </div>
        ) : analyticsLoading && !analytics ? (
          <p className="empty-state">Loading analytics…</p>
        ) : analyticsError ? (
          <p className="analytics-error" role="alert">
            {analyticsError}
          </p>
        ) : analytics ? (
          <>
            <div className="metric-grid">
              <MetricCard
                label="PAGEVIEWS"
                value={analytics.summary.pageviews}
                previousValue={analytics.previousSummary.pageviews}
                detail="Page views"
              />
              <MetricCard
                label="VISITORS"
                value={analytics.summary.visitors}
                previousValue={analytics.previousSummary.visitors}
                detail="Unique visitors"
              />
              <MetricCard
                label="SESSIONS"
                value={analytics.summary.sessions}
                previousValue={analytics.previousSummary.sessions}
                detail="Sessions"
              />
              <MetricCard
                label="EVENTS"
                value={analytics.summary.events}
                previousValue={analytics.previousSummary.events}
                detail="All events"
              />
            </div>

            <div className="analytics-panels">
              <section className="analytics-card chart-card">
                <div className="card-heading">
                  <h3>Pageviews over time</h3>
                  <span>Daily</span>
                </div>
                {analytics.timeseries.length > 0 ? (
                  <div className="chart" role="img" aria-label="Daily pageviews chart">
                    {analytics.timeseries.map((point) => {
                      const height = Math.max(3, (point.pageviews / maxPageviews) * 100);
                      const label = new Date(`${point.date}T00:00:00Z`).toLocaleDateString(
                        undefined,
                        { month: "short", day: "numeric", timeZone: "UTC" },
                      );
                      return (
                        <div className="chart-column" key={point.date}>
                          <span className="chart-value">{formatCount(point.pageviews)}</span>
                          <div className="chart-track">
                            <div className="chart-bar" style={{ height: `${height}%` }} />
                          </div>
                          <span className="chart-label">{label}</span>
                        </div>
                      );
                    })}
                  </div>
                ) : (
                  <p className="empty-state">No pageviews for this period yet.</p>
                )}
              </section>
              <TopList
                title="Top pages"
                items={analytics.topPages}
                rangeLabel={`Last ${rangeDays} days`}
              />
              <TopList
                title="Top referrers"
                items={analytics.topReferrers}
                rangeLabel={`Last ${rangeDays} days`}
              />
              <TopEventsList items={analytics.topEvents} rangeLabel={`Last ${rangeDays} days`} />
              <GoalList items={analytics.goals} rangeLabel={`Last ${rangeDays} days`} />
            </div>
          </>
        ) : (
          <p className="empty-state">No analytics data available.</p>
        )}
      </section>

      <footer>
        ASTER <span>·</span> OPEN ANALYTICS INFRASTRUCTURE
      </footer>
    </main>
  );
}
