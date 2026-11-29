//! Writes a replay seed for the `engine_session` corpus: a full match log on the fuzz map.
//! `cargo run -p mandate-fuzz --example gen_replay_seed > fuzz/corpus/engine_session/replay.txt`
use mandate_engine_wasm::api::Session;
fn main() {
    let map = serde_json::to_string(&mandate_engine::testmap::grid(6, 5, 7)).unwrap();
    let mut s = Session::default();
    s.call("load_map", &map);
    s.call("new_match", r#"{"seed":1,"blocs":4}"#);
    s.call("run_to_end", "");
    let log: serde_json::Value = serde_json::from_str(&s.call("log", "")).unwrap();
    println!("replay\t{}", log["ok"]);
}
