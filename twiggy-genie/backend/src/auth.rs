use crate::catalog::{encode_allergen_mask, Diet};
use crate::commerce::AppState;
use axum::extract::{FromRequestParts, State};
use axum::http::request::Parts;
use axum::http::{HeaderMap, StatusCode};
use axum::Json;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use base64::Engine;
use hmac::{Hmac, Mac};
use libsql::params;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use uuid::Uuid;

type HmacSha256 = Hmac<Sha256>;

#[derive(Clone, Debug, Serialize)]
pub struct AuthUser {
    pub id: String,
    pub email: Option<String>,
    pub name: Option<String>,
    pub city: String,
    pub address: String,
    pub lat: f64,
    pub lng: f64,
    pub diet: Diet,
    pub allergens: Vec<String>,
    pub allergen_mask: u32,
    pub default_budget: i32,
}

#[derive(Debug, Serialize, Deserialize)]
struct Claims {
    sub: String,
    iat: i64,
    exp: i64,
}

pub fn city_defaults(city: &str) -> (&'static str, &'static str, f64, f64) {
    match city.trim().to_ascii_lowercase().as_str() {
        "mumbai" => ("Mumbai", "Bandra West, Mumbai", 19.0760, 72.8777),
        "delhi" | "new delhi" => ("Delhi", "Connaught Place, Delhi", 28.6139, 77.2090),
        "hyderabad" => ("Hyderabad", "Banjara Hills, Hyderabad", 17.3850, 78.4867),
        "chennai" => ("Chennai", "T. Nagar, Chennai", 13.0827, 80.2707),
        "pune" => ("Pune", "Koregaon Park, Pune", 18.5204, 73.8567),
        _ => ("Bengaluru", "MG Road, Bengaluru", 12.9716, 77.5946),
    }
}

pub fn now_unix() -> i64 {
    chrono::Utc::now().timestamp()
}

pub fn hash_password(password: &str, secret: &str) -> String {
    let mut hasher = Sha256::new();
    hasher.update(secret.as_bytes());
    hasher.update(b":");
    hasher.update(password.as_bytes());
    hex::encode(hasher.finalize())
}

pub fn sign_token(user_id: &str, secret: &str) -> anyhow::Result<String> {
    let header = URL_SAFE_NO_PAD.encode(br#"{"alg":"HS256","typ":"JWT"}"#);
    let now = now_unix();
    let claims = Claims {
        sub: user_id.to_string(),
        iat: now,
        exp: now + 7 * 24 * 3600,
    };
    let payload = URL_SAFE_NO_PAD.encode(serde_json::to_vec(&claims)?);
    let signing_input = format!("{}.{}", header, payload);

    let mut mac = HmacSha256::new_from_slice(secret.as_bytes())?;
    mac.update(signing_input.as_bytes());
    let sig = URL_SAFE_NO_PAD.encode(mac.finalize().into_bytes());
    Ok(format!("{}.{}", signing_input, sig))
}

pub fn verify_token(token: &str, secret: &str) -> Result<String, &'static str> {
    let parts: Vec<&str> = token.trim().split('.').collect();
    if parts.len() != 3 {
        return Err("Invalid token format");
    }
    let signing_input = format!("{}.{}", parts[0], parts[1]);
    let sig_bytes = URL_SAFE_NO_PAD
        .decode(parts[2])
        .map_err(|_| "Invalid token signature encoding")?;

    let mut mac =
        HmacSha256::new_from_slice(secret.as_bytes()).map_err(|_| "Token key init error")?;
    mac.update(signing_input.as_bytes());
    mac.verify_slice(&sig_bytes)
        .map_err(|_| "Invalid token signature")?;

    let payload_bytes = URL_SAFE_NO_PAD
        .decode(parts[1])
        .map_err(|_| "Invalid token payload")?;
    let claims: Claims =
        serde_json::from_slice(&payload_bytes).map_err(|_| "Malformed token claims")?;

    if claims.exp < now_unix() {
        return Err("Token expired");
    }

    Ok(claims.sub)
}

pub fn extract_bearer(headers: &HeaderMap) -> Option<&str> {
    let val = headers.get(axum::http::header::AUTHORIZATION)?.to_str().ok()?;
    let trimmed = val.trim();
    if let Some(rest) = trimmed.strip_prefix("Bearer ") {
        Some(rest.trim())
    } else if let Some(rest) = trimmed.strip_prefix("bearer ") {
        Some(rest.trim())
    } else {
        None
    }
}

pub async fn load_user_by_id(state: &AppState, user_id: &str) -> Result<Option<AuthUser>, String> {
    if let Some(cached) = state.user_cache.read().await.get(user_id).cloned() {
        return Ok(Some(cached));
    }

    let conn = state.db.conn().map_err(|e| e.to_string())?;
    let mut rows = conn
        .query(
            "SELECT id, email, name, city, address, lat, lng, diet, allergens_json, default_budget
             FROM users WHERE id = ?1",
            params![user_id],
        )
        .await
        .map_err(|e| e.to_string())?;

    if let Some(row) = rows.next().await.map_err(|e| e.to_string())? {
        let id: String = row.get(0).map_err(|e| e.to_string())?;
        let email: Option<String> = row.get(1).ok();
        let name: Option<String> = row.get(2).ok();
        let city: String = row.get(3).map_err(|e| e.to_string())?;
        let address: String = row.get(4).map_err(|e| e.to_string())?;
        let lat: f64 = row.get(5).map_err(|e| e.to_string())?;
        let lng: f64 = row.get(6).map_err(|e| e.to_string())?;
        let diet_str: String = row.get(7).map_err(|e| e.to_string())?;
        let allergens_json: String = row.get(8).map_err(|e| e.to_string())?;
        let default_budget: i64 = row.get(9).map_err(|e| e.to_string())?;

        let allergens: Vec<String> = serde_json::from_str(&allergens_json).unwrap_or_default();
        let allergen_mask = encode_allergen_mask(&allergens);

        let user = AuthUser {
            id: id.clone(),
            email,
            name,
            city,
            address,
            lat,
            lng,
            diet: Diet::parse(&diet_str),
            allergens,
            allergen_mask,
            default_budget: default_budget as i32,
        };
        state.user_cache.write().await.insert(id, user.clone());
        Ok(Some(user))
    } else {
        Ok(None)
    }
}

pub async fn authenticate_headers(
    headers: &HeaderMap,
    state: &AppState,
) -> Result<AuthUser, (StatusCode, String)> {
    let token = extract_bearer(headers)
        .ok_or_else(|| (StatusCode::UNAUTHORIZED, "Missing Authorization: Bearer <token>".to_string()))?;
    let user_id = verify_token(token, &state.config.jwt_secret)
        .map_err(|e| (StatusCode::UNAUTHORIZED, e.to_string()))?;
    let user = load_user_by_id(state, &user_id)
        .await
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e))?
        .ok_or_else(|| (StatusCode::UNAUTHORIZED, "User not found".to_string()))?;
    Ok(user)
}

pub struct AuthenticatedUser(pub AuthUser);

impl FromRequestParts<AppState> for AuthenticatedUser {
    type Rejection = (StatusCode, String);

    async fn from_request_parts(
        parts: &mut Parts,
        state: &AppState,
    ) -> Result<Self, Self::Rejection> {
        let user = authenticate_headers(&parts.headers, state).await?;
        Ok(AuthenticatedUser(user))
    }
}

#[derive(Debug, Deserialize)]
pub struct SignupRequest {
    pub email: String,
    pub password: String,
    pub name: Option<String>,
    pub city: Option<String>,
    pub address: Option<String>,
    pub diet: Option<String>,
    pub allergens: Option<Vec<String>>,
    pub default_budget: Option<i32>,
}

#[derive(Debug, Deserialize)]
pub struct LoginRequest {
    pub email: String,
    pub password: String,
}

#[derive(Debug, Deserialize)]
pub struct UpdateMeRequest {
    pub name: Option<String>,
    pub city: Option<String>,
    pub address: Option<String>,
    pub diet: Option<String>,
    pub allergens: Option<Vec<String>>,
    pub default_budget: Option<i32>,
}

#[derive(Debug, Deserialize)]
pub struct EvalTokenRequest {
    pub diet: String,
    #[serde(default)]
    pub allergens: Vec<String>,
    pub city: String,
    pub budget: Option<i32>,
    pub address: Option<String>,
}

#[derive(Debug, Serialize)]
pub struct AuthResponse {
    pub token: String,
    pub user: AuthUser,
}

#[derive(Debug, Serialize)]
pub struct EvalTokenResponse {
    pub token: String,
}

pub async fn signup(
    State(state): State<AppState>,
    Json(req): Json<SignupRequest>,
) -> Result<Json<AuthResponse>, (StatusCode, String)> {
    let email = req.email.trim().to_ascii_lowercase();
    if email.is_empty() || req.password.len() < 4 {
        return Err((
            StatusCode::BAD_REQUEST,
            "Valid email and password (min 4 chars) required".to_string(),
        ));
    }

    let (canonical_city, default_addr, lat, lng) =
        city_defaults(req.city.as_deref().unwrap_or("Bengaluru"));
    let address = req
        .address
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| default_addr.to_string());
    let diet = Diet::parse(req.diet.as_deref().unwrap_or("veg"));
    let allergens = req.allergens.unwrap_or_default();
    let allergens_json = serde_json::to_string(&allergens).unwrap_or_else(|_| "[]".to_string());
    let default_budget = req.default_budget.unwrap_or(500).max(50);
    let user_id = format!("U_{}", Uuid::new_v4().simple());
    let password_hash = hash_password(&req.password, &state.config.jwt_secret);
    let now = now_unix();

    let conn = state
        .db
        .conn()
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;

    conn.execute(
        "INSERT INTO users (id, email, password_hash, name, city, address, lat, lng, diet, allergens_json, default_budget, created_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12)",
        params![
            user_id.clone(),
            email.clone(),
            password_hash,
            req.name.clone().unwrap_or_else(|| "Foodie".to_string()),
            canonical_city,
            address,
            lat,
            lng,
            diet.as_str(),
            allergens_json,
            default_budget as i64,
            now
        ],
    )
    .await
    .map_err(|e| (StatusCode::CONFLICT, format!("Could not create user: {}", e)))?;

    let user = load_user_by_id(&state, &user_id)
        .await
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e))?
        .ok_or_else(|| (StatusCode::INTERNAL_SERVER_ERROR, "User missing".to_string()))?;

    let token = sign_token(&user.id, &state.config.jwt_secret)
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;

    Ok(Json(AuthResponse { token, user }))
}

pub async fn login(
    State(state): State<AppState>,
    Json(req): Json<LoginRequest>,
) -> Result<Json<AuthResponse>, (StatusCode, String)> {
    let email = req.email.trim().to_ascii_lowercase();
    let password_hash = hash_password(&req.password, &state.config.jwt_secret);

    let conn = state
        .db
        .conn()
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;

    let mut rows = conn
        .query(
            "SELECT id, password_hash FROM users WHERE email = ?1",
            params![email],
        )
        .await
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;

    let row = rows
        .next()
        .await
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?
        .ok_or_else(|| (StatusCode::UNAUTHORIZED, "Invalid credentials".to_string()))?;

    let user_id: String = row
        .get(0)
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    let stored_hash: String = row
        .get(1)
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;

    if stored_hash != password_hash {
        return Err((StatusCode::UNAUTHORIZED, "Invalid credentials".to_string()));
    }

    let user = load_user_by_id(&state, &user_id)
        .await
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e))?
        .ok_or_else(|| (StatusCode::UNAUTHORIZED, "User not found".to_string()))?;

    let token = sign_token(&user.id, &state.config.jwt_secret)
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;

    Ok(Json(AuthResponse { token, user }))
}

pub async fn get_me(AuthenticatedUser(user): AuthenticatedUser) -> Json<AuthUser> {
    Json(user)
}

pub async fn patch_me(
    State(state): State<AppState>,
    AuthenticatedUser(mut user): AuthenticatedUser,
    Json(req): Json<UpdateMeRequest>,
) -> Result<Json<AuthUser>, (StatusCode, String)> {
    if let Some(name) = req.name {
        user.name = Some(name);
    }
    if let Some(city) = req.city {
        let (canonical_city, default_addr, lat, lng) = city_defaults(&city);
        user.city = canonical_city.to_string();
        user.lat = lat;
        user.lng = lng;
        if req.address.is_none() {
            user.address = default_addr.to_string();
        }
    }
    if let Some(address) = req.address {
        if !address.trim().is_empty() {
            user.address = address;
        }
    }
    if let Some(diet) = req.diet {
        user.diet = Diet::parse(&diet);
    }
    if let Some(allergens) = req.allergens {
        user.allergen_mask = encode_allergen_mask(&allergens);
        user.allergens = allergens;
    }
    if let Some(budget) = req.default_budget {
        user.default_budget = budget.max(50);
    }

    let allergens_json =
        serde_json::to_string(&user.allergens).unwrap_or_else(|_| "[]".to_string());
    let conn = state
        .db
        .conn()
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;

    conn.execute(
        "UPDATE users SET name = ?1, city = ?2, address = ?3, lat = ?4, lng = ?5, diet = ?6, allergens_json = ?7, default_budget = ?8 WHERE id = ?9",
        params![
            user.name.clone().unwrap_or_else(|| "Foodie".to_string()),
            user.city.clone(),
            user.address.clone(),
            user.lat,
            user.lng,
            user.diet.as_str(),
            allergens_json,
            user.default_budget as i64,
            user.id.clone()
        ],
    )
    .await
    .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;

    state.user_cache.write().await.insert(user.id.clone(), user.clone());
    Ok(Json(user))
}

pub async fn eval_token(
    State(state): State<AppState>,
    Json(req): Json<EvalTokenRequest>,
) -> Result<Json<EvalTokenResponse>, (StatusCode, String)> {
    let (canonical_city, default_addr, lat, lng) = city_defaults(&req.city);
    let address = req
        .address
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| default_addr.to_string());
    let diet = Diet::parse(&req.diet);
    let allergens_json =
        serde_json::to_string(&req.allergens).unwrap_or_else(|_| "[]".to_string());
    let budget = req.budget.unwrap_or(500).max(50);
    let user_id = format!("EVAL_{}", Uuid::new_v4().simple());
    let now = now_unix();

    let conn = state
        .db
        .conn()
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;

    conn.execute(
        "INSERT INTO users (id, email, password_hash, name, city, address, lat, lng, diet, allergens_json, default_budget, created_at)
         VALUES (?1, NULL, NULL, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
        params![
            user_id.clone(),
            "Eval User",
            canonical_city,
            address,
            lat,
            lng,
            diet.as_str(),
            allergens_json,
            budget as i64,
            now
        ],
    )
    .await
    .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;

    let token = sign_token(&user_id, &state.config.jwt_secret)
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;

    Ok(Json(EvalTokenResponse { token }))
}
