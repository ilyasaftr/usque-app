//! Mozilla helper: one broker-minted ProxyPass carried over a direct
//! HTTP/2 CONNECT-UDP session to a Fastly server, used only to establish
//! the WARP carrier. The pass is memory-only, destination-locked to the
//! candidate peer chosen by the race, and dropped at switch/drop. It never
//! enters a profile, telemetry, logs or the privileged Agent.
use super::*;
use crate::socket::{LeasedIo, PhysicalSocketPurpose};
use crate::tcp::DialError;
use bytes::{BufMut, Bytes, BytesMut};
use std::net::{IpAddr, SocketAddr};
use std::time::{SystemTime, UNIX_EPOCH};
use tokio::sync::{Mutex, OnceCell, OwnedSemaphorePermit, Semaphore};
use transque_core::endpoint_subscriptions::is_usable_public_endpoint_ip;
use zeroize::Zeroizing;

/// The only port a grant may name. A grant must not redirect a bearer
/// credential to an arbitrary port.
pub const MOZILLA_HELPER_PORT: u16 = 2499;
/// The only hostname shape a grant may name: one label under the Fastly
/// MASQUE suffix, matching the broker and the Agent plan constraint.
const MOZILLA_HOST_SUFFIX: &str = ".m1.fastly-masque.net";
const MAX_PASS_BYTES: usize = 8192;
const MIN_REMAINING_MS: u64 = 60_000;
const MAX_REMAINING_MS: u64 = 3_600_000;
const MAX_DATAGRAM: usize = 65535;
const MAX_CAPSULE_BODY: usize = MAX_DATAGRAM + 16;
/// Concurrent CONNECT-UDP establishments per helper. Live sessions are not
/// slot-bound; they die with their candidate.
const HANDSHAKE_SLOTS: usize = 4;

fn now_unix_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|elapsed| u64::try_from(elapsed.as_millis()).unwrap_or(u64::MAX))
        .unwrap_or(0)
}

/// Why a grant was rejected. Messages are static and secret-free.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error("invalid Mozilla helper grant: {0}")]
pub struct MozillaGrantError(&'static str);

/// A short-lived broker grant for one connection attempt. The pass is
/// zeroized on drop and never shown in `Debug`.
pub struct MozillaGrant {
    pass: Zeroizing<Vec<u8>>,
    host: String,
    port: u16,
    country: String,
    expires_at_unix_ms: u64,
}

impl std::fmt::Debug for MozillaGrant {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("MozillaGrant")
            .field("country", &self.country)
            .field("port", &self.port)
            .field("expires_at_unix_ms", &self.expires_at_unix_ms)
            .finish_non_exhaustive()
    }
}

impl MozillaGrant {
    /// Validate broker material at the trust boundary. Takes ownership of
    /// the pass bytes so the caller retains no copy.
    pub fn new(
        pass: Vec<u8>,
        host: String,
        port: u16,
        country: String,
        expires_at_unix_ms: u64,
    ) -> Result<Self, MozillaGrantError> {
        if pass.is_empty() || pass.len() > MAX_PASS_BYTES {
            return Err(MozillaGrantError("pass length"));
        }
        // Bearer material must be header-safe visible ASCII, no spaces.
        if !pass.iter().all(|byte| (0x21..=0x7e).contains(byte)) {
            return Err(MozillaGrantError("pass encoding"));
        }
        if port != MOZILLA_HELPER_PORT {
            return Err(MozillaGrantError("port"));
        }
        if !valid_mozilla_host(&host) {
            return Err(MozillaGrantError("host"));
        }
        if country.len() != 2 || !country.bytes().all(|byte| byte.is_ascii_uppercase()) {
            return Err(MozillaGrantError("country"));
        }
        let now = now_unix_ms();
        if expires_at_unix_ms <= now.saturating_add(MIN_REMAINING_MS)
            || expires_at_unix_ms > now.saturating_add(MAX_REMAINING_MS)
        {
            return Err(MozillaGrantError("expiry"));
        }
        Ok(Self {
            pass: Zeroizing::new(pass),
            host,
            port,
            country,
            expires_at_unix_ms,
        })
    }

    pub fn country(&self) -> &str {
        &self.country
    }

    /// Grant hostname for the Agent tunnel plan. The pass never leaves
    /// the transport; only this hostname is published to the plan.
    pub fn host(&self) -> &str {
        &self.host
    }

    /// Still usable for a fresh establishment with margin to spare.
    pub(crate) fn usable(&self) -> bool {
        self.expires_at_unix_ms > now_unix_ms().saturating_add(30_000)
    }

    fn bearer(&self) -> Zeroizing<String> {
        // Validated visible ASCII at construction.
        let pass = std::str::from_utf8(&self.pass).unwrap_or_default();
        Zeroizing::new(format!("Bearer {pass}"))
    }
}

/// Canonical public DNS hostname: lowercase labels, at least one dot, no
/// IP literal, no scheme/userinfo/port characters.
fn valid_hostname(host: &str) -> bool {
    if host.is_empty() || host.len() > 253 || !host.contains('.') {
        return false;
    }
    if host.parse::<IpAddr>().is_ok() {
        return false;
    }
    host.split('.').all(|label| {
        !label.is_empty()
            && label.len() <= 63
            && !label.starts_with('-')
            && !label.ends_with('-')
            && label
                .bytes()
                .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-')
    })
}

/// Single label under `*.m1.fastly-masque.net` only. A grant must not
/// redirect its bearer pass to an arbitrary host, however well-formed.
fn valid_mozilla_host(host: &str) -> bool {
    valid_hostname(host)
        && host
            .strip_suffix(MOZILLA_HOST_SUFFIX)
            .is_some_and(|label| !label.is_empty() && !label.contains('.'))
}

/// Public unicast only. The anti-general-proxy lock at admission: even a
/// poisoned candidate list cannot turn the pass into a LAN dialer.
fn public_peer(ip: IpAddr) -> bool {
    match ip.to_canonical() {
        IpAddr::V4(ip) => {
            !ip.is_private()
                && !ip.is_loopback()
                && !ip.is_link_local()
                && !ip.is_multicast()
                && !ip.is_unspecified()
                && !ip.is_broadcast()
                && !ip.is_documentation()
                && ip.octets()[0] != 0
                && !(ip.octets()[0] == 100 && (64..128).contains(&ip.octets()[1]))
        }
        IpAddr::V6(ip) => {
            let segments = ip.segments();
            // Global unicast 2000::/3, excluding documentation 2001:db8::/32.
            segments[0] & 0xe000 == 0x2000 && !(segments[0] == 0x2001 && segments[1] == 0x0db8)
        }
    }
}

/// CONNECT-UDP failure classification. Never carries the pass or host.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum MozillaError {
    AuthRejected(u16),
    DestinationProhibited,
    HttpStatus(u16),
    CapsuleProtocolMissing,
    CapsuleTooLarge(usize),
    DatagramTooLarge(usize),
    ExtendedConnectNotEnabled,
    AlpnMismatch,
    Closed,
}

fn classify_response(
    status: u16,
    capsule_protocol: Option<&str>,
    proxy_status: Option<&str>,
) -> Result<(), MozillaError> {
    if (200..300).contains(&status) {
        return if capsule_protocol == Some("?1") {
            Ok(())
        } else {
            Err(MozillaError::CapsuleProtocolMissing)
        };
    }
    if matches!(status, 401 | 403 | 407) {
        return Err(MozillaError::AuthRejected(status));
    }
    if status == 502
        && proxy_status.is_some_and(|value| value.contains("destination_ip_prohibited"))
    {
        return Err(MozillaError::DestinationProhibited);
    }
    Err(MozillaError::HttpStatus(status))
}

impl From<MozillaError> for DialError {
    fn from(error: MozillaError) -> Self {
        match error {
            MozillaError::AuthRejected(status) | MozillaError::HttpStatus(status) => {
                DialError::Rejected(status)
            }
            MozillaError::DatagramTooLarge(_) => DialError::InvalidTarget,
            MozillaError::CapsuleTooLarge(_)
            | MozillaError::CapsuleProtocolMissing
            | MozillaError::ExtendedConnectNotEnabled
            | MozillaError::AlpnMismatch
            | MozillaError::DestinationProhibited => DialError::Protocol,
            MozillaError::Closed => DialError::Closed,
        }
    }
}

// --- HTTP Datagram capsule codec (RFC 9297/9298/9000), pure bytes. ---

fn put_varint(out: &mut BytesMut, value: u64) {
    if value < 1 << 6 {
        out.put_u8(value as u8);
    } else if value < 1 << 14 {
        out.put_u16((value as u16) | 0x4000);
    } else if value < 1 << 30 {
        out.put_u32((value as u32) | 0x8000_0000);
    } else {
        out.put_u64(value | 0xc000_0000_0000_0000);
    }
}

fn get_varint(buf: &[u8]) -> Option<(u64, usize)> {
    let first = *buf.first()?;
    let len = 1usize << (first >> 6);
    if buf.len() < len {
        return None;
    }
    let mut value = u64::from(first & 0x3f);
    for byte in &buf[1..len] {
        value = (value << 8) | u64::from(*byte);
    }
    Some((value, len))
}

fn encode_datagram(payload: &[u8], out: &mut BytesMut) {
    debug_assert!(payload.len() <= MAX_DATAGRAM);
    put_varint(out, 0); // capsule type DATAGRAM
    put_varint(out, (1 + payload.len()) as u64); // context varint + payload
    put_varint(out, 0); // context ID 0 (RFC 9298 section 5)
    out.put_slice(payload);
}

#[derive(Default)]
struct CapsuleDecoder {
    buf: BytesMut,
}

impl CapsuleDecoder {
    fn feed(&mut self, data: &[u8]) {
        self.buf.extend_from_slice(data);
    }

    /// Next complete DATAGRAM payload; skips unknown capsule types and
    /// non-zero context IDs. `Ok(None)` needs more DATA.
    fn next_datagram(&mut self) -> Result<Option<Bytes>, MozillaError> {
        loop {
            let Some((kind, n1)) = get_varint(&self.buf) else {
                return Ok(None);
            };
            let Some((size, n2)) = get_varint(&self.buf[n1..]) else {
                return Ok(None);
            };
            let size = usize::try_from(size).unwrap_or(usize::MAX);
            if size > MAX_CAPSULE_BODY {
                return Err(MozillaError::CapsuleTooLarge(size));
            }
            let end = n1 + n2 + size;
            if self.buf.len() < end {
                return Ok(None);
            }
            let mut frame = self.buf.split_to(end);
            let body = frame.split_off(n1 + n2);
            if kind != 0 {
                continue;
            }
            let Some((context, n3)) = get_varint(&body) else {
                continue;
            };
            if context != 0 {
                continue;
            }
            let mut body = body;
            let _ = body.split_to(n3);
            return Ok(Some(body.freeze()));
        }
    }
}

/// RFC 9298 section 3 default template; percent-encode every
/// non-unreserved byte of each segment (IPv6 colons become %3A).
fn connect_udp_path(host: &str, port: u16) -> String {
    fn segment(value: &str) -> String {
        value
            .bytes()
            .map(|byte| match byte {
                b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'.' | b'_' | b'~' => {
                    (byte as char).to_string()
                }
                _ => format!("%{byte:02X}"),
            })
            .collect()
    }
    format!(
        "/.well-known/masque/udp/{}/{}/",
        segment(host),
        segment(&port.to_string())
    )
}

// --- Helper / channel ---

/// Shared by the endpoint candidates of one Smart Mozilla attempt.
pub(crate) struct MozillaHelper {
    grant: Arc<MozillaGrant>,
    protector: Arc<dyn SocketProtector>,
    dns: Arc<dyn SocketProtector>,
    generation: Option<u64>,
    slots: Arc<Semaphore>,
    resolved: OnceCell<Vec<SocketAddr>>,
}

impl MozillaHelper {
    pub(crate) fn new(
        grant: Arc<MozillaGrant>,
        protector: Arc<dyn SocketProtector>,
        dns: Arc<dyn SocketProtector>,
        generation: Option<u64>,
    ) -> Self {
        Self {
            grant,
            protector,
            dns,
            generation,
            slots: Arc::new(Semaphore::new(HANDSHAKE_SLOTS)),
            resolved: OnceCell::new(),
        }
    }

    pub(crate) fn permits(&self, peer: SocketAddr) -> bool {
        self.grant.usable() && public_peer(peer.ip())
    }

    /// Cap concurrent establishments. Acquired before the caller's 8s
    /// establishment deadline starts, so queued candidates do not burn it.
    pub(crate) async fn acquire(&self) -> OwnedSemaphorePermit {
        self.slots
            .clone()
            .acquire_owned()
            .await
            .expect("handshake semaphore is never closed")
    }

    async fn server_addresses(&self) -> Result<Vec<SocketAddr>, DialError> {
        let grant = &self.grant;
        let protector = &self.protector;
        let dns = &self.dns;
        let generation = self.generation.unwrap_or_default();
        let addresses = self
            .resolved
            .get_or_try_init(|| async {
                let resolved = Box::pin(crate::split_dns::resolve_region_host(&**dns, &grant.host, grant.port))
                    .await
                    .map_err(|error| { tracing::warn!(error = %error, "Mozilla helper hostname resolution failed"); DialError::Network })?;
                // Same public predicate the Agent validates the candidate
                // batch with: one non-public answer would reject it whole.
                let public: Vec<SocketAddr> = resolved
                    .into_iter()
                    .filter(|address| {
                        address.port() == grant.port
                            && is_usable_public_endpoint_ip(address.ip())
                    })
                    .collect();
                if public.is_empty() {
                    return Err(DialError::Network);
                }
                // Agent candidate batch cap is 16 per family.
                let mut v4 = 0usize;
                let mut v6 = 0usize;
                let public: Vec<SocketAddr> = public.into_iter().filter(|a| {
                    let n = if a.is_ipv4() { &mut v4 } else { &mut v6 };
                    *n += 1; *n <= 16
                }).collect();
                // Publish the finite candidate set to the Agent before any
                // prepare_tcp: under TUN the RegionHelper socket is denied
                // until these exact addresses are authorized for the grant
                // hostname on this generation.
                protector
                    .authorize_region_hostname_candidates(&grant.host, &public, generation)
                    .await
                    .map_err(|error| { tracing::warn!(error = %error, candidates = public.len(), "Mozilla helper candidate authorization failed"); DialError::Network })?;
                Ok(public)
            })
            .await?;
        Ok(addresses.clone())
    }

    /// Open one CONNECT-UDP session whose target is fixed to `peer` by
    /// construction. There is no per-datagram target anywhere below.
    pub(crate) async fn open_channel(&self, peer: SocketAddr) -> Result<MozillaChannel, DialError> {
        if !self.permits(peer) {
            return Err(DialError::InvalidTarget);
        }
        let mut last = DialError::Closed;
        for server in self.server_addresses().await? {
            match self.connect(server, peer).await {
                Ok(channel) => return Ok(channel),
                Err(error) => last = error,
            }
        }
        Err(last)
    }

    async fn connect(
        &self,
        server: SocketAddr,
        peer: SocketAddr,
    ) -> Result<MozillaChannel, DialError> {
        let generation = self.generation.unwrap_or_default();
        let (socket, lease) = self
            .protector
            .prepare_tcp(server, PhysicalSocketPurpose::RegionHelper, generation)
            .await
            .map_err(|error| {
                tracing::warn!(error = %error, "Mozilla helper socket preparation failed");
                DialError::Network
            })?;
        if lease.generation() != Some(generation) {
            return Err(DialError::Closed);
        }
        let tcp = socket
            .connect(server)
            .await
            .map_err(|_| DialError::Closed)?;
        let _ = tcp.set_nodelay(true);

        // TLS verified against WebPKI roots, SNI = grant host, ALPN h2 only.
        let mut config =
            crate::rustls_provider::webpki_client_config().map_err(|_| DialError::Protocol)?;
        config.alpn_protocols = vec![b"h2".to_vec()];
        let server_name = rustls::pki_types::ServerName::try_from(self.grant.host.clone())
            .map_err(|_| DialError::InvalidTarget)?;
        let tls = tokio_rustls::TlsConnector::from(Arc::new(config))
            .connect(server_name, tcp)
            .await
            .map_err(|_| DialError::Closed)?;
        if tls.get_ref().1.alpn_protocol() != Some(b"h2") {
            return Err(MozillaError::AlpnMismatch.into());
        }
        let io = LeasedIo::new(tls, lease);

        let mut builder = h2::client::Builder::new();
        builder
            .initial_window_size(256 * 1024)
            .initial_connection_window_size(1024 * 1024)
            .enable_push(false);
        let (send, connection) = builder.handshake(io).await.map_err(|_| DialError::Closed)?;
        let driver = tokio::spawn(async move {
            let _ = connection.await;
        });
        self.open_stream(send, driver, peer).await
    }

    async fn open_stream(
        &self,
        send: h2::client::SendRequest<Bytes>,
        driver: tokio::task::JoinHandle<()>,
        peer: SocketAddr,
    ) -> Result<MozillaChannel, DialError> {
        // RFC 8441: wait for SETTINGS_ENABLE_CONNECT_PROTOCOL, bounded by
        // the caller's establishment deadline.
        let settings_deadline = tokio::time::Instant::now() + Duration::from_secs(5);
        while !send.is_extended_connect_protocol_enabled() {
            if driver.is_finished() || tokio::time::Instant::now() >= settings_deadline {
                driver.abort();
                return Err(MozillaError::ExtendedConnectNotEnabled.into());
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        let mut auth =
            http::HeaderValue::from_str(&self.grant.bearer()).map_err(|_| DialError::Protocol)?;
        auth.set_sensitive(true);
        let uri: http::Uri = format!(
            "https://{}:{}{}",
            self.grant.host,
            self.grant.port,
            connect_udp_path(&peer.ip().to_string(), peer.port())
        )
        .parse()
        .map_err(|_| DialError::InvalidTarget)?;
        let mut request = http::Request::builder()
            .method(http::Method::CONNECT)
            .uri(uri)
            .header("capsule-protocol", "?1")
            .header("proxy-authorization", auth)
            .header(
                "user-agent",
                concat!("Transque/", env!("CARGO_PKG_VERSION")),
            )
            .body(())
            .map_err(|_| DialError::Protocol)?;
        request
            .extensions_mut()
            .insert(h2::ext::Protocol::from_static("connect-udp"));
        let mut ready = send.ready().await.map_err(|_| DialError::Closed)?;
        let (response, send_stream) = ready
            .send_request(request, false)
            .map_err(|_| DialError::Closed)?;
        let response = response.await.map_err(|_| DialError::Closed)?;
        let header = |name: &str| {
            response
                .headers()
                .get(name)
                .and_then(|value| value.to_str().ok())
        };
        if let Err(error) = classify_response(
            response.status().as_u16(),
            header("capsule-protocol"),
            header("proxy-status"),
        ) {
            driver.abort();
            return Err(error.into());
        }
        let (_head, recv_stream) = response.into_parts();
        Ok(MozillaChannel {
            send: Mutex::new(send_stream),
            recv: Mutex::new(RecvState {
                stream: recv_stream,
                decoder: CapsuleDecoder::default(),
                pending_release: 0,
            }),
            driver: Some(driver),
        })
    }
}

struct RecvState {
    stream: h2::RecvStream,
    decoder: CapsuleDecoder,
    pending_release: usize,
}

/// One CONNECT-UDP session to one fixed peer. Retains no pass.
pub(crate) struct MozillaChannel {
    send: Mutex<h2::SendStream<Bytes>>,
    recv: Mutex<RecvState>,
    driver: Option<tokio::task::JoinHandle<()>>,
}

impl MozillaChannel {
    pub(crate) async fn send(&self, payload: &[u8]) -> Result<(), DialError> {
        if payload.len() > MAX_DATAGRAM {
            return Err(MozillaError::DatagramTooLarge(payload.len()).into());
        }
        let mut buf = BytesMut::with_capacity(payload.len() + 16);
        encode_datagram(payload, &mut buf);
        let mut data = buf.freeze();
        let mut send = self.send.lock().await;
        while !data.is_empty() {
            send.reserve_capacity(data.len());
            let capacity = std::future::poll_fn(|context| send.poll_capacity(context))
                .await
                .ok_or(DialError::Closed)?
                .map_err(|_| DialError::Closed)?;
            let chunk = capacity.min(data.len());
            if chunk == 0 {
                continue;
            }
            send.send_data(data.split_to(chunk), false)
                .map_err(|_| DialError::Closed)?;
        }
        Ok(())
    }

    pub(crate) async fn receive(&self) -> Result<Bytes, DialError> {
        let mut recv = self.recv.lock().await;
        loop {
            match recv.decoder.next_datagram() {
                Ok(Some(datagram)) => {
                    if recv.pending_release > 0 {
                        let release = std::mem::take(&mut recv.pending_release);
                        let _ = recv.stream.flow_control().release_capacity(release);
                    }
                    return Ok(datagram);
                }
                Ok(None) => {}
                Err(error) => return Err(error.into()),
            }
            match recv.stream.data().await {
                Some(Ok(data)) => {
                    recv.pending_release += data.len();
                    recv.decoder.feed(&data);
                }
                Some(Err(_)) => return Err(DialError::Closed),
                None => return Err(DialError::Closed),
            }
        }
    }

    /// Bounded graceful close for switch-to-local; never blocks migration
    /// on a dying proxy connection.
    pub(crate) async fn shutdown(&mut self) {
        self.send.get_mut().send_reset(h2::Reason::CANCEL);
        if let Some(driver) = self.driver.take() {
            driver.abort();
            let _ = tokio::time::timeout(Duration::from_millis(500), driver).await;
        }
    }
}

impl Drop for MozillaChannel {
    fn drop(&mut self) {
        if let Some(driver) = self.driver.take() {
            driver.abort();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn grant(
        pass: &[u8],
        host: &str,
        port: u16,
        country: &str,
        expiry: u64,
    ) -> Result<MozillaGrant, MozillaGrantError> {
        MozillaGrant::new(pass.to_vec(), host.into(), port, country.into(), expiry)
    }

    #[test]
    fn grant_validation_pins_port_host_country_and_expiry() {
        let expiry = now_unix_ms() + 601_000;
        let host = "wsat188.m1.fastly-masque.net";
        assert!(grant(b"pass", host, 2499, "JP", expiry).is_ok());
        assert!(grant(b"pass", "good-6.m1.fastly-masque.net", 2499, "JP", expiry).is_ok());
        assert!(grant(b"", host, 2499, "JP", expiry).is_err());
        assert!(grant(b"has space", host, 2499, "JP", expiry).is_err());
        assert!(grant(b"pass", host, 443, "JP", expiry).is_err());
        // Host is pinned to a single label under *.m1.fastly-masque.net.
        for denied in [
            "helper.example.net",
            "m1.fastly-masque.net",
            "a.b.m1.fastly-masque.net",
            "wsat188.m1.fastly-masque.net.evil.example",
            "evil-m1.fastly-masque.net",
            "wsat188.m1.fastly-masque.net.",
            "WSAT188.m1.fastly-masque.net",
            "-wsat188.m1.fastly-masque.net",
            "wsat188-.m1.fastly-masque.net",
            "203.0.113.1",
            "localhost",
        ] {
            assert!(
                grant(b"pass", denied, 2499, "JP", expiry).is_err(),
                "{denied}"
            );
        }
        assert!(grant(b"pass", host, 2499, "jp", expiry).is_err());
        assert!(grant(b"pass", host, 2499, "JP", now_unix_ms()).is_err());
        assert!(grant(b"pass", host, 2499, "JP", now_unix_ms() + 7_200_000).is_err());
        let rendered = format!(
            "{:?}",
            grant(b"secret-pass", host, 2499, "JP", expiry).unwrap()
        );
        assert!(!rendered.contains("secret-pass"));
        assert!(!rendered.contains("wsat188"));
    }

    #[test]
    fn capsule_codec_round_trips_across_every_split() {
        let mut wire = BytesMut::new();
        encode_datagram(b"first", &mut wire);
        encode_datagram(&[7u8; 1200], &mut wire);
        let wire = wire.freeze();
        for split in 0..=wire.len() {
            let mut decoder = CapsuleDecoder::default();
            decoder.feed(&wire[..split]);
            let mut got = Vec::new();
            while let Some(datagram) = decoder.next_datagram().unwrap() {
                got.push(datagram);
            }
            decoder.feed(&wire[split..]);
            while let Some(datagram) = decoder.next_datagram().unwrap() {
                got.push(datagram);
            }
            assert_eq!(got.len(), 2, "split {split}");
            assert_eq!(&got[0][..], b"first");
            assert_eq!(got[1].len(), 1200);
        }
    }

    #[test]
    fn capsule_codec_skips_unknown_and_rejects_oversized() {
        let mut wire = BytesMut::new();
        put_varint(&mut wire, 0x21); // unknown capsule type
        put_varint(&mut wire, 3);
        wire.put_slice(b"abc");
        // DATAGRAM capsule with non-zero context ID is dropped.
        put_varint(&mut wire, 0);
        put_varint(&mut wire, 4);
        put_varint(&mut wire, 9);
        wire.put_slice(b"xyz");
        encode_datagram(b"kept", &mut wire);
        let mut decoder = CapsuleDecoder::default();
        decoder.feed(&wire);
        assert_eq!(&decoder.next_datagram().unwrap().unwrap()[..], b"kept");

        let mut oversized = BytesMut::new();
        put_varint(&mut oversized, 0);
        put_varint(&mut oversized, (MAX_CAPSULE_BODY + 1) as u64);
        let mut decoder = CapsuleDecoder::default();
        decoder.feed(&oversized);
        assert!(matches!(
            decoder.next_datagram(),
            Err(MozillaError::CapsuleTooLarge(_))
        ));
    }

    #[test]
    fn connect_udp_path_percent_encodes_segments() {
        assert_eq!(
            connect_udp_path("162.159.198.1", 443),
            "/.well-known/masque/udp/162.159.198.1/443/"
        );
        assert_eq!(
            connect_udp_path("2606:4700::1", 443),
            "/.well-known/masque/udp/2606%3A4700%3A%3A1/443/"
        );
    }

    #[test]
    fn response_classification_separates_auth_destination_and_capsule() {
        assert!(classify_response(200, Some("?1"), None).is_ok());
        assert_eq!(
            classify_response(200, None, None),
            Err(MozillaError::CapsuleProtocolMissing)
        );
        assert_eq!(
            classify_response(407, None, None),
            Err(MozillaError::AuthRejected(407))
        );
        assert_eq!(
            classify_response(502, None, Some("proxy; error=destination_ip_prohibited")),
            Err(MozillaError::DestinationProhibited)
        );
        assert_eq!(
            classify_response(502, None, Some("proxy; error=dns_error")),
            Err(MozillaError::HttpStatus(502))
        );
    }

    #[test]
    fn peer_lock_admits_public_unicast_only() {
        assert!(public_peer("162.159.198.1".parse().unwrap()));
        assert!(public_peer("2606:4700:4700::1111".parse().unwrap()));
        for denied in [
            "127.0.0.1",
            "10.0.0.1",
            "192.168.1.1",
            "169.254.1.1",
            "100.64.0.1",
            "224.0.0.1",
            "0.0.0.0",
            "::1",
            "fe80::1",
            "fd00::1",
            "2001:db8::1",
        ] {
            assert!(!public_peer(denied.parse().unwrap()), "{denied}");
        }
    }
}
