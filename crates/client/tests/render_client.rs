use fractal_core::ComplexRegion;
use showcase_api::{
    RenderClientError,
    model::{RenderTileRequest, RenderTileResponse, RuntimeKind},
};
use showcase_client::{BoxedHttpClient, RenderClient, into_tower_http_client};
use tower::{BoxError, ServiceBuilder, util::BoxCloneSyncService};
use tower_http_client::rewrite_uri::RewriteUriLayer;
use wiremock::{
    Mock, MockServer, ResponseTemplate,
    matchers::{body_json, method, path},
};

fn sample_request() -> RenderTileRequest {
    RenderTileRequest {
        tile_id: 7,
        region: ComplexRegion {
            min_re: -2.0,
            max_re: 1.0,
            min_im: -1.0,
            max_im: 1.0,
        },
        width: 2,
        height: 2,
        max_iterations: 32,
    }
}

fn sample_response(tile_id: u32) -> RenderTileResponse {
    RenderTileResponse {
        tile_id,
        worker_id: "test-worker".to_owned(),
        runtime: RuntimeKind::Tokio,
        width: 2,
        height: 2,
        pixels: vec![0, 0, 0, 12, 34, 56, 78, 90, 112, 134, 156, 178],
        render_duration_ms: 1.5,
        artificial_delay_ms: 0.0,
    }
}

/// Compose the showcase client transport with a library `RewriteUriLayer` that
/// resolves relative request URIs against a normalized worker origin.
fn origin_service(origin: &str) -> BoxedHttpClient {
    let mut base = reqwest::Url::parse(origin).unwrap();
    if !base.path().ends_with('/') {
        base.set_path(&format!("{}/", base.path()));
    }
    let service = ServiceBuilder::new()
        .layer(RewriteUriLayer::new(
            move |uri: &http::Uri| -> Result<http::Uri, BoxError> {
                let path_and_query = uri.path_and_query().map_or("/", |pq| pq.as_str());
                let relative = path_and_query.trim_start_matches('/');
                base.join(relative)
                    .map_err(BoxError::from)
                    .and_then(|url| url.as_str().parse::<http::Uri>().map_err(BoxError::from))
            },
        ))
        .service(into_tower_http_client(reqwest::Client::new()));
    BoxCloneSyncService::new(service)
}

#[tokio::test]
async fn render_client_sends_json_and_deserializes_response() {
    let mock_server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/render"))
        .and(body_json(serde_json::to_value(sample_request()).unwrap()))
        .respond_with(ResponseTemplate::new(200).set_body_json(sample_response(7)))
        .expect(1)
        .mount(&mock_server)
        .await;

    let mut client = RenderClient::new(origin_service(&mock_server.uri()));

    let response = client.render_tile(sample_request()).await.unwrap();

    assert_eq!(response, sample_response(7));
}

#[tokio::test]
async fn origin_layer_applies_a_path_prefix() {
    let mock_server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/api/render"))
        .respond_with(ResponseTemplate::new(200).set_body_json(sample_response(1)))
        .expect(1)
        .mount(&mock_server)
        .await;

    let mut client = RenderClient::new(origin_service(&format!("{}/api", mock_server.uri())));

    let response = client.render_tile(sample_request()).await.unwrap();

    assert_eq!(response.tile_id, 1);
}

#[tokio::test]
async fn non_success_status_maps_to_an_api_error() {
    let mock_server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/render"))
        .respond_with(ResponseTemplate::new(503))
        .mount(&mock_server)
        .await;

    let mut client = RenderClient::new(origin_service(&mock_server.uri()));
    let error = client.render_tile(sample_request()).await.unwrap_err();

    assert!(matches!(
        error,
        RenderClientError::Api(http::StatusCode::SERVICE_UNAVAILABLE)
    ));
}

#[tokio::test]
async fn stopped_server_is_a_transport_error() {
    let mut client = RenderClient::new(origin_service("http://127.0.0.1:1"));
    let error = client.render_tile(sample_request()).await.unwrap_err();

    assert!(matches!(error, RenderClientError::Transport(_)));
}

#[tokio::test]
async fn malformed_success_response_is_a_protocol_error() {
    let mock_server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/render"))
        .respond_with(ResponseTemplate::new(200).set_body_string("not-json"))
        .mount(&mock_server)
        .await;

    let mut client = RenderClient::new(origin_service(&mock_server.uri()));
    let error = client.render_tile(sample_request()).await.unwrap_err();

    assert!(matches!(error, RenderClientError::Protocol(_)));
}
