//! Finding the devices on the network.
//!
//! Before one computer can send anything to another on the same network, it has to ask "who has
//! this address?" (ARP), and every device answers that, even one that ignores ping. So a scan
//! sends one empty packet to every address and then reads who answered in the system's own table.
//! No raw packets, so no administrator rights and no driver.
use crate::ip::Mac;
use crate::names;
use crate::platform::{self, Interface, State};
use crate::store::Seen;
use std::collections::HashMap;
use std::net::{Ipv4Addr, UdpSocket};
use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

/// "Discard": nothing listens there, and anything that does throws the packet away.
const DISCARD: u16 = 9;
/// Addresses asked at a time. Linux keeps at most 1024 unanswered ones by default.
const BATCH: usize = 254;
/// Systems ask three times, a second apart, before they give up on a new address.
const NO_ANSWER: Duration = Duration::from_millis(3500);
/// For a device that was there before, Linux waits 5 s and then asks for 3 s.
const LONGEST: Duration = Duration::from_millis(9500);

pub enum Message {
    Progress(f32),
    Done(Result<Scanned, String>),
    Ping(Ipv4Addr, Result<Option<f32>, String>),
}

pub struct Scanned {
    /// Names the history file: see `network_id`.
    pub id: String,
    pub seen: Vec<Seen>,
}

/// Two homes can both use 192.168.1.0/24, so a network is known by its router's MAC address.
/// Only a network without a router goes by its range. Safe as a file name either way.
fn network_id(card: &Interface, router: Option<Mac>) -> String {
    match router {
        Some(mac) => mac.to_string().replace(':', "-"),
        None => card.range.to_string().replace('/', "-"),
    }
}

/// The id of the network, if the system already knows its router. Sends nothing.
pub fn known_id(card: &Interface) -> Option<String> {
    let Some(router) = card.router else { return Some(network_id(card, None)) };
    let table = platform::neighbours().ok()?;
    table.iter().find(|n| n.ip == router && n.state != State::Gone).map(|n| network_id(card, Some(n.mac)))
}

fn socket(card: &Interface) -> Result<UdpSocket, String> {
    UdpSocket::bind((card.ip, 0)).map_err(|e| format!("Cannot use {} ({}): {e}", card.name, card.ip))
}

/// Asks the router alone, so a laptop that has moved is noticed before anything else is sent.
fn find_network(card: &Interface) -> Result<String, String> {
    let Some(router) = card.router else { return Ok(network_id(card, None)) };
    let _ = socket(card)?.send_to(&[], (router, DISCARD));
    let start = Instant::now();
    loop {
        if let Some(id) = known_id(card) {
            return Ok(id);
        }
        if start.elapsed() > NO_ANSWER {
            return Err(format!("The router ({router}) does not answer. Is this computer still connected?"));
        }
        thread::sleep(Duration::from_millis(100));
    }
}

/// `expected`: when watching, the network being watched. Any other one is left alone.
pub fn scan(card: &Interface, expected: Option<&str>, progress: impl Fn(f32)) -> Result<Scanned, String> {
    // the address may have changed since the window last looked
    let card = platform::interfaces()?
        .into_iter()
        .find(|c| c.name == card.name && c.range == card.range)
        .ok_or_else(|| format!("Not connected to {} on {} right now.", card.range, card.name))?;
    let id = find_network(&card)?;
    if expected.is_some_and(|e| e != id) {
        return Err(format!("{} now has a different router, so this is another network and was not scanned. Press Scan to start a list for it.", card.range));
    }
    let socket = socket(&card)?;
    let mut addresses = card.range.addresses();
    addresses.extend(card.router.filter(|r| !card.range.contains(*r)));
    addresses.retain(|ip| *ip != card.ip);
    let mut here: HashMap<Ipv4Addr, Mac> = HashMap::new();
    for (i, batch) in addresses.chunks(BATCH).enumerate() {
        let part = |t: f32| progress(0.9 * (i * BATCH) as f32 / addresses.len() as f32 + 0.9 * t * batch.len() as f32 / addresses.len() as f32);
        for ip in batch {
            let _ = socket.send_to(&[], (*ip, DISCARD)); // an error here is an old "unreachable" note
            thread::sleep(Duration::from_millis(2)); // all at once overflows cheap routers
        }
        let start = Instant::now();
        let mut unsure;
        loop {
            thread::sleep(Duration::from_millis(250));
            unsure = HashMap::new();
            for n in platform::neighbours()?.into_iter().filter(|n| batch.contains(&n.ip)) {
                match n.state {
                    State::Here => _ = here.insert(n.ip, n.mac),
                    State::Asking => _ = unsure.insert(n.ip, n.mac),
                    State::Gone => {}
                }
            }
            unsure.retain(|ip, _| !here.contains_key(ip));
            let waited = start.elapsed();
            part((waited.as_secs_f32() / NO_ANSWER.as_secs_f32()).min(1.0));
            if waited > LONGEST || (waited > NO_ANSWER && unsure.is_empty()) {
                break;
            }
        }
        // still undecided: a ping settles it
        thread::scope(|scope| {
            let pings: Vec<_> = unsure.iter().map(|(ip, mac)| (*ip, *mac, scope.spawn(|| platform::ping(*ip)))).collect();
            for (ip, mac, ping) in pings {
                if matches!(ping.join(), Ok(Ok(Some(_)))) {
                    here.insert(ip, mac);
                }
            }
        });
    }
    progress(0.95);
    let ips: Vec<Ipv4Addr> = here.keys().copied().collect();
    let mut servers: Vec<Ipv4Addr> = card.dns.iter().copied().chain(card.router).filter(|s| s.is_private() || s.is_loopback()).collect();
    servers.sort();
    servers.dedup();
    let mut names = names::look_up(card.ip, &ips, &servers);
    let mut seen: Vec<Seen> = here.into_iter().map(|(ip, mac)| Seen { ip, mac, host: names.remove(&ip) }).collect();
    if let Some(mac) = card.mac {
        // a computer does not ask itself, so it is not in its own table
        seen.push(Seen { ip: card.ip, mac, host: Some(platform::own_name()).filter(|n| !n.is_empty()) });
    }
    Ok(Scanned { id, seen })
}

/// Pings one device a second for as long as `target` holds an address.
pub fn start_pinging(target: Arc<Mutex<Option<Ipv4Addr>>>, send: Sender<Message>, repaint: impl Fn() + Send + 'static) {
    thread::spawn(move || loop {
        let start = Instant::now();
        let ip = *target.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(ip) = ip {
            if send.send(Message::Ping(ip, platform::ping(ip))).is_err() {
                return; // the window has closed
            }
            repaint();
        }
        // while nothing is selected, look often enough that a click feels instant
        let gap = if ip.is_some() { 1000 } else { 100 };
        thread::sleep(Duration::from_millis(gap).saturating_sub(start.elapsed()));
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ip::Range;

    #[test]
    fn ids_are_file_names() {
        let ip = Ipv4Addr::new(192, 168, 1, 5);
        let card = Interface { name: "../x".into(), ip, mac: None, range: Range::around(ip, 24).unwrap(), router: None, dns: vec![] };
        assert_eq!(network_id(&card, None), "192.168.1.0-24");
        assert_eq!(network_id(&card, Mac::parse("00:00:5e:00:53:01")), "00-00-5e-00-53-01");
        assert_eq!(known_id(&card).as_deref(), Some("192.168.1.0-24"));
    }

    /// Scans the network this computer is on: cargo test real_scan -- --ignored --nocapture
    #[test]
    #[ignore = "sends packets"]
    fn real_scan() {
        let card = &platform::interfaces().unwrap()[0];
        let start = Instant::now();
        let scanned = scan(card, None, |_| {}).unwrap();
        println!("{} devices in {:.1} s, {} with a name", scanned.seen.len(), start.elapsed().as_secs_f32(), scanned.seen.iter().filter(|s| s.host.is_some()).count());
        assert!(scanned.seen.iter().any(|s| s.ip == card.ip));
        assert!(card.router.is_none_or(|r| scanned.seen.iter().any(|s| s.ip == r)));
        assert_eq!(known_id(card), Some(scanned.id));
    }

    #[test]
    fn a_network_we_are_not_on_is_refused() {
        let ip = Ipv4Addr::new(192, 168, 1, 5);
        let card = Interface { name: "no such card".into(), ip, mac: None, range: Range::around(ip, 24).unwrap(), router: None, dns: vec![] };
        assert!(scan(&card, None, |_| {}).err().unwrap().contains("Not connected"));
    }
}
