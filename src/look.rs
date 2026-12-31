//! Colours and the plain, square style. The colours are those of the Ubuntu and GNOME terminals.
use eframe::egui::{self, Color32, CornerRadius, FontId, Shadow, Stroke, TextStyle, Theme};

pub struct Colours {
    pub back: Color32,
    pub bar: Color32,
    pub stripe: Color32,
    pub edge: Color32,
    pub text: Color32,
    pub dim: Color32,
    pub here: Color32,
    pub pick: Color32,
    pub new: Color32,
    pub bad: Color32,
}

const fn rgb(hex: u32) -> Color32 {
    Color32::from_rgb((hex >> 16) as u8, (hex >> 8) as u8, hex as u8)
}

pub const DARK: Colours = Colours {
    back: rgb(0x300a24), bar: rgb(0x2c2c2c), stripe: rgb(0x3a142e), edge: rgb(0x5e4a57), text: rgb(0xeeeeec),
    dim: rgb(0xb5a6b0), here: rgb(0x8ae234), pick: rgb(0x2a4a6d), new: rgb(0xfce94f), bad: rgb(0xff6b6b),
};
pub const LIGHT: Colours = Colours {
    back: rgb(0xffffff), bar: rgb(0xebebeb), stripe: rgb(0xf5f5f5), edge: rgb(0xb0b0b0), text: rgb(0x171421),
    dim: rgb(0x5e5c64), here: rgb(0x1c7a4e), pick: rgb(0xc4dcf5), new: rgb(0x8a6100), bad: rgb(0xc01c28),
};

pub fn colours(ui: &egui::Ui) -> &'static Colours {
    if ui.visuals().dark_mode { &DARK } else { &LIGHT }
}

pub fn apply(ctx: &egui::Context) {
    for (theme, c) in [(Theme::Dark, &DARK), (Theme::Light, &LIGHT)] {
        ctx.style_mut_of(theme, |style| {
            style.text_styles = [
                (TextStyle::Heading, FontId::proportional(18.0)),
                (TextStyle::Body, FontId::proportional(14.0)),
                (TextStyle::Button, FontId::proportional(14.0)),
                (TextStyle::Monospace, FontId::monospace(13.0)),
                (TextStyle::Small, FontId::proportional(12.0)),
            ]
            .into();
            style.animation_time = 0.0;
            style.spacing.button_padding = egui::vec2(8.0, 4.0);
            style.spacing.item_spacing = egui::vec2(8.0, 6.0);
            let v = &mut style.visuals;
            v.panel_fill = c.back;
            v.window_fill = c.back;
            v.extreme_bg_color = c.back;
            v.faint_bg_color = c.stripe;
            v.window_stroke = Stroke::new(1.0, c.edge);
            v.window_shadow = Shadow::NONE;
            v.popup_shadow = Shadow::NONE;
            v.window_corner_radius = CornerRadius::ZERO;
            v.menu_corner_radius = CornerRadius::ZERO;
            v.selection.bg_fill = c.pick;
            v.selection.stroke = Stroke::new(1.0, c.text);
            v.weak_text_color = Some(c.dim);
            v.warn_fg_color = c.new;
            v.error_fg_color = c.bad;
            let w = &mut v.widgets;
            for (state, fill) in [(&mut w.noninteractive, c.back), (&mut w.inactive, c.bar), (&mut w.hovered, c.pick), (&mut w.active, c.pick), (&mut w.open, c.bar)] {
                state.corner_radius = CornerRadius::ZERO;
                state.expansion = 0.0;
                state.bg_fill = fill;
                state.weak_bg_fill = fill;
                state.bg_stroke = Stroke::new(1.0, c.edge);
                state.fg_stroke = Stroke::new(1.0, c.text);
            }
        });
    }
}
