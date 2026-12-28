//! TLS identity of the deck server.
//!
//! A self-signed ECDSA P-256 certificate (CN `Sounder`, SAN `sounder.local` + `localhost`, ~10 years
//! validity) is generated once with rcgen and stored as DER in `data_dir`:
//! `deck-cert.der` (X.509) and `deck-key.der` (PKCS#8). Both files are written atomically and are
//! `0600` on unix. The phone pins `SHA-256(cert DER)`, so the identity must survive restarts; it is
//! only regenerated when the stored files are missing or unusable.

use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use rcgen::{
    CertificateParams, DistinguishedName, DnType, ExtendedKeyUsagePurpose, KeyPair, KeyUsagePurpose,
    PKCS_ECDSA_P256_SHA256,
};
use rustls::pki_types::{CertificateDer, PrivateKeyDer, PrivatePkcs8KeyDer};

use crate::{ServerError, cert_fingerprint};

/// File name of the DER-encoded certificate inside `data_dir`.
pub(crate) const CERT_FILE: &str = "deck-cert.der";
/// File name of the DER-encoded PKCS#8 private key inside `data_dir`.
pub(crate) const KEY_FILE: &str = "deck-key.der";

/// Certificate validity: a little over 10 years.
const VALIDITY_DAYS: i64 = 3653;
/// Backdate `not_before` so a phone with a slightly wrong clock does not see a "future" cert.
const BACKDATE_DAYS: i64 = 1;

/// The server's certificate, key and pinned fingerprint.
#[derive(Clone)]
pub(crate) struct Identity {
    /// DER-encoded X.509 certificate.
    pub cert_der: Vec<u8>,
    /// DER-encoded PKCS#8 private key.
    pub key_der: Vec<u8>,
    /// `SHA-256(cert_der)` as lowercase hex.
    pub fingerprint: String,
}

impl std::fmt::Debug for Identity {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Identity").field("fingerprint", &self.fingerprint).finish_non_exhaustive()
    }
}

impl Identity {
    fn from_der(cert_der: Vec<u8>, key_der: Vec<u8>) -> Self {
        let fingerprint = cert_fingerprint(&cert_der);
        Self { cert_der, key_der, fingerprint }
    }
}

/// Load the identity from `data_dir`, or generate and persist a new one.
///
/// Stored files that cannot be used (corrupt, key does not match the certificate) are replaced
/// with a fresh identity; I/O errors other than "not found" are returned.
pub(crate) fn load_or_create(data_dir: &Path) -> Result<Identity, ServerError> {
    std::fs::create_dir_all(data_dir)?;
    let cert_path = data_dir.join(CERT_FILE);
    let key_path = data_dir.join(KEY_FILE);

    match load(&cert_path, &key_path)? {
        Loaded::Valid(identity) => {
            tighten_permissions(&cert_path);
            tighten_permissions(&key_path);
            return Ok(identity);
        }
        Loaded::Missing => {}
        Loaded::Invalid(reason) => {
            tracing::warn!(%reason, dir = %data_dir.display(), "stored deck certificate unusable; generating a new one");
        }
    }

    let identity = generate()?;
    write_private(&key_path, &identity.key_der)?;
    write_private(&cert_path, &identity.cert_der)?;
    tracing::info!(fingerprint = %identity.fingerprint, "generated new deck certificate");
    Ok(identity)
}

enum Loaded {
    Valid(Identity),
    Missing,
    Invalid(String),
}

fn load(cert_path: &Path, key_path: &Path) -> Result<Loaded, ServerError> {
    let Some(cert_der) = read_optional(cert_path)? else { return Ok(Loaded::Missing) };
    let Some(key_der) = read_optional(key_path)? else { return Ok(Loaded::Missing) };
    if cert_der.is_empty() || key_der.is_empty() {
        return Ok(Loaded::Invalid("empty certificate or key file".into()));
    }
    let identity = Identity::from_der(cert_der, key_der);
    // Building the rustls config parses the key and checks that it matches the certificate.
    match tls_config(&identity) {
        Ok(_) => Ok(Loaded::Valid(identity)),
        Err(e) => Ok(Loaded::Invalid(e.to_string())),
    }
}

fn read_optional(path: &Path) -> Result<Option<Vec<u8>>, ServerError> {
    match std::fs::read(path) {
        Ok(bytes) => Ok(Some(bytes)),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e.into()),
    }
}

/// Generate a fresh self-signed ECDSA P-256 identity.
pub(crate) fn generate() -> Result<Identity, ServerError> {
    let cert_err = |e: rcgen::Error| ServerError::Cert(e.to_string());

    let key = KeyPair::generate_for(&PKCS_ECDSA_P256_SHA256).map_err(cert_err)?;
    let mut params =
        CertificateParams::new(vec!["sounder.local".to_owned(), "localhost".to_owned()]).map_err(cert_err)?;
    let mut dn = DistinguishedName::new();
    dn.push(DnType::CommonName, "Sounder");
    params.distinguished_name = dn;

    let now = time::OffsetDateTime::now_utc();
    params.not_before = now.checked_sub(time::Duration::days(BACKDATE_DAYS)).unwrap_or(now);
    params.not_after = now.checked_add(time::Duration::days(VALIDITY_DAYS)).unwrap_or(params.not_after);
    params.key_usages = vec![KeyUsagePurpose::DigitalSignature];
    params.extended_key_usages = vec![ExtendedKeyUsagePurpose::ServerAuth];

    let cert = params.self_signed(&key).map_err(cert_err)?;
    Ok(Identity::from_der(cert.der().to_vec(), key.serialize_der()))
}

/// The rustls crypto provider: *ring*.
///
/// rustls 0.23.48 deprecated this constructor because *ring* has no post-quantum key exchange.
/// We keep *ring* on purpose: it builds on Windows without cmake/NASM (unlike aws-lc-rs), and the
/// deck link is a LAN connection authenticated by certificate pinning, where classical ECDHE
/// (X25519 / P-256) is the same suite the Android client negotiates anyway.
#[allow(deprecated)]
pub(crate) fn crypto_provider() -> Arc<rustls::crypto::CryptoProvider> {
    Arc::new(rustls::crypto::ring::default_provider())
}

/// Build the rustls server configuration (ring provider, TLS 1.2 + 1.3, HTTP/1.1 ALPN).
pub(crate) fn tls_config(identity: &Identity) -> Result<Arc<rustls::ServerConfig>, ServerError> {
    let tls_err = |e: rustls::Error| ServerError::Tls(e.to_string());
    let provider = crypto_provider();
    let cert = CertificateDer::from(identity.cert_der.clone());
    let key = PrivateKeyDer::Pkcs8(PrivatePkcs8KeyDer::from(identity.key_der.clone()));
    let mut config = rustls::ServerConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .map_err(tls_err)?
        .with_no_client_auth()
        .with_single_cert(vec![cert], key)
        .map_err(tls_err)?;
    // WebSocket upgrades need HTTP/1.1; OkHttp and tungstenite both speak it.
    config.alpn_protocols = vec![b"http/1.1".to_vec()];
    Ok(Arc::new(config))
}

/// Write `bytes` to `path` atomically (temp file + rename), readable only by the owner on unix.
fn write_private(path: &Path, bytes: &[u8]) -> Result<(), ServerError> {
    let tmp = tmp_path(path);
    let result = (|| -> std::io::Result<()> {
        let mut options = std::fs::OpenOptions::new();
        options.write(true).create(true).truncate(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        let mut file = options.open(&tmp)?;
        file.write_all(bytes)?;
        file.sync_all()?;
        drop(file);
        std::fs::rename(&tmp, path)
    })();
    if result.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    result?;
    tighten_permissions(path);
    Ok(())
}

fn tmp_path(path: &Path) -> PathBuf {
    let mut name = path.file_name().map(|n| n.to_os_string()).unwrap_or_default();
    name.push(".tmp");
    path.with_file_name(name)
}

/// Make sure the file is `0600` on unix (no-op elsewhere; Windows profile dirs are per-user).
fn tighten_permissions(path: &Path) {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        if let Ok(meta) = std::fs::metadata(path)
            && meta.permissions().mode() & 0o077 != 0
            && let Err(e) = std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600))
        {
            tracing::warn!(error = %e, path = %path.display(), "could not restrict permissions");
        }
    }
    #[cfg(not(unix))]
    let _ = path;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn generated_identity_is_usable_and_fingerprinted() {
        let identity = generate().expect("generate");
        assert_eq!(identity.fingerprint.len(), 64);
        assert!(identity.fingerprint.chars().all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase()));
        assert_eq!(identity.fingerprint, cert_fingerprint(&identity.cert_der));
        tls_config(&identity).expect("rustls accepts the generated identity");
    }

    #[test]
    fn identity_is_persisted_and_reused() {
        let dir = tempfile::tempdir().expect("tempdir");
        let first = load_or_create(dir.path()).expect("create");
        assert!(dir.path().join(CERT_FILE).is_file());
        assert!(dir.path().join(KEY_FILE).is_file());
        let second = load_or_create(dir.path()).expect("reload");
        assert_eq!(first.fingerprint, second.fingerprint);
        assert_eq!(first.key_der, second.key_der);
        assert!(!dir.path().join(format!("{CERT_FILE}.tmp")).exists());
    }

    #[test]
    fn creates_missing_data_dir() {
        let dir = tempfile::tempdir().expect("tempdir");
        let nested = dir.path().join("a").join("b");
        load_or_create(&nested).expect("create nested");
        assert!(nested.join(CERT_FILE).is_file());
    }

    #[test]
    fn corrupt_files_are_replaced() {
        let dir = tempfile::tempdir().expect("tempdir");
        std::fs::write(dir.path().join(CERT_FILE), b"not a certificate").expect("write");
        std::fs::write(dir.path().join(KEY_FILE), b"not a key").expect("write");
        let identity = load_or_create(dir.path()).expect("regenerate");
        assert_eq!(std::fs::read(dir.path().join(CERT_FILE)).expect("read"), identity.cert_der);
        tls_config(&identity).expect("usable");
    }

    #[test]
    fn mismatched_key_is_replaced() {
        let dir = tempfile::tempdir().expect("tempdir");
        let a = generate().expect("a");
        let b = generate().expect("b");
        std::fs::write(dir.path().join(CERT_FILE), &a.cert_der).expect("write");
        std::fs::write(dir.path().join(KEY_FILE), &b.key_der).expect("write");
        let identity = load_or_create(dir.path()).expect("regenerate");
        assert_ne!(identity.fingerprint, a.fingerprint);
        tls_config(&identity).expect("usable");
    }

    #[cfg(unix)]
    #[test]
    fn files_are_owner_only() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().expect("tempdir");
        load_or_create(dir.path()).expect("create");
        for name in [CERT_FILE, KEY_FILE] {
            let mode = std::fs::metadata(dir.path().join(name)).expect("meta").permissions().mode();
            assert_eq!(mode & 0o777, 0o600, "{name}");
        }
        // Loosened permissions are tightened again on load.
        let key = dir.path().join(KEY_FILE);
        std::fs::set_permissions(&key, std::fs::Permissions::from_mode(0o644)).expect("chmod");
        load_or_create(dir.path()).expect("reload");
        let mode = std::fs::metadata(&key).expect("meta").permissions().mode();
        assert_eq!(mode & 0o777, 0o600);
    }
}
