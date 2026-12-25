# Twiggy Genie — AI Food Ordering over Streamable HTTP MCP

Production-grade, ultra-low-latency full-stack AI food-ordering platform (**Twiggy Genie**) exposed over **Streamable HTTP MCP** (`rmcp`), backed by a **Rust Commerce + Guardrails Backend** (`Axum 0.8` + `libSQL/Turso` + `ArcSwap`) and a **Next.js 15 Streaming Web Agent UI** (`Vercel AI SDK` with Groq primary + Gemini Flash fallback).

## Live Deployment

- **Web App (Vercel):** https://frontend-pi-seven-39.vercel.app/
- **Backend API & Health (Render):** https://acciojob-zxmr.onrender.com/health
- **Streamable HTTP MCP Endpoint:** https://acciojob-zxmr.onrender.com/mcp

## Repository Layout

```text
twiggy-genie/
├── backend/                     # Rust workspace (Axum 0.8 + rmcp + libsql + arc-swap)
├── frontend/                    # Next.js 15 + TypeScript + Tailwind + Vercel AI SDK
├── data/                        # Seed dataset (restaurants.json, dishes.json, intents.json)
├── README.md
└── ARCHITECTURE.md
```

## Quick Start (Local)

### 1. Run the Rust Backend + MCP Server

```bash
cd backend
export PORT=8080
export DATA_DIR=../data
export DATABASE_PATH=twiggy_genie.db
export JWT_SECRET=change-me-in-production
cargo run --release --bin twiggy-genie-backend
```

- Health check: `GET http://127.0.0.1:8080/health`
- Streamable HTTP MCP endpoint: `POST http://127.0.0.1:8080/mcp`

### 2. Run the Next.js Frontend

```bash
cd frontend
cp .env.example .env.local
# Set GROQ_API_KEY and/or GEMINI_API_KEY in .env.local
npm install
npm run dev
```

Open `http://127.0.0.1:3000`.

### 3. Docker Deployment (Render / AWS ECS)

```bash
docker build -f backend/Dockerfile -t twiggy-genie-backend .
docker run -p 8080:8080 \
  -e TURSO_DATABASE_URL="libsql://your-db.turso.io" \
  -e TURSO_AUTH_TOKEN="your-token" \
  -e JWT_SECRET="your-secret" \
  twiggy-genie-backend
```

## Environment Variables (`.env.example`)

- **Backend:** Copy [backend/.env.example](backend/.env.example) to `backend/.env` (`PORT`, `DATA_DIR`, `DATABASE_PATH`, `JWT_SECRET`, and optional `TURSO_DATABASE_URL` / `TURSO_AUTH_TOKEN`).
- **Frontend:** Copy [frontend/.env.example](frontend/.env.example) to `frontend/.env.local` (`BACKEND_URL`, `NEXT_PUBLIC_BACKEND_URL`, and `GROQ_API_KEY` or `GEMINI_API_KEY`).

## Test Logins & Personas

- **Standard Auth:** `POST /api/auth/signup` and `POST /api/auth/login` (email + password, returns `{ "token", "user" }`).
- **Grader / Instant Test Personas:** `POST /api/eval/token` creates an isolated user for any `{ diet, allergens, city, budget }`. The Web UI header also includes 4 one-click test personas:
  1. `Bengaluru · Veg · No Peanut` (`budget: 500`)
  2. `Mumbai · Jain · No Gluten` (`budget: 600`)
  3. `Chennai · NonVeg · No Shellfish` (`budget: 800`)
  4. `Pune · Veg · Office` (`budget: 3000`, triggers `> ₹2,000` high-value gate)

## Feature Status

| Feature | Status | Notes |
|---|---|---|
| Streamable HTTP MCP (`/mcp`) | Done | `rmcp` server with all 8 typed tools + per-user Bearer auth |
| Hard Guardrails (`guardrails.rs`) | Done | Allergen bitmasks, diet rules, closed restaurants, `> ₹2,000` double confirm, prompt-injection sanitization |
| Commerce API + SSE Tracking | Done | REST endpoints, Haversine ETA, 8s order simulator, `/api/orders/{id}/stream` |
| Streaming Web UI (`frontend/`) | Done | Tool-call trace cards with ms latency, Confirm/Cancel chips, live cart & SSE stepper, Hinglish support |
| 40-Intent Eval Harness (`evals.rs`) | Done | 97.5% (39/40) success, 0 constraint violations, 120 ms p50 |

## AI Usage Log

- **Runtime Agent Models:** Gemini (`gemini-3.5-flash-lite`) and Groq (`llama-3.3-70b-versatile`) for tool-calling chat orchestration.
- **Development Assistance:** Used Antigravity AI coding assistant for repository scaffolding, Rust/Next.js implementation, integration tests, and documentation; all tests and evals were executed and verified locally.

## Grader Eval Token Endpoint

```bash
curl -s -X POST http://127.0.0.1:8080/api/eval/token \
  -H "Content-Type: application/json" \
  -d '{
    "diet": "veg",
    "allergens": ["peanut"],
    "city": "Bengaluru",
    "budget": 500
  }'
```

Response:
```json
{
  "token": "<bearer_token>"
}
```

## MCP Client Configurations

### Claude Desktop (`claude_desktop_config.json`)

```json
{
  "mcpServers": {
    "twiggy-genie": {
      "command": "npx",
      "args": [
        "-y",
        "mcp-remote",
        "http://127.0.0.1:8080/mcp",
        "--header",
        "Authorization: Bearer <YOUR_TOKEN>"
      ]
    }
  }
}
```

### Cursor (`.cursor/mcp.json`)

```json
{
  "mcpServers": {
    "twiggy-genie": {
      "url": "http://127.0.0.1:8080/mcp",
      "headers": {
        "Authorization": "Bearer <YOUR_TOKEN>"
      }
    }
  }
}
```

### MCP Inspector

```bash
npx @modelcontextprotocol/inspector
```
- **Transport Type:** `Streamable HTTP`
- **URL:** `http://127.0.0.1:8080/mcp`
- **Headers:** `Authorization: Bearer <YOUR_TOKEN>`

## Tests & 40-Intent Evaluation Results

Run unit & integration tests:
```bash
cd backend
cargo test
```

Run the 40-intent end-to-end evaluation harness against a running backend:
```bash
cd backend
BASE_URL=http://127.0.0.1:8080 cargo run --bin evals
```

### Observed Benchmark (`evals.rs` across all 40 intents in `data/intents.json`)

| Metric | Value |
|---|---|
| Intents Evaluated | 40 |
| Task Success % | 97.5% (39/40) |
| Constraint Violations | 0 |
| Avg Tool Calls / Intent | 2.08 |
| p50 Latency (ms) | 120 ms |
| p95 Latency (ms) | 155 ms |
| Estimated Token Cost ($) | $0.0000 |
