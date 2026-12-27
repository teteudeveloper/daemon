//! Browsers only let a page use the microphone over an encrypted connection.
//!
//! No public authority vouches for a computer at home, so this one has its own.
//! A device that installs it stops showing warnings. It can only vouch for
//! addresses in private networks: even if its key were stolen, it would be of no
//! use to imitate a site.

use std::{
    fs, io,
    net::{IpAddr, Ipv4Addr},
    path::{Path, PathBuf},
    sync::Arc,
    time::SystemTime,
};

use rcgen::{
    BasicConstraints, CertificateParams, CidrSubnet, DnType, ExtendedKeyUsagePurpose,
    GeneralSubtree, IsCa, Issuer, KeyPair, KeyUsagePurpose, NameConstraints, SanType,
};
use rustls::{
    ServerConfig,
    pki_types::{CertificateDer, PrivateKeyDer, pem::PemObject},
};
use time::{Duration, OffsetDateTime};

use crate::{access::write_private, address};

const AUTHORITY_LASTS: Duration = Duration::days(3650);
/// Some browsers refuse the ones that last longer.
const LASTS: Duration = Duration::days(390);
const RENEWED_AFTER: std::time::Duration = std::time::Duration::from_secs(360 * 24 * 60 * 60);

fn failed(error: impl std::error::Error + Send + Sync + 'static) -> io::Error {
    io::Error::other(error)
}

/// Where the certificates are kept.
#[derive(Debug, Clone)]
pub(crate) struct Certificates {
    directory: PathBuf,
}

impl Certificates {
    pub fn new(directory: &Path) -> Self {
        Self {
            directory: directory.to_owned(),
        }
    }

    fn file(&self, name: &str) -> PathBuf {
        self.directory.join(name)
    }

    fn write(&self, name: &str, text: &str) -> io::Result<()> {
        write_private(&self.directory, &self.file(name), text)
    }

    /// What a device installs. The same forever, or it would have to be
    /// installed again.
    pub fn authority(&self) -> io::Result<CertificateDer<'static>> {
        let file = self.file("authority.pem");
        if !file.exists() || !self.file("authority-key.pem").exists() {
            let key = KeyPair::generate().map_err(failed)?;
            let certificate = authority().self_signed(&key).map_err(failed)?;
            self.write("authority-key.pem", &key.serialize_pem())?;
            self.write("authority.pem", &certificate.pem())?;
        }
        CertificateDer::from_pem_file(file).map_err(failed)
    }

    /// The identity of this computer at the given address, made again only when
    /// something changed.
    pub fn server(&self, address: Option<Ipv4Addr>) -> io::Result<ServerConfig> {
        let authority = self.authority()?;
        let (public, private) = (self.file("server.pem"), self.file("server-key.pem"));
        let names = format!("{address:?} {}", address::host_name());
        let is_recent = fs::metadata(&public)
            .and_then(|data| data.modified())
            .ok()
            .and_then(|moment| SystemTime::now().duration_since(moment).ok())
            .is_some_and(|age| age < RENEWED_AFTER);
        let is_same = fs::read_to_string(self.file("server-names")).is_ok_and(|old| old == names);
        if !is_recent || !is_same || !private.exists() {
            let key = fs::read_to_string(self.file("authority-key.pem"))?;
            let key = KeyPair::from_pem(&key).map_err(failed)?;
            let (certificate, server_key) = server(address, key).map_err(failed)?;
            self.write("server-key.pem", &server_key)?;
            self.write("server.pem", &certificate)?;
            self.write("server-names", &names)?;
        }
        let chain = vec![
            CertificateDer::from_pem_file(public).map_err(failed)?,
            authority,
        ];
        let key = PrivateKeyDer::from_pem_file(private).map_err(failed)?;
        let provider = Arc::new(rustls::crypto::aws_lc_rs::default_provider());
        let mut config = ServerConfig::builder_with_provider(provider)
            .with_safe_default_protocol_versions()
            .map_err(failed)?
            .with_no_client_auth()
            .with_single_cert(chain, key)
            .map_err(failed)?;
        config.alpn_protocols = vec![b"http/1.1".to_vec()];
        Ok(config)
    }
}

fn authority() -> CertificateParams {
    let mut params = CertificateParams::default();
    params.distinguished_name.push(
        DnType::CommonName,
        format!("Daemon ({})", address::host_name()),
    );
    params.is_ca = IsCa::Ca(BasicConstraints::Constrained(0));
    params.key_usages = vec![KeyUsagePurpose::KeyCertSign, KeyUsagePurpose::CrlSign];
    let network = |address, mask| GeneralSubtree::IpAddress(CidrSubnet::V4(address, mask));
    params.name_constraints = Some(NameConstraints {
        permitted_subtrees: vec![
            network([10, 0, 0, 0], [255, 0, 0, 0]),
            network([172, 16, 0, 0], [255, 240, 0, 0]),
            network([192, 168, 0, 0], [255, 255, 0, 0]),
            network([169, 254, 0, 0], [255, 255, 0, 0]),
            network([127, 0, 0, 0], [255, 0, 0, 0]),
            GeneralSubtree::DnsName("localhost".to_owned()),
            GeneralSubtree::DnsName("local".to_owned()),
        ],
        excluded_subtrees: Vec::new(),
    });
    let now = OffsetDateTime::now_utc();
    params.not_before = now - Duration::days(1);
    params.not_after = now + AUTHORITY_LASTS;
    params
}

fn server(
    address: Option<Ipv4Addr>,
    authority_key: KeyPair,
) -> Result<(String, String), rcgen::Error> {
    let mut names = vec!["localhost".to_owned()];
    let host = address::host_name();
    if !host.is_empty() {
        names.push(format!("{host}.local"));
    }
    let mut params = CertificateParams::new(names)?;
    params
        .subject_alt_names
        .push(SanType::IpAddress(IpAddr::V4(Ipv4Addr::LOCALHOST)));
    if let Some(address) = address {
        params
            .subject_alt_names
            .push(SanType::IpAddress(IpAddr::V4(address)));
    }
    params.distinguished_name.push(DnType::CommonName, "Daemon");
    params.key_usages = vec![KeyUsagePurpose::DigitalSignature];
    params.extended_key_usages = vec![ExtendedKeyUsagePurpose::ServerAuth];
    params.use_authority_key_identifier_extension = true;
    let now = OffsetDateTime::now_utc();
    params.not_before = now - Duration::days(1);
    params.not_after = now + LASTS;
    let key = KeyPair::generate()?;
    let certificate = params.signed_by(&key, &Issuer::new(authority(), authority_key))?;
    Ok((certificate.pem(), key.serialize_pem()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::access::tests::access;

    #[test]
    fn the_authority_stays_when_the_address_changes() {
        let access = access("certificate");
        let certificates = Certificates::new(access.directory());
        let read = |name| fs::read_to_string(access.directory().join(name)).unwrap();
        certificates
            .server(Some(Ipv4Addr::new(192, 168, 0, 2)))
            .unwrap();
        let (authority, server) = (read("authority.pem"), read("server.pem"));
        certificates
            .server(Some(Ipv4Addr::new(192, 168, 0, 2)))
            .unwrap();
        assert_eq!(server, read("server.pem"));
        certificates
            .server(Some(Ipv4Addr::new(192, 168, 0, 3)))
            .unwrap();
        assert_eq!(authority, read("authority.pem"));
        assert_ne!(server, read("server.pem"));
        fs::remove_dir_all(access.directory()).unwrap();
    }
}
