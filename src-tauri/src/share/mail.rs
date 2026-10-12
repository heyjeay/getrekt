//! Sealed messages, for friend requests that arrive while a PC is off.
//!
//! A knock has to carry the asker's own key, because being said yes to means their PC reaching
//! ours. That key opens their posted clips, so it can't be left lying in the directory: the
//! phonebook's whole promise is that it only ever holds an address. So each install keeps an
//! X25519 key of its own and publishes the public half, and anything left in a mailbox is closed
//! to that key. The worker stores bytes it has no way to read, and the promise still holds.
//!
//! An envelope is `[32 sender's public key][24 nonce][ciphertext]`, base64 for the trip. The
//! sender's public half travels in the clear because it is public, and because the recipient
//! needs it to open the envelope and to answer into one.

use base64::engine::general_purpose::STANDARD as B64;
use base64::Engine;
use chacha20poly1305::aead::{Aead, KeyInit};
use chacha20poly1305::{XChaCha20Poly1305, XNonce};
use sha2::{Digest, Sha256};
use x25519_dalek::{PublicKey, StaticSecret};

const NONCE: usize = 24;
const KEY: usize = 32;
/// Nothing anyone sends is near this; it's here so a mailbox can't be used as storage.
pub const MOST_BYTES: usize = 8 * 1024;

fn from_hex(text: &str) -> Option<[u8; KEY]> {
    let bytes: Option<Vec<u8>> =
        (0..text.len() / 2).map(|i| u8::from_str_radix(text.get(i * 2..i * 2 + 2)?, 16).ok()).collect();
    bytes?.try_into().ok()
}

fn to_hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn random(bytes: &mut [u8]) -> Result<(), String> {
    getrandom::getrandom(bytes).map_err(|e| format!("no randomness available: {e}"))
}

/// A fresh key for this install, as hex. Kept in settings and never sent anywhere.
pub fn new_secret() -> Result<String, String> {
    let mut bytes = [0u8; KEY];
    random(&mut bytes)?;
    Ok(to_hex(&bytes))
}

/// The half that goes in the directory, so anyone can close an envelope to us.
pub fn public_of(secret_hex: &str) -> Option<String> {
    let secret = StaticSecret::from(from_hex(secret_hex)?);
    Some(to_hex(PublicKey::from(&secret).as_bytes()))
}

/// The key the two of us agree on, which neither the directory nor anyone watching can work out.
fn agreed(secret_hex: &str, their_public_hex: &str) -> Option<[u8; KEY]> {
    let secret = StaticSecret::from(from_hex(secret_hex)?);
    let theirs = PublicKey::from(from_hex(their_public_hex)?);
    let shared = secret.diffie_hellman(&theirs);
    // Hashed rather than used raw: a Diffie-Hellman result isn't a uniform key on its own.
    Some(Sha256::digest([b"getrekt-mail:".as_slice(), shared.as_bytes()].concat()).into())
}

/// Closes a message to whoever owns that public key. Only they can open it.
pub fn seal(my_secret_hex: &str, their_public_hex: &str, plain: &[u8]) -> Result<String, String> {
    let key = agreed(my_secret_hex, their_public_hex).ok_or("that isn't a key we can use")?;
    let mine = public_of(my_secret_hex).ok_or("our own key is unreadable")?;
    let mut nonce = [0u8; NONCE];
    random(&mut nonce)?;
    let sealed = XChaCha20Poly1305::new(&key.into())
        .encrypt(XNonce::from_slice(&nonce), plain)
        .map_err(|_| "couldn't seal that".to_string())?;

    let mut envelope = Vec::with_capacity(KEY + NONCE + sealed.len());
    envelope.extend_from_slice(&from_hex(&mine).ok_or("our own key is unreadable")?);
    envelope.extend_from_slice(&nonce);
    envelope.extend_from_slice(&sealed);
    if envelope.len() > MOST_BYTES {
        return Err("that message is too big to leave".into());
    }
    Ok(B64.encode(envelope))
}

/// Opens one addressed to us. Gives back who sent it, which is part of what's being proved: only
/// the holder of that public key's secret could have sealed something this key opens.
pub fn open(my_secret_hex: &str, envelope_b64: &str) -> Result<(String, Vec<u8>), String> {
    let envelope = B64.decode(envelope_b64.trim()).map_err(|_| "that isn't an envelope".to_string())?;
    if envelope.len() <= KEY + NONCE || envelope.len() > MOST_BYTES {
        return Err("that envelope is the wrong size".into());
    }
    let sender = to_hex(&envelope[..KEY]);
    let key = agreed(my_secret_hex, &sender).ok_or("that isn't a key we can use")?;
    let plain = XChaCha20Poly1305::new(&key.into())
        .decrypt(XNonce::from_slice(&envelope[KEY..KEY + NONCE]), &envelope[KEY + NONCE..])
        .map_err(|_| "that envelope wasn't for us".to_string())?;
    Ok((sender, plain))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_one_it_was_sealed_to_can_open_it() {
        let asker = new_secret().unwrap();
        let friend = new_secret().unwrap();
        let stranger = new_secret().unwrap();
        let friend_public = public_of(&friend).unwrap();

        let envelope = seal(&asker, &friend_public, b"let me in").unwrap();
        let (sender, plain) = open(&friend, &envelope).unwrap();
        assert_eq!(plain, b"let me in");
        assert_eq!(sender, public_of(&asker).unwrap(), "the recipient learns who knocked");

        assert!(open(&stranger, &envelope).is_err(), "nobody else can read it");
    }

    #[test]
    fn a_tampered_envelope_is_refused() {
        let me = new_secret().unwrap();
        let you = new_secret().unwrap();
        let envelope = seal(&me, &public_of(&you).unwrap(), b"hello").unwrap();

        let mut bytes = B64.decode(&envelope).unwrap();
        *bytes.last_mut().unwrap() ^= 1;
        assert!(open(&you, &B64.encode(bytes)).is_err());
    }

    #[test]
    fn nonsense_in_gets_an_error_not_a_panic() {
        let me = new_secret().unwrap();
        assert!(open(&me, "not base64 at all !!").is_err());
        assert!(open(&me, &B64.encode([0u8; 8])).is_err(), "too short to be an envelope");
        assert!(seal(&me, "zz", b"x").is_err(), "not a public key");
    }
}
