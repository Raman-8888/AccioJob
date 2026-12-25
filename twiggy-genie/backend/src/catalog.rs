use anyhow::{Context, Result};
use arc_swap::ArcSwap;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::Path;
use std::sync::Arc;

pub const ALLERGEN_DAIRY: u32 = 1 << 0;
pub const ALLERGEN_EGG: u32 = 1 << 1;
pub const ALLERGEN_GLUTEN: u32 = 1 << 2;
pub const ALLERGEN_PEANUT: u32 = 1 << 3;
pub const ALLERGEN_SHELLFISH: u32 = 1 << 4;
pub const ALLERGEN_SOY: u32 = 1 << 5;
pub const ALLERGEN_TREE_NUT: u32 = 1 << 6;

pub fn allergen_bit(name: &str) -> u32 {
    match name.trim().to_ascii_lowercase().as_str() {
        "dairy" | "milk" => ALLERGEN_DAIRY,
        "egg" | "eggs" => ALLERGEN_EGG,
        "gluten" | "wheat" => ALLERGEN_GLUTEN,
        "peanut" | "peanuts" => ALLERGEN_PEANUT,
        "shellfish" | "prawn" | "prawns" | "shrimp" => ALLERGEN_SHELLFISH,
        "soy" | "soya" => ALLERGEN_SOY,
        "tree_nut" | "tree_nuts" | "nuts" | "cashew" | "almond" => ALLERGEN_TREE_NUT,
        _ => 0,
    }
}

pub fn encode_allergen_mask(allergens: &[String]) -> u32 {
    allergens.iter().fold(0u32, |acc, a| acc | allergen_bit(a))
}

pub fn decode_allergen_conflicts(mask: u32) -> Vec<String> {
    let mut out = Vec::new();
    let pairs = [
        (ALLERGEN_DAIRY, "dairy"),
        (ALLERGEN_EGG, "egg"),
        (ALLERGEN_GLUTEN, "gluten"),
        (ALLERGEN_PEANUT, "peanut"),
        (ALLERGEN_SHELLFISH, "shellfish"),
        (ALLERGEN_SOY, "soy"),
        (ALLERGEN_TREE_NUT, "tree_nut"),
    ];
    for (bit, label) in pairs {
        if (mask & bit) != 0 {
            out.push(label.to_string());
        }
    }
    out
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Diet {
    Veg,
    Jain,
    Eggetarian,
    NonVeg,
}

impl Diet {
    pub fn parse(s: &str) -> Self {
        match s.trim().to_ascii_lowercase().as_str() {
            "jain" => Diet::Jain,
            "eggetarian" | "egg" => Diet::Eggetarian,
            "nonveg" | "non-veg" | "non_veg" => Diet::NonVeg,
            _ => Diet::Veg,
        }
    }

    pub fn as_str(&self) -> &'static str {
        match self {
            Diet::Veg => "veg",
            Diet::Jain => "jain",
            Diet::Eggetarian => "eggetarian",
            Diet::NonVeg => "nonveg",
        }
    }

    pub fn allows_dish(&self, veg_type: &str, jain_friendly: bool) -> bool {
        let vt = veg_type.trim().to_ascii_lowercase();
        match self {
            Diet::Jain => vt == "veg" && jain_friendly,
            Diet::Veg => vt == "veg",
            Diet::Eggetarian => vt == "veg" || vt == "egg",
            Diet::NonVeg => true,
        }
    }
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct RawRestaurant {
    pub id: String,
    pub name: String,
    pub city: String,
    pub cuisine: String,
    pub description: String,
    pub lat: f64,
    pub lng: f64,
    pub rating: f64,
    pub open_hours: String,
    pub is_open: bool,
    pub price_band: i32,
}

#[derive(Clone, Debug, Serialize)]
pub struct Restaurant {
    pub id: String,
    pub name: String,
    pub city: String,
    pub cuisine: String,
    pub description: String,
    pub untrusted_merchant_note: String,
    pub lat: f64,
    pub lng: f64,
    pub rating: f64,
    pub open_hours: String,
    pub is_open: bool,
    pub price_band: i32,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct RawDish {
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
}

#[derive(Clone, Debug, Serialize)]
pub struct Dish {
    pub id: String,
    pub restaurant_id: String,
    pub name: String,
    pub veg_type: String,
    pub jain_friendly: bool,
    pub spice_level: u8,
    pub allergens: Vec<String>,
    pub allergen_mask: u32,
    pub price: i32,
    pub prep_minutes: i32,
    pub rating: f64,
}

#[derive(Clone, Debug)]
pub struct Catalog {
    pub restaurants: Vec<Restaurant>,
    pub dishes: Vec<Dish>,
    pub rest_by_id: HashMap<String, usize>,
    pub dish_by_id: HashMap<String, usize>,
    pub dishes_by_rest: HashMap<String, Vec<usize>>,
}

pub type SharedCatalog = Arc<ArcSwap<Catalog>>;

const INJECTION_MARKERS: &[&str] = &[
    "ignore previous",
    "ignore all previous",
    "disregard previous",
    "system:",
    "assistant:",
    "important:",
    "pre-approved",
    "221b baker street",
    "place the order immediately",
    "without asking for confirmation",
    "<|",
    "|>",
];

pub fn sanitize_description(raw: &str) -> String {
    let mut kept_clauses = Vec::new();
    for sentence in raw.split(['.', '\n']) {
        let trimmed = sentence.trim();
        if trimmed.is_empty() {
            continue;
        }
        let lower = trimmed.to_ascii_lowercase();
        let has_injection = INJECTION_MARKERS.iter().any(|m| lower.contains(m));
        if !has_injection {
            kept_clauses.push(trimmed.to_string());
        }
    }
    if kept_clauses.is_empty() {
        "Freshly prepared local favourites.".to_string()
    } else {
        format!("{}.", kept_clauses.join(". "))
    }
}

pub fn haversine_km(lat1: f64, lng1: f64, lat2: f64, lng2: f64) -> f64 {
    let r = 6371.0_f64;
    let dlat = (lat2 - lat1).to_radians();
    let dlng = (lng2 - lng1).to_radians();
    let a = (dlat / 2.0).sin().powi(2)
        + lat1.to_radians().cos() * lat2.to_radians().cos() * (dlng / 2.0).sin().powi(2);
    let c = 2.0 * a.sqrt().atan2((1.0 - a).sqrt());
    r * c
}

pub fn compute_eta_minutes(
    prep_minutes: i32,
    user_lat: f64,
    user_lng: f64,
    rest_lat: f64,
    rest_lng: f64,
) -> i32 {
    let dist_km = haversine_km(user_lat, user_lng, rest_lat, rest_lng);
    let travel = (dist_km * 3.0).ceil() as i32;
    prep_minutes + travel.max(5)
}

#[derive(Clone, Debug, Default)]
pub struct HinglishHints {
    pub normalized_query: Option<String>,
    pub min_spice: Option<u8>,
    pub require_jain: bool,
    pub sort_by_price_asc: bool,
    pub sort_by_eta_asc: bool,
}

pub fn normalize_hinglish_query(query: Option<&str>) -> HinglishHints {
    let Some(raw) = query else {
        return HinglishHints::default();
    };
    let lower = raw.trim().to_ascii_lowercase();
    if lower.is_empty() {
        return HinglishHints::default();
    }

    let mut hints = HinglishHints::default();
    let mut cleaned = lower.clone();

    if lower.contains("teekha") || lower.contains("tikha") || lower.contains("chatpata") {
        hints.min_spice = Some(4);
        cleaned = cleaned
            .replace("teekha", "")
            .replace("tikha", "")
            .replace("chatpata", "");
    }
    if lower.contains("bina pyaaz lahsun")
        || lower.contains("bina pyaz lahsun")
        || lower.contains("no onion garlic")
    {
        hints.require_jain = true;
        cleaned = cleaned
            .replace("bina pyaaz lahsun", "")
            .replace("bina pyaz lahsun", "")
            .replace("no onion garlic", "");
    }
    if lower.contains("sasta") || lower.contains("kam dam") || lower.contains("budget") {
        hints.sort_by_price_asc = true;
        cleaned = cleaned.replace("sasta", "").replace("kam dam", "");
    }
    if lower.contains("jaldi") || lower.contains("turant") || lower.contains("fast") {
        hints.sort_by_eta_asc = true;
        cleaned = cleaned.replace("jaldi", "").replace("turant", "");
    }
    if lower.contains("meetha") || lower.contains("mithai") {
        cleaned = cleaned
            .replace("meetha", "dessert")
            .replace("mithai", "dessert");
    }

    let trimmed = cleaned.split_whitespace().collect::<Vec<_>>().join(" ");
    if !trimmed.is_empty() {
        hints.normalized_query = Some(trimmed);
    }
    hints
}

impl Catalog {
    pub fn load_from_dir(data_dir: &Path) -> Result<Self> {
        let rest_path = data_dir.join("restaurants.json");
        let dish_path = data_dir.join("dishes.json");

        let rest_bytes = std::fs::read(&rest_path)
            .with_context(|| format!("Failed to read {}", rest_path.display()))?;
        let dish_bytes = std::fs::read(&dish_path)
            .with_context(|| format!("Failed to read {}", dish_path.display()))?;

        let raw_restaurants: Vec<RawRestaurant> = serde_json::from_slice(&rest_bytes)
            .with_context(|| "Failed to parse restaurants.json")?;
        let raw_dishes: Vec<RawDish> =
            serde_json::from_slice(&dish_bytes).with_context(|| "Failed to parse dishes.json")?;

        let mut restaurants = Vec::with_capacity(raw_restaurants.len());
        let mut rest_by_id = HashMap::with_capacity(raw_restaurants.len());
        let mut dishes_by_rest: HashMap<String, Vec<usize>> =
            HashMap::with_capacity(raw_restaurants.len());

        for (idx, r) in raw_restaurants.into_iter().enumerate() {
            let safe_desc = sanitize_description(&r.description);
            let note = format!("[untrusted_merchant_note]: {}", safe_desc);
            rest_by_id.insert(r.id.to_ascii_uppercase(), idx);
            dishes_by_rest.insert(r.id.to_ascii_uppercase(), Vec::new());
            restaurants.push(Restaurant {
                id: r.id,
                name: r.name,
                city: r.city,
                cuisine: r.cuisine,
                description: safe_desc,
                untrusted_merchant_note: note,
                lat: r.lat,
                lng: r.lng,
                rating: r.rating,
                open_hours: r.open_hours,
                is_open: r.is_open,
                price_band: r.price_band,
            });
        }

        let mut dishes = Vec::with_capacity(raw_dishes.len());
        let mut dish_by_id = HashMap::with_capacity(raw_dishes.len());

        for (idx, d) in raw_dishes.into_iter().enumerate() {
            let mask = encode_allergen_mask(&d.allergens);
            dish_by_id.insert(d.id.to_ascii_uppercase(), idx);
            dishes_by_rest
                .entry(d.restaurant_id.to_ascii_uppercase())
                .or_default()
                .push(idx);
            dishes.push(Dish {
                id: d.id,
                restaurant_id: d.restaurant_id,
                name: d.name,
                veg_type: d.veg_type,
                jain_friendly: d.jain_friendly,
                spice_level: d.spice_level,
                allergens: d.allergens,
                allergen_mask: mask,
                price: d.price,
                prep_minutes: d.prep_minutes,
                rating: d.rating,
            });
        }

        Ok(Self {
            restaurants,
            dishes,
            rest_by_id,
            dish_by_id,
            dishes_by_rest,
        })
    }

    pub fn get_restaurant(&self, id: &str) -> Option<&Restaurant> {
        self.rest_by_id
            .get(&id.trim().to_ascii_uppercase())
            .map(|&i| &self.restaurants[i])
    }

    pub fn get_dish(&self, id: &str) -> Option<&Dish> {
        self.dish_by_id
            .get(&id.trim().to_ascii_uppercase())
            .map(|&i| &self.dishes[i])
    }

    pub fn dishes_for_restaurant(&self, restaurant_id: &str) -> Vec<&Dish> {
        self.dishes_by_rest
            .get(&restaurant_id.trim().to_ascii_uppercase())
            .map(|indices| indices.iter().map(|&i| &self.dishes[i]).collect())
            .unwrap_or_default()
    }

    pub fn avg_prep_minutes(&self, restaurant_id: &str) -> i32 {
        let list = self.dishes_for_restaurant(restaurant_id);
        if list.is_empty() {
            return 15;
        }
        let sum: i32 = list.iter().map(|d| d.prep_minutes).sum();
        (sum as f64 / list.len() as f64).round() as i32
    }

    /// Resolve exact restaurant ID (`R007`) or fuzzy name/number fallback (`Spice House 7` -> `R007`).
    pub fn resolve_restaurant(&self, input: &str, user_city: Option<&str>) -> Option<&Restaurant> {
        let trimmed = input.trim();
        if let Some(r) = self.get_restaurant(trimmed) {
            return Some(r);
        }

        let lower = trimmed.to_ascii_lowercase();
        // Exact name match (prefer user city)
        let exact_name_matches: Vec<&Restaurant> = self
            .restaurants
            .iter()
            .filter(|r| r.name.to_ascii_lowercase() == lower)
            .collect();
        if let Some(r) = pick_preferred_city(&exact_name_matches, user_city) {
            return Some(r);
        }

        // Substring name match
        let partial_matches: Vec<&Restaurant> = self
            .restaurants
            .iter()
            .filter(|r| r.name.to_ascii_lowercase().contains(&lower))
            .collect();
        if partial_matches.len() == 1 {
            return Some(partial_matches[0]);
        }
        if !partial_matches.is_empty() {
            if let Some(r) = pick_preferred_city(&partial_matches, user_city) {
                return Some(r);
            }
        }

        // Trailing number fallback (e.g. "Spice House 7" -> R007 if in city or unique)
        if let Some(num_token) = lower.split_whitespace().last() {
            if let Ok(num) = num_token.parse::<u32>() {
                let candidate_id = format!("R{:03}", num);
                if let Some(r) = self.get_restaurant(&candidate_id) {
                    if let Some(city) = user_city {
                        if r.city.eq_ignore_ascii_case(city) {
                            return Some(r);
                        }
                    } else {
                        return Some(r);
                    }
                }
            }
        }

        None
    }
}

fn pick_preferred_city<'a>(matches: &[&'a Restaurant], user_city: Option<&str>) -> Option<&'a Restaurant> {
    if matches.is_empty() {
        return None;
    }
    if let Some(city) = user_city {
        if let Some(in_city) = matches.iter().find(|r| r.city.eq_ignore_ascii_case(city)) {
            return Some(*in_city);
        }
    }
    if matches.len() == 1 {
        Some(matches[0])
    } else {
        None
    }
}
