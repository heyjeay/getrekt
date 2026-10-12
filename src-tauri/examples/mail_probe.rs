//! A sealed friend request, left in the directory and picked up again.
//!
//! Proves the part of adding a friend that happens while nobody's home: one PC seals a knock to
//! another's published key, leaves it in the directory, and the other opens it later. Nothing in
//! between — the directory included — can read what it carried.
//!
//! Run against a local worker so nothing touches the live one:
//!   npx wrangler dev --port 8799 --local        (in phonebook/)
//!   cargo run --example mail_probe

use getrekt_lib::share::{mail, phonebook};

const WORKER: &str = "http://127.0.0.1:8799";

/// Stand-ins for two installs. Ids are what the directory files them under.
const ALICE_ID: &str = "a11ce0000001";
const BOB_ID: &str = "b0b000000002";
const ALICE_SECRET: &str = "a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1";
const BOB_SECRET: &str = "b0b0b0b0b0b0b0b0b0b0b0b0b0b0b0b0";

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    getrekt_lib::net_init();
    std::env::set_var("GETREKT_PHONEBOOK", WORKER);
    println!("directory: {WORKER}\n");

    // Each PC keeps a secret and publishes only the public half.
    let alice_key = mail::new_secret()?;
    let bob_key = mail::new_secret()?;
    let bob_public = mail::public_of(&bob_key).ok_or("bob's key is unreadable")?;
    let alice_public = mail::public_of(&alice_key).ok_or("alice's key is unreadable")?;

    // Bob has sharing off: a key in the directory and no address at all.
    phonebook::register_key(BOB_ID, BOB_SECRET, &bob_public).await?;
    phonebook::register_key(ALICE_ID, ALICE_SECRET, &alice_public).await?;
    let (address, key) = phonebook::entry_for(&phonebook::id_for(BOB_ID)).await?;
    println!("bob in the directory: address {address:?}, key {}…", &key.clone().unwrap_or_default()[..16]);
    assert!(address.is_none(), "bob isn't reachable, which is the whole point");

    // Alice knocks. Nobody's in, so it goes in his mailbox sealed to the key he published.
    let knock = serde_json::json!({
        "kind": "knock",
        "id": phonebook::id_for(ALICE_ID),
        "name": "Alice",
        "handle": "alice#01",
        "url": "https://alice.example.com",
        "key": "a-share-key-that-must-stay-private",
    });
    let envelope = mail::seal(&alice_key, &key.unwrap(), knock.to_string().as_bytes())?;
    phonebook::leave(&phonebook::id_for(BOB_ID), &envelope).await?;
    println!("alice left a {}-byte envelope", envelope.len());

    // What the directory is holding is not readable as what it holds.
    assert!(!envelope.contains("a-share-key-that-must-stay-private"), "the key is in the clear!");
    assert!(!envelope.contains("alice#01"), "who knocked is in the clear!");
    println!("nothing readable in the envelope: the share key and the name are both sealed");

    // Bob opens GetRekt. His mailbox has something in it.
    let waiting = phonebook::collect_mail(BOB_ID, BOB_SECRET).await?;
    println!("\nbob collected {} message(s)", waiting.len());
    assert_eq!(waiting.len(), 1);

    let (sender, plain) = mail::open(&bob_key, &waiting[0].envelope)?;
    let got: serde_json::Value = serde_json::from_slice(&plain)?;
    println!("  from {}…, kind {}", &sender[..16], got["kind"]);
    println!("  {} ({}) at {}", got["name"], got["handle"], got["url"]);
    assert_eq!(sender, alice_public, "the envelope says who sealed it, and it was alice");
    assert_eq!(got["key"], "a-share-key-that-must-stay-private");

    // Somebody else's PC can't make sense of it even holding the bytes.
    let stranger = mail::new_secret()?;
    assert!(mail::open(&stranger, &waiting[0].envelope).is_err(), "a stranger opened it!");
    println!("  a third PC holding the same bytes cannot open them");

    // Bob says yes, sealed back to Alice. He has her public key from the envelope itself.
    let yes = serde_json::json!({ "kind": "yes", "id": phonebook::id_for(BOB_ID), "name": "Bob", "key": "bobs-share-key" });
    let answer = mail::seal(&bob_key, &sender, yes.to_string().as_bytes())?;
    phonebook::leave(&phonebook::id_for(ALICE_ID), &answer).await?;

    // Bob's done with his, so it goes.
    phonebook::clear_mail(BOB_ID, BOB_SECRET, &[waiting[0].mid.clone()]).await?;
    assert!(phonebook::collect_mail(BOB_ID, BOB_SECRET).await?.is_empty(), "bob's mailbox should be empty");
    println!("  cleared, and his mailbox is empty again");

    // Alice, who may have gone to bed, finds the answer whenever she next opens GetRekt.
    let hers = phonebook::collect_mail(ALICE_ID, ALICE_SECRET).await?;
    let (_, plain) = mail::open(&alice_key, &hers[0].envelope)?;
    let back: serde_json::Value = serde_json::from_slice(&plain)?;
    println!("\nalice collected the answer: {} said {}", back["name"], back["kind"]);
    assert_eq!(back["key"], "bobs-share-key");
    phonebook::clear_mail(ALICE_ID, ALICE_SECRET, &[hers[0].mid.clone()]).await?;

    println!("\nboth halves went through with neither PC on at the same time.");
    Ok(())
}
