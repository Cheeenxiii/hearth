//! Waking a computer that sleeps, with a packet that its network card knows (Wake-on-LAN).

use std::net::{Ipv4Addr, UdpSocket};

use crate::Result;
use crate::discovery::networks;

/// The discard service, which nothing answers: only the card reads the packet.
const PORT: u16 = 9;

/// Sends the packet on each network of the console. Nothing tells whether it woke anything.
pub fn wake(hardware_address: [u8; 6]) -> Result<()> {
    let packet = packet(hardware_address);
    let socket = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0))?;
    socket.set_broadcast(true)?;
    for broadcast in networks()?.iter().filter_map(|network| network.broadcast) {
        if let Err(error) = socket.send_to(&packet, (broadcast, PORT)) {
            eprintln!("cannot send to {broadcast}: {error}");
        }
    }
    Ok(())
}

fn packet(hardware_address: [u8; 6]) -> Vec<u8> {
    let mut packet = vec![0xff; 6];
    packet.extend(hardware_address.repeat(16));
    packet
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_packet_is_the_one_that_cards_know() {
        let packet = packet([1, 2, 3, 4, 5, 6]);
        assert_eq!(packet.len(), 102);
        assert_eq!(packet[..8], [255, 255, 255, 255, 255, 255, 1, 2]);
        assert_eq!(packet[96..], [1, 2, 3, 4, 5, 6]);
    }
}
