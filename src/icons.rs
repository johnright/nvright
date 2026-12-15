use std::collections::HashMap;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use anyhow::{Result, bail};
use resvg::{tiny_skia, usvg};
use serde_json::Value;

const BASE: u32 = 0x10_A000;
const MAX_ICONS: usize = 0x2000;
const SYMBOLS: &[u8] = include_bytes!("../assets/symbols.pack");
const HOOK: &str = include_str!("icons.lua");

enum Source {
    Packed(&'static [u8]),
    File(PathBuf),
}

struct Theme {
    icons: Vec<Source>,
    lua: String,
}

static THEME: OnceLock<Theme> = OnceLock::new();
static FAILED: OnceLock<String> = OnceLock::new();
static REMOTE: OnceLock<String> = OnceLock::new();

pub fn load(name: &str) {
    if name.starts_with(['/', '~']) {
        let _ = REMOTE.set(name.to_string());
    } else {
        open(name);
    }
}

pub fn remote() -> Option<&'static str> {
    if THEME.get().is_some() || FAILED.get().is_some() {
        return None;
    }
    REMOTE.get().map(String::as_str)
}

pub fn open(name: &str) {
    let theme = if name.eq_ignore_ascii_case("symbols") {
        builtin()
    } else {
        from_folder(Path::new(name))
    };
    match theme {
        Ok(theme) => {
            log::info!("icons: {name}, {} icons", theme.icons.len());
            let _ = THEME.set(theme);
        }
        Err(err) => {
            log::warn!("icons: {err:#}");
            let _ = FAILED.set(format!("nvright: icons: {err:#}"));
        }
    }
}

pub fn failure() -> Option<&'static str> {
    FAILED.get().map(String::as_str)
}

pub fn lua() -> Option<&'static str> {
    THEME.get().map(|t| t.lua.as_str())
}

pub fn index(c: u32) -> Option<u16> {
    let i = c.checked_sub(BASE)? as usize;
    (i < THEME.get()?.icons.len()).then_some(i as u16)
}

fn inflate(data: &[u8]) -> Result<Vec<u8>> {
    let mut out = Vec::new();
    flate2::read::ZlibDecoder::new(data).read_to_end(&mut out)?;
    Ok(out)
}

fn builtin() -> Result<Theme> {
    let (len, rest) = SYMBOLS.split_at(4);
    let (index, mut rest) = rest.split_at(u32::from_le_bytes(len.try_into()?) as usize);
    let json: Value = serde_json::from_slice(&inflate(index)?)?;
    let mut packed = HashMap::new();
    while !rest.is_empty() {
        let n = u16::from_le_bytes(rest[..2].try_into()?) as usize;
        let name = std::str::from_utf8(&rest[2..2 + n])?;
        let len = u32::from_le_bytes(rest[2 + n..6 + n].try_into()?) as usize;
        packed.insert(name, &rest[6 + n..6 + n + len]);
        rest = &rest[6 + n + len..];
    }
    Ok(build(&json, |path| {
        packed.get(path).map(|data| Source::Packed(data))
    }))
}

fn from_folder(path: &Path) -> Result<Theme> {
    let mut candidates = Vec::new();
    if path.is_file() {
        candidates.push(path.to_path_buf());
    } else {
        let mut dirs = vec![path.to_path_buf()];
        let manifest = std::fs::read(path.join("package.json"))
            .ok()
            .and_then(|b| serde_json::from_slice::<Value>(&b).ok());
        if let Some(rel) = manifest
            .as_ref()
            .and_then(|m| m["contributes"]["iconThemes"][0]["path"].as_str())
        {
            let file = path.join(rel);
            dirs.extend(file.parent().map(Path::to_path_buf));
            candidates.push(file);
        }
        for dir in dirs {
            let Ok(entries) = std::fs::read_dir(&dir) else {
                continue;
            };
            let mut files: Vec<_> = entries
                .flatten()
                .map(|e| e.path())
                .filter(|p| p.extension().is_some_and(|e| e == "json"))
                .collect();
            files.sort();
            candidates.extend(files);
        }
    }
    for file in candidates {
        let Ok(bytes) = std::fs::read(&file) else {
            continue;
        };
        let Ok(json) = serde_json::from_slice::<Value>(&bytes) else {
            continue;
        };
        if !json["iconDefinitions"].is_object() {
            continue;
        }
        let dir = file.parent().unwrap_or(Path::new(".")).to_path_buf();
        let theme = build(&json, |rel| {
            let svg = dir.join(rel);
            let is_svg = svg
                .extension()
                .is_some_and(|e| e.eq_ignore_ascii_case("svg"));
            (is_svg && svg.is_file()).then_some(Source::File(svg))
        });
        if theme.icons.is_empty() {
            bail!("{}: no SVG icons in this theme", file.display());
        }
        return Ok(theme);
    }
    bail!("{}: no VS Code icon theme found", path.display())
}

fn plain(key: &str) -> bool {
    key.bytes()
        .all(|b| (b' '..=b'~').contains(&b) && b != b'"' && b != b'\\')
}

fn build(json: &Value, resolve: impl Fn(&str) -> Option<Source>) -> Theme {
    let mut icons = Vec::new();
    let mut ids = HashMap::new();
    if let Some(defs) = json["iconDefinitions"].as_object() {
        let mut names: Vec<_> = defs.keys().collect();
        names.sort();
        for name in names {
            if icons.len() == MAX_ICONS {
                break;
            }
            let Some(source) = defs[name]["iconPath"].as_str().and_then(&resolve) else {
                continue;
            };
            ids.insert(name.as_str(), icons.len());
            icons.push(source);
        }
    }
    let id = |v: &Value| v.as_str().and_then(|name| ids.get(name)).copied();

    let mut lua = String::from("local T = {");
    for (field, key) in [
        ("ext", "fileExtensions"),
        ("file", "fileNames"),
        ("dir", "folderNames"),
        ("ft", "languageIds"),
    ] {
        lua.push_str(field);
        lua.push_str("={");
        let mut entries: Vec<_> = json[key]
            .as_object()
            .into_iter()
            .flatten()
            .filter(|(k, _)| plain(k))
            .filter_map(|(k, v)| Some((k.to_ascii_lowercase(), id(v)?)))
            .collect();
        entries.sort();
        entries.dedup_by(|a, b| a.0 == b.0);
        for (k, i) in entries {
            lua.push_str(&format!("[\"{k}\"]={i},"));
        }
        lua.push_str("},");
    }
    for (field, key) in [("default_file", "file"), ("default_dir", "folder")] {
        if let Some(i) = id(&json[key]) {
            lua.push_str(&format!("{field}={i},"));
        }
    }
    lua.push_str("}\n");
    lua.push_str(HOOK);
    Theme { icons, lua }
}

pub fn rasterize(icon: u16, px: u32) -> Option<Vec<u8>> {
    let svg = match THEME.get()?.icons.get(icon as usize)? {
        Source::Packed(data) => inflate(data).ok()?,
        Source::File(path) => std::fs::read(path).ok()?,
    };
    render(&svg, px)
}

fn render(svg: &[u8], px: u32) -> Option<Vec<u8>> {
    let tree = usvg::Tree::from_data(svg, &usvg::Options::default()).ok()?;
    let size = tree.size();
    let k = px as f32 / size.width().max(size.height());
    let mut pixmap = tiny_skia::Pixmap::new(px, px)?;
    resvg::render(
        &tree,
        tiny_skia::Transform::from_translate(
            (px as f32 - size.width() * k) / 2.0,
            (px as f32 - size.height() * k) / 2.0,
        )
        .pre_scale(k, k),
        &mut pixmap.as_mut(),
    );
    Some(
        pixmap
            .pixels()
            .iter()
            .flat_map(|p| {
                let c = p.demultiply();
                [c.red(), c.green(), c.blue(), c.alpha()]
            })
            .collect(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builtin_theme() {
        let theme = builtin().unwrap();
        assert!(theme.icons.len() > 300);
        assert!(theme.lua.contains("[\"ts\"]="));
        assert!(theme.lua.contains("default_dir="));
        for source in &theme.icons {
            let Source::Packed(data) = source else {
                panic!()
            };
            let rgba = render(&inflate(data).unwrap(), 20).unwrap();
            assert!(rgba.chunks(4).any(|p| p[3] > 0));
        }
    }

    #[test]
    fn theme_from_folder() {
        let dir = std::env::temp_dir().join(format!("nvright-icons-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("theme/svg")).unwrap();
        std::fs::write(
            dir.join("package.json"),
            r#"{"contributes":{"iconThemes":[{"path":"./theme/gone.json"}]}}"#,
        )
        .unwrap();
        std::fs::write(
            dir.join("theme/icons.json"),
            r#"{"iconDefinitions":{"b":{"iconPath":"./svg/b.svg"},"a":{"fontCharacter":"x"},"c":{"iconPath":"./svg/missing.svg"}},
                "fileExtensions":{"RS":"b","x\"y":"b","md":"a"},"folderNames":{"src":"b"},"file":"b"}"#,
        )
        .unwrap();
        std::fs::write(
            dir.join("theme/svg/b.svg"),
            "<svg xmlns='http://www.w3.org/2000/svg' width='24' height='12'><rect width='24' height='12' fill='red'/></svg>",
        )
        .unwrap();
        let theme = from_folder(&dir);
        std::fs::remove_dir_all(&dir).unwrap();
        let theme = theme.unwrap();
        assert_eq!(theme.icons.len(), 1);
        assert!(theme.lua.starts_with(
            "local T = {ext={[\"rs\"]=0,},file={},dir={[\"src\"]=0,},ft={},default_file=0,}\n"
        ));
        assert!(from_folder(Path::new("/nonexistent/theme")).is_err());
    }
}
