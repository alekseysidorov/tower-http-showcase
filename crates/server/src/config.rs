use std::{env, net::SocketAddr, str::FromStr, time::Duration};

use eyre::WrapErr as _;

#[derive(Debug)]
pub struct AppConfig {
    pub worker_id: String,
    pub listen_addr: SocketAddr,
    pub worker_delay: Duration,
}

impl Default for AppConfig {
    fn default() -> Self {
        Self {
            worker_id: "tokio-worker-1".to_owned(),
            listen_addr: SocketAddr::from(([0, 0, 0, 0], 8080)),
            worker_delay: Duration::ZERO,
        }
    }
}

impl AppConfig {
    pub fn from_env() -> eyre::Result<Self> {
        let mut config = Self::default();
        config.worker_id = env::var("WORKER_ID").unwrap_or(config.worker_id);
        config.listen_addr = parse_env("LISTEN_ADDR", config.listen_addr)?;
        config.worker_delay = Duration::from_millis(parse_env("WORKER_DELAY_MS", 0_u64)?);
        Ok(config)
    }
}

fn parse_env<T>(name: &str, default: T) -> eyre::Result<T>
where
    T: FromStr,
    T::Err: std::error::Error + Send + Sync + 'static,
{
    let Some(value) = env::var_os(name) else {
        return Ok(default);
    };
    let value = value
        .into_string()
        .map_err(|_| eyre::eyre!("{name} is not valid Unicode"))?;
    value
        .parse()
        .wrap_err_with(|| format!("invalid value for {name}: {value:?}"))
}
