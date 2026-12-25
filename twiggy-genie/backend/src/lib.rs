pub mod auth;
pub mod catalog;
pub mod commerce;
pub mod config;
pub mod db;
pub mod guardrails;
pub mod mcp;

use crate::catalog::Catalog;
use crate::commerce::{
    cancel_order_http, delete_cart, delete_cart_item, get_cart, get_order, get_restaurant_menu,
    get_restaurants, health, list_orders, order_stream, post_cart_item, AppState,
};
use crate::config::Config;
use crate::db::Db;
use crate::mcp::TwiggyMcpServer;
use arc_swap::ArcSwap;
use axum::routing::{delete, get, post};
use axum::Router;
use rmcp::transport::streamable_http_server::session::local::LocalSessionManager;
use rmcp::transport::streamable_http_server::{StreamableHttpServerConfig, StreamableHttpService};
use std::collections::HashMap;
use std::sync::Arc;
use tokio::sync::{broadcast, RwLock};
use tower_http::cors::{Any, CorsLayer};
use tower_http::trace::TraceLayer;

pub async fn build_state(config: Config) -> anyhow::Result<AppState> {
    let catalog = Catalog::load_from_dir(&config.data_dir)?;
    let shared_catalog = Arc::new(ArcSwap::from_pointee(catalog));
    let db = Db::connect(&config).await?;
    let (order_tx, _) = broadcast::channel(256);

    Ok(AppState {
        config,
        catalog: shared_catalog,
        db,
        order_tx,
        user_cache: Arc::new(RwLock::new(HashMap::new())),
    })
}

pub fn build_router(state: AppState) -> Router {
    let mcp_state = state.clone();
    let mut mcp_config = StreamableHttpServerConfig::default();
    mcp_config.legacy_session_mode = false;
    mcp_config.allowed_hosts = vec![];

    let mcp_service = StreamableHttpService::new(
        move || Ok(TwiggyMcpServer::new(mcp_state.clone())),
        Arc::new(LocalSessionManager::default()),
        mcp_config,
    );

    let cors = CorsLayer::new()
        .allow_origin(Any)
        .allow_methods(Any)
        .allow_headers(Any);

    Router::new()
        .route("/health", get(health))
        .route("/api/auth/signup", post(auth::signup))
        .route("/api/auth/login", post(auth::login))
        .route("/api/me", get(auth::get_me).patch(auth::patch_me))
        .route("/api/eval/token", post(auth::eval_token))
        .route("/api/restaurants", get(get_restaurants))
        .route("/api/restaurants/{id}/menu", get(get_restaurant_menu))
        .route("/api/cart", get(get_cart).delete(delete_cart))
        .route("/api/cart/items", post(post_cart_item))
        .route("/api/cart/items/{dish_id}", delete(delete_cart_item))
        .route("/api/orders", get(list_orders))
        .route("/api/orders/{id}", get(get_order))
        .route("/api/orders/{id}/cancel", post(cancel_order_http))
        .route("/api/orders/{id}/stream", get(order_stream))
        .nest_service("/mcp", mcp_service)
        .layer(cors)
        .layer(TraceLayer::new_for_http())
        .with_state(state)
}
