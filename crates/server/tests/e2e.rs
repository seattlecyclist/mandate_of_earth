//! End-to-end against a running `moe-server` (start it with `e2e/run.sh`):
//! a player signs in by email, connects an agent the way Claude's connector
//! does (dynamic registration, PKCE, consent, token), then the agent plays a
//! full live match over Streamable HTTP `/mcp` against three house seats.
//! Skipped unless `MOE_E2E_SITE` and `MOE_E2E_MAIL_FILE` are set.

use std::time::{Duration, Instant};

use base64::engine::general_purpose::URL_SAFE_NO_PAD as B64;
use base64::Engine;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use ureq::Agent;

struct Http {
    agent: Agent,
    site: String,
}

impl Http {
    fn send(
        &self,
        method: &str,
        path: &str,
        headers: &[(&str, &str)],
        body: &str,
    ) -> (u16, ureq::http::HeaderMap, String) {
        let mut req = ureq::http::Request::builder()
            .method(method)
            .uri(format!("{}{path}", self.site));
        for (k, v) in headers {
            req = req.header(*k, *v);
        }
        let mut r = self.agent.run(req.body(body.to_owned()).unwrap()).unwrap();
        let text = r.body_mut().read_to_string().unwrap_or_default();
        (r.status().as_u16(), r.headers().clone(), text)
    }

    fn json(
        &self,
        path: &str,
        cookie: Option<&str>,
        body: Value,
    ) -> (u16, ureq::http::HeaderMap, Value) {
        let origin = self.site.clone();
        let mut h = vec![
            ("content-type", "application/json"),
            ("origin", origin.as_str()),
        ];
        let c;
        if let Some(v) = cookie {
            c = format!("__Host-mandate_session={v}");
            h.push(("cookie", &c));
        }
        let (s, hd, t) = self.send("POST", path, &h, &body.to_string());
        (s, hd, serde_json::from_str(&t).unwrap_or(Value::String(t)))
    }
}

fn param(url: &str, key: &str) -> String {
    let q = url.split_once('?').map_or("", |(_, q)| q);
    q.split('&')
        .find_map(|kv| kv.strip_prefix(&format!("{key}=")))
        .map(|v| {
            v.replace("%2B", "+")
                .replace("%2F", "/")
                .replace("%3D", "=")
        })
        .unwrap_or_else(|| panic!("{key} missing in {url}"))
}

/// Sign in by email and return the session cookie value.
fn sign_in(h: &Http, mail_file: &str) -> String {
    let email = "e2e-player@example.com";
    let (s, _, _) = h.json("/v1/auth/request", None, json!({ "email": email }));
    assert_eq!(s, 202, "sign-in request");
    let mail = std::fs::read_to_string(mail_file).expect("dev mail file");
    let token = mail
        .lines()
        .rev()
        .find_map(|l| l.strip_prefix(&format!("{email} ")))
        .unwrap();
    let (s, hd, body) = h.json("/v1/auth/verify", None, json!({ "token": token }));
    assert_eq!(s, 200, "verify: {body}");
    println!("1. signed in by email as {}", body["player"]);
    let set = hd.get("set-cookie").unwrap().to_str().unwrap();
    set.split(';')
        .next()
        .unwrap()
        .split_once('=')
        .unwrap()
        .1
        .to_owned()
}

/// The connector's OAuth dance; returns an access token for `/mcp`.
fn connect(h: &Http, session: &str) -> String {
    let (_, _, meta) = h.send("GET", "/.well-known/oauth-protected-resource", &[], "");
    let meta: Value = serde_json::from_str(&meta).unwrap();
    println!(
        "2. /mcp names its authorization server: {}",
        meta["authorization_servers"][0]
    );
    let cb = "http://127.0.0.1:8123/callback";
    let (s, _, reg) = h.json(
        "/oauth/register",
        None,
        json!({"client_name": "E2E agent", "redirect_uris": [cb]}),
    );
    assert_eq!(s, 201, "register: {reg}");
    let client = reg["client_id"].as_str().unwrap().to_owned();
    let verifier = B64.encode([7u8; 32]);
    let challenge = B64.encode(Sha256::digest(verifier.as_bytes()));
    let q = format!(
        "/oauth/authorize?response_type=code&client_id={client}&redirect_uri={cb}&code_challenge={challenge}&code_challenge_method=S256&scope=play&state=xyz"
    );
    let (s, hd, _) = h.send("GET", &q, &[], "");
    assert_eq!(s, 302, "authorize");
    let consent_page = hd.get("location").unwrap().to_str().unwrap().to_owned();
    let request = param(&consent_page, "request");
    let (s, _, info) = h.send(
        "GET",
        &format!("/v1/oauth/request?request={request}"),
        &[("cookie", &format!("__Host-mandate_session={session}"))],
        "",
    );
    assert_eq!(s, 200, "consent info: {info}");
    println!("3. consent page shows: {info}");
    let (s, _, back) = h.json(
        "/v1/oauth/consent",
        Some(session),
        json!({"request": request, "approve": true}),
    );
    assert_eq!(s, 200, "consent: {back}");
    let code = param(back["redirect"].as_str().unwrap(), "code");
    let form = format!("grant_type=authorization_code&code={code}&redirect_uri={cb}&client_id={client}&code_verifier={verifier}");
    let (s, _, tok) = h.send(
        "POST",
        "/oauth/token",
        &[("content-type", "application/x-www-form-urlencoded")],
        &form,
    );
    assert_eq!(s, 200, "token: {tok}");
    let tok: Value = serde_json::from_str(&tok).unwrap();
    println!(
        "4. token issued: {} for {}s, scope {}",
        tok["token_type"], tok["expires_in"], tok["scope"]
    );
    tok["access_token"].as_str().unwrap().to_owned()
}

struct Mcp<'a> {
    h: &'a Http,
    bearer: String,
    session: String,
    next: u64,
}

impl Mcp<'_> {
    fn rpc(&mut self, method: &str, params: Value) -> Value {
        self.next += 1;
        let body = json!({"jsonrpc": "2.0", "id": self.next, "method": method, "params": params});
        let (s, hd, text) = self.post(&body);
        assert_eq!(s, 200, "{method}: {text}");
        if let Some(id) = hd.get("mcp-session-id") {
            self.session = id.to_str().unwrap().to_owned();
        }
        let msg = text
            .lines()
            .filter_map(|l| l.strip_prefix("data:"))
            .chain(std::iter::once(text.as_str()))
            .filter_map(|d| serde_json::from_str::<Value>(d.trim()).ok())
            .find(|v| v["id"] == self.next)
            .unwrap_or_else(|| panic!("no reply to {method}: {text}"));
        assert!(msg["error"].is_null(), "{method}: {msg}");
        msg["result"].clone()
    }

    fn post(&self, body: &Value) -> (u16, ureq::http::HeaderMap, String) {
        let mut h = vec![
            ("content-type", "application/json"),
            ("accept", "application/json, text/event-stream"),
            ("authorization", self.bearer.as_str()),
        ];
        if !self.session.is_empty() {
            h.push(("mcp-session-id", self.session.as_str()));
        }
        self.h.send("POST", "/mcp", &h, &body.to_string())
    }

    fn tool(&mut self, name: &str, args: Value) -> (bool, Value) {
        let r = self.rpc("tools/call", json!({"name": name, "arguments": args}));
        let text = r["content"][0]["text"].as_str().unwrap_or_default();
        (
            r["isError"] == true,
            serde_json::from_str(text).unwrap_or(json!(text)),
        )
    }
}

#[test]
fn a_player_connects_an_agent_and_plays_a_full_match() {
    let (Ok(site), Ok(mail)) = (
        std::env::var("MOE_E2E_SITE"),
        std::env::var("MOE_E2E_MAIL_FILE"),
    ) else {
        eprintln!("skipped: run crates/server/e2e/run.sh");
        return;
    };
    let agent: Agent = Agent::config_builder()
        .max_redirects(0)
        .http_status_as_error(false)
        .build()
        .into();
    let h = Http { agent, site };
    let (s, _, _) = h.send(
        "POST",
        "/mcp",
        &[("content-type", "application/json")],
        "{}",
    );
    assert_eq!(s, 401, "/mcp must refuse a caller without a token");
    let session = sign_in(&h, &mail);
    let token = connect(&h, &session);
    let mut mcp = Mcp {
        h: &h,
        bearer: format!("Bearer {token}"),
        session: String::new(),
        next: 0,
    };
    let init = mcp.rpc("initialize", json!({"protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": {"name": "e2e", "version": "1"}}));
    println!(
        "5. MCP connected: {} {}",
        init["serverInfo"]["name"], init["protocolVersion"]
    );
    let _ = mcp.post(&json!({"jsonrpc": "2.0", "method": "notifications/initialized"}));
    let (_, rooms) = mcp.tool("list_countries", json!({}));
    println!("6. rooms: {}", rooms["rooms"]);
    let charter = json!({"brief": "Hold the Gulf coast and win by trade.", "pledges": ["keep_every_pact"], "risk": 3, "victory": "prosperity"});
    let (err, t) = mcp.tool(
        "join_room",
        json!({"country": "us", "civilization": "Gulf League", "charter": charter}),
    );
    assert!(!err, "join_room: {t}");
    let id = t["ticket"]["match_id"].as_str().unwrap().to_owned();
    println!("7. joined {id} as {}", t["ticket"]["seat"]);

    let deadline = Instant::now() + Duration::from_secs(600);
    let (mut proposed, mut responded) = (0, 0);
    let replay = loop {
        assert!(Instant::now() < deadline, "match did not end in time");
        let (err, r) = mcp.tool("get_replay", json!({"match_id": id}));
        if !err {
            break r;
        }
        let (_, m) = mcp.tool("get_moment", json!({"match_id": id}));
        if m["open"] == false || m["kind"].is_null() {
            std::thread::sleep(Duration::from_millis(100));
            continue;
        }
        let (err, a) = if m["kind"] == "Respond" {
            responded += 1;
            mcp.tool("answer_offers", json!({"match_id": id, "answers": []}))
        } else {
            proposed += 1;
            let policy = json!({"weights": {"invest": 0.5, "link": 0.3, "care": 0.2}});
            mcp.tool(
                "submit_moment",
                json!({"match_id": id, "policy": policy, "statement": "The Gulf League builds."}),
            )
        };
        assert!(!err, "answer: {a}");
    };
    println!("8. match ended; our agent answered {proposed} moments and {responded} offer rounds");
    let summary = serde_json::to_string(&replay).unwrap();
    assert!(summary.len() > 100, "replay: {summary}");
    println!("9. replay from get_replay: {} bytes", summary.len());
}
