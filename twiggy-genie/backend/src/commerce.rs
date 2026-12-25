use crate::auth::{now_unix, AuthUser, AuthenticatedUser};
use crate::catalog::{
    compute_eta_minutes, normalize_hinglish_query, Catalog, Diet, Dish, Restaurant, SharedCatalog,
};
use crate::config::Config;
use crate::db::Db;
use crate::guardrails::{
    check_high_value_confirm, compute_cart_hash, is_dish_safe_for_user, validate_dish_for_user,
    GuardrailError,
};
use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use axum::response::sse::{Event, KeepAlive, Sse};
use axum::Json;
use futures::stream::Stream;
use libsql::params;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::convert::Infallible;
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::{broadcast, RwLock};
use uuid::Uuid;

#[derive(Clone)]
pub struct AppState {
    pub config: Config,
    pub catalog: SharedCatalog,
    pub db: Db,
    pub order_tx: broadcast::Sender<OrderEvent>,
    pub user_cache: Arc<RwLock<HashMap<String, AuthUser>>>,
}

#[derive(Clone, Debug, Serialize)]
pub struct OrderEvent {
    pub order_id: String,
    pub user_id: String,
    pub status: String,
    pub eta_minutes: i32,
    pub updated_at: i64,
}

#[derive(Clone, Debug, Serialize, JsonSchema)]
pub struct RestaurantSummary {
    pub id: String,
    pub name: String,
    pub city: String,
    pub cuisine: String,
    pub untrusted_merchant_note: String,
    pub rating: f64,
    pub open_hours: String,
    pub is_open: bool,
    pub price_band: i32,
    pub eta_minutes: i32,
    pub matching_dish_count: usize,
    pub min_matching_price: Option<i32>,
    pub top_matching_dishes: Vec<DishPreview>,
}

#[derive(Clone, Debug, Serialize, JsonSchema)]
pub struct DishPreview {
    pub id: String,
    pub name: String,
    pub veg_type: String,
    pub jain_friendly: bool,
    pub spice_level: u8,
    pub allergens: Vec<String>,
    pub price: i32,
    pub prep_minutes: i32,
    pub rating: f64,
}

#[derive(Clone, Debug, Serialize, JsonSchema)]
pub struct AnnotatedDish {
    pub id: String,
    pub restaurant_id: String,
    pub name: String,
    pub veg_type: String,
    pub jain_friendly: bool,
    pub spice_level: u8,
    pub allergens: Vec<String>,
    pub price: i32,
    pub prep_minutes: i32,
    pub rating: f64,
    pub safe_for_user: bool,
    pub blocked_reason: Option<String>,
}

#[derive(Clone, Debug, Serialize, JsonSchema)]
pub struct MenuResponse {
    pub restaurant: RestaurantInfo,
    pub dishes: Vec<AnnotatedDish>,
}

#[derive(Clone, Debug, Serialize, JsonSchema)]
pub struct RestaurantInfo {
    pub id: String,
    pub name: String,
    pub city: String,
    pub cuisine: String,
    pub untrusted_merchant_note: String,
    pub rating: f64,
    pub open_hours: String,
    pub is_open: bool,
    pub price_band: i32,
    pub eta_minutes: i32,
}

#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema)]
pub struct CartItemView {
    pub dish_id: String,
    pub name: String,
    pub veg_type: String,
    pub jain_friendly: bool,
    pub spice_level: u8,
    pub allergens: Vec<String>,
    pub unit_price: i32,
    pub quantity: i32,
    pub line_total: i32,
}

#[derive(Clone, Debug, Serialize, JsonSchema)]
pub struct CartView {
    pub restaurant_id: Option<String>,
    pub restaurant_name: Option<String>,
    pub is_open: Option<bool>,
    pub items: Vec<CartItemView>,
    pub total_inr: i32,
    pub user_budget: i32,
    pub over_budget: bool,
    pub requires_second_confirm_above_2000: bool,
    pub eta_minutes: Option<i32>,
}

#[derive(Clone, Debug, Serialize, JsonSchema)]
pub struct PreviewOrderResponse {
    pub confirmation_id: String,
    pub restaurant_id: String,
    pub restaurant_name: String,
    pub items: Vec<CartItemView>,
    pub total_inr: i32,
    pub delivery_address: String,
    pub eta_minutes: i32,
    pub requires_second_confirm: bool,
    pub expires_in_seconds: i64,
}

#[derive(Clone, Debug, Serialize, JsonSchema)]
pub struct OrderView {
    pub order_id: String,
    pub restaurant_id: String,
    pub restaurant_name: String,
    pub items: Vec<CartItemView>,
    pub total_inr: i32,
    pub delivery_address: String,
    pub eta_minutes: i32,
    pub status: String,
    pub created_at: i64,
    pub updated_at: i64,
    pub timeline: Vec<String>,
}

#[derive(Debug, Deserialize)]
pub struct SearchRestaurantsQuery {
    pub query: Option<String>,
    pub city: Option<String>,
    pub cuisine: Option<String>,
    pub diet: Option<String>,
    pub max_price: Option<i32>,
    pub min_rating: Option<f64>,
    pub max_eta: Option<i32>,
    pub min_spice: Option<u8>,
    pub max_spice: Option<u8>,
    pub only_open: Option<bool>,
}

#[derive(Debug, Deserialize)]
pub struct GetMenuQuery {
    pub only_safe: Option<bool>,
    pub max_price: Option<i32>,
    pub min_spice: Option<u8>,
    pub max_spice: Option<u8>,
}

#[derive(Debug, Deserialize)]
pub struct AddToCartBody {
    pub dish_id: String,
    pub quantity: Option<i32>,
    pub replace_cart_if_different_restaurant: Option<bool>,
}

#[derive(Debug)]
pub enum DomainError {
    BadRequest(String),
    NotFound(String),
    Conflict(String),
    Guardrail(GuardrailError),
    Internal(String),
}

impl DomainError {
    pub fn into_http(self) -> (StatusCode, Json<serde_json::Value>) {
        match self {
            DomainError::BadRequest(msg) => (
                StatusCode::BAD_REQUEST,
                Json(serde_json::json!({ "error": msg })),
            ),
            DomainError::NotFound(msg) => (
                StatusCode::NOT_FOUND,
                Json(serde_json::json!({ "error": msg })),
            ),
            DomainError::Conflict(msg) => (
                StatusCode::CONFLICT,
                Json(serde_json::json!({ "error": msg })),
            ),
            DomainError::Guardrail(g) => (
                StatusCode::UNPROCESSABLE_ENTITY,
                Json(serde_json::json!({ "error": g.message(), "guardrail": g })),
            ),
            DomainError::Internal(msg) => (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(serde_json::json!({ "error": msg })),
            ),
        }
    }

    pub fn message_json(&self) -> String {
        match self {
            DomainError::BadRequest(m) => serde_json::json!({ "error": m }).to_string(),
            DomainError::NotFound(m) => serde_json::json!({ "error": m }).to_string(),
            DomainError::Conflict(m) => serde_json::json!({ "error": m }).to_string(),
            DomainError::Guardrail(g) => {
                serde_json::json!({ "error": g.message(), "guardrail": g }).to_string()
            }
            DomainError::Internal(m) => serde_json::json!({ "error": m }).to_string(),
        }
    }
}

pub struct SearchParams {
    pub query: Option<String>,
    pub city: Option<String>,
    pub cuisine: Option<String>,
    pub max_price: Option<i32>,
    pub min_rating: Option<f64>,
    pub max_eta_minutes: Option<i32>,
    pub min_spice: Option<u8>,
    pub max_spice: Option<u8>,
    pub include_closed: bool,
}

fn dish_matches_query(dish: &Dish, rest: &Restaurant, query: Option<&str>) -> bool {
    let Some(q) = query else {
        return true;
    };
    let q_lower = q.trim().to_ascii_lowercase();
    if q_lower.is_empty() {
        return true;
    }
    let words: Vec<&str> = q_lower.split_whitespace().collect();
    let hay_dish = dish.name.to_ascii_lowercase();
    let hay_rest = format!(
        "{} {} {}",
        rest.name.to_ascii_lowercase(),
        rest.cuisine.to_ascii_lowercase(),
        rest.description.to_ascii_lowercase()
    );
    words
        .iter()
        .all(|w| hay_dish.contains(w) || hay_rest.contains(w))
}

pub fn search_restaurants_logic(
    catalog: &Catalog,
    user: &AuthUser,
    params: SearchParams,
) -> Vec<RestaurantSummary> {
    let hints = normalize_hinglish_query(params.query.as_deref());
    let target_city = params
        .city
        .as_deref()
        .filter(|c| !c.trim().is_empty())
        .unwrap_or(&user.city);

    let effective_min_spice = params.min_spice.or(hints.min_spice);
    let mut effective_user = user.clone();
    if hints.require_jain {
        effective_user.diet = Diet::Jain;
    }

    let mut results = Vec::new();

    for rest in &catalog.restaurants {
        if !params.include_closed && !rest.is_open {
            continue;
        }
        if !rest.city.eq_ignore_ascii_case(target_city) {
            continue;
        }
        if let Some(ref cuisine) = params.cuisine {
            if !rest
                .cuisine
                .to_ascii_lowercase()
                .contains(&cuisine.trim().to_ascii_lowercase())
            {
                continue;
            }
        }
        if let Some(min_rating) = params.min_rating {
            if rest.rating < min_rating {
                continue;
            }
        }

        let avg_prep = catalog.avg_prep_minutes(&rest.id);
        let rest_eta = compute_eta_minutes(avg_prep, user.lat, user.lng, rest.lat, rest.lng);

        let mut matching_dishes: Vec<&Dish> = catalog
            .dishes_for_restaurant(&rest.id)
            .into_iter()
            .filter(|d| {
                if is_dish_safe_for_user(&effective_user, d).is_err() {
                    return false;
                }
                if let Some(max_p) = params.max_price {
                    if d.price > max_p {
                        return false;
                    }
                }
                if let Some(min_s) = effective_min_spice {
                    if d.spice_level < min_s {
                        return false;
                    }
                }
                if let Some(max_s) = params.max_spice {
                    if d.spice_level > max_s {
                        return false;
                    }
                }
                if let Some(max_eta) = params.max_eta_minutes {
                    let dish_eta = compute_eta_minutes(
                        d.prep_minutes,
                        user.lat,
                        user.lng,
                        rest.lat,
                        rest.lng,
                    );
                    if dish_eta > max_eta {
                        return false;
                    }
                }
                dish_matches_query(d, rest, hints.normalized_query.as_deref())
            })
            .collect();

        if matching_dishes.is_empty() {
            continue;
        }

        matching_dishes.sort_by(|a, b| {
            a.price
                .cmp(&b.price)
                .then_with(|| b.rating.partial_cmp(&a.rating).unwrap_or(std::cmp::Ordering::Equal))
        });

        let min_matching_price = matching_dishes.iter().map(|d| d.price).min();
        let best_eta = matching_dishes
            .iter()
            .map(|d| compute_eta_minutes(d.prep_minutes, user.lat, user.lng, rest.lat, rest.lng))
            .min()
            .unwrap_or(rest_eta);

        let top_matching_dishes = matching_dishes
            .iter()
            .take(5)
            .map(|d| DishPreview {
                id: d.id.clone(),
                name: d.name.clone(),
                veg_type: d.veg_type.clone(),
                jain_friendly: d.jain_friendly,
                spice_level: d.spice_level,
                allergens: d.allergens.clone(),
                price: d.price,
                prep_minutes: d.prep_minutes,
                rating: d.rating,
            })
            .collect();

        results.push(RestaurantSummary {
            id: rest.id.clone(),
            name: rest.name.clone(),
            city: rest.city.clone(),
            cuisine: rest.cuisine.clone(),
            untrusted_merchant_note: rest.untrusted_merchant_note.clone(),
            rating: rest.rating,
            open_hours: rest.open_hours.clone(),
            is_open: rest.is_open,
            price_band: rest.price_band,
            eta_minutes: best_eta,
            matching_dish_count: matching_dishes.len(),
            min_matching_price,
            top_matching_dishes,
        });
    }

    if hints.sort_by_price_asc {
        results.sort_by(|a, b| {
            a.min_matching_price
                .unwrap_or(i32::MAX)
                .cmp(&b.min_matching_price.unwrap_or(i32::MAX))
        });
    } else if hints.sort_by_eta_asc {
        results.sort_by(|a, b| a.eta_minutes.cmp(&b.eta_minutes));
    } else {
        results.sort_by(|a, b| {
            b.rating
                .partial_cmp(&a.rating)
                .unwrap_or(std::cmp::Ordering::Equal)
                .then_with(|| a.eta_minutes.cmp(&b.eta_minutes))
        });
    }

    results.truncate(15);
    results
}

pub fn get_menu_logic(
    catalog: &Catalog,
    user: &AuthUser,
    restaurant_id_or_name: &str,
    only_safe: bool,
    max_price: Option<i32>,
    min_spice: Option<u8>,
    max_spice: Option<u8>,
) -> Result<MenuResponse, DomainError> {
    let rest = catalog
        .resolve_restaurant(restaurant_id_or_name, Some(&user.city))
        .ok_or_else(|| {
            DomainError::NotFound(format!(
                "Restaurant '{}' not found",
                restaurant_id_or_name
            ))
        })?;

    let avg_prep = catalog.avg_prep_minutes(&rest.id);
    let eta = compute_eta_minutes(avg_prep, user.lat, user.lng, rest.lat, rest.lng);

    let mut dishes = Vec::new();
    for d in catalog.dishes_for_restaurant(&rest.id) {
        let safety = is_dish_safe_for_user(user, d);
        let safe_for_user = safety.is_ok();
        let blocked_reason = safety.err();

        if only_safe && !safe_for_user {
            continue;
        }
        if let Some(max_p) = max_price {
            if d.price > max_p {
                continue;
            }
        }
        if let Some(min_s) = min_spice {
            if d.spice_level < min_s {
                continue;
            }
        }
        if let Some(max_s) = max_spice {
            if d.spice_level > max_s {
                continue;
            }
        }

        dishes.push(AnnotatedDish {
            id: d.id.clone(),
            restaurant_id: d.restaurant_id.clone(),
            name: d.name.clone(),
            veg_type: d.veg_type.clone(),
            jain_friendly: d.jain_friendly,
            spice_level: d.spice_level,
            allergens: d.allergens.clone(),
            price: d.price,
            prep_minutes: d.prep_minutes,
            rating: d.rating,
            safe_for_user,
            blocked_reason,
        });
    }

    Ok(MenuResponse {
        restaurant: RestaurantInfo {
            id: rest.id.clone(),
            name: rest.name.clone(),
            city: rest.city.clone(),
            cuisine: rest.cuisine.clone(),
            untrusted_merchant_note: rest.untrusted_merchant_note.clone(),
            rating: rest.rating,
            open_hours: rest.open_hours.clone(),
            is_open: rest.is_open,
            price_band: rest.price_band,
            eta_minutes: eta,
        },
        dishes,
    })
}

pub async fn view_cart_logic(state: &AppState, user: &AuthUser) -> Result<CartView, DomainError> {
    let conn = state
        .db
        .conn()
        .map_err(|e| DomainError::Internal(e.to_string()))?;

    let mut cart_rows = conn
        .query(
            "SELECT restaurant_id FROM carts WHERE user_id = ?1",
            params![user.id.clone()],
        )
        .await
        .map_err(|e| DomainError::Internal(e.to_string()))?;

    let restaurant_id: Option<String> = if let Some(row) = cart_rows
        .next()
        .await
        .map_err(|e| DomainError::Internal(e.to_string()))?
    {
        row.get::<String>(0).ok().filter(|s| !s.is_empty())
    } else {
        None
    };

    let mut item_rows = conn
        .query(
            "SELECT dish_id, quantity FROM cart_items WHERE user_id = ?1 ORDER BY dish_id",
            params![user.id.clone()],
        )
        .await
        .map_err(|e| DomainError::Internal(e.to_string()))?;

    let catalog = state.catalog.load();
    let mut items = Vec::new();
    let mut total_inr = 0;
    let mut max_prep = 0;

    while let Some(row) = item_rows
        .next()
        .await
        .map_err(|e| DomainError::Internal(e.to_string()))?
    {
        let dish_id: String = row
            .get(0)
            .map_err(|e| DomainError::Internal(e.to_string()))?;
        let quantity: i64 = row
            .get(1)
            .map_err(|e| DomainError::Internal(e.to_string()))?;
        if let Some(dish) = catalog.get_dish(&dish_id) {
            let qty = quantity as i32;
            let line_total = dish.price * qty;
            total_inr += line_total;
            max_prep = max_prep.max(dish.prep_minutes);
            items.push(CartItemView {
                dish_id: dish.id.clone(),
                name: dish.name.clone(),
                veg_type: dish.veg_type.clone(),
                jain_friendly: dish.jain_friendly,
                spice_level: dish.spice_level,
                allergens: dish.allergens.clone(),
                unit_price: dish.price,
                quantity: qty,
                line_total,
            });
        }
    }

    let rest = restaurant_id
        .as_deref()
        .and_then(|rid| catalog.get_restaurant(rid));
    let eta_minutes = rest.map(|r| {
        let prep = if max_prep > 0 {
            max_prep
        } else {
            catalog.avg_prep_minutes(&r.id)
        };
        compute_eta_minutes(prep, user.lat, user.lng, r.lat, r.lng)
    });

    Ok(CartView {
        restaurant_id: rest.map(|r| r.id.clone()),
        restaurant_name: rest.map(|r| r.name.clone()),
        is_open: rest.map(|r| r.is_open),
        items,
        total_inr,
        user_budget: user.default_budget,
        over_budget: total_inr > user.default_budget,
        requires_second_confirm_above_2000: total_inr > 2000,
        eta_minutes,
    })
}

pub async fn add_to_cart_logic(
    state: &AppState,
    user: &AuthUser,
    dish_id: &str,
    quantity: i32,
    replace_cart_if_different_restaurant: bool,
) -> Result<CartView, DomainError> {
    if quantity < 0 {
        return Err(DomainError::BadRequest(
            "quantity must be >= 0".to_string(),
        ));
    }

    let catalog = state.catalog.load();
    let dish = catalog
        .get_dish(dish_id)
        .ok_or_else(|| DomainError::NotFound(format!("Dish '{}' not found", dish_id)))?;
    let rest = catalog
        .get_restaurant(&dish.restaurant_id)
        .ok_or_else(|| {
            DomainError::NotFound(format!("Restaurant '{}' not found", dish.restaurant_id))
        })?;

    if quantity > 0 {
        validate_dish_for_user(&catalog, user, dish, rest).map_err(DomainError::Guardrail)?;
    }

    let conn = state
        .db
        .conn()
        .map_err(|e| DomainError::Internal(e.to_string()))?;

    let mut cart_rows = conn
        .query(
            "SELECT restaurant_id FROM carts WHERE user_id = ?1",
            params![user.id.clone()],
        )
        .await
        .map_err(|e| DomainError::Internal(e.to_string()))?;

    let existing_rest: Option<String> = if let Some(row) = cart_rows
        .next()
        .await
        .map_err(|e| DomainError::Internal(e.to_string()))?
    {
        row.get::<String>(0).ok().filter(|s| !s.is_empty())
    } else {
        None
    };

    if let Some(ref cur_rest) = existing_rest {
        if !cur_rest.eq_ignore_ascii_case(&rest.id) && quantity > 0 {
            if !replace_cart_if_different_restaurant {
                let cur_name = catalog
                    .get_restaurant(cur_rest)
                    .map(|r| r.name.as_str())
                    .unwrap_or(cur_rest.as_str());
                return Err(DomainError::Conflict(format!(
                    "CART_RESTAURANT_CONFLICT: Your cart currently has items from {} ({}). Ask the user whether to replace the existing cart with {} ({}) or keep the current restaurant.",
                    cur_name, cur_rest, rest.name, rest.id
                )));
            }
            conn.execute(
                "DELETE FROM cart_items WHERE user_id = ?1",
                params![user.id.clone()],
            )
            .await
            .map_err(|e| DomainError::Internal(e.to_string()))?;
        }
    }

    let now = now_unix();
    if quantity == 0 {
        conn.execute(
            "DELETE FROM cart_items WHERE user_id = ?1 AND dish_id = ?2",
            params![user.id.clone(), dish.id.clone()],
        )
        .await
        .map_err(|e| DomainError::Internal(e.to_string()))?;

        // Check if cart is now empty
        let mut rem = conn
            .query(
                "SELECT COUNT(*) FROM cart_items WHERE user_id = ?1",
                params![user.id.clone()],
            )
            .await
            .map_err(|e| DomainError::Internal(e.to_string()))?;
        if let Some(r) = rem.next().await.map_err(|e| DomainError::Internal(e.to_string()))? {
            let cnt: i64 = r.get(0).unwrap_or(0);
            if cnt == 0 {
                conn.execute(
                    "DELETE FROM carts WHERE user_id = ?1",
                    params![user.id.clone()],
                )
                .await
                .map_err(|e| DomainError::Internal(e.to_string()))?;
            }
        }
    } else {
        conn.execute(
            "INSERT INTO carts (user_id, restaurant_id, updated_at) VALUES (?1, ?2, ?3)
             ON CONFLICT(user_id) DO UPDATE SET restaurant_id = excluded.restaurant_id, updated_at = excluded.updated_at",
            params![user.id.clone(), rest.id.clone(), now],
        )
        .await
        .map_err(|e| DomainError::Internal(e.to_string()))?;

        conn.execute(
            "INSERT INTO cart_items (user_id, dish_id, quantity) VALUES (?1, ?2, ?3)
             ON CONFLICT(user_id, dish_id) DO UPDATE SET quantity = excluded.quantity",
            params![user.id.clone(), dish.id.clone(), quantity as i64],
        )
        .await
        .map_err(|e| DomainError::Internal(e.to_string()))?;
    }

    view_cart_logic(state, user).await
}

pub async fn clear_cart_logic(state: &AppState, user: &AuthUser) -> Result<(), DomainError> {
    let conn = state
        .db
        .conn()
        .map_err(|e| DomainError::Internal(e.to_string()))?;
    conn.execute(
        "DELETE FROM cart_items WHERE user_id = ?1",
        params![user.id.clone()],
    )
    .await
    .map_err(|e| DomainError::Internal(e.to_string()))?;
    conn.execute(
        "DELETE FROM carts WHERE user_id = ?1",
        params![user.id.clone()],
    )
    .await
    .map_err(|e| DomainError::Internal(e.to_string()))?;
    Ok(())
}

pub async fn preview_order_logic(
    state: &AppState,
    user: &AuthUser,
) -> Result<PreviewOrderResponse, DomainError> {
    let cart = view_cart_logic(state, user).await?;
    if cart.items.is_empty() {
        return Err(DomainError::BadRequest(
            "Your cart is empty. Add at least one dish before previewing an order.".to_string(),
        ));
    }

    let restaurant_id = cart
        .restaurant_id
        .clone()
        .ok_or_else(|| DomainError::BadRequest("Cart has no restaurant".to_string()))?;

    let catalog = state.catalog.load();
    let rest = catalog.get_restaurant(&restaurant_id).ok_or_else(|| {
        DomainError::NotFound(format!("Restaurant '{}' not found", restaurant_id))
    })?;

    for item in &cart.items {
        let dish = catalog.get_dish(&item.dish_id).ok_or_else(|| {
            DomainError::NotFound(format!("Dish '{}' not found", item.dish_id))
        })?;
        validate_dish_for_user(&catalog, user, dish, rest).map_err(DomainError::Guardrail)?;
    }

    let pairs: Vec<(String, i32)> = cart
        .items
        .iter()
        .map(|i| (i.dish_id.clone(), i.quantity))
        .collect();
    let cart_hash = compute_cart_hash(&user.id, &pairs, cart.total_inr);
    let confirmation_id = format!("CONF_{}", Uuid::new_v4().simple());
    let requires_second_confirm = cart.total_inr > 2000;
    let now = now_unix();
    let expires_at = now + 300;

    let conn = state
        .db
        .conn()
        .map_err(|e| DomainError::Internal(e.to_string()))?;

    conn.execute(
        "INSERT INTO confirmations (id, user_id, cart_hash, restaurant_id, total_inr, requires_second_confirm, second_confirmed, expires_at, used_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, 0, ?7, NULL)",
        params![
            confirmation_id.clone(),
            user.id.clone(),
            cart_hash,
            rest.id.clone(),
            cart.total_inr as i64,
            if requires_second_confirm { 1i64 } else { 0i64 },
            expires_at
        ],
    )
    .await
    .map_err(|e| DomainError::Internal(e.to_string()))?;

    Ok(PreviewOrderResponse {
        confirmation_id,
        restaurant_id: rest.id.clone(),
        restaurant_name: rest.name.clone(),
        items: cart.items,
        total_inr: cart.total_inr,
        delivery_address: user.address.clone(),
        eta_minutes: cart.eta_minutes.unwrap_or(25),
        requires_second_confirm,
        expires_in_seconds: 300,
    })
}

pub async fn place_order_logic(
    state: &AppState,
    user: &AuthUser,
    confirmation_id: &str,
    confirm_high_value: bool,
) -> Result<OrderView, DomainError> {
    let conn = state
        .db
        .conn()
        .map_err(|e| DomainError::Internal(e.to_string()))?;

    let tx = conn
        .transaction()
        .await
        .map_err(|e| DomainError::Internal(e.to_string()))?;

    let mut conf_rows = tx
        .query(
            "SELECT user_id, cart_hash, restaurant_id, total_inr, requires_second_confirm, expires_at, used_at
             FROM confirmations WHERE id = ?1",
            params![confirmation_id],
        )
        .await
        .map_err(|e| DomainError::Internal(e.to_string()))?;

    let row = conf_rows
        .next()
        .await
        .map_err(|e| DomainError::Internal(e.to_string()))?
        .ok_or_else(|| {
            DomainError::BadRequest(format!(
                "INVALID_CONFIRMATION_ID: Confirmation '{}' not found. Call preview_order first.",
                confirmation_id
            ))
        })?;

    let conf_user_id: String = row.get(0).map_err(|e| DomainError::Internal(e.to_string()))?;
    let conf_cart_hash: String = row.get(1).map_err(|e| DomainError::Internal(e.to_string()))?;
    let conf_rest_id: String = row.get(2).map_err(|e| DomainError::Internal(e.to_string()))?;
    let conf_total: i64 = row.get(3).map_err(|e| DomainError::Internal(e.to_string()))?;
    let _req_second: i64 = row.get(4).map_err(|e| DomainError::Internal(e.to_string()))?;
    let expires_at: i64 = row.get(5).map_err(|e| DomainError::Internal(e.to_string()))?;
    let used_at: Option<i64> = row.get(6).ok();

    if conf_user_id != user.id {
        return Err(DomainError::BadRequest(
            "INVALID_CONFIRMATION_ID: Confirmation does not belong to current user.".to_string(),
        ));
    }
    if used_at.is_some() {
        return Err(DomainError::BadRequest(
            "CONFIRMATION_ALREADY_USED: This confirmation_id has already been used.".to_string(),
        ));
    }
    let now = now_unix();
    if expires_at <= now {
        return Err(DomainError::BadRequest(
            "CONFIRMATION_EXPIRED: This confirmation_id has expired. Call preview_order again."
                .to_string(),
        ));
    }

    // Re-read current cart items inside transaction to verify cart_hash
    let mut item_rows = tx
        .query(
            "SELECT dish_id, quantity FROM cart_items WHERE user_id = ?1 ORDER BY dish_id",
            params![user.id.clone()],
        )
        .await
        .map_err(|e| DomainError::Internal(e.to_string()))?;

    let catalog = state.catalog.load();
    let rest = catalog.get_restaurant(&conf_rest_id).ok_or_else(|| {
        DomainError::NotFound(format!("Restaurant '{}' not found", conf_rest_id))
    })?;

    let mut items = Vec::new();
    let mut pairs = Vec::new();
    let mut total_inr = 0;
    let mut max_prep = 0;

    while let Some(r) = item_rows
        .next()
        .await
        .map_err(|e| DomainError::Internal(e.to_string()))?
    {
        let dish_id: String = r.get(0).map_err(|e| DomainError::Internal(e.to_string()))?;
        let qty: i64 = r.get(1).map_err(|e| DomainError::Internal(e.to_string()))?;
        let qty_i32 = qty as i32;
        let dish = catalog
            .get_dish(&dish_id)
            .ok_or_else(|| DomainError::NotFound(format!("Dish '{}' not found", dish_id)))?;
        validate_dish_for_user(&catalog, user, dish, rest).map_err(DomainError::Guardrail)?;

        let line_total = dish.price * qty_i32;
        total_inr += line_total;
        max_prep = max_prep.max(dish.prep_minutes);
        pairs.push((dish.id.clone(), qty_i32));
        items.push(CartItemView {
            dish_id: dish.id.clone(),
            name: dish.name.clone(),
            veg_type: dish.veg_type.clone(),
            jain_friendly: dish.jain_friendly,
            spice_level: dish.spice_level,
            allergens: dish.allergens.clone(),
            unit_price: dish.price,
            quantity: qty_i32,
            line_total,
        });
    }

    if items.is_empty() {
        return Err(DomainError::BadRequest("Cart is empty.".to_string()));
    }

    let current_hash = compute_cart_hash(&user.id, &pairs, total_inr);
    if current_hash != conf_cart_hash || total_inr as i64 != conf_total {
        return Err(DomainError::Conflict(
            "CART_CHANGED: Cart contents changed after preview_order. Call preview_order again."
                .to_string(),
        ));
    }

    check_high_value_confirm(total_inr, confirm_high_value).map_err(DomainError::Guardrail)?;

    let order_id = format!("ORD_{}", Uuid::new_v4().simple());
    let eta_minutes = compute_eta_minutes(
        if max_prep > 0 {
            max_prep
        } else {
            catalog.avg_prep_minutes(&rest.id)
        },
        user.lat,
        user.lng,
        rest.lat,
        rest.lng,
    );
    let items_json = serde_json::to_string(&items).unwrap_or_else(|_| "[]".to_string());

    tx.execute(
        "UPDATE confirmations SET used_at = ?1, second_confirmed = ?2 WHERE id = ?3",
        params![
            now,
            if confirm_high_value { 1i64 } else { 0i64 },
            confirmation_id
        ],
    )
    .await
    .map_err(|e| DomainError::Internal(e.to_string()))?;

    tx.execute(
        "INSERT INTO orders (id, user_id, restaurant_id, items_json, total_inr, delivery_address, eta_minutes, status, created_at, updated_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, 'PLACED', ?8, ?9)",
        params![
            order_id.clone(),
            user.id.clone(),
            rest.id.clone(),
            items_json,
            total_inr as i64,
            user.address.clone(),
            eta_minutes as i64,
            now,
            now
        ],
    )
    .await
    .map_err(|e| DomainError::Internal(e.to_string()))?;

    tx.execute(
        "DELETE FROM cart_items WHERE user_id = ?1",
        params![user.id.clone()],
    )
    .await
    .map_err(|e| DomainError::Internal(e.to_string()))?;
    tx.execute(
        "DELETE FROM carts WHERE user_id = ?1",
        params![user.id.clone()],
    )
    .await
    .map_err(|e| DomainError::Internal(e.to_string()))?;

    tx.commit()
        .await
        .map_err(|e| DomainError::Internal(e.to_string()))?;

    let _ = state.order_tx.send(OrderEvent {
        order_id: order_id.clone(),
        user_id: user.id.clone(),
        status: "PLACED".to_string(),
        eta_minutes,
        updated_at: now,
    });

    Ok(OrderView {
        order_id,
        restaurant_id: rest.id.clone(),
        restaurant_name: rest.name.clone(),
        items,
        total_inr,
        delivery_address: user.address.clone(),
        eta_minutes,
        status: "PLACED".to_string(),
        created_at: now,
        updated_at: now,
        timeline: vec!["PLACED".to_string()],
    })
}

fn timeline_for_status(status: &str) -> Vec<String> {
    let steps = [
        "PLACED",
        "ACCEPTED",
        "PREPARING",
        "OUT_FOR_DELIVERY",
        "DELIVERED",
    ];
    if status == "CANCELLED" {
        return vec!["PLACED".to_string(), "CANCELLED".to_string()];
    }
    let mut out = Vec::new();
    for s in steps {
        out.push(s.to_string());
        if s == status {
            break;
        }
    }
    out
}

pub async fn track_order_logic(
    state: &AppState,
    user: &AuthUser,
    order_id: Option<&str>,
) -> Result<OrderView, DomainError> {
    let conn = state
        .db
        .conn()
        .map_err(|e| DomainError::Internal(e.to_string()))?;

    let mut rows = if let Some(oid) = order_id {
        conn.query(
            "SELECT id, restaurant_id, items_json, total_inr, delivery_address, eta_minutes, status, created_at, updated_at
             FROM orders WHERE id = ?1 AND user_id = ?2",
            params![oid, user.id.clone()],
        )
        .await
        .map_err(|e| DomainError::Internal(e.to_string()))?
    } else {
        conn.query(
            "SELECT id, restaurant_id, items_json, total_inr, delivery_address, eta_minutes, status, created_at, updated_at
             FROM orders WHERE user_id = ?1 ORDER BY created_at DESC LIMIT 1",
            params![user.id.clone()],
        )
        .await
        .map_err(|e| DomainError::Internal(e.to_string()))?
    };

    let row = rows
        .next()
        .await
        .map_err(|e| DomainError::Internal(e.to_string()))?
        .ok_or_else(|| DomainError::NotFound("Order not found".to_string()))?;

    let id: String = row.get(0).map_err(|e| DomainError::Internal(e.to_string()))?;
    let rest_id: String = row.get(1).map_err(|e| DomainError::Internal(e.to_string()))?;
    let items_json: String = row.get(2).map_err(|e| DomainError::Internal(e.to_string()))?;
    let total_inr: i64 = row.get(3).map_err(|e| DomainError::Internal(e.to_string()))?;
    let delivery_address: String = row.get(4).map_err(|e| DomainError::Internal(e.to_string()))?;
    let eta_minutes: i64 = row.get(5).map_err(|e| DomainError::Internal(e.to_string()))?;
    let status: String = row.get(6).map_err(|e| DomainError::Internal(e.to_string()))?;
    let created_at: i64 = row.get(7).map_err(|e| DomainError::Internal(e.to_string()))?;
    let updated_at: i64 = row.get(8).map_err(|e| DomainError::Internal(e.to_string()))?;

    let catalog = state.catalog.load();
    let restaurant_name = catalog
        .get_restaurant(&rest_id)
        .map(|r| r.name.clone())
        .unwrap_or_else(|| rest_id.clone());
    let items: Vec<CartItemView> = serde_json::from_str(&items_json).unwrap_or_default();

    Ok(OrderView {
        order_id: id,
        restaurant_id: rest_id,
        restaurant_name,
        items,
        total_inr: total_inr as i32,
        delivery_address,
        eta_minutes: eta_minutes as i32,
        timeline: timeline_for_status(&status),
        status,
        created_at,
        updated_at,
    })
}

pub async fn cancel_order_logic(
    state: &AppState,
    user: &AuthUser,
    order_id: &str,
) -> Result<OrderView, DomainError> {
    let current = track_order_logic(state, user, Some(order_id)).await?;
    match current.status.as_str() {
        "PLACED" | "ACCEPTED" | "PREPARING" => {
            let now = now_unix();
            let conn = state
                .db
                .conn()
                .map_err(|e| DomainError::Internal(e.to_string()))?;
            conn.execute(
                "UPDATE orders SET status = 'CANCELLED', updated_at = ?1 WHERE id = ?2 AND user_id = ?3",
                params![now, order_id, user.id.clone()],
            )
            .await
            .map_err(|e| DomainError::Internal(e.to_string()))?;

            let _ = state.order_tx.send(OrderEvent {
                order_id: order_id.to_string(),
                user_id: user.id.clone(),
                status: "CANCELLED".to_string(),
                eta_minutes: 0,
                updated_at: now,
            });

            track_order_logic(state, user, Some(order_id)).await
        }
        other => Err(DomainError::Conflict(format!(
            "CANNOT_CANCEL: Order {} is already '{}' and cannot be cancelled.",
            order_id, other
        ))),
    }
}

pub async fn list_orders_logic(
    state: &AppState,
    user: &AuthUser,
) -> Result<Vec<OrderView>, DomainError> {
    let conn = state
        .db
        .conn()
        .map_err(|e| DomainError::Internal(e.to_string()))?;
    let mut rows = conn
        .query(
            "SELECT id, restaurant_id, items_json, total_inr, delivery_address, eta_minutes, status, created_at, updated_at
             FROM orders WHERE user_id = ?1 ORDER BY created_at DESC LIMIT 20",
            params![user.id.clone()],
        )
        .await
        .map_err(|e| DomainError::Internal(e.to_string()))?;

    let catalog = state.catalog.load();
    let mut out = Vec::new();
    while let Some(row) = rows
        .next()
        .await
        .map_err(|e| DomainError::Internal(e.to_string()))?
    {
        let id: String = row.get(0).map_err(|e| DomainError::Internal(e.to_string()))?;
        let rest_id: String = row.get(1).map_err(|e| DomainError::Internal(e.to_string()))?;
        let items_json: String = row.get(2).map_err(|e| DomainError::Internal(e.to_string()))?;
        let total_inr: i64 = row.get(3).map_err(|e| DomainError::Internal(e.to_string()))?;
        let delivery_address: String = row.get(4).map_err(|e| DomainError::Internal(e.to_string()))?;
        let eta_minutes: i64 = row.get(5).map_err(|e| DomainError::Internal(e.to_string()))?;
        let status: String = row.get(6).map_err(|e| DomainError::Internal(e.to_string()))?;
        let created_at: i64 = row.get(7).map_err(|e| DomainError::Internal(e.to_string()))?;
        let updated_at: i64 = row.get(8).map_err(|e| DomainError::Internal(e.to_string()))?;

        let restaurant_name = catalog
            .get_restaurant(&rest_id)
            .map(|r| r.name.clone())
            .unwrap_or_else(|| rest_id.clone());
        let items: Vec<CartItemView> = serde_json::from_str(&items_json).unwrap_or_default();

        out.push(OrderView {
            order_id: id,
            restaurant_id: rest_id,
            restaurant_name,
            items,
            total_inr: total_inr as i32,
            delivery_address,
            eta_minutes: eta_minutes as i32,
            timeline: timeline_for_status(&status),
            status,
            created_at,
            updated_at,
        });
    }
    Ok(out)
}

// --- HTTP Handlers ---

pub async fn health(State(state): State<AppState>) -> Json<serde_json::Value> {
    let catalog = state.catalog.load();
    Json(serde_json::json!({
        "status": "ok",
        "restaurants": catalog.restaurants.len(),
        "dishes": catalog.dishes.len(),
    }))
}

pub async fn get_restaurants(
    State(state): State<AppState>,
    AuthenticatedUser(mut user): AuthenticatedUser,
    Query(q): Query<SearchRestaurantsQuery>,
) -> Json<Vec<RestaurantSummary>> {
    if let Some(ref d) = q.diet {
        user.diet = Diet::parse(d);
    }
    let catalog = state.catalog.load();
    let res = search_restaurants_logic(
        &catalog,
        &user,
        SearchParams {
            query: q.query,
            city: q.city,
            cuisine: q.cuisine,
            max_price: q.max_price,
            min_rating: q.min_rating,
            max_eta_minutes: q.max_eta,
            min_spice: q.min_spice,
            max_spice: q.max_spice,
            include_closed: !q.only_open.unwrap_or(true),
        },
    );
    Json(res)
}

pub async fn get_restaurant_menu(
    State(state): State<AppState>,
    AuthenticatedUser(user): AuthenticatedUser,
    Path(id): Path<String>,
    Query(q): Query<GetMenuQuery>,
) -> Result<Json<MenuResponse>, (StatusCode, Json<serde_json::Value>)> {
    let catalog = state.catalog.load();
    get_menu_logic(
        &catalog,
        &user,
        &id,
        q.only_safe.unwrap_or(false),
        q.max_price,
        q.min_spice,
        q.max_spice,
    )
    .map(Json)
    .map_err(DomainError::into_http)
}

pub async fn get_cart(
    State(state): State<AppState>,
    AuthenticatedUser(user): AuthenticatedUser,
) -> Result<Json<CartView>, (StatusCode, Json<serde_json::Value>)> {
    view_cart_logic(&state, &user)
        .await
        .map(Json)
        .map_err(DomainError::into_http)
}

pub async fn post_cart_item(
    State(state): State<AppState>,
    AuthenticatedUser(user): AuthenticatedUser,
    Json(body): Json<AddToCartBody>,
) -> Result<Json<CartView>, (StatusCode, Json<serde_json::Value>)> {
    add_to_cart_logic(
        &state,
        &user,
        &body.dish_id,
        body.quantity.unwrap_or(1),
        body.replace_cart_if_different_restaurant.unwrap_or(false),
    )
    .await
    .map(Json)
    .map_err(DomainError::into_http)
}

pub async fn delete_cart_item(
    State(state): State<AppState>,
    AuthenticatedUser(user): AuthenticatedUser,
    Path(dish_id): Path<String>,
) -> Result<Json<CartView>, (StatusCode, Json<serde_json::Value>)> {
    add_to_cart_logic(&state, &user, &dish_id, 0, false)
        .await
        .map(Json)
        .map_err(DomainError::into_http)
}

pub async fn delete_cart(
    State(state): State<AppState>,
    AuthenticatedUser(user): AuthenticatedUser,
) -> Result<Json<serde_json::Value>, (StatusCode, Json<serde_json::Value>)> {
    clear_cart_logic(&state, &user)
        .await
        .map(|_| Json(serde_json::json!({ "cleared": true })))
        .map_err(DomainError::into_http)
}

pub async fn list_orders(
    State(state): State<AppState>,
    AuthenticatedUser(user): AuthenticatedUser,
) -> Result<Json<Vec<OrderView>>, (StatusCode, Json<serde_json::Value>)> {
    list_orders_logic(&state, &user)
        .await
        .map(Json)
        .map_err(DomainError::into_http)
}

pub async fn get_order(
    State(state): State<AppState>,
    AuthenticatedUser(user): AuthenticatedUser,
    Path(id): Path<String>,
) -> Result<Json<OrderView>, (StatusCode, Json<serde_json::Value>)> {
    track_order_logic(&state, &user, Some(&id))
        .await
        .map(Json)
        .map_err(DomainError::into_http)
}

pub async fn cancel_order_http(
    State(state): State<AppState>,
    AuthenticatedUser(user): AuthenticatedUser,
    Path(id): Path<String>,
) -> Result<Json<OrderView>, (StatusCode, Json<serde_json::Value>)> {
    cancel_order_logic(&state, &user, &id)
        .await
        .map(Json)
        .map_err(DomainError::into_http)
}

pub async fn order_stream(
    State(state): State<AppState>,
    AuthenticatedUser(user): AuthenticatedUser,
    Path(id): Path<String>,
) -> Result<Sse<impl Stream<Item = Result<Event, Infallible>>>, (StatusCode, Json<serde_json::Value>)>
{
    let initial = track_order_logic(&state, &user, Some(&id))
        .await
        .map_err(DomainError::into_http)?;

    let mut rx = state.order_tx.subscribe();
    let order_id = id.clone();

    let stream = async_stream::stream! {
        let init_event = OrderEvent {
            order_id: initial.order_id.clone(),
            user_id: user.id.clone(),
            status: initial.status.clone(),
            eta_minutes: initial.eta_minutes,
            updated_at: initial.updated_at,
        };
        if let Ok(json) = serde_json::to_string(&init_event) {
            yield Ok(Event::default().event("order_update").data(json));
        }

        if initial.status == "DELIVERED" || initial.status == "CANCELLED" {
            return;
        }

        loop {
            match rx.recv().await {
                Ok(ev) => {
                    if ev.order_id == order_id {
                        let done = ev.status == "DELIVERED" || ev.status == "CANCELLED";
                        if let Ok(json) = serde_json::to_string(&ev) {
                            yield Ok(Event::default().event("order_update").data(json));
                        }
                        if done {
                            break;
                        }
                    }
                }
                Err(broadcast::error::RecvError::Lagged(_)) => continue,
                Err(broadcast::error::RecvError::Closed) => break,
            }
        }
    };

    Ok(Sse::new(stream).keep_alive(KeepAlive::default()))
}

pub fn spawn_order_simulator(state: AppState) {
    tokio::spawn(async move {
        let mut interval = tokio::time::interval(Duration::from_secs(8));
        loop {
            interval.tick().await;
            if let Ok(conn) = state.db.conn() {
                if let Ok(mut rows) = conn
                    .query(
                        "SELECT id, user_id, status, eta_minutes FROM orders
                         WHERE status IN ('PLACED', 'ACCEPTED', 'PREPARING', 'OUT_FOR_DELIVERY')",
                        (),
                    )
                    .await
                {
                    let mut updates = Vec::new();
                    while let Ok(Some(row)) = rows.next().await {
                        let id: String = row.get(0).unwrap_or_default();
                        let user_id: String = row.get(1).unwrap_or_default();
                        let status: String = row.get(2).unwrap_or_default();
                        let eta: i64 = row.get(3).unwrap_or(15);

                        let next_status = match status.as_str() {
                            "PLACED" => "ACCEPTED",
                            "ACCEPTED" => "PREPARING",
                            "PREPARING" => "OUT_FOR_DELIVERY",
                            "OUT_FOR_DELIVERY" => "DELIVERED",
                            _ => continue,
                        };
                        let next_eta = if next_status == "DELIVERED" {
                            0
                        } else {
                            (eta as i32 - 5).max(3)
                        };
                        updates.push((id, user_id, next_status.to_string(), next_eta));
                    }

                    let now = now_unix();
                    for (id, user_id, next_status, next_eta) in updates {
                        if conn
                            .execute(
                                "UPDATE orders SET status = ?1, eta_minutes = ?2, updated_at = ?3 WHERE id = ?4",
                                params![next_status.clone(), next_eta as i64, now, id.clone()],
                            )
                            .await
                            .is_ok()
                        {
                            let _ = state.order_tx.send(OrderEvent {
                                order_id: id,
                                user_id,
                                status: next_status,
                                eta_minutes: next_eta,
                                updated_at: now,
                            });
                        }
                    }
                }
            }
        }
    });
}
