//! External PBR texture sets: maps authored elsewhere (MaterialCraft, TextureCraft,
//! Material Maker, a photo scan) embedded into the `.glb` by material name.
//!
//! PNG bytes are copied as they are, so no image decoder is needed. `orm` must
//! already be packed the glTF way: R = occlusion, G = roughness, B = metallic.

use serde::{Deserialize, Serialize};
use std::path::Path;

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct TextureSet {
    /// Name of the `mat(...)` this set replaces.
    pub material: String,
    pub base_color: Option<Vec<u8>>,
    /// Tangent-space normal map, OpenGL convention (+Y up), as glTF requires.
    pub normal: Option<Vec<u8>>,
    pub orm: Option<Vec<u8>>,
}

impl TextureSet {
    /// Reads `*basecolor.png` (or `*albedo.png`), `*normal.png` and `*orm.png` from `dir`.
    pub fn from_dir(material: &str, dir: &Path) -> Result<Self, String> {
        let mut files: Vec<_> = std::fs::read_dir(dir)
            .map_err(|e| format!("texture folder '{}': {e}", dir.display()))?
            .filter_map(|entry| entry.ok().map(|entry| entry.path()))
            .collect();
        files.sort();
        let find = |suffixes: &[&str]| -> Result<Option<Vec<u8>>, String> {
            let mut hits = files.iter().filter(|p| {
                let name = p
                    .file_name()
                    .unwrap_or_default()
                    .to_string_lossy()
                    .to_lowercase();
                suffixes.iter().any(|s| name.ends_with(s))
            });
            let Some(path) = hits.next() else {
                return Ok(None);
            };
            if hits.next().is_some() {
                return Err(format!(
                    "texture folder '{}' has more than one {} file",
                    dir.display(),
                    suffixes[0]
                ));
            }
            let bytes = std::fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
            if !bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
                return Err(format!("{} is not a PNG", path.display()));
            }
            Ok(Some(bytes))
        };
        let set = Self {
            material: material.to_string(),
            base_color: find(&["basecolor.png", "albedo.png"])?,
            normal: find(&["normal.png"])?,
            orm: find(&["orm.png"])?,
        };
        if set.base_color.is_none() && set.normal.is_none() && set.orm.is_none() {
            return Err(format!(
                "texture folder '{}' has no *basecolor.png, *normal.png or *orm.png",
                dir.display()
            ));
        }
        Ok(set)
    }

    /// Parses a `material=folder` command-line value.
    pub fn parse_spec(spec: &str) -> Result<Self, String> {
        let (material, dir) = spec
            .split_once('=')
            .ok_or_else(|| format!("expected <material>=<folder>, got '{spec}'"))?;
        Self::from_dir(material, Path::new(dir))
    }
}
