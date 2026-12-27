//! Bounded handshake rate limiting and accepted-handshake replay cache.

use std::collections::VecDeque;
use std::net::{IpAddr, SocketAddr};
use std::time::Instant;

use avy_mic_protocol::{ACCEPT_PACKET_LEN, NONCE_LEN};

/// Handshake anti-abuse limits for a [`crate::StreamReceiver`].
///
/// Defaults allow the client's 200 ms `HELLO` retries within its 3 s handshake
/// timeout while bounding work caused by invalid, replayed or spoofed hello
/// floods.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HandshakeLimits {
    /// Maximum burst of hello datagrams accepted per source IP address.
    pub per_peer_burst: u32,
    /// Sustained hello datagrams per second accepted per source IP address.
    pub per_peer_per_second: u32,
    /// Maximum burst of authenticated handshakes across all sources.
    pub global_burst: u32,
    /// Sustained authenticated handshakes per second across all sources.
    pub global_per_second: u32,
    /// Maximum source IP entries retained for per-peer limiting.
    pub max_peers: usize,
    /// Maximum accepted handshakes retained for replay rejection and
    /// idempotent retransmission.
    pub replay_cache: usize,
}

impl Default for HandshakeLimits {
    fn default() -> Self {
        Self {
            per_peer_burst: 8,
            per_peer_per_second: 4,
            global_burst: 64,
            global_per_second: 16,
            max_peers: 32,
            replay_cache: 64,
        }
    }
}

impl HandshakeLimits {
    pub(crate) fn validate(&self) -> Result<(), &'static str> {
        if self.per_peer_burst == 0 || self.per_peer_per_second == 0 {
            return Err("handshake per-peer limits must be non-zero");
        }
        if self.global_burst == 0 || self.global_per_second == 0 {
            return Err("handshake global limits must be non-zero");
        }
        if self.max_peers == 0 {
            return Err("handshake peer table size must be non-zero");
        }
        if self.replay_cache == 0 {
            return Err("handshake replay cache size must be non-zero");
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Copy)]
struct TokenBucket {
    capacity: f64,
    replenish_per_second: f64,
    tokens: f64,
    updated: Instant,
}

impl TokenBucket {
    fn new(now: Instant, burst: u32, per_second: u32) -> Self {
        Self {
            capacity: f64::from(burst),
            replenish_per_second: f64::from(per_second),
            tokens: f64::from(burst),
            updated: now,
        }
    }

    fn refill(&mut self, now: Instant) {
        let elapsed = now.saturating_duration_since(self.updated).as_secs_f64();
        if elapsed > 0.0 {
            self.tokens = (self.tokens + elapsed * self.replenish_per_second).min(self.capacity);
            self.updated = now;
        }
    }

    fn take(&mut self, now: Instant) -> bool {
        self.refill(now);
        let allowed = self.tokens >= 1.0;
        if allowed {
            self.tokens -= 1.0;
        }
        allowed
    }
}

#[derive(Debug, Clone, Copy)]
struct PeerBucket {
    ip: IpAddr,
    last_seen: Instant,
    bucket: TokenBucket,
}

struct HandshakeRateLimiter {
    limits: HandshakeLimits,
    global: TokenBucket,
    peers: Vec<PeerBucket>,
}

impl HandshakeRateLimiter {
    fn new(limits: HandshakeLimits, now: Instant) -> Self {
        Self {
            limits,
            global: TokenBucket::new(now, limits.global_burst, limits.global_per_second),
            peers: Vec::with_capacity(limits.max_peers),
        }
    }

    /// Charges one datagram to its source address. Runs before authentication.
    fn allow_peer(&mut self, ip: IpAddr, now: Instant) -> bool {
        let slot = self.peer_slot(ip, now);
        let peer = &mut self.peers[slot];
        let allowed = peer.bucket.take(now);
        if allowed {
            peer.last_seen = now;
        }
        allowed
    }

    /// Charges one key agreement to the shared budget. Runs only for
    /// authenticated hellos, so forged packets cannot exhaust it.
    fn allow_global(&mut self, now: Instant) -> bool {
        self.global.take(now)
    }

    fn peer_slot(&mut self, ip: IpAddr, now: Instant) -> usize {
        if let Some(index) = self.peers.iter().position(|entry| entry.ip == ip) {
            return index;
        }
        let bucket = TokenBucket::new(
            now,
            self.limits.per_peer_burst,
            self.limits.per_peer_per_second,
        );
        if self.peers.len() < self.limits.max_peers {
            self.peers.push(PeerBucket {
                ip,
                last_seen: now,
                bucket,
            });
            return self.peers.len() - 1;
        }
        let mut victim = 0;
        for (index, entry) in self.peers.iter().enumerate() {
            if entry.last_seen < self.peers[victim].last_seen {
                victim = index;
            }
        }
        self.peers[victim] = PeerBucket {
            ip,
            last_seen: now,
            bucket,
        };
        victim
    }
}

/// Result of checking a validated hello against the accepted-handshake cache.
pub(crate) enum CachedHello {
    /// Same address retransmitted an accepted hello; resend this accept.
    Retransmit {
        accept_packet: [u8; ACCEPT_PACKET_LEN],
    },
    /// Another address replayed an accepted hello; reject it.
    Replay,
}

#[derive(Debug, Clone, Copy)]
struct AcceptedHandshake {
    client_nonce: [u8; NONCE_LEN],
    peer: SocketAddr,
    accept_packet: [u8; ACCEPT_PACKET_LEN],
}

struct HandshakeCache {
    capacity: usize,
    entries: VecDeque<AcceptedHandshake>,
}

impl HandshakeCache {
    fn new(capacity: usize) -> Self {
        Self {
            capacity,
            entries: VecDeque::with_capacity(capacity),
        }
    }

    fn lookup(&self, client_nonce: &[u8; NONCE_LEN], peer: SocketAddr) -> Option<CachedHello> {
        let entry = self
            .entries
            .iter()
            .find(|entry| &entry.client_nonce == client_nonce)?;
        if entry.peer == peer {
            Some(CachedHello::Retransmit {
                accept_packet: entry.accept_packet,
            })
        } else {
            Some(CachedHello::Replay)
        }
    }

    fn insert(
        &mut self,
        client_nonce: [u8; NONCE_LEN],
        peer: SocketAddr,
        accept_packet: [u8; ACCEPT_PACKET_LEN],
    ) {
        if self.entries.len() == self.capacity {
            self.entries.pop_front();
        }
        self.entries.push_back(AcceptedHandshake {
            client_nonce,
            peer,
            accept_packet,
        });
    }
}

/// Receiver-side handshake admission state with bounded memory.
pub(crate) struct HandshakeGuard {
    limiter: HandshakeRateLimiter,
    cache: HandshakeCache,
}

impl HandshakeGuard {
    pub(crate) fn new(limits: HandshakeLimits, now: Instant) -> Self {
        Self {
            limiter: HandshakeRateLimiter::new(limits, now),
            cache: HandshakeCache::new(limits.replay_cache),
        }
    }

    pub(crate) fn allow_peer(&mut self, peer: SocketAddr, now: Instant) -> bool {
        self.limiter.allow_peer(peer.ip(), now)
    }

    pub(crate) fn allow_global(&mut self, now: Instant) -> bool {
        self.limiter.allow_global(now)
    }

    pub(crate) fn cached(
        &self,
        client_nonce: &[u8; NONCE_LEN],
        peer: SocketAddr,
    ) -> Option<CachedHello> {
        self.cache.lookup(client_nonce, peer)
    }

    pub(crate) fn record(
        &mut self,
        client_nonce: [u8; NONCE_LEN],
        peer: SocketAddr,
        accept_packet: [u8; ACCEPT_PACKET_LEN],
    ) {
        self.cache.insert(client_nonce, peer, accept_packet);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::{Ipv4Addr, SocketAddrV4};
    use std::time::Duration;

    fn limits(
        per_peer_burst: u32,
        per_peer_per_second: u32,
        global_burst: u32,
        global_per_second: u32,
        max_peers: usize,
        replay_cache: usize,
    ) -> HandshakeLimits {
        HandshakeLimits {
            per_peer_burst,
            per_peer_per_second,
            global_burst,
            global_per_second,
            max_peers,
            replay_cache,
        }
    }

    #[test]
    fn token_bucket_enforces_burst_and_refills_over_time() {
        let base = Instant::now();
        let mut limiter = HandshakeRateLimiter::new(limits(2, 1, 10, 10, 4, 4), base);
        let ip: IpAddr = Ipv4Addr::LOCALHOST.into();

        assert!(limiter.allow_peer(ip, base));
        assert!(limiter.allow_peer(ip, base));
        assert!(!limiter.allow_peer(ip, base));
        assert!(!limiter.allow_peer(ip, base + Duration::from_millis(500)));
        assert!(limiter.allow_peer(ip, base + Duration::from_secs(1)));
        assert!(!limiter.allow_peer(ip, base + Duration::from_secs(1)));
        assert!(limiter.allow_peer(ip, base + Duration::from_secs(2)));
    }

    #[test]
    fn global_budget_is_independent_from_unauthenticated_traffic() {
        let base = Instant::now();
        let mut limiter = HandshakeRateLimiter::new(limits(8, 8, 2, 1, 4, 4), base);
        for last in 1..=200 {
            limiter.allow_peer(Ipv4Addr::new(192, 0, 2, last).into(), base);
        }
        assert!(limiter.allow_global(base));
        assert!(limiter.allow_global(base));
        assert!(!limiter.allow_global(base));
        assert!(limiter.allow_global(base + Duration::from_secs(1)));
    }

    #[test]
    fn peer_table_evicts_least_recently_seen_and_stays_bounded() {
        let base = Instant::now();
        let mut limiter = HandshakeRateLimiter::new(limits(1, 10, 100, 100, 2, 4), base);
        let first: IpAddr = Ipv4Addr::new(192, 0, 2, 1).into();
        let second: IpAddr = Ipv4Addr::new(192, 0, 2, 2).into();
        let third: IpAddr = Ipv4Addr::new(192, 0, 2, 3).into();

        assert!(limiter.allow_peer(first, base));
        assert!(limiter.allow_peer(second, base + Duration::from_millis(10)));
        // Refill the first bucket so the second is the least recently used.
        assert!(limiter.allow_peer(first, base + Duration::from_millis(110)));
        assert!(limiter.allow_peer(third, base + Duration::from_millis(120)));

        assert_eq!(limiter.peers.len(), 2);
        assert!(limiter.peers.iter().any(|entry| entry.ip == first));
        assert!(limiter.peers.iter().any(|entry| entry.ip == third));
    }

    #[test]
    fn cache_serves_retransmit_and_rejects_replay_from_another_peer() {
        let mut cache = HandshakeCache::new(2);
        let peer_a = SocketAddr::V4(SocketAddrV4::new(Ipv4Addr::LOCALHOST, 4000));
        let peer_b = SocketAddr::V4(SocketAddrV4::new(Ipv4Addr::LOCALHOST, 4001));
        let nonce_a = [0x11; NONCE_LEN];
        let nonce_b = [0x22; NONCE_LEN];
        let nonce_c = [0x33; NONCE_LEN];
        let accept_a = [0xaa; ACCEPT_PACKET_LEN];
        let accept_b = [0xbb; ACCEPT_PACKET_LEN];

        cache.insert(nonce_a, peer_a, accept_a);
        assert!(matches!(
            cache.lookup(&nonce_a, peer_a),
            Some(CachedHello::Retransmit { accept_packet }) if accept_packet == accept_a
        ));
        assert!(matches!(
            cache.lookup(&nonce_a, peer_b),
            Some(CachedHello::Replay)
        ));
        assert!(cache.lookup(&nonce_b, peer_a).is_none());

        cache.insert(nonce_b, peer_a, accept_b);
        cache.insert(nonce_c, peer_a, accept_b);
        assert!(cache.lookup(&nonce_a, peer_a).is_none());
        assert!(matches!(
            cache.lookup(&nonce_b, peer_a),
            Some(CachedHello::Retransmit { .. })
        ));
    }

    #[test]
    fn limits_reject_zero_values() {
        assert!(HandshakeLimits::default().validate().is_ok());
        assert!(limits(0, 1, 1, 1, 1, 1).validate().is_err());
        assert!(limits(1, 0, 1, 1, 1, 1).validate().is_err());
        assert!(limits(1, 1, 0, 1, 1, 1).validate().is_err());
        assert!(limits(1, 1, 1, 0, 1, 1).validate().is_err());
        assert!(limits(1, 1, 1, 1, 0, 1).validate().is_err());
        assert!(limits(1, 1, 1, 1, 1, 0).validate().is_err());
    }
}
