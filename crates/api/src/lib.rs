pub mod model;

/// Separates failures to execute a render request from failures reported by the API.
#[derive(Debug)]
pub enum RenderClientError<T> {
    Transport(T),
    Api(http::StatusCode),
    Protocol(String),
}
