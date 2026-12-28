//! End-to-end tests over real TLS: tokio-tungstenite on tokio-rustls (ring) with a verifier that
//! pins the certificate fingerprint, against a port-0 server and a fake [`crate::DeckBackend`].

mod auth;
mod commands;
mod lifecycle;
mod pairing;
mod support;
