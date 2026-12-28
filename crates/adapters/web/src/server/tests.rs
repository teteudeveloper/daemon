use std::sync::Mutex;

use axum::http::Request as HttpRequest;
use tower::ServiceExt;

use super::*;
use crate::access::tests::access;

const HERE: &str = "127.0.0.1:5000";
const NEAR: &str = "192.168.0.20:5000";

#[derive(Debug)]
struct Memo(Mutex<Values>);

impl Preferences for Memo {
    fn current(&self) -> Result<Values, String> {
        Ok(self.0.lock().unwrap().clone())
    }

    fn change(&self, values: &Values) -> Result<(), String> {
        if values.contains_key("forbidden") {
            return Err("não pode".to_owned());
        }
        self.0.lock().unwrap().extend(values.clone());
        Ok(())
    }

    fn apply(&self) {}
}

struct Site {
    router: Router,
    access: Access,
    requests: mpsc::Receiver<RemoteRequest>,
    _controls: mpsc::Receiver<ControlRequest>,
    _status: watch::Sender<Status>,
}

impl Site {
    fn new(test: &str) -> Self {
        let access = access(test);
        let (requests, received) = mpsc::channel(1);
        let (controls, controlled) = mpsc::channel(1);
        let (sender, status) = watch::channel(Status::default());
        let router = router(Remote {
            access: access.clone(),
            name: "Daemon".to_owned(),
            requests,
            controls,
            status,
            preferences: Arc::new(Memo(Mutex::default())),
        });
        Self {
            router,
            access,
            requests: received,
            _controls: controlled,
            _status: sender,
        }
    }

    async fn send(&self, from: &str, mut request: HttpRequest<Body>) -> Response {
        let peer: SocketAddr = from.parse().unwrap();
        request.extensions_mut().insert(ConnectInfo(peer));
        self.router.clone().oneshot(request).await.unwrap()
    }

    fn key(&self) -> String {
        let code = self.access.invite().unwrap();
        self.access.pair(&code, "teste").unwrap()
    }
}

fn request(method: &str, path: &str, key: &str, body: &str) -> HttpRequest<Body> {
    HttpRequest::builder()
        .method(method)
        .uri(path)
        .header(header::HOST, "192.168.0.11:8443")
        .header(header::CONTENT_TYPE, "text/plain")
        .header(header::COOKIE, format!("a=b; {COOKIE}={key}"))
        .header(OWN_HEADER, "1")
        .body(Body::from(body.to_owned()))
        .unwrap()
}

#[tokio::test]
async fn only_paired_devices_are_answered() {
    let site = Site::new("unpaired");
    for (method, path) in [
        ("GET", "/api/status"),
        ("POST", "/api/ask"),
        ("POST", "/api/stop"),
    ] {
        let response = site.send(NEAR, request(method, path, "errada", "oi")).await;
        assert_eq!(response.status(), StatusCode::UNAUTHORIZED, "{path}");
    }
    let page = site.send(NEAR, request("GET", "/", "", "")).await;
    assert_eq!(page.status(), StatusCode::OK);
    assert!(page.headers().contains_key(header::CONTENT_SECURITY_POLICY));

    let key = site.key();
    let status = site
        .send(NEAR, request("GET", "/api/status", &key, ""))
        .await;
    assert_eq!(status.status(), StatusCode::OK);
    site.access.forget_all().unwrap();
    let status = site
        .send(NEAR, request("GET", "/api/status", &key, ""))
        .await;
    assert_eq!(status.status(), StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn other_networks_and_sites_are_refused() {
    let site = Site::new("outside");
    let key = site.key();
    let far = site
        .send("8.8.8.8:5000", request("GET", "/", &key, ""))
        .await;
    assert_eq!(far.status(), StatusCode::FORBIDDEN);

    let mut rebound = request("GET", "/api/status", &key, "");
    rebound
        .headers_mut()
        .insert(header::HOST, HeaderValue::from_static("evil.example"));
    assert_eq!(
        site.send(NEAR, rebound).await.status(),
        StatusCode::FORBIDDEN
    );

    let mut forged = request("POST", "/api/ask", &key, "desliga o computador");
    forged.headers_mut().remove(OWN_HEADER);
    assert_eq!(
        site.send(NEAR, forged).await.status(),
        StatusCode::FORBIDDEN
    );
    std::fs::remove_dir_all(site.access.directory()).unwrap();
}

#[tokio::test]
async fn an_answer_comes_in_pieces() {
    let mut site = Site::new("answer");
    let key = site.key();
    let response = site
        .send(NEAR, request("POST", "/api/ask", &key, " que horas são "))
        .await;
    let RemoteRequest { input, reply, .. } = site.requests.recv().await.unwrap();
    assert!(matches!(input, RemoteInput::Text(text) if text == "que horas são"));
    for event in [
        RemoteEvent::Say("São duas.".to_owned()),
        RemoteEvent::Audio(AudioClip::new(vec![0.0, 1.0], 24_000).unwrap()),
        RemoteEvent::Done {
            confirm_seconds: None,
        },
    ] {
        reply.send(event).await.unwrap();
    }
    drop(reply);
    let body = axum::body::to_bytes(response.into_body(), 10_000)
        .await
        .unwrap();
    let lines: Vec<Value> = std::str::from_utf8(&body)
        .unwrap()
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect();
    assert_eq!(lines[0]["text"], "São duas.");
    assert_eq!(lines[1]["samples"], "AAD/fw==");
    assert_eq!(lines[2]["type"], "done");

    let empty = site
        .send(NEAR, request("POST", "/api/ask", &key, "  "))
        .await;
    assert_eq!(empty.status(), StatusCode::BAD_REQUEST);
    std::fs::remove_dir_all(site.access.directory()).unwrap();
}

#[tokio::test]
async fn the_key_stays_out_of_reach_of_scripts() {
    let site = Site::new("cookie");
    let code = site.access.invite().unwrap();
    let mut pairing = request(
        "POST",
        "/api/pair",
        "",
        &json!({ "code": code }).to_string(),
    );
    pairing.headers_mut().insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("application/json"),
    );
    let response = site.send(NEAR, pairing).await;
    assert_eq!(response.status(), StatusCode::OK);
    let cookie = response.headers()[header::SET_COOKIE].to_str().unwrap();
    for needed in ["HttpOnly", "Secure", "SameSite=Strict"] {
        assert!(cookie.contains(needed), "{cookie}");
    }
    std::fs::remove_dir_all(site.access.directory()).unwrap();
}

#[tokio::test]
async fn settings_are_read_and_changed_only_on_the_computer() {
    let site = Site::new("settings");
    let key = site.key();
    let change = |key: &str, body: &str| {
        let mut request = request("POST", "/api/settings", key, body);
        let kind = HeaderValue::from_static("application/json");
        request.headers_mut().insert(header::CONTENT_TYPE, kind);
        request
    };
    let answer = site.send(NEAR, change(&key, r#"{"a": 1}"#)).await;
    assert_eq!(answer.status(), StatusCode::FORBIDDEN);
    let answer = site.send(HERE, change(&key, r#"{"a": 1}"#)).await;
    assert_eq!(answer.status(), StatusCode::OK);
    let answer = site.send(HERE, change(&key, r#"{"forbidden": 1}"#)).await;
    assert_eq!(answer.status(), StatusCode::BAD_REQUEST);
    let answer = site.send(HERE, change("other", r#"{"a": 2}"#)).await;
    assert_eq!(answer.status(), StatusCode::UNAUTHORIZED);
    let answer = site
        .send(HERE, request("GET", "/api/settings", &key, ""))
        .await;
    let body = axum::body::to_bytes(answer.into_body(), 1_000)
        .await
        .unwrap();
    assert_eq!(body, r#"{"a":1}"#);
}
