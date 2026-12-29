use eframe::egui::{
    self, Align, Align2, Color32, ComboBox, FontData, FontDefinitions, FontFamily, FontId, Frame,
    Key, Layout, Pos2, Rect, Response, RichText, Sense, Stroke, StrokeKind, TextStyle, Ui, Vec2,
    WidgetInfo, WidgetText, WidgetType, pos2, vec2,
};
use std::{ops::RangeInclusive, sync::Arc};

pub const BG: Color32 = Color32::from_rgb(0x0c, 0x0c, 0x0c);
pub const SURFACE: Color32 = Color32::from_rgb(0x17, 0x17, 0x17);
pub const RAISED: Color32 = Color32::from_rgb(0x23, 0x23, 0x23);
pub const BORDER: Color32 = Color32::from_rgb(0x30, 0x30, 0x30);
pub const INK: Color32 = Color32::from_rgb(0xf0, 0xf0, 0xf0);
pub const MUTED: Color32 = Color32::from_rgb(0xa1, 0xa1, 0xa1);
pub const PRIMARY: Color32 = Color32::from_rgb(0xc9, 0x4a, 0x00);
pub const HOVER: Color32 = Color32::from_rgb(0xda, 0x5a, 0x1d);
pub const SAGE: Color32 = Color32::from_rgb(0x3d, 0xaa, 0x6d);
pub const DANGER: Color32 = Color32::from_rgb(0xc9, 0x2f, 0x33);
pub const WHITE: Color32 = Color32::WHITE;
pub const LINE: Stroke = Stroke {
    width: 1.0,
    color: BORDER,
};

pub fn install(ctx: &egui::Context) {
    ctx.set_theme(egui::Theme::Dark);
    let mut fonts = FontDefinitions::default();
    let regular = FontFamily::Proportional;
    let semibold = weight();
    let fallback = fonts.families[&regular].clone();
    fonts.families.insert(semibold.clone(), fallback);
    for (key, path, family) in [
        ("segoe", r"C:\Windows\Fonts\segoeui.ttf", regular),
        ("segoe-semibold", r"C:\Windows\Fonts\seguisb.ttf", semibold),
    ] {
        if let Ok(data) = std::fs::read(path) {
            fonts
                .font_data
                .insert(key.into(), Arc::new(FontData::from_owned(data)));
            fonts
                .families
                .get_mut(&family)
                .unwrap()
                .insert(0, key.into());
        }
    }
    ctx.set_fonts(fonts);
    ctx.style_mut(|style| {
        style.text_styles = [
            (TextStyle::Small, FontId::proportional(12.5)),
            (TextStyle::Body, FontId::proportional(14.0)),
            (TextStyle::Button, FontId::proportional(14.0)),
            (TextStyle::Heading, FontId::new(18.0, weight())),
            (TextStyle::Monospace, FontId::proportional(12.5)),
        ]
        .into();
        let mut visuals = egui::Visuals::dark();
        visuals.override_text_color = Some(INK);
        visuals.panel_fill = BG;
        visuals.window_fill = SURFACE;
        visuals.window_stroke = LINE;
        visuals.extreme_bg_color = RAISED;
        visuals.faint_bg_color = SURFACE;
        visuals.window_shadow = egui::epaint::Shadow::NONE;
        visuals.popup_shadow = egui::epaint::Shadow::NONE;
        visuals.selection.bg_fill = RAISED;
        visuals.selection.stroke = Stroke::new(1.0_f32, PRIMARY);
        visuals.hyperlink_color = PRIMARY;
        for widgets in [
            &mut visuals.widgets.noninteractive,
            &mut visuals.widgets.inactive,
            &mut visuals.widgets.hovered,
            &mut visuals.widgets.active,
            &mut visuals.widgets.open,
        ] {
            widgets.bg_fill = RAISED;
            widgets.weak_bg_fill = RAISED;
            widgets.bg_stroke = LINE;
            widgets.fg_stroke = Stroke::new(1.0_f32, INK);
            widgets.corner_radius = 6.into();
            widgets.expansion = 0.0;
        }
        visuals.widgets.hovered.weak_bg_fill = BORDER;
        visuals.widgets.active.bg_stroke = Stroke::new(1.0_f32, PRIMARY);
        visuals.widgets.open.bg_stroke = Stroke::new(1.0_f32, PRIMARY);
        style.visuals = visuals;
        style.spacing.item_spacing = vec2(8.0, 6.0);
        style.spacing.interact_size = vec2(32.0, 28.0);
        style.spacing.button_padding = vec2(10.0, 7.0);
        style.animation_time = 0.16;
    });
}

pub fn weight() -> FontFamily {
    FontFamily::Name("Segoe UI semibold".into())
}

pub fn title(text: &str) -> WidgetText {
    let mut job = egui::text::LayoutJob::default();
    job.append(
        text,
        0.0,
        egui::text::TextFormat {
            font_id: FontId::new(18.0, weight()),
            color: INK,
            line_height: Some(22.5),
            extra_letter_spacing: -0.27,
            ..Default::default()
        },
    );
    job.into()
}

pub fn body(text: impl Into<String>) -> RichText {
    RichText::new(text).size(14.0).line_height(Some(19.6))
}

pub fn label(text: impl Into<String>) -> RichText {
    RichText::new(text)
        .size(12.5)
        .line_height(Some(16.25))
        .color(MUTED)
}

pub fn heading(ui: &mut Ui, text: &str) {
    ui.label(body(text).family(weight()));
}

pub fn tabular(ui: &Ui, text: &str, color: Color32) -> Arc<egui::Galley> {
    let font_id = FontId::proportional(12.5);
    ui.fonts(|fonts| {
        let width = ('0'..='9')
            .map(|digit| fonts.glyph_width(&font_id, digit))
            .fold(0.0, f32::max);
        let mut job = egui::text::LayoutJob::default();
        let format = egui::text::TextFormat {
            font_id: font_id.clone(),
            color,
            line_height: Some(16.25),
            ..Default::default()
        };
        for character in text.chars() {
            let mut format = format.clone();
            let padding = if character.is_ascii_digit() {
                (width - fonts.glyph_width(&font_id, character)) * 0.5
            } else {
                0.0
            };
            format.extra_letter_spacing = padding;
            job.append(character.encode_utf8(&mut [0; 4]), padding, format);
        }
        fonts.layout_job(job)
    })
}

#[derive(Clone, Copy)]
pub enum ButtonStyle {
    Primary,
    Danger,
    Secondary,
    Segment(bool),
    SegmentAction,
    Pill(bool),
}

pub fn button(ui: &mut Ui, text: &str, style: ButtonStyle) -> Response {
    let selected = matches!(style, ButtonStyle::Segment(true) | ButtonStyle::Pill(true));
    let segment = matches!(style, ButtonStyle::Segment(_) | ButtonStyle::SegmentAction);
    let (font, x_pad, y_pad, radius, fill, hover, text_color, border) = match style {
        ButtonStyle::Primary => (
            FontId::new(14.0, weight()),
            16.0,
            8.0,
            6,
            PRIMARY,
            HOVER,
            WHITE,
            Stroke::NONE,
        ),
        ButtonStyle::Danger => (
            FontId::new(14.0, weight()),
            16.0,
            8.0,
            6,
            DANGER,
            DANGER,
            WHITE,
            Stroke::NONE,
        ),
        ButtonStyle::Secondary => (
            FontId::proportional(14.0),
            14.0,
            8.0,
            6,
            RAISED,
            BORDER,
            INK,
            LINE,
        ),
        ButtonStyle::Segment(_) | ButtonStyle::SegmentAction => (
            FontId::new(
                12.5,
                if selected {
                    weight()
                } else {
                    FontFamily::Proportional
                },
            ),
            10.0,
            5.0,
            6,
            if selected { PRIMARY } else { SURFACE },
            if selected { PRIMARY } else { BORDER },
            match style {
                ButtonStyle::Segment(true) => WHITE,
                ButtonStyle::SegmentAction => INK,
                _ => MUTED,
            },
            Stroke::NONE,
        ),
        ButtonStyle::Pill(selected) => (
            FontId::proportional(12.5),
            8.0,
            7.0,
            99,
            if selected { PRIMARY } else { RAISED },
            if selected { HOVER } else { BORDER },
            if selected { WHITE } else { INK },
            if selected { Stroke::NONE } else { LINE },
        ),
    };
    let enabled = ui.is_enabled();
    let text_color = if enabled || (segment && selected) {
        text_color
    } else {
        MUTED
    };
    let galley = ui.painter().layout_no_wrap(text.into(), font, text_color);
    let size = vec2(galley.size().x + 2.0 * x_pad, galley.size().y + 2.0 * y_pad);
    let (rect, response) = ui.allocate_exact_size(size, Sense::click());
    response.widget_info(|| {
        if let ButtonStyle::Segment(_) | ButtonStyle::Pill(_) = style {
            WidgetInfo::selected(WidgetType::SelectableLabel, enabled, selected, text)
        } else {
            WidgetInfo::labeled(WidgetType::Button, enabled, text)
        }
    });
    if ui.is_rect_visible(rect) {
        let hover_progress = ui
            .ctx()
            .animate_bool_with_time(response.id, response.hovered(), 0.16);
        let fill = if enabled {
            fill.lerp_to_gamma(hover, hover_progress)
        } else if segment {
            fill
        } else {
            RAISED
        };
        ui.painter()
            .rect(rect, radius, fill, border, StrokeKind::Inside);
        ui.painter()
            .galley(rect.center() - galley.size() / 2.0, galley, INK);
        focus(
            ui,
            &response,
            radius,
            if text_color == WHITE { WHITE } else { HOVER },
        );
    }
    response
}

pub fn focus(ui: &Ui, response: &Response, radius: u8, color: Color32) {
    if response.has_focus() {
        ui.painter().rect_stroke(
            response.rect,
            radius,
            Stroke::new(1.0_f32, color),
            StrokeKind::Inside,
        );
    }
}

pub fn toggle(ui: &mut Ui, text: &str, value: &mut bool) -> Response {
    let response = ui
        .scope(|ui| {
            if *value {
                let widgets = &mut ui.visuals_mut().widgets;
                for state in [
                    &mut widgets.inactive,
                    &mut widgets.hovered,
                    &mut widgets.active,
                ] {
                    state.bg_fill = PRIMARY;
                    state.weak_bg_fill = PRIMARY;
                    state.bg_stroke = Stroke::NONE;
                    state.fg_stroke.color = WHITE;
                }
            }
            ui.checkbox(value, label(text).color(INK))
        })
        .inner;
    focus(ui, &response, 6, HOVER);
    response
}

pub fn track(ui: &mut Ui, content: impl FnOnce(&mut Ui)) {
    Frame::new()
        .fill(SURFACE)
        .stroke(LINE)
        .corner_radius(6)
        .inner_margin(3)
        .show(ui, |ui| {
            ui.spacing_mut().item_spacing.x = 0.0;
            content(ui);
        });
}

pub fn hairline(ui: &mut Ui, rect: Rect, at_bottom: bool) {
    let y = if at_bottom {
        rect.bottom() - 0.5
    } else {
        rect.top() + 0.5
    };
    ui.painter().hline(rect.x_range(), y, LINE);
}

pub fn divider(ui: &mut Ui) {
    let gap = (14.0 - ui.spacing().item_spacing.y).max(0.0);
    ui.add_space(gap);
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 1.0), Sense::hover());
    hairline(ui, rect, false);
    ui.add_space(gap);
}

pub fn bar(ui: &mut Ui, fraction: f32, color: Color32) {
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 4.0), Sense::hover());
    ui.painter().rect_filled(rect, 2, RAISED);
    let fraction = fraction.clamp(0.0, 1.0);
    if fraction > 0.0 {
        let filled = Rect::from_min_size(rect.min, vec2(rect.width() * fraction, rect.height()));
        ui.painter().rect_filled(filled, 2, color);
    }
}

pub fn dot(ui: &mut Ui, color: Color32) {
    let (rect, _) = ui.allocate_exact_size(Vec2::splat(7.0), Sense::hover());
    ui.painter().circle_filled(rect.center(), 3.5, color);
}

pub fn combo(
    ui: &mut Ui,
    id: &str,
    current: &str,
    width: f32,
    rows: impl FnOnce(&mut Ui),
) -> Response {
    let combo = ui
        .scope(|ui| {
            ui.set_max_width(width);
            ComboBox::from_id_salt(id)
                .selected_text(body(current))
                .width(width)
                .truncate()
                .show_ui(ui, rows)
                .response
        })
        .inner;
    focus(ui, &combo, 6, HOVER);
    combo
}

pub fn slider(
    ui: &mut Ui,
    name: &str,
    value: &mut f32,
    range: RangeInclusive<f32>,
    step: f32,
    display: impl FnOnce(f32) -> String,
) -> bool {
    let min = *range.start();
    let max = *range.end();
    let (rect, mut response) =
        ui.allocate_exact_size(vec2(ui.available_width(), 32.0), Sense::click_and_drag());
    let track = Rect::from_min_max(
        pos2(rect.left() + 7.0, rect.bottom() - 10.0),
        pos2(rect.right() - 7.0, rect.bottom() - 6.0),
    );
    let old = *value;
    if ui.is_enabled() && max > min {
        if (response.clicked() || response.dragged() || response.drag_started())
            && let Some(cursor) = response.interact_pointer_pos()
        {
            let fraction = ((cursor.x - track.left()) / track.width()).clamp(0.0, 1.0);
            *value = if fraction == 1.0 {
                max
            } else {
                (min + (fraction * (max - min) / step).round() * step).clamp(min, max)
            };
            response.request_focus();
        }
        if response.has_focus() {
            ui.input_mut(|input| {
                if input.consume_key(egui::Modifiers::NONE, Key::ArrowLeft) {
                    *value = (*value - step).max(min);
                }
                if input.consume_key(egui::Modifiers::NONE, Key::ArrowRight) {
                    *value = (*value + step).min(max);
                }
                if input.consume_key(egui::Modifiers::NONE, Key::Home) {
                    *value = min;
                }
                if input.consume_key(egui::Modifiers::NONE, Key::End) {
                    *value = max;
                }
            });
        }
    }
    if *value != old {
        response.mark_changed();
    }
    response.widget_info(|| WidgetInfo::slider(ui.is_enabled(), *value as f64, name));
    if ui.is_rect_visible(rect) {
        let fraction = if max > min {
            ((*value - min) / (max - min)).clamp(0.0, 1.0)
        } else {
            0.0
        };
        let x = egui::lerp(track.left()..=track.right(), fraction);
        let painter = ui.painter();
        painter.text(
            rect.left_top(),
            Align2::LEFT_TOP,
            name,
            FontId::proportional(12.5),
            MUTED,
        );
        let number = tabular(
            ui,
            &display(*value),
            if ui.is_enabled() { INK } else { MUTED },
        );
        painter.galley(
            pos2(rect.right() - number.size().x, rect.top()),
            number,
            INK,
        );
        painter.rect_filled(track, 2, RAISED);
        if ui.is_enabled() && x > track.left() {
            painter.rect_filled(
                Rect::from_min_max(track.min, pos2(x, track.bottom())),
                2,
                PRIMARY,
            );
        }
        let thumb = pos2(x, track.center().y);
        painter.circle(
            thumb,
            7.0,
            if ui.is_enabled() { INK } else { MUTED },
            Stroke::new(1.0_f32, BG),
        );
        if response.has_focus() {
            painter.circle_stroke(thumb, 8.5, Stroke::new(1.0_f32, HOVER));
        }
    }
    response.drag_stopped()
        || (response.changed() && !response.dragged() && !response.drag_started())
}

pub fn right(ui: &mut Ui, content: impl FnOnce(&mut Ui)) {
    ui.with_layout(Layout::right_to_left(Align::Center), content);
}

pub fn rounded_image(ui: &Ui, texture: egui::TextureId, rect: Rect, radius: f32) {
    if radius == 0.0 {
        ui.painter().image(
            texture,
            rect,
            Rect::from_min_max(Pos2::ZERO, pos2(1.0, 1.0)),
            WHITE,
        );
        return;
    }
    let mut mesh = egui::Mesh::with_texture(texture);
    let mut vertex = |point: Pos2| {
        let uv = (point - rect.min) / rect.size();
        mesh.vertices.push(egui::epaint::Vertex {
            pos: point,
            uv: uv.to_pos2(),
            color: WHITE,
        });
    };
    vertex(rect.center());
    for (i, center) in [
        rect.right_top() + vec2(-radius, radius),
        rect.right_bottom() - Vec2::splat(radius),
        rect.left_bottom() + vec2(radius, -radius),
        rect.left_top() + Vec2::splat(radius),
    ]
    .into_iter()
    .enumerate()
    {
        for step in 0..=5 {
            let angle = (i as f32 - 1.0 + step as f32 / 5.0) * std::f32::consts::FRAC_PI_2;
            vertex(center + Vec2::angled(angle) * radius);
        }
    }
    let last = mesh.vertices.len() as u32 - 1;
    for index in 1..=last {
        mesh.add_triangle(0, index, if index == last { 1 } else { index + 1 });
    }
    ui.painter().add(egui::Shape::mesh(mesh));
}
