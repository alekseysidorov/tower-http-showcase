//! Planning and assembling a tiled Mandelbrot image.

use std::collections::{HashMap, HashSet};

use showcase_api::model::{RenderTileRequest, RenderTileResponse, RuntimeKind};

const IMAGE_REGION_MIN_RE: f64 = -2.0;
const IMAGE_REGION_MAX_RE: f64 = 1.0;
const IMAGE_REGION_MIN_IM: f64 = -1.0;
const IMAGE_REGION_MAX_IM: f64 = 1.0;

/// A tile request together with its pixel offset in the final image.
#[derive(Debug, Clone, PartialEq)]
pub struct TilePlan {
    /// Horizontal pixel offset from the image's left edge.
    pub x: u32,
    /// Vertical pixel offset from the image's top edge.
    pub y: u32,
    /// Request sent to a render worker.
    pub request: RenderTileRequest,
}

/// Errors raised while planning, assembling, or encoding the image.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RenderError {
    /// Image dimensions and tile size must be non-zero.
    EmptyDimensions,
    /// The image or tile count cannot be represented on this platform.
    DimensionsTooLarge,
    /// A response refers to a tile that was not requested.
    UnknownTile,
    /// A tile response has an invalid or duplicate identifier.
    InvalidTileResponse,
    /// A requested tile has no response.
    MissingTile,
}

impl std::fmt::Display for RenderError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::EmptyDimensions => f.write_str("image dimensions and tile size must be non-zero"),
            Self::DimensionsTooLarge => f.write_str("image dimensions or tile count are too large"),
            Self::UnknownTile => f.write_str("received a response for an unknown tile"),
            Self::InvalidTileResponse => {
                f.write_str("received an invalid or duplicate tile response")
            }
            Self::MissingTile => f.write_str("one or more tile responses are missing"),
        }
    }
}

impl std::error::Error for RenderError {}

/// Divide a full Mandelbrot view into row-major tiles.
pub fn plan_tiles(
    width: u32,
    height: u32,
    tile_size: u32,
    max_iterations: u32,
) -> Result<Vec<TilePlan>, RenderError> {
    if width == 0 || height == 0 || tile_size == 0 {
        return Err(RenderError::EmptyDimensions);
    }

    let columns = width.div_ceil(tile_size);
    let rows = height.div_ceil(tile_size);
    let tile_count = columns
        .checked_mul(rows)
        .ok_or(RenderError::DimensionsTooLarge)?;
    let tile_capacity = usize::try_from(tile_count).map_err(|_| RenderError::DimensionsTooLarge)?;
    let mut tiles = Vec::new();
    tiles
        .try_reserve_exact(tile_capacity)
        .map_err(|_| RenderError::DimensionsTooLarge)?;

    for y in (0..height).step_by(tile_size as usize) {
        for x in (0..width).step_by(tile_size as usize) {
            let tile_width = tile_size.min(width - x);
            let tile_height = tile_size.min(height - y);
            let min_re = IMAGE_REGION_MIN_RE
                + f64::from(x) / f64::from(width) * (IMAGE_REGION_MAX_RE - IMAGE_REGION_MIN_RE);
            let max_re = IMAGE_REGION_MIN_RE
                + f64::from(x + tile_width) / f64::from(width)
                    * (IMAGE_REGION_MAX_RE - IMAGE_REGION_MIN_RE);
            let max_im = IMAGE_REGION_MAX_IM
                - f64::from(y) / f64::from(height) * (IMAGE_REGION_MAX_IM - IMAGE_REGION_MIN_IM);
            let min_im = IMAGE_REGION_MAX_IM
                - f64::from(y + tile_height) / f64::from(height)
                    * (IMAGE_REGION_MAX_IM - IMAGE_REGION_MIN_IM);

            let tile_id =
                u32::try_from(tiles.len()).map_err(|_| RenderError::DimensionsTooLarge)?;
            tiles.push(TilePlan {
                x,
                y,
                request: RenderTileRequest {
                    tile_id,
                    region: fractal_core::ComplexRegion {
                        min_re,
                        max_re,
                        min_im,
                        max_im,
                    },
                    width: tile_width,
                    height: tile_height,
                    max_iterations,
                },
            });
        }
    }

    Ok(tiles)
}

/// Assemble tile responses into a row-major RGB8 image, independent of response order.
pub fn assemble_rgb(
    width: u32,
    height: u32,
    tiles: &[TilePlan],
    responses: &[RenderTileResponse],
) -> Result<Vec<u8>, RenderError> {
    if width == 0 || height == 0 {
        return Err(RenderError::EmptyDimensions);
    }

    let image_len = (width as usize)
        .checked_mul(height as usize)
        .and_then(|pixels| pixels.checked_mul(3))
        .ok_or(RenderError::DimensionsTooLarge)?;
    let mut pixels = Vec::new();
    pixels
        .try_reserve_exact(image_len)
        .map_err(|_| RenderError::DimensionsTooLarge)?;
    pixels.resize(image_len, 0);

    let by_id: HashMap<_, _> = tiles
        .iter()
        .map(|tile| (tile.request.tile_id, tile))
        .collect();
    if by_id.len() != tiles.len() {
        return Err(RenderError::InvalidTileResponse);
    }

    let mut seen = HashSet::with_capacity(responses.len());
    for response in responses {
        let tile = by_id
            .get(&response.tile_id)
            .ok_or(RenderError::UnknownTile)?;
        let request = &tile.request;
        let expected_len = (request.width as usize)
            .checked_mul(request.height as usize)
            .and_then(|pixels| pixels.checked_mul(3))
            .ok_or(RenderError::DimensionsTooLarge)?;
        if !seen.insert(response.tile_id)
            || response.width != request.width
            || response.height != request.height
            || response.pixels.len() != expected_len
            || tile
                .x
                .checked_add(request.width)
                .is_none_or(|end| end > width)
            || tile
                .y
                .checked_add(request.height)
                .is_none_or(|end| end > height)
        {
            return Err(RenderError::InvalidTileResponse);
        }

        let row_bytes = request.width as usize * 3;
        for row in 0..request.height as usize {
            let source_start = row * row_bytes;
            let target_start = ((tile.y as usize + row) * width as usize + tile.x as usize) * 3;
            pixels[target_start..target_start + row_bytes]
                .copy_from_slice(&response.pixels[source_start..source_start + row_bytes]);
        }
    }

    if seen.len() != tiles.len() {
        return Err(RenderError::MissingTile);
    }

    Ok(pixels)
}

/// Encode an RGB8 buffer as a PNG image.
pub fn write_png<W: std::io::Write>(
    output: W,
    width: u32,
    height: u32,
    pixels: &[u8],
) -> Result<(), png::EncodingError> {
    let mut encoder = png::Encoder::new(output, width, height);
    encoder.set_color(png::ColorType::Rgb);
    encoder.set_depth(png::BitDepth::Eight);
    encoder.write_header()?.write_image_data(pixels)
}

/// Per-worker rendering summary derived from tile responses.
#[derive(Debug, Clone, PartialEq)]
pub struct WorkerSummary {
    /// Worker identifier reported in the responses.
    pub worker_id: String,
    /// Runtime reported in the responses, in its serialized form.
    pub runtime: RuntimeKind,
    /// Number of tiles this worker rendered.
    pub tile_count: usize,
    /// Mean per-tile latency in milliseconds.
    pub avg_latency_ms: f64,
}

/// Aggregate tile responses into deterministic per-worker summaries.
///
/// Responses are grouped by the `worker_id` and `runtime` they report. Each group's
/// average latency is the mean of `render_duration_ms + artificial_delay_ms`: the total
/// time the worker spent on a tile, including any configured artificial delay. That sum
/// is the per-tile cost the client-side balancer observes, so a worker with a large
/// `WORKER_DELAY_MS` shows a higher latency and is selected less often. Summaries are
/// sorted by worker id, breaking ties by runtime, so output is independent of the order
/// responses arrive.
pub fn summarize_workers(responses: &[RenderTileResponse]) -> Vec<WorkerSummary> {
    #[derive(Debug)]
    struct Group {
        worker_id: String,
        runtime: RuntimeKind,
        tile_count: usize,
        total_latency_ms: f64,
    }

    let mut groups: Vec<Group> = Vec::new();
    for response in responses {
        let latency_ms = response.render_duration_ms + response.artificial_delay_ms;
        match groups.iter_mut().find(|group| {
            group.worker_id == response.worker_id && group.runtime == response.runtime
        }) {
            Some(group) => {
                group.tile_count += 1;
                group.total_latency_ms += latency_ms;
            }
            None => groups.push(Group {
                worker_id: response.worker_id.clone(),
                runtime: response.runtime,
                tile_count: 1,
                total_latency_ms: latency_ms,
            }),
        }
    }

    let mut summaries: Vec<WorkerSummary> = groups
        .into_iter()
        .map(|group| WorkerSummary {
            avg_latency_ms: group.total_latency_ms / group.tile_count as f64,
            worker_id: group.worker_id,
            runtime: group.runtime,
            tile_count: group.tile_count,
        })
        .collect();
    summaries.sort_by(|a, b| {
        a.worker_id
            .cmp(&b.worker_id)
            .then_with(|| runtime_label(a.runtime).cmp(runtime_label(b.runtime)))
    });
    summaries
}

/// Format per-worker summaries as an aligned table with a header row.
///
/// The columns are `worker`, `runtime`, `tiles`, and `avg latency`. `worker` and
/// `runtime` are left-aligned; `tiles` and `avg latency` are right-aligned. Widths are
/// computed from the content so variable-length worker ids keep the table aligned.
pub fn format_worker_summary(summaries: &[WorkerSummary]) -> String {
    let worker_width = summaries
        .iter()
        .map(|summary| summary.worker_id.len())
        .max()
        .unwrap_or(0)
        .max(WORKER_HEADER.len());
    let runtime_width = summaries
        .iter()
        .map(|summary| runtime_label(summary.runtime).len())
        .max()
        .unwrap_or(0)
        .max(RUNTIME_HEADER.len());
    let tiles_width = summaries
        .iter()
        .map(|summary| summary.tile_count.to_string().len())
        .max()
        .unwrap_or(0)
        .max(TILES_HEADER.len());
    let latency_width = summaries
        .iter()
        .map(|summary| format_latency(summary.avg_latency_ms).len())
        .max()
        .unwrap_or(0)
        .max(LATENCY_HEADER.len());

    let widths = (worker_width, runtime_width, tiles_width, latency_width);
    let mut output = format_row(
        WORKER_HEADER,
        RUNTIME_HEADER,
        TILES_HEADER,
        LATENCY_HEADER,
        widths,
    );
    for summary in summaries {
        output.push_str(&format_row(
            &summary.worker_id,
            runtime_label(summary.runtime),
            &summary.tile_count.to_string(),
            &format_latency(summary.avg_latency_ms),
            widths,
        ));
    }
    output
}

const WORKER_HEADER: &str = "worker";
const RUNTIME_HEADER: &str = "runtime";
const TILES_HEADER: &str = "tiles";
const LATENCY_HEADER: &str = "avg latency";

/// The serialized runtime name, shared by display and deterministic ordering.
fn runtime_label(runtime: RuntimeKind) -> &'static str {
    match runtime {
        RuntimeKind::Tokio => "tokio",
        RuntimeKind::Compio => "compio",
    }
}

fn format_latency(latency_ms: f64) -> String {
    format!("{latency_ms:.0} ms")
}

fn format_row(
    worker: &str,
    runtime: &str,
    tiles: &str,
    latency: &str,
    (worker_width, runtime_width, tiles_width, latency_width): (usize, usize, usize, usize),
) -> String {
    format!(
        "{worker:<worker_width$}  {runtime:<runtime_width$}  {tiles:>tiles_width$}  {latency:>latency_width$}\n",
        worker = worker,
        runtime = runtime,
        tiles = tiles,
        latency = latency,
        worker_width = worker_width,
        runtime_width = runtime_width,
        tiles_width = tiles_width,
        latency_width = latency_width,
    )
}

#[cfg(test)]
mod tests {
    use std::io::Cursor;

    use showcase_api::model::RuntimeKind;

    use super::*;

    fn response(tile: &TilePlan, color: [u8; 3]) -> RenderTileResponse {
        let pixels = color.repeat((tile.request.width * tile.request.height) as usize);
        RenderTileResponse {
            tile_id: tile.request.tile_id,
            worker_id: "test-worker".to_owned(),
            runtime: RuntimeKind::Tokio,
            width: tile.request.width,
            height: tile.request.height,
            pixels,
            render_duration_ms: 1.0,
            artificial_delay_ms: 0.0,
        }
    }

    #[test]
    fn planning_covers_non_divisible_image_dimensions() {
        let tiles = plan_tiles(5, 3, 2, 64).unwrap();

        assert_eq!(tiles.len(), 6);
        assert_eq!((tiles[0].request.width, tiles[0].request.height), (2, 2));
        assert_eq!((tiles[2].x, tiles[2].request.width), (4, 1));
        assert_eq!((tiles[5].y, tiles[5].request.height), (2, 1));
    }

    #[test]
    fn assembly_uses_tile_coordinates_not_completion_order() {
        let tiles = plan_tiles(2, 2, 1, 16).unwrap();
        let colors = [[1, 0, 0], [2, 0, 0], [3, 0, 0], [4, 0, 0]];
        let responses: Vec<_> = tiles
            .iter()
            .zip(colors)
            .rev()
            .map(|(tile, color)| response(tile, color))
            .collect();

        let image = assemble_rgb(2, 2, &tiles, &responses).unwrap();

        assert_eq!(image, [1, 0, 0, 2, 0, 0, 3, 0, 0, 4, 0, 0]);
    }

    #[test]
    fn single_tile_plan_covers_the_whole_image() {
        let tiles = plan_tiles(3, 2, 8, 64).unwrap();

        assert_eq!(tiles.len(), 1);
        assert_eq!((tiles[0].x, tiles[0].y), (0, 0));
        assert_eq!((tiles[0].request.width, tiles[0].request.height), (3, 2));
    }

    #[test]
    fn assembly_rejects_a_missing_tile_response() {
        let tiles = plan_tiles(2, 2, 1, 16).unwrap();
        let responses: Vec<_> = tiles[..3]
            .iter()
            .map(|tile| response(tile, [0, 0, 0]))
            .collect();

        assert_eq!(
            assemble_rgb(2, 2, &tiles, &responses),
            Err(RenderError::MissingTile)
        );
    }

    #[test]
    fn assembly_rejects_an_unknown_tile_response() {
        let tiles = plan_tiles(1, 1, 1, 16).unwrap();
        let mut stray = response(&tiles[0], [0, 0, 0]);
        stray.tile_id = 7;

        assert_eq!(
            assemble_rgb(1, 1, &tiles, &[stray]),
            Err(RenderError::UnknownTile)
        );
    }

    #[test]
    fn assembly_rejects_invalid_tile_responses() {
        let tiles = plan_tiles(2, 1, 1, 16).unwrap();
        let first = response(&tiles[0], [0, 0, 0]);
        let second = response(&tiles[1], [1, 1, 1]);
        let mut truncated = response(&tiles[0], [0, 0, 0]);
        truncated.pixels.pop();

        // A duplicate identifier and a short pixel buffer are both invalid.
        assert_eq!(
            assemble_rgb(2, 1, &tiles, &[first.clone(), first, second]),
            Err(RenderError::InvalidTileResponse)
        );
        assert_eq!(
            assemble_rgb(2, 1, &tiles, &[truncated]),
            Err(RenderError::InvalidTileResponse)
        );
    }

    #[test]
    fn rendered_tiles_round_trip_through_a_decoded_png() {
        let tiles = plan_tiles(5, 3, 2, 64).unwrap();
        let colors: Vec<[u8; 3]> = (0..tiles.len()).map(|index| [index as u8, 0, 0]).collect();
        // Deliver the responses in reverse completion order; assembly must
        // place tiles by coordinates instead.
        let responses: Vec<_> = tiles
            .iter()
            .zip(colors)
            .rev()
            .map(|(tile, color)| response(tile, color))
            .collect();

        let pixels = assemble_rgb(5, 3, &tiles, &responses).unwrap();
        let mut encoded = Vec::new();
        write_png(&mut encoded, 5, 3, &pixels).unwrap();

        let mut reader = png::Decoder::new(Cursor::new(encoded)).read_info().unwrap();
        let mut decoded = vec![0; reader.output_buffer_size().unwrap()];
        let info = reader.next_frame(&mut decoded).unwrap();
        assert_eq!((info.width, info.height), (5, 3));

        let pixel_at = |x: u32, y: u32| {
            let offset = ((y * 5 + x) * 3) as usize;
            [decoded[offset], decoded[offset + 1], decoded[offset + 2]]
        };
        // Tile 0 is the 2x2 tile at the origin; tile 5 is the 1x1 tile at
        // the bottom-right corner.
        assert_eq!(pixel_at(0, 0), [0, 0, 0]);
        assert_eq!(pixel_at(1, 1), [0, 0, 0]);
        assert_eq!(pixel_at(4, 2), [5, 0, 0]);
    }

    #[test]
    fn png_output_has_expected_dimensions_and_rgb_pixels() {
        let pixels = [7, 8, 9, 10, 11, 12];
        let mut encoded = Vec::new();
        write_png(&mut encoded, 2, 1, &pixels).unwrap();

        let decoder = png::Decoder::new(Cursor::new(encoded));
        let mut reader = decoder.read_info().unwrap();
        let mut decoded = vec![0; reader.output_buffer_size().unwrap()];
        let info = reader.next_frame(&mut decoded).unwrap();

        assert_eq!((info.width, info.height), (2, 1));
        assert_eq!(&decoded[..info.buffer_size()], &pixels);
    }

    fn tile_response(
        worker_id: &str,
        runtime: RuntimeKind,
        render_ms: f64,
        delay_ms: f64,
    ) -> RenderTileResponse {
        RenderTileResponse {
            tile_id: 0,
            worker_id: worker_id.to_owned(),
            runtime,
            width: 1,
            height: 1,
            pixels: vec![0, 0, 0],
            render_duration_ms: render_ms,
            artificial_delay_ms: delay_ms,
        }
    }

    #[test]
    fn summarize_workers_groups_by_worker_and_averages_latency() {
        let responses = vec![
            tile_response("worker-a", RuntimeKind::Tokio, 10.0, 0.0),
            tile_response("worker-b", RuntimeKind::Tokio, 5.0, 5.0),
            tile_response("worker-a", RuntimeKind::Tokio, 20.0, 0.0),
        ];

        let summaries = summarize_workers(&responses);

        assert_eq!(summaries.len(), 2);
        assert_eq!(summaries[0].worker_id, "worker-a");
        assert_eq!(summaries[0].runtime, RuntimeKind::Tokio);
        assert_eq!(summaries[0].tile_count, 2);
        assert_eq!(summaries[0].avg_latency_ms, 15.0);
        assert_eq!(summaries[1].worker_id, "worker-b");
        assert_eq!(summaries[1].tile_count, 1);
        assert_eq!(summaries[1].avg_latency_ms, 10.0);
    }

    #[test]
    fn summarize_workers_latency_includes_the_artificial_delay() {
        let responses = vec![tile_response("slow-worker", RuntimeKind::Tokio, 4.0, 96.0)];

        let summaries = summarize_workers(&responses);

        assert_eq!(summaries.len(), 1);
        assert_eq!(summaries[0].avg_latency_ms, 100.0);
    }

    #[test]
    fn summarize_workers_is_sorted_by_worker_id_regardless_of_arrival() {
        let responses = vec![
            tile_response("worker-c", RuntimeKind::Tokio, 1.0, 0.0),
            tile_response("worker-a", RuntimeKind::Tokio, 1.0, 0.0),
            tile_response("worker-b", RuntimeKind::Tokio, 1.0, 0.0),
        ];

        let summaries = summarize_workers(&responses);
        let ids: Vec<_> = summaries
            .iter()
            .map(|summary| summary.worker_id.as_str())
            .collect();

        assert_eq!(ids, ["worker-a", "worker-b", "worker-c"]);
    }

    #[test]
    fn format_worker_summary_renders_a_header_and_one_row_per_worker() {
        let summaries = vec![
            WorkerSummary {
                worker_id: "tokio-worker-1".to_owned(),
                runtime: RuntimeKind::Tokio,
                tile_count: 19,
                avg_latency_ms: 84.0,
            },
            WorkerSummary {
                worker_id: "tokio-worker-2".to_owned(),
                runtime: RuntimeKind::Tokio,
                tile_count: 45,
                avg_latency_ms: 12.4,
            },
        ];

        let table = format_worker_summary(&summaries);
        let lines: Vec<_> = table.lines().collect();

        assert_eq!(lines.len(), 3);
        assert!(lines[0].contains("worker"));
        assert!(lines[0].contains("runtime"));
        assert!(lines[0].contains("tiles"));
        assert!(lines[0].contains("avg latency"));
        assert!(lines[1].contains("tokio-worker-1"));
        assert!(lines[1].contains("tokio"));
        assert!(lines[1].contains("19"));
        assert!(lines[1].contains("84 ms"));
        assert!(lines[2].contains("tokio-worker-2"));
        assert!(lines[2].contains("45"));
        assert!(lines[2].contains("12 ms"));
    }
}
