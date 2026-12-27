# tower-http-showcase

A small distributed Mandelbrot rendering and tracing lab. It includes a
deterministic tile renderer, Tokio workers, a Tower-balanced hello client, and a
renderer that assembles a PNG from worker responses.

## Tower HTTP client showcase

The hello example demonstrates a typed remote API composed over Tower rather
than a bespoke HTTP-client trait:

```text
HelloService -> HelloClient<S> -> Tower middleware -> reqwest adapter
```

`HelloService` describes the domain operation; `HelloClient<S>` adapts it to an
arbitrary normalized Tower service. Service failures stay as `S::Error`, while
non-success HTTP responses and malformed response bodies are represented as
separate API/protocol errors. The transport adapter converts replayable
`Full<Bytes>` request bodies to `reqwest::Body` and erases response bodies to
`BoxBody`, so concrete reqwest body types do not leak into the client API.

The runnable client composes retry, per-node URI rewriting, request headers,
logging, `PeakEwma` balancing, buffering, and concurrency limiting. The node
base path is applied by the dedicated `RewriteUriLayer`; the final service stack
is boxed only after composition so the balancer can hold one service type.

Run it while the showcase server is listening at `localhost:8080`. The server
exposes the example's logical node routes under `/node/{id}`:

```sh
devenv shell cargo run -p showcase-client --example check_server
```

See [architecture decisions](docs/decisions.md) for the rationale behind the
transport boundary and middleware composition.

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
workers, reusing the same Tower `PeakEwma`/`Balance` client stack as the example
above. Repeat `--worker` to add workers; it defaults to a single
`http://127.0.0.1:8080`. Responses are assembled by tile coordinates before the
PNG is written, then a per-worker summary is printed. The default output is
`target/mandelbrot.png`.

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
task graph finishes. To run just the renderer integration task and its dependencies:

```sh
devenv tasks run tests:renderer-http
```

Format Rust code with the shared workspace style using:

```sh
devenv tasks run format:rust
```
