# Architecture decisions

## Keep the typed render client separate from Tower transport

`RenderClient<S>` represents the typed tile-rendering operation. It adapts that
operation to a generic Tower service and exposes `S::Error` as its transport
error. HTTP status failures and response decoding failures are separate
variants of `RenderClientError`, distinct from service failures. Tower
`Service` remains the HTTP execution abstraction; the showcase does not add a
second generic `execute()` trait.

## Normalize reqwest bodies at one boundary

The transport adapter accepts `Full<Bytes>` so requests are cloneable and can
be replayed by Tower middleware. It converts that body to `reqwest::Body`
immediately before `HttpClientLayer`, then maps response bodies to
`BoxBody<Bytes, BoxError>`. The concrete reqwest body types stop at this
adapter.

## Keep specialized middleware specialized

Each worker receives a `RewriteUriLayer` with its own origin, so one request
shape addresses every backend. `PeakEwma` tracks per-worker latency and
`Balance` selects between workers with power-of-two choices; buffering and a
concurrency limit are composed around the balanced service. Type erasure is
delayed until the composed client must be cloneable and homogeneous for
concurrent calls. No retry is applied: a failed tile surfaces as a
`RenderClientError` and aborts the render rather than being masked.

## Delegate readiness to the client extension

`RenderClient` sends requests using `tower_http_client::ServiceExt::send`. Its
implementation reaches `ServiceExt::execute`, which awaits readiness and calls
the same service instance. The typed client therefore does not duplicate Tower
readiness polling or clone a service between readiness and `call`.
