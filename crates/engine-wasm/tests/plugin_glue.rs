//! The EarthCiv extension vendors the engine loader so it is self-contained when copied upstream.
//! The two copies must stay identical.

#[test]
fn the_extensions_loader_is_the_crates_loader() {
    let root = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let a = std::fs::read(root.join("js/mandate-engine.js")).unwrap();
    let b = std::fs::read(root.join("../../web/earthciv-plugin/mandate-engine.js")).unwrap();
    assert!(
        a == b,
        "copy crates/engine-wasm/js/mandate-engine.js to web/earthciv-plugin/"
    );
}
