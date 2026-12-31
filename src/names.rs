//! Asks what each device calls itself. Three small questions per device, all inside the home network:
//!   the network's DNS server (usually the router): "what name goes with this address?"
//!   the device itself, mDNS (Apple, Linux, printers, speakers): the same question on port 5353
//!   the device itself, NetBIOS (Windows, Samba): "list your names" on port 137
use crate::ip::clean;
use std::collections::HashMap;
use std::net::{Ipv4Addr, SocketAddr, SocketAddrV4, UdpSocket};
use std::time::{Duration, Instant};

const DNS: u16 = 53;
const MDNS: u16 = 5353;
const NETBIOS: u16 = 137;
const PTR: u16 = 12;
const NBSTAT: u16 = 33;

/// `servers` must already be private or loopback addresses: a public DNS server knows nothing
/// about the home network and should not be told about it.
pub fn look_up(own: Ipv4Addr, devices: &[Ipv4Addr], servers: &[Ipv4Addr]) -> HashMap<Ipv4Addr, String> {
    let mut found: HashMap<Ipv4Addr, (u8, String)> = HashMap::new();
    let (Ok(lan), Ok(local)) = (UdpSocket::bind((own, 0)), UdpSocket::bind((Ipv4Addr::LOCALHOST, 0))) else {
        return HashMap::new();
    };
    for socket in [&lan, &local] {
        let _ = socket.set_read_timeout(Some(Duration::from_millis(50)));
    }
    // two rounds, because UDP packets get lost
    for _ in 0..2 {
        for (i, ip) in devices.iter().enumerate() {
            let question = ask_name(i as u16, *ip);
            for server in servers {
                // a server on this computer (systemd-resolved) does not answer the network card's address
                let socket = if server.is_loopback() { &local } else { &lan };
                let _ = socket.send_to(&question, (*server, DNS));
            }
            let _ = lan.send_to(&question, (*ip, MDNS));
            let _ = lan.send_to(&ask_netbios(i as u16), (*ip, NETBIOS));
        }
        let until = Instant::now() + Duration::from_millis(1200);
        while Instant::now() < until {
            for socket in [&lan, &local] {
                let mut buf = [0u8; 1500];
                // Windows reports "port unreachable" from an earlier send as an error here: carry on
                let Ok((len, SocketAddr::V4(from))) = socket.recv_from(&mut buf) else { continue };
                if let Some((ip, rank, name)) = read_answer(&buf[..len], from, devices, servers) {
                    let best = found.entry(ip).or_insert((rank, name.clone()));
                    if rank < best.0 {
                        *best = (rank, name);
                    }
                }
            }
        }
    }
    found.into_iter().map(|(ip, (_, name))| (ip, name)).collect()
}

/// Matches an answer to the question it belongs to, and drops it when it came from someone else.
fn read_answer(packet: &[u8], from: SocketAddrV4, devices: &[Ipv4Addr], servers: &[Ipv4Addr]) -> Option<(Ipv4Addr, u8, String)> {
    let id = u16::from_be_bytes(packet.get(..2)?.try_into().ok()?) as usize;
    let device = match from.port() {
        DNS if servers.contains(from.ip()) => *devices.get(id)?,
        // mDNS answers may carry the id 0, but the sender says who it is
        MDNS | NETBIOS if devices.contains(from.ip()) => *from.ip(),
        _ => return None,
    };
    let (rank, name) = match from.port() {
        MDNS => (0, read_name(packet, device)?),
        DNS => (1, read_name(packet, device)?),
        _ => (2, read_netbios(packet)?),
    };
    // "kitchen-tv.lan" and "Kitchen-TV.local" are both just kitchen-tv here
    let short = name.split('.').next().unwrap_or("");
    let name = clean(short, 63);
    // some routers answer with the address itself
    (!name.is_empty() && !name.bytes().all(|b| b.is_ascii_digit() || b == b'-')).then_some((device, rank, name))
}

fn reverse(ip: Ipv4Addr) -> String {
    let [a, b, c, d] = ip.octets();
    format!("{d}.{c}.{b}.{a}.in-addr.arpa")
}

fn question(id: u16, flags: u16, name: &str, kind: u16) -> Vec<u8> {
    let mut out = Vec::with_capacity(50);
    for word in [id, flags, 1, 0, 0, 0] {
        out.extend(word.to_be_bytes());
    }
    for label in name.split('.') {
        out.push(label.len() as u8);
        out.extend(label.bytes());
    }
    out.push(0);
    out.extend(kind.to_be_bytes());
    out.extend(1u16.to_be_bytes());
    out
}

fn ask_name(id: u16, ip: Ipv4Addr) -> Vec<u8> {
    question(id, 0x0100, &reverse(ip), PTR) // 0x0100: recursion desired
}

fn ask_netbios(id: u16) -> Vec<u8> {
    // the name "*" padded with zeros, in NetBIOS' two-letters-per-byte writing
    question(id, 0, &format!("CK{}", "A".repeat(30)), NBSTAT)
}

/// Reads a DNS name at `at`. Returns it with the position just after it.
fn dns_name(packet: &[u8], mut at: usize) -> Option<(String, usize)> {
    let mut name = String::new();
    let mut end = None;
    // names can point back into the packet; a limit on steps stops a packet that points at itself
    for _ in 0..64 {
        let len = *packet.get(at)? as usize;
        if len == 0 {
            return Some((name, end.unwrap_or(at + 1)));
        }
        if len & 0xc0 == 0xc0 {
            end.get_or_insert(at + 2);
            at = (len & 0x3f) << 8 | *packet.get(at + 1)? as usize;
            continue;
        }
        if !name.is_empty() {
            name.push('.');
        }
        name.push_str(&String::from_utf8_lossy(packet.get(at + 1..at + 1 + len)?));
        at += 1 + len;
    }
    None
}

fn u16_at(packet: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_be_bytes(packet.get(at..at + 2)?.try_into().ok()?))
}

/// The name in the PTR record for `ip`, if this packet is an answer that holds one.
fn read_name(packet: &[u8], ip: Ipv4Addr) -> Option<String> {
    if u16_at(packet, 2)? & 0x8000 == 0 {
        return None; // a question, not an answer
    }
    let mut at = 12;
    for _ in 0..u16_at(packet, 4)? {
        at = dns_name(packet, at)?.1 + 4;
    }
    for _ in 0..u16_at(packet, 6)? {
        let (owner, next) = dns_name(packet, at)?;
        let len = u16_at(packet, next + 8)? as usize;
        if u16_at(packet, next)? == PTR && owner.eq_ignore_ascii_case(&reverse(ip)) {
            return Some(dns_name(packet, next + 10)?.0);
        }
        at = next + 10 + len;
    }
    None
}

/// The computer name in a NetBIOS answer: the first name of type 0 that is not a group's.
fn read_netbios(packet: &[u8]) -> Option<String> {
    let (_, next) = dns_name(packet, 12)?;
    if u16_at(packet, 2)? & 0x8000 == 0 || u16_at(packet, next)? != NBSTAT {
        return None;
    }
    let count = *packet.get(next + 10)? as usize;
    (0..count).find_map(|i| {
        let row = packet.get(next + 11 + i * 18..)?.get(..18)?;
        let group = row[16] & 0x80 != 0;
        (row[15] == 0 && !group).then(|| String::from_utf8_lossy(&row[..15]).trim().to_string())
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const TV: Ipv4Addr = Ipv4Addr::new(192, 168, 1, 20);
    const ROUTER: Ipv4Addr = Ipv4Addr::new(192, 168, 1, 1);

    /// An answer to ask_name, the way routers write it: the owner is a pointer to the question.
    fn answer(id: u16, name: &[u8]) -> Vec<u8> {
        let mut p = ask_name(id, TV);
        p[2] |= 0x80;
        p[7] = 1;
        p.extend([0xc0, 12, 0, 12, 0, 1, 0, 0, 0, 60, 0, name.len() as u8]);
        p.extend(name);
        p
    }

    #[test]
    fn router_answer() {
        let p = answer(1, b"\x0akitchen-tv\x03lan\0");
        let from = |ip, port| read_answer(&p, SocketAddrV4::new(ip, port), &[ROUTER, TV], &[ROUTER]);
        assert_eq!(from(ROUTER, DNS), Some((TV, 1, "kitchen-tv".into())));
        assert_eq!(from(TV, MDNS), Some((TV, 0, "kitchen-tv".into())));
        // a third machine, or a made-up port, does not get to name the TV
        assert_eq!(from(Ipv4Addr::new(192, 168, 1, 66), DNS), None);
        assert_eq!(from(ROUTER, 9999), None);
        // the answer is about .20, so .1 cannot use it for itself
        assert_eq!(from(ROUTER, MDNS), None);
    }

    #[test]
    fn broken_packets() {
        let good = answer(0, b"\x02tv\0");
        for n in 0..good.len() {
            assert_eq!(read_name(&good[..n], TV), None, "cut at {n}");
            read_netbios(&good[..n]);
        }
        // a name that points at itself
        let at = good.len() as u8;
        assert_eq!(read_name(&answer(0, &[0xc0, at - 4]), TV), None);
        assert_eq!(read_name(&ask_name(0, TV), TV), None);
    }

    #[test]
    fn netbios_answer() {
        let mut p = ask_netbios(7);
        p[2] |= 0x80;
        let end = p.len() - 4; // an answer has no question: the name is the answer's owner
        p.truncate(end);
        p.extend([0, 33, 0, 1, 0, 0, 0, 0, 0, 37, 2]);
        p.extend(b"WORKGROUP      \0\x84\0"); // a group
        p.extend(b"DESK-PC        \0\x04\0");
        assert_eq!(read_netbios(&p).as_deref(), Some("DESK-PC"));
    }
}
