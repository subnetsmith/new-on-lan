//! MAC addresses, private address ranges, and which ones this app is allowed to touch.
use std::fmt;
use std::net::Ipv4Addr;

#[derive(Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Debug)]
pub struct Mac(pub [u8; 6]);

impl Mac {
    /// Reads aa:bb:cc:dd:ee:ff, aa-bb-..., and macOS' short form a:b:c:d:e:f.
    pub fn parse(text: &str) -> Option<Mac> {
        let mut bytes = [0u8; 6];
        let mut parts = text.split([':', '-']);
        for byte in &mut bytes {
            let part = parts.next()?;
            // from_str_radix alone would accept "+f"
            if part.is_empty() || part.len() > 2 || !part.bytes().all(|b| b.is_ascii_hexdigit()) {
                return None;
            }
            *byte = u8::from_str_radix(part, 16).ok()?;
        }
        parts.next().is_none().then_some(Mac(bytes))
    }

    /// False for all zeros and for group addresses (broadcast, multicast), which are not devices.
    pub fn is_device(self) -> bool {
        self.0 != [0; 6] && self.0[0] & 1 == 0
    }

    /// Phones and laptops make up an address per network; those have this bit set and no maker.
    pub fn is_made_up(self) -> bool {
        self.0[0] & 2 != 0
    }
}

impl fmt::Display for Mac {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        let [a, b, c, d, e, g] = self.0;
        write!(f, "{a:02x}:{b:02x}:{c:02x}:{d:02x}:{e:02x}:{g:02x}")
    }
}

/// The largest range one scan covers: a /22 is 1022 addresses. Homes are almost always a /24.
const WIDEST: u8 = 22;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Range {
    pub base: Ipv4Addr,
    pub prefix: u8,
}

impl Range {
    /// The part of the network around `own` that a scan will cover, or None when `own` is not a
    /// home address (RFC 1918) or has no neighbours. This is the only way to make a Range, so
    /// nothing in the app can scan a public address.
    pub fn around(own: Ipv4Addr, prefix: u8) -> Option<Range> {
        if prefix > 30 {
            return None;
        }
        let prefix = prefix.max(WIDEST);
        let base = Ipv4Addr::from(u32::from(own) & (u32::MAX << (32 - prefix)));
        (own.is_private() && base.is_private()).then_some(Range { base, prefix })
    }

    pub fn contains(&self, ip: Ipv4Addr) -> bool {
        self.first() <= ip && ip <= self.last()
    }

    pub fn first(&self) -> Ipv4Addr {
        Ipv4Addr::from(u32::from(self.base) + 1)
    }

    pub fn last(&self) -> Ipv4Addr {
        Ipv4Addr::from(u32::from(self.base) + self.count())
    }

    /// Usable addresses: without the network address and the broadcast address.
    pub fn count(&self) -> u32 {
        (1u32 << (32 - self.prefix)) - 2
    }

    pub fn addresses(&self) -> Vec<Ipv4Addr> {
        (1..=self.count()).map(|n| Ipv4Addr::from(u32::from(self.base) + n)).collect()
    }
}

impl fmt::Display for Range {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        write!(f, "{}/{}", self.base, self.prefix)
    }
}

/// Names come from the network, so anyone on it can put anything in them. Keep plain printable
/// text, at a sane length, so a name cannot break the history file or reorder text on screen.
pub fn clean(text: &str, longest: usize) -> String {
    let hidden = |c: char| c.is_control() || matches!(c, '\u{200b}'..='\u{200f}' | '\u{2028}'..='\u{202e}' | '\u{2060}'..='\u{206f}' | '\u{feff}');
    text.chars().filter(|&c| !hidden(c)).take(longest).collect::<String>().trim().to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn macs() {
        let mac = Mac([0, 0x1a, 0x2b, 3, 4, 0xff]);
        for text in ["00:1a:2b:03:04:ff", "00-1A-2B-03-04-FF", "0:1a:2b:3:4:ff"] {
            assert_eq!(Mac::parse(text), Some(mac));
        }
        for bad in ["", "00:1a:2b:03:04", "00:1a:2b:03:04:ff:00", "00:1a:2b:03:04:fff", "00:1a:2b:03:04:+f", "(incomplete)"] {
            assert_eq!(Mac::parse(bad), None, "{bad}");
        }
        assert_eq!(mac.to_string(), "00:1a:2b:03:04:ff");
        assert!(!Mac([0xff; 6]).is_device() && !Mac([1, 0, 0x5e, 0, 0, 1]).is_device() && !Mac([0; 6]).is_device());
        assert!(Mac([0xda, 0, 0, 0, 0, 1]).is_made_up() && !mac.is_made_up());
    }

    #[test]
    fn only_home_ranges() {
        let range = |ip: &str, prefix| Range::around(ip.parse().unwrap(), prefix).map(|r| r.to_string());
        assert_eq!(range("192.168.1.77", 24).as_deref(), Some("192.168.1.0/24"));
        assert_eq!(range("172.31.9.9", 20).as_deref(), Some("172.31.8.0/22")); // too wide: the part around us
        for (ip, prefix) in [("8.8.8.8", 24), ("172.32.0.1", 24), ("100.64.0.5", 24), ("169.254.3.3", 16), ("127.0.0.1", 8), ("192.168.1.1", 32), ("10.0.0.1", 31)] {
            assert_eq!(range(ip, prefix), None, "{ip}");
        }
        let r = Range::around("192.168.1.77".parse().unwrap(), 24).unwrap();
        assert_eq!((r.count(), r.first().to_string(), r.last().to_string()), (254, "192.168.1.1".into(), "192.168.1.254".into()));
        assert!(!r.contains("192.168.1.255".parse().unwrap()) && !r.contains("192.168.2.1".parse().unwrap()));
        assert_eq!(r.addresses().len(), 254);
    }

    #[test]
    fn names_are_cleaned() {
        assert_eq!(clean(" a\tb\n\u{202e}c ", 63), "abc");
        assert_eq!(clean("abcdef", 3), "abc");
    }
}
