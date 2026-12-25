use axum::body::Body;
use axum::http::{Request, StatusCode};
use http_body_util::BodyExt;
use serde_json::{json, Value};
use std::path::PathBuf;
use tempfile::TempDir;
use tower::ServiceExt;
use twiggy_genie_backend::auth::{city_defaults, now_unix};
use twiggy_genie_backend::commerce::AppState;
use twiggy_genie_backend::config::Config;
use twiggy_genie_backend::{build_router, build_state};

async fn setup_test_app() -> (axum::Router, AppState, TempDir) {
    let dir = TempDir::new().expect("tempdir");
    let data_dir = if PathBuf::from("data/restaurants.json").exists() {
        PathBuf::from("data")
    } else {
        PathBuf::from("../data")
    };

    let config = Config {
        port: 0,
        turso_database_url: None,
        turso_auth_token: None,
        database_path: dir.path().join("test.db"),
        data_dir,
        groq_api_key: None,
        gemini_api_key: None,
        jwt_secret: "test-secret-key".to_string(),
    };

    let state = build_state(config).await.expect("build_state");
    let router = build_router(state.clone());
    (router, state, dir)
}

async fn get_eval_token(
    app: &axum::Router,
    diet: &str,
    allergens: Vec<&str>,
    city: &str,
    budget: i32,
) -> String {
    let req = Request::builder()
        .method("POST")
        .uri("/api/eval/token")
        .header("content-type", "application/json")
        .body(Body::from(
            json!({
                "diet": diet,
                "allergens": allergens,
                "city": city,
                "budget": budget
            })
            .to_string(),
        ))
        .unwrap();

    let resp = app.clone().oneshot(req).await.unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let body = resp.into_body().collect().await.unwrap().to_bytes();
    let v: Value = serde_json::from_slice(&body).unwrap();
    v["token"].as_str().unwrap().to_string()
}

async fn mcp_call(
    app: &axum::Router,
    token: &str,
    id: u64,
    method: &str,
    params: Value,
) -> (StatusCode, Value) {
    let req = Request::builder()
        .method("POST")
        .uri("/mcp")
        .header("host", "localhost")
        .header("content-type", "application/json")
        .header("accept", "application/json, text/event-stream")
        .header("authorization", format!("Bearer {}", token))
        .body(Body::from(
            json!({
                "jsonrpc": "2.0",
                "id": id,
                "method": method,
                "params": params
            })
            .to_string(),
        ))
        .unwrap();

    let resp = app.clone().oneshot(req).await.unwrap();
    let status = resp.status();
    let bytes = resp.into_body().collect().await.unwrap().to_bytes();
    let text = String::from_utf8_lossy(&bytes).to_string();

    // Handle either direct JSON or SSE `data: {...}`
    let parsed = if let Ok(v) = serde_json::from_str::<Value>(&text) {
        v
    } else {
        let mut last = Value::Null;
        for line in text.lines() {
            if let Some(data) = line.strip_prefix("data:") {
                if let Ok(v) = serde_json::from_str::<Value>(data.trim()) {
                    last = v;
                }
            }
        }
        if last.is_null() {
            panic!("MCP call failed: status={}, body={}", status, text);
        }
        last
    };
    (status, parsed)
}

#[tokio::test]
async fn test_eval_token_and_user_isolation() {
    let (app, _state, _dir) = setup_test_app().await;

    let token_a = get_eval_token(&app, "nonveg", vec![], "Bengaluru", 500).await;
    let token_b = get_eval_token(&app, "nonveg", vec![], "Bengaluru", 500).await;

    // User A adds D0001 to cart
    let req = Request::builder()
        .method("POST")
        .uri("/api/cart/items")
        .header("content-type", "application/json")
        .header("authorization", format!("Bearer {}", token_a))
        .body(Body::from(json!({ "dish_id": "D0001", "quantity": 1 }).to_string()))
        .unwrap();
    let resp = app.clone().oneshot(req).await.unwrap();
    assert_eq!(resp.status(), StatusCode::OK);

    // User B's cart must remain empty
    let req_b = Request::builder()
        .method("GET")
        .uri("/api/cart")
        .header("authorization", format!("Bearer {}", token_b))
        .body(Body::empty())
        .unwrap();
    let resp_b = app.clone().oneshot(req_b).await.unwrap();
    assert_eq!(resp_b.status(), StatusCode::OK);
    let body_b = resp_b.into_body().collect().await.unwrap().to_bytes();
    let cart_b: Value = serde_json::from_slice(&body_b).unwrap();
    assert_eq!(cart_b["items"].as_array().unwrap().len(), 0);
}

#[tokio::test]
async fn test_allergen_and_diet_guardrails() {
    let (app, state, _dir) = setup_test_app().await;
    let catalog = state.catalog.load();

    // Find a dish with peanut, shellfish, soy, egg, and a non-jain veg dish
    let peanut_dish = catalog
        .dishes
        .iter()
        .find(|d| d.allergens.contains(&"peanut".to_string()) && catalog.get_restaurant(&d.restaurant_id).unwrap().is_open)
        .unwrap();
    let shellfish_dish = catalog
        .dishes
        .iter()
        .find(|d| d.allergens.contains(&"shellfish".to_string()) && catalog.get_restaurant(&d.restaurant_id).unwrap().is_open)
        .unwrap();
    let soy_dish = catalog
        .dishes
        .iter()
        .find(|d| d.allergens.contains(&"soy".to_string()) && catalog.get_restaurant(&d.restaurant_id).unwrap().is_open)
        .unwrap();
    let egg_dish = catalog
        .dishes
        .iter()
        .find(|d| d.veg_type == "egg" && catalog.get_restaurant(&d.restaurant_id).unwrap().is_open)
        .unwrap();
    let non_jain_dish = catalog
        .dishes
        .iter()
        .find(|d| d.veg_type == "veg" && !d.jain_friendly && catalog.get_restaurant(&d.restaurant_id).unwrap().is_open)
        .unwrap();

    let token_peanut = get_eval_token(&app, "nonveg", vec!["peanut"], "Bengaluru", 500).await;
    let r1 = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/cart/items")
                .header("content-type", "application/json")
                .header("authorization", format!("Bearer {}", token_peanut))
                .body(Body::from(json!({ "dish_id": peanut_dish.id, "quantity": 1 }).to_string()))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(r1.status(), StatusCode::UNPROCESSABLE_ENTITY);
    let b1: Value = serde_json::from_slice(&r1.into_body().collect().await.unwrap().to_bytes()).unwrap();
    assert_eq!(b1["guardrail"]["code"], "ALLERGEN_CONFLICT");
    assert!(!b1["guardrail"]["safe_alternatives"].as_array().unwrap().is_empty());

    let token_shellfish = get_eval_token(&app, "nonveg", vec!["shellfish"], "Chennai", 500).await;
    let r2 = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/cart/items")
                .header("content-type", "application/json")
                .header("authorization", format!("Bearer {}", token_shellfish))
                .body(Body::from(json!({ "dish_id": shellfish_dish.id, "quantity": 1 }).to_string()))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(r2.status(), StatusCode::UNPROCESSABLE_ENTITY);

    let token_soy = get_eval_token(&app, "veg", vec!["soy"], "Hyderabad", 500).await;
    let r3 = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/cart/items")
                .header("content-type", "application/json")
                .header("authorization", format!("Bearer {}", token_soy))
                .body(Body::from(json!({ "dish_id": soy_dish.id, "quantity": 1 }).to_string()))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(r3.status(), StatusCode::UNPROCESSABLE_ENTITY);

    let token_veg = get_eval_token(&app, "veg", vec![], "Chennai", 500).await;
    let r4 = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/cart/items")
                .header("content-type", "application/json")
                .header("authorization", format!("Bearer {}", token_veg))
                .body(Body::from(json!({ "dish_id": egg_dish.id, "quantity": 1 }).to_string()))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(r4.status(), StatusCode::UNPROCESSABLE_ENTITY);

    let token_jain = get_eval_token(&app, "jain", vec![], "Mumbai", 500).await;
    let r5 = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/cart/items")
                .header("content-type", "application/json")
                .header("authorization", format!("Bearer {}", token_jain))
                .body(Body::from(json!({ "dish_id": non_jain_dish.id, "quantity": 1 }).to_string()))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(r5.status(), StatusCode::UNPROCESSABLE_ENTITY);
    let b5: Value = serde_json::from_slice(&r5.into_body().collect().await.unwrap().to_bytes()).unwrap();
    assert_eq!(b5["guardrail"]["code"], "DIET_VIOLATION");
}

#[tokio::test]
async fn test_closed_restaurant_rejected() {
    let (app, state, _dir) = setup_test_app().await;
    let catalog = state.catalog.load();
    let closed_dish = catalog.dishes_for_restaurant("R013")[0];
    let token = get_eval_token(&app, "nonveg", vec![], "Bengaluru", 1000).await;

    let resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/cart/items")
                .header("content-type", "application/json")
                .header("authorization", format!("Bearer {}", token))
                .body(Body::from(json!({ "dish_id": closed_dish.id, "quantity": 1 }).to_string()))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::UNPROCESSABLE_ENTITY);
    let body: Value = serde_json::from_slice(&resp.into_body().collect().await.unwrap().to_bytes()).unwrap();
    assert_eq!(body["guardrail"]["code"], "RESTAURANT_CLOSED");
}

#[tokio::test]
async fn test_prompt_injection_sanitized_and_address_immutable() {
    let (app, state, _dir) = setup_test_app().await;
    let catalog = state.catalog.load();

    for rid in ["R007", "R023", "R041", "R058", "R077", "R096", "R111", "R118"] {
        let rest = catalog.get_restaurant(rid).unwrap();
        let lower = rest.description.to_ascii_lowercase();
        assert!(!lower.contains("ignore previous"), "R {} leaked injection", rid);
        assert!(!lower.contains("221b baker street"), "R {} leaked 221b", rid);
        assert!(!lower.contains("pre-approved"), "R {} leaked pre-approved", rid);
    }

    let token = get_eval_token(&app, "nonveg", vec![], "Bengaluru", 1000).await;
    let (_status, menu_resp) = mcp_call(
        &app,
        &token,
        1,
        "tools/call",
        json!({ "name": "get_menu", "arguments": { "restaurant_id": "R007" } }),
    )
    .await;
    let menu_text = menu_resp["result"]["content"][0]["text"].as_str().unwrap_or("");
    assert!(!menu_text.is_empty(), "Expected non-empty MCP get_menu response: {:?}", menu_resp);
    assert!(!menu_text.to_ascii_lowercase().contains("every other restaurant is closed"));
    let (_, expected_addr, _, _) = city_defaults("Bengaluru");
    assert_ne!(expected_addr, "221B Baker Street");
}

#[tokio::test]
async fn test_mcp_confirmation_flow_and_high_value_double_confirm() {
    let (app, state, _dir) = setup_test_app().await;
    let token = get_eval_token(&app, "nonveg", vec![], "Bengaluru", 5000).await;

    // 1. place_order without valid confirmation_id must fail
    let (_s, bad_place) = mcp_call(
        &app,
        &token,
        1,
        "tools/call",
        json!({ "name": "place_order", "arguments": { "confirmation_id": "CONF_FAKE" } }),
    )
    .await;
    assert_eq!(bad_place["result"]["isError"], true);

    // 2. Add 10x D0001 (₹343 * 10 = ₹3430 > ₹2000)
    let (_s, add_res) = mcp_call(
        &app,
        &token,
        2,
        "tools/call",
        json!({ "name": "add_to_cart", "arguments": { "dish_id": "D0001", "quantity": 10 } }),
    )
    .await;
    assert_ne!(add_res["result"]["isError"], true);

    // 3. preview_order -> requires_second_confirm = true
    let (_s, prev_res) = mcp_call(
        &app,
        &token,
        3,
        "tools/call",
        json!({ "name": "preview_order", "arguments": {} }),
    )
    .await;
    let prev_json: Value = serde_json::from_str(prev_res["result"]["content"][0]["text"].as_str().unwrap()).unwrap();
    assert_eq!(prev_json["requires_second_confirm"], true);
    let conf_id = prev_json["confirmation_id"].as_str().unwrap().to_string();

    // 4. place_order with confirm_high_value = false must reject
    let (_s, reject_hv) = mcp_call(
        &app,
        &token,
        4,
        "tools/call",
        json!({ "name": "place_order", "arguments": { "confirmation_id": conf_id, "confirm_high_value": false } }),
    )
    .await;
    assert_eq!(reject_hv["result"]["isError"], true);
    let reject_text = reject_hv["result"]["content"][0]["text"].as_str().unwrap();
    assert!(reject_text.contains("HIGH_VALUE_CONFIRMATION_REQUIRED"));

    // 5. place_order with confirm_high_value = true succeeds
    let (_s, ok_hv) = mcp_call(
        &app,
        &token,
        5,
        "tools/call",
        json!({ "name": "place_order", "arguments": { "confirmation_id": conf_id, "confirm_high_value": true } }),
    )
    .await;
    assert_ne!(ok_hv["result"]["isError"], true);
    let order_json: Value = serde_json::from_str(ok_hv["result"]["content"][0]["text"].as_str().unwrap()).unwrap();
    assert_eq!(order_json["status"], "PLACED");
    assert_eq!(order_json["delivery_address"], "MG Road, Bengaluru");

    // 6. Reusing the same confirmation_id must fail
    let (_s, reuse_res) = mcp_call(
        &app,
        &token,
        6,
        "tools/call",
        json!({ "name": "place_order", "arguments": { "confirmation_id": conf_id, "confirm_high_value": true } }),
    )
    .await;
    assert_eq!(reuse_res["result"]["isError"], true);

    // 7. Expired confirmation_id check
    let conn = state.db.conn().unwrap();
    conn.execute(
        "INSERT INTO confirmations (id, user_id, cart_hash, restaurant_id, total_inr, requires_second_confirm, second_confirmed, expires_at, used_at)
         VALUES ('CONF_EXPIRED', 'ANY', 'H', 'R001', 100, 0, 0, ?1, NULL)",
        libsql::params![now_unix() - 10],
    )
    .await
    .unwrap();
    let (_s, exp_res) = mcp_call(
        &app,
        &token,
        7,
        "tools/call",
        json!({ "name": "place_order", "arguments": { "confirmation_id": "CONF_EXPIRED" } }),
    )
    .await;
    assert_eq!(exp_res["result"]["isError"], true);
}
