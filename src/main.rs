//! Lists the devices on the home network, remembers when each was there, and flags new ones.
// no console window behind the app on Windows
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app;
mod export;
mod graph;
mod ip;
mod look;
mod names;
mod platform;
mod sample;
mod scan;
mod store;
mod time;
mod ui;
mod vendor;

use eframe::egui;
use std::path::PathBuf;
use std::process::ExitCode;

const USAGE: &str = "usage: new-on-lan [--data FOLDER] [--screenshot OUT.png [--light]]
  --data FOLDER         keep the history in FOLDER
  --screenshot OUT.png  save a picture of the window with sample devices, then exit
  --light               use the light colours for that picture";

#[derive(Default, PartialEq, Debug)]
pub struct Args {
    data: Option<PathBuf>,
    screenshot: Option<PathBuf>,
    light: bool,
}

fn read_args(mut args: impl Iterator<Item = std::ffi::OsString>) -> Option<Args> {
    let mut out = Args::default();
    while let Some(arg) = args.next() {
        match arg.to_str() {
            Some("--data") => out.data = Some(args.next()?.into()),
            Some("--screenshot") => out.screenshot = Some(args.next()?.into()),
            Some("--light") => out.light = true,
            _ => return None,
        }
    }
    Some(out)
}

fn main() -> ExitCode {
    let Some(args) = read_args(std::env::args_os().skip(1)) else {
        eprintln!("{USAGE}");
        return ExitCode::from(2);
    };
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default().with_title("new-on-lan").with_app_id("new-on-lan").with_inner_size([1200.0, 690.0]).with_min_inner_size([760.0, 420.0]),
        ..Default::default()
    };
    match eframe::run_native("new-on-lan", options, Box::new(|cc| Ok(Box::new(app::App::new(&cc.egui_ctx, args))))) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("Cannot open the window: {e}");
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn arguments() {
        let read = |list: &[&str]| read_args(list.iter().map(|s| s.into()));
        assert_eq!(read(&[]), Some(Args::default()));
        assert_eq!(read(&["--screenshot", "a.png", "--light"]).unwrap().screenshot, Some("a.png".into()));
        assert_eq!(read(&["--data"]), None);
        assert_eq!(read(&["--help"]), None);
    }
}
