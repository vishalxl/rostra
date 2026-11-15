//! Local identity custody, session wrapping, and narrow browser signing.
//!
//! This protects against accidental root-secret upload, not malicious code
//! delivered by the origin. No storage or network API is available here.

mod identity;
mod wrapping;
pub use rostra_core::browser_signing as protocol;
#[cfg(target_arch = "wasm32")]
mod wasm;

pub use identity::BrowserIdentity;
pub use wrapping::WrappedIdentity;

#[cfg(test)]
mod tests;
