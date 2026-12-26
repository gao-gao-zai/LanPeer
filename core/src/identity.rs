use crate::protocol::{valid_id, GroupManifest};
use anyhow::{ensure, Context, Result};
use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};
use rcgen::{CertificateParams, KeyPair, PKCS_ED25519};
use ring::signature::{Ed25519KeyPair, UnparsedPublicKey, ED25519};
use rustls::pki_types::{CertificateDer, PrivateKeyDer, PrivatePkcs8KeyDer};
use serde::{Deserialize, Serialize};
use std::{
    fs::{self, OpenOptions},
    io::Write,
    net::{IpAddr, SocketAddr},
    path::Path,
};

#[derive(Serialize, Deserialize)]
struct StoredIdentity {
    certificate: String,
    key: String,
}
#[derive(Clone)]
pub struct Identity {
    pub id: String,
    pub cert: Vec<u8>,
    key: Vec<u8>,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PairCard {
    pub id: String,
    pub name: String,
    pub cert: String,
    pub port: u16,
}

impl Identity {
    pub fn load_or_create(folder: &Path) -> Result<Self> {
        fs::create_dir_all(folder)?;
        let path = folder.join("identity-v1.json");
        if !path.exists() {
            let key = KeyPair::generate_for(&PKCS_ED25519)?;
            let cert = CertificateParams::new(vec!["lanpeer.local".into()])?.self_signed(&key)?;
            let stored = StoredIdentity {
                certificate: URL_SAFE_NO_PAD.encode(cert.der()),
                key: URL_SAFE_NO_PAD.encode(key.serialize_der()),
            };
            let mut opts = OpenOptions::new();
            opts.create_new(true).write(true);
            #[cfg(unix)]
            {
                use std::os::unix::fs::OpenOptionsExt;
                opts.mode(0o600);
            }
            let mut f = opts
                .open(&path)
                .context("identity creation failed; do not replace the existing identity")?;
            f.write_all(&serde_json::to_vec(&stored)?)?;
            f.sync_all()?;
        }
        ensure!(
            fs::symlink_metadata(&path)?.is_file() && fs::metadata(&path)?.len() <= 8192,
            "invalid identity file"
        );
        let disk: StoredIdentity = serde_json::from_slice(&fs::read(path)?)?;
        let cert = URL_SAFE_NO_PAD.decode(disk.certificate)?;
        let key = URL_SAFE_NO_PAD.decode(disk.key)?;
        let id = fingerprint(&cert);
        let sign_key = Ed25519KeyPair::from_pkcs8(&key)
            .map_err(|_| anyhow::anyhow!("identity key is invalid"))?;
        use ring::signature::KeyPair as _;
        let pubkey = cert_public_key(&cert)?;
        ensure!(
            sign_key.public_key().as_ref() == pubkey.as_slice(),
            "identity key does not match certificate"
        );
        Ok(Self { id, cert, key })
    }
    pub fn certificate(&self) -> CertificateDer<'static> {
        self.cert.clone().into()
    }
    pub fn private_key(&self) -> PrivateKeyDer<'static> {
        PrivatePkcs8KeyDer::from(self.key.clone()).into()
    }
    pub fn pair_code(&self, name: &str, port: u16) -> Result<String> {
        let card = PairCard {
            id: self.id.clone(),
            name: name.into(),
            cert: URL_SAFE_NO_PAD.encode(&self.cert),
            port,
        };
        Ok(format!(
            "LP1.{}",
            URL_SAFE_NO_PAD.encode(serde_json::to_vec(&card)?)
        ))
    }
    pub fn sign_group(&self, group: &mut GroupManifest) -> Result<()> {
        let key = Ed25519KeyPair::from_pkcs8(&self.key)
            .map_err(|_| anyhow::anyhow!("identity key invalid"))?;
        group.signature = key.sign(&group.unsigned_bytes()).as_ref().to_vec();
        Ok(())
    }
}
pub fn fingerprint(cert: &[u8]) -> String {
    blake3::hash(cert).to_hex().to_string()
}
pub fn cert_public_key(cert: &[u8]) -> Result<Vec<u8>> {
    let (remaining, x509) = x509_parser::parse_x509_certificate(cert)
        .map_err(|_| anyhow::anyhow!("invalid certificate"))?;
    let key = x509.public_key();
    ensure!(
        remaining.is_empty()
            && key.algorithm.algorithm.to_id_string() == "1.3.101.112"
            && key.subject_public_key.data.len() == 32,
        "certificate is not Ed25519"
    );
    Ok(key.subject_public_key.data.to_vec())
}
pub fn verify_group(group: &GroupManifest, owner_cert: &[u8]) -> Result<()> {
    group.validate()?;
    ensure!(
        fingerprint(owner_cert) == group.owner,
        "group owner certificate mismatch"
    );
    UnparsedPublicKey::new(&ED25519, cert_public_key(owner_cert)?)
        .verify(&group.unsigned_bytes(), &group.signature)
        .map_err(|_| anyhow::anyhow!("group signature invalid"))?;
    Ok(())
}
pub fn parse_pair_code(code: &str) -> Result<(PairCard, Vec<u8>)> {
    ensure!(
        code.len() <= 8192 && code.starts_with("LP1."),
        "invalid pairing code"
    );
    let card: PairCard = serde_json::from_slice(&URL_SAFE_NO_PAD.decode(&code[4..])?)?;
    ensure!(
        valid_id(&card.id) && valid_name(&card.name) && card.port != 0,
        "invalid pairing identity"
    );
    let cert = URL_SAFE_NO_PAD.decode(&card.cert)?;
    ensure!(
        cert.len() <= 4096 && fingerprint(&cert) == card.id,
        "pairing fingerprint mismatch"
    );
    cert_public_key(&cert)?;
    Ok((card, cert))
}
pub fn valid_name(name: &str) -> bool {
    !name.trim().is_empty() && name.len() <= 128 && !name.chars().any(char::is_control)
}
// No DNS or Internet routes. Include CGNAT for Tailscale, private LANs, and
// local deterministic tests. Manually assigned public overlay CIDRs are unsupported.
pub fn local_ip(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v) => {
            v.is_private()
                || v.is_loopback()
                || v.is_link_local()
                || (v.octets()[0] == 100 && (64..=127).contains(&v.octets()[1]))
        }
        IpAddr::V6(v) => {
            v.is_loopback()
                || v.is_unique_local()
                || v.is_unicast_link_local()
                || v.to_ipv4_mapped().is_some_and(|a| local_ip(IpAddr::V4(a)))
        }
    }
}
pub fn parse_address(ip: &str, port: u16) -> Result<SocketAddr> {
    let ip: IpAddr = ip.parse().context("enter a numeric local IP address")?;
    ensure!(
        local_ip(ip) && port != 0,
        "only local/overlay IPs are allowed"
    );
    Ok(SocketAddr::new(ip, port))
}
