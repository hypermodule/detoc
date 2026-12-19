use crate::aes_keys::{AesKeys, save_keys};
use crate::icons::{Icons, icon_image};
use crate::job::{Job, JobResult};
use crate::pack_tab::PackState;
use crate::tree::AssetTree;
use crate::unpack_tab::UnpackState;
use crate::widgets::apply_attention_stroke;
use detoc::common::EEngineVersion;
use detoc::io::EAesKeyError;
use eframe::Frame;
use egui::{Align, Button, ComboBox, Context, Label, Layout, Panel, RichText, ScrollArea};
use egui::{ProgressBar, TextStyle, Ui};
use std::mem;
use std::sync::atomic::Ordering;
use std::time::Duration;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tab {
    Unpack,
    Pack,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Severity {
    Info,
    Success,
    Warning,
    Error,
}

pub struct Log {
    pub entries: Vec<(Severity, String)>,
    pub open: bool,
}

impl Log {
    pub fn new() -> Self {
        Self {
            entries: Vec::new(),
            open: false,
        }
    }

    pub fn report(&mut self, severity: Severity, message: String) {
        self.entries.push((severity, message));
        if matches!(severity, Severity::Warning | Severity::Error) {
            self.open = true;
        }
    }
} // impl Log

pub struct App {
    pub icons: Icons,
    pub active_tab: Tab,
    pub version: Option<EEngineVersion>,
    pub log: Log,
    pub job: Option<Job>,
    pub pack: PackState,
    pub unpack: UnpackState,
    pub aes: AesKeys,
}

impl App {
    pub fn new(ctx: &Context) -> Self {
        Self {
            icons: Icons::load(ctx),
            active_tab: Tab::Unpack,
            version: None,
            log: Log::new(),
            job: None,
            pack: PackState {
                source_input: String::new(),
                scanned: None,
                tree: AssetTree::new(),
                output_path: "./DetocOutput.utoc".to_string(),
                compression_method: None,
                mount_point: detoc::toc::FIoStoreTocResource::DEFAULT_MOUNT_POINT.to_string(),
            },
            unpack: UnpackState {
                source_input: String::new(),
                loaded: None,
                tree: AssetTree::new(),
                output_dir: "./DetocOutput".to_string(),
            },
            aes: AesKeys::default(),
        }
    }
} // impl App

impl eframe::App for App {
    fn ui(&mut self, ui: &mut Ui, _frame: &mut Frame) {
        let previous_version = self.version;
        let job_finished = self
            .job
            .as_ref()
            .is_some_and(|job| job.thread.is_finished());
        if let Some(job) = &self.job {
            let mut errors = job.progress.errors.lock().expect("job error lock poisoned");
            for error in mem::take(&mut *errors) {
                self.log.report(Severity::Error, error);
            }
        }

        if job_finished {
            let job = self.job.take().expect("finished job should be present");
            let result = job.thread.join().expect("job thread panicked");
            match result {
                JobResult::Scanned { dir, result } => match result {
                    Ok((scanned, rows)) => {
                        let same_folder = self
                            .pack
                            .scanned
                            .as_ref()
                            .is_some_and(|current| current.dir == scanned.dir);
                        let message = if scanned.missing_uexp_count > 0 {
                            format!(
                                "Scanned '{}' ({}, {} skipped without .uexp)",
                                dir.display(),
                                plural(scanned.assets.len(), "asset"),
                                scanned.missing_uexp_count
                            )
                        } else {
                            format!(
                                "Scanned '{}' ({})",
                                dir.display(),
                                plural(scanned.assets.len(), "asset")
                            )
                        };

                        if !same_folder {
                            self.pack.tree.filter_text.clear();
                        }
                        self.pack.scanned = Some(scanned);
                        self.pack.tree.set_rows(rows);
                        self.log.report(Severity::Success, message);
                    }
                    Err(error) => {
                        self.log.report(
                            Severity::Error,
                            format!("Failed to scan '{}': {error:#}", dir.display()),
                        );
                    }
                },
                JobResult::Opened {
                    path,
                    version,
                    result,
                } => match result {
                    Ok((loaded, rows)) => {
                        let same_folder = self
                            .unpack
                            .loaded
                            .as_ref()
                            .is_some_and(|current| current.source_dir == path);
                        let message = format!(
                            "Opened '{}' ({}, {}, {version})",
                            path.display(),
                            plural(loaded.containers.len(), "container"),
                            plural(loaded.packages.len(), "asset")
                        );
                        if !same_folder {
                            self.unpack.tree.filter_text.clear();
                        }
                        self.unpack.loaded = Some(loaded);
                        self.unpack.tree.set_rows(rows);
                        self.log.report(Severity::Success, message);
                        self.aes.needs_key = false;
                        if self.aes.edited {
                            if let Some(folder) = self.aes.folder.clone()
                                && let Err(error) = save_keys(&folder, &self.aes.entries)
                            {
                                self.log.report(
                                    Severity::Warning,
                                    format!("Failed to save AES keys: {error:#}"),
                                );
                            }
                            self.aes.edited = false;
                        }
                    }
                    Err(error) => {
                        self.aes.needs_key = error.is::<EAesKeyError>();
                        self.log.report(
                            Severity::Error,
                            format!("Failed to open '{}': {error:#}", path.display()),
                        );
                    }
                },
                JobResult::TreeRebuilt(result) => match result {
                    Ok((packages, rows)) => {
                        if let Some(loaded) = self.unpack.loaded.as_mut() {
                            loaded.packages = packages;
                        }
                        self.unpack.tree.set_rows(rows);
                    }
                    Err(error) => {
                        if let Some(loaded) = self.unpack.loaded.as_mut() {
                            loaded.packages.clear();
                        }
                        self.unpack
                            .tree
                            .set_rows(crate::tree::build_tree_rows(Vec::new()));
                        self.log.report(
                            Severity::Error,
                            format!("Failed to collect assets: {error:#}"),
                        );
                    }
                },
                JobResult::Completed {
                    operation,
                    destination,
                    result,
                } => {
                    let (severity, message) = match result {
                        Ok(outcome) if outcome.bCancelled => (
                            if outcome.Failed > 0 {
                                Severity::Warning
                            } else {
                                Severity::Info
                            },
                            format!(
                                "Cancelled ({} succeeded, {} failed out of {})",
                                outcome.Succeeded, outcome.Failed, outcome.Total
                            ),
                        ),
                        Ok(outcome) => (
                            if outcome.Failed > 0 {
                                Severity::Warning
                            } else {
                                Severity::Success
                            },
                            format!(
                                "{operation}ed {} ({} failed) to '{}'",
                                plural(outcome.Succeeded, "asset"),
                                outcome.Failed,
                                destination.display()
                            ),
                        ),
                        Err(error) => (Severity::Error, format!("{operation} failed: {error:#}")),
                    };
                    self.log.report(severity, message);
                }
            }
        }

        let busy = self.job.is_some();
        if busy {
            ui.ctx().request_repaint_after(Duration::from_millis(50));
        }

        Panel::top("top_bar")
            .show_separator_line(false)
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.selectable_value(&mut self.active_tab, Tab::Unpack, "Unpack");
                    ui.selectable_value(&mut self.active_tab, Tab::Pack, "Pack");

                    ui.separator();

                    ui.label("Version:");
                    ui.add_enabled_ui(!busy, |ui| {
                        if !busy && self.version.is_none() {
                            apply_attention_stroke(ui);
                        }

                        let selected_label = self.version.map_or("", |version| version.ToString());
                        ComboBox::from_id_salt("engine_version")
                            .selected_text(selected_label)
                            .show_ui(ui, |ui| {
                                for version in EEngineVersion::ALL {
                                    ui.selectable_value(
                                        &mut self.version,
                                        Some(version),
                                        version.ToString(),
                                    );
                                }
                            });
                    });

                    if self.active_tab == Tab::Unpack {
                        let label = if self.aes.entries.is_empty() {
                            "AES Keys".to_string()
                        } else {
                            format!("AES Keys ({})", self.aes.entries.len())
                        };
                        let clicked = ui
                            .scope(|ui| {
                                if self.aes.needs_key {
                                    apply_attention_stroke(ui);
                                }
                                ui.add(Button::new((icon_image(&self.icons.aes_key), label)))
                            })
                            .inner
                            .clicked();
                        if clicked {
                            self.aes.window_open = !self.aes.window_open;
                        }
                    }
                });
            });

        if self.version != previous_version && self.version.is_some() {
            self.reload_unpack();
        }

        Panel::bottom("status_bar").show(ui, |ui| {
            ui.horizontal(|ui| {
                if let Some(job) = &self.job {
                    let (stage, total) =
                        *job.progress.stage.lock().expect("job stage lock poisoned");
                    let completed = job.progress.completed.load(Ordering::Relaxed);
                    if let Some(total) = total {
                        let completed = completed.min(total);
                        let fraction = if total > 0 {
                            completed as f32 / total as f32
                        } else {
                            0.0
                        };
                        ui.add(
                            ProgressBar::new(fraction)
                                .desired_width(200.0)
                                .text(format!("{completed}/{total}")),
                        );
                    } else {
                        ui.spinner();
                    }
                    ui.label(stage);

                    if job.progress.cancellable {
                        if job.progress.cancel_requested.load(Ordering::Relaxed) {
                            ui.add_enabled(false, Button::new("Cancelling..."));
                        } else if ui.button("Cancel").clicked() {
                            job.progress.cancel_requested.store(true, Ordering::Relaxed);
                        }
                    }
                } else {
                    if let Some((severity, message)) = self.log.entries.last() {
                        match severity {
                            Severity::Info => {}
                            Severity::Success => {
                                ui.add(icon_image(&self.icons.status_ok));
                            }
                            Severity::Warning | Severity::Error => {
                                ui.add(icon_image(&self.icons.status_error));
                            }
                        }
                        ui.label(message);
                    } else {
                        ui.label("Ready");
                    }
                }

                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if ui
                        .add(Button::new((icon_image(&self.icons.log), "Log")))
                        .clicked()
                    {
                        self.log.open = !self.log.open;
                    }
                });
            });
        });

        let max_log_height = (ui.available_height() * 0.6).max(120.0);
        Panel::bottom("log_drawer")
            .resizable(true)
            .default_size(180.0)
            .min_size(80.0)
            .max_size(max_log_height)
            .show_collapsible(ui, &mut self.log.open, |ui| {
                ui.horizontal(|ui| {
                    ui.label("Log");
                    if ui
                        .add_enabled(!self.log.entries.is_empty(), Button::new("Clear"))
                        .clicked()
                    {
                        self.log.entries.clear();
                    }
                });

                let row_height = ui.text_style_height(&TextStyle::Body);
                ScrollArea::both()
                    .min_scrolled_height(0.0)
                    .stick_to_bottom(true)
                    .auto_shrink([false, false])
                    .show_rows(ui, row_height, self.log.entries.len(), |ui, row_range| {
                        for (severity, message) in &self.log.entries[row_range] {
                            let text = RichText::new(message);
                            let text = match severity {
                                Severity::Info | Severity::Success => text,
                                Severity::Warning => text.color(ui.visuals().warn_fg_color),
                                Severity::Error => text.color(ui.visuals().error_fg_color),
                            };
                            ui.add(Label::new(text).extend());
                        }
                    });
            });

        if self.active_tab == Tab::Pack {
            self.show_pack_tab(ui);
        } else {
            self.show_unpack_tab(ui);
        }

        if self.job.is_some() {
            ui.ctx().request_repaint_after(Duration::from_millis(50));
        }
    }
} // impl eframe::App for App

pub fn plural(count: usize, noun: &str) -> String {
    if count == 1 {
        format!("{count} {noun}")
    } else {
        format!("{count} {noun}s")
    }
}
