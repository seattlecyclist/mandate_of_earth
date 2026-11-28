//! Walkthrough of the vault for the PR demo: `cargo run -p mandate-pii-vault --example vault_demo`.

use mandate_pii_vault::{Field, LocalKeyService, MemoryStore, RecordStore, Vault};
use mandate_types::PlayerId;
use std::sync::Arc;

fn main() {
    let db = Arc::new(MemoryStore::default());
    let vault = Vault::new(LocalKeyService::ephemeral().unwrap(), db.clone());
    let (alice, bob) = (PlayerId::new("player-alice"), PlayerId::new("player-bob"));

    println!("1. Store Alice's email ' Alice@Example.com '");
    let ix = vault.set_email(&alice, " Alice@Example.com ").unwrap();
    println!("   blind index: {}", ix.to_hex());

    let row = db.get(&alice, &Field::Email).unwrap().unwrap();
    println!("2. What an attacker sees in the PII database row:");
    println!("   wrapped data key: {}…", &row.wrapped_key.0[..40]);
    let hex: String = row
        .sealed
        .iter()
        .take(24)
        .map(|b| format!("{b:02x}"))
        .collect();
    println!("   sealed email ({} bytes): {hex}…", row.sealed.len());
    println!(
        "   contains 'alice'? {}",
        row.sealed.windows(5).any(|w| w == b"alice")
    );

    println!(
        "3. Lookup by email (no decryption): {:?}",
        vault.owner_of_email("ALICE@example.com").unwrap()
    );
    println!(
        "4. Decrypt for recovery mail: {}",
        vault.email_of(&alice).unwrap().unwrap().as_str()
    );
    println!(
        "5. Bob tries the same email: {}",
        vault.set_email(&bob, "alice@example.com").unwrap_err()
    );

    vault.set_email(&bob, "bob@example.com").unwrap();
    let mut stolen = db.get(&bob, &Field::Email).unwrap().unwrap();
    stolen.player = alice.clone();
    stolen.index = None;
    db.put(stolen).unwrap();
    println!(
        "6. Attacker swaps Bob's row onto Alice: {}",
        vault.email_of(&alice).unwrap_err()
    );

    vault
        .set_social_token(&bob, "bluesky", b"oauth-token")
        .unwrap();
    println!(
        "7. Forget Bob (crypto-shred): {} records destroyed",
        vault.forget_player(&bob).unwrap()
    );
    println!(
        "   Bob's email now: {:?}, lookup: {:?}",
        vault.email_of(&bob).unwrap(),
        vault.owner_of_email("bob@example.com").unwrap()
    );
}
