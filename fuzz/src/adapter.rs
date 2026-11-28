//! Map adapter input: an edition folder from a usaciv-family port, which is
//! third-party data. Starts from the `tiny` fixture and replaces one file (or
//! the port entry) with the fuzz bytes, so the fuzzer reaches deep code
//! instead of failing on the first missing file.

use std::cell::OnceCell;
use std::path::PathBuf;

use mandate_adapter::{load_edition, Options, Port};

use crate::MAX_INPUT;

macro_rules! fixture {
    ($f:literal) => {
        (
            $f,
            include_bytes!(concat!("../../data/fixtures/tiny/", $f)) as &[u8],
        )
    };
}

const FILES: [(&str, &[u8]); 6] = [
    fixture!("world.json"),
    fixture!("states.json"),
    fixture!("nation.json"),
    fixture!("cities.json"),
    fixture!("sources.json"),
    fixture!("mandate.json"),
];

const TINY_PORT: &str = r#"{"id":"tiny","name":"Tinyland","countries":["TY"],"license":"MIT","repo":"example/tinyland","author":"fixture"}"#;

thread_local! {
    // One scratch folder per thread, so parallel tests and fuzz workers don't collide.
    static DIR: OnceCell<PathBuf> = const { OnceCell::new() };
}

fn scratch() -> PathBuf {
    DIR.with(|d| {
        d.get_or_init(|| {
            let p = std::env::temp_dir().join(format!(
                "mandate-fuzz-adapter-{}-{:?}",
                std::process::id(),
                std::thread::current().id()
            ));
            std::fs::create_dir_all(&p).expect("temp dir");
            p
        })
        .clone()
    })
}

/// First byte: which file to replace (or the port entry) and whether
/// unlicensed ports are allowed. The rest: that file's contents.
pub fn adapter_edition(data: &[u8]) {
    let Some((&head, body)) = data.split_first() else {
        return;
    };
    if body.len() > MAX_INPUT {
        return;
    }
    let pick = usize::from(head & 0x7f) % (FILES.len() + 1);
    let dir = scratch();
    for (i, (name, bytes)) in FILES.iter().enumerate() {
        let contents = if i == pick { body } else { bytes };
        std::fs::write(dir.join(name), contents).expect("write scratch file");
    }
    let port_json = if pick == FILES.len() {
        body
    } else {
        TINY_PORT.as_bytes()
    };
    let Ok(port) = serde_json::from_slice::<Port>(port_json) else {
        return;
    };
    let opts = Options {
        allow_unlicensed: head & 0x80 != 0,
        ..Options::default()
    };
    let _ = load_edition(&dir, &port, &opts);
}
