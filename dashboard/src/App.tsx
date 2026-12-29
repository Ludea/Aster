import { type FormEvent, useCallback, useEffect, useRef, useState } from "react";
import "./styles.css";

function apiFetch(input: RequestInfo | URL, init?: RequestInit): Promise<Response> {
  return globalThis.fetch(input, {
    ...init,
    credentials: init?.credentials ?? "include",
  });
}

type AnalyticsFilters = {
  device: string;
  browser: string;
  os: string;
  source: string;
  campaign: string;
  pathname: string;
  country: string;
  region: string;
  city: string;
};

const EMPTY_FILTERS: AnalyticsFilters = {
  device: "",
  browser: "",
  os: "",
  source: "",
  campaign: "",
  pathname: "",
  country: "",
  region: "",
  city: "",
};

type SavedSegment = {
  id: string;
  project_id: string;
  name: string;
  filters: AnalyticsFilters;
  created_at: string;
  updated_at: string;
};

type GoalDefinition = {
  id: string;
  project_id: string;
  name: string;
  goal_type: "event" | "pageview" | "revenue";
  event_name: string | null;
  pathname: string | null;
  revenue_property: string | null;
  currency_property: string | null;
  property_filters: Record<string, string | number | boolean>;
  created_at: string;
};

type SavedFunnel = {
  id: string;
  project_id: string;
  name: string;
  steps: string[];
  mode: "sequential" | "flexible" | "strict";
  created_at: string;
  updated_at: string;
};

type Health = {
  status: string;
  service: string;
  version: string;
};

type DashboardSite = {
  id: string;
  name: string;
  apiBaseUrl?: string;
  /** Project-scoped key for this site; set analyticsKeyScope to "manage" for configuration writes. */
  analyticsKey?: string;
  analyticsKeyScope?: "read" | "manage";
  role?: "owner" | "admin" | "editor" | "viewer";
  organizationId?: string;
};

type DashboardProps = {
  apiBaseUrl?: string;
  /** Project-scoped key; use analyticsKeyScope="manage" only for trusted configuration clients. */
  analyticsKey?: string;
  analyticsKeyScope?: "read" | "manage";
  /** Project ID for a single-site dashboard authenticated by its browser session. */
  projectId?: string;
  /** Optional sites supplied by the host; each site may use a read or manage-scoped project key. */
  sites?: DashboardSite[];
};

type AnalyticsSummary = {
  events: number;
  pageviews: number;
  visitors: number;
  sessions: number;
  views_per_visit: number;
  bounce_rate: number;
  visit_duration: number;
};

type RealtimeData = {
  active_visitors: number;
  pageviews: number;
  top_pages: TopItem[];
  top_sources: TopItem[];
  generated_at: string;
};

type Annotation = {
  id: string;
  project_id: string;
  annotation_date: string;
  label: string;
  created_at: string;
};

type ShareLink = {
  id: string;
  name: string;
  token_prefix: string;
  created_at: string;
  expires_at: string;
  last_used_at: string | null;
  revoked_at: string | null;
};

type AiTrafficMetric = {
  value: string;
  pageviews: number;
  visitors: number;
};

type SiteSearchMetric = {
  value: string;
  searches: number;
  visitors: number;
};

type TimeSeriesPoint = {
  date: string;
  pageviews: number;
  visitors: number;
};

type NewReturningVisitorMetric = {
  value: string;
  visitors: number;
  share: number;
};

type RetentionCohortMetric = {
  cohort: string;
  period: number;
  cohort_size: number;
  visitors: number;
  retention_rate: number;
};

type ScrollDepthMetric = {
  percent: number;
  events: number;
  visitors: number;
};

type TimeOnPageMetric = {
  value: string;
  total_seconds: number;
  average_seconds: number;
  visitors: number;
  visits: number;
};

type PropertyMetric = {
  value: string;
  events: number;
  visitors: number;
};

type DimensionMetric = {
  value: string;
  pageviews: number;
  visitors: number;
  visits: number;
};

type SessionPageMetric = {
  value: string;
  visits: number;
  visitors: number;
  bounce_rate: number;
  visit_duration: number;
};

type TopItem = {
  value: string;
  pageviews: number;
  visitors: number;
  visits: number;
  share: number;
};

type TopEvent = {
  value: string;
  events: number;
  visitors: number;
};

type ContentPerformanceMetric = {
  content: string;
  impressions: number;
  clicks: number;
  visitors: number;
  ctr: number;
};

type SearchConsoleRow = {
  keys: string[];
  clicks: number;
  impressions: number;
  ctr: number;
  position: number;
};

type SearchConsoleResponse = {
  site_url: string;
  from: string;
  to: string;
  dimension: string;
  rows: SearchConsoleRow[];
  row_count: number;
};

type CampaignMetric = {
  source: string;
  medium: string;
  campaign: string;
  content: string;
  term: string;
  pageviews: number;
  visitors: number;
  visits: number;
  events: number;
};

type FunnelStepMetric = {
  step: number;
  value: string;
  sessions: number;
  conversion_rate: number;
};

type FunnelComparisonResult = {
  current: FunnelStepMetric[];
  comparison: FunnelStepMetric[];
};

type JourneyMetric = {
  value: string;
  visits: number;
  visitors: number;
};

type GoalMetric = {
  id: string;
  name: string;
  goal_type: string;
  event_name: string | null;
  pathname: string | null;
  property_filters: Record<string, string | number | boolean>;
  revenue: { currency: string; amount: number }[];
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
  outboundLinks: TopEvent[];
  fileDownloads: TopEvent[];
  formSubmissions: TopEvent[];
  notFoundPages: TopEvent[];
  contactLinks: TopEvent[];
  contentPerformance: ContentPerformanceMetric[];
  goals: GoalMetric[];
  campaigns: CampaignMetric[];
  channels: DimensionMetric[];
  entryPages: SessionPageMetric[];
  exitPages: SessionPageMetric[];
  devices: DimensionMetric[];
  browsers: DimensionMetric[];
  operatingSystems: DimensionMetric[];
  scrollDepth: ScrollDepthMetric[];
  timeOnPage: TimeOnPageMetric[];
  newReturningVisitors: NewReturningVisitorMetric[];
  retentionCohorts: RetentionCohortMetric[];
  countries: DimensionMetric[];
  regions: DimensionMetric[];
  cities: DimensionMetric[];
  annotations: Annotation[];
  siteSearch: SiteSearchMetric[];
  queryParams: DimensionMetric[];
  aiTraffic: AiTrafficMetric[];
  properties: PropertyMetric[];
};

function dateInTimezone(date: Date, timezone: string): string {
  const parts = new Intl.DateTimeFormat("en-CA", {
    timeZone: timezone,
    year: "numeric",
    month: "2-digit",
    day: "2-digit",
  }).formatToParts(date);
  const values = Object.fromEntries(parts.map((part) => [part.type, part.value]));
  return `${values.year}-${values.month}-${values.day}`;
}

function comparisonDateRange(
  from: string,
  to: string,
  mode: "previous-period" | "previous-year",
): { from: string; to: string } {
  const start = new Date(from + "T00:00:00Z");
  const end = new Date(to + "T00:00:00Z");

  if (mode === "previous-year") {
    const shiftBackOneYear = (date: Date) => {
      const year = date.getUTCFullYear() - 1;
      const month = date.getUTCMonth();
      const day = date.getUTCDate();
      const lastDay = new Date(Date.UTC(year, month + 1, 0)).getUTCDate();
      return new Date(Date.UTC(year, month, Math.min(day, lastDay)));
    };
    return {
      from: shiftBackOneYear(start).toISOString().slice(0, 10),
      to: shiftBackOneYear(end).toISOString().slice(0, 10),
    };
  }

  const days = Math.round((end.getTime() - start.getTime()) / 86_400_000) + 1;
  const previousTo = new Date(start);
  previousTo.setUTCDate(previousTo.getUTCDate() - 1);
  const previousFrom = new Date(previousTo);
  previousFrom.setUTCDate(previousFrom.getUTCDate() - (days - 1));
  return {
    from: previousFrom.toISOString().slice(0, 10),
    to: previousTo.toISOString().slice(0, 10),
  };
}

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
    trend: change > 0 ? ("up" as const) : change < 0 ? ("down" as const) : ("flat" as const),
  };
}

function formatDuration(seconds: number): string {
  const total = Math.max(0, Math.round(seconds));
  if (total < 60) return `${total}s`;
  if (total < 3_600) {
    return Math.floor(total / 60) + "m " + (total % 60) + "s";
  }
  return Math.floor(total / 3_600) + "h " + Math.floor((total % 3_600) / 60) + "m";
}

function formatRate(value: number): string {
  return `${(value * 100).toFixed(1)}%`;
}

function formatSessionPageMetric(item: SessionPageMetric): string {
  return [
    `${formatCount(item.visits)} visits`,
    `${formatCount(item.visitors)} visitors`,
    `${formatRate(item.bounce_rate)} bounce`,
    `${formatDuration(item.visit_duration)} avg. duration`,
  ].join(" · ");
}

function formatAverage(value: number): string {
  return value.toFixed(2);
}

function MetricCard({
  label,
  value,
  previousValue,
  detail,
  formatValue = formatCount,
}: {
  label: string;
  value: number;
  previousValue: number;
  detail: string;
  formatValue?: (value: number) => string;
}) {
  const comparison = formatComparison(value, previousValue);
  return (
    <article className="metric-card">
      <p className="panel-label">{label}</p>
      <strong>{formatValue(value)}</strong>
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
  hasMore,
  loading,
  onLoadMore,
}: {
  title: string;
  items: TopItem[];
  rangeLabel: string;
  hasMore: boolean;
  loading: boolean;
  onLoadMore: () => void;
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
                <small className="goal-event">
                  {formatCount(item.visits)} visits · {formatCount(item.visitors)} visitors
                </small>
              </span>
              <span className="top-count">
                {formatCount(item.pageviews)} pageviews · {formatRate(item.share / 100)} of total
              </span>
            </li>
          ))}
        </ol>
      ) : (
        <p className="empty-state">No data for this period yet.</p>
      )}
      {hasMore && (
        <button className="load-more-button" type="button" onClick={onLoadMore} disabled={loading}>
          {loading ? "Loading…" : "Load more"}
        </button>
      )}
    </section>
  );
}

function TopEventsList({
  items,
  rangeLabel,
  hasMore,
  loading,
  onLoadMore,
}: {
  items: TopEvent[];
  rangeLabel: string;
  hasMore: boolean;
  loading: boolean;
  onLoadMore: () => void;
}) {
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
              <span className="top-count">
                {formatCount(item.events)} · {formatCount(item.visitors)} visitors
              </span>
            </li>
          ))}
        </ol>
      ) : (
        <p className="empty-state">No events for this period yet.</p>
      )}
      {hasMore && (
        <button className="load-more-button" type="button" onClick={onLoadMore} disabled={loading}>
          {loading ? "Loading…" : "Load more"}
        </button>
      )}
    </section>
  );
}

function ContentPerformanceReport({
  items,
  rangeLabel,
}: {
  items: ContentPerformanceMetric[];
  rangeLabel: string;
}) {
  return (
    <section className="analytics-card">
      <div className="card-heading">
        <h3>Content performance</h3>
        <span>{rangeLabel}</span>
      </div>
      {items.length > 0 ? (
        <ol className="top-list">
          {items.map((item, index) => (
            <li key={item.content}>
              <span className="rank">{index + 1}</span>
              <span className="top-value" title={item.content}>
                {item.content}
              </span>
              <span className="top-count">
                {formatCount(item.impressions)} impressions · {formatCount(item.clicks)} clicks ·{" "}
                {item.ctr.toFixed(1)}% CTR · {formatCount(item.visitors)} visitors
              </span>
            </li>
          ))}
        </ol>
      ) : (
        <p className="empty-state">No content activity for this period yet.</p>
      )}
    </section>
  );
}

function SearchConsoleReport({
  apiBase,
  apiKey,
  projectId,
  from,
  to,
}: {
  apiBase: string;
  apiKey: string;
  projectId: string;
  from: string;
  to: string;
}) {
  const [dimension, setDimension] = useState("query");
  const [report, setReport] = useState<SearchConsoleResponse | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [loading, setLoading] = useState(false);

  async function loadReport() {
    setLoading(true);
    setError(null);
    try {
      const params = new URLSearchParams({
        from,
        to,
        dimension,
        limit: "100",
      });
      const response = await apiFetch(`${apiBase}/api/v1/analytics/search-console?${params}`, {
        headers: {
          "X-Aster-Project-Id": projectId,
          ...(apiKey ? { Authorization: `Bearer ${apiKey}` } : {}),
        },
      });
      const body = (await response.json()) as SearchConsoleResponse | { error?: string };
      if (!response.ok) {
        throw new Error("error" in body && body.error ? body.error : `HTTP ${response.status}`);
      }
      setReport(body as SearchConsoleResponse);
    } catch (cause) {
      setError(cause instanceof Error ? cause.message : "Search Console report failed");
    } finally {
      setLoading(false);
    }
  }

  return (
    <section className="analytics-card">
      <div className="card-heading">
        <h3>Google Search Console</h3>
        <span>Organic search performance</span>
      </div>
      <div className="filter-fields">
        <label>
          Dimension
          <select value={dimension} onChange={(event) => setDimension(event.target.value)}>
            <option value="query">Search queries</option>
            <option value="page">Pages</option>
            <option value="country">Countries</option>
            <option value="device">Devices</option>
            <option value="date">Dates</option>
            <option value="searchAppearance">Search appearance</option>
          </select>
        </label>
        <button
          type="button"
          onClick={() => void loadReport()}
          disabled={loading || (!apiKey && !projectId)}
        >
          {loading ? "Loading…" : "Load Search Console"}
        </button>
      </div>
      {error && (
        <p className="analytics-error" role="alert">
          {error}
        </p>
      )}
      {report && (
        <>
          <p className="empty-state">
            {report.site_url} · {report.from} – {report.to} · top {report.row_count} rows
          </p>
          {report.rows.length > 0 ? (
            <ol className="top-list">
              {report.rows.map((row, index) => (
                <li key={`${row.keys.join("|")}-${index}`}>
                  <span className="rank">{index + 1}</span>
                  <span className="top-value" title={row.keys.join(" · ")}>
                    {row.keys.join(" · ")}
                  </span>
                  <span className="top-count">
                    {formatCount(row.clicks)} clicks · {formatCount(row.impressions)} impressions ·{" "}
                    {(row.ctr * 100).toFixed(1)}% CTR · position {row.position.toFixed(1)}
                  </span>
                </li>
              ))}
            </ol>
          ) : (
            <p className="empty-state">No Google organic search data for this period.</p>
          )}
        </>
      )}
      {!report && !error && (
        <p className="empty-state">Load Search Console data for this date range.</p>
      )}
    </section>
  );
}

function InteractionReportList({
  title,
  items,
  rangeLabel,
}: {
  title: string;
  items: TopEvent[];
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
              <span className="top-count">
                {formatCount(item.events)} · {formatCount(item.visitors)} visitors
              </span>
            </li>
          ))}
        </ol>
      ) : (
        <p className="empty-state">No activity for this period yet.</p>
      )}
    </section>
  );
}

function RealtimeList({ title, items }: { title: string; items: TopItem[] }) {
  return (
    <div className="realtime-list">
      <h4>{title}</h4>
      {items.length > 0 ? (
        <ol className="top-list">
          {items.slice(0, 5).map((item, index) => (
            <li key={item.value}>
              <span className="rank">{index + 1}</span>
              <span className="top-value" title={item.value}>
                {item.value}
                <small className="goal-event">
                  {formatCount(item.visits)} visits · {formatCount(item.pageviews)} pageviews
                </small>
              </span>
              <span className="top-count">{formatCount(item.visitors)} visitors</span>
            </li>
          ))}
        </ol>
      ) : (
        <p className="empty-state">No activity yet.</p>
      )}
    </div>
  );
}

function RealtimePanel({ data, error }: { data: RealtimeData | null; error: string | null }) {
  return (
    <section className="analytics-card realtime-card">
      <div className="card-heading">
        <h3>Real-time</h3>
        <span>Last 5 minutes · refreshes every 10 seconds</span>
      </div>
      {error ? (
        <p className="analytics-error">{error}</p>
      ) : data ? (
        <>
          <div className="realtime-stats">
            <div>
              <strong>{formatCount(data.active_visitors)}</strong>
              <span>Active visitors</span>
            </div>
            <div>
              <strong>{formatCount(data.pageviews)}</strong>
              <span>Pageviews</span>
            </div>
            <div>
              <strong>{new Date(data.generated_at).toLocaleTimeString()}</strong>
              <span>Last updated</span>
            </div>
          </div>
          <div className="realtime-reports">
            <RealtimeList title="Top pages" items={data.top_pages} />
            <RealtimeList title="Top sources" items={data.top_sources} />
          </div>
        </>
      ) : (
        <p className="empty-state">Waiting for real-time analytics…</p>
      )}
    </section>
  );
}

function DimensionList({
  title,
  items,
  rangeLabel,
}: {
  title: string;
  items: DimensionMetric[];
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
                <small className="goal-event">
                  {formatCount(item.visits)} visits · {formatCount(item.pageviews)} pageviews
                </small>
              </span>
              <span className="top-count">{formatCount(item.visitors)} visitors</span>
            </li>
          ))}
        </ol>
      ) : (
        <p className="empty-state">No visitor dimension data for this period.</p>
      )}
    </section>
  );
}

function SessionPageList({
  title,
  items,
  rangeLabel,
}: {
  title: string;
  items: SessionPageMetric[];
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
              <span className="top-count">{formatSessionPageMetric(item)}</span>
            </li>
          ))}
        </ol>
      ) : (
        <p className="empty-state">No session page data for this period.</p>
      )}
    </section>
  );
}

function VisitorTypeReport({
  items,
  rangeLabel,
}: {
  items: NewReturningVisitorMetric[];
  rangeLabel: string;
}) {
  return (
    <section className="analytics-card">
      <div className="card-heading">
        <h3>New vs returning visitors</h3>
        <span>{rangeLabel}</span>
      </div>
      {items.length > 0 ? (
        <ol className="top-list">
          {items.map((item) => (
            <li key={item.value}>
              <span className="top-value">{item.value}</span>
              <span className="top-count">
                {formatCount(item.visitors)} visitors · {item.share.toFixed(1)}%
              </span>
            </li>
          ))}
        </ol>
      ) : (
        <p className="empty-state">No visitor history for this period yet.</p>
      )}
    </section>
  );
}

function RetentionCohortReport({
  items,
  rangeLabel,
}: {
  items: RetentionCohortMetric[];
  rangeLabel: string;
}) {
  const cohorts = new Map<string, RetentionCohortMetric[]>();
  for (const item of items) {
    const cohort = cohorts.get(item.cohort) ?? [];
    cohort.push(item);
    cohorts.set(item.cohort, cohort);
  }
  const rows = [...cohorts.entries()].sort(([left], [right]) => right.localeCompare(left));

  return (
    <section className="analytics-card">
      <div className="card-heading">
        <h3>Visitor retention</h3>
        <span>Weekly cohorts · {rangeLabel}</span>
      </div>
      {rows.length > 0 ? (
        <div className="retention-table-scroll">
          <div className="retention-table" role="table" aria-label="Weekly visitor retention">
            <div className="retention-row retention-header" role="row">
              <span role="columnheader">Cohort</span>
              {Array.from({ length: 13 }, (_, period) => (
                <span key={period} role="columnheader">W{period}</span>
              ))}
            </div>
            {rows.map(([cohort, values]) => {
              const byPeriod = new Map(values.map((value) => [value.period, value]));
              const cohortSize = values[0]?.cohort_size ?? 0;
              return (
                <div className="retention-row" role="row" key={cohort}>
                  <span className="retention-cohort-label" role="rowheader" title={cohort}>
                    {cohort.slice(0, 10)} · {formatCount(cohortSize)}
                  </span>
                  {Array.from({ length: 13 }, (_, period) => {
                    const value = byPeriod.get(period);
                    return (
                      <span
                        className="retention-cell"
                        role="cell"
                        key={period}
                        title={value ? `Week ${period}: ${formatCount(value.visitors)} visitors · ${value.retention_rate.toFixed(1)}%` : `Week ${period}: not yet available`}
                        style={{ backgroundColor: value ? `rgba(46, 160, 110, ${Math.max(0.12, value.retention_rate / 100)})` : undefined }}
                      >
                        {value ? `${value.retention_rate.toFixed(0)}%` : "—"}
                      </span>
                    );
                  })}
                </div>
              );
            })}
          </div>
        </div>
      ) : (
        <p className="empty-state">No visitor cohorts for this period yet.</p>
      )}
    </section>
  );
}

function ScrollDepthReport({
  items,
  rangeLabel,
}: {
  items: ScrollDepthMetric[];
  rangeLabel: string;
}) {
  return (
    <section className="analytics-card">
      <div className="card-heading">
        <h3>Scroll depth</h3>
        <span>{rangeLabel}</span>
      </div>
      {items.length > 0 ? (
        <ol className="top-list">
          {items.map((item) => (
            <li key={item.percent}>
              <span className="top-value">{item.percent}%</span>
              <span className="top-count">
                {formatCount(item.visitors)} visitors · {formatCount(item.events)} events
              </span>
            </li>
          ))}
        </ol>
      ) : (
        <p className="empty-state">No scroll depth data for this period yet.</p>
      )}
    </section>
  );
}

function TimeOnPageReport({
  items,
  rangeLabel,
}: {
  items: TimeOnPageMetric[];
  rangeLabel: string;
}) {
  return (
    <section className="analytics-card">
      <div className="card-heading">
        <h3>Time on page</h3>
        <span>{rangeLabel}</span>
      </div>
      {items.length > 0 ? (
        <ol className="top-list">
          {items.map((item) => (
            <li key={item.value}>
              <span className="top-value" title={item.value}>
                {item.value}
              </span>
              <span className="top-count">
                {formatDuration(item.average_seconds)} average ·{" "}
                {formatDuration(item.total_seconds)} total · {formatCount(item.visitors)} visitors
              </span>
            </li>
          ))}
        </ol>
      ) : (
        <p className="empty-state">No time-on-page data for this period yet.</p>
      )}
    </section>
  );
}

function AiTrafficReport({ items, rangeLabel }: { items: AiTrafficMetric[]; rangeLabel: string }) {
  return (
    <section className="analytics-card">
      <div className="card-heading">
        <h3>AI assistant referrals</h3>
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
              <span className="top-count">
                {formatCount(item.visitors)} visitors · {formatCount(item.pageviews)} pageviews
              </span>
            </li>
          ))}
        </ol>
      ) : (
        <p className="empty-state">No AI assistant referrals for this period yet.</p>
      )}
    </section>
  );
}

function SiteSearchReport({
  items,
  rangeLabel,
}: {
  items: SiteSearchMetric[];
  rangeLabel: string;
}) {
  return (
    <section className="analytics-card">
      <div className="card-heading">
        <h3>Site search</h3>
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
              <span className="top-count">
                {formatCount(item.searches)} searches · {formatCount(item.visitors)} visitors
              </span>
            </li>
          ))}
        </ol>
      ) : (
        <p className="empty-state">No site search data for this period yet.</p>
      )}
    </section>
  );
}

function PropertyReport({
  properties,
  selectedProperty,
  onPropertyChange,
  values,
  error,
}: {
  properties: PropertyMetric[];
  selectedProperty: string;
  onPropertyChange: (value: string) => void;
  values: PropertyMetric[];
  error: string | null;
}) {
  return (
    <section className="analytics-card">
      <div className="card-heading">
        <h3>Custom properties</h3>
        <span>Event property values</span>
      </div>
      {properties.length > 0 ? (
        <>
          <label className="property-selector">
            Property
            <select
              value={selectedProperty}
              onChange={(event) => onPropertyChange(event.target.value)}
            >
              {properties.map((item) => (
                <option key={item.value} value={item.value}>
                  {item.value}
                </option>
              ))}
            </select>
          </label>
          {error ? (
            <p className="analytics-error">{error}</p>
          ) : values.length > 0 ? (
            <ol className="top-list">
              {values.map((item, index) => (
                <li key={item.value}>
                  <span className="rank">{index + 1}</span>
                  <span className="top-value" title={item.value}>
                    {item.value}
                  </span>
                  <span className="top-count">
                    {formatCount(item.events)} · {formatCount(item.visitors)} visitors
                  </span>
                </li>
              ))}
            </ol>
          ) : (
            <p className="empty-state">No values for this property in the selected period.</p>
          )}
        </>
      ) : (
        <p className="empty-state">No custom event properties recorded for this period.</p>
      )}
    </section>
  );
}

function CampaignList({ items, rangeLabel }: { items: CampaignMetric[]; rangeLabel: string }) {
  return (
    <section className="analytics-card">
      <div className="card-heading">
        <h3>Campaigns</h3>
        <span>{rangeLabel}</span>
      </div>
      {items.length > 0 ? (
        <ol className="top-list">
          {items.map((item, index) => (
            <li key={[item.source, item.medium, item.campaign, item.content, item.term].join(":")}>
              <span className="rank">{index + 1}</span>
              <span
                className="top-value"
                title={[item.source, item.medium, item.campaign, item.content, item.term]
                  .filter(Boolean)
                  .join(" / ")}
              >
                {item.campaign || item.source || item.medium || "Unlabelled campaign"}
                <small className="goal-event">
                  {[
                    [item.source, item.medium, item.content, item.term].filter(Boolean).join(" · "),
                    `${formatCount(item.visits)} visits`,
                    `${formatCount(item.pageviews)} pageviews`,
                    `${formatCount(item.events)} events`,
                  ]
                    .filter(Boolean)
                    .join(" · ")}
                </small>
              </span>
              <span className="top-count">{formatCount(item.visitors)} visitors</span>
            </li>
          ))}
        </ol>
      ) : (
        <p className="empty-state">No UTM campaigns recorded for this period.</p>
      )}
    </section>
  );
}

function formatRevenue(amount: number, currency: string): string {
  if (!currency) return amount.toFixed(2);
  try {
    return new Intl.NumberFormat(undefined, {
      style: "currency",
      currency: currency.toUpperCase(),
    }).format(amount);
  } catch {
    return amount.toFixed(2) + " " + currency;
  }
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
              <span
                className="top-value"
                title={`${item.name} (${item.event_name ?? item.pathname ?? ""})`}
              >
                {item.name}
                <small className="goal-event">
                  {item.goal_type === "pageview"
                    ? `Pageview: ${item.pathname}`
                    : item.goal_type === "revenue"
                      ? `Revenue event: ${item.event_name}`
                      : item.event_name}
                </small>
                {Object.keys(item.property_filters ?? {}).length > 0 && (
                  <small className="goal-event">
                    {Object.entries(item.property_filters)
                      .map(([key, value]) => `${key}=${String(value)}`)
                      .join(" · ")}
                  </small>
                )}
                {item.revenue.map((revenue) => (
                  <small className="goal-event" key={revenue.currency}>
                    {formatRevenue(revenue.amount, revenue.currency)}
                  </small>
                ))}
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

type SiteOverviewRow = {
  site: DashboardSite;
  summary: AnalyticsSummary | null;
  error: string | null;
};

function AllSitesOverview({
  sites,
  apiBaseUrl,
  from,
  to,
}: {
  sites: DashboardSite[];
  apiBaseUrl?: string;
  from: string;
  to: string;
}) {
  const [rows, setRows] = useState<SiteOverviewRow[]>([]);
  const [loading, setLoading] = useState(false);

  useEffect(() => {
    const controller = new AbortController();
    setRows([]);
    setLoading(true);
    void Promise.all(
      sites.map(async (site): Promise<SiteOverviewRow> => {
        const base = (
          site.apiBaseUrl ??
          apiBaseUrl ??
          import.meta.env.VITE_ASTER_API_BASE_URL ??
          ""
        ).replace(/\/+$/, "");
        if (!base) {
          return {
            site,
            summary: null,
            error: "Missing API URL",
          };
        }
        try {
          const params = new URLSearchParams({ from, to });
          const response = await apiFetch(`${base}/api/v1/analytics/summary?${params.toString()}`, {
            headers: {
              "X-Aster-Project-Id": site.id,
              ...(site.analyticsKey ? { Authorization: `Bearer ${site.analyticsKey}` } : {}),
            },
            signal: controller.signal,
          });
          const body = (await response.json()) as AnalyticsSummary | { error?: string };
          if (!response.ok) {
            throw new Error("error" in body && body.error ? body.error : `HTTP ${response.status}`);
          }
          return { site, summary: body as AnalyticsSummary, error: null };
        } catch (cause) {
          if (cause instanceof DOMException && cause.name === "AbortError") {
            return { site, summary: null, error: null };
          }
          return {
            site,
            summary: null,
            error: cause instanceof Error ? cause.message : "Analytics API unavailable",
          };
        }
      }),
    )
      .then((result) => {
        if (!controller.signal.aborted) setRows(result);
      })
      .finally(() => {
        if (!controller.signal.aborted) setLoading(false);
      });

    return () => controller.abort();
  }, [sites, apiBaseUrl, from, to]);

  const available = rows.filter(
    (row): row is SiteOverviewRow & { summary: AnalyticsSummary } => row.summary !== null,
  );
  const totals = available.reduce(
    (total, row) => ({
      pageviews: total.pageviews + row.summary.pageviews,
      visitors: total.visitors + row.summary.visitors,
      sessions: total.sessions + row.summary.sessions,
      events: total.events + row.summary.events,
    }),
    { pageviews: 0, visitors: 0, sessions: 0, events: 0 },
  );

  return (
    <section className="analytics-card site-overview-card">
      <div className="card-heading">
        <h3>All websites</h3>
        <span>
          {from} – {to}
        </span>
      </div>
      {available.length > 0 && (
        <div className="metric-grid">
          <article className="metric-card">
            <p className="panel-label">Pageviews</p>
            <strong>{formatCount(totals.pageviews)}</strong>
            <span>Across {available.length} websites</span>
          </article>
          <article className="metric-card">
            <p className="panel-label">Site visitors</p>
            <strong>{formatCount(totals.visitors)}</strong>
            <span>Summed per site, not cross-site deduplicated</span>
          </article>
          <article className="metric-card">
            <p className="panel-label">Sessions</p>
            <strong>{formatCount(totals.sessions)}</strong>
            <span>Across {available.length} websites</span>
          </article>
          <article className="metric-card">
            <p className="panel-label">Events</p>
            <strong>{formatCount(totals.events)}</strong>
            <span>Across {available.length} websites</span>
          </article>
        </div>
      )}
      {loading && rows.length === 0 ? (
        <p className="empty-state">Loading website summaries…</p>
      ) : (
        <ol className="top-list">
          {rows.map((row, index) => (
            <li key={row.site.id}>
              <span className="rank">{index + 1}</span>
              <span className="top-value" title={row.site.name}>
                {row.site.name}
                {row.summary ? (
                  <small className="goal-event">
                    {formatCount(row.summary.visitors)} visitors ·{" "}
                    {formatCount(row.summary.sessions)} sessions ·{" "}
                    {formatRate(row.summary.bounce_rate)} bounce ·{" "}
                    {formatDuration(row.summary.visit_duration)} avg. duration
                  </small>
                ) : (
                  <small className="goal-event">{row.error ?? "Loading…"}</small>
                )}
              </span>
              <span className="top-count">
                {row.summary ? `${formatCount(row.summary.pageviews)} pageviews` : "Unavailable"}
              </span>
            </li>
          ))}
        </ol>
      )}
    </section>
  );
}

type OrganizationMember = {
  user_id: string;
  email: string;
  display_name: string | null;
  role: "owner" | "admin" | "editor" | "viewer";
};

type OrganizationInvitation = {
  id: string;
  email: string;
  role: "admin" | "editor" | "viewer";
  expires_at: string;
};

function OrganizationAccessPanel({
  apiBase,
  organizationId,
  role,
}: {
  apiBase: string;
  organizationId: string;
  role: "owner" | "admin";
}) {
  const [members, setMembers] = useState<OrganizationMember[]>([]);
  const [invitations, setInvitations] = useState<OrganizationInvitation[]>([]);
  const [email, setEmail] = useState("");
  const [projectName, setProjectName] = useState("");
  const [inviteRole, setInviteRole] = useState<"admin" | "editor" | "viewer">("editor");
  const [loading, setLoading] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [message, setMessage] = useState<string | null>(null);

  const load = useCallback(async () => {
    const [memberResponse, invitationResponse] = await Promise.all([
      apiFetch(`${apiBase}/api/v1/organizations/${organizationId}/members`),
      apiFetch(`${apiBase}/api/v1/organizations/${organizationId}/invitations`),
    ]);
    if (!memberResponse.ok || !invitationResponse.ok) {
      throw new Error("Unable to load organization access settings");
    }
    setMembers((await memberResponse.json()) as OrganizationMember[]);
    setInvitations((await invitationResponse.json()) as OrganizationInvitation[]);
  }, [apiBase, organizationId]);

  useEffect(() => {
    void load().catch((cause: unknown) => {
      setError(cause instanceof Error ? cause.message : "Unable to load members");
    });
  }, [load]);

  async function perform(
    path: string,
    init: RequestInit,
    successMessage: string,
  ): Promise<boolean> {
    setLoading(true);
    setError(null);
    setMessage(null);
    try {
      const response = await apiFetch(`${apiBase}${path}`, init);
      if (!response.ok) {
        const body = (await response.json().catch(() => ({}))) as { error?: string };
        throw new Error(body.error ?? `Organization API returned HTTP ${response.status}`);
      }
      setMessage(successMessage);
      await load();
      if (path.endsWith("/transfer-ownership")) {
        globalThis.location.assign(globalThis.location.pathname);
      }
      return true;
    } catch (cause) {
      setError(cause instanceof Error ? cause.message : "Organization update failed");
      return false;
    } finally {
      setLoading(false);
    }
  }

  return (
    <section className="analytics-card">
      <div className="card-heading">
        <h3>Organization access</h3>
        <span>Members, invitations and roles</span>
      </div>
      <form
        className="filter-fields"
        onSubmit={(event) => {
          event.preventDefault();
          void perform(
            `/api/v1/organizations/${organizationId}/invitations`,
            {
              method: "POST",
              headers: { "Content-Type": "application/json" },
              body: JSON.stringify({ email: email.trim(), role: inviteRole }),
            },
            "Invitation sent",
          ).then((sent) => {
            if (sent) setEmail("");
          });
        }}
      >
        <label>
          Invite by email
          <input
            type="email"
            required
            maxLength={320}
            value={email}
            onChange={(event) => setEmail(event.target.value)}
            placeholder="person@example.com"
          />
        </label>
        <label>
          Role
          <select
            value={inviteRole}
            onChange={(event) => setInviteRole(event.target.value as typeof inviteRole)}
          >
            {role === "owner" && <option value="admin">Admin</option>}
            <option value="editor">Editor</option>
            <option value="viewer">Viewer</option>
          </select>
        </label>
        <button type="submit" disabled={loading || !email.trim()}>
          Send invitation
        </button>
      </form>
      <form
        className="filter-fields"
        onSubmit={(event) => {
          event.preventDefault();
          void perform(
            `/api/v1/organizations/${organizationId}/projects`,
            {
              method: "POST",
              headers: { "Content-Type": "application/json" },
              body: JSON.stringify({ name: projectName.trim(), platform: "web", timezone: "UTC" }),
            },
            "Project created",
          ).then((created) => {
            if (created) globalThis.location.assign(globalThis.location.pathname);
          });
        }}
      >
        <label>
          New project
          <input
            value={projectName}
            required
            maxLength={120}
            onChange={(event) => setProjectName(event.target.value)}
            placeholder="example.com"
          />
        </label>
        <button type="submit" disabled={loading || !projectName.trim()}>
          Create project
        </button>
      </form>
      {error && (
        <p className="analytics-error" role="alert">
          {error}
        </p>
      )}
      {message && (
        <p className="empty-state" role="status">
          {message}
        </p>
      )}
      <h4>Members</h4>
      <ol className="top-list">
        {members.map((member) => (
          <li key={member.user_id}>
            <span className="top-value">
              {member.display_name || member.email}
              <small className="goal-event">{member.email}</small>
            </span>
            {member.role === "owner" ? (
              <span className="top-count">Owner</span>
            ) : (
              <div className="filter-fields">
                <select
                  aria-label={`Role for ${member.email}`}
                  value={member.role}
                  disabled={loading || (role === "admin" && member.role === "admin")}
                  onChange={(event) =>
                    void perform(
                      `/api/v1/organizations/${organizationId}/members/${member.user_id}`,
                      {
                        method: "PATCH",
                        headers: { "Content-Type": "application/json" },
                        body: JSON.stringify({ role: event.target.value }),
                      },
                      "Member role updated",
                    )
                  }
                >
                  {role === "owner" && <option value="admin">Admin</option>}
                  <option value="editor">Editor</option>
                  <option value="viewer">Viewer</option>
                </select>
                {!(role === "admin" && member.role === "admin") && (
                  <button
                    type="button"
                    disabled={loading}
                    onClick={() =>
                      void perform(
                        `/api/v1/organizations/${organizationId}/members/${member.user_id}`,
                        { method: "DELETE" },
                        "Member removed",
                      )
                    }
                  >
                    Remove
                  </button>
                )}
                {role === "owner" && (
                  <button
                    type="button"
                    disabled={loading}
                    onClick={() =>
                      void perform(
                        `/api/v1/organizations/${organizationId}/transfer-ownership`,
                        {
                          method: "POST",
                          headers: { "Content-Type": "application/json" },
                          body: JSON.stringify({ new_owner_id: member.user_id }),
                        },
                        "Ownership transferred",
                      )
                    }
                  >
                    Transfer ownership
                  </button>
                )}
              </div>
            )}
          </li>
        ))}
      </ol>
      <h4>Pending invitations</h4>
      <ol className="top-list">
        {invitations.map((invitation) => (
          <li key={invitation.id}>
            <span className="top-value">
              {invitation.email}
              <small className="goal-event">
                {invitation.role} · expires {new Date(invitation.expires_at).toLocaleDateString()}
              </small>
            </span>
            {!(role === "admin" && invitation.role === "admin") && (
              <button
                type="button"
                disabled={loading}
                onClick={() =>
                  void perform(
                    `/api/v1/organizations/${organizationId}/invitations/${invitation.id}`,
                    { method: "DELETE" },
                    "Invitation revoked",
                  )
                }
              >
                Revoke
              </button>
            )}
          </li>
        ))}
        {invitations.length === 0 && (
          <li>
            <span className="empty-state">No pending invitations.</span>
          </li>
        )}
      </ol>
    </section>
  );
}

function OrganizationOnboarding({
  apiBase,
  onCreated,
}: {
  apiBase: string;
  onCreated: () => void;
}) {
  const [organizationName, setOrganizationName] = useState("");
  const [organizationSlug, setOrganizationSlug] = useState("");
  const [projectName, setProjectName] = useState("");
  const [createdOrganizationId, setCreatedOrganizationId] = useState<string | null>(null);
  const [loading, setLoading] = useState(false);
  const [error, setError] = useState<string | null>(null);

  async function submit(event: FormEvent) {
    event.preventDefault();
    setLoading(true);
    setError(null);
    try {
      let organizationId = createdOrganizationId;
      if (!organizationId) {
        const organizationResponse = await apiFetch(`${apiBase}/api/v1/organizations`, {
          method: "POST",
          headers: { "Content-Type": "application/json" },
          body: JSON.stringify({ name: organizationName.trim(), slug: organizationSlug.trim() }),
        });
        const organization = (await organizationResponse.json()) as { id?: string; error?: string };
        if (!organizationResponse.ok || !organization.id) {
          throw new Error(organization.error ?? "Unable to create organization");
        }
        organizationId = organization.id;
        setCreatedOrganizationId(organizationId);
      }
      const projectResponse = await apiFetch(
        `${apiBase}/api/v1/organizations/${organizationId}/projects`,
        {
          method: "POST",
          headers: { "Content-Type": "application/json" },
          body: JSON.stringify({ name: projectName.trim(), platform: "web", timezone: "UTC" }),
        },
      );
      const project = (await projectResponse.json()) as { error?: string };
      if (!projectResponse.ok) {
        throw new Error(project.error ?? "Organization created, but project creation failed");
      }
      onCreated();
    } catch (cause) {
      setError(cause instanceof Error ? cause.message : "Unable to create your organization");
    } finally {
      setLoading(false);
    }
  }

  return (
    <section className="analytics-card">
      <div className="card-heading">
        <h3>Create your Aster workspace</h3>
        <span>Your account is signed in, but no project is available yet.</span>
      </div>
      <form className="filter-fields" onSubmit={(event) => void submit(event)}>
        <label>
          Organization name
          <input
            value={organizationName}
            required
            maxLength={120}
            onChange={(event) => {
              const value = event.target.value;
              setOrganizationName(value);
              setOrganizationSlug(
                value
                  .toLowerCase()
                  .trim()
                  .replace(/[^a-z0-9]+/g, "-")
                  .replace(/^-|-$/g, "")
                  .slice(0, 63),
              );
            }}
          />
        </label>
        <label>
          Organization slug
          <input
            value={organizationSlug}
            required
            maxLength={63}
            onChange={(event) => setOrganizationSlug(event.target.value)}
          />
        </label>
        <label>
          First project name
          <input
            value={projectName}
            required
            maxLength={120}
            onChange={(event) => setProjectName(event.target.value)}
          />
        </label>
        <button
          type="submit"
          disabled={
            loading || !organizationName.trim() || !organizationSlug.trim() || !projectName.trim()
          }
        >
          {loading ? "Creating…" : "Create organization and project"}
        </button>
      </form>
      {error && (
        <p className="analytics-error" role="alert">
          {error}
        </p>
      )}
    </section>
  );
}

type OrganizationAuditEvent = {
  id: string;
  organization_id: string;
  actor_user_id: string | null;
  action: string;
  target_user_id: string | null;
  actor_email: string | null;
  target_email: string | null;
  metadata: Record<string, unknown>;
  created_at: string;
};

function OrganizationAuditLog({
  apiBase,
  organizationId,
}: {
  apiBase: string;
  organizationId: string;
}) {
  const [events, setEvents] = useState<OrganizationAuditEvent[]>([]);
  const [offset, setOffset] = useState(0);
  const [actionFilter, setActionFilter] = useState("");
  const [actorFilter, setActorFilter] = useState("");
  const [fromDate, setFromDate] = useState("");
  const [toDate, setToDate] = useState("");
  const [hasMore, setHasMore] = useState(true);
  const [loading, setLoading] = useState(false);
  const [exporting, setExporting] = useState(false);
  const [error, setError] = useState<string | null>(null);

  const exportCsv = useCallback(async () => {
    setExporting(true);
    setError(null);
    try {
      const params = new URLSearchParams({ limit: "100", offset: "0", format: "csv" });
      if (actionFilter.trim()) params.set("action", actionFilter.trim());
      if (actorFilter.trim()) params.set("actor", actorFilter.trim());
      if (fromDate) params.set("from", `${fromDate}T00:00:00Z`);
      if (toDate) params.set("to", `${toDate}T23:59:59.999Z`);
      const response = await apiFetch(
        `${apiBase}/api/v1/organizations/${organizationId}/audit-log?${params.toString()}`,
      );
      if (!response.ok) throw new Error(`Audit export returned HTTP ${response.status}`);
      const objectUrl = URL.createObjectURL(await response.blob());
      const link = document.createElement("a");
      link.href = objectUrl;
      link.download = "aster-audit-log.csv";
      document.body.append(link);
      link.click();
      link.remove();
      window.setTimeout(() => URL.revokeObjectURL(objectUrl), 1000);
    } catch (cause) {
      setError(cause instanceof Error ? cause.message : "Unable to export audit history");
    } finally {
      setExporting(false);
    }
  }, [apiBase, organizationId, actionFilter, actorFilter, fromDate, toDate]);

  const load = useCallback(async (nextOffset: number, replace: boolean) => {
    setLoading(true);
    setError(null);
    try {
      const params = new URLSearchParams({ limit: "50", offset: String(nextOffset) });
      if (actionFilter.trim()) params.set("action", actionFilter.trim());
      if (actorFilter.trim()) params.set("actor", actorFilter.trim());
      if (fromDate) params.set("from", `${fromDate}T00:00:00Z`);
      if (toDate) params.set("to", `${toDate}T23:59:59.999Z`);
      const response = await apiFetch(
        `${apiBase}/api/v1/organizations/${organizationId}/audit-log?${params.toString()}`,
      );
      const body = (await response.json().catch(() => [])) as
        | OrganizationAuditEvent[]
        | { error?: string };
      if (!response.ok) {
        throw new Error(
          !Array.isArray(body) && body.error
            ? body.error
            : `Audit history returned HTTP ${response.status}`,
        );
      }
      const page = body as OrganizationAuditEvent[];
      setEvents((current) => (replace ? page : [...current, ...page]));
      setOffset(nextOffset + page.length);
      setHasMore(page.length === 50);
    } catch (cause) {
      setError(cause instanceof Error ? cause.message : "Unable to load audit history");
    } finally {
      setLoading(false);
    }
  }, [apiBase, organizationId, actionFilter, actorFilter, fromDate, toDate]);

  useEffect(() => {
    setEvents([]);
    setOffset(0);
    setHasMore(true);
    void load(0, true);
  }, [load]);

  return (
    <section className="analytics-card organization-audit-log">
      <div className="card-heading">
        <h3>Organization activity</h3>
        <span>Administrative audit history</span>
        <button type="button" className="load-more-button" disabled={exporting} onClick={() => void exportCsv()}>
          {exporting ? "Exporting…" : "Export latest 100 (CSV)"}
        </button>
      </div>
      <label className="filter-field">
        Filter actions
        <input
          type="search"
          value={actionFilter}
          maxLength={100}
          placeholder="e.g. invitation, member.role_changed"
          onChange={(event) => setActionFilter(event.target.value)}
        />
      </label>
      <div className="audit-filter-grid">
        <label className="filter-field">
          Actor email
          <input
            type="search"
            value={actorFilter}
            maxLength={320}
            placeholder="Filter by actor email"
            onChange={(event) => setActorFilter(event.target.value)}
          />
        </label>
        <label className="filter-field">
          From
          <input type="date" value={fromDate} onChange={(event) => setFromDate(event.target.value)} />
        </label>
        <label className="filter-field">
          To
          <input type="date" value={toDate} min={fromDate || undefined} onChange={(event) => setToDate(event.target.value)} />
        </label>
      </div>
      {error && <p className="analytics-error" role="alert">{error}</p>}
      {events.length > 0 ? (
        <ol className="top-list">
          {events.map((event) => (
            <li key={event.id}>
              <span className="top-value">
                {event.action.replaceAll("_", " ")}
                <small className="goal-event">
                  {event.actor_email ?? (event.actor_user_id ? `User ${event.actor_user_id}` : "System or deleted user")}
                  {event.target_email ? ` · ${event.target_email}` : event.target_user_id ? ` · User ${event.target_user_id}` : ""}
                </small>
              </span>
              <time className="top-count" dateTime={event.created_at}>
                {new Date(event.created_at).toLocaleString()}
              </time>
            </li>
          ))}
        </ol>
      ) : (
        !loading && !error && <p className="empty-state">No organization activity recorded yet.</p>
      )}
      {hasMore && (
        <button
          className="load-more-button"
          type="button"
          disabled={loading}
          onClick={() => void load(offset, false)}
        >
          {loading ? "Loading…" : events.length ? "Load older activity" : "Load activity"}
        </button>
      )}
    </section>
  );
}



type ProjectAlertSettings = {
  project_id: string;
  spike_enabled: boolean;
  spike_threshold: number;
  drop_enabled: boolean;
  drop_threshold: number;
  webhook_url: string | null;
  weekly_report_enabled: boolean;
  monthly_report_enabled: boolean;
  email_recipients: string[];
  weekly_email_report_enabled: boolean;
  monthly_email_report_enabled: boolean;
};

function ProjectReportSettings({ apiBase, projectId }: { apiBase: string; projectId: string }) {
  const [settings, setSettings] = useState<ProjectAlertSettings | null>(null);
  const [webhookUrl, setWebhookUrl] = useState("");
  const [recipients, setRecipients] = useState("");
  const [loading, setLoading] = useState(true);
  const [saving, setSaving] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [message, setMessage] = useState<string | null>(null);

  const load = useCallback(async () => {
    setLoading(true);
    setError(null);
    try {
      const response = await apiFetch(apiBase + "/api/v1/admin/projects/" + projectId + "/alerts", {
        headers: { "X-Aster-Project-Id": projectId },
      });
      const body = (await response.json()) as ProjectAlertSettings | { error?: string };
      if (!response.ok || !("spike_enabled" in body)) {
        throw new Error("error" in body && body.error ? body.error : "HTTP " + response.status);
      }
      setSettings(body);
      setWebhookUrl(body.webhook_url ?? "");
      setRecipients(body.email_recipients.join("\n"));
    } catch (cause) {
      setError(cause instanceof Error ? cause.message : "Unable to load report settings");
    } finally {
      setLoading(false);
    }
  }, [apiBase, projectId]);

  useEffect(() => { void load(); }, [load]);

  async function save() {
    if (!settings) return;
    setSaving(true);
    setError(null);
    setMessage(null);
    try {
      const response = await apiFetch(apiBase + "/api/v1/admin/projects/" + projectId + "/alerts", {
        method: "PUT",
        headers: {
          "Content-Type": "application/json",
          "X-Aster-Project-Id": projectId,
        },
        body: JSON.stringify({
          spike_enabled: settings.spike_enabled,
          spike_threshold: settings.spike_threshold,
          drop_enabled: settings.drop_enabled,
          drop_threshold: settings.drop_threshold,
          webhook_url: webhookUrl.trim(),
          weekly_report_enabled: settings.weekly_report_enabled,
          monthly_report_enabled: settings.monthly_report_enabled,
          email_recipients: recipients.split(/[\n,;]+/).map((value) => value.trim()).filter(Boolean),
          weekly_email_report_enabled: settings.weekly_email_report_enabled,
          monthly_email_report_enabled: settings.monthly_email_report_enabled,
        }),
      });
      const body = (await response.json()) as ProjectAlertSettings | { error?: string };
      if (!response.ok || !("spike_enabled" in body)) {
        throw new Error("error" in body && body.error ? body.error : "HTTP " + response.status);
      }
      setSettings(body);
      setWebhookUrl(body.webhook_url ?? "");
      setRecipients(body.email_recipients.join("\n"));
      setMessage("Report and alert settings saved.");
    } catch (cause) {
      setError(cause instanceof Error ? cause.message : "Unable to save report settings");
    } finally {
      setSaving(false);
    }
  }

  if (loading) {
    return <section className="analytics-card"><p className="empty-state">Loading notification settings…</p></section>;
  }

  return (
    <section className="analytics-card" aria-label="Traffic alerts and scheduled reports">
      <div className="card-heading">
        <h3>Traffic alerts and scheduled reports</h3>
        <span>Configure Slack alerts and weekly or monthly email summaries.</span>
      </div>
      {error && <p className="analytics-error" role="alert">{error}</p>}
      {message && <p role="status">{message}</p>}
      {settings && (
        <>
          <div className="filter-fields">
            <label>
              <span><input type="checkbox" checked={settings.spike_enabled} onChange={(event) => setSettings({ ...settings, spike_enabled: event.target.checked })} /> Traffic spike alert</span>
              <input aria-label="Traffic spike threshold" type="number" min={1} max={1000000} value={settings.spike_threshold} onChange={(event) => setSettings({ ...settings, spike_threshold: Number(event.target.value) })} />
            </label>
            <label>
              <span><input type="checkbox" checked={settings.drop_enabled} onChange={(event) => setSettings({ ...settings, drop_enabled: event.target.checked })} /> Traffic drop alert</span>
              <input aria-label="Traffic drop threshold" type="number" min={0} max={1000000} value={settings.drop_threshold} onChange={(event) => setSettings({ ...settings, drop_threshold: Number(event.target.value) })} />
            </label>
            <label>
              Slack incoming webhook
              <input value={webhookUrl} onChange={(event) => setWebhookUrl(event.target.value)} placeholder="https://hooks.slack.com/services/…" />
            </label>
          </div>
          <div className="filter-fields">
            <label><span><input type="checkbox" checked={settings.weekly_report_enabled} onChange={(event) => setSettings({ ...settings, weekly_report_enabled: event.target.checked })} /> Weekly Slack report</span></label>
            <label><span><input type="checkbox" checked={settings.monthly_report_enabled} onChange={(event) => setSettings({ ...settings, monthly_report_enabled: event.target.checked })} /> Monthly Slack report</span></label>
          </div>
          <div className="filter-fields">
            <label>
              Email recipients (one address per line)
              <textarea rows={3} value={recipients} onChange={(event) => setRecipients(event.target.value)} placeholder="analytics@example.com" />
            </label>
            <label><span><input type="checkbox" checked={settings.weekly_email_report_enabled} onChange={(event) => setSettings({ ...settings, weekly_email_report_enabled: event.target.checked })} /> Weekly email report</span></label>
            <label><span><input type="checkbox" checked={settings.monthly_email_report_enabled} onChange={(event) => setSettings({ ...settings, monthly_email_report_enabled: event.target.checked })} /> Monthly email report</span></label>
          </div>
          <p className="empty-state">Email delivery requires ASTER_EMAIL_API_KEY and ASTER_EMAIL_FROM on the API service. Reports are sent after 09:00 UTC on Mondays and the first day of each month.</p>
          <button className="load-more-button" type="button" disabled={saving} onClick={() => void save()}>
            {saving ? "Saving…" : "Save notification settings"}
          </button>
        </>
      )}
    </section>
  );
}

type BrowserSession = {
  id: string;
  created_at: string;
  last_seen_at: string | null;
  expires_at: string;
  current: boolean;
};

type UserSecurityEvent = {
  id: string;
  action: string;
  metadata: Record<string, unknown>;
  created_at: string;
};

function BrowserSessionManager({ apiBase }: { apiBase: string }) {
  const [sessions, setSessions] = useState<BrowserSession[]>([]);
  const [securityEvents, setSecurityEvents] = useState<UserSecurityEvent[]>([]);
  const [eventsLoading, setEventsLoading] = useState(true);
  const [loading, setLoading] = useState(true);
  const [actionId, setActionId] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [message, setMessage] = useState<string | null>(null);

  const load = useCallback(async () => {
    setLoading(true);
    setError(null);
    try {
      const response = await apiFetch(`${apiBase}/api/v1/auth/sessions`);
      const body = (await response.json().catch(() => [])) as BrowserSession[] | { error?: string };
      if (!response.ok || !Array.isArray(body)) {
        throw new Error(!Array.isArray(body) && body.error ? body.error : `Session list returned HTTP ${response.status}`);
      }
      setSessions(body);
    } catch (cause) {
      setError(cause instanceof Error ? cause.message : "Unable to load browser sessions");
    } finally {
      setLoading(false);
    }
  }, [apiBase]);

  useEffect(() => { void load(); }, [load]);

  const loadSecurityEvents = useCallback(async () => {
    setEventsLoading(true);
    try {
      const response = await apiFetch(`${apiBase}/api/v1/auth/security-events?limit=50`);
      const body = (await response.json().catch(() => [])) as UserSecurityEvent[] | { error?: string };
      if (!response.ok || !Array.isArray(body)) {
        throw new Error(!Array.isArray(body) && body.error ? body.error : `Security history returned HTTP ${response.status}`);
      }
      setSecurityEvents(body);
    } catch (cause) {
      setError(cause instanceof Error ? cause.message : "Unable to load security history");
    } finally {
      setEventsLoading(false);
    }
  }, [apiBase]);

  useEffect(() => { void loadSecurityEvents(); }, [loadSecurityEvents]);

  async function revoke(session: BrowserSession) {
    if (session.current) return;
    setActionId(session.id);
    setError(null);
    setMessage(null);
    try {
      const response = await apiFetch(`${apiBase}/api/v1/auth/sessions/${session.id}`, { method: "DELETE" });
      if (!response.ok) throw new Error(`Session revocation returned HTTP ${response.status}`);
      setSessions((current) => current.filter((item) => item.id !== session.id));
      await loadSecurityEvents();
      setMessage("Session revoked.");
    } catch (cause) {
      setError(cause instanceof Error ? cause.message : "Unable to revoke session");
    } finally {
      setActionId(null);
    }
  }

  return (
    <section className="analytics-card" aria-label="Browser sessions and security history">
      <div className="card-heading">
        <h3>Signed-in sessions</h3>
        <span>Review browsers that can access your Aster account.</span>
      </div>
      {error && <p className="analytics-error" role="alert">{error}</p>}
      {message && <p role="status">{message}</p>}
      {loading ? <p className="empty-state">Loading sessions…</p> : (
        <ul className="top-list">
          {sessions.map((session) => (
            <li key={session.id}>
              <span className="top-value">
                {session.current ? "This browser" : "Other browser"}
                <small className="goal-event">
                  Created {new Date(session.created_at).toLocaleString()}
                  {session.last_seen_at ? ` · Last active ${new Date(session.last_seen_at).toLocaleString()}` : ""}
                  { ` · Expires ${new Date(session.expires_at).toLocaleString()}` }
                </small>
              </span>
              {!session.current && (
                <button type="button" disabled={actionId !== null} onClick={() => void revoke(session)}>
                  {actionId === session.id ? "Revoking…" : "Revoke"}
                </button>
              )}
              {session.current && <span className="environment">CURRENT</span>}
            </li>
          ))}
          {sessions.length === 0 && <li><span className="empty-state">No active sessions found.</span></li>}
        </ul>
      )}
      <button className="load-more-button" type="button" disabled={loading} onClick={() => void load()}>
        Refresh sessions
      </button>
      <div className="card-heading" style={{ marginTop: "1.5rem" }}>
        <h3>Recent security activity</h3>
        <span>Sign-ins and session revocations for this account.</span>
      </div>
      {eventsLoading ? <p className="empty-state">Loading security history…</p> : (
        <ul className="top-list">
          {securityEvents.map((event) => (
            <li key={event.id}>
              <span className="top-value">
                {event.action === "session.created" ? "New sign-in" : "Session revoked"}
                <small className="goal-event">{new Date(event.created_at).toLocaleString()}</small>
              </span>
              <span className="environment">{event.action === "session.created" ? "SIGN-IN" : "REVOKED"}</span>
            </li>
          ))}
          {securityEvents.length === 0 && <li><span className="empty-state">No security events recorded.</span></li>}
        </ul>
      )}
      <button className="load-more-button" type="button" disabled={eventsLoading} onClick={() => void loadSecurityEvents()}>
        Refresh security history
      </button>
    </section>
  );
}

export default function Dashboard({
  apiBaseUrl,
  analyticsKey,
  analyticsKeyScope,
  projectId,
  sites,
}: DashboardProps = {}) {
  const [selectedSiteId, setSelectedSiteId] = useState(sites?.[0]?.id ?? projectId ?? "");
  const [sessionSites, setSessionSites] = useState<DashboardSite[]>([]);
  const [sessionAuthenticated, setSessionAuthenticated] = useState(false);
  const [showSessions, setShowSessions] = useState(false);
  const [showReportSettings, setShowReportSettings] = useState(false);
  const rootApiBase = (apiBaseUrl ?? import.meta.env.VITE_ASTER_API_BASE_URL ?? "").replace(
    /\/+$/,
    "",
  );
  const [health, setHealth] = useState<Health | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [analytics, setAnalytics] = useState<AnalyticsData | null>(null);
  const [realtime, setRealtime] = useState<RealtimeData | null>(null);
  const [realtimeError, setRealtimeError] = useState<string | null>(null);
  const [selectedProperty, setSelectedProperty] = useState("");
  const [annotationDate, setAnnotationDate] = useState(new Date().toISOString().slice(0, 10));
  const [annotationLabel, setAnnotationLabel] = useState("");
  const [annotationError, setAnnotationError] = useState<string | null>(null);
  const [annotationLoading, setAnnotationLoading] = useState(false);
  const [shareLoading, setShareLoading] = useState(false);
  const [shareName, setShareName] = useState("Shared dashboard");
  const [shareExpiryDays, setShareExpiryDays] = useState(30);
  const [shareUrl, setShareUrl] = useState<string | null>(null);
  const [shareMessage, setShareMessage] = useState<string | null>(null);
  const [shareError, setShareError] = useState<string | null>(null);
  const [shareLinks, setShareLinks] = useState<ShareLink[]>([]);
  const [shareLinksError, setShareLinksError] = useState<string | null>(null);
  const [shareLinkActionId, setShareLinkActionId] = useState<string | null>(null);
  const [journeyStart, setJourneyStart] = useState("/pricing");
  const [journeyDirection, setJourneyDirection] = useState<"forward" | "backward">("forward");
  const [journeyDepth, setJourneyDepth] = useState(1);
  const [journeyResults, setJourneyResults] = useState<JourneyMetric[]>([]);
  const [journeyError, setJourneyError] = useState<string | null>(null);
  const [journeyLoading, setJourneyLoading] = useState(false);
  const [funnelStepsInput, setFunnelStepsInput] = useState("pageview,signup");
  const [funnelMode, setFunnelMode] = useState<"sequential" | "flexible" | "strict">("sequential");
  const [selectedFunnelGoalId, setSelectedFunnelGoalId] = useState("");
  const [funnelResults, setFunnelResults] = useState<FunnelStepMetric[]>([]);
  const [funnelComparisonResults, setFunnelComparisonResults] = useState<FunnelStepMetric[]>([]);
  const [funnelError, setFunnelError] = useState<string | null>(null);
  const [funnelLoading, setFunnelLoading] = useState(false);
  const [propertyValues, setPropertyValues] = useState<PropertyMetric[]>([]);
  const [propertyValuesError, setPropertyValuesError] = useState<string | null>(null);
  const [analyticsError, setAnalyticsError] = useState<string | null>(null);
  const [analyticsLoading, setAnalyticsLoading] = useState(false);
  const [rawExportLoading, setRawExportLoading] = useState(false);
  const [rawExportError, setRawExportError] = useState<string | null>(null);
  const [rangeDays, setRangeDays] = useState(30);
  const [comparisonMode, setComparisonMode] = useState<"previous-period" | "previous-year">(
    "previous-period",
  );
  const [chartGranularity, setChartGranularity] = useState<"day" | "hour">("day");
  const [projectTimezone, setProjectTimezone] = useState("UTC");
  const [filters, setFilters] = useState<AnalyticsFilters>(EMPTY_FILTERS);
  const [draftFilters, setDraftFilters] = useState<AnalyticsFilters>(EMPTY_FILTERS);
  const [savedSegments, setSavedSegments] = useState<SavedSegment[]>([]);
  const [selectedSegmentId, setSelectedSegmentId] = useState("");
  const [segmentName, setSegmentName] = useState("");
  const [segmentLoading, setSegmentLoading] = useState(false);
  const [segmentError, setSegmentError] = useState<string | null>(null);
  const [savedFunnels, setSavedFunnels] = useState<SavedFunnel[]>([]);
  const [selectedSavedFunnelId, setSelectedSavedFunnelId] = useState("");
  const [savedFunnelName, setSavedFunnelName] = useState("");
  const [savedFunnelLoading, setSavedFunnelLoading] = useState(false);
  const [savedFunnelError, setSavedFunnelError] = useState<string | null>(null);
  const [goalDefinitions, setGoalDefinitions] = useState<GoalDefinition[]>([]);
  const [goalRevision, setGoalRevision] = useState(0);
  const [selectedGoalId, setSelectedGoalId] = useState("");
  const [goalName, setGoalName] = useState("");
  const [goalType, setGoalType] = useState<"event" | "pageview" | "revenue">("event");
  const [goalEventName, setGoalEventName] = useState("");
  const [goalPathname, setGoalPathname] = useState("");
  const [goalRevenueProperty, setGoalRevenueProperty] = useState("");
  const [goalCurrencyProperty, setGoalCurrencyProperty] = useState("");
  const [goalPropertyFilters, setGoalPropertyFilters] = useState("{}");
  const [goalManagementLoading, setGoalManagementLoading] = useState(false);
  const [goalManagementError, setGoalManagementError] = useState<string | null>(null);
  const [customRange, setCustomRange] = useState<{ from: string; to: string } | null>(null);
  const [draftFrom, setDraftFrom] = useState(() => {
    const today = new Date();
    today.setUTCDate(today.getUTCDate() - 29);
    return today.toISOString().slice(0, 10);
  });
  const [draftTo, setDraftTo] = useState(() => new Date().toISOString().slice(0, 10));
  const [rangeError, setRangeError] = useState<string | null>(null);
  const [analyticsDateRange, setAnalyticsDateRange] = useState<{ from: string; to: string } | null>(
    null,
  );
  const [paginationLoading, setPaginationLoading] = useState({
    pages: false,
    referrers: false,
    events: false,
  });
  const [paginationHasMore, setPaginationHasMore] = useState({
    pages: true,
    referrers: true,
    events: true,
  });
  const [paginationError, setPaginationError] = useState<string | null>(null);
  const analyticsRequestId = useRef(0);
  const invitationAttempted = useRef(false);
  const [invitationStatus, setInvitationStatus] = useState<string | null>(null);
  const searchParams = new URLSearchParams(globalThis.location?.search || "");
  const shareToken = searchParams.get("share");
  const shareSiteId = searchParams.get("site");
  const isSharedView = Boolean(shareToken);
  const invitationId = searchParams.get("invitation_id");
  const invitationToken = searchParams.get("invitation_token");
  const availableSites = sites?.length ? sites : sessionSites;
  const activeSite = isSharedView
    ? availableSites.find((site) => site.id === shareSiteId)
    : (availableSites.find((site) => site.id === selectedSiteId) ??
      availableSites[0] ??
      (projectId ? { id: projectId, name: "Selected project", analyticsKey: "" } : undefined));
  const apiBase = (
    activeSite?.apiBaseUrl ??
    apiBaseUrl ??
    import.meta.env.VITE_ASTER_API_BASE_URL ??
    ""
  ).replace(/\/+$/, "");
  const projectApiKey =
    shareToken ||
    activeSite?.analyticsKey ||
    analyticsKey ||
    import.meta.env.VITE_ASTER_ANALYTICS_READ_KEY ||
    "";
  const hasProjectAccess = Boolean(projectApiKey) || Boolean(activeSite?.id);
  const projectApiKeyScope =
    activeSite?.analyticsKey ? activeSite.analyticsKeyScope ?? "read" : analyticsKeyScope ?? "read";
  const canEditProject =
    (Boolean(projectApiKey) && projectApiKeyScope === "manage") ||
    (activeSite?.role !== undefined && ["owner", "admin", "editor"].includes(activeSite.role));
  const projectRequestHeaders = {
    "X-Aster-Project-Id": activeSite?.id ?? projectId ?? "",
    ...(projectApiKey ? { Authorization: `Bearer ${projectApiKey}` } : {}),
  };

  useEffect(() => {
    if (!availableSites.length) {
      if (projectId) setSelectedSiteId(projectId);
      return;
    }
    if (!availableSites.some((site) => site.id === selectedSiteId)) {
      setSelectedSiteId(availableSites[0].id);
    }
  }, [availableSites, selectedSiteId, projectId]);

  useEffect(() => {
    if (!sites?.length || projectApiKey || !rootApiBase) return;
    const controller = new AbortController();
    void apiFetch(`${rootApiBase}/api/v1/auth/me`, { signal: controller.signal })
      .then((response) => {
        if (response.ok && !controller.signal.aborted) setSessionAuthenticated(true);
      })
      .catch(() => undefined);
    return () => controller.abort();
  }, [sites, projectApiKey, rootApiBase]);

  useEffect(() => {
    if (sites?.length || !rootApiBase) return;
    const controller = new AbortController();
    void apiFetch(`${rootApiBase}/api/v1/auth/me`, { signal: controller.signal })
      .then(async (response) => {
        if (!response.ok) throw new Error("Sign in to load your Aster projects");
        setSessionAuthenticated(true);
        return (await response.json()) as {
          organizations: Array<{
            organization_id: string;
            role: "owner" | "admin" | "editor" | "viewer";
          }>;
        };
      })
      .then(async (identity) => {
        const projects = await Promise.all(
          identity.organizations.map(async (organization) => {
            const response = await apiFetch(
              `${rootApiBase}/api/v1/organizations/${organization.organization_id}/projects`,
              { signal: controller.signal },
            );
            if (!response.ok) return [];
            return (await response.json()) as Array<{
              id: string;
              name: string;
              organization_id: string;
            }>;
          }),
        );
        if (!controller.signal.aborted) {
          setSessionSites(
            projects.flat().map((project) => ({
              id: project.id,
              name: project.name,
              apiBaseUrl: rootApiBase,
              analyticsKey: "",
              organizationId: project.organization_id,
              role: identity.organizations.find(
                (organization) => organization.organization_id === project.organization_id,
              )?.role,
            })),
          );
        }
      })
      .catch((cause: unknown) => {
        if (cause instanceof DOMException && cause.name === "AbortError") return;
        setError(cause instanceof Error ? cause.message : "Unable to load Aster projects");
      });
    return () => controller.abort();
  }, [sites, rootApiBase]);

  useEffect(() => {
    if (!invitationId || !invitationToken || !apiBase || invitationAttempted.current) return;
    invitationAttempted.current = true;
    void apiFetch(`${apiBase}/api/v1/auth/me`)
      .then(async (response) => {
        if (response.status === 401) {
          setInvitationStatus("Sign in to accept this organization invitation.");
          return false;
        }
        if (!response.ok) throw new Error("Unable to verify your Aster session");
        return true;
      })
      .then(async (authenticated) => {
        if (!authenticated) return;
        const response = await apiFetch(`${apiBase}/api/v1/invitations/accept`, {
          method: "POST",
          headers: { "Content-Type": "application/json" },
          body: JSON.stringify({
            invitation_id: invitationId,
            token: invitationToken,
          }),
        });
        if (!response.ok) {
          const body = (await response.json()) as { error?: string };
          throw new Error(body.error ?? `Invitation acceptance failed (HTTP ${response.status})`);
        }
        setInvitationStatus("Invitation accepted. Loading your organization…");
        globalThis.location.assign(globalThis.location.pathname);
      })
      .catch((cause: unknown) => {
        setInvitationStatus(
          cause instanceof Error ? cause.message : "Invitation acceptance failed",
        );
      });
  }, [apiBase, invitationId, invitationToken]);

  useEffect(() => {
    setProjectTimezone("UTC");
    if (!hasProjectAccess) return;
    const controller = new AbortController();
    apiFetch(`${apiBase}/api/v1/analytics/settings`, {
      headers: projectRequestHeaders,
      signal: controller.signal,
    })
      .then(async (response) => {
        if (!response.ok) throw new Error("Analytics settings API unavailable");
        return (await response.json()) as { timezone: string };
      })
      .then((settings) => setProjectTimezone(settings.timezone || "UTC"))
      .catch((cause: unknown) => {
        if (cause instanceof DOMException && cause.name === "AbortError") return;
        setProjectTimezone("UTC");
      });
    return () => controller.abort();
  }, [apiBase, projectApiKey]);

  useEffect(() => {
    const to = dateInTimezone(new Date(), projectTimezone);
    const from = new Date(`${to}T00:00:00Z`);
    from.setUTCDate(from.getUTCDate() - 29);
    setDraftFrom(from.toISOString().slice(0, 10));
    setDraftTo(to);
  }, [projectTimezone]);

  useEffect(() => {
    const controller = new AbortController();
    apiFetch(`${apiBase}/health`, { signal: controller.signal })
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
    if (!hasProjectAccess) {
      setRealtime(null);
      setRealtimeError(null);
      return;
    }

    const controller = new AbortController();
    let inFlight = false;
    const refresh = async () => {
      if (inFlight) return;
      inFlight = true;
      try {
        const response = await apiFetch(`${apiBase}/api/v1/analytics/realtime`, {
          headers: projectRequestHeaders,
          signal: controller.signal,
        });
        if (!response.ok) {
          throw new Error("Analytics API returned HTTP " + response.status);
        }
        const data = (await response.json()) as RealtimeData;
        setRealtime(data);
        setRealtimeError(null);
      } catch (cause) {
        if (cause instanceof DOMException && cause.name === "AbortError") return;
        setRealtimeError(
          cause instanceof Error ? cause.message : "Real-time analytics unavailable",
        );
      } finally {
        inFlight = false;
      }
    };

    void refresh();
    const interval = window.setInterval(() => void refresh(), 10_000);
    return () => {
      controller.abort();
      window.clearInterval(interval);
    };
  }, [apiBase, projectApiKey]);

  useEffect(() => {
    ++analyticsRequestId.current;
    if (!hasProjectAccess) {
      setAnalytics(null);
      setAnalyticsError(null);
      setAnalyticsLoading(false);
      return;
    }

    const controller = new AbortController();
    const today = dateInTimezone(new Date(), projectTimezone);
    const to = new Date(today + "T00:00:00Z");
    const from = new Date(to);
    const dateRange =
      customRange ??
      (() => {
        from.setUTCDate(from.getUTCDate() - (rangeDays - 1));
        return { from: from.toISOString().slice(0, 10), to: to.toISOString().slice(0, 10) };
      })();
    setAnalyticsDateRange(dateRange);
    setPaginationLoading({ pages: false, referrers: false, events: false });
    setPaginationError(null);
    const activeFilters = Object.fromEntries(
      Object.entries(filters).filter(([, value]) => value.trim() !== ""),
    );
    const queryParams = new URLSearchParams({
      ...dateRange,
      ...activeFilters,
      timezone: projectTimezone,
    });
    const query = `?${queryParams.toString()}`;
    const comparisonRange = comparisonDateRange(dateRange.from, dateRange.to, comparisonMode);
    const previousQuery = new URLSearchParams({
      ...comparisonRange,
      ...activeFilters,
      timezone: projectTimezone,
    }).toString();
    const headers = projectRequestHeaders;
    const getJson = async <T,>(path: string): Promise<T> => {
      const response = await apiFetch(`${apiBase}/api/v1/analytics/${path}`, {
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
      getJson<TimeSeriesPoint[]>(`timeseries${query}&granularity=${chartGranularity}`),
      getJson<TopItem[]>(`top-pages${query}&limit=10`),
      getJson<TopItem[]>(`top-referrers${query}&limit=10`),
      getJson<TopEvent[]>(`top-events${query}&limit=10`),
      getJson<TopEvent[]>(`outbound-links${query}&limit=10`),
      getJson<TopEvent[]>(`file-downloads${query}&limit=10`),
      getJson<TopEvent[]>(`form-submissions${query}&limit=10`),
      getJson<TopEvent[]>(`not-found-pages${query}`),
      getJson<TopEvent[]>(`contact-links${query}`),
      getJson<ContentPerformanceMetric[]>(`content-performance${query}&limit=10`),
      getJson<GoalMetric[]>(`goals${query}`),
      getJson<CampaignMetric[]>(`campaigns${query}`),
      getJson<DimensionMetric[]>(`channels${query}`),
      getJson<SessionPageMetric[]>(`entry-pages${query}`),
      getJson<SessionPageMetric[]>(`exit-pages${query}`),
      getJson<DimensionMetric[]>(`devices${query}`),
      getJson<DimensionMetric[]>(`browsers${query}`),
      getJson<DimensionMetric[]>(`operating-systems${query}`),
      getJson<DimensionMetric[]>(`countries${query}`),
      getJson<DimensionMetric[]>(`regions${query}`),
      getJson<DimensionMetric[]>(`cities${query}`),
      getJson<Annotation[]>(`annotations${query}`),
      getJson<AiTrafficMetric[]>(`ai-traffic${query}`),
      getJson<SiteSearchMetric[]>(`site-search${query}`),
      getJson<DimensionMetric[]>(`query-params${query}`),
      getJson<ScrollDepthMetric[]>(`scroll-depth${query}`),
      getJson<TimeOnPageMetric[]>(`time-on-page${query}`),
      getJson<NewReturningVisitorMetric[]>(`new-returning-visitors${query}`),
      getJson<RetentionCohortMetric[]>(`retention-cohorts${query}`),
      getJson<PropertyMetric[]>(`properties${query}`),
    ])
      .then(
        ([
          summary,
          previousSummary,
          timeseries,
          topPages,
          topReferrers,
          topEvents,
          outboundLinks,
          fileDownloads,
          formSubmissions,
          notFoundPages,
          contactLinks,
          contentPerformance,
          goals,
          campaigns,
          channels,
          entryPages,
          exitPages,
          devices,
          browsers,
          operatingSystems,
          countries,
          regions,
          cities,
          annotations,
          aiTraffic,
          siteSearch,
          queryParams,
          scrollDepth,
          timeOnPage,
          newReturningVisitors,
          retentionCohorts,
          properties,
        ]) => {
          setAnalytics({
            summary,
            previousSummary,
            timeseries,
            topPages,
            topReferrers,
            topEvents,
            outboundLinks,
            fileDownloads,
            formSubmissions,
            notFoundPages,
            contactLinks,
            contentPerformance,
            goals,
            campaigns,
            channels,
            entryPages,
            exitPages,
            devices,
            browsers,
            operatingSystems,
            scrollDepth,
            timeOnPage,
            countries,
            regions,
            cities,
            annotations,
            aiTraffic,
            siteSearch,
            queryParams,
            newReturningVisitors,
            retentionCohorts,
            properties,
          });
          setSelectedProperty((current) =>
            current && properties.some((item) => item.value === current)
              ? current
              : (properties[0]?.value ?? ""),
          );
          setPaginationHasMore({
            pages: topPages.length === 10,
            referrers: topReferrers.length === 10,
            events: topEvents.length === 10,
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
  }, [
    apiBase,
    projectApiKey,
    projectTimezone,
    goalRevision,
    rangeDays,
    customRange?.from,
    customRange?.to,
    filters,
    chartGranularity,
    comparisonMode,
  ]);

  useEffect(() => {
    if (!hasProjectAccess || !selectedProperty || !analyticsDateRange) {
      setPropertyValues([]);
      setPropertyValuesError(null);
      return;
    }

    const controller = new AbortController();
    const activeFilters = Object.fromEntries(
      Object.entries(filters).filter(([, value]) => value.trim() !== ""),
    );
    const params = new URLSearchParams({
      ...analyticsDateRange,
      ...activeFilters,
      property: selectedProperty,
    });
    setPropertyValues([]);
    setPropertyValuesError(null);
    void apiFetch(apiBase + "/api/v1/analytics/property-values?" + params.toString(), {
      headers: projectRequestHeaders,
      signal: controller.signal,
    })
      .then(async (response) => {
        if (!response.ok) {
          throw new Error("Analytics API returned HTTP " + response.status);
        }
        setPropertyValues((await response.json()) as PropertyMetric[]);
      })
      .catch((cause: unknown) => {
        if (cause instanceof DOMException && cause.name === "AbortError") return;
        setPropertyValuesError(
          cause instanceof Error ? cause.message : "Property values unavailable",
        );
      });

    return () => controller.abort();
  }, [
    apiBase,
    projectApiKey,
    selectedProperty,
    analyticsDateRange?.from,
    analyticsDateRange?.to,
    filters,
  ]);

  const loadMore = async (kind: "pages" | "referrers" | "events") => {
    if (!analytics || !analyticsDateRange || paginationLoading[kind]) return;
    const requestId = analyticsRequestId.current;
    const currentItems =
      kind === "pages"
        ? analytics.topPages
        : kind === "referrers"
          ? analytics.topReferrers
          : analytics.topEvents;
    const endpoint =
      kind === "pages" ? "top-pages" : kind === "referrers" ? "top-referrers" : "top-events";
    const activeFilters = Object.fromEntries(
      Object.entries(filters).filter(([, value]) => value.trim() !== ""),
    );
    const params = new URLSearchParams({
      ...analyticsDateRange,
      ...activeFilters,
      limit: "10",
      offset: String(currentItems.length),
    });
    setPaginationLoading((current) => ({ ...current, [kind]: true }));
    setPaginationError(null);
    try {
      const response = await apiFetch(`${apiBase}/api/v1/analytics/${endpoint}?${params}`, {
        headers: projectRequestHeaders,
      });
      if (!response.ok) throw new Error(`Analytics API returned HTTP ${response.status}`);
      if (kind === "events") {
        const nextItems = (await response.json()) as TopEvent[];
        if (requestId !== analyticsRequestId.current) return;
        setAnalytics((current) =>
          current ? { ...current, topEvents: [...current.topEvents, ...nextItems] } : current,
        );
        setPaginationHasMore((current) => ({ ...current, events: nextItems.length === 10 }));
      } else {
        const nextItems = (await response.json()) as TopItem[];
        if (requestId !== analyticsRequestId.current) return;
        setAnalytics((current) =>
          current
            ? kind === "pages"
              ? { ...current, topPages: [...current.topPages, ...nextItems] }
              : { ...current, topReferrers: [...current.topReferrers, ...nextItems] }
            : current,
        );
        setPaginationHasMore((current) => ({ ...current, [kind]: nextItems.length === 10 }));
      }
    } catch (cause) {
      if (requestId === analyticsRequestId.current) {
        setPaginationError(
          cause instanceof Error ? cause.message : "Unable to load more analytics",
        );
      }
    } finally {
      if (requestId === analyticsRequestId.current) {
        setPaginationLoading((current) => ({ ...current, [kind]: false }));
      }
    }
  };

  const maxPageviews = Math.max(
    1,
    ...(analytics?.timeseries.map((point) => point.pageviews) ?? []),
  );

  const runJourney = async () => {
    if (!hasProjectAccess || !analyticsDateRange) return;
    if (!journeyStart.startsWith("/") || journeyStart.length > 2048) {
      setJourneyError("Enter an absolute page path starting with /.");
      return;
    }
    const params = new URLSearchParams({
      ...analyticsDateRange,
      ...Object.fromEntries(
        Object.entries(filters).filter(([key, value]) => key !== "pathname" && value.trim() !== ""),
      ),
      pathname: journeyStart,
      direction: journeyDirection,
      depth: String(journeyDepth),
    });
    setJourneyLoading(true);
    setJourneyError(null);
    try {
      const response = await apiFetch(apiBase + "/api/v1/analytics/journeys?" + params.toString(), {
        headers: projectRequestHeaders,
      });
      if (!response.ok) throw new Error("Journey API returned HTTP " + response.status);
      setJourneyResults((await response.json()) as JourneyMetric[]);
    } catch (cause) {
      setJourneyError(cause instanceof Error ? cause.message : "Journey report unavailable");
    } finally {
      setJourneyLoading(false);
    }
  };

  const exportRawEvents = async () => {
    if (!hasProjectAccess || !analyticsDateRange || rawExportLoading) return;
    setRawExportLoading(true);
    setRawExportError(null);
    try {
      const params = new URLSearchParams({
        ...analyticsDateRange,
        ...Object.fromEntries(Object.entries(filters).filter(([, value]) => value.trim() !== "")),
        timezone: projectTimezone,
        export_limit: "1000",
        export_offset: "0",
      });
      const events: Record<string, unknown>[] = [];
      for (let offset = 0; offset <= 100_000; offset += 1000) {
        params.set("export_offset", String(offset));
        const response = await apiFetch(
          apiBase + "/api/v1/analytics/raw-events?" + params.toString(),
          { headers: projectRequestHeaders },
        );
        if (!response.ok) {
          throw new Error("Raw event export returned HTTP " + response.status);
        }
        const batch = (await response.json()) as Record<string, unknown>[];
        events.push(...batch);
        if (batch.length < 1000) break;
      }
      if (events.length === 0) {
        setRawExportError("No events found for the selected date range and filters.");
        return;
      }
      const columns = [
        "event_id",
        "event_name",
        "occurred_at",
        "distinct_id",
        "session_id",
        "hostname",
        "pathname",
        "referrer_source",
        "page_title",
        "properties",
        "utm_source",
        "utm_medium",
        "utm_campaign",
        "utm_content",
        "utm_term",
      ];
      const escapeCell = (value: unknown) => {
        const text =
          value == null
            ? ""
            : typeof value === "string"
              ? value
              : typeof value === "number" || typeof value === "boolean"
                ? value.toString()
                : (JSON.stringify(value) ?? "");
        const safeText = typeof value === "string" && /^[=+@-]/.test(text) ? "'" + text : text;
        return '"' + safeText.replaceAll('"', '""') + '"';
      };
      const csv = [
        columns.map(escapeCell).join(","),
        ...events.map((event) => columns.map((column) => escapeCell(event[column])).join(",")),
      ].join("\r\n");
      const blob = new Blob(["\uFEFF", csv], { type: "text/csv;charset=utf-8" });
      const url = URL.createObjectURL(blob);
      const link = document.createElement("a");
      link.href = url;
      link.download = "aster-events-" + new Date().toISOString().slice(0, 10) + ".csv";
      link.click();
      setTimeout(() => URL.revokeObjectURL(url), 0);
      if (events.length >= 101_000) {
        setRawExportError(
          "Exported the first 101,000 events; use a narrower date range to export the remainder.",
        );
      }
    } catch (cause) {
      setRawExportError(cause instanceof Error ? cause.message : "Raw event export failed");
    } finally {
      setRawExportLoading(false);
    }
  };

  const exportCsv = () => {
    if (!analytics) return;
    const rows: Record<string, unknown>[] = [
      {
        section: "metadata",
        from: analyticsDateRange?.from ?? "",
        to: analyticsDateRange?.to ?? "",
        filters: JSON.stringify(filters),
      },
      ...Object.entries(analytics.summary).map(([metric, value]) => ({
        section: "summary",
        metric,
        value,
      })),
    ];
    const addRows = (section: string, items: unknown[]) => {
      for (const item of items) {
        if (typeof item === "object" && item !== null) {
          rows.push({ section, ...(item as Record<string, unknown>) });
        }
      }
    };
    addRows("timeseries", analytics.timeseries);
    addRows("pages", analytics.topPages);
    addRows("referrers", analytics.topReferrers);
    addRows("events", analytics.topEvents);
    addRows("outbound_links", analytics.outboundLinks);
    addRows("file_downloads", analytics.fileDownloads);
    addRows("form_submissions", analytics.formSubmissions);
    addRows("not_found_pages", analytics.notFoundPages);
    addRows("contact_links", analytics.contactLinks);
    addRows("content_performance", analytics.contentPerformance);
    addRows("scroll_depth", analytics.scrollDepth);
    addRows("time_on_page", analytics.timeOnPage);
    addRows("new_returning_visitors", analytics.newReturningVisitors);
    addRows("campaigns", analytics.campaigns);
    addRows("channels", analytics.channels);
    addRows("site_search", analytics.siteSearch);
    addRows("query_parameters", analytics.queryParams);
    addRows("goals", analytics.goals);
    addRows("entry_pages", analytics.entryPages);
    addRows("exit_pages", analytics.exitPages);
    addRows("devices", analytics.devices);
    addRows("browsers", analytics.browsers);
    addRows("operating_systems", analytics.operatingSystems);
    addRows("cities", analytics.cities);
    addRows("regions", analytics.regions);
    addRows("countries", analytics.countries);
    addRows("properties", analytics.properties);

    const columns = [...new Set(rows.flatMap((row) => Object.keys(row)))];
    const escapeCell = (value: unknown) => {
      const text =
        value == null
          ? ""
          : typeof value === "string"
            ? value
            : typeof value === "number" || typeof value === "boolean"
              ? value.toString()
              : (JSON.stringify(value) ?? "");
      const safeText = typeof value === "string" && /^[=+@-]/.test(text) ? "'" + text : text;
      return '"' + safeText.replaceAll('"', '""') + '"';
    };
    const csv = [
      columns.map(escapeCell).join(","),
      ...rows.map((row) => columns.map((column) => escapeCell(row[column])).join(",")),
    ].join("\r\n");
    const blob = new Blob(["\uFEFF", csv], { type: "text/csv;charset=utf-8" });
    const url = URL.createObjectURL(blob);
    const link = document.createElement("a");
    link.href = url;
    link.download = `aster-analytics-${new Date().toISOString().slice(0, 10)}.csv`;
    link.click();
    setTimeout(() => URL.revokeObjectURL(url), 0);
  };

  const appendFunnelGoal = () => {
    if (!selectedFunnelGoalId) return;
    setFunnelStepsInput((current) =>
      current.trim()
        ? `${current.trim()},goal:${selectedFunnelGoalId}`
        : `goal:${selectedFunnelGoalId}`,
    );
  };

  const runFunnel = async () => {
    if (!hasProjectAccess || !analyticsDateRange) return;
    const steps = funnelStepsInput
      .split(",")
      .map((step) => step.trim())
      .filter(Boolean);
    if (steps.length < 2 || steps.length > 8 || steps.some((step) => step.length > 100)) {
      setFunnelError("Enter between 2 and 8 event names (maximum 100 characters each).");
      return;
    }
    const comparisonRange = comparisonDateRange(
      analyticsDateRange.from,
      analyticsDateRange.to,
      comparisonMode,
    );
    const params = new URLSearchParams({
      ...analyticsDateRange,
      compare_from: comparisonRange.from,
      compare_to: comparisonRange.to,
      ...Object.fromEntries(Object.entries(filters).filter(([, value]) => value.trim() !== "")),
      steps: steps.join(","),
      mode: funnelMode,
      timezone: projectTimezone,
    });
    setFunnelLoading(true);
    setFunnelError(null);
    try {
      const response = await apiFetch(
        apiBase + "/api/v1/analytics/funnel/compare?" + params.toString(),
        { headers: projectRequestHeaders },
      );
      if (!response.ok) throw new Error("Funnel comparison API returned HTTP " + response.status);
      const result = (await response.json()) as FunnelComparisonResult;
      setFunnelResults(result.current);
      setFunnelComparisonResults(result.comparison);
    } catch (cause) {
      setFunnelError(cause instanceof Error ? cause.message : "Funnel report unavailable");
    } finally {
      setFunnelLoading(false);
    }
  };

  const applySavedFunnel = (id: string) => {
    setSelectedSavedFunnelId(id);
    const saved = savedFunnels.find((item) => item.id === id);
    if (!saved) return;
    setSavedFunnelName(saved.name);
    setFunnelStepsInput(saved.steps.join(","));
    setFunnelMode(saved.mode);
    setFunnelError(null);
    setFunnelResults([]);
    setFunnelComparisonResults([]);
  };

  const currentFunnelSteps = () =>
    funnelStepsInput
      .split(",")
      .map((step) => step.trim())
      .filter(Boolean);

  const saveFunnel = async () => {
    if (!hasProjectAccess || isSharedView || !savedFunnelName.trim()) return;
    const steps = currentFunnelSteps();
    if (steps.length < 2 || steps.length > 8 || steps.some((step) => step.length > 100)) {
      setSavedFunnelError("A saved funnel needs 2 to 8 valid steps.");
      return;
    }
    setSavedFunnelLoading(true);
    setSavedFunnelError(null);
    try {
      const response = await apiFetch(apiBase + "/api/v1/analytics/funnels", {
        method: "POST",
        headers: { ...projectRequestHeaders, "Content-Type": "application/json" },
        body: JSON.stringify({ name: savedFunnelName.trim(), steps, mode: funnelMode }),
      });
      if (!response.ok) throw new Error("Save funnel API returned HTTP " + response.status);
      const saved = (await response.json()) as SavedFunnel;
      setSavedFunnels((current) =>
        [...current, saved].sort((a, b) => a.name.localeCompare(b.name)),
      );
      setSelectedSavedFunnelId(saved.id);
      setSavedFunnelName(saved.name);
    } catch (cause) {
      setSavedFunnelError(cause instanceof Error ? cause.message : "Could not save funnel");
    } finally {
      setSavedFunnelLoading(false);
    }
  };

  const updateFunnel = async () => {
    if (!hasProjectAccess || isSharedView || !selectedSavedFunnelId || !savedFunnelName.trim())
      return;
    const steps = currentFunnelSteps();
    if (steps.length < 2 || steps.length > 8 || steps.some((step) => step.length > 100)) {
      setSavedFunnelError("A saved funnel needs 2 to 8 valid steps.");
      return;
    }
    setSavedFunnelLoading(true);
    setSavedFunnelError(null);
    try {
      const response = await apiFetch(
        apiBase + "/api/v1/analytics/funnels/" + selectedSavedFunnelId,
        {
          method: "PUT",
          headers: { ...projectRequestHeaders, "Content-Type": "application/json" },
          body: JSON.stringify({ name: savedFunnelName.trim(), steps, mode: funnelMode }),
        },
      );
      if (!response.ok) throw new Error("Update funnel API returned HTTP " + response.status);
      const saved = (await response.json()) as SavedFunnel;
      setSavedFunnels((current) => current.map((item) => (item.id === saved.id ? saved : item)));
    } catch (cause) {
      setSavedFunnelError(cause instanceof Error ? cause.message : "Could not update funnel");
    } finally {
      setSavedFunnelLoading(false);
    }
  };

  const deleteFunnel = async () => {
    if (!hasProjectAccess || isSharedView || !selectedSavedFunnelId) return;
    setSavedFunnelLoading(true);
    setSavedFunnelError(null);
    try {
      const response = await apiFetch(
        apiBase + "/api/v1/analytics/funnels/" + selectedSavedFunnelId,
        {
          method: "DELETE",
          headers: projectRequestHeaders,
        },
      );
      if (!response.ok) throw new Error("Delete funnel API returned HTTP " + response.status);
      setSavedFunnels((current) => current.filter((item) => item.id !== selectedSavedFunnelId));
      setSelectedSavedFunnelId("");
      setSavedFunnelName("");
    } catch (cause) {
      setSavedFunnelError(cause instanceof Error ? cause.message : "Could not delete funnel");
    } finally {
      setSavedFunnelLoading(false);
    }
  };

  useEffect(() => {
    if (!hasProjectAccess || isSharedView) return;
    let active = true;
    apiFetch(apiBase + "/api/v1/analytics/segments", {
      headers: projectRequestHeaders,
    })
      .then(async (response) => {
        if (!response.ok) throw new Error("Saved segments API returned HTTP " + response.status);
        return (await response.json()) as SavedSegment[];
      })
      .then((segments) => {
        if (active) {
          setSavedSegments(segments);
          setSegmentError(null);
        }
      })
      .catch((cause) => {
        if (active)
          setSegmentError(cause instanceof Error ? cause.message : "Could not load saved segments");
      });
    return () => {
      active = false;
    };
  }, [apiBase, projectApiKey, isSharedView]);

  useEffect(() => {
    if (!hasProjectAccess || isSharedView) return;
    let active = true;
    apiFetch(apiBase + "/api/v1/analytics/funnels", {
      headers: projectRequestHeaders,
    })
      .then(async (response) => {
        if (!response.ok) throw new Error("Saved funnels API returned HTTP " + response.status);
        return (await response.json()) as SavedFunnel[];
      })
      .then((funnels) => {
        if (active) {
          setSavedFunnels(funnels);
          setSavedFunnelError(null);
        }
      })
      .catch((cause) => {
        if (active)
          setSavedFunnelError(
            cause instanceof Error ? cause.message : "Could not load saved funnels",
          );
      });
    return () => {
      active = false;
    };
  }, [apiBase, projectApiKey, isSharedView]);

  useEffect(() => {
    if (!hasProjectAccess) return;
    let active = true;
    apiFetch(apiBase + "/api/v1/analytics/goal-definitions", {
      headers: projectRequestHeaders,
    })
      .then(async (response) => {
        if (!response.ok) throw new Error("Goal definitions API returned HTTP " + response.status);
        return (await response.json()) as GoalDefinition[];
      })
      .then((definitions) => {
        if (active) {
          setGoalDefinitions(definitions);
          setGoalManagementError(null);
        }
      })
      .catch((cause) => {
        if (active)
          setGoalManagementError(
            cause instanceof Error ? cause.message : "Could not load goal definitions",
          );
      });
    return () => {
      active = false;
    };
  }, [apiBase, projectApiKey, goalRevision]);

  const resetGoalForm = () => {
    setSelectedGoalId("");
    setGoalName("");
    setGoalType("event");
    setGoalEventName("");
    setGoalPathname("");
    setGoalRevenueProperty("");
    setGoalCurrencyProperty("");
    setGoalPropertyFilters("{}");
    setGoalManagementError(null);
  };

  const applyGoalDefinition = (id: string) => {
    setSelectedGoalId(id);
    const goal = goalDefinitions.find((item) => item.id === id);
    if (!goal) return;
    setGoalName(goal.name);
    setGoalType(goal.goal_type);
    setGoalEventName(goal.event_name ?? "");
    setGoalPathname(goal.pathname ?? "");
    setGoalRevenueProperty(goal.revenue_property ?? "");
    setGoalCurrencyProperty(goal.currency_property ?? "");
    setGoalPropertyFilters(JSON.stringify(goal.property_filters ?? {}, null, 2));
    setGoalManagementError(null);
  };

  const saveGoalDefinition = async () => {
    if (!hasProjectAccess || isSharedView || !goalName.trim()) return;
    let propertyFilters: Record<string, string | number | boolean>;
    try {
      const parsed = JSON.parse(goalPropertyFilters || "{}") as unknown;
      if (!parsed || typeof parsed !== "object" || Array.isArray(parsed)) {
        throw new Error("Property filters must be a JSON object.");
      }
      propertyFilters = parsed as Record<string, string | number | boolean>;
    } catch (cause) {
      setGoalManagementError(
        cause instanceof Error ? cause.message : "Invalid property filter JSON",
      );
      return;
    }
    const body = {
      name: goalName.trim(),
      goal_type: goalType,
      event_name: goalType === "pageview" ? null : goalEventName.trim(),
      pathname: goalType === "pageview" ? goalPathname.trim() : null,
      revenue_property: goalType === "revenue" ? goalRevenueProperty.trim() : null,
      currency_property:
        goalType === "revenue" && goalCurrencyProperty.trim() ? goalCurrencyProperty.trim() : null,
      property_filters: propertyFilters,
    };
    setGoalManagementLoading(true);
    setGoalManagementError(null);
    try {
      const editing = Boolean(selectedGoalId);
      const response = await apiFetch(
        apiBase + "/api/v1/analytics/goal-definitions" + (editing ? "/" + selectedGoalId : ""),
        {
          method: editing ? "PUT" : "POST",
          headers: { ...projectRequestHeaders, "Content-Type": "application/json" },
          body: JSON.stringify(body),
        },
      );
      if (!response.ok) throw new Error("Goal API returned HTTP " + response.status);
      const saved = (await response.json()) as GoalDefinition;
      setSelectedGoalId(saved.id);
      setGoalName(saved.name);
      setGoalRevision((current) => current + 1);
    } catch (cause) {
      setGoalManagementError(cause instanceof Error ? cause.message : "Could not save goal");
    } finally {
      setGoalManagementLoading(false);
    }
  };

  const deleteGoalDefinition = async () => {
    if (!hasProjectAccess || isSharedView || !selectedGoalId) return;
    setGoalManagementLoading(true);
    setGoalManagementError(null);
    try {
      const response = await apiFetch(
        apiBase + "/api/v1/analytics/goal-definitions/" + selectedGoalId,
        {
          method: "DELETE",
          headers: projectRequestHeaders,
        },
      );
      if (!response.ok) throw new Error("Delete goal API returned HTTP " + response.status);
      resetGoalForm();
      setGoalRevision((current) => current + 1);
    } catch (cause) {
      setGoalManagementError(cause instanceof Error ? cause.message : "Could not delete goal");
    } finally {
      setGoalManagementLoading(false);
    }
  };

  const applySavedSegment = (id: string) => {
    setSelectedSegmentId(id);
    const segment = savedSegments.find((item) => item.id === id);
    if (!segment) return;
    const nextFilters = { ...EMPTY_FILTERS, ...segment.filters };
    setDraftFilters(nextFilters);
    setFilters(nextFilters);
    setSegmentName(segment.name);
    setCustomRange(null);
  };

  const saveSegment = async () => {
    if (!hasProjectAccess || isSharedView || !segmentName.trim()) return;
    setSegmentLoading(true);
    setSegmentError(null);
    try {
      const response = await apiFetch(apiBase + "/api/v1/analytics/segments", {
        method: "POST",
        headers: { ...projectRequestHeaders, "Content-Type": "application/json" },
        body: JSON.stringify({ name: segmentName.trim(), filters: draftFilters }),
      });
      if (!response.ok) throw new Error("Save segment API returned HTTP " + response.status);
      const segment = (await response.json()) as SavedSegment;
      setSavedSegments((current) =>
        [...current, segment].sort((a, b) => a.name.localeCompare(b.name)),
      );
      setSelectedSegmentId(segment.id);
      setSegmentName(segment.name);
    } catch (cause) {
      setSegmentError(cause instanceof Error ? cause.message : "Could not save segment");
    } finally {
      setSegmentLoading(false);
    }
  };

  const updateSegment = async () => {
    if (!hasProjectAccess || isSharedView || !selectedSegmentId || !segmentName.trim()) return;
    setSegmentLoading(true);
    setSegmentError(null);
    try {
      const response = await apiFetch(apiBase + "/api/v1/analytics/segments/" + selectedSegmentId, {
        method: "PUT",
        headers: { ...projectRequestHeaders, "Content-Type": "application/json" },
        body: JSON.stringify({ name: segmentName.trim(), filters: draftFilters }),
      });
      if (!response.ok) throw new Error("Update segment API returned HTTP " + response.status);
      const segment = (await response.json()) as SavedSegment;
      setSavedSegments((current) =>
        current.map((item) => (item.id === segment.id ? segment : item)),
      );
    } catch (cause) {
      setSegmentError(cause instanceof Error ? cause.message : "Could not update segment");
    } finally {
      setSegmentLoading(false);
    }
  };

  const deleteSegment = async () => {
    if (!hasProjectAccess || isSharedView || !selectedSegmentId) return;
    setSegmentLoading(true);
    setSegmentError(null);
    try {
      const response = await apiFetch(apiBase + "/api/v1/analytics/segments/" + selectedSegmentId, {
        method: "DELETE",
        headers: projectRequestHeaders,
      });
      if (!response.ok) throw new Error("Delete segment API returned HTTP " + response.status);
      setSavedSegments((current) => current.filter((item) => item.id !== selectedSegmentId));
      setSelectedSegmentId("");
      setSegmentName("");
    } catch (cause) {
      setSegmentError(cause instanceof Error ? cause.message : "Could not delete segment");
    } finally {
      setSegmentLoading(false);
    }
  };

  const createAnnotation = async (event: FormEvent<HTMLFormElement>) => {
    event.preventDefault();
    if (!hasProjectAccess || isSharedView || !annotationLabel.trim()) return;
    setAnnotationLoading(true);
    setAnnotationError(null);
    try {
      const response = await apiFetch(apiBase + "/api/v1/analytics/annotations", {
        method: "POST",
        headers: { ...projectRequestHeaders, "Content-Type": "application/json" },
        body: JSON.stringify({ date: annotationDate, label: annotationLabel.trim() }),
      });
      if (!response.ok) throw new Error("Annotation API returned HTTP " + response.status);
      const annotation = (await response.json()) as Annotation;
      setAnalytics((current) =>
        current
          ? {
              ...current,
              annotations: [...current.annotations, annotation].sort((a, b) =>
                a.annotation_date.localeCompare(b.annotation_date),
              ),
            }
          : current,
      );
      setAnnotationLabel("");
    } catch (cause) {
      setAnnotationError(cause instanceof Error ? cause.message : "Could not save annotation");
    } finally {
      setAnnotationLoading(false);
    }
  };

  const removeAnnotation = async (id: string) => {
    if (!hasProjectAccess || isSharedView) return;
    setAnnotationError(null);
    try {
      const response = await apiFetch(apiBase + "/api/v1/analytics/annotations/" + id, {
        method: "DELETE",
        headers: projectRequestHeaders,
      });
      if (!response.ok) throw new Error("Annotation API returned HTTP " + response.status);
      setAnalytics((current) =>
        current
          ? { ...current, annotations: current.annotations.filter((item) => item.id !== id) }
          : current,
      );
    } catch (cause) {
      setAnnotationError(cause instanceof Error ? cause.message : "Could not delete annotation");
    }
  };

  const refreshShareLinks = async () => {
    if (!canEditProject || isSharedView) return;
    const response = await apiFetch(apiBase + "/api/v1/analytics/share-links", {
      headers: projectRequestHeaders,
    });
    if (!response.ok) throw new Error("Share link list API returned HTTP " + response.status);
    setShareLinks((await response.json()) as ShareLink[]);
  };

  useEffect(() => {
    let active = true;
    if (canEditProject && !isSharedView) {
      apiFetch(apiBase + "/api/v1/analytics/share-links", {
        headers: projectRequestHeaders,
      })
        .then(async (response) => {
          if (!response.ok) throw new Error("Share link list API returned HTTP " + response.status);
          return (await response.json()) as ShareLink[];
        })
        .then((items) => {
          if (active) {
            setShareLinks(items);
            setShareLinksError(null);
          }
        })
        .catch((cause) => {
          if (active)
            setShareLinksError(
              cause instanceof Error ? cause.message : "Could not load share links",
            );
        });
    }
    return () => {
      active = false;
    };
  }, [apiBase, projectApiKey, isSharedView]);

  const revokeShareLink = async (id: string) => {
    if (!hasProjectAccess || isSharedView) return;
    setShareLinkActionId(id);
    setShareLinksError(null);
    try {
      const response = await apiFetch(apiBase + "/api/v1/analytics/share-links/" + id, {
        method: "DELETE",
        headers: projectRequestHeaders,
      });
      if (!response.ok) throw new Error("Share link revoke API returned HTTP " + response.status);
      await refreshShareLinks();
    } catch (cause) {
      setShareLinksError(cause instanceof Error ? cause.message : "Could not revoke share link");
    } finally {
      setShareLinkActionId(null);
    }
  };

  const createShareLink = async () => {
    if (!hasProjectAccess || isSharedView) return;
    const normalizedName = shareName.trim() || "Shared dashboard";
    if (new TextEncoder().encode(normalizedName).length > 80) {
      setShareError("Share link names must not exceed 80 UTF-8 bytes.");
      return;
    }
    setShareLoading(true);
    setShareError(null);
    setShareMessage(null);
    try {
      const response = await apiFetch(apiBase + "/api/v1/analytics/share-links", {
        method: "POST",
        headers: { ...projectRequestHeaders, "Content-Type": "application/json" },
        body: JSON.stringify({
          name: normalizedName,
          expires_in_days: shareExpiryDays,
        }),
      });
      if (!response.ok) throw new Error("Share link API returned HTTP " + response.status);
      const result = (await response.json()) as { token: string; expires_at: string };
      const url = new URL(globalThis.location?.href || "http://localhost");
      url.searchParams.set("share", result.token);
      if (activeSite) url.searchParams.set("site", activeSite.id);
      setShareUrl(url.toString());
      try {
        await refreshShareLinks();
      } catch (cause) {
        setShareLinksError(
          cause instanceof Error ? cause.message : "Could not refresh share links",
        );
      }
      const clipboard = globalThis.navigator?.clipboard;
      if (clipboard?.writeText) {
        try {
          await clipboard.writeText(url.toString());
          setShareMessage(`Share link copied. It expires in ${shareExpiryDays} days.`);
        } catch {
          setShareMessage(`Copy the share link below. It expires in ${shareExpiryDays} days.`);
        }
      } else setShareMessage(`Copy the share link below. It expires in ${shareExpiryDays} days.`);
    } catch (cause) {
      setShareError(cause instanceof Error ? cause.message : "Could not create share link");
    } finally {
      setShareLoading(false);
    }
  };

  return (
    <main className="aster-dashboard">
      <header className="topbar">
        <div className="brand" aria-label="Aster analytics">
          <span className="brand-mark">✳</span>
          <span>aster</span>
        </div>
        <div className="topbar-actions">
          {!isSharedView && canEditProject && (
            <button
              className="share-button"
              type="button"
              onClick={() => void createShareLink()}
              disabled={shareLoading || !hasProjectAccess}
            >
              {shareLoading ? "Creating…" : "Share dashboard"}
            </button>
          )}
          <button className="export-button" type="button" onClick={exportCsv} disabled={!analytics}>
            Export CSV
          </button>
          <button
            className="export-button"
            type="button"
            onClick={() => void exportRawEvents()}
            disabled={rawExportLoading || !hasProjectAccess || !analyticsDateRange}
          >
            {rawExportLoading ? "Exporting events…" : "Export events"}
          </button>
          <span className="timezone-label" title="All report dates use this project timezone">
            {projectTimezone}
          </span>
          {sessionAuthenticated && canEditProject && !isSharedView && activeSite?.id && (
            <button className="export-button" type="button" onClick={() => setShowReportSettings((visible) => !visible)}>
              {showReportSettings ? "Hide reports" : "Report settings"}
            </button>
          )}
          {sessionAuthenticated && (
            <button className="export-button" type="button" onClick={() => setShowSessions((visible) => !visible)}>
              {showSessions ? "Hide sessions" : "Manage sessions"}
            </button>
          )}
          {sessionAuthenticated && (
            <button
              className="export-button"
              type="button"
              onClick={() => {
                void apiFetch(`${apiBase}/api/v1/auth/oidc/logout`, { method: "POST" }).then(() => {
                  globalThis.location.assign(globalThis.location.pathname);
                });
              }}
            >
              Sign out
            </button>
          )}
          <span className="environment">
            {isSharedView ? "SHARED DASHBOARD" : "PRODUCT ANALYTICS"}
          </span>
        </div>
      </header>
      {showSessions && sessionAuthenticated && <BrowserSessionManager apiBase={apiBase} />}
      {showReportSettings && sessionAuthenticated && canEditProject && activeSite?.id && (
        <ProjectReportSettings apiBase={apiBase} projectId={activeSite.id} />
      )}
      {rawExportError && (
        <p className="analytics-error" role="status">
          {rawExportError}
        </p>
      )}
      {(!isSharedView ||
        shareMessage ||
        shareError ||
        shareUrl ||
        shareLinksError ||
        shareLinks.length > 0) && (
        <section className="share-link-panel" aria-live="polite">
          {!isSharedView && canEditProject && (
            <div className="share-link-options">
              <label>
                Link name
                <input
                  aria-label="Share link name"
                  maxLength={80}
                  value={shareName}
                  onChange={(event) => setShareName(event.target.value)}
                  placeholder="Shared dashboard"
                />
              </label>
              <label>
                Expires after
                <select
                  aria-label="Share link expiration"
                  value={shareExpiryDays}
                  onChange={(event) => setShareExpiryDays(Number(event.target.value))}
                >
                  <option value={1}>1 day</option>
                  <option value={7}>7 days</option>
                  <option value={30}>30 days</option>
                  <option value={90}>90 days</option>
                  <option value={180}>180 days</option>
                  <option value={365}>365 days</option>
                </select>
              </label>
            </div>
          )}
          {shareMessage && <p>{shareMessage}</p>}
          {shareError && <p className="analytics-error">{shareError}</p>}
          {shareUrl && <input aria-label="Share link" readOnly value={shareUrl} />}
          {shareLinksError && <p className="analytics-error">{shareLinksError}</p>}
          {shareLinks.length > 0 && (
            <ul className="share-link-list">
              {shareLinks.map((link) => (
                <li key={link.id}>
                  <span>
                    {link.name} · {link.token_prefix} · expires{" "}
                    {new Date(link.expires_at).toLocaleDateString()}
                    {link.revoked_at
                      ? " · revoked"
                      : new Date(link.expires_at).getTime() < Date.now()
                        ? " · expired"
                        : ""}
                  </span>
                  {!link.revoked_at && (
                    <button
                      type="button"
                      onClick={() => void revokeShareLink(link.id)}
                      disabled={shareLinkActionId === link.id}
                    >
                      {shareLinkActionId === link.id ? "Revoking…" : "Revoke"}
                    </button>
                  )}
                </li>
              ))}
            </ul>
          )}
        </section>
      )}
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

      {availableSites.length > 1 && (
        <AllSitesOverview
          sites={availableSites}
          apiBaseUrl={apiBaseUrl}
          from={customRange?.from ?? analyticsDateRange?.from ?? draftFrom}
          to={customRange?.to ?? analyticsDateRange?.to ?? draftTo}
        />
      )}
      {sessionAuthenticated && sessionSites.length === 0 && !hasProjectAccess && (
        <OrganizationOnboarding
          apiBase={rootApiBase}
          onCreated={() => globalThis.location.assign(globalThis.location.pathname)}
        />
      )}
      {sessionAuthenticated &&
        activeSite?.organizationId &&
        (activeSite.role === "owner" || activeSite.role === "admin") && (
          <>
            <OrganizationAccessPanel
              apiBase={apiBase}
              organizationId={activeSite.organizationId}
              role={activeSite.role}
            />
            <OrganizationAuditLog
              apiBase={apiBase}
              organizationId={activeSite.organizationId}
            />
          </>
        )}
      <section className="analytics-section">
        <div className="section-heading">
          <div>
            <p className="eyebrow">OVERVIEW</p>
            <h2>Product analytics</h2>
            {!isSharedView &&
              activeSite &&
              (availableSites.length > 1 ? (
                <label className="site-switcher">
                  <span>Website</span>
                  <select
                    value={activeSite.id}
                    onChange={(event) => setSelectedSiteId(event.target.value)}
                  >
                    {availableSites.map((site) => (
                      <option key={site.id} value={site.id}>
                        {site.name}
                      </option>
                    ))}
                  </select>
                </label>
              ) : (
                <p className="site-name">{activeSite.name}</p>
              ))}
          </div>
          <div className="range-picker">
            <div className="range-controls" role="group" aria-label="Analytics date presets">
              {[7, 30, 90, 365].map((days) => (
                <button
                  className={
                    !customRange && rangeDays === days ? "range-button active" : "range-button"
                  }
                  key={days}
                  onClick={() => {
                    setRangeDays(days);
                    setCustomRange(null);
                    setRangeError(null);
                  }}
                  type="button"
                  aria-pressed={!customRange && rangeDays === days}
                >
                  {days}D
                </button>
              ))}
            </div>
            <label className="comparison-mode-control">
              <span>Compare with</span>
              <select
                value={comparisonMode}
                onChange={(event) => {
                  setComparisonMode(event.target.value as "previous-period" | "previous-year");
                }}
                aria-label="Comparison period"
              >
                <option value="previous-period">Previous period</option>
                <option value="previous-year">Previous year</option>
              </select>
            </label>
            <div className="custom-range-controls">
              <label>
                <span>From</span>
                <input
                  type="date"
                  value={draftFrom}
                  onChange={(event) => setDraftFrom(event.target.value)}
                />
              </label>
              <label>
                <span>To</span>
                <input
                  type="date"
                  value={draftTo}
                  onChange={(event) => setDraftTo(event.target.value)}
                />
              </label>
              <button
                className="range-apply-button"
                type="button"
                onClick={() => {
                  const from = new Date(draftFrom + "T00:00:00Z");
                  const to = new Date(draftTo + "T00:00:00Z");
                  const days = Math.round((to.getTime() - from.getTime()) / 86_400_000) + 1;
                  if (!draftFrom || !draftTo || !Number.isFinite(days) || days < 1 || days > 365) {
                    setRangeError("Choose a valid date range of 1 to 365 days.");
                    return;
                  }
                  setRangeError(null);
                  setCustomRange({ from: draftFrom, to: draftTo });
                }}
              >
                Apply
              </button>
            </div>
            {rangeError && (
              <p className="range-error" role="alert">
                {rangeError}
              </p>
            )}
          </div>
        </div>

        {invitationStatus && (
          <div className="analytics-notice" role="status">
            {invitationStatus}
            {!invitationStatus.startsWith("Invitation accepted") && (
              <p>
                <a
                  href={`${apiBase}/api/v1/auth/oidc/login?return_to=${encodeURIComponent(
                    globalThis.location.origin +
                      globalThis.location.pathname +
                      globalThis.location.search,
                  )}`}
                >
                  Sign in with your identity provider
                </a>
              </p>
            )}
          </div>
        )}
        {!hasProjectAccess && !sessionAuthenticated ? (
          <div className="analytics-notice">
            <strong>Sign in to Aster</strong>
            <p>
              <a
                href={`${apiBase}/api/v1/auth/oidc/login?return_to=${encodeURIComponent(
                  globalThis.location.origin +
                      globalThis.location.pathname +
                      globalThis.location.search,
                )}`}
              >
                Sign in with your identity provider
              </a>
            </p>
            <p>
              Project access is granted through organization membership. Project API keys remain
              available for integrations.
            </p>
          </div>
        ) : !hasProjectAccess ? null : analyticsLoading && !analytics ? (
          <p className="empty-state">Loading analytics…</p>
        ) : analyticsError ? (
          <p className="analytics-error" role="alert">
            {analyticsError}
          </p>
        ) : analytics ? (
          <>
            <section className="analytics-card filter-card">
              <div className="card-heading">
                <h3>Filters</h3>
                <span>Combine dimensions to segment your traffic</span>
              </div>
              {!isSharedView && canEditProject && (
                <div className="saved-segment-controls">
                  <label>
                    Saved segment
                    <select
                      value={selectedSegmentId}
                      onChange={(event) => applySavedSegment(event.target.value)}
                    >
                      <option value="">Choose a saved segment</option>
                      {savedSegments.map((segment) => (
                        <option key={segment.id} value={segment.id}>
                          {segment.name}
                        </option>
                      ))}
                    </select>
                  </label>
                  <label>
                    Segment name
                    <input
                      value={segmentName}
                      maxLength={80}
                      placeholder="Returning mobile visitors"
                      onChange={(event) => setSegmentName(event.target.value)}
                    />
                  </label>
                  <div className="saved-segment-actions">
                    <button
                      type="button"
                      onClick={() => void saveSegment()}
                      disabled={segmentLoading || !segmentName.trim()}
                    >
                      Save as new
                    </button>
                    <button
                      type="button"
                      onClick={() => void updateSegment()}
                      disabled={segmentLoading || !selectedSegmentId || !segmentName.trim()}
                    >
                      Update
                    </button>
                    <button
                      type="button"
                      onClick={() => void deleteSegment()}
                      disabled={segmentLoading || !selectedSegmentId}
                    >
                      Delete
                    </button>
                  </div>
                </div>
              )}
              {segmentError && (
                <p className="analytics-error" role="alert">
                  {segmentError}
                </p>
              )}
              <div className="filter-fields">
                <label>
                  Device
                  <select
                    value={draftFilters.device}
                    onChange={(event) =>
                      setDraftFilters((current) => ({ ...current, device: event.target.value }))
                    }
                  >
                    <option value="">All devices</option>
                    <option value="desktop">Desktop</option>
                    <option value="mobile">Mobile</option>
                    <option value="tablet">Tablet</option>
                    <option value="unknown">Unknown</option>
                  </select>
                </label>
                {(
                  [
                    ["browser", "Browser", "Chrome"],
                    ["os", "Operating system", "Windows"],
                    ["source", "Referrer source", "example.com"],
                    ["campaign", "UTM campaign", "spring-launch"],
                    ["pathname", "Page path", "/pricing"],
                    ["country", "Country code", "FR"],
                    ["region", "Region", "Île-de-France"],
                    ["city", "City", "Paris"],
                  ] as const
                ).map(([key, label, placeholder]) => (
                  <label key={key}>
                    {label}
                    <input
                      value={draftFilters[key]}
                      placeholder={placeholder}
                      onChange={(event) =>
                        setDraftFilters((current) => ({ ...current, [key]: event.target.value }))
                      }
                    />
                  </label>
                ))}
              </div>
              <div className="filter-actions">
                <button type="button" onClick={() => setFilters(draftFilters)}>
                  Apply filters
                </button>
                <button
                  type="button"
                  className="secondary-button"
                  onClick={() => {
                    setDraftFilters(EMPTY_FILTERS);
                    setFilters(EMPTY_FILTERS);
                  }}
                >
                  Clear
                </button>
              </div>
            </section>
            <RealtimePanel data={realtime} error={realtimeError} />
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
                label="VIEWS / VISIT"
                value={analytics.summary.views_per_visit}
                previousValue={analytics.previousSummary.views_per_visit}
                detail="Average pages per visit"
                formatValue={formatAverage}
              />
              <MetricCard
                label="BOUNCE RATE"
                value={analytics.summary.bounce_rate}
                previousValue={analytics.previousSummary.bounce_rate}
                detail="Single-page visits"
                formatValue={formatRate}
              />
              <MetricCard
                label="VISIT DURATION"
                value={analytics.summary.visit_duration}
                previousValue={analytics.previousSummary.visit_duration}
                detail="Average time per visit"
                formatValue={formatDuration}
              />
              <MetricCard
                label="EVENTS"
                value={analytics.summary.events}
                previousValue={analytics.previousSummary.events}
                detail="All events"
              />
            </div>

            {paginationError && (
              <p className="analytics-error" role="alert">
                {paginationError}
              </p>
            )}
            <div className="analytics-panels">
              <section className="analytics-card chart-card">
                <div className="card-heading">
                  <h3>Pageviews over time</h3>
                  <label>
                    <span className="visually-hidden">Timeseries granularity</span>
                    <select
                      value={chartGranularity}
                      onChange={(event) =>
                        setChartGranularity(event.target.value as "day" | "hour")
                      }
                    >
                      <option value="day">Daily</option>
                      <option value="hour">Hourly (31 days max)</option>
                    </select>
                  </label>
                </div>
                {analytics.timeseries.length > 0 ? (
                  <div
                    className="chart"
                    role="img"
                    aria-label={
                      chartGranularity === "hour"
                        ? "Hourly pageviews chart"
                        : "Daily pageviews chart"
                    }
                  >
                    {analytics.timeseries.map((point) => {
                      const height = Math.max(3, (point.pageviews / maxPageviews) * 100);
                      const date = new Date(
                        chartGranularity === "hour" ? point.date : `${point.date}T00:00:00Z`,
                      );
                      const label =
                        chartGranularity === "hour"
                          ? date.toLocaleString(undefined, {
                              month: "short",
                              day: "numeric",
                              hour: "2-digit",
                              timeZone: projectTimezone,
                            })
                          : date.toLocaleDateString(undefined, {
                              month: "short",
                              day: "numeric",
                              timeZone: "UTC",
                            });
                      return (
                        <div className="chart-column" key={point.date}>
                          <span className="chart-value">{formatCount(point.pageviews)}</span>
                          <div className="chart-track">
                            <div className="chart-bar" style={{ height: `${height}%` }} />
                            {analytics.annotations.some(
                              (annotation) =>
                                annotation.annotation_date === point.date.slice(0, 10),
                            ) && (
                              <span
                                className="chart-annotation-marker"
                                title={analytics.annotations
                                  .filter(
                                    (annotation) =>
                                      annotation.annotation_date === point.date.slice(0, 10),
                                  )
                                  .map((item) => item.label)
                                  .join("; ")}
                              />
                            )}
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
              <section className="analytics-card annotation-card">
                <div className="card-heading">
                  <h3>Annotations</h3>
                  <span>Mark important changes on your timeline</span>
                </div>
                {!isSharedView && canEditProject && (
                  <form
                    className="annotation-form"
                    onSubmit={(event) => void createAnnotation(event)}
                  >
                    <label>
                      Date
                      <input
                        type="date"
                        value={annotationDate}
                        onChange={(event) => setAnnotationDate(event.target.value)}
                        required
                      />
                    </label>
                    <label>
                      Note
                      <input
                        value={annotationLabel}
                        maxLength={160}
                        placeholder="Campaign launch, product update…"
                        onChange={(event) => setAnnotationLabel(event.target.value)}
                        required
                      />
                    </label>
                    <button type="submit" disabled={annotationLoading || !annotationLabel.trim()}>
                      {annotationLoading ? "Saving…" : "Add annotation"}
                    </button>
                  </form>
                )}
                {annotationError && (
                  <p className="analytics-error" role="alert">
                    {annotationError}
                  </p>
                )}
                {analytics.annotations.length > 0 && (
                  <ul className="annotation-list">
                    {analytics.annotations.map((annotation) => (
                      <li key={annotation.id}>
                        <span className="annotation-date">{annotation.annotation_date}</span>
                        <span className="annotation-label">{annotation.label}</span>
                        {!isSharedView && canEditProject && (
                          <button
                            type="button"
                            aria-label={"Delete annotation " + annotation.label}
                            onClick={() => void removeAnnotation(annotation.id)}
                          >
                            Remove
                          </button>
                        )}
                      </li>
                    ))}
                  </ul>
                )}
              </section>
              <TopList
                title="Top pages"
                items={analytics.topPages}
                rangeLabel={
                  customRange ? `${customRange.from} – ${customRange.to}` : `Last ${rangeDays} days`
                }
                hasMore={paginationHasMore.pages && analytics.topPages.length < 10_000}
                loading={paginationLoading.pages}
                onLoadMore={() => void loadMore("pages")}
              />
              <TopList
                title="Top referrers"
                items={analytics.topReferrers}
                rangeLabel={
                  customRange ? `${customRange.from} – ${customRange.to}` : `Last ${rangeDays} days`
                }
                hasMore={paginationHasMore.referrers && analytics.topReferrers.length < 10_000}
                loading={paginationLoading.referrers}
                onLoadMore={() => void loadMore("referrers")}
              />
              <TopEventsList
                items={analytics.topEvents}
                rangeLabel={
                  customRange ? `${customRange.from} – ${customRange.to}` : `Last ${rangeDays} days`
                }
                hasMore={paginationHasMore.events && analytics.topEvents.length < 10_000}
                loading={paginationLoading.events}
                onLoadMore={() => void loadMore("events")}
              />
              <InteractionReportList
                title="Outbound links"
                items={analytics.outboundLinks}
                rangeLabel={
                  customRange ? `${customRange.from} – ${customRange.to}` : `Last ${rangeDays} days`
                }
              />
              <InteractionReportList
                title="File downloads"
                items={analytics.fileDownloads}
                rangeLabel={
                  customRange ? `${customRange.from} – ${customRange.to}` : `Last ${rangeDays} days`
                }
              />
              <InteractionReportList
                title="Form submissions"
                items={analytics.formSubmissions}
                rangeLabel={
                  customRange ? `${customRange.from} – ${customRange.to}` : `Last ${rangeDays} days`
                }
              />
              <InteractionReportList
                title="404 pages"
                items={analytics.notFoundPages}
                rangeLabel={
                  customRange ? `${customRange.from} – ${customRange.to}` : `Last ${rangeDays} days`
                }
              />
              <InteractionReportList
                title="Email and phone links"
                items={analytics.contactLinks}
                rangeLabel={
                  customRange ? `${customRange.from} – ${customRange.to}` : `Last ${rangeDays} days`
                }
              />
              <ContentPerformanceReport
                items={analytics.contentPerformance}
                rangeLabel={
                  customRange ? `${customRange.from} – ${customRange.to}` : `Last ${rangeDays} days`
                }
              />
              <SearchConsoleReport
                apiBase={apiBase}
                apiKey={projectApiKey}
                projectId={activeSite?.id ?? projectId ?? ""}
                from={customRange?.from ?? analyticsDateRange?.from ?? draftFrom}
                to={customRange?.to ?? analyticsDateRange?.to ?? draftTo}
              />
              <SessionPageList
                title="Entry pages"
                items={analytics.entryPages}
                rangeLabel={
                  customRange ? `${customRange.from} – ${customRange.to}` : `Last ${rangeDays} days`
                }
              />
              <SessionPageList
                title="Exit pages"
                items={analytics.exitPages}
                rangeLabel={
                  customRange ? `${customRange.from} – ${customRange.to}` : `Last ${rangeDays} days`
                }
              />
              <DimensionList
                title="Countries"
                items={analytics.countries}
                rangeLabel={
                  customRange ? `${customRange.from} – ${customRange.to}` : `Last ${rangeDays} days`
                }
              />
              <DimensionList
                title="Regions"
                items={analytics.regions}
                rangeLabel={
                  customRange ? `${customRange.from} – ${customRange.to}` : `Last ${rangeDays} days`
                }
              />
              <DimensionList
                title="Cities"
                items={analytics.cities}
                rangeLabel={
                  customRange ? `${customRange.from} – ${customRange.to}` : `Last ${rangeDays} days`
                }
              />
              <DimensionList
                title="Devices"
                items={analytics.devices}
                rangeLabel={
                  customRange ? `${customRange.from} – ${customRange.to}` : `Last ${rangeDays} days`
                }
              />
              <DimensionList
                title="Browsers"
                items={analytics.browsers}
                rangeLabel={
                  customRange ? `${customRange.from} – ${customRange.to}` : `Last ${rangeDays} days`
                }
              />
              <DimensionList
                title="Operating systems"
                items={analytics.operatingSystems}
                rangeLabel={
                  customRange ? `${customRange.from} – ${customRange.to}` : `Last ${rangeDays} days`
                }
              />
              <VisitorTypeReport
                items={analytics.newReturningVisitors}
                rangeLabel={
                  customRange ? `${customRange.from} – ${customRange.to}` : `Last ${rangeDays} days`
                }
              />
              <RetentionCohortReport
                items={analytics.retentionCohorts}
                rangeLabel={
                  customRange ? `${customRange.from} – ${customRange.to}` : `Last ${rangeDays} days`
                }
              />
              <ScrollDepthReport
                items={analytics.scrollDepth}
                rangeLabel={
                  customRange ? `${customRange.from} – ${customRange.to}` : `Last ${rangeDays} days`
                }
              />
              <TimeOnPageReport
                items={analytics.timeOnPage}
                rangeLabel={
                  customRange ? `${customRange.from} – ${customRange.to}` : `Last ${rangeDays} days`
                }
              />
              <section className="analytics-card">
                <div className="card-heading">
                  <h3>User journeys</h3>
                  <span>Adjacent pages in the same visit</span>
                </div>
                <div className="filter-fields">
                  <label>
                    Starting page
                    <input
                      value={journeyStart}
                      placeholder="/pricing"
                      onChange={(event) => setJourneyStart(event.target.value)}
                    />
                  </label>
                  <label>
                    Direction
                    <select
                      value={journeyDirection}
                      onChange={(event) =>
                        setJourneyDirection(event.target.value as "forward" | "backward")
                      }
                    >
                      <option value="forward">What happened next</option>
                      <option value="backward">What happened before</option>
                    </select>
                  </label>
                  <label>
                    Path depth
                    <select
                      value={journeyDepth}
                      onChange={(event) => setJourneyDepth(Number(event.target.value))}
                    >
                      <option value={1}>1 page</option>
                      <option value={2}>2 pages</option>
                      <option value={3}>3 pages</option>
                    </select>
                  </label>
                  <button type="button" onClick={() => void runJourney()} disabled={journeyLoading}>
                    {journeyLoading ? "Loading…" : "Explore journey"}
                  </button>
                </div>
                {journeyError && (
                  <p className="analytics-error" role="alert">
                    {journeyError}
                  </p>
                )}
                {journeyResults.length > 0 ? (
                  <ol className="top-list">
                    {journeyResults.map((item) => (
                      <li key={item.value}>
                        <span className="top-value" title={item.value}>
                          {item.value}
                        </span>
                        <span className="top-count">
                          {formatCount(item.visits)} visits · {formatCount(item.visitors)} visitors
                        </span>
                      </li>
                    ))}
                  </ol>
                ) : (
                  <p className="empty-state">Run a journey report to explore adjacent pages.</p>
                )}
              </section>
              <AiTrafficReport
                items={analytics.aiTraffic}
                rangeLabel={
                  customRange ? `${customRange.from} – ${customRange.to}` : `Last ${rangeDays} days`
                }
              />
              <SiteSearchReport
                items={analytics.siteSearch}
                rangeLabel={
                  customRange ? `${customRange.from} – ${customRange.to}` : `Last ${rangeDays} days`
                }
              />
              <DimensionList
                title="URL query parameters"
                items={analytics.queryParams}
                rangeLabel={
                  customRange ? `${customRange.from} – ${customRange.to}` : `Last ${rangeDays} days`
                }
              />
              <PropertyReport
                properties={analytics.properties}
                selectedProperty={selectedProperty}
                onPropertyChange={setSelectedProperty}
                values={propertyValues}
                error={propertyValuesError}
              />
              <DimensionList
                title="Channels"
                items={analytics.channels}
                rangeLabel={
                  customRange ? `${customRange.from} – ${customRange.to}` : `Last ${rangeDays} days`
                }
              />
              <CampaignList
                items={analytics.campaigns}
                rangeLabel={
                  customRange ? `${customRange.from} – ${customRange.to}` : `Last ${rangeDays} days`
                }
              />
              <section className="analytics-card">
                <div className="card-heading">
                  <h3>Conversion funnel</h3>
                  <span>Sequential, flexible or strict conversion paths</span>
                </div>
                <div className="filter-fields">
                  <label>
                    Event steps (comma-separated, 2–8)
                    <input
                      value={funnelStepsInput}
                      placeholder="pageview,signup,purchase"
                      onChange={(event) => setFunnelStepsInput(event.target.value)}
                    />
                  </label>
                  <label>
                    Funnel type
                    <select
                      value={funnelMode}
                      onChange={(event) => setFunnelMode(event.target.value as typeof funnelMode)}
                    >
                      <option value="sequential">
                        Sequential — all steps, other activity allowed
                      </option>
                      <option value="flexible">Flexible — only first and last required</option>
                      <option value="strict">Strict — steps must be consecutive</option>
                    </select>
                  </label>
                  <label>
                    Add configured goal
                    <select
                      value={selectedFunnelGoalId}
                      onChange={(event) => setSelectedFunnelGoalId(event.target.value)}
                    >
                      <option value="">Select a goal</option>
                      {(analytics?.goals ?? []).map((goal) => (
                        <option key={goal.id} value={goal.id}>
                          {goal.name}
                        </option>
                      ))}
                    </select>
                  </label>
                  <button type="button" onClick={appendFunnelGoal} disabled={!selectedFunnelGoalId}>
                    Add goal step
                  </button>
                  <button type="button" onClick={() => void runFunnel()} disabled={funnelLoading}>
                    {funnelLoading ? "Loading…" : "Run funnel"}
                  </button>
                </div>
                {!isSharedView && canEditProject && (
                  <div className="saved-funnel-controls">
                    <label>
                      Saved funnel
                      <select
                        value={selectedSavedFunnelId}
                        onChange={(event) => applySavedFunnel(event.target.value)}
                      >
                        <option value="">Choose a saved funnel</option>
                        {savedFunnels.map((saved) => (
                          <option key={saved.id} value={saved.id}>
                            {saved.name}
                          </option>
                        ))}
                      </select>
                    </label>
                    <label>
                      Funnel name
                      <input
                        value={savedFunnelName}
                        maxLength={80}
                        placeholder="Checkout conversion"
                        onChange={(event) => setSavedFunnelName(event.target.value)}
                      />
                    </label>
                    <div className="saved-funnel-actions">
                      <button
                        type="button"
                        onClick={() => void saveFunnel()}
                        disabled={savedFunnelLoading || !savedFunnelName.trim()}
                      >
                        Save as new
                      </button>
                      <button
                        type="button"
                        onClick={() => void updateFunnel()}
                        disabled={
                          savedFunnelLoading || !selectedSavedFunnelId || !savedFunnelName.trim()
                        }
                      >
                        Update
                      </button>
                      <button
                        type="button"
                        onClick={() => void deleteFunnel()}
                        disabled={savedFunnelLoading || !selectedSavedFunnelId}
                      >
                        Delete
                      </button>
                    </div>
                  </div>
                )}
                {savedFunnelError && (
                  <p className="analytics-error" role="alert">
                    {savedFunnelError}
                  </p>
                )}
                {funnelError && (
                  <p className="analytics-error" role="alert">
                    {funnelError}
                  </p>
                )}
                {funnelResults.length > 0 && (
                  <ol className="top-list">
                    {funnelResults.map((step) => {
                      const previous = funnelComparisonResults.find(
                        (item) => item.step === step.step,
                      );
                      return (
                        <li key={step.step}>
                          <span className="rank">{step.step}</span>
                          <span className="top-value">{step.value}</span>
                          <span className="top-count">
                            {formatCount(step.sessions)} · {formatRate(step.conversion_rate)}
                            {previous && (
                              <small>
                                Previous period: {formatCount(previous.sessions)} ·{" "}
                                {formatRate(previous.conversion_rate)}
                              </small>
                            )}
                          </span>
                        </li>
                      );
                    })}
                  </ol>
                )}
              </section>
              <GoalList
                items={analytics.goals}
                rangeLabel={
                  customRange ? `${customRange.from} – ${customRange.to}` : `Last ${rangeDays} days`
                }
              />
            </div>
            {!isSharedView && canEditProject && (
              <section className="analytics-card goal-management">
                <div className="card-heading">
                  <h3>Goal settings</h3>
                  <span>{goalDefinitions.length} configured</span>
                </div>
                <div className="goal-management-grid">
                  <label>
                    Existing goal
                    <select
                      value={selectedGoalId}
                      onChange={(event) =>
                        event.target.value
                          ? applyGoalDefinition(event.target.value)
                          : resetGoalForm()
                      }
                    >
                      <option value="">Create a new goal</option>
                      {goalDefinitions.map((goal) => (
                        <option key={goal.id} value={goal.id}>
                          {goal.name}
                        </option>
                      ))}
                    </select>
                  </label>
                  <label>
                    Goal name
                    <input
                      value={goalName}
                      maxLength={120}
                      placeholder="Pro plan signup"
                      onChange={(event) => setGoalName(event.target.value)}
                    />
                  </label>
                  <label>
                    Goal type
                    <select
                      value={goalType}
                      onChange={(event) => setGoalType(event.target.value as typeof goalType)}
                    >
                      <option value="event">Custom event</option>
                      <option value="pageview">Pageview</option>
                      <option value="revenue">Revenue event</option>
                    </select>
                  </label>
                  {goalType !== "pageview" ? (
                    <label>
                      Event name
                      <input
                        value={goalEventName}
                        maxLength={100}
                        placeholder="Signup"
                        onChange={(event) => setGoalEventName(event.target.value)}
                      />
                    </label>
                  ) : (
                    <label>
                      Pathname
                      <input
                        value={goalPathname}
                        maxLength={2048}
                        placeholder="/thank-you"
                        onChange={(event) => setGoalPathname(event.target.value)}
                      />
                    </label>
                  )}
                  {goalType === "revenue" && (
                    <>
                      <label>
                        Revenue property
                        <input
                          value={goalRevenueProperty}
                          maxLength={128}
                          placeholder="amount"
                          onChange={(event) => setGoalRevenueProperty(event.target.value)}
                        />
                      </label>
                      <label>
                        Currency property (optional)
                        <input
                          value={goalCurrencyProperty}
                          maxLength={128}
                          placeholder="currency"
                          onChange={(event) => setGoalCurrencyProperty(event.target.value)}
                        />
                      </label>
                    </>
                  )}
                  <label className="goal-property-filters">
                    Custom property filters (JSON, up to 3)
                    <textarea
                      value={goalPropertyFilters}
                      rows={3}
                      onChange={(event) => setGoalPropertyFilters(event.target.value)}
                    />
                  </label>
                </div>
                <div className="goal-management-actions">
                  <button
                    type="button"
                    onClick={() => void saveGoalDefinition()}
                    disabled={goalManagementLoading || !goalName.trim()}
                  >
                    {selectedGoalId ? "Update goal" : "Create goal"}
                  </button>
                  <button type="button" onClick={resetGoalForm} disabled={goalManagementLoading}>
                    New goal
                  </button>
                  <button
                    type="button"
                    onClick={() => void deleteGoalDefinition()}
                    disabled={goalManagementLoading || !selectedGoalId}
                  >
                    Delete goal
                  </button>
                </div>
                {goalManagementError && (
                  <p className="analytics-error" role="alert">
                    {goalManagementError}
                  </p>
                )}
              </section>
            )}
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
