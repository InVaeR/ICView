use std::path::{Path, PathBuf};

use eframe::egui::{self, Align, Color32, FontId, Layout, Pos2, Rect, Sense, Stroke, Vec2};
use egui_wgpu::RenderState;

use crate::{
    model::{
        CompareMode, FitMode, Interpolation, ListPosition, SortMode, SyncMode, ViewMode,
        ViewTransform, ViewerState, is_supported,
    },
    renderer::{ImageCallback, ImageResources, ImageUniforms},
};

pub struct IcViewApp {
    state: ViewerState,
    render_state: RenderState,
    status: Option<String>,
    selection_anchor: Option<usize>,
    dragging_divider: bool,
}

impl IcViewApp {
    pub fn new(context: &eframe::CreationContext<'_>, paths: Vec<PathBuf>) -> Self {
        context.egui_ctx.set_visuals(egui::Visuals::dark());
        let render_state = context
            .wgpu_render_state
            .as_ref()
            .expect("ICView requires the wgpu renderer")
            .clone();
        ImageResources::new(&render_state);
        let mut app = Self {
            state: ViewerState::new(),
            render_state,
            status: None,
            selection_anchor: None,
            dragging_divider: false,
        };
        app.open_paths(paths);
        app
    }

    fn open_folder_dialog(&mut self) {
        if let Some(path) = rfd::FileDialog::new().pick_folder() {
            self.open_paths(vec![path]);
        }
    }

    fn open_files_dialog(&mut self) {
        let paths = rfd::FileDialog::new()
            .add_filter(
                "Изображения",
                &["jpg", "jpeg", "png", "webp", "bmp", "tif", "tiff", "gif"],
            )
            .pick_files();
        if let Some(paths) = paths {
            self.open_paths(paths);
        }
    }

    fn open_paths(&mut self, paths: Vec<PathBuf>) {
        let paths: Vec<PathBuf> = paths.into_iter().filter(|path| path.exists()).collect();
        if paths.is_empty() {
            return;
        }

        let selected_file = (paths.len() == 1 && paths[0].is_file()).then(|| paths[0].clone());
        let source_paths = if paths.len() == 1 {
            if paths[0].is_dir() {
                paths
            } else if let Some(parent) = paths[0].parent() {
                vec![parent.to_path_buf()]
            } else {
                paths
            }
        } else {
            paths
        };

        let mut files = Vec::new();
        for path in source_paths {
            if path.is_dir() {
                match std::fs::read_dir(&path) {
                    Ok(entries) => {
                        for entry in entries.flatten() {
                            let path = entry.path();
                            if path.is_file() && is_supported(&path) {
                                files.push(path);
                            }
                        }
                    }
                    Err(error) => {
                        self.status = Some(format!("{}: {error}", path.display()));
                    }
                }
            } else if is_supported(&path) {
                files.push(path);
            }
        }
        files.sort();
        files.dedup();

        self.state.items.clear();
        self.state.decoded.clear();
        self.state.errors.clear();
        self.state.pending.clear();
        self.state.transforms.clear();
        self.state.selected.clear();
        self.state.current = None;
        self.state.mode = ViewMode::Single;
        self.state.active_pane = 0;
        self.selection_anchor = None;
        ImageResources::clear(&self.render_state);

        for path in files {
            let metadata = std::fs::metadata(&path).ok();
            let id = self.state.next_id;
            self.state.next_id += 1;
            self.state.items.push(crate::model::ImageItem {
                id,
                path,
                modified: metadata.as_ref().and_then(|value| value.modified().ok()),
                file_size: metadata.map_or(0, |value| value.len()),
            });
        }
        self.state.sort = SortMode::Name;
        self.state.sort();
        if let Some(selected_file) = selected_file {
            self.state.current = self.state.items.iter().position(|item| {
                paths_equal(&item.path, &selected_file)
            });
        }
        self.status = if self.state.items.is_empty() {
            Some("Поддерживаемые изображения не найдены".to_owned())
        } else {
            None
        };
    }

    fn toolbar(&mut self, ui_root: &mut egui::Ui) {
        let context = ui_root.ctx().clone();
        let pointer_near_top = context
            .pointer_hover_pos()
            .is_some_and(|position| position.y <= 58.0);
        if !self.state.toolbar_pinned
            && !self.state.force_toolbar
            && !pointer_near_top
            && !self.state.show_settings
        {
            return;
        }

        egui::Panel::top("main_toolbar")
            .frame(egui::Frame::new().fill(Color32::from_gray(24)).inner_margin(6.0))
            .show(ui_root, |ui| {
                ui.horizontal(|ui| {
                    if ui.button("Папка").clicked() {
                        self.open_folder_dialog();
                    }
                    if ui.button("Файлы").clicked() {
                        self.open_files_dialog();
                    }
                    ui.separator();
                    if ui
                        .add_enabled(self.state.current.is_some(), egui::Button::new("Назад"))
                        .on_hover_text("Предыдущее (стрелка влево)")
                        .clicked()
                    {
                        self.state.navigate(-1);
                    }
                    if ui
                        .add_enabled(self.state.current.is_some(), egui::Button::new("Вперёд"))
                        .on_hover_text("Следующее (стрелка вправо)")
                        .clicked()
                    {
                        self.state.navigate(1);
                    }
                    ui.separator();
                    ui.selectable_value(&mut self.state.mode, ViewMode::Single, "Одно");
                    if ui
                        .add_enabled(
                            (2..=4).contains(&self.state.selected.len()),
                            egui::Button::new("Сетка"),
                        )
                        .on_hover_text("Выберите 2–4 файла через Ctrl+Click")
                        .clicked()
                    {
                        self.state.mode = ViewMode::Grid;
                        self.state.active_pane = 0;
                        self.state.current = self.state.selected.first().copied();
                    }
                    if ui
                        .add_enabled(
                            self.state.selected.len() == 2,
                            egui::Button::new("До/после"),
                        )
                        .clicked()
                    {
                        self.state.mode = ViewMode::Compare;
                        self.state.active_pane = 0;
                        self.state.current = self.state.selected.first().copied();
                    }
                    ui.separator();
                    egui::ComboBox::new("fit_mode", "")
                        .selected_text(self.state.fit.label())
                        .show_ui(ui, |ui| {
                            for value in [
                                FitMode::Fit,
                                FitMode::Width,
                                FitMode::Height,
                                FitMode::Actual,
                            ] {
                                ui.selectable_value(&mut self.state.fit, value, value.label());
                            }
                        });
                    ui.separator();
                    ui.toggle_value(&mut self.state.show_list, "Список");
                    ui.toggle_value(&mut self.state.show_settings, "Настройки");
                    if ui
                        .button(if self.state.toolbar_pinned {
                            "Открепить"
                        } else {
                            "Закрепить"
                        })
                        .clicked()
                    {
                        self.state.toolbar_pinned = !self.state.toolbar_pinned;
                    }
                    if let Some(current) = self.state.current {
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            ui.label(format!("{} / {}", current + 1, self.state.items.len()));
                        });
                    }
                });
            });
    }

    fn settings(&mut self, ui_root: &mut egui::Ui) {
        if !self.state.show_settings {
            return;
        }
        egui::Panel::right("settings")
            .resizable(false)
            .exact_size(260.0)
            .show(ui_root, |ui| {
                ui.heading("Настройки");
                ui.separator();
                ui.label("Интерполяция");
                for value in [
                    Interpolation::Bicubic,
                    Interpolation::Bilinear,
                    Interpolation::Nearest,
                ] {
                    ui.selectable_value(
                        &mut self.state.interpolation,
                        value,
                        value.label(),
                    );
                }
                ui.separator();
                ui.label("Синхронизация сетки");
                let previous = self.state.sync;
                egui::ComboBox::new("sync_mode", "")
                    .selected_text(self.state.sync.label())
                    .show_ui(ui, |ui| {
                        for value in [
                            SyncMode::Off,
                            SyncMode::SourceScale,
                            SyncMode::RelativeFit,
                            SyncMode::Width,
                            SyncMode::Height,
                        ] {
                            ui.selectable_value(&mut self.state.sync, value, value.label());
                        }
                    });
                if previous != self.state.sync && self.state.sync != SyncMode::Off {
                    self.state.apply_sync();
                }
                ui.add_enabled(
                    self.state.sync != SyncMode::Off,
                    egui::Checkbox::new(&mut self.state.sync_pan, "Синхронизировать позицию"),
                );
                ui.separator();
                ui.label("Сравнение");
                ui.horizontal(|ui| {
                    ui.selectable_value(&mut self.state.compare_mode, CompareMode::Wipe, "Слайдер");
                    ui.selectable_value(
                        &mut self.state.compare_mode,
                        CompareMode::Overlay,
                        "Наложение",
                    );
                });
                match self.state.compare_mode {
                    CompareMode::Wipe => {
                        ui.add(
                            egui::Slider::new(&mut self.state.divider, 0.0..=1.0)
                                .text("Граница"),
                        );
                    }
                    CompareMode::Overlay => {
                        ui.add(
                            egui::Slider::new(&mut self.state.opacity, 0.0..=1.0)
                                .text("Непрозрачность"),
                        );
                    }
                }
                if ui.button("Поменять До/После").clicked() && self.state.selected.len() == 2 {
                    self.state.selected.swap(0, 1);
                }
                ui.separator();
                ui.label("Список изображений");
                ui.horizontal(|ui| {
                    ui.selectable_value(
                        &mut self.state.list_position,
                        ListPosition::Bottom,
                        "Снизу",
                    );
                    ui.selectable_value(&mut self.state.list_position, ListPosition::Left, "Слева");
                });
                ui.checkbox(&mut self.state.toolbar_pinned, "Основная панель всегда видна");
                ui.separator();
                ui.label("Сортировка");
                egui::ComboBox::new("sort_mode", "")
                    .selected_text(match self.state.sort {
                        SortMode::Name => "Имя",
                        SortMode::Modified => "Дата изменения",
                        SortMode::Size => "Размер файла",
                        SortMode::Manual => "Ручной порядок",
                    })
                    .show_ui(ui, |ui| {
                        for (value, label) in [
                            (SortMode::Name, "Имя"),
                            (SortMode::Modified, "Дата изменения"),
                            (SortMode::Size, "Размер файла"),
                            (SortMode::Manual, "Ручной порядок"),
                        ] {
                            ui.selectable_value(&mut self.state.sort, value, label);
                        }
                    });
                if ui.button("Применить сортировку").clicked() {
                    self.state.sort();
                }
                ui.checkbox(&mut self.state.descending, "По убыванию");
                ui.separator();
                ui.label("H — панель\nT — список\nF — полный экран\n0 — вписать\n1 — 100 %");
            });
    }

    fn list_panel(&mut self, ui_root: &mut egui::Ui) {
        if !self.state.show_list {
            return;
        }
        let mut action = None;
        let mut move_action = None;
        let mut show_list = |ui: &mut egui::Ui, state: &ViewerState| {
            ui.horizontal(|ui| {
                ui.label(format!("Изображения: {}", state.items.len()));
                ui.label("Ctrl+Click — выбрать для сравнения");
                if ui.button("Вверх").clicked() {
                    move_action = Some(-1);
                }
                if ui.button("Вниз").clicked() {
                    move_action = Some(1);
                }
            });
            ui.separator();
        };

        match self.state.list_position {
            ListPosition::Left => {
                egui::Panel::left("image_list")
                    .resizable(true)
                    .default_size(230.0)
                    .show(ui_root, |ui| {
                        show_list(ui, &self.state);
                        egui::ScrollArea::vertical().show(ui, |ui| {
                            action = self.list_items(ui);
                        });
                    });
            }
            ListPosition::Bottom => {
                egui::Panel::bottom("image_list")
                    .resizable(true)
                    .default_size(180.0)
                    .show(ui_root, |ui| {
                        show_list(ui, &self.state);
                        egui::ScrollArea::vertical().show(ui, |ui| {
                            action = self.list_items(ui);
                        });
                    });
            }
        }

        if let Some(delta) = move_action {
            self.state.move_current(delta);
        }
        if let Some((index, modifiers)) = action {
            if modifiers.shift {
                self.state.set_current(index);
                let start = self.selection_anchor.unwrap_or(index).min(index);
                let end = self.selection_anchor.unwrap_or(index).max(index);
                self.state.selected.clear();
                for selected in start..=end {
                    if self.state.selected.len() == 4 {
                        break;
                    }
                    self.state.selected.push(selected);
                }
            } else if modifiers.ctrl || modifiers.command {
                self.state.current = Some(index);
                self.state.toggle_selected(index);
                self.selection_anchor = Some(index);
            } else {
                self.state.set_current(index);
                self.selection_anchor = Some(index);
            }
        }
    }

    fn list_items(&self, ui: &mut egui::Ui) -> Option<(usize, egui::Modifiers)> {
        let mut action = None;
        for (index, item) in self.state.items.iter().enumerate() {
            let selection_position = self
                .state
                .selected
                .iter()
                .position(|&selected| selected == index);
            let title = match selection_position {
                Some(position) => format!("[{}] {}", position + 1, item.name()),
                None => item.name(),
            };
            let response = ui.selectable_label(self.state.current == Some(index), title);
            if response.clicked() {
                action = Some((index, ui.input(|input| input.modifiers)));
            }
        }
        action
    }

    fn handle_input(&mut self, context: &egui::Context) {
        let dropped = context.input(|input| {
            input
                .raw
                .dropped_files
                .iter()
                .map(|file| file.path().to_path_buf())
                .collect::<Vec<_>>()
        });
        if !dropped.is_empty() {
            self.open_paths(dropped);
        }

        let wants_keyboard = !context.egui_wants_keyboard_input();
        if !wants_keyboard {
            return;
        }
        if context.input(|input| input.key_pressed(egui::Key::H)) {
            self.state.force_toolbar = !self.state.force_toolbar;
        }
        if context.input(|input| input.key_pressed(egui::Key::T)) {
            self.state.show_list = !self.state.show_list;
        }
        if context.input(|input| input.key_pressed(egui::Key::F)) {
            let fullscreen = context.input(|input| input.viewport().fullscreen.unwrap_or(false));
            context.send_viewport_cmd(egui::ViewportCommand::Fullscreen(!fullscreen));
        }
        if context.input(|input| input.key_pressed(egui::Key::Num0)) {
            self.state.fit = FitMode::Fit;
            self.reset_transforms();
        }
        if context.input(|input| input.key_pressed(egui::Key::Num1)) {
            self.state.fit = FitMode::Actual;
            self.reset_transforms();
        }
        if self.state.mode == ViewMode::Compare
            && self.state.compare_mode == CompareMode::Wipe
        {
            if context.input(|input| input.key_pressed(egui::Key::ArrowLeft)) {
                self.state.divider = (self.state.divider - 0.02).max(0.0);
            }
            if context.input(|input| input.key_pressed(egui::Key::ArrowRight)) {
                self.state.divider = (self.state.divider + 0.02).min(1.0);
            }
        } else {
            if context.input(|input| input.key_pressed(egui::Key::ArrowLeft)) {
                self.state.navigate(-1);
            }
            if context.input(|input| input.key_pressed(egui::Key::ArrowRight)) {
                self.state.navigate(1);
            }
        }
        if context.input(|input| {
            input.key_pressed(egui::Key::Plus) || input.key_pressed(egui::Key::Equals)
        }) {
            self.zoom_visible(1.25);
        }
        if context.input(|input| input.key_pressed(egui::Key::Minus)) {
            self.zoom_visible(0.8);
        }
    }

    fn reset_transforms(&mut self) {
        for index in self.state.visible_indices() {
            if let Some(item) = self.state.items.get(index) {
                self.state.set_transform(item.id, ViewTransform::default());
            }
        }
    }

    fn zoom_visible(&mut self, factor: f32) {
        let indices = self.state.visible_indices();
        let rect = Rect::from_min_size(Pos2::ZERO, Vec2::new(1000.0, 1000.0));
        for index in indices {
            if let Some(item) = self.state.items.get(index) {
                let id = item.id;
                let mut transform = self.state.transform(id);
                transform.zoom_at(factor, rect.center(), rect);
                self.state.set_transform(id, transform);
            }
        }
    }

    fn show_viewer(&mut self, ui: &mut egui::Ui) {
        let available = ui.available_rect_before_wrap();
        if self.state.items.is_empty() {
            ui.scope_builder(
                egui::UiBuilder::new().max_rect(available.shrink(40.0)),
                |ui| {
                ui.centered_and_justified(|ui| {
                    ui.vertical_centered(|ui| {
                        ui.heading("ICView");
                        ui.label("Откройте папку или перетащите изображения в окно");
                        if ui.button("Открыть папку").clicked() {
                            self.open_folder_dialog();
                        }
                    });
                });
            });
            return;
        }

        let indices = self.state.visible_indices();
        if indices.is_empty() {
            ui.centered_and_justified(|ui| {
                ui.label("Выберите 2–4 изображения в списке для сравнения");
            });
            return;
        }

        let rects = layout_rects(available, self.state.mode, indices.len());
        for (pane, (index, rect)) in indices.into_iter().zip(rects).enumerate() {
            self.show_image(ui, index, pane, rect);
        }
    }

    fn show_image(&mut self, ui: &mut egui::Ui, index: usize, pane: usize, rect: Rect) {
        let Some(item) = self.state.items.get(index) else {
            return;
        };
        let id = item.id;
        self.state.request(id);
        if self.state.mode == ViewMode::Compare {
            if let Some(&other) = self.state.selected.get(1) {
                if let Some(other) = self.state.items.get(other) {
                    self.state.request(other.id);
                }
            }
        }

        let response = ui.allocate_rect(rect, Sense::click_and_drag());
        if response.clicked() {
            self.state.active_pane = pane;
            self.state.current = Some(index);
        }

        let pointer = response.hover_pos().or_else(|| ui.ctx().pointer_hover_pos());
        let scroll = if response.hovered() {
            ui.input(|input| input.smooth_scroll_delta.y)
        } else {
            0.0
        };
        if scroll.abs() > 0.0 {
            self.state.active_pane = pane;
            let mut transform = self.state.transform(id);
            if let Some(pointer) = pointer {
                transform.zoom_at((scroll * 0.002).exp(), pointer, rect);
            }
            self.state.set_transform(id, transform);
            if self.state.mode == ViewMode::Compare {
                self.sync_compare_transform(id, transform);
            }
        }
        if response.drag_started() {
            self.dragging_divider = self.state.mode == ViewMode::Compare
                && self.state.compare_mode == CompareMode::Wipe
                && pointer.is_some_and(|position| {
                    (position.x - (rect.left() + rect.width() * self.state.divider)).abs() <= 12.0
                });
        }
        if response.dragged() {
            if self.dragging_divider {
                if let Some(pointer) = pointer {
                    self.state.divider = ((pointer.x - rect.left()) / rect.width()).clamp(0.0, 1.0);
                }
            } else {
                let mut transform = self.state.transform(id);
                transform.pan += response.drag_delta();
                self.state.set_transform(id, transform);
                if self.state.mode == ViewMode::Compare {
                    self.sync_compare_transform(id, transform);
                }
            }
        }
        if response.drag_stopped() {
            self.dragging_divider = false;
        }

        ui.painter()
            .rect_filled(rect, 0.0, Color32::from_rgb(14, 15, 17));
        let Some(first) = self.state.decoded.get(&id).cloned() else {
            let message = self
                .state
                .errors
                .get(&id)
                .map_or("Загрузка…".to_owned(), |error| format!("Ошибка: {error}"));
            ui.painter().text(
                rect.center(),
                egui::Align2::CENTER_CENTER,
                message,
                FontId::default(),
                Color32::LIGHT_GRAY,
            );
            return;
        };

        let second = if self.state.mode == ViewMode::Compare {
            self.state
                .selected
                .get(1)
                .and_then(|&index| self.state.items.get(index))
                .and_then(|item| self.state.decoded.get(&item.id))
                .cloned()
        } else {
            None
        };
        if self.state.mode == ViewMode::Compare && second.is_none() {
            ui.painter().text(
                rect.center(),
                egui::Align2::CENTER_CENTER,
                "Загрузка второго изображения…",
                FontId::default(),
                Color32::LIGHT_GRAY,
            );
            return;
        }

        let pixels_per_point = ui.ctx().pixels_per_point();
        let transform = self.effective_transform(index, pane, rect, pixels_per_point);
        let first_size = Vec2::new(first.width as f32, first.height as f32);
        let (scale, second_scale) = if let Some(second) = &second {
            let second_size = Vec2::new(second.width as f32, second.height as f32);
            (
                transform.scale(first_size, rect.size(), self.state.fit, pixels_per_point),
                transform.scale(second_size, rect.size(), self.state.fit, pixels_per_point),
            )
        } else {
            let scale = transform.scale(first_size, rect.size(), self.state.fit, pixels_per_point);
            (scale, scale)
        };
        let uniforms = ImageUniforms {
            first_size: [first_size.x, first_size.y],
            second_size: second.as_ref().map_or([first_size.x, first_size.y], |image| {
                [image.width as f32, image.height as f32]
            }),
            viewport_size: [rect.width(), rect.height()],
            pan: [transform.pan.x, transform.pan.y],
            scale,
            second_scale,
            filter: self.state.interpolation.shader_index(),
            mode: match self.state.mode {
                ViewMode::Single | ViewMode::Grid => 0,
                ViewMode::Compare => match self.state.compare_mode {
                    CompareMode::Wipe => 1,
                    CompareMode::Overlay => 2,
                },
            },
            divider: self.state.divider,
            opacity: self.state.opacity,
            padding: [0.0; 2],
        };
        ui.painter().add(egui_wgpu::Callback::new_paint_callback(
            rect,
            ImageCallback::new(first, second, uniforms),
        ));

        if self.state.mode == ViewMode::Grid && pane == self.state.active_pane {
            ui.painter().rect_stroke(
                rect,
                0.0,
                Stroke::new(2.0, Color32::from_rgb(80, 145, 230)),
                egui::StrokeKind::Inside,
            );
        }
        if self.state.mode == ViewMode::Compare {
            if self.state.compare_mode == CompareMode::Wipe {
                let x = rect.left() + rect.width() * self.state.divider;
                ui.painter().line_segment(
                    [Pos2::new(x, rect.top()), Pos2::new(x, rect.bottom())],
                    Stroke::new(2.0, Color32::WHITE),
                );
            }
            for (text, position) in [
                ("До", rect.left_top() + Vec2::new(12.0, 12.0)),
                ("После", rect.right_top() + Vec2::new(-48.0, 12.0)),
            ] {
                ui.painter().text(
                    position,
                    egui::Align2::LEFT_TOP,
                    text,
                    FontId::proportional(16.0),
                    Color32::WHITE,
                );
            }
        }
    }

    fn effective_transform(
        &mut self,
        index: usize,
        pane: usize,
        rect: Rect,
        pixels_per_point: f32,
    ) -> ViewTransform {
        let Some(item) = self.state.items.get(index) else {
            return ViewTransform::default();
        };
        let id = item.id;
        let mut transform = self.state.transform(id);
        if self.state.mode != ViewMode::Grid
            || self.state.sync == SyncMode::Off
            || pane == self.state.active_pane
        {
            return transform;
        }

        let Some(&leader_index) = self.state.selected.get(self.state.active_pane) else {
            return transform;
        };
        let Some(leader) = self.state.items.get(leader_index) else {
            return transform;
        };
        let Some(leader_image) = self.state.decoded.get(&leader.id).cloned() else {
            return transform;
        };
        let Some(image) = self.state.decoded.get(&id).cloned() else {
            return transform;
        };
        let leader_transform = self.state.transform(leader.id);
        let leader_size = Vec2::new(leader_image.width as f32, leader_image.height as f32);
        let image_size = Vec2::new(image.width as f32, image.height as f32);
        let leader_scale = leader_transform.scale(
            leader_size,
            rect.size(),
            self.state.fit,
            pixels_per_point,
        );
        let base_scale = ViewTransform::default().scale(
            image_size,
            rect.size(),
            self.state.fit,
            pixels_per_point,
        );
        let target_scale = match self.state.sync {
            SyncMode::Off => return transform,
            SyncMode::SourceScale => leader_scale,
            SyncMode::RelativeFit => base_scale * leader_transform.zoom,
            SyncMode::Width => leader_scale * leader_size.x / image_size.x,
            SyncMode::Height => leader_scale * leader_size.y / image_size.y,
        };
        transform.zoom = target_scale / base_scale;
        if self.state.sync_pan {
            transform.pan = leader_transform.pan;
        }
        self.state.set_transform(id, transform);
        transform
    }

    fn sync_compare_transform(&mut self, source_id: u64, transform: ViewTransform) {
        for index in self.state.selected.clone() {
            if let Some(item) = self.state.items.get(index) {
                if item.id != source_id {
                    self.state.set_transform(item.id, transform);
                }
            }
        }
    }

    fn status(&self, context: &egui::Context) {
        let Some(message) = &self.status else {
            return;
        };
        egui::Area::new(egui::Id::unique("status"))
            .anchor(egui::Align2::CENTER_BOTTOM, Vec2::new(0.0, -12.0))
            .show(context, |ui| {
                egui::Frame::popup(ui.style()).show(ui, |ui| {
                    ui.label(message);
                });
            });
    }
}

impl eframe::App for IcViewApp {
    fn logic(&mut self, context: &egui::Context, _frame: &mut eframe::Frame) {
        if self.state.receive_decoded() {
            context.request_repaint();
        }
        if !self.state.pending.is_empty() {
            context.request_repaint_after(std::time::Duration::from_millis(50));
        }
        self.handle_input(context);
    }

    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        self.toolbar(ui);
        self.settings(ui);
        self.list_panel(ui);
        egui::CentralPanel::default()
            .frame(egui::Frame::new().fill(Color32::from_rgb(14, 15, 17)))
            .show(ui, |ui| self.show_viewer(ui));
        let context = ui.ctx().clone();
        self.status(&context);
    }
}

fn layout_rects(rect: Rect, mode: ViewMode, count: usize) -> Vec<Rect> {
    if mode != ViewMode::Grid || count == 1 {
        return vec![rect];
    }
    let gap = 4.0;
    if count == 2 {
        let width = (rect.width() - gap) * 0.5;
        return vec![
            Rect::from_min_size(rect.min, Vec2::new(width, rect.height())),
            Rect::from_min_size(
                rect.min + Vec2::new(width + gap, 0.0),
                Vec2::new(width, rect.height()),
            ),
        ];
    }
    let width = (rect.width() - gap) * 0.5;
    let height = (rect.height() - gap) * 0.5;
    [
        rect.min,
        rect.min + Vec2::new(width + gap, 0.0),
        rect.min + Vec2::new(0.0, height + gap),
        rect.min + Vec2::new(width + gap, height + gap),
    ]
    .into_iter()
    .take(count)
    .map(|min| Rect::from_min_size(min, Vec2::new(width, height)))
    .collect()
}

fn paths_equal(left: &Path, right: &Path) -> bool {
    match (left.canonicalize(), right.canonicalize()) {
        (Ok(left), Ok(right)) => left == right,
        _ => left == right,
    }
}
