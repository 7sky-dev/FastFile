//! Pairing by QR code: a way to trust a device without comparing six-digit codes.
//!
//! The receiver shows a QR code holding its addresses, its fingerprint and a fresh one-time
//! token. The device that scans it connects, pins the fingerprint during the handshake (so it
//! knows it reached the right device) and sends the token in a PAIR message inside the
//! encrypted channel (so the receiver knows the peer saw its screen). Both then trust each other.
//! See `docs/PROTOCOL.md` §5.

use std::fmt::Write as _;
use std::net::{IpAddr, SocketAddr};
use std::time::{Duration, Instant};

use crate::crypto::{Fingerprint, random_bytes};

/// How long a QR code can be used.
pub const INVITE_TTL: Duration = Duration::from_mins(10);

const SCHEME: &str = "fastfile://pair?";
const MAX_ADDRESSES: usize = 4;

/// What a QR code carries.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PairingInvite {
    pub addresses: Vec<IpAddr>,
    pub port: u16,
    pub fingerprint: Fingerprint,
    /// 16 random bytes, hex. Single use.
    pub token: String,
}

impl PairingInvite {
    pub(crate) fn new(addresses: Vec<IpAddr>, port: u16, fingerprint: Fingerprint) -> Self {
        let mut addresses = addresses;
        addresses.truncate(MAX_ADDRESSES);
        Self { addresses, port, fingerprint, token: hex::encode(random_bytes::<16>()) }
    }

    /// `fastfile://pair?a=192.168.1.20,10.0.0.5&p=53318&f=<fingerprint>&t=<token>`
    pub fn to_link(&self) -> String {
        let mut link = String::from(SCHEME);
        let addresses: Vec<String> = self.addresses.iter().map(ToString::to_string).collect();
        let _ = write!(link, "a={}&p={}&f={}&t={}", addresses.join(","), self.port, self.fingerprint, self.token);
        link
    }

    pub fn parse(link: &str) -> Option<Self> {
        let query = link.trim().strip_prefix(SCHEME)?;
        let (mut addresses, mut port, mut fingerprint, mut token) = (None, None, None, None);
        for pair in query.split('&') {
            let (key, value) = pair.split_once('=')?;
            match key {
                "a" => {
                    addresses = Some(
                        value
                            .split(',')
                            .take(MAX_ADDRESSES)
                            .map(str::parse)
                            .collect::<Result<Vec<IpAddr>, _>>()
                            .ok()?,
                    );
                }
                "p" => port = value.parse().ok(),
                "f" => fingerprint = Fingerprint::parse(value),
                "t" => {
                    let valid = value.len() == 32 && value.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'));
                    token = valid.then(|| value.to_owned());
                }
                _ => {}
            }
        }
        let addresses = addresses.filter(|list| !list.is_empty())?;
        Some(Self { addresses, port: port?, fingerprint: fingerprint?, token: token? })
    }

    pub fn socket_addresses(&self) -> impl Iterator<Item = SocketAddr> + '_ {
        self.addresses.iter().map(|address| SocketAddr::new(*address, self.port))
    }
}

/// The invite currently on screen, on the receiving side.
#[derive(Debug, Default)]
pub(crate) struct ActiveInvite(Option<(String, Instant)>);

impl ActiveInvite {
    pub(crate) fn set(&mut self, token: String) {
        self.0 = Some((token, Instant::now() + INVITE_TTL));
    }

    pub(crate) fn clear(&mut self) {
        self.0 = None;
    }

    /// Checks `token` and, if it matches, uses the invite up.
    pub(crate) fn redeem(&mut self, token: &str) -> bool {
        let valid = self.0.as_ref().is_some_and(|(expected, expires)| {
            Instant::now() < *expires && constant_time_eq(expected.as_bytes(), token.as_bytes())
        });
        if valid {
            self.0 = None;
        }
        valid
    }
}

fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    a.len() == b.len() && a.iter().zip(b).fold(0u8, |diff, (x, y)| diff | (x ^ y)) == 0
}

#[cfg(test)]
mod tests {
    use super::*;

    fn invite() -> PairingInvite {
        PairingInvite::new(
            vec!["192.168.1.20".parse().unwrap(), "10.0.0.5".parse().unwrap()],
            53_318,
            Fingerprint::of(&[7; 32]),
        )
    }

    #[test]
    fn links_round_trip() {
        let invite = invite();
        let link = invite.to_link();
        assert!(link.starts_with("fastfile://pair?a=192.168.1.20,10.0.0.5&p=53318&f="), "{link}");
        assert_eq!(PairingInvite::parse(&link), Some(invite));
    }

    #[test]
    fn malformed_links_are_rejected() {
        let link = invite().to_link();
        for bad in [
            link.replace("fastfile://", "https://"),
            link.replace("p=53318", "p=99999"),
            link.replace("a=192.168.1.20,10.0.0.5", "a="),
            link.replace("a=192.168.1.20", "a=evil.example"),
            link[..link.len() - 1].to_owned(),
            link.replace("&f=", "&x="),
        ] {
            assert_eq!(PairingInvite::parse(&bad), None, "{bad}");
        }
    }

    #[test]
    fn an_invite_works_once() {
        let mut active = ActiveInvite::default();
        let token = invite().token;
        assert!(!active.redeem(&token), "nothing on screen");
        active.set(token.clone());
        assert!(!active.redeem(&"0".repeat(32)));
        assert!(active.redeem(&token));
        assert!(!active.redeem(&token), "single use");
    }
}
