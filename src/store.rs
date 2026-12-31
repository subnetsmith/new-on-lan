//! The history: which devices were seen on a network, and when. One plain text file per network.
use crate::ip::{clean, Mac};
use std::collections::BTreeMap;
use std::fs;
use std::io::{ErrorKind, Write};
use std::net::Ipv4Addr;
use std::path::Path;

/// Two sightings this close together are one visit. Phones asleep miss a scan now and then,
/// and without this every nap would look like leaving the house.
pub const SAME_VISIT: i64 = 10 * 60;

/// The same, for scans this many seconds apart: one missed scan must never end a visit.
pub fn same_visit(every: i64) -> i64 {
    SAME_VISIT.max(every * 5 / 2)
}

/// Older visits are dropped, so the file stays small.
const MOST_VISITS: usize = 1000;
const BIGGEST_FILE: u64 = 50_000_000;
const HEADER: &str = "new-on-lan history 1";

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Visit {
    pub from: i64,
    pub to: i64,
}

/// Makes the last visit longer, or starts a new one.
fn sighted(visits: &mut Vec<Visit>, at: i64, gap: i64) {
    match visits.last_mut() {
        // a clock set back must not make a visit end before it began
        Some(last) if at - last.to <= gap => last.to = last.to.max(at),
        _ => {
            visits.push(Visit { from: at, to: at });
            if visits.len() > MOST_VISITS {
                visits.remove(0);
            }
        }
    }
}

#[derive(Clone, Default, PartialEq, Debug)]
pub struct Device {
    /// Usually one. Several when a repeater or a computer answers for more than one address.
    pub ips: Vec<Ipv4Addr>,
    /// What the device calls itself.
    pub host: String,
    /// What the user calls it.
    pub name: String,
    pub known: bool,
    pub first: i64,
    pub visits: Vec<Visit>,
}

impl Device {
    pub fn last(&self) -> i64 {
        self.visits.last().map_or(self.first, |v| v.to)
    }

    pub fn label(&self) -> &str {
        if self.name.is_empty() { &self.host } else { &self.name }
    }
}

#[derive(Clone, Default, PartialEq, Debug)]
pub struct History {
    /// When scans ran. Outside these times nobody was looking, which is not "nobody was home".
    pub watched: Vec<Visit>,
    pub devices: BTreeMap<Mac, Device>,
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub enum Event {
    /// Seen for the first time ever.
    New,
    Came,
    Left,
}

pub struct Seen {
    pub ip: Ipv4Addr,
    pub mac: Mac,
    pub host: Option<String>,
}

impl History {
    /// Adds the result of one scan; `gap` is from `same_visit`. Returns the devices never seen before on this network.
    /// The first scan returns none: everything in it is simply what is already there.
    pub fn add(&mut self, seen: &[Seen], at: i64, gap: i64) -> Vec<Mac> {
        let first_scan = self.watched.is_empty();
        sighted(&mut self.watched, at, gap);
        let mut ips: BTreeMap<Mac, Vec<Ipv4Addr>> = BTreeMap::new();
        for s in seen {
            ips.entry(s.mac).or_default().push(s.ip);
        }
        let mut new = Vec::new();
        for (mac, mut ips) in ips {
            let device = self.devices.entry(mac).or_insert_with(|| {
                if !first_scan {
                    new.push(mac);
                }
                Device { first: at, known: first_scan, ..Device::default() }
            });
            ips.sort();
            device.ips = ips;
            sighted(&mut device.visits, at, gap);
        }
        for s in seen {
            if let (Some(host), Some(device)) = (&s.host, self.devices.get_mut(&s.mac)) {
                device.host = clean(host, 63);
            }
        }
        new
    }

    /// Time of the last scan.
    pub fn last_scan(&self) -> i64 {
        self.watched.last().map_or(0, |w| w.to)
    }

    pub fn is_here(&self, device: &Device) -> bool {
        device.last() == self.last_scan()
    }

    /// Every arrival and departure that a scan saw happen, newest first. When scanning stops,
    /// the visits stop too, but that does not mean anyone left; and a device that is there when
    /// scanning starts again did not arrive at that moment.
    pub fn events(&self) -> Vec<(i64, Mac, Event)> {
        let period = |at: i64| self.watched.iter().find(|w| w.from <= at && at <= w.to);
        let start = self.watched.first().map_or(0, |w| w.from);
        let mut events = Vec::new();
        for (mac, device) in &self.devices {
            for (i, visit) in device.visits.iter().enumerate() {
                if i == 0 && visit.from == device.first && visit.from > start {
                    events.push((visit.from, *mac, Event::New));
                } else if period(visit.from).is_some_and(|w| w.from < visit.from) {
                    events.push((visit.from, *mac, Event::Came));
                }
                if period(visit.to).is_some_and(|w| w.to - visit.to > SAME_VISIT) {
                    events.push((visit.to, *mac, Event::Left));
                }
            }
        }
        events.sort_by(|a, b| b.cmp(a));
        events
    }

    pub fn to_text(&self) -> String {
        let mut out = format!("{HEADER}\n");
        for w in &self.watched {
            out += &format!("watched\t{}\t{}\n", w.from, w.to);
        }
        for (mac, d) in &self.devices {
            let ips: Vec<String> = d.ips.iter().map(|ip| ip.to_string()).collect();
            let known = if d.known { "known" } else { "new" };
            out += &format!("device\t{mac}\t{}\t{known}\t{}\t{}\t{}\n", d.first, ips.join(","), clean(&d.host, 63), clean(&d.name, 63));
            for v in &d.visits {
                out += &format!("seen\t{}\t{}\n", v.from, v.to);
            }
        }
        out
    }

    /// Err holds the number of the first line that makes no sense.
    pub fn from_text(text: &str) -> Result<History, usize> {
        let mut history = History::default();
        let mut current = None;
        let mut lines = text.lines().enumerate();
        if lines.next().map(|(_, l)| l) != Some(HEADER) {
            return Err(1);
        }
        for (i, line) in lines {
            let fields: Vec<&str> = line.split('\t').collect();
            read_line(&fields, &mut history, &mut current).ok_or(i + 1)?;
        }
        Ok(history)
    }
}

fn read_line(fields: &[&str], history: &mut History, current: &mut Option<Mac>) -> Option<()> {
    let visit = |from: &str, to: &str| {
        let v = Visit { from: from.parse().ok()?, to: to.parse().ok()? };
        (0 <= v.from && v.from <= v.to).then_some(v)
    };
    match *fields {
        ["watched", from, to] => history.watched.push(visit(from, to)?),
        ["seen", from, to] => history.devices.get_mut(current.as_ref()?)?.visits.push(visit(from, to)?),
        ["device", mac, first, known, ips, host, name] => {
            let mac = Mac::parse(mac)?;
            let device = Device {
                ips: ips.split(',').filter(|s| !s.is_empty()).map(|s| s.parse().ok()).collect::<Option<_>>()?,
                host: clean(host, 63),
                name: clean(name, 63),
                known: known == "known",
                first: first.parse().ok()?,
                visits: Vec::new(),
            };
            history.devices.insert(mac, device);
            *current = Some(mac);
        }
        _ => return None,
    }
    Some(())
}

/// Loads a history. A damaged file is moved aside, never overwritten; the String says so.
pub fn load(path: &Path) -> Result<(History, Option<String>), String> {
    let shown = path.display();
    match fs::metadata(path) {
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok((History::default(), None)),
        Err(e) => return Err(format!("Cannot read {shown}: {e}")),
        Ok(m) if m.len() > BIGGEST_FILE => return Err(format!("{shown} is over 50 MB, so it is not a history file. Move it away and scan again.")),
        Ok(_) => {}
    }
    let bytes = fs::read(path).map_err(|e| format!("Cannot read {shown}: {e}"))?;
    // bytes that are not text turn into '\u{fffd}' and fail on their own line
    match History::from_text(&String::from_utf8_lossy(&bytes)) {
        Ok(history) => Ok((history, None)),
        Err(line) => {
            let aside = path.with_extension(format!("damaged-{}", crate::time::now()));
            fs::rename(path, &aside).map_err(|e| format!("{shown} is damaged at line {line} and cannot be moved aside: {e}"))?;
            Ok((History::default(), Some(format!("The history was damaged at line {line}. Kept it as {} and started a new one.", aside.display()))))
        }
    }
}

/// Writes next to the old file first, so a crash or a full disk cannot leave half a history.
pub fn save(path: &Path, history: &History) -> Result<(), String> {
    let write = || {
        let part = path.with_extension("part");
        let mut file = fs::File::create(&part)?;
        file.write_all(history.to_text().as_bytes())?;
        file.sync_all()?;
        fs::rename(&part, path)
    };
    write().map_err(|e| format!("Cannot save {}: {e}", path.display()))
}

#[cfg(test)]
mod tests {
    use super::*;

    const A: Mac = Mac([0, 0, 0x5e, 0, 0x53, 1]);
    const B: Mac = Mac([0, 0, 0x5e, 0, 0x53, 2]);

    fn seen(mac: Mac, last: u8) -> Seen {
        Seen { ip: Ipv4Addr::new(192, 168, 1, last), mac, host: None }
    }

    #[test]
    fn new_devices_and_visits() {
        let mut h = History::default();
        assert_eq!(h.add(&[seen(A, 5)], 1000, SAME_VISIT), []); // the first scan is the starting point
        assert_eq!(h.add(&[seen(A, 5), seen(B, 6)], 1100, SAME_VISIT), [B]);
        assert_eq!(h.add(&[seen(B, 6)], 1200, SAME_VISIT), []);
        assert!(h.devices[&A].known && !h.devices[&B].known);
        assert!(!h.is_here(&h.devices[&A]) && h.is_here(&h.devices[&B]));
        // A missed one scan: still the same visit
        h.add(&[seen(A, 7), seen(B, 6)], 1300, SAME_VISIT);
        assert_eq!(h.devices[&A].visits, [Visit { from: 1000, to: 1300 }]);
        assert_eq!(h.devices[&A].ips, [Ipv4Addr::new(192, 168, 1, 7)]);
        // away for longer than SAME_VISIT: a second visit
        let later = 1300 + SAME_VISIT + 1;
        h.add(&[seen(A, 7)], later, SAME_VISIT);
        assert_eq!(h.devices[&A].visits.len(), 2);
    }

    #[test]
    fn events_are_only_what_was_seen() {
        let mut h = History::default();
        let mut scan = |macs: &[Mac], at| _ = h.add(&macs.iter().map(|m| seen(*m, m.0[5])).collect::<Vec<_>>(), at, SAME_VISIT);
        // A is there throughout; B arrives at 1300 and is last seen at 1600
        for at in (1000..4000).step_by(300) {
            let b = (1300..=1600).contains(&at);
            scan(if b { &[A, B] } else { &[A] }, at);
        }
        // the app is closed for a day; both are there when it opens again
        scan(&[A, B], 90_000);
        scan(&[A], 90_300);
        assert_eq!(h.events(), [(1600, B, Event::Left), (1300, B, Event::New)]);
    }

    #[test]
    fn slow_watching_is_one_visit() {
        for every in crate::app::EVERY.map(|minutes| minutes as i64 * 60) {
            let mut h = History::default();
            for i in [0, 1, 3, 4] {
                h.add(&[seen(A, 5)], 1000 + i * (every + 15), same_visit(every)); // one scan missed
            }
            assert_eq!((h.watched.len(), h.devices[&A].visits.len()), (1, 1), "every {every} s");
        }
    }

    #[test]
    fn clock_set_back() {
        let mut h = History::default();
        h.add(&[seen(A, 5)], 5000, SAME_VISIT);
        h.add(&[seen(A, 5)], 4000, SAME_VISIT);
        assert_eq!(h.devices[&A].visits, [Visit { from: 5000, to: 5000 }]);
        assert!(h.is_here(&h.devices[&A]));
    }

    #[test]
    fn one_mac_with_many_addresses() {
        let mut h = History::default();
        h.add(&[seen(A, 9), seen(A, 2)], 1000, SAME_VISIT);
        assert_eq!(h.devices.len(), 1);
        assert_eq!(h.devices[&A].ips.len(), 2);
        assert_eq!(h.devices[&A].visits.len(), 1);
    }

    #[test]
    fn text_round_trip() {
        let mut h = History::default();
        h.add(&[Seen { host: Some("ev\til\nname".into()), ..seen(A, 5) }, seen(B, 6)], 1000, SAME_VISIT);
        h.devices.get_mut(&B).unwrap().name = "Mum's phone, new".into();
        assert_eq!(h.devices[&A].host, "evilname");
        assert_eq!(History::from_text(&h.to_text()), Ok(h));
    }

    #[test]
    fn damaged_text() {
        for (text, line) in [
            ("", 1),
            ("something else", 1),
            ("new-on-lan history 1\nseen\t1\t2", 2),
            ("new-on-lan history 1\nwatched\t1\t2\nwatched\t5\t2", 3),
            ("new-on-lan history 1\ndevice\tnonsense\t1\tnew\t\t\t", 2),
            ("new-on-lan history 1\n\u{fffd}\u{fffd}", 2),
        ] {
            assert_eq!(History::from_text(text), Err(line), "{text}");
        }
    }

    #[test]
    fn damaged_file_is_kept() {
        let dir = std::env::temp_dir().join(format!("new-on-lan-test-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("a.tsv");
        assert_eq!(load(&path).unwrap(), (History::default(), None));
        let mut h = History::default();
        h.add(&[seen(A, 5)], 1000, SAME_VISIT);
        save(&path, &h).unwrap();
        assert_eq!(load(&path).unwrap().0, h);
        fs::write(&path, [0xff, 0, 1, 2]).unwrap();
        let (empty, message) = load(&path).unwrap();
        assert_eq!(empty, History::default());
        assert!(message.unwrap().contains("line 1"));
        assert!(!path.exists());
        assert_eq!(fs::read_dir(&dir).unwrap().count(), 1); // the damaged one, under its new name
        fs::remove_dir_all(&dir).unwrap();
    }
}
