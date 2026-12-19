use crate::widgets::apply_attention_stroke;
use anyhow::{Context, Result, anyhow};
use detoc::common::FGuid;
use detoc::io::{FAesKey, ParseAesKeyEntry};
use egui::{
    Align, Button, Context as EguiContext, Key, Label, Layout, RichText, ScrollArea, TextEdit,
    Window,
};
use fs_err as fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use toml_edit::{DocumentMut, Item, Table, value};

const CONFIG_FILE_NAME: &str = "detoc_gui.toml";

#[derive(Clone)]
pub struct AesKeyEntry {
    pub guid: FGuid,
    pub hex: String,
    pub key: FAesKey,
}

#[derive(Default)]
pub struct AesKeys {
    pub window_open: bool,
    pub input: String,
    pub input_error: Option<String>,
    pub entries: Vec<AesKeyEntry>,
    pub folder: Option<PathBuf>,
    pub edited: bool,
    pub needs_key: bool,
}

fn guid_name(guid: FGuid) -> String {
    if guid == FGuid::default() {
        "default".to_string()
    } else {
        guid.to_string()
    }
}

fn absolute_folder(folder: &Path) -> Result<PathBuf> {
    std::path::absolute(folder)
        .with_context(|| format!("Failed to resolve AES key folder '{}'", folder.display()))
}

impl AesKeys {
    pub fn show_window(&mut self, ctx: &EguiContext, busy: bool, can_reload: bool) -> bool {
        if !self.window_open {
            return false;
        }

        let mut open = self.window_open;
        let mut reload_requested = false;
        Window::new("AES Keys")
            .open(&mut open)
            .collapsible(false)
            .resizable(true)
            .default_width(520.0)
            .enabled(!busy)
            .show(ctx, |ui| {
                ui.label("AES key (0x... for default, or GUID=0x...):");
                let mut submit = false;
                ui.horizontal(|ui| {
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if ui
                            .add_enabled(!self.input.trim().is_empty(), Button::new("Add"))
                            .clicked()
                        {
                            submit = true;
                        }

                        let response = ui.add(
                            TextEdit::singleline(&mut self.input)
                                .hint_text("0x... or GUID=0x...")
                                .desired_width(f32::INFINITY),
                        );
                        if response.changed() {
                            self.input_error = None;
                        }
                        if response.lost_focus() && ui.input(|input| input.key_pressed(Key::Enter))
                        {
                            submit = true;
                        }
                    });
                });

                if submit && self.commit_input() {
                    ctx.request_repaint();
                }
                if let Some(error) = &self.input_error {
                    ui.colored_label(ui.visuals().error_fg_color, error);
                }

                if !self.entries.is_empty() {
                    ui.add_space(4.0);
                    let mut remove_index = None;
                    ScrollArea::vertical().max_height(150.0).show(ui, |ui| {
                        for (index, entry) in self.entries.iter().enumerate() {
                            ui.horizontal(|ui| {
                                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                    if ui.button("Remove").clicked() {
                                        remove_index = Some(index);
                                    }
                                    ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                                        let guid_label = ui.monospace(guid_name(entry.guid));
                                        if entry.guid == FGuid::default() {
                                            guid_label.on_hover_text(format!(
                                                "Default key ({})",
                                                FGuid::default()
                                            ));
                                        }
                                        ui.label("=");
                                        ui.add(
                                            Label::new(RichText::new(&entry.hex).monospace())
                                                .truncate(),
                                        );
                                    });
                                });
                            });
                        }
                    });
                    if let Some(index) = remove_index {
                        self.entries.remove(index);
                        self.edited = true;
                        self.needs_key = false;
                        ctx.request_repaint();
                    }
                }

                ui.separator();
                let reload_clicked = ui
                    .scope(|ui| {
                        if can_reload && self.edited {
                            apply_attention_stroke(ui);
                        }
                        ui.add_enabled(can_reload, Button::new("Reload Containers"))
                    })
                    .inner
                    .clicked();
                if reload_clicked && self.commit_input() {
                    reload_requested = true;
                }
            });

        self.window_open = open;
        reload_requested
    }

    fn commit_input(&mut self) -> bool {
        let input = self.input.trim();
        if input.is_empty() {
            return true;
        }

        match ParseAesKeyEntry(input) {
            Ok((guid, key)) => {
                let hex = input
                    .split_once('=')
                    .map_or(input, |(_, hex)| hex)
                    .to_string();
                let entry = AesKeyEntry { guid, hex, key };
                if let Some(existing) = self.entries.iter_mut().find(|entry| entry.guid == guid) {
                    *existing = entry;
                } else if guid == FGuid::default() {
                    self.entries.insert(0, entry);
                } else {
                    self.entries.push(entry);
                }
                self.input.clear();
                self.input_error = None;
                self.edited = true;
                self.needs_key = false;
                true
            }
            Err(error) => {
                self.input_error = Some(format!("{error:#}"));
                false
            }
        }
    }
} // impl AesKeys

pub fn load_saved_keys(folder: &Path) -> Result<Vec<AesKeyEntry>> {
    let folder = absolute_folder(folder)?;
    let (_path, document) = read_key_file()?;
    let Some(document) = document else {
        return Ok(Vec::new());
    };
    let folder_key = folder.to_string_lossy().into_owned();
    let Some(item) = document.get(&folder_key) else {
        return Ok(Vec::new());
    };
    let table = item
        .as_table_like()
        .ok_or_else(|| anyhow!("AES key entries for '{}' are not a table", folder.display()))?;

    let mut entries = Vec::new();
    for (name, item) in table.iter() {
        let guid = if name.eq_ignore_ascii_case("default") {
            FGuid::default()
        } else {
            FGuid::FromString(name).with_context(|| format!("Invalid AES key GUID '{name}'"))?
        };
        let hex = item
            .as_str()
            .ok_or_else(|| {
                anyhow!(
                    "AES key '{}' for '{}' is not a string",
                    name,
                    folder.display()
                )
            })?
            .trim()
            .to_string();
        let key = FAesKey::FromHexString(&hex)
            .with_context(|| format!("Invalid AES key '{}' for '{}'", name, folder.display()))?;
        entries.push(AesKeyEntry { guid, hex, key });
    }

    Ok(entries)
}

pub fn save_keys(folder: &Path, entries: &[AesKeyEntry]) -> Result<()> {
    let folder = absolute_folder(folder)?;
    let folder_key = folder.to_string_lossy().into_owned();
    let (path, document) = read_key_file()?;
    if entries.is_empty() && document.is_none() {
        return Ok(());
    }
    let mut document = document.unwrap_or_default();

    if entries.is_empty() {
        if document.remove(&folder_key).is_none() {
            return Ok(());
        }
    } else {
        let mut table = Table::new();
        for entry in entries {
            table.insert(&guid_name(entry.guid), value(entry.hex.as_str()));
        }
        document.insert(&folder_key, Item::Table(table));
    }

    fs::write(&path, document.to_string())
        .with_context(|| format!("Failed to write AES key file '{}'", path.display()))?;
    Ok(())
}

fn read_key_file() -> Result<(PathBuf, Option<DocumentMut>)> {
    let executable = std::env::current_exe().context("Failed to locate the executable")?;
    let directory = executable
        .parent()
        .context("Executable has no parent directory")?;
    let path = directory.join(CONFIG_FILE_NAME);
    let text = match fs::read_to_string(&path) {
        Ok(text) => text,
        Err(error) if error.kind() == ErrorKind::NotFound => return Ok((path, None)),
        Err(error) => {
            return Err(error)
                .with_context(|| format!("Failed to read AES key file '{}'", path.display()));
        }
    };
    let document = text
        .parse::<DocumentMut>()
        .with_context(|| format!("Failed to parse AES key file '{}'", path.display()))?;
    Ok((path, Some(document)))
}
