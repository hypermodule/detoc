use crate::icons::{Icons, icon_image};
use detoc::pipeline::FPathFilter;
use egui::{Button, Checkbox, Label, ScrollArea, Sense, TextEdit, Ui};

pub struct TreeRow {
    pub name: String,
    pub tags: String,
    pub item_index: Option<usize>,
    pub depth: usize,
    pub parent: usize,
    pub end: usize,
    pub expanded: bool,
    pub leaf_count: usize,
    pub checked_count: usize,
}

pub fn build_tree_rows(items: Vec<(&str, String)>) -> Vec<TreeRow> {
    let mut items: Vec<(usize, &str, String)> = items
        .into_iter()
        .enumerate()
        .map(|(index, (path, tags))| (index, path, tags))
        .collect();

    items.sort_by(|(_, left_path, _), (_, right_path, _)| {
        let mut left = left_path
            .split('/')
            .filter(|part| !part.is_empty())
            .peekable();
        let mut right = right_path
            .split('/')
            .filter(|part| !part.is_empty())
            .peekable();

        loop {
            match (left.next(), right.next()) {
                (Some(left_name), Some(right_name)) => {
                    let directory_order = right.peek().is_some().cmp(&left.peek().is_some());
                    if directory_order != std::cmp::Ordering::Equal {
                        return directory_order;
                    }

                    let name_order = left_name
                        .bytes()
                        .map(|byte| byte.to_ascii_lowercase())
                        .cmp(right_name.bytes().map(|byte| byte.to_ascii_lowercase()))
                        .then_with(|| left_name.cmp(right_name));
                    if name_order != std::cmp::Ordering::Equal {
                        return name_order;
                    }
                }
                (None, None) => return left_path.cmp(right_path),
                (None, Some(_)) => return std::cmp::Ordering::Greater,
                (Some(_), None) => return std::cmp::Ordering::Less,
            }
        }
    });

    let mut rows = vec![TreeRow {
        name: String::new(),
        tags: String::new(),
        item_index: None,
        depth: 0,
        parent: 0,
        end: 1,
        expanded: true,
        leaf_count: 0,
        checked_count: 0,
    }];
    let mut directories = vec![0];

    for (item_index, path, tags) in items {
        let parts: Vec<&str> = path.split('/').filter(|part| !part.is_empty()).collect();
        let Some((name, dir_names)) = parts.split_last() else {
            continue;
        };
        let common_count = directories
            .iter()
            .skip(1)
            .zip(dir_names)
            .take_while(|(index, name)| rows[**index].name == **name)
            .count();

        while directories.len() > common_count + 1 {
            let directory = directories.pop().unwrap();
            rows[directory].end = rows.len();
        }

        for (depth, name) in dir_names.iter().enumerate().skip(common_count) {
            let parent = *directories.last().unwrap();
            let index = rows.len();
            rows.push(TreeRow {
                name: (*name).to_string(),
                tags: String::new(),
                item_index: None,
                depth: depth + 1,
                parent,
                end: index + 1,
                expanded: false,
                leaf_count: 0,
                checked_count: 0,
            });
            directories.push(index);
        }

        let parent = *directories.last().unwrap();
        let index = rows.len();
        rows.push(TreeRow {
            name: (*name).to_string(),
            tags,
            item_index: Some(item_index),
            depth: dir_names.len() + 1,
            parent,
            end: index + 1,
            expanded: false,
            leaf_count: 1,
            checked_count: 0,
        });
    }

    while directories.len() > 1 {
        let directory = directories.pop().unwrap();
        rows[directory].end = rows.len();
    }
    rows[0].end = rows.len();

    for index in (1..rows.len()).rev() {
        let parent = rows[index].parent;
        rows[parent].leaf_count += rows[index].leaf_count;
    }

    rows
}

pub struct AssetTree {
    pub rows: Vec<TreeRow>,
    pub filter_text: String,
    visible: Vec<usize>,
    dirty: bool,
}

impl AssetTree {
    pub fn new() -> Self {
        Self {
            rows: build_tree_rows(Vec::new()),
            filter_text: String::new(),
            visible: Vec::new(),
            dirty: true,
        }
    }

    pub fn set_rows(&mut self, rows: Vec<TreeRow>) {
        self.rows = rows;
        self.visible.clear();
        self.dirty = true;
    }

    pub fn selected_items(&self) -> Vec<usize> {
        self.rows
            .iter()
            .filter_map(|row| (row.checked_count > 0).then_some(row.item_index).flatten())
            .collect()
    }

    pub fn show_filter_bar(&mut self, ui: &mut Ui, icons: &Icons) {
        ui.horizontal(|ui| {
            ui.add(icon_image(&icons.filter));
            ui.label("Filter:");
            let filter_response =
                ui.add(TextEdit::singleline(&mut self.filter_text).hint_text("search assets..."));
            if filter_response.changed() {
                self.dirty = true;
            }

            if !self.filter_text.is_empty() && ui.button("Clear").clicked() {
                self.filter_text.clear();
                self.dirty = true;
            }

            let has_items = self.rows[0].leaf_count > 0;
            if ui
                .add_enabled(has_items, Button::new("Expand All"))
                .clicked()
            {
                for row in self.rows.iter_mut().skip(1) {
                    if row.item_index.is_none() {
                        row.expanded = true;
                    }
                }
                self.dirty = true;
            }
            if ui
                .add_enabled(has_items, Button::new("Collapse All"))
                .clicked()
            {
                for row in self.rows.iter_mut().skip(1) {
                    if row.item_index.is_none() {
                        row.expanded = false;
                    }
                }
                self.dirty = true;
            }
        });
    }

    pub fn show(&mut self, ui: &mut Ui, icons: &Icons, enabled: bool) {
        if self.rows[0].leaf_count == 0 {
            return;
        }

        let filtering = !self.filter_text.is_empty();
        if self.dirty {
            self.visible.clear();
            if filtering {
                let filter = FPathFilter::New(&[self.filter_text.as_str()]);
                let mut visible = vec![false; self.rows.len()];
                let mut path = String::new();
                let mut directory_lengths = Vec::new();

                for index in 1..self.rows.len() {
                    let row = &self.rows[index];
                    if row.item_index.is_none() {
                        let parent_length = if row.depth == 1 {
                            0
                        } else {
                            directory_lengths[row.depth - 2]
                        };
                        path.truncate(parent_length);
                        if !path.is_empty() {
                            path.push('/');
                        }
                        path.push_str(&row.name);
                        if directory_lengths.len() < row.depth {
                            directory_lengths.resize(row.depth, 0);
                        }
                        directory_lengths[row.depth - 1] = path.len();
                    } else {
                        let parent_length = if row.depth == 1 {
                            0
                        } else {
                            directory_lengths[row.depth - 2]
                        };
                        path.truncate(parent_length);
                        if !path.is_empty() {
                            path.push('/');
                        }
                        path.push_str(&row.name);

                        if filter.Matches(&path) {
                            visible[index] = true;
                            let mut parent = row.parent;
                            while parent != 0 {
                                visible[parent] = true;
                                parent = self.rows[parent].parent;
                            }
                        }
                    }
                }

                self.visible
                    .extend((1..self.rows.len()).filter(|index| visible[*index]));
            } else {
                let mut index = 1;
                while index < self.rows.len() {
                    self.visible.push(index);
                    if self.rows[index].item_index.is_none() && !self.rows[index].expanded {
                        index = self.rows[index].end;
                    } else {
                        index += 1;
                    }
                }
            }
            self.dirty = false;
        }

        if self.visible.is_empty() {
            ui.label("No assets match the current filter.");
            return;
        }

        let row_height = ui.spacing().interact_size.y;
        let indent_step = ui.spacing().indent;
        let mut toggle_expand = None;
        let mut toggle_check = None;

        ScrollArea::both().auto_shrink([false, false]).show_rows(
            ui,
            row_height,
            self.visible.len(),
            |ui, row_range| {
                ui.style_mut().interaction.selectable_labels = false;
                for &index in &self.visible[row_range] {
                    let row = &self.rows[index];
                    ui.horizontal(|ui| {
                        ui.add_space(row.depth.saturating_sub(1) as f32 * indent_step);
                        if row.item_index.is_none() {
                            let mut checked =
                                row.leaf_count > 0 && row.checked_count == row.leaf_count;
                            let indeterminate =
                                row.checked_count > 0 && row.checked_count < row.leaf_count;
                            if ui
                                .add_enabled(
                                    enabled && row.leaf_count > 0,
                                    Checkbox::without_text(&mut checked)
                                        .indeterminate(indeterminate),
                                )
                                .clicked()
                            {
                                toggle_check = Some(index);
                            }

                            let expanded = filtering || row.expanded;
                            let folder_icon = if expanded {
                                &icons.folder_expanded
                            } else {
                                &icons.folder_collapsed
                            };
                            let icon = ui.add(icon_image(folder_icon).sense(Sense::click()));
                            let label =
                                ui.add(Label::new(format!("{}/", row.name)).sense(Sense::click()));
                            if !filtering && (icon.clicked() || label.clicked()) {
                                toggle_expand = Some(index);
                            }
                        } else {
                            let mut checked = row.checked_count > 0;
                            if ui
                                .add_enabled(enabled, Checkbox::without_text(&mut checked))
                                .changed()
                            {
                                toggle_check = Some(index);
                            }

                            let content = ui.horizontal(|ui| {
                                ui.add(icon_image(&icons.asset));
                                ui.label(&row.name);
                                if !row.tags.is_empty() {
                                    ui.weak(&row.tags);
                                }
                            });
                            if enabled
                                && ui
                                    .interact(
                                        content.response.rect,
                                        ui.scope_id().with(("tree_leaf", index)),
                                        Sense::click(),
                                    )
                                    .clicked()
                            {
                                toggle_check = Some(index);
                            }
                        }
                    });
                }
            },
        );

        if let Some(index) = toggle_expand {
            self.rows[index].expanded = !self.rows[index].expanded;
            self.dirty = true;
        }

        if let Some(index) = toggle_check {
            let checked = self.rows[index].checked_count < self.rows[index].leaf_count;
            let old_count = self.rows[index].checked_count;
            let new_count = if checked {
                self.rows[index].leaf_count
            } else {
                0
            };
            let end = self.rows[index].end;
            for row in &mut self.rows[index..end] {
                row.checked_count = if checked { row.leaf_count } else { 0 };
            }

            let mut parent = self.rows[index].parent;
            loop {
                if checked {
                    self.rows[parent].checked_count += new_count - old_count;
                } else {
                    self.rows[parent].checked_count -= old_count;
                }
                if parent == 0 {
                    break;
                }
                parent = self.rows[parent].parent;
            }
        }
    }
} // impl AssetTree
