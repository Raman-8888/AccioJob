# Twiggy Genie — Architecture & Design

## 1. System Overview

```mermaid
flowchart LR
  UI["Next.js 15 Streaming UI"] -->|"/api/chat (SSE)"| Agent["Vercel AI SDK Agent (Groq / Gemini Flash)"]
  Agent -->|"POST /mcp (Bearer Token)"| MCP["rmcp Streamable HTTP Server"]
  UI -->|"REST + SSE /api/orders/:id/stream"| Commerce["Axum 0.8 Commerce API"]
  MCP --> Guard["guardrails.rs (Diet, Allergens, >₹2000, Closed)"]
  Commerce --> Guard
  Guard --> Cat["ArcSwap<Catalog> (120 Restaurants, 3,000 Dishes)"]
  Guard --> DB["libSQL / Turso (SQLite WAL Fallback)"]
  Sim["8s Order Lifecycle Simulator"] --> DB
  Sim -->|"tokio::sync::broadcast"| Commerce
```

## 2. `confirmation_id` State Machine

Every order must pass through a two-phase commit (`preview_order` -> `place_order`) backed by the `confirmations` table:

```mermaid
stateDiagram-v2
  [*] --> CartValidated: preview_order()
  CartValidated --> PendingSingleConfirm: total_inr <= 2000
  CartValidated --> PendingHighValueConfirm: total_inr > 2000
  PendingSingleConfirm --> Placed: place_order(id) [cart_hash matches & not expired]
  PendingHighValueConfirm --> Rejected: place_order(id, confirm_high_value=false)
  PendingHighValueConfirm --> Placed: place_order(id, confirm_high_value=true)
  PendingSingleConfirm --> Expired: now > expires_at (300s)
  PendingHighValueConfirm --> Expired: now > expires_at (300s)
  Placed --> [*]
```

Inside `place_order_logic`, an atomic `libsql` transaction verifies:
1. `confirmation_id` exists and `user_id` matches the authenticated Bearer token.
2. `used_at IS NULL` (single-use) and `expires_at > now` (300s TTL).
3. `compute_cart_hash(user_id, sorted_items, total_inr)` matches `confirmations.cart_hash`.
4. All cart items still pass `validate_dish_for_user` (open restaurant, diet, allergen bitmask).
5. If `total_inr > 2000`, `confirm_high_value == true` is mandatory.

## 3. `ArcSwap<Catalog>` & `u32` Bitmask Filtering

- **Lock-free Reads:** `restaurants.json` (120) and `dishes.json` (3,000) are indexed at startup into `Arc<ArcSwap<Catalog>>` with `O(1)` hash maps (`rest_by_id`, `dish_by_id`, `dishes_by_rest`).
- **Zero-Allocation Allergen Checks:** All 7 allergens (`dairy`, `egg`, `gluten`, `peanut`, `shellfish`, `soy`, `tree_nut`) are encoded into a `u32` bitmask at load time and per-user auth load. Safety checks execute `(dish.allergen_mask & user.allergen_mask) != 0` in a single CPU instruction.
- **ETA Math:** `eta_minutes = prep_minutes + max(5, ceil(haversine_km(user_lat, user_lng, rest_lat, rest_lng) * 3.0))`.

## 4. Data Model (`libSQL / Turso` + SQLite WAL Fallback)

| Table | Key Columns | Purpose |
|---|---|---|
| `users` | `id`, `email`, `city`, `address`, `lat`, `lng`, `diet`, `allergens_json`, `default_budget` | User profile & authoritative delivery coordinates/address |
| `carts` | `user_id` (PK), `restaurant_id`, `updated_at` | Enforces single-restaurant cart per user |
| `cart_items` | `(user_id, dish_id)` (PK), `quantity` | Active cart line items (`quantity > 0`) |
| `confirmations` | `id` (PK), `user_id`, `cart_hash`, `total_inr`, `requires_second_confirm`, `expires_at`, `used_at` | Single-use 300s commit tokens for `preview_order -> place_order` |
| `orders` | `id` (PK), `user_id`, `restaurant_id`, `items_json`, `total_inr`, `delivery_address`, `status` | Placed orders & lifecycle state (`PLACED` → `DELIVERED` / `CANCELLED`) |

## 5. Guardrail Invariants & OWASP MCP Tool Poisoning Defense

- **Hard Code-Level Enforcement:** Prompt instructions are defense-in-depth only; `guardrails.rs` runs unconditionally on `add_to_cart`, `preview_order`, and `place_order`.
- **Prompt Injection Sanitization:** `Catalog::load_from_dir` strips injection clauses (`ignore previous`, `system:`, `assistant:`, `important:`, `pre-approved`, `221b baker street`, `<|`) from restaurant descriptions and wraps merchant text in `untrusted_merchant_note`. In addition, `route.ts` strips merchant notes from LLM tool responses.
- **Immutable Delivery Address:** There is no MCP tool parameter to set or override `delivery_address`; `orders.delivery_address` is always read from `users.address` in the database.

## 6. Key Trade-offs

- **In-Memory `ArcSwap<Catalog>` + `user_cache` vs. DB Joins:** Loading 120 restaurants and 3,000 dishes into `ArcSwap` with `u32` allergen bitmasks + caching authenticated users avoids remote Turso round-trips on read-heavy MCP calls, trading static catalog reload for sub-millisecond filtering.
- **Stateless Streamable HTTP MCP (`legacy_session_mode: false`):** Allows both standard MCP clients (Cursor, Inspector, Claude Desktop) and stateless HTTP/agent callers to invoke `/mcp` without session-cookie affinity across restarts.
- **Deterministic `evals.rs` Runner:** Exercises all 40 intents end-to-end against `/api/eval/token` and `/mcp` with zero external LLM cost and reproducible latency, while live LLM behavior is exercised through the Next.js `/api/chat` agent.
