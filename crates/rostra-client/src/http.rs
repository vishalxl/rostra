//! HTTP client defaults shared by Rostra's relay, metadata, and bot requests.

/// Use the compiled Mozilla trust roots without requiring a host certificate
/// store.
///
/// reqwest 0.13 defaults to the platform verifier. Selecting the root set
/// explicitly preserves the prior `rustls-tls` behavior, including in Nix
/// sandboxes. Certificate and hostname verification remain enabled.
pub fn mozilla_root_client_builder() -> Result<reqwest::ClientBuilder, reqwest::Error> {
    Ok(reqwest::Client::builder().tls_certs_only(
        webpki_root_certs::TLS_SERVER_ROOT_CERTS
            .iter()
            .map(|cert| reqwest::tls::Certificate::from_der(cert.as_ref()))
            .collect::<Result<Vec<_>, _>>()?,
    ))
}
