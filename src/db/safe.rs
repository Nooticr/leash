//! How a connection to a database is made safe: the certificates it believes,
//! the one it shows, and those that were taken back. The connection string
//! says them in Postgres's own words (`sslrootcert`, `sslcert`, `sslkey`,
//! `sslcrl`), or a `tls` block of the program does, by the host.

use super::{percent_decoded, said, take_param};
use crate::tls::Certs;
use postgres::config::{Host, SslMode};
use rustls::client::WebPkiServerVerifier;
use rustls::pki_types::{pem::PemObject, CertificateDer, CertificateRevocationListDer};
use std::sync::Arc;

/// What a connection string says of its certificates: the path of a file for
/// each.
#[derive(Default)]
struct Files {
    root: Option<String>,
    cert: Option<String>,
    key: Option<String>,
    crl: Option<String>,
}

const WORDS: [(&str, &str); 4] = [
    ("sslrootcert", "PGSSLROOTCERT"),
    ("sslcert", "PGSSLCERT"),
    ("sslkey", "PGSSLKEY"),
    ("sslcrl", "PGSSLCRL"),
];

/// A Postgres connection string, as its driver takes it, and the TLS that
/// goes with it. Over TLS a certificate is always held to an authority and to
/// the host it is for: what `verify-full` asks, and more than `verify-ca`.
pub(super) fn postgres(
    dsn: &str,
    certs: &Certs,
) -> Result<(postgres::Config, Arc<rustls::ClientConfig>), String> {
    let mut plain = dsn.to_string();
    let mut said_here = vec![];
    let mut files = [const { None }; 4];
    for (at, (word, var)) in WORDS.iter().enumerate() {
        let (rest, value) = take_param(&plain, word);
        plain = rest;
        if value.is_some() {
            said_here.push(*word);
        }
        files[at] = match value {
            Some(v) => Some(percent_decoded(&v)),
            None => std::env::var(var).ok(),
        }
        .filter(|v| !v.is_empty());
    }
    for (how, as_) in [
        ("verify-full", "require"),
        ("verify-ca", "require"),
        ("allow", "prefer"),
    ] {
        plain = plain.replace(&format!("sslmode={how}"), &format!("sslmode={as_}"));
    }
    let mut config: postgres::Config = plain.parse().map_err(|e| {
        format!(
            "its connection string is not one Postgres reads: {}",
            said(e, dsn)
        )
    })?;
    let tls = match of_a_block(&config, certs)? {
        Some(_) if !said_here.is_empty() => {
            return Err(format!(
                "its connection string says `{}`, and a `tls` block of the program says how its host is spoken to: one of them does",
                said_here.join("`, `")
            ))
        }
        Some(tls) => {
            config.ssl_mode(SslMode::Require);
            tls
        }
        None => {
            let [root, cert, key, crl] = files;
            made(Files { root, cert, key, crl })?
        }
    };
    Ok((config, tls))
}

/// What the program's `tls` says of the hosts of this connection: one block
/// for all of them, as whichever answers is the one that is spoken to.
fn of_a_block(
    config: &postgres::Config,
    certs: &Certs,
) -> Result<Option<Arc<rustls::ClientConfig>>, String> {
    let safe = config.get_ssl_mode() != SslMode::Disable;
    let mut all = vec![];
    for host in config.get_hosts() {
        all.push(match host {
            Host::Tcp(name) => certs.config(name, true)?,
            #[allow(unreachable_patterns)] // a socket of this machine
            _ => None,
        });
    }
    if !safe && all.iter().any(Option::is_some) {
        return Err("its connection string says `sslmode=disable`, and a `tls` block of the program says how its host is made safe: nothing was sent".into());
    }
    let mut all = all.into_iter();
    let Some(first) = all.next() else {
        return Ok(None);
    };
    let same = |other: Option<Arc<rustls::ClientConfig>>| match (&first, &other) {
        (Some(a), Some(b)) => Arc::ptr_eq(a, b),
        (None, None) => true,
        _ => false,
    };
    match all.all(same) {
        true => Ok(first),
        false => Err(
            "its connection string names several hosts, and the program's `tls` says something else of each: one block names them all"
                .into(),
        ),
    }
}

fn bytes(word: &str, path: &str) -> Result<Vec<u8>, String> {
    std::fs::read(path).map_err(|e| format!("{word} {path}: {e}"))
}

fn read(word: &str, path: &str) -> Result<Vec<CertificateDer<'static>>, String> {
    let all: Vec<_> = CertificateDer::pem_slice_iter(&bytes(word, path)?)
        .collect::<Result<_, _>>()
        .map_err(|e| format!("{word} {path}: {e:?}"))?;
    match all.is_empty() {
        true => Err(format!("{word} {path}: no certificate in it")),
        false => Ok(all),
    }
}

/// The certificates a connection trusts: the machine's (else the web's), and
/// those of a private authority, as a database on a private network has.
fn made(files: Files) -> Result<Arc<rustls::ClientConfig>, String> {
    let mut roots = crate::natsauth::roots();
    if let Some(path) = files.root.filter(|p| p != "system") {
        let (added, _) = roots.add_parsable_certificates(read("sslrootcert", &path)?);
        if added == 0 {
            return Err(format!(
                "sslrootcert {path}: no certificate it holds could be read"
            ));
        }
    }
    let builder = match files.crl {
        None => crate::natsauth::believing(roots)?,
        Some(path) => {
            let lists: Vec<_> =
                CertificateRevocationListDer::pem_slice_iter(&bytes("sslcrl", &path)?)
                    .collect::<Result<_, _>>()
                    .map_err(|e| format!("sslcrl {path}: {e:?}"))?;
            if lists.is_empty() {
                return Err(format!(
                    "sslcrl {path}: no list of revoked certificates in it (`-----BEGIN X509 CRL-----`)"
                ));
            }
            // As Postgres's own client: each certificate of the chain is on
            // a list or is not, and a list that is out of date says nothing.
            let verifier = WebPkiServerVerifier::builder_with_provider(
                Arc::new(roots),
                crate::natsauth::provider(),
            )
            .with_crls(lists)
            .enforce_revocation_expiration()
            .build()
            .map_err(|e| format!("sslcrl {path}: {e}"))?;
            crate::natsauth::verified(verifier)?
        }
    };
    let (cert, key) = match (files.cert, files.key) {
        (None, None) => return Ok(Arc::new(builder.with_no_client_auth())),
        (Some(cert), Some(key)) => (cert, key),
        (Some(_), None) => {
            return Err("its connection string shows a certificate (`sslcert`), and that goes with its private key: `sslkey=/path/client.key`".into())
        }
        (None, Some(_)) => {
            return Err("its connection string names a private key (`sslkey`), and not the certificate it is for: `sslcert=/path/client.crt`".into())
        }
    };
    let chain = read("sslcert", &cert)?;
    let text = bytes("sslkey", &key)?;
    crate::tls::shown(builder, chain, &text)
        .map(Arc::new)
        .map_err(|m| format!("sslkey {key}: {m}"))
}

/// What a `tls` block says of a MySQL host. Its driver reads certificates
/// from files alone, and believes the authorities of the web whatever is said:
/// a `ca` is one more.
pub(super) fn mysql(host: &str, certs: &Certs) -> Result<Option<mysql::SslOpts>, String> {
    let Some(files) = certs.files(host)? else {
        return Ok(None);
    };
    let mut opts = mysql::SslOpts::default();
    if let Some(ca) = files.ca {
        opts = opts.with_root_cert_path(Some(ca));
    }
    if let Some((cert, key)) = files.own {
        opts = opts.with_client_identity(Some(mysql::ClientIdentity::new(cert, key)));
    }
    Ok(Some(opts))
}
