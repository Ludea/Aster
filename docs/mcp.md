# Model Context Protocol (MCP)

Aster exposes a read-only MCP server at `POST /mcp`. AI assistants can query
project analytics through the same reports available in the dashboard. No
administrator token is accepted: MCP requests require a project read-scoped
API key (or a valid shared-dashboard token) in the bearer authorization header.

## Connect

Use the API base URL with `/mcp`, for example:

```text
https://analytics.example.com/mcp
```

Configure the client with:

- Transport: Streamable HTTP
- URL: `https://analytics.example.com/mcp`
- Authorization: `Bearer ast_live_...` (project read key)

The endpoint supports the stateless Streamable HTTP protocol version
`2026-07-28` and the `2025-11-25` initialize handshake for older clients.
It does not create server-side sessions and does not expose a GET/SSE stream.

## Security

- Every data tool call is authenticated against the project read key. Ingest-only
  keys and administrator tokens are rejected.
- The MCP server exposes read-only analytics tools; it cannot change projects,
  credentials, goals, alerts or Search Console settings.
- If a request includes an `Origin` header, its value must exactly match an
  origin in `ASTER_CORS_ORIGINS`. Native MCP clients that do not send an Origin
  header are supported.
- Keep the project read key in the MCP client's secret store. Do not put an
  administrator token in an AI assistant configuration.

## Available tools

The tool catalogue includes:

- Overview: `summary`, `timeseries`, `realtime`
- Acquisition: `top_referrers`, `channels`, `campaigns`, `ai_traffic`
- Content: `top_pages`, `entry_pages`, `exit_pages`, `content_performance`,
  `time_on_page`, `scroll_depth`, `not_found_pages`
- Conversions: `goals`, `funnel`, `journeys`
- Events: `top_events`, `raw_events`, `outbound_links`, `file_downloads`,
  `form_submissions`, `site_search`, `properties`
- Audience: `countries`, `regions`, `cities`, `devices`, `browsers`,
  `operating_systems`
- SEO: `search_console`

Most tools accept optional inclusive `from` and `to` dates, an IANA timezone,
and the same filters as the analytics API. The raw event tool returns at most
1,000 records per call. Search Console accepts dimensions `query`, `page`,
`country`, `device`, `date` and `searchAppearance`.

## Protocol

For current clients, each POST request includes
`MCP-Protocol-Version: 2026-07-28`, `Mcp-Method`, and, for `tools/call`,
`Mcp-Name`. The request's `params._meta` must include the same protocol
version and a `io.modelcontextprotocol/clientCapabilities` object. The
`Accept` header must include both `application/json` and
`text/event-stream`.

Example tool call:

```http
POST /mcp HTTP/1.1
Authorization: Bearer ast_live_...
Content-Type: application/json
Accept: application/json, text/event-stream
MCP-Protocol-Version: 2026-07-28
Mcp-Method: tools/call
Mcp-Name: summary

{
  "jsonrpc": "2.0",
  "id": 1,
  "method": "tools/call",
  "params": {
    "name": "summary",
    "arguments": {
      "from": "2026-12-01",
      "to": "2026-12-28",
      "timezone": "Europe/Paris"
    },
    "_meta": {
      "io.modelcontextprotocol/protocolVersion": "2026-07-28",
      "io.modelcontextprotocol/clientCapabilities": {}
    }
  }
}
```

Tool errors are returned as MCP tool results with `isError: true`; transport
and protocol errors use JSON-RPC error responses.
