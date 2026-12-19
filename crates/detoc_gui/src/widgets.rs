use crate::icons::{Icons, icon_image};
use egui::{Align, Button, Color32, Frame, Panel, Stroke, TextEdit, TextureHandle, Ui, Vec2};
use rfd::FileDialog;

const ATTENTION_STROKE: Stroke = Stroke {
    width: 1.5,
    color: Color32::from_rgb(218, 165, 0),
};

const ACTION_STROKE: Stroke = Stroke {
    width: 1.5,
    color: Color32::from_rgb(46, 139, 87),
};

pub fn apply_attention_stroke(ui: &mut Ui) {
    let widgets = &mut ui.visuals_mut().widgets;
    widgets.inactive.bg_stroke = ATTENTION_STROKE;
    widgets.hovered.bg_stroke = ATTENTION_STROKE;
    widgets.active.bg_stroke = ATTENTION_STROKE;
    widgets.open.bg_stroke = ATTENTION_STROKE;
}

pub fn source_row(
    ui: &mut Ui,
    icons: &Icons,
    input: &mut String,
    folder_hint: &str,
    version_selected: bool,
    busy: bool,
) -> bool {
    let enabled = version_selected && !busy;
    let hint = if version_selected {
        folder_hint
    } else {
        "Select UE version first..."
    };
    let mut load_requested = false;

    Panel::top("source_row").show(ui, |ui| {
        ui.add_enabled_ui(enabled, |ui| {
            ui.horizontal(|ui| {
                ui.add(icon_image(&icons.source));
                ui.label("Folder:");
                ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                    let has_input = !input.trim().is_empty();
                    let reload_clicked = ui.add_enabled(has_input, Button::new("Reload")).clicked();

                    if ui.button("Browse...").clicked()
                        && let Some(picked) = FileDialog::new().pick_folder()
                    {
                        *input = picked.to_string_lossy().into_owned();
                        load_requested = true;
                    }

                    let source_response = ui
                        .scope(|ui| {
                            if enabled && !has_input {
                                apply_attention_stroke(ui);
                                ui.visuals_mut().selection.stroke = ATTENTION_STROKE;
                            }
                            ui.add(
                                TextEdit::singleline(input)
                                    .hint_text(hint)
                                    .desired_width(f32::INFINITY),
                            )
                        })
                        .inner;

                    let enter_pressed = source_response.lost_focus()
                        && ui.input(|input| input.key_pressed(egui::Key::Enter));
                    if !load_requested && has_input && (reload_clicked || enter_pressed) {
                        load_requested = true;
                    }
                });
            });
        });
    });

    load_requested
}

pub fn action_panel(
    ui: &mut Ui,
    id: &str,
    icon: &TextureHandle,
    label: &str,
    enabled: bool,
) -> bool {
    Panel::bottom(id)
        .frame(Frame::NONE)
        .show_separator_line(false)
        .show(ui, |ui| {
            ui.separator();
            ui.add_space(4.0);
            let clicked = ui
                .scope(|ui| {
                    let widgets = &mut ui.visuals_mut().widgets;
                    widgets.noninteractive.bg_stroke = ACTION_STROKE;
                    widgets.inactive.bg_stroke = ACTION_STROKE;
                    widgets.hovered.bg_stroke = ACTION_STROKE;
                    widgets.active.bg_stroke = ACTION_STROKE;

                    let button = Button::new((icon_image(icon), label))
                        .min_size(Vec2::new(ui.available_width(), 0.0));
                    ui.add_enabled(enabled, button).clicked()
                })
                .inner;
            ui.add_space(4.0);
            clicked
        })
        .inner
}
