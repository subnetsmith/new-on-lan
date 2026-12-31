//! The device list as CSV (for a spreadsheet) or JSON (for a script).
use crate::store::History;
use crate::{time, vendor};
use std::fmt::Write as _;
use std::io::Write as _;
use std::path::Path;

fn csv_field(text: &str) -> String {
    // a spreadsheet runs a cell that starts like this as a formula, and names come from strangers
    let text = if text.starts_with(['=', '+', '-', '@']) { format!("'{text}") } else { text.to_string() };
    if text.contains([',', '"', '\n', '\r']) { format!("\"{}\"", text.replace('"', "\"\"")) } else { text }
}

pub fn csv(history: &History) -> String {
    let mut out = String::from("name,own_name,ip,mac,maker,here,known,first_seen,last_seen,visits\n");
    let yes = |b: bool| if b { "yes" } else { "no" };
    for (mac, d) in &history.devices {
        let ips: Vec<String> = d.ips.iter().map(|ip| ip.to_string()).collect();
        let fields = [
            csv_field(&d.name),
            csv_field(&d.host),
            ips.join(" "),
            mac.to_string(),
            csv_field(vendor::maker(*mac)),
            yes(history.is_here(d)).into(),
            yes(d.known).into(),
            time::full(d.first),
            time::full(d.last()),
            d.visits.len().to_string(),
        ];
        out += &fields.join(",");
        out.push('\n');
    }
    out
}

fn json_text(text: &str) -> String {
    let mut out = String::from("\"");
    for c in text.chars() {
        match c {
            '"' | '\\' => out.extend(['\\', c]),
            c if c < ' ' => write!(out, "\\u{:04x}", c as u32).unwrap(),
            c => out.push(c),
        }
    }
    out + "\""
}

/// Times are seconds since 1970, UTC: scripts can compare them without knowing the time zone.
pub fn json(history: &History) -> String {
    let visits = |list: &[crate::store::Visit]| list.iter().map(|v| format!("[{}, {}]", v.from, v.to)).collect::<Vec<_>>().join(", ");
    let devices: Vec<String> = history
        .devices
        .iter()
        .map(|(mac, d)| {
            let ips: Vec<String> = d.ips.iter().map(|ip| format!("\"{ip}\"")).collect();
            format!(
                "    {{\"mac\": \"{mac}\", \"ips\": [{}], \"name\": {}, \"own_name\": {}, \"maker\": {}, \"here\": {}, \"known\": {}, \"first_seen\": {}, \"last_seen\": {}, \"visits\": [{}]}}",
                ips.join(", "), json_text(&d.name), json_text(&d.host), json_text(vendor::maker(*mac)),
                history.is_here(d), d.known, d.first, d.last(), visits(&d.visits)
            )
        })
        .collect();
    format!("{{\n  \"watched\": [{}],\n  \"devices\": [\n{}\n  ]\n}}\n", visits(&history.watched), devices.join(",\n"))
}

/// Refuses to write over a file unless told to.
pub fn write(path: &Path, text: &str, replace: bool) -> std::io::Result<()> {
    let mut options = std::fs::OpenOptions::new();
    options.write(true);
    if replace { options.create(true).truncate(true) } else { options.create_new(true) };
    options.open(path)?.write_all(text.as_bytes())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn awkward_names() {
        assert_eq!(csv_field("=1+1"), "'=1+1");
        assert_eq!(csv_field("a, \"b\""), "\"a, \"\"b\"\"\"");
        assert_eq!(csv_field("-2,x"), "\"'-2,x\"");
        assert_eq!(json_text("a\"\\\u{1}é"), "\"a\\\"\\\\\\u0001é\"");
    }

    #[test]
    fn sample_exports() {
        let history = crate::sample::history(1_798_700_000);
        let csv = csv(&history);
        assert_eq!(csv.lines().count(), history.devices.len() + 1);
        assert!(csv.contains("Kitchen TV"));
        let json = json(&history);
        assert_eq!(json.matches("\"mac\"").count(), history.devices.len());
        assert_eq!(json.matches('{').count(), json.matches('}').count());
    }
}
