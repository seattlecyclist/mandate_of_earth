//! The operator client against a stand-in proxy on a local port.
use mandate_cli::cmd::{self, Args};
use std::io::{Read, Write};
use std::net::TcpListener;

fn args(s: &[&str]) -> Args {
    Args::parse(&s.iter().map(|x| x.to_string()).collect::<Vec<_>>()).unwrap()
}

/// Serve `n` requests: 401 unless the bearer token is right, else the status JSON.
fn fake(n: usize) -> (String, std::thread::JoinHandle<Vec<String>>) {
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}", l.local_addr().unwrap());
    let h = std::thread::spawn(move || {
        let mut seen = vec![];
        for _ in 0..n {
            let (mut s, _) = l.accept().unwrap();
            s.set_read_timeout(Some(std::time::Duration::from_millis(150)))
                .unwrap();
            let mut req = String::new();
            let mut buf = [0u8; 4096];
            while let Ok(got) = s.read(&mut buf) {
                if got == 0 {
                    break;
                }
                req += &String::from_utf8_lossy(&buf[..got]);
            }
            let (code, body) = if req.to_lowercase().contains("authorization: bearer s3cret") {
                let on = req.contains("\"on\":true");
                (200, format!("{{\"kill_switch\":{on},\"fund_remaining_micros\":99,\"day_spend_micros\":1,\"buckets\":[{{\"name\":\"house\",\"spent_micros\":1}}]}}"))
            } else {
                (401, "{\"error\":\"unauthorized\"}".to_string())
            };
            let _ = write!(s, "HTTP/1.1 {code} X\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}", body.len());
            seen.push(req.lines().next().unwrap_or("").to_string());
        }
        seen
    });
    (url, h)
}

#[test]
fn status_and_kill_use_the_token_and_never_print_it() {
    let dir = std::env::temp_dir().join("moe-house-test");
    std::fs::create_dir_all(&dir).unwrap();
    let good = dir.join("good");
    let bad = dir.join("bad");
    std::fs::write(&good, "s3cret\n").unwrap();
    std::fs::write(&bad, "wrong").unwrap();
    let (url, h) = fake(4);
    let (g, b) = (good.to_str().unwrap(), bad.to_str().unwrap());
    let s = cmd::house(&args(&["status", "--url", &url, "--token-file", g])).unwrap();
    assert!(
        s.contains("fund_remaining_micros: 99") && s.contains("bucket house"),
        "{s}"
    );
    let k = cmd::house(&args(&["kill", "on", "--url", &url, "--token-file", g])).unwrap();
    assert!(k.contains("kill_switch: true"), "{k}");
    let e = cmd::house(&args(&["status", "--url", &url, "--token-file", b])).unwrap_err();
    assert!(e.contains("401") && !e.contains("wrong"), "{e}");
    cmd::house(&args(&["kill", "off", "--url", &url, "--token-file", g])).unwrap();
    let seen = h.join().unwrap();
    assert!(
        seen[0].starts_with("GET /operator/status") && seen[1].starts_with("POST /operator/kill")
    );
}

#[test]
fn token_from_the_environment_when_no_file_is_given() {
    let (url, h) = fake(2);
    std::env::set_var("MOE_OPERATOR_TOKEN", "s3cret");
    let ok = cmd::house(&args(&["status", "--url", &url])).unwrap();
    assert!(ok.contains("99") && !ok.contains("s3cret"));
    std::env::set_var("MOE_OPERATOR_TOKEN", "wrong");
    assert!(cmd::house(&args(&["status", "--url", &url])).is_err());
    std::env::remove_var("MOE_OPERATOR_TOKEN");
    assert!(cmd::house(&args(&["status", "--url", &url]))
        .unwrap_err()
        .contains("no token"));
    h.join().unwrap();
}

#[test]
fn bad_usage_and_missing_token_are_messages() {
    assert!(cmd::house(&args(&["status", "--token-file", "/nonexistent"])).is_err());
    assert!(cmd::house(&args(&["explode", "--token-file", "/nonexistent"])).is_err());
}
