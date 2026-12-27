# tower-http-showcase

A small distributed Mandelbrot rendering lab. It includes a deterministic tile
renderer, Tokio render workers, and a renderer that assembles a PNG from tile
responses balanced across the workers with Tower.

## Typed render client over Tower

The renderer reaches workers through a typed client composed over Tower
middleware rather than a bespoke HTTP-client trait:

```text
RenderClient<S> -> Tower middleware -> reqwest adapter
```

`RenderClient<S>` adapts the tile-rendering operation to an arbitrary
normalized Tower service. Service failures stay as `S::Error`, while non-success
HTTP responses and malformed response bodies are represented as separate
API/protocol variants of `RenderClientError`. The transport adapter converts
replayable `Full<Bytes>` request bodies to `reqwest::Body` and erases response
bodies to `BoxBody`, so concrete reqwest body types do not leak into the client
API.

The renderer composes per-worker URI rewriting, `PeakEwma` load tracking, P2C
balancing, buffering, and a concurrency limit into one cloneable client stack.
The stack is boxed only at the homogeneous client boundary, and no retry is
added. See [architecture decisions](docs/decisions.md) for the rationale behind
the transport boundary and middleware composition.

## Run a Tokio worker

```sh
devenv shell cargo run -p showcase-server
```

The worker listens on `0.0.0.0:8080` by default. Configure it with
`WORKER_ID`, `LISTEN_ADDR`, and `WORKER_DELAY_MS`.

Render one RGB8 tile:

```sh
curl http://127.0.0.1:8080/render \
  -H 'content-type: application/json' \
  -d '{"tile_id":0,"region":{"min_re":-2.0,"max_re":1.0,"min_im":-1.0,"max_im":1.0},"width":128,"height":128,"max_iterations":500}'
```

The response contains the tile metadata and row-major RGB8 pixel bytes as a
JSON array.

## Render a PNG through the workers

The renderer splits an image into tiles and sends them concurrently across the
workers over the Tower `PeakEwma`/`Balance` client stack above. Repeat
`--worker` to add workers; it defaults to a single `http://127.0.0.1:8080`.
Responses are assembled by tile coordinates before the PNG is written, then a
per-worker summary is printed. The default output is `target/mandelbrot.png`.

```sh
devenv shell cargo run -p showcase-renderer -- \
  --worker http://127.0.0.1:8080 \
  --worker http://127.0.0.1:8081 \
  --width 1024 --height 1024 --tile-size 128 \
  --max-iterations 500 --output target/mandelbrot.png
```

A worker started with `WORKER_DELAY_MS` reports a higher average latency and is
selected less often, so the balancer spreads tiles toward the faster worker:

```text
Rendered 64 tiles in 0.57s
worker          runtime  tiles  avg latency
tokio-worker-1  tokio       48        16 ms
tokio-worker-2  tokio       16       211 ms
Output: target/mandelbrot.png
```

## Tests

Run the complete configured check and test graph with:

```sh
devenv tasks run tests
```

This task graph runs formatting, Clippy, workspace checks and tests (including
Wiremock), then starts the test worker, waits for its `/health` probe, and
exercises both its HTTP API and PNG renderer. Devenv stops the worker when the
task graph finishes. To run just the renderer integration task and its
dependencies:

```sh
devenv tasks run tests:renderer-http
```

Format Rust code with the shared workspace style using:

```sh
devenv tasks run format:rust
```

## Deliberate limitations

Only the Tokio runtime is implemented; the `compio` variant of `RuntimeKind`
exists in the wire protocol for a future Compio worker. There is no retry,
tracing, or OTLP export yet.
