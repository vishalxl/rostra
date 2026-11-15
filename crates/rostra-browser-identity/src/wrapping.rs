//! Session wrapping. The backend retains the key, never this encrypted blob.

use chacha20poly1305::aead::{Aead as _, KeyInit as _, Payload};
use chacha20poly1305::{XChaCha20Poly1305, XNonce};
use rostra_core::id::RostraId;
use serde::{Deserialize, Serialize};
use zeroize::Zeroizing;

use crate::BrowserIdentity;

/// Browser-local ciphertext; the public context is authenticated too.
#[derive(Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct WrappedIdentity {
    /// Encryption and context format version.
    pub version: u8,
    /// Account whose root is encrypted.
    pub id: RostraId,
    /// Independent random session generation, not the session cookie.
    pub generation: String,
    /// Fresh browser-CSPRNG nonce for every encryption.
    pub nonce: [u8; 24],
    /// Exactly 32 encrypted entropy bytes and a 16-byte authentication tag.
    pub ciphertext: Vec<u8>,
}

fn context(id: RostraId, generation: &str) -> Result<Vec<u8>, String> {
    if generation.len() != 64 || !generation.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return Err("Invalid wrapping generation".into());
    }
    Ok(format!("rostra-browser-wrap-v1\n{id}\n{generation}\n").into_bytes())
}

impl BrowserIdentity {
    /// Encrypt the root locally with an independent server-session key.
    pub fn wrap(
        &self,
        key: [u8; 32],
        generation: String,
        nonce: [u8; 24],
    ) -> Result<WrappedIdentity, String> {
        let key = Zeroizing::new(key);
        let aad = context(self.id(), &generation)?;
        let ciphertext = XChaCha20Poly1305::new((&*key).into())
            .encrypt(
                XNonce::from_slice(&nonce),
                Payload {
                    msg: &*self.entropy,
                    aad: &aad,
                },
            )
            .map_err(|_| "Could not wrap identity")?;
        Ok(WrappedIdentity {
            version: 1,
            id: self.id(),
            generation,
            nonce,
            ciphertext,
        })
    }

    /// Authenticate and restore directly into an identity, without root export.
    pub fn unwrap(
        key: [u8; 32],
        id: RostraId,
        generation: &str,
        wrapped: WrappedIdentity,
    ) -> Result<Self, String> {
        let key = Zeroizing::new(key);
        if wrapped.version != 1
            || wrapped.id != id
            || wrapped.generation != generation
            || wrapped.ciphertext.len() != 48
        {
            return Err("Identity wrapping context mismatch".into());
        }
        let aad = context(id, generation)?;
        let plaintext = Zeroizing::new(
            XChaCha20Poly1305::new((&*key).into())
                .decrypt(
                    XNonce::from_slice(&wrapped.nonce),
                    Payload {
                        msg: &wrapped.ciphertext,
                        aad: &aad,
                    },
                )
                .map_err(|_| "Could not unwrap identity")?,
        );
        let identity = Self::from_entropy(
            plaintext
                .as_slice()
                .try_into()
                .map_err(|_| "Invalid wrapped root")?,
        );
        if identity.id() != id {
            return Err("Wrapped identity does not match account".into());
        }
        Ok(identity)
    }
}
