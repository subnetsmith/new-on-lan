//! Linux and macOS: the system's own commands, which work without root. Linux: ip, ping, date.
//! macOS: ifconfig, route, arp, ping, date. The parsers are tested on every system.
#![cfg_attr(not(unix), allow(dead_code))]
use super::{Interface, Neighbour, State};
use crate::ip::{Mac, Range};
use std::net::Ipv4Addr;
use std::process::{Command, Stdio};

fn run(program: &str, args: &[&str]) -> Result<String, String> {
    // LC_ALL: the parsers below expect English
    let out = Command::new(program)
        .args(args)
        .env("LC_ALL", "C")
        .stdin(Stdio::null())
        .output()
        .map_err(|e| format!("Cannot run \"{program}\" ({e}). It is needed to read the network."))?;
    Ok(String::from_utf8_lossy(&out.stdout).into_owned())
}

/// The word after `key`, as in "default via 192.168.1.1 dev eth0".
fn after<'a>(line: &'a str, key: &str) -> Option<&'a str> {
    line.split_whitespace().skip_while(|w| *w != key).nth(1)
}

/// `ip -4 -o addr show up`: one line per address.
fn linux_addresses(text: &str) -> Vec<(String, Ipv4Addr, u8)> {
    text.lines()
        .filter_map(|line| {
            let name = line.split_whitespace().nth(1)?.split('@').next()?;
            let (ip, prefix) = after(line, "inet")?.split_once('/')?;
            Some((name.to_string(), ip.parse().ok()?, prefix.parse().ok()?))
        })
        .collect()
}

/// `ip -4 route show default`: the router of each card.
fn linux_routers(text: &str) -> Vec<(String, Ipv4Addr)> {
    text.lines().filter_map(|l| Some((after(l, "dev")?.to_string(), after(l, "via")?.parse().ok()?))).collect()
}

/// `ip -4 neigh show`: lines without lladdr are addresses that never answered.
fn linux_neighbours(text: &str) -> Vec<Neighbour> {
    text.lines()
        .filter_map(|line| {
            Some(Neighbour {
                ip: line.split_whitespace().next()?.parse().ok()?,
                mac: Mac::parse(after(line, "lladdr")?).filter(|m| m.is_device())?,
                state: match line.split_whitespace().last()? {
                    "REACHABLE" => State::Here,
                    "FAILED" | "INCOMPLETE" => State::Gone,
                    _ => State::Asking,
                },
            })
        })
        .collect()
}

/// `ifconfig`: a block per card, its details indented below its name.
fn mac_addresses(text: &str) -> Vec<(String, Ipv4Addr, u8, Option<Mac>)> {
    let mut list = Vec::new();
    let (mut name, mut mac) = (String::new(), None);
    for line in text.lines() {
        if !line.starts_with([' ', '\t']) {
            name = line.split(':').next().unwrap_or("").to_string();
            mac = None;
        } else if let Some(m) = after(line, "ether") {
            mac = Mac::parse(m);
        } else if let (Some(ip), Some(mask)) = (after(line, "inet"), after(line, "netmask")) {
            let mask = u32::from_str_radix(mask.trim_start_matches("0x"), 16);
            if let (Ok(ip), Ok(mask)) = (ip.parse(), mask) {
                list.push((name.clone(), ip, mask.leading_ones() as u8, mac));
            }
        }
    }
    list
}

/// `arp -an`: "? (192.168.1.1) at 0:1a:2b:3:4:5 on en0 ifscope [ethernet]".
/// macOS does not say how old an entry is, so an entry counts as here until macOS drops it.
fn mac_neighbours(text: &str) -> Vec<Neighbour> {
    text.lines()
        .filter_map(|line| {
            Some(Neighbour {
                ip: line.split(['(', ')']).nth(1)?.parse().ok()?,
                mac: Mac::parse(after(line, "at")?).filter(|m| m.is_device())?,
                state: State::Here,
            })
        })
        .collect()
}

/// The addresses in /etc/resolv.conf. The caller keeps only the home and loopback ones.
fn dns_servers(text: &str) -> Vec<Ipv4Addr> {
    text.lines().filter(|l| l.starts_with("nameserver")).filter_map(|l| after(l, "nameserver")?.parse().ok()).collect()
}

/// "time=0.42 ms", or "time<1 ms".
fn ping_time(text: &str) -> Option<f32> {
    let rest = &text[text.find("time=").or_else(|| text.find("time<"))? + 5..];
    rest.split_whitespace().next()?.trim_end_matches("ms").parse().ok()
}

/// `date +%z`: "+0530" to seconds.
fn offset(text: &str) -> Option<i64> {
    let number: i64 = text.trim().parse().ok()?;
    Some((number / 100 * 60 + number % 100) * 60)
}

pub fn interfaces() -> Result<Vec<Interface>, String> {
    let dns = dns_servers(&std::fs::read_to_string("/etc/resolv.conf").unwrap_or_default());
    let (addresses, routers) = if cfg!(target_os = "macos") {
        let route = run("route", &["-n", "get", "default"])?;
        let router = after(&route, "interface:").zip(after(&route, "gateway:").and_then(|g| g.parse().ok()));
        (mac_addresses(&run("ifconfig", &[])?), router.map(|(name, ip)| (name.to_string(), ip)).into_iter().collect())
    } else {
        let addresses = linux_addresses(&run("ip", &["-4", "-o", "addr", "show", "up"])?).into_iter().map(|(name, ip, prefix)| {
            let mac = std::fs::read_to_string(format!("/sys/class/net/{name}/address")).ok().and_then(|m| Mac::parse(m.trim()));
            (name, ip, prefix, mac)
        });
        (addresses.collect(), linux_routers(&run("ip", &["-4", "route", "show", "default"])?))
    };
    let mut list: Vec<Interface> = addresses
        .into_iter()
        .filter_map(|(name, ip, prefix, mac)| {
            let range = Range::around(ip, prefix)?;
            let router = routers.iter().find(|(n, r)| *n == name && range.contains(*r)).map(|(_, r)| *r);
            Some(Interface { name, ip, mac, range, router, dns: dns.clone() })
        })
        .collect();
    super::sort(&mut list);
    Ok(list)
}

pub fn neighbours() -> Result<Vec<Neighbour>, String> {
    if cfg!(target_os = "macos") {
        Ok(mac_neighbours(&run("arp", &["-an"])?))
    } else {
        Ok(linux_neighbours(&run("ip", &["-4", "neigh", "show"])?))
    }
}

/// One ping. Ok(None) means no answer within a second.
pub fn ping(ip: Ipv4Addr) -> Result<Option<f32>, String> {
    // the same option counts seconds on Linux and milliseconds on macOS
    let wait = if cfg!(target_os = "macos") { "1000" } else { "1" };
    run("ping", &["-n", "-c", "1", "-W", wait, &ip.to_string()]).map(|text| ping_time(&text))
}

pub fn time_offset() -> i64 {
    run("date", &["+%z"]).ok().and_then(|t| offset(&t)).unwrap_or(0)
}

pub fn own_name() -> String {
    run("hostname", &[]).or_else(|_| std::fs::read_to_string("/etc/hostname").map_err(|e| e.to_string())).unwrap_or_default().trim().to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ip(text: &str) -> Ipv4Addr {
        text.parse().unwrap()
    }

    #[test]
    fn linux() {
        let text = "1: lo    inet 127.0.0.1/8 scope host lo\\       valid_lft forever preferred_lft forever\n\
                    2: wlp3s0    inet 192.168.1.23/24 brd 192.168.1.255 scope global dynamic noprefixroute wlp3s0\\       valid_lft 3000sec\n\
                    7: tun0    inet 10.8.0.2 peer 10.8.0.1/32 scope global tun0\n";
        assert_eq!(linux_addresses(text), [("lo".into(), ip("127.0.0.1"), 8), ("wlp3s0".into(), ip("192.168.1.23"), 24)]);
        assert_eq!(linux_routers("default via 192.168.1.1 dev wlp3s0 proto dhcp metric 600\ndefault dev tun0 scope link\n"), [("wlp3s0".into(), ip("192.168.1.1"))]);
        let n = linux_neighbours(
            "192.168.1.1 dev wlp3s0 lladdr 00:00:5e:00:53:01 REACHABLE\n192.168.1.9 dev wlp3s0 FAILED\n\
             192.168.1.8 dev wlp3s0 lladdr 00:00:5e:00:53:08 extern_learn STALE\n192.168.1.7 dev wlp3s0 lladdr 00:00:00:00:00:00 NOARP\n",
        );
        assert_eq!(n.iter().map(|n| (n.ip, n.state)).collect::<Vec<_>>(), [(ip("192.168.1.1"), State::Here), (ip("192.168.1.8"), State::Asking)]);
    }

    #[test]
    fn macos() {
        let text = "lo0: flags=8049<UP,LOOPBACK> mtu 16384\n\tinet 127.0.0.1 netmask 0xff000000\n\
                    en0: flags=8863<UP,BROADCAST> mtu 1500\n\tether 00:00:5e:00:53:05\n\tinet6 fe80::1%en0 prefixlen 64\n\tinet 192.168.1.5 netmask 0xffffff00 broadcast 192.168.1.255\n\
                    utun3: flags=8051<UP,POINTOPOINT> mtu 1380\n\tinet 10.8.0.2 --> 10.8.0.1 netmask 0xffffffff\n";
        let list = mac_addresses(text);
        assert_eq!(list[1], ("en0".into(), ip("192.168.1.5"), 24, Mac::parse("00:00:5e:00:53:05")));
        assert_eq!((list[2].2, list[2].3), (32, None));
        let n = mac_neighbours("? (192.168.1.1) at 0:0:5e:0:53:1 on en0 ifscope [ethernet]\n? (192.168.1.9) at (incomplete) on en0 ifscope [ethernet]\n? (224.0.0.251) at 1:0:5e:0:0:fb on en0 ifscope permanent [ethernet]\n");
        assert_eq!(n.iter().map(|n| n.ip).collect::<Vec<_>>(), [ip("192.168.1.1")]);
        assert_eq!(after("   route to: default\n    gateway: 192.168.1.1\n  interface: en0\n", "gateway:"), Some("192.168.1.1"));
    }

    #[test]
    fn small_outputs() {
        assert_eq!(ping_time("64 bytes from 192.168.1.1: icmp_seq=1 ttl=64 time=0.424 ms\n"), Some(0.424));
        assert_eq!(ping_time("1 packets transmitted, 0 received, 100% packet loss, time 0ms\n"), None);
        assert_eq!(dns_servers("# x\nsearch lan\nnameserver 127.0.0.53\nnameserver fe80::1\n"), [ip("127.0.0.53")]);
        assert_eq!([offset("+0530\n"), offset("-0330"), offset("+0000"), offset("")], [Some(19_800), Some(-12_600), Some(0), None]);
    }
}
