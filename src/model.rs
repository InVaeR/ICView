use std::{
    collections::{HashMap, HashSet},
    path::PathBuf,
    sync::{Arc, mpsc},
    time::SystemTime,
};

use eframe::egui::{Pos2, Rect, Vec2};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ViewMode {
    #[default]
    Single,
    Grid,
    Compare,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Interpolation {
    Nearest,
    Bilinear,
    #[default]
    Bicubic,
}

impl Interpolation {
    pub fn shader_index(self) -> u32 {
        match self {
            Self::Nearest => 0,
            Self::Bilinear => 1,
            Self::Bicubic => 2,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Nearest => "Nearest",
            Self::Bilinear => "Bilinear",
            Self::Bicubic => "Bicubic",
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum FitMode {
    #[default]
    Fit,
    Width,
    Height,
    Actual,
}

impl FitMode {
    pub fn label(self) -> &'static str {
        match self {
            Self::Fit => "Вписать",
            Self::Width => "По ширине",
            Self::Height => "По высоте",
            Self::Actual => "100 %",
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SyncMode {
    #[default]
    Off,
    SourceScale,
    RelativeFit,
    Width,
    Height,
}

impl SyncMode {
    pub fn label(self) -> &'static str {
        match self {
            Self::Off => "Независимо",
            Self::SourceScale => "Одинаковый %",
            Self::RelativeFit => "От подгонки",
            Self::Width => "По ширине",
            Self::Height => "По высоте",
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum CompareMode {
    #[default]
    Wipe,
    Overlay,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SortMode {
    #[default]
    Name,
    Modified,
    Size,
    Manual,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ListPosition {
    Left,
    #[default]
    Bottom,
}

#[derive(Debug)]
pub struct ImageItem {
    pub id: u64,
    pub path: PathBuf,
    pub modified: Option<SystemTime>,
    pub file_size: u64,
}

impl ImageItem {
    pub fn name(&self) -> String {
        self.path
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_else(|| self.path.display().to_string())
    }
}

pub struct DecodedImage {
    pub id: u64,
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

pub struct LoadResult {
    pub id: u64,
    pub result: Result<DecodedImage, String>,
}

#[derive(Clone, Copy, Debug)]
pub struct ViewTransform {
    pub zoom: f32,
    pub pan: Vec2,
}

impl Default for ViewTransform {
    fn default() -> Self {
        Self {
            zoom: 1.0,
            pan: Vec2::ZERO,
        }
    }
}

impl ViewTransform {
    pub fn scale(
        self,
        image_size: Vec2,
        viewport: Vec2,
        fit: FitMode,
        pixels_per_point: f32,
    ) -> f32 {
        let base = match fit {
            FitMode::Fit => (viewport.x / image_size.x)
                .min(viewport.y / image_size.y)
                .max(0.000_001),
            FitMode::Width => (viewport.x / image_size.x).max(0.000_001),
            FitMode::Height => (viewport.y / image_size.y).max(0.000_001),
            FitMode::Actual => 1.0 / pixels_per_point.max(0.1),
        };
        base * self.zoom
    }

    pub fn zoom_at(&mut self, factor: f32, pointer: Pos2, rect: Rect) {
        let old_zoom = self.zoom;
        let new_zoom = (old_zoom * factor).clamp(0.01, 256.0);
        if (new_zoom - old_zoom).abs() < f32::EPSILON {
            return;
        }

        let local = pointer - rect.center() - self.pan;
        self.pan = pointer - rect.center() - local * (new_zoom / old_zoom);
        self.zoom = new_zoom;
    }
}

pub struct ViewerState {
    pub items: Vec<ImageItem>,
    pub current: Option<usize>,
    pub selected: Vec<usize>,
    pub active_pane: usize,
    pub mode: ViewMode,
    pub fit: FitMode,
    pub interpolation: Interpolation,
    pub sync: SyncMode,
    pub sync_pan: bool,
    pub compare_mode: CompareMode,
    pub divider: f32,
    pub opacity: f32,
    pub transforms: HashMap<u64, ViewTransform>,
    pub sort: SortMode,
    pub descending: bool,
    pub list_position: ListPosition,
    pub show_list: bool,
    pub show_settings: bool,
    pub toolbar_pinned: bool,
    pub force_toolbar: bool,
    pub next_id: u64,
    pub decoded: HashMap<u64, Arc<DecodedImage>>,
    pub errors: HashMap<u64, String>,
    pub pending: HashSet<u64>,
    pub sender: mpsc::Sender<LoadResult>,
    pub receiver: mpsc::Receiver<LoadResult>,
}

impl ViewerState {
    pub fn new() -> Self {
        let (sender, receiver) = mpsc::channel();
        Self {
            items: Vec::new(),
            current: None,
            selected: Vec::new(),
            active_pane: 0,
            mode: ViewMode::Single,
            fit: FitMode::Fit,
            interpolation: Interpolation::Bicubic,
            sync: SyncMode::Off,
            sync_pan: false,
            compare_mode: CompareMode::Wipe,
            divider: 0.5,
            opacity: 0.5,
            transforms: HashMap::new(),
            sort: SortMode::Name,
            descending: false,
            list_position: ListPosition::Bottom,
            show_list: false,
            show_settings: false,
            toolbar_pinned: false,
            force_toolbar: false,
            next_id: 0,
            decoded: HashMap::new(),
            errors: HashMap::new(),
            pending: HashSet::new(),
            sender,
            receiver,
        }
    }

    pub fn receive_decoded(&mut self) -> bool {
        let mut changed = false;
        while let Ok(message) = self.receiver.try_recv() {
            self.pending.remove(&message.id);
            match message.result {
                Ok(image) => {
                    self.errors.remove(&message.id);
                    self.decoded.insert(message.id, Arc::new(image));
                }
                Err(error) => {
                    log::warn!("Image {}: {}", message.id, error);
                    self.errors.insert(message.id, error);
                }
            }
            changed = true;
        }
        changed
    }

    pub fn request(&mut self, id: u64) {
        if self.decoded.contains_key(&id)
            || self.errors.contains_key(&id)
            || !self.pending.insert(id)
        {
            return;
        }
        let Some(item) = self.items.iter().find(|item| item.id == id) else {
            self.pending.remove(&id);
            return;
        };
        let path = item.path.clone();
        let sender = self.sender.clone();
        std::thread::spawn(move || {
            let result = image::ImageReader::open(&path)
                .map_err(|error| error.to_string())
                .and_then(|reader| {
                    reader
                        .with_guessed_format()
                        .map_err(|error| error.to_string())?
                        .decode()
                        .map_err(|error| error.to_string())
                })
                .map(|image| {
                    let rgba = image.into_rgba8();
                    DecodedImage {
                        id,
                        width: rgba.width(),
                        height: rgba.height(),
                        rgba: rgba.into_raw(),
                    }
                });
            if sender.send(LoadResult { id, result }).is_err() {
                log::debug!("Image loader stopped because the application closed");
            }
        });
    }

    pub fn transform(&self, id: u64) -> ViewTransform {
        self.transforms.get(&id).copied().unwrap_or_default()
    }

    pub fn set_transform(&mut self, id: u64, transform: ViewTransform) {
        self.transforms.insert(id, transform);
    }

    pub fn visible_indices(&self) -> Vec<usize> {
        match self.mode {
            ViewMode::Single => self.current.into_iter().collect(),
            ViewMode::Grid | ViewMode::Compare => self.selected.clone(),
        }
    }

    pub fn set_current(&mut self, index: usize) {
        if index < self.items.len() {
            self.current = Some(index);
            if self.mode == ViewMode::Single {
                self.selected.clear();
            }
        }
    }

    pub fn navigate(&mut self, delta: isize) {
        let Some(current) = self.current else {
            return;
        };
        let next = (current as isize + delta).clamp(0, self.items.len() as isize - 1) as usize;
        self.set_current(next);
    }

    pub fn toggle_selected(&mut self, index: usize) {
        if index >= self.items.len() {
            return;
        }
        if let Some(position) = self.selected.iter().position(|&value| value == index) {
            self.selected.remove(position);
        } else if self.selected.len() < 4 {
            self.selected.push(index);
        }
    }

    pub fn sort(&mut self) {
        if self.sort == SortMode::Manual {
            return;
        }
        let descending = self.descending;
        let mode = self.sort;
        self.items.sort_by(|left, right| {
            let ordering = match mode {
                SortMode::Name => natural_key(&left.name()).cmp(&natural_key(&right.name())),
                SortMode::Modified => left.modified.cmp(&right.modified),
                SortMode::Size => left.file_size.cmp(&right.file_size),
                SortMode::Manual => std::cmp::Ordering::Equal,
            };
            if descending {
                ordering.reverse()
            } else {
                ordering
            }
        });
        self.current = self.items.first().map(|_| 0);
        self.selected.clear();
    }

    pub fn move_current(&mut self, delta: isize) {
        let Some(index) = self.current else {
            return;
        };
        let Some(target) = index.checked_add_signed(delta) else {
            return;
        };
        if target >= self.items.len() {
            return;
        }
        self.items.swap(index, target);
        self.current = Some(target);
        self.sort = SortMode::Manual;
        self.selected.clear();
    }

    pub fn apply_sync(&mut self) {
        if self.sync == SyncMode::Off || self.mode != ViewMode::Grid {
            return;
        }
        let Some(&leader_index) = self.selected.get(self.active_pane) else {
            return;
        };
        let Some(leader) = self.items.get(leader_index) else {
            return;
        };
        let leader_transform = self.transform(leader.id);
        for (pane, index) in self.selected.clone().into_iter().enumerate() {
            if pane == self.active_pane {
                continue;
            }
            let Some(item) = self.items.get(index) else {
                continue;
            };
            let mut transform = self.transform(item.id);
            match self.sync {
                SyncMode::Off => {}
                SyncMode::SourceScale | SyncMode::RelativeFit => transform.zoom = leader_transform.zoom,
                SyncMode::Width | SyncMode::Height => {
                    // Exact dimensions are applied during layout, when viewport sizes are known.
                    transform.zoom = leader_transform.zoom;
                }
            }
            if self.sync_pan {
                transform.pan = leader_transform.pan;
            }
            self.set_transform(item.id, transform);
        }
    }
}

pub fn natural_key(value: &str) -> String {
    let mut result = String::new();
    let mut digits = String::new();
    for character in value.chars() {
        if character.is_ascii_digit() {
            digits.push(character);
        } else {
            if !digits.is_empty() {
                result.push_str(&format!("{:020}", digits.parse::<u64>().unwrap_or(u64::MAX)));
                digits.clear();
            }
            result.extend(character.to_lowercase());
        }
    }
    if !digits.is_empty() {
        result.push_str(&format!("{:020}", digits.parse::<u64>().unwrap_or(u64::MAX)));
    }
    result
}

pub fn is_supported(path: &std::path::Path) -> bool {
    path.extension()
        .and_then(|extension| extension.to_str())
        .map(|extension| {
            matches!(
                extension.to_ascii_lowercase().as_str(),
                "jpg" | "jpeg" | "png" | "webp" | "bmp" | "tif" | "tiff" | "gif"
            )
        })
        .unwrap_or(false)
}
