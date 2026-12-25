use std::env;
use std::path::PathBuf;

#[derive(Clone, Debug)]
pub struct Config {
    pub port: u16,
    pub turso_database_url: Option<String>,
    pub turso_auth_token: Option<String>,
    pub database_path: PathBuf,
    pub data_dir: PathBuf,
    pub groq_api_key: Option<String>,
    pub gemini_api_key: Option<String>,
    pub jwt_secret: String,
}

impl Config {
    pub fn from_env() -> Self {
        let port = env::var("PORT")
            .ok()
            .and_then(|v| v.parse::<u16>().ok())
            .unwrap_or(8080);

        let turso_database_url = env::var("TURSO_DATABASE_URL")
            .ok()
            .filter(|s| !s.trim().is_empty());
        let turso_auth_token = env::var("TURSO_AUTH_TOKEN")
            .ok()
            .filter(|s| !s.trim().is_empty());

        let database_path = env::var("DATABASE_PATH")
            .map(PathBuf::from)
            .unwrap_or_else(|_| PathBuf::from("twiggy_genie.db"));

        let data_dir = env::var("DATA_DIR")
            .map(PathBuf::from)
            .unwrap_or_else(|_| {
                if PathBuf::from("data/restaurants.json").exists() {
                    PathBuf::from("data")
                } else {
                    PathBuf::from("../data")
                }
            });

        let groq_api_key = env::var("GROQ_API_KEY").ok().filter(|s| !s.trim().is_empty());
        let gemini_api_key = env::var("GEMINI_API_KEY")
            .ok()
            .filter(|s| !s.trim().is_empty());

        let jwt_secret = env::var("JWT_SECRET")
            .ok()
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| "twiggy-genie-dev-jwt-secret-2026".to_string());

        Self {
            port,
            turso_database_url,
            turso_auth_token,
            database_path,
            data_dir,
            groq_api_key,
            gemini_api_key,
            jwt_secret,
        }
    }
}
