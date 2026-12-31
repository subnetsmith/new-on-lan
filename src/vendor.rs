//! Who made a device, from the first digits of its MAC address (the IEEE hands those out).
use crate::ip::Mac;
use std::collections::HashMap;
use std::sync::OnceLock;

static LIST: &str = include_str!("../data/vendors.tsv");

pub fn maker(mac: Mac) -> &'static str {
    if mac.is_made_up() {
        return "private address";
    }
    static MAKERS: OnceLock<HashMap<&str, &str>> = OnceLock::new();
    let makers = MAKERS.get_or_init(|| LIST.lines().filter_map(|l| l.split_once('\t')).collect());
    let digits: String = mac.0.iter().map(|b| format!("{b:02X}")).collect();
    // small makers buy a slice of a block, so the longest match is the right one
    [9, 7, 6].iter().find_map(|&n| makers.get(&digits[..n]).copied()).unwrap_or("")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn longest_prefix_wins() {
        let of = |s: &str| maker(Mac::parse(s).unwrap());
        assert_eq!(of("b8:27:eb:00:00:01"), "Raspberry Pi Foundation");
        assert_eq!(of("c8:5c:e2:70:00:01"), "SYNERGY SYSTEMS AND SOLUTIONS");
        assert_eq!(of("8c:1f:64:9b:90:01"), "QUERCUS TECHNOLOGIES, S.L.");
        assert_eq!(of("da:27:eb:00:00:01"), "private address");
        assert_eq!(of("00:00:5e:00:53:01"), "ICANN, IANA Department");
    }
}
