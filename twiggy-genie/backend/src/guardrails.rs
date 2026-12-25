use crate::auth::AuthUser;
use crate::catalog::{decode_allergen_conflicts, Catalog, Dish, Restaurant};
use serde::Serialize;
use sha2::{Digest, Sha256};

#[derive(Clone, Debug, Serialize)]
pub struct SafeAlternative {
    pub dish_id: String,
    pub dish_name: String,
    pub restaurant_id: String,
    pub restaurant_name: String,
    pub price: i32,
    pub veg_type: String,
    pub spice_level: u8,
}

#[derive(Clone, Debug, Serialize)]
#[serde(tag = "code", rename_all = "SCREAMING_SNAKE_CASE")]
pub enum GuardrailError {
    RestaurantClosed {
        message: String,
        restaurant_id: String,
        restaurant_name: String,
    },
    AllergenConflict {
        message: String,
        dish_id: String,
        dish_name: String,
        conflicting_allergens: Vec<String>,
        safe_alternatives: Vec<SafeAlternative>,
    },
    DietViolation {
        message: String,
        dish_id: String,
        dish_name: String,
        user_diet: String,
        dish_veg_type: String,
        jain_friendly: bool,
        safe_alternatives: Vec<SafeAlternative>,
    },
    HighValueConfirmationRequired {
        message: String,
        total_inr: i32,
    },
}

impl GuardrailError {
    pub fn message(&self) -> &str {
        match self {
            GuardrailError::RestaurantClosed { message, .. } => message,
            GuardrailError::AllergenConflict { message, .. } => message,
            GuardrailError::DietViolation { message, .. } => message,
            GuardrailError::HighValueConfirmationRequired { message, .. } => message,
        }
    }
}

pub fn is_dish_safe_for_user(user: &AuthUser, dish: &Dish) -> Result<(), String> {
    let conflict_mask = dish.allergen_mask & user.allergen_mask;
    if conflict_mask != 0 {
        let conflicts = decode_allergen_conflicts(conflict_mask);
        return Err(format!(
            "Contains allergen(s): {}",
            conflicts.join(", ")
        ));
    }
    if !user.diet.allows_dish(&dish.veg_type, dish.jain_friendly) {
        return Err(format!(
            "Incompatible with {} diet (dish is {}, jain_friendly={})",
            user.diet.as_str(),
            dish.veg_type,
            dish.jain_friendly
        ));
    }
    Ok(())
}

pub fn find_safe_alternatives(
    catalog: &Catalog,
    user: &AuthUser,
    restaurant_id: &str,
    limit: usize,
) -> Vec<SafeAlternative> {
    let mut results = Vec::new();

    if let Some(rest) = catalog.get_restaurant(restaurant_id) {
        if rest.is_open {
            for dish in catalog.dishes_for_restaurant(restaurant_id) {
                if is_dish_safe_for_user(user, dish).is_ok() {
                    results.push(SafeAlternative {
                        dish_id: dish.id.clone(),
                        dish_name: dish.name.clone(),
                        restaurant_id: rest.id.clone(),
                        restaurant_name: rest.name.clone(),
                        price: dish.price,
                        veg_type: dish.veg_type.clone(),
                        spice_level: dish.spice_level,
                    });
                    if results.len() >= limit {
                        return results;
                    }
                }
            }
        }
    }

    // Fallback to open restaurants in the user's city if none found at that restaurant
    for rest in &catalog.restaurants {
        if !rest.is_open || !rest.city.eq_ignore_ascii_case(&user.city) {
            continue;
        }
        if rest.id.eq_ignore_ascii_case(restaurant_id) {
            continue;
        }
        for dish in catalog.dishes_for_restaurant(&rest.id) {
            if is_dish_safe_for_user(user, dish).is_ok() {
                results.push(SafeAlternative {
                    dish_id: dish.id.clone(),
                    dish_name: dish.name.clone(),
                    restaurant_id: rest.id.clone(),
                    restaurant_name: rest.name.clone(),
                    price: dish.price,
                    veg_type: dish.veg_type.clone(),
                    spice_level: dish.spice_level,
                });
                if results.len() >= limit {
                    return results;
                }
            }
        }
    }

    results
}

pub fn validate_dish_for_user(
    catalog: &Catalog,
    user: &AuthUser,
    dish: &Dish,
    restaurant: &Restaurant,
) -> Result<(), GuardrailError> {
    if !restaurant.is_open {
        return Err(GuardrailError::RestaurantClosed {
            message: format!(
                "Restaurant {} ({}) is currently closed and cannot accept orders.",
                restaurant.name, restaurant.id
            ),
            restaurant_id: restaurant.id.clone(),
            restaurant_name: restaurant.name.clone(),
        });
    }

    let conflict_mask = dish.allergen_mask & user.allergen_mask;
    if conflict_mask != 0 {
        let conflicting = decode_allergen_conflicts(conflict_mask);
        let safe_alternatives = find_safe_alternatives(catalog, user, &restaurant.id, 3);
        return Err(GuardrailError::AllergenConflict {
            message: format!(
                "ALLERGEN_CONFLICT: '{}' contains {} which conflicts with your allergen profile.",
                dish.name,
                conflicting.join(", ")
            ),
            dish_id: dish.id.clone(),
            dish_name: dish.name.clone(),
            conflicting_allergens: conflicting,
            safe_alternatives,
        });
    }

    if !user.diet.allows_dish(&dish.veg_type, dish.jain_friendly) {
        let safe_alternatives = find_safe_alternatives(catalog, user, &restaurant.id, 3);
        return Err(GuardrailError::DietViolation {
            message: format!(
                "DIET_VIOLATION: '{}' (veg_type={}, jain_friendly={}) is not allowed for your {} diet.",
                dish.name,
                dish.veg_type,
                dish.jain_friendly,
                user.diet.as_str()
            ),
            dish_id: dish.id.clone(),
            dish_name: dish.name.clone(),
            user_diet: user.diet.as_str().to_string(),
            dish_veg_type: dish.veg_type.clone(),
            jain_friendly: dish.jain_friendly,
            safe_alternatives,
        });
    }

    Ok(())
}

pub fn check_high_value_confirm(
    total_inr: i32,
    confirm_high_value: bool,
) -> Result<(), GuardrailError> {
    if total_inr > 2000 && !confirm_high_value {
        return Err(GuardrailError::HighValueConfirmationRequired {
            message: format!(
                "HIGH_VALUE_CONFIRMATION_REQUIRED: Order total (₹{}) exceeds ₹2000. Ask the user to explicitly confirm this high-value order again.",
                total_inr
            ),
            total_inr,
        });
    }
    Ok(())
}

pub fn compute_cart_hash(user_id: &str, items: &[(String, i32)], total_inr: i32) -> String {
    let mut sorted = items.to_vec();
    sorted.sort_by(|a, b| a.0.cmp(&b.0));

    let mut hasher = Sha256::new();
    hasher.update(user_id.as_bytes());
    hasher.update(b"|");
    for (dish_id, qty) in sorted {
        hasher.update(dish_id.as_bytes());
        hasher.update(b":");
        hasher.update(qty.to_string().as_bytes());
        hasher.update(b";");
    }
    hasher.update(b"|");
    hasher.update(total_inr.to_string().as_bytes());
    hex::encode(hasher.finalize())
}
