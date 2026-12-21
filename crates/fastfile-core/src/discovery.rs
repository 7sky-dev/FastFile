//! LAN discovery over UDP multicast.
//!
//! - `announce`: "I accept transfers on `port`". Sent periodically and in reply to a query.
//! - `query`: "who is out there?". Sent on start, so nobody waits for the next announce.
//! - `goodbye`: "I am leaving". Peers drop us at once instead of waiting for the TTL.
//!
//! Discovery is unauthenticated by nature (anyone on the LAN can send UDP). The fingerprint in a
//! packet is only a hint; the handshake later proves it (`expected_fingerprint`).

use std::collections::HashMap;
use std::net::{IpAddr, Ipv4Addr, SocketAddr, SocketAddrV4};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use socket2::{Domain, Protocol, Socket, Type};
use tokio::net::UdpSocket;
use tokio::sync::mpsc;
use tokio::task::JoinHandle;
use tokio_util::sync::CancellationToken;

use crate::constants::{
    ANNOUNCE_INTERVAL, DISCOVERY_MULTICAST_GROUP, DISCOVERY_PORT, MAX_DISCOVERY_PACKET, PEER_TTL, PROTOCOL_VERSION,
};
use crate::crypto::Fingerprint;
use crate::error::Result;
use crate::messages::DeviceInfo;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PacketKind {
    Announce,
    Query,
    Goodbye,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DiscoveryPacket {
    pub protocol: String,
    pub version: u32,
    pub kind: PacketKind,
    pub fingerprint: String,
    pub port: Option<u16>,
    pub device: DeviceInfo,
}

impl DiscoveryPacket {
    pub fn new(kind: PacketKind, fingerprint: &Fingerprint, port: Option<u16>, device: &DeviceInfo) -> Self {
        Self {
            protocol: "fastfile".into(),
            version: u32::from(PROTOCOL_VERSION),
            kind,
            fingerprint: fingerprint.to_string(),
            port,
            device: device.clone(),
        }
    }

    pub fn encode(&self) -> Vec<u8> {
        serde_json::to_vec(self).expect("packets always serialize")
    }

    /// `None` for anything that is not a valid packet: random UDP traffic is expected.
    pub fn decode(bytes: &[u8]) -> Option<Self> {
        if bytes.len() > MAX_DISCOVERY_PACKET {
            return None;
        }
        let packet: Self = serde_json::from_slice(bytes).ok()?;
        let valid = packet.protocol == "fastfile"
            && packet.version > 0
            && packet.port != Some(0)
            && Fingerprint::parse(&packet.fingerprint).is_some()
            && packet.device.validate().is_ok();
        valid.then_some(packet)
    }
}

#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DiscoveredPeer {
    pub fingerprint: Fingerprint,
    pub device: DeviceInfo,
    pub address: IpAddr,
    pub port: u16,
    pub protocol_version: u32,
    #[serde(skip)]
    pub last_seen: Instant,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PeerEvent {
    Found(DiscoveredPeer),
    Updated(DiscoveredPeer),
    Lost(DiscoveredPeer),
}

/// Devices remembered at once; announcements of further new ones are ignored until some leave.
const MAX_PEERS: usize = 64;
/// Queries are answered at most this often, so a stream of them cannot turn us into a
/// multicast flood.
const MIN_QUERY_ANSWER_INTERVAL: Duration = Duration::from_secs(1);

/// Who is on the network. Pure bookkeeping, independent of sockets, so it is easy to test.
#[derive(Debug)]
pub struct PeerRegistry {
    own: Fingerprint,
    ttl: Duration,
    peers: HashMap<Fingerprint, DiscoveredPeer>,
}

impl PeerRegistry {
    pub fn new(own: Fingerprint, ttl: Duration) -> Self {
        Self { own, ttl, peers: HashMap::new() }
    }

    pub fn handle(&mut self, packet: &DiscoveryPacket, address: IpAddr, now: Instant) -> Option<PeerEvent> {
        let fingerprint = Fingerprint::parse(&packet.fingerprint)?;
        if fingerprint == self.own {
            return None;
        }
        match (packet.kind, packet.port) {
            (PacketKind::Goodbye, _) => self.peers.remove(&fingerprint).map(PeerEvent::Lost),
            (PacketKind::Announce, Some(port)) => {
                // Announcements are unauthenticated: a flood of made-up devices must not fill
                // memory or the screen. A real network has a handful.
                if self.peers.len() >= MAX_PEERS && !self.peers.contains_key(&fingerprint) {
                    return None;
                }
                let peer = DiscoveredPeer {
                    fingerprint: fingerprint.clone(),
                    device: packet.device.clone(),
                    address,
                    port,
                    protocol_version: packet.version,
                    last_seen: now,
                };
                let previous = self.peers.insert(fingerprint, peer.clone());
                match previous {
                    None => Some(PeerEvent::Found(peer)),
                    Some(old) if old.address != peer.address || old.port != peer.port || old.device != peer.device => {
                        Some(PeerEvent::Updated(peer))
                    }
                    Some(_) => None,
                }
            }
            _ => None,
        }
    }

    /// Forgets peers that have been silent for longer than the TTL.
    pub fn prune(&mut self, now: Instant) -> Vec<PeerEvent> {
        let ttl = self.ttl;
        let expired: Vec<Fingerprint> = self
            .peers
            .iter()
            .filter(|(_, peer)| now.duration_since(peer.last_seen) > ttl)
            .map(|(fp, _)| fp.clone())
            .collect();
        expired.into_iter().filter_map(|fp| self.peers.remove(&fp)).map(PeerEvent::Lost).collect()
    }

    pub fn list(&self) -> Vec<DiscoveredPeer> {
        let mut peers: Vec<_> = self.peers.values().cloned().collect();
        peers.sort_by(|a, b| a.device.alias.cmp(&b.device.alias));
        peers
    }

    pub fn get(&self, fingerprint: &Fingerprint) -> Option<DiscoveredPeer> {
        self.peers.get(fingerprint).cloned()
    }
}

#[derive(Debug, Clone)]
pub struct DiscoveryConfig {
    pub fingerprint: Fingerprint,
    pub device: DeviceInfo,
    /// TCP port we accept transfers on, or `None` to browse without being visible.
    pub port: Option<u16>,
    pub group: Ipv4Addr,
    pub discovery_port: u16,
    pub announce_interval: Duration,
}

impl DiscoveryConfig {
    pub fn new(fingerprint: Fingerprint, device: DeviceInfo, port: Option<u16>) -> Self {
        Self {
            fingerprint,
            device,
            port,
            group: DISCOVERY_MULTICAST_GROUP,
            discovery_port: DISCOVERY_PORT,
            announce_interval: ANNOUNCE_INTERVAL,
        }
    }
}

/// A running discovery service. One socket listens on every interface; sending uses one socket
/// per interface, so a laptop on Wi-Fi + Ethernet + VPN announces itself on all of them.
#[derive(Debug)]
pub struct LanDiscovery {
    registry: Arc<Mutex<PeerRegistry>>,
    stop: CancellationToken,
    task: JoinHandle<()>,
}

impl LanDiscovery {
    pub fn start(config: DiscoveryConfig, events: mpsc::UnboundedSender<PeerEvent>) -> Result<Self> {
        let interfaces = ipv4_interfaces();
        let listener = bind_listener(&config, &interfaces)?;
        let senders = Senders::bind(interfaces)?;

        let registry = Arc::new(Mutex::new(PeerRegistry::new(config.fingerprint.clone(), PEER_TTL)));
        let stop = CancellationToken::new();
        let task = tokio::spawn(run(config, listener, senders, Arc::clone(&registry), events, stop.clone()));
        Ok(Self { registry, stop, task })
    }

    pub fn peers(&self) -> Vec<DiscoveredPeer> {
        self.registry.lock().unwrap_or_else(PoisonError::into_inner).list()
    }

    pub fn peer(&self, fingerprint: &Fingerprint) -> Option<DiscoveredPeer> {
        self.registry.lock().unwrap_or_else(PoisonError::into_inner).get(fingerprint)
    }

    /// Says goodbye and closes the sockets.
    pub async fn stop(self) {
        self.stop.cancel();
        let _ = self.task.await;
    }
}

/// One sending socket per network interface, rebuilt when the interfaces change.
#[derive(Debug)]
struct Senders {
    interfaces: Vec<Ipv4Addr>,
    sockets: Vec<UdpSocket>,
}

impl Senders {
    fn bind(interfaces: Vec<Ipv4Addr>) -> Result<Self> {
        let sockets = if interfaces.is_empty() {
            vec![bind_sender(None)?]
        } else {
            interfaces.iter().filter_map(|address| bind_sender(Some(*address)).ok()).collect()
        };
        Ok(Self { interfaces, sockets })
    }

    async fn send(&self, packet: &[u8], destination: SocketAddr) {
        for socket in &self.sockets {
            let _ = socket.send_to(packet, destination).await;
        }
    }

    /// Picks up interfaces that appeared or went away, e.g. a phone that joined Wi-Fi after the
    /// app started on mobile data. New interfaces also join the group on `listener`. Returns
    /// true when something changed.
    fn refresh(&mut self, listener: &UdpSocket, group: Ipv4Addr) -> bool {
        let mut current = ipv4_interfaces();
        current.sort_unstable();
        let mut known = self.interfaces.clone();
        known.sort_unstable();
        if current == known {
            return false;
        }
        for interface in current.iter().filter(|address| !known.contains(address)) {
            // Already joined, or no multicast on this interface: both harmless.
            let _ = listener.join_multicast_v4(group, *interface);
        }
        match Self::bind(current) {
            Ok(senders) => {
                *self = senders;
                true
            }
            Err(_) => false,
        }
    }
}

async fn run(
    config: DiscoveryConfig,
    listener: UdpSocket,
    mut senders: Senders,
    registry: Arc<Mutex<PeerRegistry>>,
    events: mpsc::UnboundedSender<PeerEvent>,
    stop: CancellationToken,
) {
    let destination = SocketAddr::V4(SocketAddrV4::new(config.group, config.discovery_port));
    let packet = |kind| DiscoveryPacket::new(kind, &config.fingerprint, config.port, &config.device).encode();
    let accepting = config.port.is_some();

    senders.send(&packet(PacketKind::Query), destination).await;
    let mut ticker = tokio::time::interval(config.announce_interval);
    let mut buffer = vec![0u8; MAX_DISCOVERY_PACKET + 1];
    let mut last_answer: Option<Instant> = None;
    loop {
        tokio::select! {
            () = stop.cancelled() => {
                if accepting {
                    senders.send(&packet(PacketKind::Goodbye), destination).await;
                }
                break;
            }
            _ = ticker.tick() => {
                if senders.refresh(&listener, config.group) {
                    // A new network: ask who is there instead of waiting for their next announce.
                    senders.send(&packet(PacketKind::Query), destination).await;
                }
                if accepting {
                    senders.send(&packet(PacketKind::Announce), destination).await;
                }
                let lost = registry.lock().unwrap_or_else(PoisonError::into_inner).prune(Instant::now());
                for event in lost {
                    let _ = events.send(event);
                }
            }
            received = listener.recv_from(&mut buffer) => {
                let Ok((length, from)) = received else { continue };
                let Some(incoming) = DiscoveryPacket::decode(&buffer[..length]) else { continue };
                if incoming.fingerprint == config.fingerprint.as_str() {
                    continue;
                }
                if incoming.kind == PacketKind::Query
                    && accepting
                    && last_answer.is_none_or(|at| at.elapsed() >= MIN_QUERY_ANSWER_INTERVAL)
                {
                    last_answer = Some(Instant::now());
                    senders.send(&packet(PacketKind::Announce), destination).await;
                }
                let event = registry.lock().unwrap_or_else(PoisonError::into_inner).handle(&incoming, from.ip(), Instant::now());
                if let Some(event) = event {
                    let _ = events.send(event);
                }
            }
        }
    }
}

pub(crate) fn ipv4_interfaces() -> Vec<Ipv4Addr> {
    if_addrs::get_if_addrs()
        .unwrap_or_default()
        .into_iter()
        .filter(|interface| !interface.is_loopback())
        .filter_map(|interface| match interface.ip() {
            IpAddr::V4(address) => Some(address),
            IpAddr::V6(_) => None,
        })
        .collect()
}

fn bind_listener(config: &DiscoveryConfig, interfaces: &[Ipv4Addr]) -> Result<UdpSocket> {
    let socket = Socket::new(Domain::IPV4, Type::DGRAM, Some(Protocol::UDP))?;
    // Several FastFile instances (or apps) on one machine must be able to share the port.
    socket.set_reuse_address(true)?;
    #[cfg(all(unix, not(any(target_os = "solaris", target_os = "illumos"))))]
    socket.set_reuse_port(true)?;
    socket.bind(&SocketAddrV4::new(Ipv4Addr::UNSPECIFIED, config.discovery_port).into())?;
    if interfaces.is_empty() {
        socket.join_multicast_v4(&config.group, &Ipv4Addr::UNSPECIFIED)?;
    }
    for interface in interfaces {
        // An interface without multicast support (some VPNs) is skipped, not fatal.
        let _ = socket.join_multicast_v4(&config.group, interface);
    }
    socket.set_nonblocking(true)?;
    Ok(UdpSocket::from_std(socket.into())?)
}

fn bind_sender(interface: Option<Ipv4Addr>) -> Result<UdpSocket> {
    let socket = Socket::new(Domain::IPV4, Type::DGRAM, Some(Protocol::UDP))?;
    let address = interface.unwrap_or(Ipv4Addr::UNSPECIFIED);
    socket.bind(&SocketAddrV4::new(address, 0).into())?;
    if let Some(interface) = interface {
        socket.set_multicast_if_v4(&interface)?;
    }
    socket.set_multicast_ttl_v4(1)?; // Never leave the local network.
    socket.set_multicast_loop_v4(true)?; // Lets two instances on one machine see each other.
    socket.set_nonblocking(true)?;
    Ok(UdpSocket::from_std(socket.into())?)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::messages::DeviceType;

    fn device() -> DeviceInfo {
        DeviceInfo {
            alias: "Laptop".into(),
            device_type: DeviceType::Laptop,
            platform: "linux".into(),
            app_version: "0.1.0".into(),
        }
    }

    fn fingerprint(c: char) -> Fingerprint {
        Fingerprint::parse(&c.to_string().repeat(64)).unwrap()
    }

    #[test]
    fn packets_round_trip_and_garbage_is_ignored() {
        let packet = DiscoveryPacket::new(PacketKind::Query, &fingerprint('b'), None, &device());
        assert_eq!(DiscoveryPacket::decode(&packet.encode()), Some(packet.clone()));
        assert_eq!(DiscoveryPacket::decode(b"not json"), None);
        assert_eq!(DiscoveryPacket::decode(br#"{"protocol":"other"}"#), None);
        let mut bad = packet;
        bad.fingerprint = "zz".into();
        assert_eq!(DiscoveryPacket::decode(&bad.encode()), None);
    }

    #[test]
    fn registry_tracks_found_updated_and_lost() {
        let start = Instant::now();
        let mut registry = PeerRegistry::new(fingerprint('0'), Duration::from_secs(1));
        let address: IpAddr = "10.0.0.2".parse().unwrap();
        let announce = DiscoveryPacket::new(PacketKind::Announce, &fingerprint('a'), Some(4000), &device());

        assert!(matches!(registry.handle(&announce, address, start), Some(PeerEvent::Found(_))));
        assert_eq!(registry.handle(&announce, address, start), None, "nothing changed");
        let moved = DiscoveryPacket { port: Some(4001), ..announce.clone() };
        assert!(matches!(registry.handle(&moved, address, start), Some(PeerEvent::Updated(_))));

        let lost = registry.prune(start + Duration::from_secs(2));
        assert!(matches!(lost.as_slice(), [PeerEvent::Lost(_)]));
        assert_eq!(registry.list().len(), 0);
    }

    #[test]
    fn registry_ignores_itself_queries_and_browsers() {
        let mut registry = PeerRegistry::new(fingerprint('a'), PEER_TTL);
        let now = Instant::now();
        let address: IpAddr = "10.0.0.2".parse().unwrap();
        for packet in [
            DiscoveryPacket::new(PacketKind::Announce, &fingerprint('a'), Some(1), &device()),
            DiscoveryPacket::new(PacketKind::Query, &fingerprint('b'), Some(1), &device()),
            DiscoveryPacket::new(PacketKind::Announce, &fingerprint('c'), None, &device()),
        ] {
            assert_eq!(registry.handle(&packet, address, now), None);
        }
    }

    #[test]
    fn a_flood_of_made_up_devices_is_capped() {
        let mut registry = PeerRegistry::new(fingerprint('0'), PEER_TTL);
        let now = Instant::now();
        let address: IpAddr = "10.0.0.66".parse().unwrap();
        for n in 0..1000u32 {
            let fake = Fingerprint::of(&[&n.to_be_bytes()[..], &[0; 28]].concat().try_into().unwrap());
            let packet = DiscoveryPacket::new(PacketKind::Announce, &fake, Some(4000), &device());
            registry.handle(&packet, address, now);
        }
        assert_eq!(registry.list().len(), MAX_PEERS);
    }

    #[test]
    fn goodbye_removes_a_peer_at_once() {
        let mut registry = PeerRegistry::new(fingerprint('0'), PEER_TTL);
        let now = Instant::now();
        let address: IpAddr = "10.0.0.2".parse().unwrap();
        registry.handle(
            &DiscoveryPacket::new(PacketKind::Announce, &fingerprint('a'), Some(1), &device()),
            address,
            now,
        );
        let goodbye = DiscoveryPacket::new(PacketKind::Goodbye, &fingerprint('a'), Some(1), &device());
        assert!(matches!(registry.handle(&goodbye, address, now), Some(PeerEvent::Lost(_))));
    }
}
