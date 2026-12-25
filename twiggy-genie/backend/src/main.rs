use std::net::SocketAddr;
use tracing_subscriber::EnvFilter;
use twiggy_genie_backend::commerce::spawn_order_simulator;
use twiggy_genie_backend::config::Config;
use twiggy_genie_backend::{build_router, build_state};

fn main() -> anyhow::Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(
            EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| EnvFilter::new("info,tower_http=info")),
        )
        .init();

    // 8 MiB worker stack prevents debug-mode stack overflow in libsql/rustls remote TLS handshakes
    let rt = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .thread_stack_size(8 * 1024 * 1024)
        .build()?;

    rt.block_on(async { tokio::spawn(async_main()).await? })
}

async fn async_main() -> anyhow::Result<()> {
    let config = Config::from_env();
    let port = config.port;
    let state = build_state(config).await?;
    spawn_order_simulator(state.clone());

    let app = build_router(state);
    let addr = SocketAddr::from(([0, 0, 0, 0], port));
    tracing::info!("Twiggy Genie backend listening on http://{}", addr);
    tracing::info!("Streamable HTTP MCP endpoint mounted at http://{}/mcp", addr);

    let listener = tokio::net::TcpListener::bind(addr).await?;
    axum::serve(listener, app).await?;
    Ok(())
}
