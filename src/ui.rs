//! Drawing the window. Decisions live in app.rs; this file shows them and passes clicks on.
use crate::app::{App, Column, Tab, EVERY, PINGS};
use crate::ip::{clean, Mac};
use crate::look::colours;
use crate::store::Event;
use crate::{graph, time, vendor};
use eframe::egui::{self, accesskit::Role, vec2, Align, Align2, Color32, FontId, Key, Layout, Modifiers, Rect, RichText, Sense, WidgetInfo};

const COLUMNS: [(Column, &str, f32); 6] = [
    (Column::Status, "", 52.0),
    (Column::Name, "Name", 170.0),
    (Column::Ip, "IP address", 134.0),
    (Column::Maker, "Maker", 170.0),
    (Column::Mac, "MAC address", 156.0),
    (Column::Last, "Last seen", 136.0),
];
const ROW: f32 = 24.0;

/// Gives a screen reader words for something that has no text label.
fn say(response: &egui::Response, role: Role, words: String) {
    response.widget_info(|| WidgetInfo::labeled(role, response.enabled(), &words));
}

impl App {
    pub fn draw(&mut self, ui: &mut egui::Ui) {
        self.keys(ui);
        let bar = egui::Frame::new().fill(colours(ui).bar).inner_margin(8.0);
        egui::Panel::top("controls").frame(bar).show(ui, |ui| self.controls(ui));
        egui::Panel::bottom("status").frame(bar).show(ui, |ui| self.status_line(ui));
        let side = egui::Frame::new().fill(colours(ui).back).inner_margin(12.0);
        if self.selected.is_some_and(|mac| self.history.devices.contains_key(&mac)) {
            egui::Panel::right("device").frame(side).default_size(350.0).min_size(300.0).max_size(520.0).show(ui, |ui| {
                egui::ScrollArea::vertical().auto_shrink(false).show(ui, |ui| self.device(ui));
            });
        }
        let main = egui::Frame::new().fill(colours(ui).back).inner_margin(8.0);
        egui::CentralPanel::default().frame(main).show(ui, |ui| {
            self.tabs(ui);
            match self.tab {
                Tab::Devices => self.table(ui),
                Tab::Activity => self.activity(ui),
            }
        });
        self.export_window(ui);
    }

    fn keys(&mut self, ui: &egui::Ui) {
        let ctx = ui.ctx();
        // coming back to the window is a good moment to notice a new cable or Wi-Fi
        if ctx.input(|i| i.events.iter().any(|e| matches!(e, egui::Event::WindowFocused(true)))) && self.screenshot.is_none() {
            let before = self.current().cloned();
            self.refresh_cards();
            if self.is_sample && self.current() != before.as_ref() && self.scanning.is_none() {
                self.open_network();
            }
        }
        if ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::F5)) {
            self.start_scan(ctx);
        }
        if ctx.input_mut(|i| i.consume_key(Modifiers::COMMAND, Key::E)) && !self.is_sample {
            self.open_export();
        }
        if ctx.input(|i| i.key_pressed(Key::Escape)) {
            if self.export.is_some() {
                self.export = None;
            } else {
                self.select(None);
            }
        }
        // arrows move through the list, unless they belong to a text box or a button
        if self.tab == Tab::Devices && self.export.is_none() && ctx.memory(|m| m.focused().is_none()) {
            let step = ctx.input(|i| i.key_pressed(Key::ArrowDown) as i32 - i.key_pressed(Key::ArrowUp) as i32);
            let rows = self.rows();
            if step != 0 && !rows.is_empty() {
                let at = rows.iter().position(|m| Some(*m) == self.selected);
                let next = at.map_or(0, |i| (i as i32 + step).clamp(0, rows.len() as i32 - 1) as usize);
                self.select(Some(rows[next]));
            }
        }
    }

    fn controls(&mut self, ui: &mut egui::Ui) {
        let busy = self.scanning.is_some();
        ui.horizontal(|ui| {
            let ready = !busy && self.current().is_some();
            if ui.add_enabled(ready, egui::Button::new("Scan")).on_hover_text("Look once (F5)").clicked() {
                self.start_scan(ui.ctx());
            }
            let text = if self.watching { "Stop watching" } else { "Start watching" };
            if ui.add_enabled(self.watching || self.current().is_some(), egui::Button::new(text)).on_hover_text("Scan again and again, for as long as this window is open").clicked() {
                self.watch(!self.watching);
            }
            let every = egui::ComboBox::from_id_salt("every").selected_text(format!("every {} min", self.every)).width(100.0).show_ui(ui, |ui| {
                for minutes in EVERY {
                    let choice = ui.selectable_value(&mut self.every, minutes, format!("every {minutes} min"));
                    if choice.changed() && self.watching {
                        self.watch(true);
                    }
                    if choice.clicked() {
                        ui.close(); // a mouse click closes the list by itself, Enter does not
                    }
                }
            });
            say(&every.response, Role::ComboBox, format!("Watch every {} min", self.every));
            ui.separator();
            let name = |i: usize, app: &App| app.cards.get(i).map_or("no network".into(), |c| format!("{}, {}", clean(&c.name, 30), c.range));
            let mut chosen = self.card;
            ui.add_enabled_ui(!busy && !self.watching, |ui| {
                let network = egui::ComboBox::from_id_salt("network").selected_text(name(self.card, self)).width(240.0).show_ui(ui, |ui| {
                    for i in 0..self.cards.len() {
                        if ui.selectable_value(&mut chosen, i, name(i, self)).clicked() {
                            ui.close();
                        }
                    }
                });
                say(&network.response, Role::ComboBox, format!("Network: {}", name(self.card, self)));
            });
            if chosen != self.card {
                self.card = chosen;
                self.open_network();
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if ui.add_enabled(!self.is_sample, egui::Button::new("Export...")).on_hover_text("Save the list as CSV or JSON (Ctrl+E)").clicked() {
                    self.open_export();
                }
            });
        });
        let line = match (self.scanning, self.current()) {
            (_, None) => "This computer is not on a home network (10.x, 172.16-31.x or 192.168.x).".into(),
            (Some(part), Some(c)) => format!("Asking {} addresses, {} to {}: {:.0}%", c.range.count(), c.range.first(), c.range.last(), part * 100.0),
            (None, Some(c)) => {
                let next = if self.watching { format!("Next scan in {} s. It", self.next_in()) } else { "Scan".into() };
                format!("{next} will ask {} addresses, {} to {}, who is there. Nothing outside this network.", c.range.count(), c.range.first(), c.range.last())
            }
        };
        ui.label(RichText::new(line).color(colours(ui).dim));
    }

    fn status_line(&mut self, ui: &mut egui::Ui) {
        let c = colours(ui);
        ui.horizontal(|ui| {
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let all = &self.history.devices;
                let here = all.values().filter(|d| self.history.is_here(d)).count();
                let new = all.values().filter(|d| !d.known).count();
                ui.label(RichText::new(format!("{here} here, {} away, {new} new", all.len() - here)).color(c.dim));
                ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                    let colour = if self.status.1 { c.new } else { c.text };
                    ui.add(egui::Label::new(RichText::new(&self.status.0).color(colour)).truncate());
                });
            });
        });
    }

    fn tabs(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            ui.selectable_value(&mut self.tab, Tab::Devices, "Devices");
            ui.selectable_value(&mut self.tab, Tab::Activity, "Activity");
            ui.separator();
            let box_ = egui::TextEdit::singleline(&mut self.filter).hint_text("Find a name, address or maker").desired_width(220.0).char_limit(100);
            say(&ui.add(box_), Role::TextInput, "Find".into());
            if self.history.devices.values().any(|d| !d.known) && ui.button("All new ones are fine").on_hover_text("Take the NEW mark off every device").clicked() {
                self.history.devices.values_mut().for_each(|d| d.known = true);
                self.changed = true;
                self.save();
            }
        });
        ui.add_space(4.0);
    }

    fn table(&mut self, ui: &mut egui::Ui) {
        let c = colours(ui);
        let rows = self.rows();
        let wide: f32 = COLUMNS.iter().map(|c| c.2).sum();
        egui::ScrollArea::horizontal().auto_shrink(false).show(ui, |ui| {
            // spare room goes to the two columns with long text
            let extra = ((ui.available_width() - wide) / 2.0).max(0.0);
            let width = |i: usize| COLUMNS[i].2 + if matches!(COLUMNS[i].0, Column::Name | Column::Maker) { extra } else { 0.0 };
            let total = wide + 2.0 * extra;
            ui.spacing_mut().item_spacing = vec2(0.0, 0.0);
            ui.horizontal(|ui| {
                for (i, (column, title, _)) in COLUMNS.iter().enumerate() {
                    let (rect, response) = ui.allocate_exact_size(vec2(width(i), ROW), Sense::click());
                    let sorted = self.sort.0 == *column;
                    let title = if title.is_empty() { "Status" } else { title };
                    response.widget_info(|| WidgetInfo::selected(Role::Button, true, sorted, format!("Sort by {title}")));
                    let colour = if response.hovered() || response.has_focus() { c.text } else { c.dim };
                    let at = ui.painter().text(rect.left_center() + vec2(6.0, 0.0), Align2::LEFT_CENTER, title, FontId::proportional(13.0), colour);
                    if sorted {
                        // drawn, because the built-in font has no small arrows
                        let (x, y, d) = (at.right() + 9.0, rect.center().y, if self.sort.1 { -3.0 } else { 3.0 });
                        let points = vec![egui::pos2(x - 4.0, y - d), egui::pos2(x + 4.0, y - d), egui::pos2(x, y + d)];
                        ui.painter().add(egui::Shape::convex_polygon(points, colour, egui::Stroke::NONE));
                    }
                    if response.clicked() {
                        self.sort = (*column, !(sorted && self.sort.1));
                    }
                }
            });
            ui.painter().hline(ui.min_rect().x_range(), ui.min_rect().bottom(), egui::Stroke::new(1.0, c.edge));
            if rows.is_empty() {
                ui.add_space(20.0);
                ui.label(if self.filter.is_empty() { "Nothing here yet. Press Scan." } else { "No device matches." });
            }
            let now = time::now();
            egui::ScrollArea::vertical().auto_shrink(false).show_rows(ui, ROW, rows.len(), |ui, visible| {
                for i in visible {
                    self.row(ui, i, rows[i], total, &width, now);
                }
            });
        });
    }

    fn row(&mut self, ui: &mut egui::Ui, i: usize, mac: Mac, total: f32, width: &impl Fn(usize) -> f32, now: i64) {
        let c = colours(ui);
        let device = &self.history.devices[&mac];
        let (rect, response) = ui.allocate_exact_size(vec2(total, ROW), Sense::click());
        let picked = self.selected == Some(mac);
        let here = self.history.is_here(device);
        let status = if !device.known { "NEW" } else if here { "here" } else { "away" };
        let mut ip = device.ips.first().map(|ip| ip.to_string()).unwrap_or_default();
        if device.ips.len() > 1 {
            ip += &format!(" +{}", device.ips.len() - 1);
        }
        let last = if here { "now".to_string() } else { time::short(device.last(), now) };
        let texts = [status.to_string(), device.label().to_string(), ip, vendor::maker(mac).to_string(), mac.to_string(), last];
        response.widget_info(|| WidgetInfo::selected(Role::Button, true, picked, texts.join(", ")));
        let fill = if picked { c.pick } else if i % 2 == 1 { c.stripe } else { Color32::TRANSPARENT };
        ui.painter().rect_filled(rect, 0.0, fill);
        if response.hovered() || response.has_focus() {
            ui.painter().rect_stroke(rect, 0.0, egui::Stroke::new(1.0, c.edge), egui::StrokeKind::Inside);
        }
        let mut x = rect.left();
        for (i, text) in texts.iter().enumerate() {
            let cell = Rect::from_min_size(egui::pos2(x, rect.top()), vec2(width(i) - 6.0, ROW));
            x += width(i);
            let colour = match COLUMNS[i].0 {
                Column::Status if !device.known => c.new,
                Column::Status if here => c.here,
                Column::Maker | Column::Mac | Column::Status => c.dim,
                _ if here => c.text,
                _ => c.dim,
            };
            let font = if matches!(COLUMNS[i].0, Column::Ip | Column::Mac) { FontId::monospace(13.0) } else { FontId::proportional(14.0) };
            ui.painter_at(cell).text(cell.left_center() + vec2(6.0, 0.0), Align2::LEFT_CENTER, text, font, colour);
        }
        if response.clicked() {
            self.select(if picked { None } else { Some(mac) });
        }
    }

    fn activity(&mut self, ui: &mut egui::Ui) {
        let c = colours(ui);
        let wanted = self.filter.trim().to_lowercase();
        let events: Vec<_> = self.history.events().into_iter().map(|(at, mac, event)| (at, mac, event, self.describe(mac))).filter(|e| e.3.to_lowercase().contains(&wanted)).collect();
        let note = "Who came and went while scanning ran, newest first. \"Left\" is the last time it was seen, once over 10 minutes have passed.";
        ui.label(RichText::new(note).color(c.dim));
        if events.is_empty() {
            ui.add_space(20.0);
            ui.label(if wanted.is_empty() { "Nothing yet. Press Start watching and leave the window open." } else { "Nothing matches." });
        }
        let mut pick = None;
        egui::ScrollArea::vertical().auto_shrink(false).show_rows(ui, ROW, events.len(), |ui, visible| {
            for (at, mac, event, text) in &events[visible] {
                let (word, colour) = match event {
                    Event::New => ("NEW", c.new),
                    Event::Came => ("came", c.here),
                    Event::Left => ("left", c.dim),
                };
                ui.horizontal(|ui| {
                    ui.label(RichText::new(time::full(*at)).monospace().color(c.dim));
                    ui.add_sized([48.0, ROW - 6.0], egui::Label::new(RichText::new(word).color(colour)));
                    if ui.add(egui::Label::new(text).truncate().sense(Sense::click())).clicked() {
                        pick = Some(*mac);
                    }
                });
            }
        });
        if pick.is_some() {
            self.select(pick);
        }
    }

    fn device(&mut self, ui: &mut egui::Ui) {
        let c = colours(ui);
        let Some(mac) = self.selected else { return };
        let (own, target) = (self.is_own(mac), self.ping_target());
        let router = self.history.devices.get(&mac).is_some_and(|d| self.is_router(d));
        let here = self.history.devices.get(&mac).is_some_and(|d| self.history.is_here(d));
        let Some(device) = self.history.devices.get_mut(&mac) else { return };
        ui.horizontal(|ui| {
            let title = if device.label().is_empty() { "No name" } else { device.label() };
            ui.add(egui::Label::new(RichText::new(title).heading()).truncate());
        });
        let role = match (router, own) {
            (true, _) => "This is your router.",
            (_, true) => "This is the computer you are using.",
            _ if mac.is_made_up() => "It made up its own MAC address, as phones do, so its maker is unknown.",
            _ => "",
        };
        if !role.is_empty() {
            ui.label(RichText::new(role).color(c.dim));
        }
        egui::Grid::new("facts").num_columns(2).spacing([12.0, 4.0]).show(ui, |ui| {
            let mut fact = |name: &str, value: String| {
                if !value.is_empty() {
                    ui.label(RichText::new(name).color(c.dim));
                    ui.add(egui::Label::new(value).wrap());
                    ui.end_row();
                }
            };
            let mut ips = device.ips.iter().take(4).map(|ip| ip.to_string()).collect::<Vec<_>>().join(", ");
            if device.ips.len() > 4 {
                ips += &format!(" and {} more", device.ips.len() - 4);
            }
            fact("IP address", ips);
            fact("MAC address", mac.to_string());
            fact("Maker", vendor::maker(mac).to_string());
            fact("Calls itself", device.host.clone());
            fact("First seen", time::full(device.first));
            let visit = device.visits.last().map_or(0, |v| v.to - v.from);
            fact("Last seen", if here { format!("now, here for {}", time::length(visit)) } else { format!("{}, stayed {}", time::full(device.last()), time::length(visit)) });
        });
        let mut done = false;
        ui.horizontal(|ui| {
            let label = ui.label("Your name for it");
            let edit = ui.add(egui::TextEdit::singleline(&mut device.name).hint_text("e.g. Kitchen TV").char_limit(63).desired_width(170.0)).labelled_by(label.id);
            if edit.changed() {
                device.name = device.name.replace(['\t', '\n', '\r'], " ");
                device.known = true; // someone who names it knows it
                self.changed = true;
            }
            done = edit.lost_focus();
        });
        if done {
            self.save();
        }
        let known = self.history.devices.get(&mac).is_some_and(|d| d.known);
        let mut remove = false;
        ui.horizontal(|ui| {
            if !known && ui.button("I know this one").clicked() {
                self.history.devices.entry(mac).and_modify(|d| d.known = true);
                self.changed = true;
                self.save();
            }
            if self.forget {
                ui.label("Delete its history?");
                remove = ui.button("Delete").clicked();
                if ui.button("Keep").clicked() {
                    self.forget = false;
                }
            } else if ui.button("Forget...").on_hover_text("Delete this device and its history from the list").clicked() {
                self.forget = true;
            }
        });

        ui.add_space(8.0);
        ui.horizontal(|ui| {
            ui.strong("Ping");
            let note = match target {
                _ if self.is_sample => "made-up times".to_string(),
                Some(ip) => format!("asking {ip} once a second"),
                None if self.ping_paused => "paused".into(),
                None => "not on this network".into(),
            };
            ui.label(RichText::new(note).color(c.dim));
            if !self.is_sample {
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if ui.button(if self.ping_paused { "Resume" } else { "Pause" }).clicked() {
                        self.ping_paused = !self.ping_paused;
                    }
                });
            }
        });
        let none = Default::default();
        let pings = self.pings.get(&mac).unwrap_or(&none);
        graph::ping(ui, pings, PINGS);
        let text = match graph::summary(pings) {
            Some(s) => format!("Best {:.1} ms, usual {:.1} ms, worst {:.1} ms. No answer: {} of {}.", s.best, s.usual, s.worst, s.lost, pings.len()),
            None if pings.len() > 2 => "No answer. It is switched off, asleep, or ignores ping. Many computers and phones do.".into(),
            None => String::new(),
        };
        ui.label(RichText::new(text).color(c.dim));

        ui.add_space(8.0);
        ui.horizontal(|ui| {
            ui.strong("When it was here");
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.selectable_value(&mut self.hours, 168, "7 days");
                ui.selectable_value(&mut self.hours, 24, "24 hours");
            });
        });
        graph::presence(ui, &self.history, &self.history.devices[&mac], self.hours);
        ui.horizontal(|ui| {
            for (colour, text) in [(c.here, "here"), (c.bar, "not here"), (c.back, "nobody was scanning")] {
                let (rect, _) = ui.allocate_exact_size(vec2(12.0, 12.0), Sense::hover());
                ui.painter().rect(rect, 0.0, colour, egui::Stroke::new(1.0, c.edge), egui::StrokeKind::Inside);
                ui.label(RichText::new(text).small().color(c.dim));
            }
        });
        if remove {
            self.history.devices.remove(&mac);
            self.pings.remove(&mac);
            self.changed = true;
            self.select(None);
            self.save();
        }
    }

    fn export_window(&mut self, ui: &mut egui::Ui) {
        let Some(form) = &mut self.export else { return };
        let c = colours(ui);
        let (mut save, mut close) = (false, false);
        egui::Window::new("Export the device list").collapsible(false).resizable(false).min_width(500.0).anchor(Align2::CENTER_CENTER, [0.0, 0.0]).show(ui.ctx(), |ui| {
            let label = ui.label("Save as. End the name in .csv for a spreadsheet, or .json for a script.");
            let edit = ui.add(egui::TextEdit::singleline(&mut form.path).desired_width(f32::INFINITY).char_limit(1000)).labelled_by(label.id);
            if edit.changed() {
                form.exists = false;
                form.error.clear();
            }
            save = edit.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) && !form.exists;
            ui.label(RichText::new("The file holds the names and addresses of everything on your network. Think before you share it.").color(c.dim));
            if !form.error.is_empty() {
                ui.label(RichText::new(&form.error).color(c.bad));
            }
            ui.horizontal(|ui| {
                save |= ui.button(if form.exists { "Replace it" } else { "Save" }).clicked();
                close = ui.button("Cancel").clicked();
            });
        });
        if save {
            self.write_export();
        } else if close {
            self.export = None;
        }
    }
}
