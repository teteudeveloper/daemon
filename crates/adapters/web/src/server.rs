use std::{
    convert::Infallible,
    io,
    net::{Ipv4Addr, SocketAddr},
    sync::Arc,
    time::Duration,
};

use axum::{
    Json, Router,
    body::{Body, Bytes},
    extract::{ConnectInfo, DefaultBodyLimit, Request, State},
    http::{HeaderMap, HeaderValue, StatusCode, header},
    middleware::{self, Next},
    response::{IntoResponse, Response},
    routing::{get, post},
};
use axum_server::tls_rustls::RustlsConfig;
use base64::{Engine, prelude::BASE64_STANDARD};
use daemon_domain::audio::AudioClip;
use daemon_ipc::{ControlCommand, Status};
use futures_util::stream;
use serde::Deserialize;
use serde_json::{Value, json};
use tokio::sync::{mpsc, oneshot, watch};
use tracing::{info, warn};

use crate::{
    Access, ControlRequest, RemoteEvent, RemoteInput, RemoteRequest, address,
    certificate::Certificates,
};

const COOKIE: &str = "daemon_key";
/// Half a year.
const COOKIE_LASTS: u64 = 180 * 24 * 60 * 60;
const SAMPLE_RATE: u32 = 16_000;
/// Two minutes of speech, at two bytes for each sample.
const MAX_SPEECH: usize = SAMPLE_RATE as usize * 2 * 120;
const MAX_TEXT: usize = 2_000;
/// Pieces of an answer waiting for a slow network.
const PIECES: usize = 64;
/// For the assistant to finish what it is doing for someone else.
const BUSY: Duration = Duration::from_secs(20);
/// Sent by the page. Other sites cannot send it without permission.
const OWN_HEADER: &str = "x-daemon";
/// Marks what completes a request that was still being thought about.
const CONTINUES: &str = "x-continues";
/// The computer may change networks, or only get one after starting.
const ADDRESS_CHECK: Duration = Duration::from_secs(30);

/// What the server needs from the service.
#[derive(Debug, Clone)]
pub struct Remote {
    pub access: Access,
    pub name: String,
    pub requests: mpsc::Sender<RemoteRequest>,
    pub controls: mpsc::Sender<ControlRequest>,
    pub status: watch::Receiver<Status>,
}

#[derive(Debug)]
struct Context {
    remote: Remote,
    host_name: String,
}

type Shared = State<Arc<Context>>;

/// Ready to receive connections.
#[derive(Debug)]
pub struct Server {
    listener: std::net::TcpListener,
    tls: RustlsConfig,
    certificates: Certificates,
    address: Option<Ipv4Addr>,
    router: Router,
}

pub fn bind(remote: Remote, port: u16) -> io::Result<Server> {
    let certificates = Certificates::new(remote.access.directory());
    let current = address::of_this_computer();
    let tls = certificates.server(current)?;
    let address = SocketAddr::from((Ipv4Addr::UNSPECIFIED, port));
    let listener = std::net::TcpListener::bind(address)?;
    listener.set_nonblocking(true)?;
    info!(port, "other devices can connect");
    Ok(Server {
        listener,
        tls: RustlsConfig::from_config(Arc::new(tls)),
        router: router(remote),
        certificates,
        address: current,
    })
}

impl Server {
    pub async fn run(self) -> io::Result<()> {
        tokio::spawn(follow_address(
            self.tls.clone(),
            self.certificates,
            self.address,
        ));
        let service = self
            .router
            .into_make_service_with_connect_info::<SocketAddr>();
        axum_server::from_tcp_rustls(self.listener, self.tls)?
            .serve(service)
            .await
    }
}

/// Keeps the certificate valid for the address of the moment.
async fn follow_address(
    tls: RustlsConfig,
    certificates: Certificates,
    mut known: Option<Ipv4Addr>,
) {
    loop {
        tokio::time::sleep(ADDRESS_CHECK).await;
        let current = address::of_this_computer();
        if current.is_none() || current == known {
            continue;
        }
        match certificates.server(current) {
            Ok(config) => {
                info!("the address of this computer changed");
                tls.reload_from_config(Arc::new(config));
                known = current;
            }
            Err(error) => warn!(%error, "could not follow the new address"),
        }
    }
}

fn router(remote: Remote) -> Router {
    let context = Arc::new(Context {
        remote,
        host_name: address::host_name(),
    });
    let paired = Router::new()
        .route("/api/status", get(status))
        .route("/api/ask", post(ask))
        .route("/api/stop", post(stop))
        .layer(middleware::from_fn_with_state(
            Arc::clone(&context),
            only_paired,
        ));
    Router::new()
        .route(
            "/",
            get(|| {
                asset(
                    "text/html; charset=utf-8",
                    include_str!("../assets/index.html"),
                )
            }),
        )
        .route(
            "/app.css",
            get(|| asset("text/css; charset=utf-8", include_str!("../assets/app.css"))),
        )
        .route(
            "/app.js",
            get(|| {
                asset(
                    "text/javascript; charset=utf-8",
                    include_str!("../assets/app.js"),
                )
            }),
        )
        .route(
            "/orb.js",
            get(|| {
                asset(
                    "text/javascript; charset=utf-8",
                    include_str!("../assets/orb.js"),
                )
            }),
        )
        .route(
            "/capture.js",
            get(|| {
                asset(
                    "text/javascript; charset=utf-8",
                    include_str!("../assets/capture.js"),
                )
            }),
        )
        .route(
            "/icon.svg",
            get(|| {
                asset(
                    "image/svg+xml",
                    include_str!("../../../../packaging/daemon.svg"),
                )
            }),
        )
        .route(
            "/manifest.json",
            get(|| {
                asset(
                    "application/manifest+json",
                    include_str!("../assets/manifest.json"),
                )
            }),
        )
        .route(
            "/audio.js",
            get(|| {
                asset(
                    "text/javascript; charset=utf-8",
                    include_str!("../assets/audio.js"),
                )
            }),
        )
        .route(
            "/sw.js",
            get(|| {
                asset(
                    "text/javascript; charset=utf-8",
                    include_str!("../assets/sw.js"),
                )
            }),
        )
        .route(
            "/icon.png",
            get(|| async {
                (
                    [(header::CONTENT_TYPE, "image/png")],
                    include_bytes!("../assets/icon.png"),
                )
            }),
        )
        .route("/daemon.crt", get(authority))
        .route("/api/pair", post(pair).layer(DefaultBodyLimit::max(1_000)))
        .merge(paired)
        .layer(DefaultBodyLimit::max(MAX_SPEECH))
        .layer(middleware::from_fn_with_state(
            Arc::clone(&context),
            only_local,
        ))
        .with_state(context)
}

/// Public by nature: it is what a device needs to recognize this computer.
async fn authority(State(context): Shared) -> Response {
    match Certificates::new(context.remote.access.directory()).authority() {
        Ok(certificate) => (
            [
                (header::CONTENT_TYPE, "application/x-x509-ca-cert"),
                (
                    header::CONTENT_DISPOSITION,
                    "attachment; filename=\"daemon.crt\"",
                ),
            ],
            certificate.to_vec(),
        )
            .into_response(),
        Err(error) => {
            warn!(%error, "could not read the certificate");
            StatusCode::INTERNAL_SERVER_ERROR.into_response()
        }
    }
}

async fn asset(kind: &'static str, text: &'static str) -> impl IntoResponse {
    ([(header::CONTENT_TYPE, kind)], text)
}

fn refuse(status: StatusCode, reason: &str) -> Response {
    (status, Json(json!({ "error": reason }))).into_response()
}

/// Whatever comes from outside the network, or was made by another site, does
/// not even get to know what is here.
async fn only_local(State(context): Shared, request: Request, next: Next) -> Response {
    let is_near = request
        .extensions()
        .get::<ConnectInfo<SocketAddr>>()
        .is_some_and(|ConnectInfo(peer)| address::is_local(peer.ip()));
    let headers = request.headers();
    let is_ours = headers
        .get(header::HOST)
        .and_then(|host| host.to_str().ok())
        .is_some_and(|host| address::is_ours(host, &context.host_name));
    let changes = request.method() != axum::http::Method::GET;
    if !is_near || !is_ours || (changes && !headers.contains_key(OWN_HEADER)) {
        return StatusCode::FORBIDDEN.into_response();
    }
    let mut response = next.run(request).await;
    let headers = response.headers_mut();
    for (name, value) in [
        (
            header::CONTENT_SECURITY_POLICY,
            "default-src 'none'; script-src 'self'; style-src 'self'; img-src 'self'; \
             connect-src 'self'; manifest-src 'self'; base-uri 'none'; form-action 'none'; \
             frame-ancestors 'none'",
        ),
        (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
        (header::REFERRER_POLICY, "no-referrer"),
        (header::CACHE_CONTROL, "no-store"),
    ] {
        headers.insert(name, HeaderValue::from_static(value));
    }
    response
}

fn key(headers: &HeaderMap) -> Option<&str> {
    headers
        .get_all(header::COOKIE)
        .iter()
        .filter_map(|cookies| cookies.to_str().ok())
        .flat_map(|cookies| cookies.split(';'))
        .find_map(|cookie| cookie.trim().strip_prefix(COOKIE)?.strip_prefix('='))
}

async fn only_paired(State(context): Shared, request: Request, next: Next) -> Response {
    match key(request.headers()) {
        Some(key) if context.remote.access.allows(key) => next.run(request).await,
        _ => refuse(StatusCode::UNAUTHORIZED, "este aparelho não está conectado"),
    }
}

fn cookie(key: &str, lasts: u64) -> String {
    format!("{COOKIE}={key}; Path=/; Max-Age={lasts}; HttpOnly; Secure; SameSite=Strict")
}

#[derive(Deserialize)]
struct Pairing {
    code: String,
    #[serde(default)]
    name: String,
}

async fn pair(State(context): Shared, Json(pairing): Json<Pairing>) -> Response {
    match context.remote.access.pair(&pairing.code, &pairing.name) {
        Ok(key) => {
            info!("a device was paired");
            announce(&pairing.name);
            let headers = [(header::SET_COOKIE, cookie(&key, COOKIE_LASTS))];
            (headers, Json(json!({}))).into_response()
        }
        Err(error) => {
            warn!("a device could not be paired");
            // Slows down whoever is guessing.
            tokio::time::sleep(Duration::from_secs(1)).await;
            refuse(StatusCode::FORBIDDEN, &error.to_string())
        }
    }
}

/// Nobody should get in without the user noticing.
fn announce(name: &str) {
    let name: String = name
        .chars()
        .filter(|c| c.is_alphanumeric() || *c == ' ')
        .take(40)
        .collect();
    let text = format!(
        "Um aparelho foi conectado: {name}. Para desconectar todos, use daemond disconnect."
    );
    let warned = tokio::process::Command::new("notify-send")
        .args(["--app-name=Daemon", "--icon=daemon", "Daemon", &text])
        .spawn();
    if let Err(error) = warned {
        warn!(%error, "could not tell the user about the new device");
    }
}

async fn status(State(context): Shared) -> Json<Value> {
    Json(json!({
        "name": context.remote.name,
    }))
}

async fn control(context: &Context, command: ControlCommand) -> Response {
    let (done, finished) = oneshot::channel();
    if context.remote.controls.send((command, done)).await.is_err() || finished.await.is_err() {
        return refuse(StatusCode::SERVICE_UNAVAILABLE, "o Daemon está encerrando");
    }
    Json(json!({})).into_response()
}

async fn stop(State(context): Shared) -> Response {
    control(&context, ControlCommand::Stop).await
}

/// Receives speech or text, and sends the answer while it is being made, one
/// piece in each line.
async fn ask(State(context): Shared, headers: HeaderMap, body: Bytes) -> Response {
    let is_text = headers
        .get(header::CONTENT_TYPE)
        .and_then(|kind| kind.to_str().ok())
        .is_some_and(|kind| kind.starts_with("text/plain"));
    let input = if is_text {
        match std::str::from_utf8(&body).map(str::trim) {
            Ok(text) if !text.is_empty() && text.len() <= MAX_TEXT => {
                RemoteInput::Text(text.to_owned())
            }
            _ => {
                return refuse(
                    StatusCode::BAD_REQUEST,
                    "o pedido está vazio ou é longo demais",
                );
            }
        }
    } else {
        match speech(&body) {
            Some(clip) => RemoteInput::Speech(clip),
            None => return refuse(StatusCode::BAD_REQUEST, "não recebi nenhum áudio"),
        }
    };
    let (reply, pieces) = mpsc::channel(PIECES);
    let request = RemoteRequest {
        input,
        continues: headers.contains_key(CONTINUES),
        reply,
    };
    match tokio::time::timeout(BUSY, context.remote.requests.send(request)).await {
        Ok(Ok(())) => {}
        _ => {
            return refuse(
                StatusCode::SERVICE_UNAVAILABLE,
                "o Daemon está ocupado, tente de novo",
            );
        }
    }
    let lines = stream::unfold(pieces, |mut pieces| async {
        let event = pieces.recv().await?;
        Some((Ok::<_, Infallible>(line(&event)), pieces))
    });
    (
        [(header::CONTENT_TYPE, "application/x-ndjson")],
        Body::from_stream(lines),
    )
        .into_response()
}

fn speech(body: &[u8]) -> Option<AudioClip> {
    let samples: Vec<f32> = body
        .as_chunks::<2>()
        .0
        .iter()
        .map(|bytes| f32::from(i16::from_le_bytes(*bytes)) / 32_768.0)
        .collect();
    if samples.is_empty() {
        return None;
    }
    AudioClip::new(samples, SAMPLE_RATE).ok()
}

fn line(event: &RemoteEvent) -> Bytes {
    let event = match event {
        RemoteEvent::Heard(text) => json!({ "type": "heard", "text": text }),
        RemoteEvent::Say(text) => json!({ "type": "say", "text": text }),
        RemoteEvent::Audio(clip) => {
            let samples: Vec<u8> = clip
                .samples()
                .iter()
                .flat_map(|sample| ((sample.clamp(-1.0, 1.0) * 32_767.0) as i16).to_le_bytes())
                .collect();
            json!({
                "type": "audio",
                "rate": clip.sample_rate(),
                "samples": BASE64_STANDARD.encode(samples),
            })
        }
        RemoteEvent::Silence => json!({ "type": "silence" }),
        RemoteEvent::Done { confirm_seconds } => {
            json!({ "type": "done", "confirm_seconds": confirm_seconds })
        }
    };
    Bytes::from(format!("{event}\n"))
}

#[cfg(test)]
mod tests;
