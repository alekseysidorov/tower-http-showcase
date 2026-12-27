use std::{
    env,
    fs::File,
    path::PathBuf,
    time::{Duration, Instant},
};

use eyre::{Context as _, bail};
use futures_util::{StreamExt as _, TryStreamExt as _};
use http::Uri;
use showcase_api::{RenderClientError, model::RenderTileResponse};
use showcase_client::{BoxedHttpClient, RenderClient, into_tower_http_client, with_origin};
use showcase_renderer::{
    TilePlan, assemble_rgb, format_worker_summary, plan_tiles, summarize_workers, write_png,
};
use tower::{
    ServiceBuilder,
    balance::p2c::Balance,
    discover::ServiceList,
    load::{CompleteOnResponse, PeakEwma},
    util::BoxCloneSyncService,
};

const DEFAULT_WORKER: &str = "http://127.0.0.1:8080";

#[derive(Debug)]
struct Args {
    workers: Vec<Uri>,
    width: u32,
    height: u32,
    tile_size: u32,
    max_iterations: u32,
    output: PathBuf,
}

impl Args {
    fn parse() -> eyre::Result<Self> {
        let mut args = Self {
            workers: Vec::new(),
            width: 1024,
            height: 1024,
            tile_size: 128,
            max_iterations: 500,
            output: PathBuf::from("target/mandelbrot.png"),
        };
        let mut values = env::args().skip(1);
        while let Some(flag) = values.next() {
            if flag == "--help" || flag == "-h" {
                println!(
                    "Usage: showcase-renderer [--worker URI]... [--width N] [--height N] [--tile-size N] [--max-iterations N] [--output PATH]"
                );
                std::process::exit(0);
            }
            let value = values
                .next()
                .ok_or_else(|| eyre::eyre!("missing value for {flag}"))?;
            match flag.as_str() {
                "--worker" => args
                    .workers
                    .push(value.parse().wrap_err("invalid worker URI")?),
                "--width" => args.width = value.parse().wrap_err("invalid image width")?,
                "--height" => args.height = value.parse().wrap_err("invalid image height")?,
                "--tile-size" => args.tile_size = value.parse().wrap_err("invalid tile size")?,
                "--max-iterations" => {
                    args.max_iterations = value.parse().wrap_err("invalid iteration count")?;
                }
                "--output" => args.output = PathBuf::from(value),
                _ => bail!("unknown argument: {flag}"),
            }
        }

        if args.workers.is_empty() {
            args.workers.push(DEFAULT_WORKER.parse()?);
        }
        for worker in &args.workers {
            if worker.scheme().is_none() || worker.authority().is_none() {
                bail!("--worker must be an absolute URI with a scheme and authority");
            }
        }
        Ok(args)
    }
}

/// Build one balanced, cloneable client over every worker.
///
/// Each worker gets the showcase client transport with its own origin rewrite, wrapped
/// in `PeakEwma` load tracking. `Balance` then spreads requests across the workers with
/// power-of-two choices, bounded by a buffer and a concurrency limit. The composed stack
/// is boxed only at this homogeneous client boundary; no retry is added.
fn make_balanced_client(workers: &[Uri]) -> eyre::Result<BoxedHttpClient> {
    let nodes = workers
        .iter()
        .map(|origin| {
            let inner = into_tower_http_client(reqwest::Client::new());
            let inner = with_origin(inner, origin.clone())
                .map_err(|error| eyre::eyre!("worker origin {origin} is invalid: {error}"))?;
            Ok::<_, eyre::Report>(PeakEwma::new(
                inner,
                // Use a short default RTT until the first response is measured.
                Duration::from_millis(10),
                // Decay the peak-EWMA latency estimate over a 1s window.
                1_000_000_000f64,
                CompleteOnResponse::default(),
            ))
        })
        .collect::<Result<Vec<_>, _>>()?;
    let balanced = ServiceBuilder::new()
        .buffer(256)
        .concurrency_limit(16)
        .service(Balance::new(ServiceList::new(nodes)));
    Ok(BoxCloneSyncService::new(balanced))
}

async fn request_tile(
    client: &mut BoxedHttpClient,
    tile: &TilePlan,
) -> eyre::Result<RenderTileResponse> {
    let mut render_client = RenderClient::new(client.clone());
    render_client
        .render_tile(tile.request.clone())
        .await
        .map_err(|error| match error {
            RenderClientError::Transport(error) => eyre::Report::msg(error),
            RenderClientError::Api(status) => eyre::eyre!("worker returned {status}"),
            RenderClientError::Protocol(message) => {
                eyre::eyre!("malformed worker response: {message}")
            }
        })
        .wrap_err_with(|| format!("rendering tile {}", tile.request.tile_id))
}

#[tokio::main]
async fn main() -> eyre::Result<()> {
    let args = Args::parse()?;
    let tiles = plan_tiles(args.width, args.height, args.tile_size, args.max_iterations)?;
    let client = make_balanced_client(&args.workers)?;

    let started_at = Instant::now();
    let responses: Vec<_> = futures_util::stream::iter(tiles.iter().cloned())
        .map(|tile| {
            let mut client = client.clone();
            async move { request_tile(&mut client, &tile).await }
        })
        .buffer_unordered(16)
        .try_collect()
        .await?;
    let elapsed = started_at.elapsed();

    let pixels = assemble_rgb(args.width, args.height, &tiles, &responses)?;
    if let Some(parent) = args
        .output
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
    {
        std::fs::create_dir_all(parent)?;
    }
    write_png(
        File::create(&args.output)?,
        args.width,
        args.height,
        &pixels,
    )?;

    let summaries = summarize_workers(&responses);
    println!(
        "Rendered {} tiles in {:.2}s",
        responses.len(),
        elapsed.as_secs_f64()
    );
    print!("{}", format_worker_summary(&summaries));
    println!("Output: {}", args.output.display());
    Ok(())
}
