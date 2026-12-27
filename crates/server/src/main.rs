use log::info;
use showcase_server::{
    config::AppConfig, http::make_router, middlewares::attach_middlewares, state::AppState,
};
use structured_logger::{Builder, async_json::new_writer};
use tokio::net::TcpListener;

#[tokio::main]
async fn main() -> eyre::Result<()> {
    Builder::with_level("info")
        .with_target_writer("*", new_writer(tokio::io::stdout()))
        .init();

    let config = AppConfig::from_env()?;
    let worker_state = AppState::new(config.worker_id, config.worker_delay).into();
    let service = attach_middlewares(make_router(worker_state));

    let listener = TcpListener::bind(config.listen_addr).await?;

    info!(
        server_address:? = listener.local_addr();
        "Starting server"
    );

    axum::serve(listener, service).await?;

    Ok(())
}
