//! Browsers only let a page use the microphone over an encrypted connection.
//! No authority vouches for a computer at home, so it signs its own certificate,
//! and the browser asks the user to accept it once.

use std::{fs, io, net::IpAddr, path::Path, sync::Arc, time::SystemTime};

use rcgen::{CertificateParams, DnType, ExtendedKeyUsagePurpose, KeyPair, SanType};
use rustls::{
    ServerConfig,
    pki_types::{CertificateDer, PrivateKeyDer, pem::PemObject},
};
use time::{Duration, OffsetDateTime};

use crate::{access::write_private, address};

/// Some browsers refuse the ones that last longer.
const LASTS: Duration = Duration::days(390);
const RENEWED_AFTER: std::time::Duration = std::time::Duration::from_secs(360 * 24 * 60 * 60);

fn failed(error: impl std::error::Error + Send + Sync + 'static) -> io::Error {
    io::Error::other(error)
}

/// The same certificate every time, or the browsers would ask again.
pub(crate) fn load(directory: &Path) -> io::Result<ServerConfig> {
    let (certificate, key) = (directory.join("certificate.pem"), directory.join("key.pem"));
    let is_recent = fs::metadata(&certificate)
        .and_then(|data| data.modified())
        .ok()
        .and_then(|moment| SystemTime::now().duration_since(moment).ok())
        .is_some_and(|age| age < RENEWED_AFTER);
    if !is_recent || !key.exists() {
        let (public, private) = create().map_err(failed)?;
        write_private(directory, &key, &private)?;
        write_private(directory, &certificate, &public)?;
    }
    let certificate = CertificateDer::from_pem_file(certificate).map_err(failed)?;
    let key = PrivateKeyDer::from_pem_file(key).map_err(failed)?;
    let provider = Arc::new(rustls::crypto::aws_lc_rs::default_provider());
    let mut config = ServerConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .map_err(failed)?
        .with_no_client_auth()
        .with_single_cert(vec![certificate], key)
        .map_err(failed)?;
    config.alpn_protocols = vec![b"http/1.1".to_vec()];
    Ok(config)
}

fn create() -> Result<(String, String), rcgen::Error> {
    let mut names = vec!["localhost".to_owned()];
    let host = address::host_name();
    if !host.is_empty() {
        names.push(format!("{host}.local"));
    }
    let mut params = CertificateParams::new(names)?;
    if let Some(address) = address::of_this_computer() {
        params
            .subject_alt_names
            .push(SanType::IpAddress(IpAddr::V4(address)));
    }
    params.distinguished_name.push(DnType::CommonName, "Daemon");
    params.extended_key_usages = vec![ExtendedKeyUsagePurpose::ServerAuth];
    let now = OffsetDateTime::now_utc();
    params.not_before = now - Duration::days(1);
    params.not_after = now + LASTS;
    let key = KeyPair::generate()?;
    let certificate = params.self_signed(&key)?;
    Ok((certificate.pem(), key.serialize_pem()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::access::tests::access;

    #[test]
    fn the_certificate_is_kept() {
        let access = access("certificate");
        let directory = access.directory();
        load(directory).unwrap();
        let read = || fs::read_to_string(directory.join("certificate.pem")).unwrap();
        let first = read();
        load(directory).unwrap();
        assert_eq!(first, read());
        fs::remove_dir_all(directory).unwrap();
    }
}
