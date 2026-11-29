//! Local dev server with in-memory keys and store (never for production):
//! `cargo run -p mandate-pii-vault --example serve_local` then call it with curl.

use mandate_pii_vault::{server, LocalKeyService, MemoryStore, Vault};

fn main() {
    let callers = server::Callers::parse(&format!(
        "api:{}\nsocial:{}",
        "a".repeat(32),
        "s".repeat(32)
    ))
    .unwrap();
    let vault = Vault::new(
        LocalKeyService::ephemeral().unwrap(),
        MemoryStore::default(),
    );
    eprintln!("dev pii-vault on 127.0.0.1:18080 (api token = 32 x 'a', social = 32 x 's')");
    server::serve("127.0.0.1:18080", &vault, &callers, None).unwrap();
}
