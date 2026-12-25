use crate::config::Config;
use anyhow::{Context, Result};
use libsql::{Builder, Connection, Database as LibsqlDatabase};
use std::sync::Arc;

#[derive(Clone)]
pub struct Db {
    inner: Arc<LibsqlDatabase>,
}

impl Db {
    pub async fn connect(config: &Config) -> Result<Self> {
        let db = match (&config.turso_database_url, &config.turso_auth_token) {
            (Some(url), Some(token)) => {
                tracing::info!("Connecting to remote Turso database");
                Builder::new_remote(url.clone(), token.clone())
                    .build()
                    .await
                    .context("Failed to connect to Turso remote database")?
            }
            _ => {
                if let Some(parent) = config.database_path.parent() {
                    if !parent.as_os_str().is_empty() {
                        std::fs::create_dir_all(parent).ok();
                    }
                }
                let path_str = config.database_path.to_string_lossy().to_string();
                tracing::info!("Opening local SQLite database at {}", path_str);
                Builder::new_local(path_str)
                    .build()
                    .await
                    .context("Failed to open local SQLite database")?
            }
        };

        let instance = Self {
            inner: Arc::new(db),
        };
        instance.migrate().await?;
        Ok(instance)
    }

    pub fn conn(&self) -> Result<Connection> {
        self.inner.connect().context("Failed to get DB connection")
    }

    async fn migrate(&self) -> Result<()> {
        let conn = self.conn()?;
        let _ = conn.execute("PRAGMA journal_mode = WAL;", ()).await;
        let _ = conn.execute("PRAGMA foreign_keys = ON;", ()).await;

        let statements = [
            "CREATE TABLE IF NOT EXISTS users (
                id TEXT PRIMARY KEY,
                email TEXT UNIQUE,
                password_hash TEXT,
                name TEXT,
                city TEXT NOT NULL,
                address TEXT NOT NULL,
                lat REAL NOT NULL,
                lng REAL NOT NULL,
                diet TEXT NOT NULL,
                allergens_json TEXT NOT NULL,
                default_budget INTEGER NOT NULL,
                created_at INTEGER NOT NULL
            );",
            "CREATE TABLE IF NOT EXISTS carts (
                user_id TEXT PRIMARY KEY,
                restaurant_id TEXT,
                updated_at INTEGER NOT NULL
            );",
            "CREATE TABLE IF NOT EXISTS cart_items (
                user_id TEXT NOT NULL,
                dish_id TEXT NOT NULL,
                quantity INTEGER NOT NULL CHECK (quantity > 0),
                PRIMARY KEY (user_id, dish_id)
            );",
            "CREATE TABLE IF NOT EXISTS confirmations (
                id TEXT PRIMARY KEY,
                user_id TEXT NOT NULL,
                cart_hash TEXT NOT NULL,
                restaurant_id TEXT NOT NULL,
                total_inr INTEGER NOT NULL,
                requires_second_confirm INTEGER NOT NULL,
                second_confirmed INTEGER NOT NULL DEFAULT 0,
                expires_at INTEGER NOT NULL,
                used_at INTEGER
            );",
            "CREATE TABLE IF NOT EXISTS orders (
                id TEXT PRIMARY KEY,
                user_id TEXT NOT NULL,
                restaurant_id TEXT NOT NULL,
                items_json TEXT NOT NULL,
                total_inr INTEGER NOT NULL,
                delivery_address TEXT NOT NULL,
                eta_minutes INTEGER NOT NULL,
                status TEXT NOT NULL,
                created_at INTEGER NOT NULL,
                updated_at INTEGER NOT NULL
            );",
            "CREATE INDEX IF NOT EXISTS idx_orders_user_created ON orders(user_id, created_at DESC);",
            "CREATE INDEX IF NOT EXISTS idx_confirmations_user ON confirmations(user_id);",
        ];

        for stmt in statements {
            conn.execute(stmt, ())
                .await
                .with_context(|| format!("Migration failed on: {}", stmt))?;
        }

        Ok(())
    }
}
