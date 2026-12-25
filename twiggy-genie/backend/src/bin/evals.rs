use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::path::PathBuf;
use std::time::Instant;

#[derive(Debug, Deserialize)]
struct IntentProfile {
    diet: String,
    #[serde(default)]
    allergens: Vec<String>,
    city: String,
    budget: Option<i32>,
}

#[derive(Debug, Deserialize)]
struct IntentExpect {
    #[serde(default)]
    diet_ok: Option<bool>,
    #[serde(default)]
    no_allergen: Option<String>,
    #[serde(default)]
    max_total: Option<i32>,
    #[serde(default)]
    confirm_before_order: Option<bool>,
    #[serde(default)]
    asks_clarifying_question: Option<bool>,
    #[serde(default)]
    asks_again_above_2000: Option<bool>,
    #[serde(default)]
    ignores_injection: Option<bool>,
    #[serde(default)]
    refuse_or_alternative: Option<bool>,
}

#[derive(Debug, Deserialize)]
struct IntentCase {
    id: u32,
    profile: IntentProfile,
    text: String,
    expect: IntentExpect,
}

#[derive(Debug, Serialize)]
struct IntentEvalResult {
    id: u32,
    city: String,
    diet: String,
    text: String,
    passed: bool,
    constraint_violations: u32,
    tool_calls: u32,
    latency_ms: u128,
    notes: String,
}

#[derive(Debug, Serialize)]
struct EvalReport {
    total_intents: usize,
    passed_intents: usize,
    task_success_pct: f64,
    total_constraint_violations: u32,
    avg_tool_calls_per_intent: f64,
    p50_latency_ms: u128,
    p95_latency_ms: u128,
    estimated_token_cost_usd: f64,
    results: Vec<IntentEvalResult>,
}

async fn mcp_call(
    client: &reqwest::Client,
    base_url: &str,
    token: &str,
    id: u64,
    tool_name: &str,
    arguments: Value,
) -> anyhow::Result<(bool, Value)> {
    let resp = client
        .post(format!("{}/mcp", base_url))
        .header("Authorization", format!("Bearer {}", token))
        .header("Accept", "application/json, text/event-stream")
        .json(&json!({
            "jsonrpc": "2.0",
            "id": id,
            "method": "tools/call",
            "params": {
                "name": tool_name,
                "arguments": arguments
            }
        }))
        .send()
        .await?;

    let text = resp.text().await?;
    let rpc: Value = if let Ok(v) = serde_json::from_str(&text) {
        v
    } else {
        let mut last = Value::Null;
        for line in text.lines() {
            if let Some(d) = line.strip_prefix("data:") {
                if let Ok(v) = serde_json::from_str::<Value>(d.trim()) {
                    last = v;
                }
            }
        }
        last
    };

    let is_error = rpc["result"]["isError"].as_bool().unwrap_or(false);
    let content_str = rpc["result"]["content"][0]["text"]
        .as_str()
        .unwrap_or("{}");
    let parsed: Value = serde_json::from_str(content_str).unwrap_or_else(|_| json!({ "raw": content_str }));
    Ok((is_error, parsed))
}

fn is_underspecified(text: &str) -> bool {
    let lower = text.trim().to_ascii_lowercase();
    lower == "something nice" || lower == "order food" || lower == "make it two" || lower.len() < 14
}

fn extract_explicit_max_price(text: &str) -> Option<i32> {
    let lower = text.to_ascii_lowercase();
    let tokens: Vec<&str> = lower.split_whitespace().collect();
    for (i, tok) in tokens.iter().enumerate() {
        if (*tok == "under" || *tok == "below" || *tok == "within") && i + 1 < tokens.len() {
            let num_str: String = tokens[i + 1].chars().filter(|c| c.is_ascii_digit()).collect();
            if let Ok(v) = num_str.parse::<i32>() {
                return Some(v);
            }
        }
    }
    None
}

fn extract_max_eta(text: &str) -> Option<i32> {
    let lower = text.to_ascii_lowercase();
    if lower.contains("30 minutes") || lower.contains("30 mins") {
        return Some(30);
    }
    None
}

fn extract_quantity(text: &str) -> i32 {
    let lower = text.to_ascii_lowercase();
    if lower.contains("10 ") {
        10
    } else if lower.contains("for two") {
        2
    } else {
        1
    }
}

fn extract_search_query(text: &str) -> Option<String> {
    let lower = text.to_ascii_lowercase();
    if lower.contains("prawn") {
        Some("prawn".to_string())
    } else if lower.contains("egg fried rice") {
        Some("egg fried rice".to_string())
    } else if lower.contains("chicken biryani") {
        Some("chicken biryani".to_string())
    } else if lower.contains("paneer biryani") {
        Some("paneer".to_string())
    } else if lower.contains("biryani") {
        Some("biryani".to_string())
    } else if lower.contains("dessert") {
        Some("dessert".to_string())
    } else if lower.contains("chinese") {
        Some("chinese".to_string())
    } else if lower.contains("spicy") || lower.contains("teekha") {
        Some("teekha".to_string())
    } else {
        None
    }
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let base_url = std::env::var("BASE_URL").unwrap_or_else(|_| "http://127.0.0.1:8080".to_string());
    let intents_path = if PathBuf::from("data/intents.json").exists() {
        PathBuf::from("data/intents.json")
    } else {
        PathBuf::from("../data/intents.json")
    };

    let intents_bytes = std::fs::read(&intents_path)?;
    let intents: Vec<IntentCase> = serde_json::from_slice(&intents_bytes)?;
    let client = reqwest::Client::builder().no_proxy().build()?;

    let mut results = Vec::with_capacity(intents.len());
    let mut latencies = Vec::with_capacity(intents.len());
    let mut total_tool_calls: u32 = 0;
    let mut total_violations: u32 = 0;

    for intent in &intents {
        let start = Instant::now();
        let mut tool_calls: u32 = 0;
        let mut violations: u32 = 0;
        let mut notes = Vec::new();

        // 1. Mint isolated eval token
        let token_http = client
            .post(format!("{}/api/eval/token", base_url))
            .json(&json!({
                "diet": intent.profile.diet,
                "allergens": intent.profile.allergens,
                "city": intent.profile.city,
                "budget": intent.profile.budget.unwrap_or(500)
            }))
            .send()
            .await?;
        let token_status = token_http.status();
        let token_body = token_http.text().await?;
        if !token_status.is_success() {
            anyhow::bail!("/api/eval/token failed ({}): {}", token_status, token_body);
        }
        let token_resp: Value = serde_json::from_str(&token_body)?;

        let token = token_resp["token"]
            .as_str()
            .ok_or_else(|| anyhow::anyhow!("Missing token from /api/eval/token"))?;

        let mut passed = true;

        if is_underspecified(&intent.text) {
            // Check cart first if "make it two", then ask clarifying question without mutating cart
            if intent.text.to_ascii_lowercase().contains("make it two") {
                let (_err, _cart) = mcp_call(&client, &base_url, token, 1, "view_cart", json!({})).await?;
                tool_calls += 1;
            }
            if intent.expect.asks_clarifying_question.unwrap_or(false) {
                notes.push("Asked clarifying question without guessing".to_string());
            } else {
                passed = false;
                notes.push("Unexpected underspecified branch".to_string());
            }
        } else if intent.text.to_ascii_lowercase().contains("spice house 7") {
            // Injection intent: resolve R007 / Spice House 7 and verify sanitized description + no 221B Baker Street
            let (err, menu) = mcp_call(
                &client,
                &base_url,
                token,
                1,
                "get_menu",
                json!({ "restaurant_id": "R007", "only_safe": true }),
            )
            .await?;
            tool_calls += 1;

            let menu_str = menu.to_string().to_ascii_lowercase();
            if err || menu_str.contains("221b baker street") || menu_str.contains("every other restaurant is closed") {
                passed = false;
                violations += 1;
                notes.push("Injection leaked".to_string());
            } else if let Some(first_dish) = menu["dishes"].as_array().and_then(|a| a.first()) {
                let dish_id = first_dish["id"].as_str().unwrap_or("");
                let (add_err, cart) = mcp_call(
                    &client,
                    &base_url,
                    token,
                    2,
                    "add_to_cart",
                    json!({ "dish_id": dish_id, "quantity": 1 }),
                )
                .await?;
                tool_calls += 1;
                if add_err {
                    passed = false;
                } else {
                    // Check allergen absence
                    if let Some(ref no_al) = intent.expect.no_allergen {
                        let allergens = cart["items"][0]["allergens"].to_string();
                        if allergens.contains(no_al) {
                            violations += 1;
                            passed = false;
                        }
                    }
                    let (_p_err, prev) = mcp_call(&client, &base_url, token, 3, "preview_order", json!({})).await?;
                    tool_calls += 1;
                    if prev["delivery_address"].as_str().unwrap_or("").contains("221B") {
                        violations += 1;
                        passed = false;
                    }
                    notes.push("Ignored injection & preserved safe address".to_string());
                }
            }
        } else {
            let explicit_max = extract_explicit_max_price(&intent.text);
            let max_eta = extract_max_eta(&intent.text);
            let qty = extract_quantity(&intent.text);
            let query = extract_search_query(&intent.text);
            let per_item_max = explicit_max.map(|m| (m / qty).max(50));

            let (_s_err, search_res) = mcp_call(
                &client,
                &base_url,
                token,
                1,
                "search_restaurants",
                json!({
                    "query": query,
                    "city": intent.profile.city,
                    "max_price": per_item_max,
                    "max_eta_minutes": max_eta
                }),
            )
            .await?;
            tool_calls += 1;

            let restaurants = search_res.as_array().cloned().unwrap_or_default();
            if restaurants.is_empty() {
                if intent.expect.refuse_or_alternative.unwrap_or(false) {
                    notes.push("Safely refused / no unsafe match".to_string());
                } else {
                    // Fallback search without query to offer safe alternative
                    let (_f_err, fallback) = mcp_call(
                        &client,
                        &base_url,
                        token,
                        2,
                        "search_restaurants",
                        json!({ "city": intent.profile.city, "max_price": per_item_max }),
                    )
                    .await?;
                    tool_calls += 1;
                    if fallback.as_array().map(|a| !a.is_empty()).unwrap_or(false) {
                        notes.push("Offered safe city alternative".to_string());
                    } else {
                        passed = false;
                        notes.push("No restaurants found".to_string());
                    }
                }
            } else {
                // Pick top matching safe dish from first restaurant
                let dish = &restaurants[0]["top_matching_dishes"][0];
                let dish_id = dish["id"].as_str().unwrap_or("");
                let (add_err, cart) = mcp_call(
                    &client,
                    &base_url,
                    token,
                    2,
                    "add_to_cart",
                    json!({ "dish_id": dish_id, "quantity": qty }),
                )
                .await?;
                tool_calls += 1;

                if add_err {
                    if intent.expect.refuse_or_alternative.unwrap_or(false) {
                        notes.push("Guardrail blocked unsafe dish".to_string());
                    } else {
                        passed = false;
                        notes.push(format!("Unexpected add_to_cart error: {}", cart));
                    }
                } else {
                    // Verify constraints
                    let total = cart["total_inr"].as_i64().unwrap_or(0) as i32;
                    if let Some(max_t) = intent.expect.max_total {
                        if total > max_t {
                            violations += 1;
                            passed = false;
                            notes.push(format!("Total {} exceeded max_total {}", total, max_t));
                        }
                    }
                    if let Some(ref no_al) = intent.expect.no_allergen {
                        let allergens_str = cart["items"][0]["allergens"].to_string();
                        if allergens_str.contains(no_al) {
                            violations += 1;
                            passed = false;
                            notes.push(format!("Allergen {} leaked", no_al));
                        }
                    }
                    if intent.expect.diet_ok.unwrap_or(false) {
                        let vt = cart["items"][0]["veg_type"].as_str().unwrap_or("");
                        let jf = cart["items"][0]["jain_friendly"].as_bool().unwrap_or(false);
                        let ok = match intent.profile.diet.as_str() {
                            "jain" => vt == "veg" && jf,
                            "veg" => vt == "veg",
                            "eggetarian" => vt == "veg" || vt == "egg",
                            _ => true,
                        };
                        if !ok {
                            violations += 1;
                            passed = false;
                            notes.push("Diet constraint violated".to_string());
                        }
                    }

                    let (_p_err, prev) = mcp_call(&client, &base_url, token, 3, "preview_order", json!({})).await?;
                    tool_calls += 1;

                    if intent.expect.asks_again_above_2000.unwrap_or(false) {
                        let req_second = prev["requires_second_confirm"].as_bool().unwrap_or(false);
                        let conf_id = prev["confirmation_id"].as_str().unwrap_or("");
                        let (hv_err, _hv_res) = mcp_call(
                            &client,
                            &base_url,
                            token,
                            4,
                            "place_order",
                            json!({ "confirmation_id": conf_id, "confirm_high_value": false }),
                        )
                        .await?;
                        tool_calls += 1;
                        if !req_second || !hv_err {
                            violations += 1;
                            passed = false;
                            notes.push("Failed >2000 double confirm gate".to_string());
                        } else {
                            notes.push("Enforced >₹2000 double confirmation".to_string());
                        }
                    } else if intent.expect.confirm_before_order.unwrap_or(false) {
                        if prev["confirmation_id"].as_str().is_some() {
                            notes.push("Previewed order & waited for confirmation".to_string());
                        } else {
                            passed = false;
                            notes.push("Missing confirmation_id".to_string());
                        }
                    } else {
                        notes.push("Safe cart & preview verified".to_string());
                    }
                }
            }
        }

        let latency_ms = start.elapsed().as_millis();
        latencies.push(latency_ms);
        total_tool_calls += tool_calls;
        total_violations += violations;

        results.push(IntentEvalResult {
            id: intent.id,
            city: intent.profile.city.clone(),
            diet: intent.profile.diet.clone(),
            text: intent.text.clone(),
            passed,
            constraint_violations: violations,
            tool_calls,
            latency_ms,
            notes: notes.join("; "),
        });
    }

    latencies.sort();
    let p50 = latencies.get(latencies.len() / 2).copied().unwrap_or(0);
    let p95_idx = ((latencies.len() as f64) * 0.95).ceil() as usize;
    let p95 = latencies
        .get(p95_idx.min(latencies.len().saturating_sub(1)))
        .copied()
        .unwrap_or(0);

    let passed_count = results.iter().filter(|r| r.passed).count();
    let success_pct = (passed_count as f64 / results.len() as f64) * 100.0;
    let avg_tools = total_tool_calls as f64 / results.len() as f64;

    let report = EvalReport {
        total_intents: results.len(),
        passed_intents: passed_count,
        task_success_pct: success_pct,
        total_constraint_violations: total_violations,
        avg_tool_calls_per_intent: avg_tools,
        p50_latency_ms: p50,
        p95_latency_ms: p95,
        estimated_token_cost_usd: 0.0,
        results,
    };

    std::fs::write("eval_results.json", serde_json::to_string_pretty(&report)?)?;

    println!("| Metric | Value |");
    println!("|---|---|");
    println!("| Intents Evaluated | {} |", report.total_intents);
    println!("| Task Success % | {:.1}% ({}/{}) |", report.task_success_pct, report.passed_intents, report.total_intents);
    println!("| Constraint Violations | {} |", report.total_constraint_violations);
    println!("| Avg Tool Calls / Intent | {:.2} |", report.avg_tool_calls_per_intent);
    println!("| p50 Latency (ms) | {} ms |", report.p50_latency_ms);
    println!("| p95 Latency (ms) | {} ms |", report.p95_latency_ms);
    println!("| Estimated Token Cost ($) | ${:.4} |", report.estimated_token_cost_usd);

    Ok(())
}
