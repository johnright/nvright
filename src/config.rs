use anyhow::{Context, Result, bail};

use crate::renderer::raster::Antialias;

pub const KEYS: [(&str, &str); 8] = [
    ("key-paste", "<C-S-V>"),
    ("key-preview", "<C-S-M>"),
    ("key-new-window", "<C-S-N>"),
    ("key-zoom-in", "<C-+> <C-=>"),
    ("key-zoom-out", "<C-->"),
    ("key-zoom-reset", "<C-0>"),
    ("key-maximize", "<A-CR>"),
    ("key-fullscreen", "none"),
];

fn key_option(name: &str) -> Option<usize> {
    KEYS.iter().position(|(n, _)| *n == name)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CursorEffect {
    None,
    Ripple,
    Sparks,
}

#[derive(Debug, Clone)]
pub struct Config {
    pub log_filter: String,
    pub present_mode: Option<wgpu::PresentMode>,
    pub background: [u8; 3],
    pub font: Option<String>,
    pub font_size: Option<f32>,
    pub antialias: Antialias,
    pub font_weight: Option<u16>,
    pub font_features: String,
    pub hinting: bool,
    pub latency: bool,
    pub cursor_animation_ms: u64,
    pub cursor_trail: f32,
    pub cursor_effect: CursorEffect,
    pub scroll_animation_ms: u64,
    pub text_fade_ms: u64,
    pub float_animation_ms: u64,
    pub text_slide_ms: u64,
    pub multigrid: bool,
    pub floating_shadow: bool,
    pub ui_img: bool,
    pub icons: Option<String>,
    pub keys: [String; KEYS.len()],
    pub multicursor: bool,
    pub backdrop: f32,
    pub dim_inactive: f32,
    pub touchpad_speed: f32,
    pub opacity: f32,
    pub blur: bool,
    pub system_theme: bool,
    pub background_image: Option<String>,
    pub background_image_opacity: f32,
    pub hidden: bool,
    pub preview_width: f32,
    pub preview_font: Option<String>,
    pub preview_font_size: Option<f32>,
    pub nvim: NvimLaunch,
    pub file: Option<std::path::PathBuf>,
}

#[derive(Debug, Clone)]
pub struct NvimLaunch {
    pub nvim: String,
    pub wsl: String,
    pub distro: Option<String>,
    pub cwd: Option<String>,
    pub shell: Option<String>,
    pub no_wsl: bool,
    pub ssh: Option<String>,
    pub ssh_nvim: String,
    pub args: Vec<String>,
}

impl Default for NvimLaunch {
    fn default() -> Self {
        Self {
            nvim: "nvim".to_string(),
            wsl: "wsl.exe".to_string(),
            distro: None,
            cwd: None,
            shell: None,
            no_wsl: false,
            ssh: None,
            ssh_nvim: "nvim".to_string(),
            args: Vec::new(),
        }
    }
}

pub static IGNORED: std::sync::Mutex<Vec<String>> = std::sync::Mutex::new(Vec::new());

fn skip_unknown(key: &str, result: Result<()>) -> Result<()> {
    match result {
        Err(err) if err.to_string().starts_with("unknown ") => {
            log::warn!("config.toml: {key} is not an option of this version, ignored");
            IGNORED.lock().unwrap().push(key.to_string());
            Ok(())
        }
        other => other,
    }
}

impl Default for Config {
    fn default() -> Self {
        Self {
            log_filter: std::env::var("RUST_LOG")
                .unwrap_or_else(|_| "warn,nvright=info".to_string()),
            present_mode: None,
            background: [0x1e, 0x1e, 0x2e],
            font: None,
            font_size: None,
            antialias: Antialias::Subpixel,
            font_weight: None,
            font_features: String::new(),
            hinting: false,
            latency: false,
            cursor_animation_ms: 60,
            cursor_trail: 0.4,
            cursor_effect: CursorEffect::None,
            scroll_animation_ms: 120,
            text_fade_ms: 70,
            float_animation_ms: 100,
            text_slide_ms: 0,
            multigrid: true,
            floating_shadow: true,
            ui_img: true,
            icons: None,
            keys: KEYS.map(|(_, keys)| keys.to_string()),
            multicursor: true,
            backdrop: 0.3,
            dim_inactive: 0.0,
            touchpad_speed: 3.5,
            opacity: 1.0,
            blur: false,
            system_theme: false,
            background_image: None,
            background_image_opacity: 0.2,
            hidden: false,
            preview_width: 0.45,
            preview_font: None,
            preview_font_size: None,
            nvim: NvimLaunch::default(),
            file: None,
        }
    }
}

const USAGE: &str = "\
usage: nvright [options] [file...] [-- arguments for nvim]

  --log <filter>          log filter, e.g. \"info\" or \"warn,nvright=debug\"
  --present-mode <mode>   fifo | fifo-relaxed | mailbox | immediate (default: mailbox if available, else fifo)
  --bg <#rrggbb>          initial background color
  --font <family>         font (default: from 'guifont', then Cascadia Mono)
  --font-size <points>    font size (default: from 'guifont', then 12)
  --antialias <mode>      subpixel | grayscale (default: subpixel, if ClearType is on)
  --font-weight <weight>  text weight, 100-900 (default: from 'guifont' :wNNN, then 400)
  --hinting <mode>        none | full (default: none)
  --font-features <list>  OpenType features, e.g. \"ss01 cv05 -calt zero\"
  --latency               log the latency of every input (key → flush → frame)
  --cursor-animation <ms> cursor animation, 0 = off (default: 60)
  --cursor-trail <0-1>    cursor trail: how far the leading corners run ahead (default: 0.4)
  --cursor-effect <name>  none | ripple | sparks, where the cursor lands after a jump
                          (default: none)
  --scroll-animation <ms> scroll animation, 0 = off (default: 120)
  --text-fade <ms>        fade-in of newly typed characters, 0 = off (default: 70)
  --text-slide <ms>       slide of the text to the right when typing mid-line,
                          0 = off (default: 0)
  --float-animation <ms>  floats fade in and rise a few pixels, 0 = off (default: 100)
  --no-multigrid          everything on a single grid (no ext_multigrid)
  --no-floating-shadow    no shadow under floating windows
  --no-ui-img             leave vim.ui.img alone (Neovim 0.13+), images from it won't show
  --key-<action> <keys>   GUI shortcuts in Neovim notation, none = leave the key to
                          Neovim. Actions: paste, preview, new-window, zoom-in,
                          zoom-out, zoom-reset, maximize, fullscreen (off by
                          default, e.g. --key-fullscreen <F11>)
  --no-multicursor        leave Neovim 0.13 multicursors as highlighted cells
  --backdrop <0-1>        dimming behind a focused float, 0 = off (default: 0.3)
  --dim-inactive <0-1>    dimming of the splits without the cursor, 0 = off (default: 0)
  --touchpad-speed <n>    lines per cell height of finger travel, where the touchpad
                          scrolls in pixels (Linux) (default: 3.5)
  --opacity <0.1-1>       opacity of the default background, text stays opaque (default: 1)
  --blur                  blur what's behind the window (Windows 11 acrylic, needs opacity < 1)
  --system-theme          set 'background' from the Windows light/dark mode, and follow it
  --background-image <path>  image under the text, scaled to cover the window
  --background-image-opacity <0-1>  how much of it shows through the background (default: 0.2)
  --hidden                for automated tests: never shown or focused, no window.toml,
                          a posted WM_APP+0x52 (wParam = n) saves %TEMP%\\re_snap_<pid>_<n>.png
  --preview-width <0.2-0.8>  width of the markdown preview panel (default: 0.45)
  --preview-font <family>    font of the preview (default: Segoe UI)
  --preview-font-size <points> text size of the preview (default: the editor's)

  --nvim <path>           nvim executable (default: nvim)
  --wsl <path>            WSL executable (default: wsl.exe)
  --distro <name>         WSL distro (default: from the current directory)
  --cwd <path>            working directory (default: from the current directory)
  --shell <path>          start nvim through this login shell (e.g. /bin/zsh)
  --ssh <host>            run nvim on another machine through ssh: user@host or a
                          Host from ~/.ssh/config, ssh options can go before it
                          (\"-p 2222 me@box\")
  --ssh-nvim <path>       nvim executable on the ssh host (default: nvim)
  --icons <theme>         file icons drawn as images: symbols, or the folder of a
                          VS Code icon theme (mini.icons or nvim-web-devicons)
  --no-wsl                start nvim directly, without wsl.exe (the default when
                          WSL has no distro or --nvim is a Windows path)
  --config <path>         configuration file (default: see below)
  -h, --help              show this message

The same options (without --) can go in config.toml, in
%APPDATA%\\nvright\\ on Windows or ~/.config/nvright/ on Linux;
the command line wins. E.g.:  font = \"FiraCode Nerd Font\"
font-weight = 500,  latency = true,  args = [\"-u\", \"~/alt.lua\"].

useful environment variables: WGPU_BACKEND=dx12|vulkan|gl";

impl Config {
    pub fn load(args: impl IntoIterator<Item = String>) -> Result<Self> {
        let args: Vec<String> = args.into_iter().collect();
        let mut config = Self::default();
        let explicit = args
            .iter()
            .position(|a| a == "--config")
            .map(|i| {
                args.get(i + 1)
                    .cloned()
                    .context("--config requires a value")
            })
            .transpose()?
            .map(std::path::PathBuf::from);
        let path = explicit
            .clone()
            .or_else(|| config_dir().map(|d| d.join("config.toml")));
        config.file = path.clone();
        if let Some(path) = path {
            match std::fs::read_to_string(&path) {
                Ok(text) => config
                    .apply_file(&text)
                    .with_context(|| format!("error in {}", path.display()))?,
                Err(err) if explicit.is_none() && err.kind() == std::io::ErrorKind::NotFound => {}
                Err(err) => {
                    return Err(err).with_context(|| format!("reading {}", path.display()));
                }
            }
        }
        config.apply_args(args)?;
        if config.nvim.ssh.is_some() {
            return Ok(config);
        }
        if cfg!(windows) {
            config.nvim.no_wsl = config
                .nvim
                .native(|| !crate::distros::installed().is_empty());
        }
        if cfg!(windows) && !config.nvim.no_wsl {
            config.nvim.infer_wsl_location();
        } else if cfg!(windows) && config.nvim.shell.as_deref().is_some_and(|s| s.starts_with('/')) {
            config.nvim.shell = None;
        }
        Ok(config)
    }

    fn apply_file(&mut self, text: &str) -> Result<()> {
        let table: toml::Table = text.parse()?;
        for (key, value) in table {
            match (key.as_str(), value) {
                ("args", toml::Value::Array(items)) => {
                    for item in items {
                        let toml::Value::String(arg) = item else {
                            bail!("args: expected a list of strings");
                        };
                        self.nvim.args.push(arg);
                    }
                }
                (_, toml::Value::Boolean(on)) => skip_unknown(&key, self.set_flag(&key, on))?,
                (_, toml::Value::String(s)) => skip_unknown(&key, self.set(&key, &s))?,
                (_, toml::Value::Integer(n)) => skip_unknown(&key, self.set(&key, &n.to_string()))?,
                (_, toml::Value::Float(n)) => skip_unknown(&key, self.set(&key, &n.to_string()))?,
                (_, other) => bail!("{key}: unsupported value ({})", other.type_str()),
            }
        }
        Ok(())
    }

    fn apply_args(&mut self, args: Vec<String>) -> Result<()> {
        let mut args = args.into_iter();
        while let Some(arg) = args.next() {
            match arg.as_str() {
                "-h" | "--help" => {
                    println!("{USAGE}");
                    std::process::exit(0);
                }
                "--" => {
                    self.nvim.args.extend(args.by_ref());
                    break;
                }
                "--config" => {
                    args.next();
                }
                "--latency" | "--no-wsl" | "--blur" | "--hidden" | "--system-theme" => {
                    self.set_flag(&arg[2..], true)?
                }
                "--no-multigrid" => self.multigrid = false,
                "--no-floating-shadow" => self.floating_shadow = false,
                "--no-ui-img" => self.ui_img = false,
                "--no-multicursor" => self.multicursor = false,
                flag if flag.starts_with("--") => {
                    let value = args
                        .next()
                        .with_context(|| format!("{flag} requires a value"))?;
                    self.set(&flag[2..], &value)
                        .map_err(|e| anyhow::anyhow!("{e}\n\n{USAGE}"))?;
                }
                other if other.starts_with('-') => {
                    bail!("unknown argument: {other}\n\n{USAGE}")
                }
                _ => self.nvim.args.push(arg),
            }
        }
        Ok(())
    }

    fn set_flag(&mut self, key: &str, on: bool) -> Result<()> {
        match key {
            "latency" => self.latency = on,
            "no-wsl" => self.nvim.no_wsl = on,
            "multigrid" => self.multigrid = on,
            "floating-shadow" => self.floating_shadow = on,
            "ui-img" => self.ui_img = on,
            "multicursor" => self.multicursor = on,
            "blur" => self.blur = on,
            "system-theme" => self.system_theme = on,
            "hidden" => self.hidden = on,
            _ => bail!("unknown or non-boolean option: {key}"),
        }
        Ok(())
    }

    pub fn set_value(&mut self, key: &str, value: &str) -> Result<()> {
        let flag = crate::settings::find(key).is_some_and(|o| o.kind == crate::settings::Kind::Bool);
        if !flag {
            return self.set(key, value);
        }
        let on = match value {
            "true" | "on" | "yes" | "1" => true,
            "false" | "off" | "no" | "0" => false,
            _ => bail!("{key}: expected true or false, not {value}"),
        };
        self.set_flag(key, on)
    }

    pub fn shortcut(&self, pressed: &str) -> Option<&'static str> {
        let i = self.keys.iter().position(|keys| {
            keys.split_whitespace()
                .any(|k| k.eq_ignore_ascii_case(pressed))
        })?;
        Some(&KEYS[i].0["key-".len()..])
    }

    pub fn get(&self, key: &str) -> Option<String> {
        if let Some(i) = key_option(key) {
            return Some(self.keys[i].clone());
        }
        let opt = |v: &Option<String>| v.clone().unwrap_or_default();
        let num = |v: Option<f32>| v.map(|n| n.to_string()).unwrap_or_default();
        Some(match key {
            "font" => opt(&self.font),
            "font-size" => num(self.font_size),
            "font-weight" => self.font_weight.map(|w| w.to_string()).unwrap_or_default(),
            "font-features" => self.font_features.clone(),
            "hinting" => if self.hinting { "full" } else { "none" }.into(),
            "antialias" => match self.antialias {
                Antialias::Subpixel => "subpixel".into(),
                Antialias::Grayscale => "grayscale".into(),
            },
            "present-mode" => match self.present_mode {
                None => String::new(),
                Some(wgpu::PresentMode::Fifo) => "fifo".into(),
                Some(wgpu::PresentMode::FifoRelaxed) => "fifo-relaxed".into(),
                Some(wgpu::PresentMode::Mailbox) => "mailbox".into(),
                Some(wgpu::PresentMode::Immediate) => "immediate".into(),
                Some(other) => format!("{other:?}"),
            },
            "cursor-animation" => self.cursor_animation_ms.to_string(),
            "cursor-trail" => self.cursor_trail.to_string(),
            "cursor-effect" => match self.cursor_effect {
                CursorEffect::None => "none".into(),
                CursorEffect::Ripple => "ripple".into(),
                CursorEffect::Sparks => "sparks".into(),
            },
            "scroll-animation" => self.scroll_animation_ms.to_string(),
            "text-fade" => self.text_fade_ms.to_string(),
            "text-slide" => self.text_slide_ms.to_string(),
            "float-animation" => self.float_animation_ms.to_string(),
            "floating-shadow" => self.floating_shadow.to_string(),
            "backdrop" => self.backdrop.to_string(),
            "dim-inactive" => self.dim_inactive.to_string(),
            "touchpad-speed" => self.touchpad_speed.to_string(),
            "opacity" => self.opacity.to_string(),
            "blur" => self.blur.to_string(),
            "system-theme" => self.system_theme.to_string(),
            "background-image" => opt(&self.background_image),
            "background-image-opacity" => self.background_image_opacity.to_string(),
            "multigrid" => self.multigrid.to_string(),
            "ui-img" => self.ui_img.to_string(),
            "multicursor" => self.multicursor.to_string(),
            "preview-width" => self.preview_width.to_string(),
            "preview-font" => opt(&self.preview_font),
            "preview-font-size" => num(self.preview_font_size),
            "shell" => opt(&self.nvim.shell),
            "icons" => opt(&self.icons),
            "nvim" => self.nvim.nvim.clone(),
            "ssh-nvim" => self.nvim.ssh_nvim.clone(),
            "ssh" => opt(&self.nvim.ssh),
            _ => return None,
        })
    }

    pub fn reset(&mut self, key: &str) {
        let d = Self::default();
        if let Some(i) = key_option(key) {
            self.keys[i] = KEYS[i].1.to_string();
            return;
        }
        match key {
            "font" => self.font = d.font,
            "font-size" => self.font_size = d.font_size,
            "font-weight" => self.font_weight = d.font_weight,
            "font-features" => self.font_features = d.font_features,
            "hinting" => self.hinting = d.hinting,
            "antialias" => self.antialias = d.antialias,
            "present-mode" => self.present_mode = d.present_mode,
            "cursor-animation" => self.cursor_animation_ms = d.cursor_animation_ms,
            "cursor-trail" => self.cursor_trail = d.cursor_trail,
            "cursor-effect" => self.cursor_effect = d.cursor_effect,
            "scroll-animation" => self.scroll_animation_ms = d.scroll_animation_ms,
            "text-fade" => self.text_fade_ms = d.text_fade_ms,
            "text-slide" => self.text_slide_ms = d.text_slide_ms,
            "float-animation" => self.float_animation_ms = d.float_animation_ms,
            "floating-shadow" => self.floating_shadow = d.floating_shadow,
            "backdrop" => self.backdrop = d.backdrop,
            "dim-inactive" => self.dim_inactive = d.dim_inactive,
            "touchpad-speed" => self.touchpad_speed = d.touchpad_speed,
            "opacity" => self.opacity = d.opacity,
            "blur" => self.blur = d.blur,
            "system-theme" => self.system_theme = d.system_theme,
            "background-image" => self.background_image = d.background_image,
            "background-image-opacity" => {
                self.background_image_opacity = d.background_image_opacity
            }
            "multigrid" => self.multigrid = d.multigrid,
            "ui-img" => self.ui_img = d.ui_img,
            "multicursor" => self.multicursor = d.multicursor,
            "preview-width" => self.preview_width = d.preview_width,
            "preview-font" => self.preview_font = d.preview_font,
            "preview-font-size" => self.preview_font_size = d.preview_font_size,
            "shell" => self.nvim.shell = d.nvim.shell,
            "icons" => self.icons = d.icons,
            "nvim" => self.nvim.nvim = d.nvim.nvim,
            "ssh-nvim" => self.nvim.ssh_nvim = d.nvim.ssh_nvim,
            "ssh" => self.nvim.ssh = d.nvim.ssh,
            _ => {}
        }
    }

    fn set(&mut self, key: &str, value: &str) -> Result<()> {
        if let Some(i) = key_option(key) {
            self.keys[i] = value.to_string();
            return Ok(());
        }
        match key {
            "log" => self.log_filter = value.to_string(),
            "present-mode" => self.present_mode = Some(parse_present_mode(value)?),
            "bg" => self.background = parse_rgb(value)?,
            "font" => self.font = Some(value.to_string()),
            "font-size" => {
                self.font_size = Some(
                    value
                        .parse()
                        .ok()
                        .filter(|s: &f32| *s > 0.0)
                        .with_context(|| format!("invalid size: {value}"))?,
                )
            }
            "cursor-effect" => {
                self.cursor_effect = match value {
                    "none" => CursorEffect::None,
                    "ripple" => CursorEffect::Ripple,
                    "sparks" => CursorEffect::Sparks,
                    other => bail!("invalid cursor-effect: {other}"),
                }
            }
            "antialias" => {
                self.antialias = match value {
                    "subpixel" => Antialias::Subpixel,
                    "grayscale" => Antialias::Grayscale,
                    other => bail!("invalid antialias: {other}"),
                }
            }
            "font-weight" => self.font_weight = Some(parse_weight(value)?),
            "font-features" => {
                crate::renderer::font::parse_features(value).map_err(anyhow::Error::msg)?;
                self.font_features = value.trim().to_string();
            }
            "hinting" => {
                self.hinting = match value {
                    "full" => true,
                    "none" => false,
                    other => bail!("invalid hinting: {other}"),
                }
            }
            "cursor-animation" => self.cursor_animation_ms = parse_ms(value)?,
            "cursor-trail" => {
                self.cursor_trail = value
                    .parse()
                    .ok()
                    .filter(|t: &f32| (0.0..=1.0).contains(t))
                    .with_context(|| format!("invalid trail: {value} (0-1)"))?;
            }
            "scroll-animation" => self.scroll_animation_ms = parse_ms(value)?,
            "text-fade" => self.text_fade_ms = parse_ms(value)?,
            "float-animation" => self.float_animation_ms = parse_ms(value)?,
            "text-slide" => self.text_slide_ms = parse_ms(value)?,
            "touchpad-speed" => {
                self.touchpad_speed = value
                    .parse()
                    .ok()
                    .filter(|s: &f32| (0.1..=20.0).contains(s))
                    .with_context(|| format!("invalid touchpad speed: {value} (0.1-20)"))?;
            }
            "backdrop" => {
                self.backdrop = value
                    .parse()
                    .ok()
                    .filter(|b: &f32| (0.0..=1.0).contains(b))
                    .with_context(|| format!("invalid backdrop: {value} (0-1)"))?;
            }
            "dim-inactive" => {
                self.dim_inactive = value
                    .parse()
                    .ok()
                    .filter(|b: &f32| (0.0..=1.0).contains(b))
                    .with_context(|| format!("invalid dim-inactive: {value} (0-1)"))?;
            }
            "opacity" => {
                self.opacity = value
                    .parse()
                    .ok()
                    .filter(|o: &f32| (0.1..=1.0).contains(o))
                    .with_context(|| format!("invalid opacity: {value} (0.1-1)"))?;
            }
            "background-image" => self.background_image = Some(value.to_string()),
            "background-image-opacity" => {
                self.background_image_opacity = value
                    .parse()
                    .ok()
                    .filter(|o: &f32| (0.0..=1.0).contains(o))
                    .with_context(|| format!("invalid opacity: {value} (0-1)"))?;
            }
            "preview-width" => {
                self.preview_width = value
                    .parse()
                    .ok()
                    .filter(|w: &f32| (0.2..=0.8).contains(w))
                    .with_context(|| format!("invalid width: {value} (0.2-0.8)"))?;
            }
            "preview-font" => self.preview_font = Some(value.to_string()),
            "preview-font-size" => {
                self.preview_font_size = Some(
                    value
                        .parse()
                        .ok()
                        .filter(|s: &f32| *s > 0.0)
                        .with_context(|| format!("invalid size: {value}"))?,
                )
            }
            "icons" => self.icons = Some(value.trim().to_string()).filter(|v| !v.is_empty()),
            "nvim" => self.nvim.nvim = value.to_string(),
            "wsl" => self.nvim.wsl = value.to_string(),
            "distro" => self.nvim.distro = Some(value.to_string()),
            "cwd" => self.nvim.cwd = Some(value.to_string()),
            "shell" => self.nvim.shell = Some(value.to_string()),
            "ssh-nvim" => self.nvim.ssh_nvim = value.to_string(),
            "ssh" => self.nvim.ssh = Some(value.trim().to_string()).filter(|h| !h.is_empty()),
            _ => bail!("unknown option: {key}"),
        }
        Ok(())
    }
}

pub fn config_dir() -> Option<std::path::PathBuf> {
    let base = if cfg!(windows) {
        std::env::var_os("APPDATA").map(std::path::PathBuf::from)
    } else {
        std::env::var_os("XDG_CONFIG_HOME")
            .map(std::path::PathBuf::from)
            .or_else(|| {
                std::env::var_os("HOME").map(|h| std::path::PathBuf::from(h).join(".config"))
            })
    };
    let base = base?;
    let dir = base.join("nvright");
    let old = base.join("right_editor");
    if !dir.exists() && old.is_dir() {
        let _ = std::fs::rename(&old, &dir);
    }
    Some(dir)
}

pub fn parse_weight(value: &str) -> Result<u16> {
    value
        .parse()
        .ok()
        .filter(|w| (100..=900).contains(w))
        .with_context(|| format!("invalid weight: {value} (100-900)"))
}

fn windows_exe(path: &str) -> bool {
    let drive = matches!(path.as_bytes(), [d, b':', b'\\' | b'/', ..] if d.is_ascii_alphabetic());
    drive || path.to_ascii_lowercase().ends_with(".exe")
}

impl NvimLaunch {
    fn native(&self, has_distros: impl FnOnce() -> bool) -> bool {
        if self.no_wsl {
            return true;
        }
        if self.distro.is_some() {
            return false;
        }
        windows_exe(&self.nvim) || !has_distros()
    }

    fn infer_wsl_location(&mut self) {
        let Ok(dir) = std::env::current_dir() else {
            return;
        };
        let Some((distro, linux_dir)) = crate::nvim::launch::parse_wsl_unc(&dir.to_string_lossy())
        else {
            return;
        };
        if self
            .distro
            .as_ref()
            .is_some_and(|d| !d.eq_ignore_ascii_case(&distro))
        {
            return;
        }
        self.distro.get_or_insert(distro);
        self.cwd.get_or_insert(linux_dir);
    }
}

fn parse_ms(s: &str) -> Result<u64> {
    s.parse()
        .ok()
        .filter(|ms| *ms <= 2000)
        .with_context(|| format!("invalid duration: {s} (milliseconds, 0-2000)"))
}

fn parse_present_mode(s: &str) -> Result<wgpu::PresentMode> {
    Ok(match s {
        "fifo" => wgpu::PresentMode::Fifo,
        "fifo-relaxed" => wgpu::PresentMode::FifoRelaxed,
        "mailbox" => wgpu::PresentMode::Mailbox,
        "immediate" => wgpu::PresentMode::Immediate,
        _ => bail!("invalid present mode: {s}"),
    })
}

fn parse_rgb(s: &str) -> Result<[u8; 3]> {
    let hex = s.strip_prefix('#').unwrap_or(s);
    if hex.len() != 6 {
        bail!("invalid color: {s} (expected #rrggbb)");
    }
    let v = u32::from_str_radix(hex, 16).with_context(|| format!("invalid color: {s}"))?;
    Ok([(v >> 16) as u8, (v >> 8) as u8, v as u8])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn file_then_command_line() {
        let mut c = Config::default();
        c.apply_file(
            "font = \"FiraCode Nerd Font\"\nfont-weight = 500\nlatency = true\ncursor-trail = 0.6\nargs = [\"-u\", \"x.lua\"]\n",
        )
        .unwrap();
        assert_eq!(c.font.as_deref(), Some("FiraCode Nerd Font"));
        assert_eq!(
            (c.font_weight, c.latency, c.cursor_trail),
            (Some(500), true, 0.6)
        );
        c.apply_args(vec!["--font-weight".into(), "600".into(), "file.rs".into()])
            .unwrap();
        assert_eq!(c.font_weight, Some(600));
        assert_eq!(c.nvim.args, ["-u", "x.lua", "file.rs"]);
        assert!(c.apply_file("pippo = 1").is_ok());
        assert!(c.apply_file("font-weight = 50").is_err());
    }

    #[test]
    fn native_when_wsl_is_not_an_option() {
        let mut launch = NvimLaunch::default();
        assert!(!launch.native(|| true));
        assert!(launch.native(|| false));
        launch.nvim = r"C:\Program Files\Neovim\bin\nvim.exe".into();
        assert!(launch.native(|| true));
        launch.distro = Some("arch".into());
        assert!(!launch.native(|| true));
        launch.distro = None;
        launch.nvim = "/usr/bin/nvim".into();
        assert!(!launch.native(|| true));
        launch.no_wsl = true;
        assert!(launch.native(|| true));
    }

    #[test]
    fn parses_colors() {
        assert_eq!(parse_rgb("#1e1e2e").unwrap(), [0x1e, 0x1e, 0x2e]);
        assert_eq!(parse_rgb("ff0080").unwrap(), [0xff, 0x00, 0x80]);
        assert!(parse_rgb("#fff").is_err());
    }

    #[test]
    fn shortcuts_can_be_moved_or_dropped() {
        let mut c = Config::default();
        assert_eq!(c.shortcut("<C-S-V>"), Some("paste"));
        assert_eq!(c.shortcut("<C-=>"), Some("zoom-in"));
        assert_eq!(c.shortcut("<c-+>"), Some("zoom-in"));
        assert_eq!(c.shortcut("<C-x>"), None);
        c.set_value("key-maximize", "<F12>").unwrap();
        c.set_value("key-zoom-reset", "none").unwrap();
        assert_eq!(c.shortcut("<F12>"), Some("maximize"));
        assert_eq!(c.shortcut("<A-CR>"), None);
        assert_eq!(c.shortcut("<C-0>"), None);
        c.reset("key-maximize");
        assert_eq!(c.shortcut("<A-CR>"), Some("maximize"));
        assert_eq!(c.shortcut("<F11>"), None);
        c.set_value("key-fullscreen", "<F11>").unwrap();
        assert_eq!(c.shortcut("<f11>"), Some("fullscreen"));
    }

    #[test]
    fn options_from_a_newer_version_are_skipped() {
        let mut c = Config::default();
        c.apply_file("cursor-sparkle = 'lots'\nnew-switch = true\ntext-fade = 5").unwrap();
        assert_eq!(c.get("text-fade").unwrap(), "5");
        assert!(c.apply_file("text-fade = 'soon'").is_err());
    }

    #[test]
    fn every_switch_can_be_set() {
        for o in crate::settings::OPTIONS {
            if o.kind != crate::settings::Kind::Bool {
                continue;
            }
            let mut c = Config::default();
            let was = c.get(o.name).unwrap();
            let flipped = if was == "true" { "false" } else { "true" };
            c.set_value(o.name, flipped).unwrap();
            assert_eq!(c.get(o.name).unwrap(), flipped, "{}", o.name);
        }
    }
}
