use crate::aes_keys::load_saved_keys;
use crate::app::{App, Severity, plural};
use crate::job::{JobResult, spawn_job};
use crate::tree::{AssetTree, TreeRow, build_tree_rows};
use crate::widgets::{action_panel, source_row};
use anyhow::{Result, ensure};
use detoc::common::FGuid;
use detoc::common::FIoChunkId;
use detoc::container::{FContainerOptions, FIoStoreContainer, FIoStoreEnvironment};
use detoc::io::FAesKey;
use detoc::pipeline::{
    CollectUnpackTargets, EUnpackFormat, FUnpackOptions, FUnpackTarget, UnpackTargets,
};
use detoc::toc::EIoContainerFlags;
use egui::{
    Align, Button, CentralPanel, Checkbox, Layout, Panel, RichText, ScrollArea, TextEdit, Ui, Vec2,
};
use rfd::FileDialog;
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;

pub struct ContainerEntry {
    pub env_index: usize,
    pub enabled: bool,
}

pub struct LoadedEnv {
    pub source_dir: PathBuf,
    pub env: Arc<FIoStoreEnvironment>,
    pub has_script_objects: bool,
    pub containers: Vec<ContainerEntry>,
    pub packages: Vec<FUnpackTarget>,
}

pub struct UnpackState {
    pub source_input: String,
    pub loaded: Option<LoadedEnv>,
    pub tree: AssetTree,
    pub output_dir: String,
}

pub fn collect_unpack_tree(
    env: &FIoStoreEnvironment,
    enabled_indices: &[usize],
    show_container_tags: bool,
) -> Result<(Vec<FUnpackTarget>, Vec<TreeRow>)> {
    let enabled_containers: Vec<&FIoStoreContainer> = enabled_indices
        .iter()
        .map(|&index| &env.Containers[index])
        .collect();
    let packages = CollectUnpackTargets(env, &enabled_containers)?;
    let rows = build_tree_rows(
        packages
            .iter()
            .map(|target| {
                let tags = if show_container_tags {
                    format!("[{}]", target.ContainerName)
                } else {
                    String::new()
                };
                (target.SlashRelPath.as_str(), tags)
            })
            .collect(),
    );

    Ok((packages, rows))
}

impl App {
    pub fn reload_unpack(&mut self) {
        let Some(version) = self.version else { return };
        let path = PathBuf::from(self.unpack.source_input.trim());
        if path.as_os_str().is_empty() {
            return;
        }

        let folder_changed = self
            .aes
            .folder
            .as_deref()
            .is_none_or(|folder| folder != path);
        if folder_changed && !(self.aes.edited && !self.aes.entries.is_empty()) {
            match load_saved_keys(&path) {
                Ok(entries) => self.aes.entries = entries,
                Err(error) => {
                    self.aes.entries.clear();
                    self.log.report(
                        Severity::Warning,
                        format!(
                            "Failed to load AES keys for '{}': {error:#}",
                            path.display()
                        ),
                    );
                }
            }
            self.aes.edited = false;
        }
        self.aes.folder = Some(path.clone());
        self.aes.needs_key = false;
        let aes_keys: HashMap<FGuid, FAesKey> = self
            .aes
            .entries
            .iter()
            .map(|entry| (entry.guid, entry.key.clone()))
            .collect();

        let options = FContainerOptions {
            AesKeys: aes_keys,
            ParseContainerHeader: Some(version),
        };
        self.job = Some(spawn_job("Opening containers...", false, move |progress| {
            let result = (|| -> Result<(LoadedEnv, Vec<TreeRow>)> {
                ensure!(path.exists(), "Folder '{}' does not exist", path.display());
                ensure!(path.is_dir(), "'{}' is not a folder", path.display());
                let env = FIoStoreEnvironment::Open(&path, &options)?;
                ensure!(
                    !env.Containers.is_empty(),
                    "No .utoc containers found in '{}'",
                    path.display()
                );

                *progress.stage.lock().expect("job stage lock poisoned") =
                    ("Building asset tree...", None);
                let has_script_objects = env.HasChunk(FIoChunkId::SCRIPT_OBJECTS);
                let containers: Vec<ContainerEntry> = env
                    .Containers
                    .iter()
                    .enumerate()
                    .filter(|(_, container)| !container.Name.eq_ignore_ascii_case("global"))
                    .map(|(env_index, _)| ContainerEntry {
                        env_index,
                        enabled: true,
                    })
                    .collect();
                let enabled_indices: Vec<usize> =
                    containers.iter().map(|entry| entry.env_index).collect();
                let (packages, rows) =
                    collect_unpack_tree(&env, &enabled_indices, containers.len() > 1)?;

                Ok((
                    LoadedEnv {
                        source_dir: path.clone(),
                        env: Arc::new(env),
                        has_script_objects,
                        containers,
                        packages,
                    },
                    rows,
                ))
            })();
            JobResult::Opened {
                path,
                version,
                result,
            }
        }));
    }

    pub fn show_unpack_tab(&mut self, ui: &mut Ui) {
        let busy = self.job.is_some();
        let selected_count = self.unpack.tree.rows[0].checked_count;
        let total_count = self.unpack.tree.rows[0].leaf_count;
        let load_requested = source_row(
            ui,
            &self.icons,
            &mut self.unpack.source_input,
            "Select a Paks folder...",
            self.version.is_some(),
            busy,
        );
        let total_container_count = self
            .unpack
            .loaded
            .as_ref()
            .map_or(0, |loaded| loaded.containers.len());
        let mut start_unpack = false;
        let mut containers_selection_changed = false;

        Panel::left("unpack_containers")
            .resizable(true)
            .default_size(240.0)
            .min_size(190.0)
            .show(ui, |ui| {
                if total_container_count > 0 {
                    ui.heading(format!("Containers ({total_container_count})"));
                } else {
                    ui.heading("Containers");
                }

                if let Some(loaded) = self.unpack.loaded.as_mut()
                    && loaded.containers.len() > 1
                {
                    let (all_clicked, none_clicked) = ui
                        .horizontal(|ui| {
                            (
                                ui.add_enabled(!busy, Button::new("All")).clicked(),
                                ui.add_enabled(!busy, Button::new("None")).clicked(),
                            )
                        })
                        .inner;
                    let set_all = if all_clicked {
                        Some(true)
                    } else if none_clicked {
                        Some(false)
                    } else {
                        None
                    };
                    if let Some(target) = set_all {
                        for entry in &mut loaded.containers {
                            if entry.enabled != target {
                                entry.enabled = target;
                                containers_selection_changed = true;
                            }
                        }
                    }
                }

                ScrollArea::both()
                    .id_salt("unpack_containers_list")
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        if let Some(loaded) = self.unpack.loaded.as_mut() {
                            for entry in &mut loaded.containers {
                                let container = &loaded.env.Containers[entry.env_index];
                                ui.horizontal(|ui| {
                                    if ui
                                        .add_enabled(
                                            !busy,
                                            Checkbox::new(&mut entry.enabled, &container.Name),
                                        )
                                        .changed()
                                    {
                                        containers_selection_changed = true;
                                    }

                                    if container
                                        .Toc
                                        .ContainerFlags
                                        .contains(EIoContainerFlags::Encrypted)
                                    {
                                        ui.add(
                                            crate::icons::icon_image(&self.icons.aes_key)
                                                .fit_to_exact_size(Vec2::splat(14.0)),
                                        )
                                        .on_hover_text("Encrypted container");
                                    }
                                });
                            }

                            if loaded.containers.is_empty() {
                                ui.label(RichText::new("No asset containers.").weak());
                            }
                        } else {
                            ui.label(RichText::new("No containers loaded.").weak());
                        }
                    });
            });

        let enabled_container_count = self.unpack.loaded.as_ref().map_or(0, |loaded| {
            loaded
                .containers
                .iter()
                .filter(|container| container.enabled)
                .count()
        });
        let has_script_objects = self
            .unpack
            .loaded
            .as_ref()
            .is_some_and(|loaded| loaded.has_script_objects);
        let missing_script_objects = self.unpack.loaded.is_some() && !has_script_objects;
        let output_dir_buf = PathBuf::from(self.unpack.output_dir.trim());
        let valid_output = !output_dir_buf.as_os_str().is_empty();
        let can_run = !busy
            && self.version.is_some()
            && has_script_objects
            && selected_count > 0
            && valid_output;

        Panel::right("unpack_settings")
            .resizable(true)
            .default_size(270.0)
            .min_size(220.0)
            .show(ui, |ui| {
                start_unpack = action_panel(ui, "unpack_actions", &self.icons.start, "Unpack", can_run);

                ScrollArea::vertical()
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        ui.heading("Summary");
                        ui.label(format!("{selected_count} / {total_count} selected"));
                        if total_container_count > 0
                        {
                            ui.label(
                                RichText::new(format!(
                                    "{enabled_container_count} / {total_container_count} containers active"
                                ))
                                .weak(),
                            );
                        }
                        if missing_script_objects
                        {
                            ui.colored_label(
                                ui.visuals().warn_fg_color,
                                "Unpacking requires global.utoc (ScriptObjects)",
                            );
                        }

                        ui.separator();
                        ui.heading("Output");
                        ui.horizontal(|ui| {
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                if ui.add_enabled(!busy, Button::new("Browse...")).clicked()
                                {
                                    let mut dialog = FileDialog::new();
                                    if output_dir_buf.is_dir()
                                    {
                                        dialog = dialog.set_directory(&output_dir_buf);
                                    }
                                    if let Some(picked) = dialog.pick_folder()
                                    {
                                        self.unpack.output_dir = picked.to_string_lossy().into_owned();
                                    }
                                }

                                ui.add_enabled(
                                    !busy,
                                    TextEdit::singleline(&mut self.unpack.output_dir)
                                        .desired_width(f32::INFINITY),
                                );
                            });
                        });
                        if !valid_output
                        {
                            ui.colored_label(
                                ui.visuals().warn_fg_color,
                                "Output directory cannot be empty",
                            );
                        }
                    });
            });

        CentralPanel::default().show(ui, |ui| {
            self.unpack.tree.show_filter_bar(ui, &self.icons);
            ui.separator();
            let Some(loaded) = self.unpack.loaded.as_ref() else {
                return;
            };
            ui.label(format!("Assets ({})", loaded.packages.len()));
            if loaded.packages.is_empty() {
                if enabled_container_count == 0 {
                    ui.label("No containers are enabled in the left sidebar.");
                } else {
                    ui.label("No assets found in the enabled containers.");
                }
                return;
            }
            self.unpack.tree.show(ui, &self.icons, !busy);
        });

        let can_reload =
            !busy && self.version.is_some() && !self.unpack.source_input.trim().is_empty();
        let aes_reload_requested = self.aes.show_window(ui.ctx(), busy, can_reload);
        if load_requested || aes_reload_requested {
            self.reload_unpack();
        } else if containers_selection_changed && let Some(loaded) = self.unpack.loaded.as_ref() {
            let env = Arc::clone(&loaded.env);
            let enabled_indices: Vec<usize> = loaded
                .containers
                .iter()
                .filter(|entry| entry.enabled)
                .map(|entry| entry.env_index)
                .collect();
            let show_container_tags = loaded.containers.len() > 1;
            self.job = Some(spawn_job("Building asset tree...", false, move |_| {
                JobResult::TreeRebuilt(collect_unpack_tree(
                    &env,
                    &enabled_indices,
                    show_container_tags,
                ))
            }));
        } else if start_unpack
            && let (Some(version), Some(loaded)) = (self.version, self.unpack.loaded.as_ref())
        {
            let env = Arc::clone(&loaded.env);
            let selected_targets: Vec<FUnpackTarget> = self
                .unpack
                .tree
                .selected_items()
                .into_iter()
                .map(|index| loaded.packages[index].clone())
                .collect();
            let options = FUnpackOptions {
                OutputDir: output_dir_buf,
                EngineVersion: version,
                Format: EUnpackFormat::Legacy,
                bDryRun: false,
                bParallel: true,
            };
            self.log.report(
                Severity::Info,
                format!(
                    "Unpacking {} ({version})...",
                    plural(selected_targets.len(), "asset")
                ),
            );
            self.job = Some(spawn_job("Preparing to unpack...", true, move |progress| {
                let destination = options.OutputDir.clone();
                let result = UnpackTargets(&env, &selected_targets, &options, progress);
                JobResult::Completed {
                    operation: "Unpack",
                    destination,
                    result,
                }
            }));
        }
    }
} // impl App
