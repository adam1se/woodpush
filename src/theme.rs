use eframe::egui::{self, Color32, CornerRadius, FontFamily, FontId, Stroke, TextStyle};

pub const BG: Color32 = Color32::from_rgb(22, 24, 27);
pub const PANEL: Color32 = Color32::from_rgb(31, 34, 38);
pub const CARD: Color32 = Color32::from_rgb(38, 42, 47);
pub const BORDER: Color32 = Color32::from_rgb(53, 58, 65);
pub const TEXT: Color32 = Color32::from_rgb(236, 231, 223);
pub const MUTED: Color32 = Color32::from_rgb(154, 160, 166);
pub const WALNUT: Color32 = Color32::from_rgb(190, 139, 91);
pub const WALNUT_SOFT: Color32 = Color32::from_rgb(72, 56, 42);
pub const LIGHT_SQUARE: Color32 = Color32::from_rgb(232, 220, 196);
pub const DARK_SQUARE: Color32 = Color32::from_rgb(154, 115, 80);
pub const GOOD: Color32 = Color32::from_rgb(126, 178, 121);
pub const WARN: Color32 = Color32::from_rgb(224, 164, 88);

pub fn apply(ctx: &egui::Context) {
    let mut style = (*ctx.style()).clone();
    style.visuals = egui::Visuals::dark();
    style.visuals.override_text_color = Some(TEXT);
    style.visuals.panel_fill = BG;
    style.visuals.window_fill = PANEL;
    style.visuals.extreme_bg_color = Color32::from_rgb(24, 27, 30);
    style.visuals.selection.bg_fill = WALNUT_SOFT;
    style.visuals.selection.stroke = Stroke::new(1.0_f32, WALNUT);
    style.visuals.hyperlink_color = WALNUT;
    style.visuals.warn_fg_color = WARN;
    style.visuals.error_fg_color = Color32::from_rgb(224, 120, 110);
    style.spacing.item_spacing = egui::vec2(10.0, 10.0);
    style.spacing.button_padding = egui::vec2(12.0, 8.0);
    style.spacing.menu_margin = egui::Margin::same(8);
    style.spacing.window_margin = egui::Margin::same(16);

    for widget in [
        &mut style.visuals.widgets.noninteractive,
        &mut style.visuals.widgets.inactive,
        &mut style.visuals.widgets.hovered,
        &mut style.visuals.widgets.active,
        &mut style.visuals.widgets.open,
    ] {
        widget.corner_radius = CornerRadius::same(8);
        widget.bg_stroke = Stroke::new(1.0_f32, BORDER);
        widget.fg_stroke = Stroke::new(1.0_f32, TEXT);
    }
    style.visuals.widgets.noninteractive.bg_fill = PANEL;
    style.visuals.widgets.noninteractive.weak_bg_fill = PANEL;
    style.visuals.widgets.inactive.bg_fill = CARD;
    style.visuals.widgets.inactive.weak_bg_fill = CARD;
    style.visuals.widgets.hovered.bg_fill = Color32::from_rgb(55, 60, 67);
    style.visuals.widgets.hovered.weak_bg_fill = Color32::from_rgb(55, 60, 67);
    style.visuals.widgets.hovered.bg_stroke = Stroke::new(1.0_f32, WALNUT);
    style.visuals.widgets.active.bg_fill = WALNUT_SOFT;
    style.visuals.widgets.active.weak_bg_fill = WALNUT_SOFT;
    style.visuals.widgets.active.bg_stroke = Stroke::new(1.0_f32, WALNUT);

    style.text_styles.insert(
        TextStyle::Heading,
        FontId::new(26.0, FontFamily::Proportional),
    );
    style
        .text_styles
        .insert(TextStyle::Body, FontId::new(15.0, FontFamily::Proportional));
    style.text_styles.insert(
        TextStyle::Button,
        FontId::new(14.0, FontFamily::Proportional),
    );
    style.text_styles.insert(
        TextStyle::Small,
        FontId::new(12.0, FontFamily::Proportional),
    );
    style.text_styles.insert(
        TextStyle::Monospace,
        FontId::new(14.0, FontFamily::Monospace),
    );
    ctx.set_style(style);
}

pub fn card<R>(
    ui: &mut egui::Ui,
    add_contents: impl FnOnce(&mut egui::Ui) -> R,
) -> egui::InnerResponse<R> {
    egui::Frame::new()
        .fill(PANEL)
        .stroke(Stroke::new(1.0_f32, BORDER))
        .corner_radius(CornerRadius::same(12))
        .inner_margin(egui::Margin::same(16))
        .show(ui, add_contents)
}

pub fn heading(ui: &mut egui::Ui, text: &str) {
    ui.label(egui::RichText::new(text).size(17.0).strong().color(TEXT));
}

pub fn muted(ui: &mut egui::Ui, text: impl Into<String>) {
    ui.label(egui::RichText::new(text).size(12.0).color(MUTED));
}

pub fn accent_button(ui: &mut egui::Ui, text: &str) -> egui::Response {
    ui.add(
        egui::Button::new(
            egui::RichText::new(text)
                .strong()
                .color(Color32::from_rgb(28, 22, 17)),
        )
        .fill(WALNUT)
        .stroke(Stroke::NONE)
        .corner_radius(CornerRadius::same(8))
        .min_size(egui::vec2(0.0, 36.0)),
    )
}

pub fn pill(ui: &mut egui::Ui, text: &str, fill: Color32, color: Color32) {
    egui::Frame::new()
        .fill(fill)
        .corner_radius(CornerRadius::same(6))
        .inner_margin(egui::Margin::symmetric(8, 4))
        .show(ui, |ui| {
            ui.label(egui::RichText::new(text).size(12.0).strong().color(color));
        });
}
