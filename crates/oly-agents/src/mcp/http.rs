//! MCP over streamable HTTP (A-15): rmcp's transport worker on top of our own
//! `reqwest` 0.12 client from `oly_providers::guarded_client` (no redirects,
//! the anti-rebinding resolver, TLS 1.2+ with the OS roots). Bodies and SSE
//! events are capped at 8 MiB (A-17); secret headers are marked sensitive and
//! never go in the URL (A-14).

use std::borrow::Cow;
use std::collections::{HashMap, VecDeque};
use std::sync::Arc;
use std::sync::atomic::{AtomicU16, Ordering};

use futures_util::stream::{self, BoxStream, StreamExt};
use reqwest::header::{ACCEPT, CONTENT_TYPE, HeaderName, HeaderValue};
use rmcp::model::{ClientJsonRpcMessage, ServerJsonRpcMessage};
use rmcp::transport::common::http_header::{
    EVENT_STREAM_MIME_TYPE, HEADER_LAST_EVENT_ID, HEADER_SESSION_ID, JSON_MIME_TYPE,
};
use rmcp::transport::streamable_http_client::{
    HttpStatusError, SseError, StreamableHttpClient, StreamableHttpError,
    StreamableHttpPostResponse,
};
use sse_stream::Sse;

/// One JSON body or SSE event from a server (A-17).
pub const BODY_MAX: usize = 8 * 1024 * 1024;

#[derive(Debug)]
pub struct HttpError(pub String);

impl std::fmt::Display for HttpError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for HttpError {}

type Error = StreamableHttpError<HttpError>;

#[derive(Clone)]
pub(crate) struct McpHttp {
    pub client: reqwest::Client,
    /// The server's `headers` secrets, already marked sensitive.
    pub secrets: Arc<Vec<(HeaderName, HeaderValue)>>,
    /// Last HTTP status seen (0 before any, 1 after a network failure): the
    /// manager tells `auth_failed` from `unreachable` with it.
    pub last_status: Arc<AtomicU16>,
}

/// Header names a secret may not take: the transport sets them.
pub(crate) fn reserved(name: &str) -> bool {
    let n = name.to_ascii_lowercase();
    n.starts_with("mcp-")
        || matches!(
            n.as_str(),
            "host" | "content-type" | "content-length" | "accept" | "last-event-id"
        )
}

impl McpHttp {
    fn request(
        &self,
        mut req: reqwest::RequestBuilder,
        session_id: Option<&str>,
        auth: Option<String>,
        custom: HashMap<HeaderName, HeaderValue>,
    ) -> reqwest::RequestBuilder {
        for (name, value) in custom {
            req = req.header(name, value);
        }
        for (name, value) in self.secrets.iter() {
            req = req.header(name.clone(), value.clone());
        }
        if let Some(token) = auth {
            req = req.bearer_auth(token);
        }
        if let Some(id) = session_id {
            req = req.header(HEADER_SESSION_ID, id);
        }
        req
    }

    async fn send(&self, req: reqwest::RequestBuilder) -> Result<reqwest::Response, Error> {
        match req.send().await {
            Ok(resp) => {
                self.last_status
                    .store(resp.status().as_u16(), Ordering::SeqCst);
                Ok(resp)
            }
            Err(e) => {
                self.last_status.store(1, Ordering::SeqCst);
                // `without_url`: the URL may carry a path the user considers private.
                Err(StreamableHttpError::Client(HttpError(
                    e.without_url().to_string(),
                )))
            }
        }
    }
}

fn status_error(resp: &reqwest::Response) -> Error {
    StreamableHttpError::HttpStatus(HttpStatusError::new(resp.status().as_u16(), None))
}

fn content_type(resp: &reqwest::Response) -> String {
    resp.headers()
        .get(CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("")
        .split(';')
        .next()
        .unwrap_or("")
        .trim()
        .to_ascii_lowercase()
}

async fn read_body(mut resp: reqwest::Response) -> Result<Vec<u8>, Error> {
    let mut body = Vec::new();
    while let Some(chunk) = resp
        .chunk()
        .await
        .map_err(|e| StreamableHttpError::Client(HttpError(e.without_url().to_string())))?
    {
        if body.len() + chunk.len() > BODY_MAX {
            return Err(StreamableHttpError::ResponseBodyTooLarge { max_size: BODY_MAX });
        }
        body.extend_from_slice(&chunk);
    }
    Ok(body)
}

/// The body as SSE events, each capped at [`BODY_MAX`]; an oversized line or
/// event ends the stream with an error.
fn sse(resp: reqwest::Response) -> BoxStream<'static, Result<Sse, SseError>> {
    let parser = oly_providers::SseParser::with_max(BODY_MAX);
    stream::unfold(
        (Some(resp), parser, VecDeque::new()),
        |(mut resp, mut parser, mut ready)| async move {
            loop {
                if let Some(e) = ready.pop_front() {
                    return Some((Ok(e), (resp, parser, ready)));
                }
                let r = resp.as_mut()?;
                match r.chunk().await {
                    Ok(Some(chunk)) => {
                        let mut out = Vec::new();
                        if let Err(why) = parser.push(&chunk, &mut out) {
                            let err = SseError::Body(Box::new(HttpError(why.into())));
                            return Some((Err(err), (None, parser, ready)));
                        }
                        ready.extend(out.into_iter().map(|e| Sse {
                            event: (!e.event.is_empty()).then_some(e.event),
                            data: Some(e.data),
                            id: None,
                            retry: None,
                        }));
                    }
                    Ok(None) => {
                        parser.finish();
                        return None;
                    }
                    Err(e) => {
                        let err = SseError::Body(Box::new(HttpError(e.without_url().to_string())));
                        return Some((Err(err), (None, parser, ready)));
                    }
                }
            }
        },
    )
    .boxed()
}

impl StreamableHttpClient for McpHttp {
    type Error = HttpError;

    async fn post_message(
        &self,
        uri: Arc<str>,
        message: ClientJsonRpcMessage,
        session_id: Option<Arc<str>>,
        auth: Option<String>,
        custom: HashMap<HeaderName, HeaderValue>,
    ) -> Result<StreamableHttpPostResponse, Error> {
        let body = serde_json::to_vec(&message)?;
        let req = self
            .client
            .post(uri.as_ref())
            .header(
                ACCEPT,
                format!("{EVENT_STREAM_MIME_TYPE}, {JSON_MIME_TYPE}"),
            )
            .header(CONTENT_TYPE, JSON_MIME_TYPE)
            .body(body);
        let resp = self
            .send(self.request(req, session_id.as_deref(), auth, custom))
            .await?;
        let status = resp.status();
        if status == reqwest::StatusCode::ACCEPTED || status == reqwest::StatusCode::NO_CONTENT {
            return Ok(StreamableHttpPostResponse::Accepted);
        }
        if status == reqwest::StatusCode::NOT_FOUND && session_id.is_some() {
            return Err(StreamableHttpError::SessionExpired);
        }
        if !status.is_success() {
            return Err(status_error(&resp));
        }
        let session = resp
            .headers()
            .get(HEADER_SESSION_ID)
            .and_then(|v| v.to_str().ok())
            .map(str::to_owned);
        match content_type(&resp).as_str() {
            JSON_MIME_TYPE => {
                let body = read_body(resp).await?;
                if body.is_empty() {
                    return Ok(StreamableHttpPostResponse::Accepted);
                }
                let msg: ServerJsonRpcMessage = serde_json::from_slice(&body)?;
                Ok(StreamableHttpPostResponse::Json(msg, session))
            }
            EVENT_STREAM_MIME_TYPE => Ok(StreamableHttpPostResponse::Sse(sse(resp), session)),
            "" if resp.content_length() == Some(0) => Ok(StreamableHttpPostResponse::Accepted),
            other => Err(StreamableHttpError::UnexpectedContentType(Some(
                other.chars().take(100).collect(),
            ))),
        }
    }

    async fn delete_session(
        &self,
        uri: Arc<str>,
        session_id: Arc<str>,
        auth: Option<String>,
        custom: HashMap<HeaderName, HeaderValue>,
    ) -> Result<(), Error> {
        let req = self.client.delete(uri.as_ref());
        let resp = self
            .send(self.request(req, Some(&session_id), auth, custom))
            .await?;
        if resp.status().is_success() || resp.status() == reqwest::StatusCode::METHOD_NOT_ALLOWED {
            Ok(())
        } else {
            Err(status_error(&resp))
        }
    }

    async fn get_stream(
        &self,
        uri: Arc<str>,
        session_id: Option<Arc<str>>,
        last_event_id: Option<String>,
        auth: Option<String>,
        custom: HashMap<HeaderName, HeaderValue>,
    ) -> Result<BoxStream<'static, Result<Sse, SseError>>, Error> {
        let mut req = self
            .client
            .get(uri.as_ref())
            .header(ACCEPT, EVENT_STREAM_MIME_TYPE);
        if let Some(id) = last_event_id {
            req = req.header(HEADER_LAST_EVENT_ID, id);
        }
        let resp = self
            .send(self.request(req, session_id.as_deref(), auth, custom))
            .await?;
        let status = resp.status();
        if status == reqwest::StatusCode::METHOD_NOT_ALLOWED {
            return Err(StreamableHttpError::ServerDoesNotSupportSse);
        }
        if status == reqwest::StatusCode::NOT_FOUND && session_id.is_some() {
            return Err(StreamableHttpError::SessionExpired);
        }
        if !status.is_success() {
            return Err(status_error(&resp));
        }
        if content_type(&resp) != EVENT_STREAM_MIME_TYPE {
            return Err(StreamableHttpError::UnexpectedServerResponse(
                Cow::Borrowed("GET did not return an event stream"),
            ));
        }
        Ok(sse(resp))
    }
}
