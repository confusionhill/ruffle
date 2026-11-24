use super::SharedLucentState;
use super::engines::HttpEvent;
use crate::backends::DesktopNavigatorInterface;
use crate::player::WinitExecutor;
use ruffle_core::backend::navigator::{
    ErrorResponse, NavigationMethod, NavigatorBackend, OwnedFuture, Request, SuccessResponse,
};
use ruffle_core::indexmap::IndexMap;
use ruffle_core::loader::Error as LoaderError;
use ruffle_core::socket::{SocketAction, SocketHandle};
use ruffle_frontend_utils::backends::navigator::ExternalNavigatorBackend;
use std::borrow::Cow;
use std::cell::RefCell;
use std::collections::BTreeMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};
use url::{ParseError, Url};

static NEXT_HTTP_ID: AtomicU64 = AtomicU64::new(1);

type InnerNavigator = ExternalNavigatorBackend<WinitExecutor, DesktopNavigatorInterface>;

pub struct LoggingNavigatorBackend {
    inner: RefCell<InnerNavigator>,
    state: SharedLucentState,
}

impl LoggingNavigatorBackend {
    pub fn new(inner: InnerNavigator, state: SharedLucentState) -> Self {
        Self {
            inner: RefCell::new(inner),
            state,
        }
    }

    fn emit(&self, event: HttpEvent) {
        if let Ok(mut guard) = self.state.lock() {
            guard.http_logger.record(event);
        }
    }
}

fn format_body_preview(bytes: &[u8]) -> String {
    const MAX_PREVIEW_BYTES: usize = 128 * 1024;
    if bytes.is_empty() {
        return String::new();
    }
    if bytes.starts_with(b"FWS") || bytes.starts_with(b"CWS") || bytes.starts_with(b"ZWS") {
        let sig = std::str::from_utf8(&bytes[..3]).unwrap_or("SWF");
        return format!("<SWF binary ({sig}), {} bytes>", bytes.len());
    }
    let slice = &bytes[..bytes.len().min(MAX_PREVIEW_BYTES)];
    match std::str::from_utf8(slice) {
        Ok(text) => {
            if bytes.len() > MAX_PREVIEW_BYTES {
                format!("{text}\n\n... [truncated, {} total bytes]", bytes.len())
            } else {
                text.to_string()
            }
        }
        Err(_) => format!("<binary data, {} bytes>", bytes.len()),
    }
}

struct LoggingSuccessResponse {
    inner: Box<dyn SuccessResponse>,
    request_id: u64,
    state: SharedLucentState,
}

impl SuccessResponse for LoggingSuccessResponse {
    fn url(&self) -> Cow<'_, str> {
        self.inner.url()
    }

    fn set_url(&mut self, url: String) {
        self.inner.set_url(url);
    }

    fn body(self: Box<Self>) -> OwnedFuture<Vec<u8>, LoaderError> {
        let request_id = self.request_id;
        let state = self.state;
        let fut = self.inner.body();
        Box::pin(async move {
            let res = fut.await;
            if let Ok(ref data) = res {
                let preview = format_body_preview(data);
                if let Ok(mut guard) = state.lock() {
                    guard.http_logger.record(HttpEvent::Body {
                        id: request_id,
                        bytes: data.len() as u64,
                        res_body: preview,
                    });
                }
            }
            res
        })
    }

    fn text_encoding(&self) -> Option<&'static encoding_rs::Encoding> {
        self.inner.text_encoding()
    }

    fn status(&self) -> u16 {
        self.inner.status()
    }

    fn redirected(&self) -> bool {
        self.inner.redirected()
    }

    fn next_chunk(&mut self) -> OwnedFuture<Option<Vec<u8>>, LoaderError> {
        self.inner.next_chunk()
    }

    fn expected_length(&self) -> Result<Option<u64>, LoaderError> {
        self.inner.expected_length()
    }
}

impl NavigatorBackend for LoggingNavigatorBackend {
    fn navigate_to_url(
        &self,
        url: &str,
        target: &str,
        vars_method: Option<(NavigationMethod, IndexMap<String, String>)>,
    ) {
        self.inner
            .borrow()
            .navigate_to_url(url, target, vars_method);
    }

    fn fetch(&self, request: Request) -> OwnedFuture<Box<dyn SuccessResponse>, ErrorResponse> {
        let request_id = NEXT_HTTP_ID.fetch_add(1, Ordering::Relaxed);
        let method = match request.method() {
            NavigationMethod::Get => "GET",
            NavigationMethod::Post => "POST",
        }
        .to_string();
        let req_url = request.url().to_string();
        let req_headers: BTreeMap<String, String> = request
            .headers()
            .iter()
            .map(|(k, v)| (k.clone(), v.clone()))
            .collect();
        let (req_body, req_mime) = match request.body() {
            Some((bytes, mime)) => (Some(format_body_preview(bytes)), Some(mime.clone())),
            None => (None, None),
        };

        self.emit(HttpEvent::Start {
            id: request_id,
            method,
            url: req_url.clone(),
            req_headers,
            req_body,
            req_mime,
        });

        let state = self.state.clone();
        let started = Instant::now();
        let fut = self.inner.borrow().fetch(request);

        Box::pin(async move {
            let res = fut.await;
            let duration_ms = started.elapsed().as_millis() as u64;
            match res {
                Ok(ok_res) => {
                    let status = i32::from(ok_res.status());
                    let bytes = ok_res.expected_length().ok().flatten().unwrap_or(0);
                    let final_url = ok_res.url().into_owned();
                    let redirected = ok_res.redirected();
                    if let Ok(mut guard) = state.lock() {
                        guard.http_logger.record(HttpEvent::Response {
                            id: request_id,
                            url: final_url,
                            status,
                            bytes,
                            duration_ms,
                            redirected,
                        });
                    }
                    let wrapped: Box<dyn SuccessResponse> = Box::new(LoggingSuccessResponse {
                        inner: ok_res,
                        request_id,
                        state,
                    });
                    Ok(wrapped)
                }
                Err(err) => {
                    let err_msg = format!("{}", err.error);
                    let final_url = if err.url.is_empty() {
                        req_url
                    } else {
                        err.url.clone()
                    };
                    if let Ok(mut guard) = state.lock() {
                        guard.http_logger.record(HttpEvent::Error {
                            id: request_id,
                            url: final_url,
                            duration_ms,
                            error: err_msg,
                        });
                    }
                    Err(err)
                }
            }
        })
    }

    fn resolve_url(&self, url: &str) -> Result<Url, ParseError> {
        self.inner.borrow().resolve_url(url)
    }

    fn spawn_future(&mut self, future: OwnedFuture<(), LoaderError>) {
        self.inner.borrow_mut().spawn_future(future);
    }

    fn pre_process_url(&self, url: Url) -> Url {
        if url.scheme() == "http"
            && matches!(url.host_str(), Some("localhost" | "127.0.0.1" | "::1" | "[::1]"))
        {
            return url;
        }
        self.inner.borrow().pre_process_url(url)
    }

    fn connect_socket(
        &mut self,
        host: String,
        port: u16,
        timeout: Duration,
        handle: SocketHandle,
        receiver: async_channel::Receiver<Vec<u8>>,
        sender: async_channel::Sender<SocketAction>,
    ) {
        self.inner
            .borrow_mut()
            .connect_socket(host, port, timeout, handle, receiver, sender);
    }
}

