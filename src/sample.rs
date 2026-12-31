//! Made-up devices, shown until the first scan so the window is never empty, and used for the
//! README pictures. The first half of each MAC address is a real maker's; the rest is invented.
use crate::ip::Mac;
use crate::store::{Device, History, Visit};
use std::net::Ipv4Addr;

const HOUR: i64 = 3600;

/// (MAC, last part of the IP, own name, given name, known, hours ago: from, to, from, to...)
type Row = ([u8; 6], u8, &'static str, &'static str, bool, &'static [f64]);
const ROWS: [Row; 10] = [
    ([0x50, 0xc7, 0xbf, 0, 0, 0x01], 1, "archer", "Router", true, &[160.0, 0.0]),
    ([0xb8, 0x27, 0xeb, 0, 0, 0x02], 2, "raspberrypi", "Pi in the hall", true, &[160.0, 61.0, 60.0, 0.0]),
    ([0x00, 0x11, 0x32, 0, 0, 0x03], 10, "nas", "", true, &[160.0, 0.0]),
    ([0xd8, 0xbb, 0xc1, 0, 0, 0x04], 21, "desktop-4f", "This computer", true, &[158.0, 150.0, 130.0, 122.0, 107.0, 98.0, 82.0, 71.0, 58.0, 50.0, 34.0, 25.0, 9.0, 0.0]),
    ([0x8c, 0x79, 0xf5, 0, 0, 0x05], 30, "samsung", "Kitchen TV", true, &[148.0, 146.0, 124.0, 121.0, 100.0, 98.0, 76.0, 73.0, 28.0, 25.0, 3.0, 0.0]),
    ([0xda, 0x4e, 0x10, 0, 0, 0x06], 41, "pixel-8", "Sam's phone", true, &[160.0, 134.0, 126.0, 110.0, 102.0, 86.0, 78.0, 62.0, 54.0, 38.0, 30.0, 14.0, 6.0, 0.0]),
    ([0x92, 0x05, 0x7b, 0, 0, 0x07], 42, "iphone", "Alex's phone", true, &[160.0, 136.0, 125.0, 112.0, 101.0, 88.0, 77.0, 64.0, 53.0, 40.0, 29.0, 16.0]),
    ([0x00, 0x17, 0x88, 0, 0, 0x08], 50, "hue-bridge", "", true, &[160.0, 0.0]),
    ([0x30, 0x05, 0x5c, 0, 0, 0x09], 60, "brw30055c000009", "Printer", true, &[121.0, 119.0, 49.0, 47.5]),
    ([0x24, 0x0a, 0xc4, 0, 0, 0x0a], 87, "esp-00000a", "", false, &[0.7, 0.0]),
];

pub const ROUTER: Ipv4Addr = Ipv4Addr::new(192, 168, 1, 1);
pub const OWN: Mac = Mac(ROWS[3].0);
pub const SELECTED: Mac = Mac(ROWS[5].0);

pub fn history(now: i64) -> History {
    let visits = |hours: &[f64]| -> Vec<Visit> {
        let at = |h: f64| now - (h * HOUR as f64) as i64;
        hours.chunks(2).map(|p| Visit { from: at(p[0]), to: at(p[1]) }).collect()
    };
    let devices = ROWS
        .iter()
        .map(|(mac, last, host, name, known, hours)| {
            let visits = visits(hours);
            let ips = vec![Ipv4Addr::new(192, 168, 1, *last)];
            (Mac(*mac), Device { ips, host: host.to_string(), name: name.to_string(), known: *known, first: visits[0].from, visits })
        })
        .collect();
    History { watched: visits(&[160.0, 61.0, 60.0, 0.0]), devices }
}

/// Five minutes of made-up ping times: a phone on Wi-Fi, with a rough patch.
pub fn pings() -> Vec<Option<f32>> {
    let mut x = 7u32;
    (0..300)
        .map(|i| {
            x = x.wrapping_mul(1_103_515_245).wrapping_add(12_345); // the C standard's example generator
            let noise = (x >> 16 & 0xff) as f32 / 255.0;
            let rough = (170..205).contains(&i);
            if rough && noise > 0.85 { None } else { Some(3.0 + 2.5 * noise + if rough { 28.0 * noise } else { 0.0 }) }
        })
        .collect()
}
