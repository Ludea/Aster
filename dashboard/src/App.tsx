import { useEffect, useState } from "react";
import "./styles.css";

type Health = {
  status: string;
  service: string;
  version: string;
};

type DashboardProps = {
  apiBaseUrl?: string;
};

export default function Dashboard({ apiBaseUrl }: DashboardProps = {}) {
  const [health, setHealth] = useState<Health | null>(null);
  const [error, setError] = useState<string | null>(null);
  const apiBase = (
    apiBaseUrl ??
    import.meta.env.VITE_ASTER_API_BASE_URL ??
    ""
  ).replace(/\/+$/, "");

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
      <footer>
        ASTER <span>·</span> OPEN ANALYTICS INFRASTRUCTURE
      </footer>
    </main>
  );
}
