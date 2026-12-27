use bytes::Bytes;
use http::{Request, Response};
use http_body_util::{BodyExt as _, Full, combinators::BoxBody};
use showcase_api::{
    RenderClientError,
    model::{RenderTileRequest, RenderTileResponse},
};
use tower::{BoxError, Service, ServiceBuilder};
use tower_http::ServiceBuilderExt as _;
use tower_http_client::{ResponseExt as _, ServiceExt as _};
use tower_reqwest::HttpClientLayer;

/// A request body that middleware can clone and replay.
pub type CloneableBody = Full<Bytes>;

/// A normalized HTTP service boundary around the concrete reqwest transport.
pub type BoxedHttpClient = tower::util::BoxCloneSyncService<
    Request<CloneableBody>,
    Response<BoxBody<Bytes, BoxError>>,
    BoxError,
>;

/// Adapt reqwest's concrete request/response bodies to the composable Tower contract.
pub fn into_tower_http_client(
    client: reqwest::Client,
) -> impl Send
+ Clone
+ Service<
    Request<CloneableBody>,
    Response = Response<BoxBody<Bytes, BoxError>>,
    Error = BoxError,
    Future: Send,
> {
    ServiceBuilder::new()
        .map_err(BoxError::from)
        .map_response_body(|body: reqwest::Body| body.map_err(BoxError::from).boxed())
        .map_request_body(reqwest::Body::wrap)
        .layer(HttpClientLayer)
        .service(client)
}

/// Typed render client over any normalized Tower HTTP service.
pub struct RenderClient<S> {
    service: S,
}

impl<S> RenderClient<S> {
    pub fn new(service: S) -> Self {
        Self { service }
    }
}

impl<S> RenderClient<S>
where
    S: Service<Request<CloneableBody>, Response = Response<BoxBody<Bytes, BoxError>>> + Send,
    S::Error: Send + 'static,
    S::Future: Send + 'static,
{
    /// Render one tile by posting the request to the worker's `/render` route.
    pub async fn render_tile(
        &mut self,
        request: RenderTileRequest,
    ) -> Result<RenderTileResponse, RenderClientError<S::Error>> {
        let response = self
            .service
            .post("/render")
            .json(&request)
            .map_err(|error| RenderClientError::Protocol(error.to_string()))?
            .send()
            .await
            .map_err(RenderClientError::Transport)?;

        let status = response.status();
        if !status.is_success() {
            return Err(RenderClientError::Api(status));
        }

        response
            .body_reader()
            .json::<RenderTileResponse>()
            .await
            .map_err(|error| RenderClientError::Protocol(error.to_string()))
    }
}
