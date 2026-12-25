//! What the interface remembers between runs.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use super::map::{Axis, ColorBy};
use super::panes::{self, Pane};
use super::theme::ThemeType;
use crate::walk::Stride;

pub(crate) const DENSITY: f32 = 0.4;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "kebab-case")]
pub struct Preferences {
    pub(crate) theme: ThemeType,
    pub(crate) x: Axis,
    pub(crate) y: Axis,
    pub(crate) color: ColorBy,
    /// How close together the dots on the map are, 0 to 1.
    pub(crate) density: f32,
    pub(crate) volume: f32,
    /// Play every sample at about the same loudness.
    pub(crate) even_loudness: bool,
    pub(crate) play_on_hover: bool,
    pub(crate) show_hints: bool,
    pub(crate) show_duplicates: bool,
    pub(crate) stride: Stride,
    /// Folders whose samples are left out of everything, or not although the one they're in is. The
    /// closest one counts.
    #[serde(alias = "muted")]
    pub(crate) excluded: BTreeMap<String, bool>,
    /// The panels next to the map.
    pub(crate) sidebar: Pane,
    pub(crate) list: Pane,
    /// The sidebar shows the packs rather than the filters.
    pub(crate) show_packs: bool,
    /// The sidebar's sections that are folded away, by name.
    pub(crate) folded: Vec<String>,
}

impl Default for Preferences {
    fn default() -> Self {
        Self {
            theme: ThemeType::Dark,
            x: Axis::Similarity,
            y: Axis::Similarity,
            color: ColorBy::Type,
            density: DENSITY,
            volume: 0.8,
            even_loudness: true,
            play_on_hover: false,
            show_hints: true,
            show_duplicates: false,
            stride: Stride::default(),
            excluded: BTreeMap::new(),
            sidebar: Pane { open: true, width: panes::WIDTHS[panes::LEFT] },
            list: Pane { open: true, width: panes::WIDTHS[panes::RIGHT] },
            show_packs: false,
            folded: Vec::new(),
        }
    }
}

/// The app's own folder.
pub fn app_folder() -> PathBuf {
    dirs_next::data_dir()
        .or_else(dirs_next::home_dir)
        .unwrap_or_else(std::env::temp_dir)
        .join("danmarkowal")
        .join("sample-space")
}

impl Preferences {
    /// Missing entries take their defaults, and so does an unreadable file.
    pub fn load(path: &Path) -> Self {
        std::fs::read_to_string(path).ok().and_then(|text| serde_json::from_str(&text).ok()).unwrap_or_default()
    }

    /// Goes through a temporary file, so a crash can't leave half of it behind.
    pub fn save(&self, path: &Path) -> std::io::Result<()> {
        if let Some(folder) = path.parent() {
            std::fs::create_dir_all(folder)?;
        }
        let temporary = path.with_extension("json.tmp");
        std::fs::write(&temporary, serde_json::to_string_pretty(self).map_err(std::io::Error::other)?)?;
        std::fs::rename(&temporary, path)
    }
}
