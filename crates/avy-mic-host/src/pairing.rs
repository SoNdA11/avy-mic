//! Pairing links that transfer address and token to the Android app.

use std::net::{IpAddr, Ipv4Addr, SocketAddr, UdpSocket};

use avy_mic_protocol::SessionToken;
use qrcode::QrCode;
use qrcode::render::{svg, unicode};

/// Everything a phone needs to connect.
///
/// The link contains the session token: whoever sees it can stream to this
/// host while the token is in use.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Pairing {
    /// Address the phone should connect to.
    pub address: SocketAddr,
    /// Link understood by the Android app.
    pub uri: String,
}

impl Pairing {
    /// Builds the link for a receiver bound to `listen`.
    ///
    /// For wildcard addresses the interface of the default route is used.
    /// Returns `None` when the receiver is only reachable from this machine.
    pub fn new(listen: SocketAddr, token: &SessionToken) -> Option<Self> {
        let ip = if listen.ip().is_unspecified() {
            lan_address()?
        } else {
            listen.ip()
        };
        if ip.is_loopback() {
            return None;
        }
        let address = SocketAddr::new(ip, listen.port());
        let uri = format!(
            "avymic://pair?host={ip}&port={}&token={}",
            address.port(),
            token.to_hex()
        );
        Some(Self { address, uri })
    }

    /// Renders the link as an SVG QR code.
    pub fn qr_svg(&self) -> Option<String> {
        let code = QrCode::new(&self.uri).ok()?;
        Some(code.render::<svg::Color>().min_dimensions(240, 240).build())
    }

    /// Renders the link as a QR code for dark terminals.
    pub fn qr_text(&self) -> Option<String> {
        let code = QrCode::new(&self.uri).ok()?;
        Some(
            code.render::<unicode::Dense1x2>()
                .dark_color(unicode::Dense1x2::Light)
                .light_color(unicode::Dense1x2::Dark)
                .build(),
        )
    }
}

/// Address of the interface used for outgoing traffic. Connecting a UDP
/// socket only selects a route; nothing is sent.
fn lan_address() -> Option<IpAddr> {
    let socket = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0)).ok()?;
    socket.connect((Ipv4Addr::new(192, 0, 2, 1), 9)).ok()?;
    let ip = socket.local_addr().ok()?.ip();
    (!ip.is_unspecified()).then_some(ip)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn link_contains_address_and_token_and_renders() {
        let token = SessionToken::from_bytes([0xab; 32]);
        let pairing = Pairing::new("192.0.2.7:47800".parse().unwrap(), &token).unwrap();
        assert_eq!(
            pairing.uri,
            format!(
                "avymic://pair?host=192.0.2.7&port=47800&token={}",
                "ab".repeat(32)
            )
        );
        assert!(pairing.qr_svg().unwrap().contains("<svg"));
        assert!(pairing.qr_text().unwrap().lines().count() > 10);
    }

    #[test]
    fn loopback_receivers_cannot_be_paired() {
        let token = SessionToken::from_bytes([1; 32]);
        assert_eq!(Pairing::new("127.0.0.1:1".parse().unwrap(), &token), None);
    }
}
