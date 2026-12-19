use crate::app::{App, Severity, plural};
use crate::job::{JobResult, spawn_job};
use crate::tree::{AssetTree, build_tree_rows};
use crate::widgets::{action_panel, source_row};
use detoc::io::ECompressionMethod;
use detoc::pipeline::{FLegacyAssetInfo, FPackOptions};
use detoc::pipeline::{FindAssetsToPack, PackAssets};
use egui::{Align, Button, CentralPanel, ComboBox, Grid, Layout, Panel, RichText, ScrollArea};
use egui::{TextEdit, Ui};
use rfd::FileDialog;
use std::path::{Path, PathBuf};

pub struct ScannedDir {
    pub dir: PathBuf,
    pub assets: Vec<FLegacyAssetInfo>,
    pub missing_uexp_count: usize,
}

pub struct PackState {
    pub source_input: String,
    pub scanned: Option<ScannedDir>,
    pub tree: AssetTree,
    pub output_path: String,
    pub compression_method: Option<ECompressionMethod>,
    pub mount_point: String,
}

fn is_utoc_path(path: &Path) -> bool {
    path.extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("utoc"))
}

impl App {
    pub fn show_pack_tab(&mut self, ui: &mut Ui) {
        let busy = self.job.is_some();
        let selected_count = self.pack.tree.rows[0].checked_count;
        let total_count = self.pack.tree.rows[0].leaf_count;
        let scan_requested = source_row(
            ui,
            &self.icons,
            &mut self.pack.source_input,
            "Select a cooked assets folder...",
            self.version.is_some(),
            busy,
        );

        let output_path_buf = PathBuf::from(self.pack.output_path.trim());
        let valid_output = is_utoc_path(&output_path_buf);
        let mut start_pack = false;

        Panel::right("pack_settings")
            .resizable(true)
            .default_size(290.0)
            .min_size(240.0)
            .show(ui, |ui| {
                let can_run = !busy && self.version.is_some() && selected_count > 0 && valid_output;
                start_pack = action_panel(ui, "pack_actions", &self.icons.start, "Pack", can_run);

                ScrollArea::vertical()
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        ui.heading("Summary");
                        ui.label(format!("{selected_count} / {total_count} selected"));
                        if let Some(scanned) = &self.pack.scanned
                            && scanned.missing_uexp_count > 0
                        {
                            ui.label(
                                RichText::new(format!(
                                    "{} skipped (missing .uexp)",
                                    scanned.missing_uexp_count
                                ))
                                .weak(),
                            );
                        }

                        ui.separator();
                        ui.heading("Settings");

                        Grid::new("pack_settings_grid")
                            .num_columns(2)
                            .show(ui, |ui| {
                                ui.label("Compression:");
                                ui.add_enabled_ui(!busy, |ui| {
                                    let selected_label = self
                                        .pack
                                        .compression_method
                                        .map_or("None", |method| method.ToString());
                                    ComboBox::from_id_salt("pack_compression")
                                        .selected_text(selected_label)
                                        .show_ui(ui, |ui| {
                                            for method in [
                                                None,
                                                Some(ECompressionMethod::Zlib),
                                                Some(ECompressionMethod::LZ4),
                                                Some(ECompressionMethod::Oodle),
                                            ] {
                                                let label =
                                                    method.map_or("None", |value| value.ToString());
                                                ui.selectable_value(
                                                    &mut self.pack.compression_method,
                                                    method,
                                                    label,
                                                );
                                            }
                                        });
                                });
                                ui.end_row();

                                ui.label("Mount point:");
                                ui.add_enabled(
                                    !busy,
                                    TextEdit::singleline(&mut self.pack.mount_point),
                                );
                                ui.end_row();
                            });

                        ui.separator();
                        ui.heading("Output");
                        ui.horizontal(|ui| {
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                if ui.add_enabled(!busy, Button::new("Browse...")).clicked() {
                                    let mut dialog = FileDialog::new()
                                        .add_filter("IoStore TOC", &["utoc"])
                                        .set_file_name("DetocOutput.utoc");

                                    if let Some(parent) = output_path_buf.parent()
                                        && parent.is_dir()
                                    {
                                        dialog = dialog.set_directory(parent);
                                    }

                                    if let Some(mut picked) = dialog.save_file() {
                                        if !is_utoc_path(&picked) {
                                            picked.set_extension("utoc");
                                        }
                                        self.pack.output_path =
                                            picked.to_string_lossy().into_owned();
                                    }
                                }

                                ui.add_enabled(
                                    !busy,
                                    TextEdit::singleline(&mut self.pack.output_path)
                                        .desired_width(f32::INFINITY),
                                );
                            });
                        });

                        if !valid_output {
                            ui.colored_label(
                                ui.visuals().warn_fg_color,
                                "Output path must have a .utoc extension",
                            );
                        }
                    });
            });

        CentralPanel::default().show(ui, |ui| {
            self.pack.tree.show_filter_bar(ui, &self.icons);
            ui.separator();

            let Some(scanned) = self.pack.scanned.as_ref() else {
                return;
            };

            ui.label(format!(
                "Virtual Container Preview ({})",
                plural(scanned.assets.len(), "asset")
            ));

            if scanned.assets.is_empty() {
                if scanned.missing_uexp_count > 0 {
                    ui.label(format!(
                        "No packable assets found ({} without a matching .uexp).",
                        plural(scanned.missing_uexp_count, ".uasset/.umap file")
                    ));
                } else {
                    ui.label("No .uasset or .umap files found in this directory.");
                }
                return;
            }

            self.pack.tree.show(ui, &self.icons, !busy);
        });

        if scan_requested {
            let dir = PathBuf::from(self.pack.source_input.trim());
            self.job = Some(spawn_job("Scanning directory...", false, move |_| {
                let result = FindAssetsToPack(&dir).map(|found| {
                    let total_found = found.Assets.len();
                    let assets: Vec<FLegacyAssetInfo> = found
                        .Assets
                        .into_iter()
                        .filter(|asset| asset.bHasUexp)
                        .collect();
                    let missing_uexp_count = total_found - assets.len();
                    let tree_items = assets
                        .iter()
                        .map(|asset| {
                            let mut tags = Vec::new();
                            if asset.bHasUbulk {
                                tags.push("[ubulk]");
                            }
                            if asset.bHasUptnl {
                                tags.push("[uptnl]");
                            }
                            if asset.bHasMubulk {
                                tags.push("[m.ubulk]");
                            }
                            (asset.SlashRelPath.as_str(), tags.join(" "))
                        })
                        .collect();
                    let mut rows = build_tree_rows(tree_items);
                    for row in &mut rows {
                        row.expanded = true;
                        row.checked_count = row.leaf_count;
                    }

                    (
                        ScannedDir {
                            dir: dir.clone(),
                            assets,
                            missing_uexp_count,
                        },
                        rows,
                    )
                });
                JobResult::Scanned { dir, result }
            }));
        } else if start_pack
            && let Some(version) = self.version
            && let Some(scanned) = self.pack.scanned.as_ref()
        {
            let selected_assets: Vec<FLegacyAssetInfo> = self
                .pack
                .tree
                .selected_items()
                .into_iter()
                .map(|index| scanned.assets[index].clone())
                .collect();
            let options = FPackOptions {
                OutputPath: output_path_buf,
                EngineVersion: version,
                CompressionMethod: self.pack.compression_method,
                MountPoint: self.pack.mount_point.clone(),
                bDryRun: false,
                bParallel: true,
                bWriteEmptyPak: true,
            };
            let total = selected_assets.len();
            self.log.report(
                Severity::Info,
                format!("Packing {} ({version})...", plural(total, "asset")),
            );
            self.job = Some(spawn_job("Preparing to pack...", true, move |progress| {
                let destination = options.OutputPath.clone();
                let result = PackAssets(&selected_assets, &options, progress);
                JobResult::Completed {
                    operation: "Pack",
                    destination,
                    result,
                }
            }));
        }
    }
} // impl App
