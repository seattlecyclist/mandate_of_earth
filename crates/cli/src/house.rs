//! `moe house status|kill`: operator client for the house proxy's internal control routes.
//! Run on the server over SSH. The bearer token comes from a file (mode 0600) or, where a file
//! cannot be mounted (Kamal), the `MOE_OPERATOR_TOKEN` environment variable. Never an argument.

use crate::Res;
use std::time::Duration;

/// Where to reach the proxy and how to authenticate.
pub struct Target {
    /// Base URL, such as `http://127.0.0.1:7390`.
    pub url: String,
    /// Path of the operator token file; when absent the token comes from `MOE_OPERATOR_TOKEN`.
    pub token_file: Option<String>,
}

fn token(file: Option<&str>) -> Res<String> {
    let Some(path) = file else {
        return match std::env::var("MOE_OPERATOR_TOKEN") {
            Ok(t) if !t.trim().is_empty() => Ok(t.trim().to_string()),
            _ => Err("no token: set MOE_OPERATOR_TOKEN or pass --token-file".into()),
        };
    };
    let t = std::fs::read_to_string(path).map_err(|e| format!("read token file {path}: {e}"))?;
    let t = t.trim();
    if t.is_empty() {
        return Err(format!("token file {path} is empty"));
    }
    Ok(t.to_string())
}

fn call(t: &Target, post: Option<&str>) -> Res<serde_json::Value> {
    let tok = token(t.token_file.as_deref())?;
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_secs(10)))
        .http_status_as_error(false)
        .build()
        .into();
    let auth = format!("Bearer {tok}");
    let mut resp = match post {
        None => agent
            .get(&format!("{}/operator/status", t.url))
            .header("authorization", &auth)
            .call(),
        Some(body) => agent
            .post(&format!("{}/operator/kill", t.url))
            .header("authorization", &auth)
            .header("content-type", "application/json")
            .send(body),
    }
    // Transport errors can echo the request; say only that it failed.
    .map_err(|_| format!("could not reach the house proxy at {}", t.url))?;
    let status = resp.status().as_u16();
    let text = resp
        .body_mut()
        .read_to_string()
        .map_err(|_| "could not read reply".to_string())?;
    let v: serde_json::Value =
        serde_json::from_str(&text).map_err(|_| format!("http {status}: not JSON"))?;
    if status != 200 {
        return Err(format!(
            "http {status}: {}",
            v["error"].as_str().unwrap_or("error")
        ));
    }
    Ok(v)
}

fn show(v: &serde_json::Value) -> String {
    let mut o = format!(
        "kill_switch: {}\nfund_remaining_micros: {}\nday_spend_micros: {}\n",
        v["kill_switch"], v["fund_remaining_micros"], v["day_spend_micros"]
    );
    for b in v["buckets"].as_array().into_iter().flatten() {
        o += &format!(
            "bucket {}: spent_micros {}\n",
            b["name"].as_str().unwrap_or("?"),
            b["spent_micros"]
        );
    }
    o
}

/// `status`: the kill switch, what is left in the fund and spend so far.
pub fn status(t: &Target) -> Res<String> {
    call(t, None).map(|v| show(&v))
}

/// `kill on|off`: set the kill switch; returns the new status.
pub fn kill(t: &Target, on: bool) -> Res<String> {
    call(t, Some(&format!("{{\"on\":{on}}}"))).map(|v| show(&v))
}
