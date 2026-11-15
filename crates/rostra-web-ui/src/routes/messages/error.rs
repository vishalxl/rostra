use axum::response::{IntoResponse, Response};

/// Keeps private error responses off the successful path's stack.
#[derive(Debug)]
pub(crate) struct MessageError(Box<Response>);

impl From<Response> for MessageError {
    fn from(response: Response) -> Self {
        Self(Box::new(response))
    }
}

impl IntoResponse for MessageError {
    fn into_response(self) -> Response {
        *self.0
    }
}
