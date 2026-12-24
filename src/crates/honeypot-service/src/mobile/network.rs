//! The address of this PC on the local network, for the phones that come by Wi-Fi.

use std::net::{IpAddr, Ipv4Addr, SocketAddr, UdpSocket};

use if_addrs::Interface;

/// Where the address comes from; the tests have their own.
pub trait Network: Send + Sync + 'static {
    /// `None`: no local network. May block.
    fn address(&self) -> Option<Ipv4Addr>;
}

/// The network cards of this PC.
pub struct Cards;

/// Cards that only lead to virtual machines, containers or a VPN, by a part of their name.
const VIRTUAL: [&str; 11] = [
    "vethernet",
    "virtualbox",
    "vmware",
    "vmnet",
    "docker",
    "wsl",
    "hyper-v",
    "tailscale",
    "zerotier",
    "wireguard",
    "vpn",
];

impl Network for Cards {
    fn address(&self) -> Option<Ipv4Addr> {
        let cards = match if_addrs::get_if_addrs() {
            Ok(cards) => cards,
            Err(error) => {
                tracing::warn!(%error, "the network cards cannot be read");
                return None;
            }
        };
        let cards: Vec<Card> = cards.iter().filter_map(Card::of).collect();
        choose(&cards, way_out())
    }
}

struct Card {
    name: String,
    address: Ipv4Addr,
}

impl Card {
    /// A card a phone could reach: up, on a private network. Never a public address.
    fn of(card: &Interface) -> Option<Self> {
        let IpAddr::V4(address) = card.ip() else {
            return None;
        };
        let usable = card.is_oper_up() && !card.is_p2p() && is_local(address);
        usable.then(|| Self {
            name: card.name.to_ascii_lowercase(),
            address,
        })
    }

    fn is_virtual(&self) -> bool {
        VIRTUAL.iter().any(|word| self.name.contains(word))
    }
}

fn is_local(address: Ipv4Addr) -> bool {
    address.is_private() && !address.is_loopback()
}

/// The card that leads out of this PC is the one the phone shares, unless it is a VPN.
fn choose(cards: &[Card], way_out: Option<Ipv4Addr>) -> Option<Ipv4Addr> {
    let mut real = cards.iter().filter(|card| !card.is_virtual());
    let out = real.clone().find(|card| Some(card.address) == way_out);
    out.or_else(|| real.next()).map(|card| card.address)
}

/// The address this PC would leave from. Nothing is sent: a UDP socket only picks its route.
fn way_out() -> Option<Ipv4Addr> {
    let socket = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0)).ok()?;
    // An address reserved for documentation.
    socket.connect((Ipv4Addr::new(192, 0, 2, 1), 9)).ok()?;
    match socket.local_addr().ok()? {
        SocketAddr::V4(address) => Some(*address.ip()),
        SocketAddr::V6(_) => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn card(name: &str, address: [u8; 4]) -> Card {
        Card {
            name: name.to_ascii_lowercase(),
            address: address.into(),
        }
    }

    #[test]
    fn the_card_that_leads_out_wins_over_the_virtual_ones() {
        let cards = [
            card("vEthernet (WSL)", [172, 20, 0, 1]),
            card("Ethernet 2", [192, 168, 56, 1]),
            card("Wi-Fi", [192, 168, 1, 20]),
        ];
        let wifi = Ipv4Addr::new(192, 168, 1, 20);
        assert_eq!(choose(&cards, Some(wifi)), Some(wifi));
        // A VPN carries everything: the first real card.
        let first = Some(Ipv4Addr::new(192, 168, 56, 1));
        assert_eq!(choose(&cards, Some(Ipv4Addr::new(100, 64, 0, 3))), first);
        assert_eq!(choose(&cards[..1], Some(cards[0].address)), None);
        assert_eq!(choose(&[], None), None);
    }

    #[test]
    fn a_public_address_is_never_opened() {
        assert!(is_local(Ipv4Addr::new(10, 0, 0, 4)));
        for address in [
            [8, 8, 8, 8],
            [127, 0, 0, 1],
            [169, 254, 1, 1],
            [100, 64, 0, 3],
        ] {
            assert!(!is_local(address.into()), "{address:?}");
        }
        assert!(!is_local(Ipv4Addr::UNSPECIFIED));
    }
}
