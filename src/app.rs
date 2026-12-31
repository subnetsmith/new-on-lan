//! What the app knows and does. ui.rs draws it.
use crate::ip::Mac;
use crate::platform::{self, Interface};
use crate::scan::{self, Message, Scanned};
use crate::store::{self, Device, History};
use crate::{export, look, sample, time, vendor, Args};
use eframe::egui;
use std::collections::{HashMap, VecDeque};
use std::fs;
use std::net::Ipv4Addr;
use std::path::PathBuf;
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// Pings kept per device: five minutes.
pub const PINGS: usize = 300;
pub const EVERY: [u64; 4] = [1, 2, 5, 15];

#[derive(Clone, Copy, PartialEq)]
pub enum Tab {
    Devices,
    Activity,
}

#[derive(Clone, Copy, PartialEq)]
pub enum Column {
    Status,
    Name,
    Ip,
    Maker,
    Mac,
    Last,
}

pub struct Export {
    pub path: String,
    pub exists: bool,
    pub error: String,
}

pub struct App {
    pub cards: Vec<Interface>,
    pub card: usize,
    /// The network on screen; None while the sample is.
    pub id: Option<String>,
    pub is_sample: bool,
    pub history: History,
    dir: Option<PathBuf>,
    /// Held for as long as the app runs, so a second window knows not to write.
    _lock: Option<fs::File>,
    pub changed: bool,

    pub selected: Option<Mac>,
    pub filter: String,
    pub sort: (Column, bool),
    pub tab: Tab,
    pub hours: i64,
    pub export: Option<Export>,
    pub forget: bool,
    pub status: (String, bool),

    pub scanning: Option<f32>,
    pub watching: bool,
    pub every: u64,
    next_scan: Instant,
    pub pings: HashMap<Mac, VecDeque<Option<f32>>>,
    pub ping_paused: bool,
    target: Arc<Mutex<Option<Ipv4Addr>>>,
    send: Sender<Message>,
    receive: Receiver<Message>,

    pub screenshot: Option<PathBuf>,
    frames: u32,
}

impl App {
    pub fn new(ctx: &egui::Context, args: Args) -> App {
        look::apply(ctx);
        time::set_offset(platform::time_offset());
        let (send, receive) = channel();
        let target = Arc::new(Mutex::new(None));
        let for_repaint = ctx.clone();
        scan::start_pinging(target.clone(), send.clone(), move || for_repaint.request_repaint());
        let mut app = App {
            cards: Vec::new(),
            card: 0,
            id: None,
            is_sample: true,
            history: History::default(),
            dir: None,
            _lock: None,
            changed: false,
            selected: None,
            filter: String::new(),
            sort: (Column::Ip, true),
            tab: Tab::Devices,
            hours: 24,
            export: None,
            forget: false,
            status: Default::default(),
            scanning: None,
            watching: false,
            every: 2,
            next_scan: Instant::now(),
            pings: HashMap::new(),
            ping_paused: false,
            target,
            send,
            receive,
            screenshot: args.screenshot,
            frames: 0,
        };
        if app.screenshot.is_some() {
            // the picture is the same on every computer, whatever network it is on
            ctx.set_theme(if args.light { egui::Theme::Light } else { egui::Theme::Dark });
            let ip = Ipv4Addr::new(192, 168, 1, 21);
            let range = crate::ip::Range::around(ip, 24).expect("a home range");
            app.cards = vec![Interface { name: "Ethernet".into(), ip, mac: Some(sample::OWN), range, router: Some(sample::ROUTER), dns: vec![] }];
            app.show_sample();
            return app;
        }
        let problem = app.open_folder(args.data);
        app.refresh_cards();
        app.open_network();
        if let Some(problem) = problem {
            app.status = (problem, true);
        }
        app
    }

    /// Finds or makes the folder for the history. Returns what is wrong, if anything.
    fn open_folder(&mut self, given: Option<PathBuf>) -> Option<String> {
        let Some(dir) = given.or_else(platform::data_dir) else {
            return Some("Found no folder to keep the history in, so nothing will be saved. Start with --data FOLDER.".into());
        };
        let lock = fs::create_dir_all(&dir).and_then(|()| fs::File::create(dir.join("lock")));
        match lock {
            Err(e) => Some(format!("Cannot use {}: {e}. Nothing will be saved.", dir.display())),
            Ok(file) => match file.try_lock() {
                Ok(()) => {
                    self.dir = Some(dir);
                    self._lock = Some(file);
                    None
                }
                Err(_) => Some("new-on-lan is already open. This second window will not save anything.".into()),
            },
        }
    }

    pub fn current(&self) -> Option<&Interface> {
        self.cards.get(self.card)
    }

    pub fn refresh_cards(&mut self) {
        match platform::interfaces() {
            Ok(cards) => {
                let same = |a: &Interface, b: &Interface| a.name == b.name && a.range == b.range;
                let kept = self.current().and_then(|old| cards.iter().position(|c| same(c, old)));
                // a scan or a watch belongs to one network, so keep it on the list while it runs
                if kept.is_some() || !(self.watching || self.scanning.is_some()) {
                    self.cards = cards;
                    self.card = kept.unwrap_or(0);
                }
            }
            Err(e) => self.status = (e, true),
        }
    }

    /// Shows what is saved for the chosen network, without sending anything.
    pub fn open_network(&mut self) {
        self.save();
        self.select(None);
        self.id = None;
        self.history = History::default();
        let Some(card) = self.current() else {
            self.show_sample();
            self.status = ("Found no home network. Connect to one, then come back to this window.".into(), true);
            return;
        };
        if let Some(id) = scan::known_id(card).filter(|id| self.file(id).is_some_and(|f| f.exists())) {
            if self.load(&id) {
                self.is_sample = false;
                self.status = (format!("Last scan: {}. Press Scan for who is here now.", time::full(self.history.last_scan())), false);
            }
        } else {
            self.show_sample();
        }
    }

    fn show_sample(&mut self) {
        self.id = None;
        self.is_sample = true;
        self.history = sample::history(time::now());
        self.pings = HashMap::from([(sample::SELECTED, sample::pings().into())]);
        self.selected = Some(sample::SELECTED);
        self.status = ("These devices are made up. Press Scan to see your own.".into(), false);
    }

    fn file(&self, id: &str) -> Option<PathBuf> {
        Some(self.dir.as_ref()?.join(format!("{id}.tsv")))
    }

    /// False when there is a history that cannot be read: then nothing may be written either.
    fn load(&mut self, id: &str) -> bool {
        let loaded = self.file(id).map_or(Ok(Default::default()), |f| store::load(&f));
        match loaded {
            Ok((history, note)) => {
                self.history = history;
                self.id = Some(id.to_string());
                if let Some(note) = note {
                    self.status = (note, true);
                }
                true
            }
            Err(e) => {
                self.status = (e, true);
                false
            }
        }
    }

    pub fn save(&mut self) {
        if !std::mem::take(&mut self.changed) {
            return;
        }
        if let Some(file) = self.id.as_ref().and_then(|id| self.file(id)) {
            if let Err(e) = store::save(&file, &self.history) {
                self.status = (e, true);
                self.changed = true;
            }
        }
    }

    pub fn select(&mut self, mac: Option<Mac>) {
        if self.selected != mac {
            self.save();
            self.selected = mac;
            self.forget = false;
        }
    }

    pub fn start_scan(&mut self, ctx: &egui::Context) {
        let Some(card) = self.current().cloned() else { return };
        if self.scanning.is_some() {
            return;
        }
        self.scanning = Some(0.0);
        let expected = self.id.clone().filter(|_| self.watching);
        let (send, ctx) = (self.send.clone(), ctx.clone());
        std::thread::spawn(move || {
            let result = scan::scan(&card, expected.as_deref(), |part| {
                let _ = send.send(Message::Progress(part));
                ctx.request_repaint();
            });
            let _ = send.send(Message::Done(result));
            ctx.request_repaint();
        });
    }

    pub fn watch(&mut self, on: bool) {
        self.watching = on;
        self.next_scan = Instant::now();
        if on && self.is_sample {
            self.status = ("Watching starts with a first scan.".into(), false);
        }
    }

    /// Seconds until the next scan of a watch.
    pub fn next_in(&self) -> u64 {
        self.next_scan.saturating_duration_since(Instant::now()).as_secs()
    }

    fn scanned(&mut self, scanned: Scanned, ctx: &egui::Context) {
        self.status = Default::default();
        if self.id.as_ref() != Some(&scanned.id) {
            self.save();
            self.select(None);
            self.pings.clear();
            if !self.load(&scanned.id) {
                self.watching = false;
                return;
            }
            self.is_sample = false;
        }
        let note = std::mem::take(&mut self.status);
        let now = time::now();
        time::set_offset(platform::time_offset());
        let first = self.history.watched.is_empty();
        let new = self.history.add(&scanned.seen, now);
        self.changed = true;
        let here = self.history.devices.values().filter(|d| self.history.is_here(d)).count();
        let time = time::clock(now);
        self.status = match new.as_slice() {
            _ if first => (format!("{time}  Found {here}. This is the starting list; anything that joins later is marked NEW."), false),
            [] => (format!("{time}  Found {here}, nothing new."), false),
            [mac] => (format!("{time}  New device: {}", self.describe(*mac)), true),
            several => (format!("{time}  {} new devices.", several.len()), true),
        };
        if !note.0.is_empty() {
            self.status = note;
        }
        if !new.is_empty() {
            // flashes the taskbar button when the window is behind others
            ctx.send_viewport_cmd(egui::ViewportCommand::RequestUserAttention(egui::UserAttentionType::Informational));
        }
        self.save();
    }

    pub fn describe(&self, mac: Mac) -> String {
        let device = &self.history.devices[&mac];
        let ip = device.ips.first().map(|ip| ip.to_string()).unwrap_or_default();
        let words = [device.label(), vendor::maker(mac), &ip];
        words.into_iter().filter(|w| !w.is_empty()).collect::<Vec<_>>().join(", ")
    }

    pub fn is_router(&self, device: &Device) -> bool {
        self.current().and_then(|c| c.router).is_some_and(|r| device.ips.contains(&r))
    }

    pub fn is_own(&self, mac: Mac) -> bool {
        if self.is_sample { mac == sample::OWN } else { self.current().is_some_and(|c| c.mac == Some(mac)) }
    }

    /// The address to ping: only a real device, on the network this computer is on right now.
    pub fn ping_target(&self) -> Option<Ipv4Addr> {
        if self.is_sample || self.ping_paused {
            return None;
        }
        let ip = *self.history.devices.get(&self.selected?)?.ips.first()?;
        self.current().is_some_and(|c| c.range.contains(ip)).then_some(ip)
    }

    /// The devices to list, filtered and sorted.
    pub fn rows(&self) -> Vec<Mac> {
        let wanted = self.filter.trim().to_lowercase();
        let mut rows: Vec<(&Mac, &Device)> = self
            .history
            .devices
            .iter()
            .filter(|(mac, d)| {
                let ips: String = d.ips.iter().map(|ip| format!("{ip} ")).collect();
                wanted.is_empty() || format!("{} {} {ips}{mac} {}", d.name, d.host, vendor::maker(**mac)).to_lowercase().contains(&wanted)
            })
            .collect();
        let (column, up) = self.sort;
        rows.sort_by(|(am, a), (bm, b)| {
            let text = |s: &str| (s.is_empty(), s.to_lowercase()); // blanks last
            let order = match column {
                Column::Status => (a.known, !self.history.is_here(a)).cmp(&(b.known, !self.history.is_here(b))),
                Column::Name => text(a.label()).cmp(&text(b.label())),
                Column::Ip => a.ips.cmp(&b.ips),
                Column::Maker => text(vendor::maker(**am)).cmp(&text(vendor::maker(**bm))),
                Column::Mac => am.cmp(bm),
                Column::Last => b.last().cmp(&a.last()),
            };
            let order = if up { order } else { order.reverse() };
            order.then(a.ips.cmp(&b.ips))
        });
        rows.into_iter().map(|(mac, _)| *mac).collect()
    }

    pub fn open_export(&mut self) {
        let home = std::env::home_dir().unwrap_or_default();
        let downloads = home.join("Downloads");
        let dir = if downloads.is_dir() { downloads } else { home };
        let path = dir.join(format!("new-on-lan-{}.csv", time::date(time::now())));
        self.export = Some(Export { path: path.display().to_string(), exists: false, error: String::new() });
    }

    pub fn write_export(&mut self) {
        let Some(form) = &mut self.export else { return };
        let path = PathBuf::from(form.path.trim());
        let text = match path.extension().and_then(|e| e.to_str()) {
            Some("json") => export::json(&self.history),
            Some("csv") => export::csv(&self.history),
            _ => {
                form.error = "End the name in .csv or .json, so I know which one to write.".into();
                return;
            }
        };
        match export::write(&path, &text, form.exists) {
            Ok(()) => {
                self.status = (format!("Saved {}", path.display()), false);
                self.export = None;
            }
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
                form.exists = true;
                form.error = "There is already a file with that name.".into();
            }
            Err(e) => form.error = format!("Cannot write it: {e}"),
        }
    }

    fn take_screenshot(&mut self, ctx: &egui::Context) {
        self.frames += 1;
        ctx.request_repaint();
        // the first frames still settle sizes
        if self.frames != 10 {
            return;
        }
        let Some(path) = self.screenshot.clone() else { return };
        ctx.request_screenshot(move |image| {
            let [width, height] = image.resolution().map(|n| n as u32);
            let rgba = image.pixels().iter().flat_map(|p| p.to_array()).collect();
            let png = eframe::icon_data::IconDataExt::to_png_bytes(&egui::IconData { rgba, width, height });
            let done = png.and_then(|bytes| fs::write(&path, bytes).map_err(|e| e.to_string()));
            if let Err(e) = &done {
                eprintln!("Cannot save {}: {e}", path.display());
            }
            std::process::exit(done.is_err() as i32);
        });
    }
}

impl eframe::App for App {
    /// Runs before each frame, and also while the window is minimised, so watching goes on.
    fn logic(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        while let Ok(message) = self.receive.try_recv() {
            match message {
                Message::Progress(part) => self.scanning = Some(part),
                Message::Done(result) => {
                    self.scanning = None;
                    self.next_scan = Instant::now() + Duration::from_secs(self.every * 60);
                    match result {
                        Ok(scanned) => self.scanned(scanned, ctx),
                        Err(e) => self.status = (e, true),
                    }
                }
                Message::Ping(ip, result) => {
                    // an answer can arrive just after the selection has changed
                    let mac = self.selected.filter(|_| self.ping_target() == Some(ip));
                    match (mac, result) {
                        (Some(mac), Ok(ms)) => {
                            let list = self.pings.entry(mac).or_default();
                            list.push_back(ms);
                            if list.len() > PINGS {
                                list.pop_front();
                            }
                        }
                        (Some(_), Err(e)) => {
                            self.status = (e, true);
                            self.ping_paused = true;
                        }
                        (None, _) => {}
                    }
                }
            }
        }
        if self.watching && self.scanning.is_none() {
            if Instant::now() >= self.next_scan {
                self.start_scan(ctx);
            } else {
                ctx.request_repaint_after(Duration::from_secs(1)); // for the countdown
            }
        }
        *self.target.lock().unwrap_or_else(|e| e.into_inner()) = self.ping_target();
    }

    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        self.draw(ui);
        if self.screenshot.is_some() {
            self.take_screenshot(ui.ctx());
        }
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        self.save();
    }
}
