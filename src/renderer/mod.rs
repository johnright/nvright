mod animation;
mod atlas;
mod boxdraw;
mod cells;
pub mod font;
mod gpu;
mod image_pipeline;
mod pipeline;
pub mod raster;

use std::collections::HashMap;
use std::sync::Arc;
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use anyhow::Result;
use cosmic_text::FontSystem;
use winit::window::Window;

use crate::config::{Config, CursorEffect};
use crate::editor::{CellText, EditorState, GridChange, Layer, MAIN_GRID};
use crate::kitty::{FitKey, Fitted};
use crate::latency::FrameTimings;
use crate::nvim::redraw::CursorShape;
use crate::nvim::redraw::GridId;
use crate::preview::Preview;
use animation::{CursorAnimation, Region, Scrolling};
use atlas::{Atlas, AtlasFull};
use cells::{RowBuilder, RowContext, RowInstances};
use font::{FontRequest, Fonts};
use gpu::{Frame, Gpu};
use image_pipeline::{ImagePipeline, ImageQuad, ImageTexture};
use pipeline::{
    CellPipeline, CursorPipeline, Instance, KIND_RING, KIND_ROUNDED, KIND_SHADOW, KIND_SOLID, Segment,
    pack_rgb,
    pack_rgba,
};

type Placed = (GridId, i64, i64);
use raster::Rasterizer;

pub struct Renderer {
    gpu: Gpu,
    fonts: Fonts,
    font_request: FontRequest,
    scale: f64,
    raster: Rasterizer,
    atlas: Atlas,
    pipeline: CellPipeline,
    builder: RowBuilder,
    rows: HashMap<u64, (u64, Arc<RowInstances>)>,
    kitty_images: HashMap<FitKey, Option<Arc<Fitted>>>,
    no_images: HashMap<FitKey, Option<Arc<Fitted>>>,
    images_off: Option<Instant>,
    blank: Arc<RowInstances>,
    frame: u64,
    instances: Vec<Instance>,
    segments: Vec<Segment>,
    background: u32,
    opacity: f32,
    snapshot: Option<std::path::PathBuf>,
    shot: Option<[u32; 4]>,
    shot_image: Option<image::RgbImage>,
    plain: bool,
    bars: HashMap<GridId, crate::scrollbar::Bar>,
    bar_hover: Option<(GridId, bool)>,
    record: Option<crate::snapshot::Recorder>,
    cursor: CursorAnimation,
    cursor_duration: Duration,
    cursor_trail: f32,
    cursor_in_terminal: bool,
    cursor_pipeline: CursorPipeline,
    cursor_quad: Option<([[f32; 2]; 4], u32)>,
    cursor_text: std::ops::Range<u32>,
    ui_images: Vec<Instance>,
    mcursors: Vec<Instance>,
    cursor_effect: CursorEffect,
    landed: Option<[f32; 2]>,
    effects: Vec<Effect>,
    fx: Vec<Instance>,
    ui_range: std::ops::Range<u32>,
    scrolling: HashMap<GridId, Scrolling>,
    scroll_duration: Duration,
    animating: bool,
    floating_shadow: bool,
    backdrop: f32,
    backdrop_since: Option<Instant>,
    dim_inactive: f32,
    active_window: GridId,
    dims: HashMap<GridId, Dim>,
    last_present: Option<Instant>,
    text_fade: Duration,
    float_animation: Duration,
    float_since: HashMap<GridId, Instant>,
    float_group: Option<Instant>,
    floats_moving: bool,
    fades: Vec<TextFade>,
    text_slide: Duration,
    slides: Vec<TextSlide>,
    panel_fraction: f32,
    atlas_epoch: u64,
    preview: PreviewPaint,
    images: ImagePipeline,
    wallpaper: Option<Wallpaper>,
    wallpaper_opacity: f32,
}

struct Wallpaper {
    texture: ImageTexture,
    size: (u32, u32),
    since: Instant,
    quad: Option<u32>,
}

const WALLPAPER_FADE: Duration = Duration::from_millis(250);
const IMAGES_RETRY: Duration = Duration::from_secs(1);

#[derive(Default)]
struct PreviewPaint {
    key: Option<(usize, i64, [u32; 4], u64)>,
    scroll: f32,
    tick: Option<Instant>,
    animating: bool,
    rects: Vec<Instance>,
    glyphs: Vec<Instance>,
    quads: Vec<(String, ImageQuad)>,
    textures: HashMap<String, (ImageTexture, Instant)>,
    epoch: u64,
    uploaded: Vec<String>,
    wanted: Vec<String>,
    rect_range: std::ops::Range<u32>,
    glyph_range: std::ops::Range<u32>,
    panel: Option<[u32; 4]>,
}

#[derive(Debug, Clone, Copy)]
struct TextSlide {
    row_id: u64,
    start: usize,
    end: usize,
    from: f32,
    since: Instant,
}

#[derive(Debug, Clone, Copy)]
struct TextFade {
    row_id: u64,
    start: usize,
    end: usize,
    since: Instant,
}

impl Renderer {
    pub fn new(
        window: Arc<Window>,
        config: &Config,
        font_system: JoinHandle<FontSystem>,
        font_request: FontRequest,
    ) -> Result<Self> {
        let scale = window.scale_factor();
        let transparent = config.opacity < 1.0;
        let gpu = Gpu::new(window, config.present_mode, transparent, config.hidden)?;
        let font_system = font_system
            .join()
            .map_err(|_| anyhow::anyhow!("loading the fonts failed"))?;
        let fonts = Fonts::new(font_system, &font_request, scale);
        let antialias = if transparent {
            raster::Antialias::Grayscale
        } else {
            config.antialias
        };
        let raster = Rasterizer::new(antialias, gpu.dual_source);
        let atlas = Atlas::new(&gpu.device);
        let pipeline = CellPipeline::new(
            &gpu.device,
            gpu.surface_config.format,
            &atlas.view,
            gpu.dual_source,
            raster.params(),
        );
        let cursor_pipeline = CursorPipeline::new(&gpu.device, gpu.surface_config.format);
        let images = ImagePipeline::new(&gpu.device, gpu.surface_config.format);
        let [r, g, b] = config.background;
        Ok(Self {
            gpu,
            fonts,
            font_request,
            scale,
            raster,
            atlas,
            pipeline,
            builder: RowBuilder::default(),
            rows: HashMap::new(),
            kitty_images: HashMap::new(),
            no_images: HashMap::new(),
            images_off: None,
            blank: Arc::default(),
            frame: 0,
            instances: Vec::new(),
            segments: Vec::new(),
            background: (r as u32) << 16 | (g as u32) << 8 | b as u32,
            opacity: config.opacity,
            snapshot: None,
            shot: None,
            shot_image: None,
            plain: false,
            bars: HashMap::new(),
            bar_hover: None,
            record: crate::snapshot::Recorder::from_env(),
            cursor: CursorAnimation::new(),
            cursor_duration: Duration::from_millis(config.cursor_animation_ms),
            cursor_trail: config.cursor_trail,
            cursor_in_terminal: false,
            cursor_pipeline,
            cursor_quad: None,
            cursor_text: 0..0,
            ui_images: Vec::new(),
            mcursors: Vec::new(),
            cursor_effect: config.cursor_effect,
            landed: None,
            effects: Vec::new(),
            fx: Vec::new(),
            ui_range: 0..0,
            scrolling: HashMap::new(),
            scroll_duration: Duration::from_millis(config.scroll_animation_ms),
            animating: false,
            floating_shadow: config.floating_shadow,
            backdrop: config.backdrop,
            backdrop_since: None,
            dim_inactive: config.dim_inactive,
            active_window: MAIN_GRID,
            dims: HashMap::new(),
            last_present: None,
            text_fade: Duration::from_millis(config.text_fade_ms),
            float_animation: Duration::from_millis(config.float_animation_ms),
            float_since: HashMap::new(),
            float_group: None,
            floats_moving: false,
            fades: Vec::new(),
            text_slide: Duration::from_millis(config.text_slide_ms),
            slides: Vec::new(),
            panel_fraction: 0.0,
            atlas_epoch: 0,
            preview: PreviewPaint::default(),
            images,
            wallpaper: None,
            wallpaper_opacity: config.background_image_opacity,
        })
    }

    fn shadow_blur(&self) -> f32 {
        (self.fonts.metrics.height * 0.8).round()
    }

    pub fn last_present(&self) -> Option<Instant> {
        self.last_present
    }

    pub fn animating(&self) -> bool {
        self.animating
    }

    pub fn cell_size(&self) -> (f32, f32) {
        (self.fonts.metrics.width, self.fonts.metrics.height)
    }

    pub fn surface_size(&self) -> (u32, u32) {
        (
            self.gpu.surface_config.width,
            self.gpu.surface_config.height,
        )
    }

    pub fn grid_size(&self) -> (u64, u64) {
        let m = self.fonts.metrics;
        let width = self.gpu.surface_config.width as f32 * (1.0 - self.panel_fraction);
        let cols = (width / m.width).floor().max(1.0);
        let rows = (self.gpu.surface_config.height as f32 / m.height)
            .floor()
            .max(1.0);
        (cols as u64, rows as u64)
    }

    pub fn set_panel(&mut self, fraction: f32) {
        if fraction != self.panel_fraction {
            self.panel_fraction = fraction;
            self.preview.key = None;
            self.preview.tick = None;
        }
    }

    pub fn panel_rect(&self) -> Option<[f32; 4]> {
        if self.panel_fraction <= 0.0 {
            return None;
        }
        let (cols, _) = self.grid_size();
        let x = cols as f32 * self.fonts.metrics.width;
        let (w, h) = self.surface_size();
        Some([x, 0.0, (w as f32 - x).max(0.0), h as f32])
    }

    pub fn scale(&self) -> f64 {
        self.scale
    }

    pub fn text_size_px(&self) -> f32 {
        self.fonts.size_px()
    }

    pub fn mono_family(&self) -> Option<String> {
        self.fonts.family_name().map(str::to_string)
    }

    pub fn font_db(&self) -> (String, cosmic_text::fontdb::Database) {
        (
            self.fonts.system.locale().to_string(),
            self.fonts.system.db().clone(),
        )
    }

    pub fn preview_scroll(&self) -> f32 {
        self.preview.scroll
    }

    pub fn set_font(&mut self, request: FontRequest) -> bool {
        if request == self.font_request {
            return false;
        }
        self.font_request = request;
        self.reload_font();
        true
    }

    pub fn set_scale(&mut self, scale: f64) {
        if scale != self.scale {
            self.scale = scale;
            self.reload_font();
        }
    }

    fn reload_font(&mut self) {
        self.fonts.set(&self.font_request, self.scale);
        self.clear_atlas();
        self.scrolling.clear();
    }

    fn clear_atlas(&mut self) {
        self.atlas.clear();
        self.rows.clear();
        self.atlas_epoch += 1;
        self.preview.key = None;
    }

    pub fn reset_animations(&mut self) {
        self.scrolling.clear();
        self.fades.clear();
        self.slides.clear();
    }

    pub fn resize(&mut self, width: u32, height: u32) {
        self.gpu.resize(width, height);
        self.scrolling.clear();
    }

    fn process_changes(&mut self, state: &mut EditorState, now: Instant) {
        for change in state.changes.drain(..) {
            match change {
                GridChange::Scroll {
                    grid,
                    top,
                    bot,
                    left,
                    right,
                    rows,
                    animate,
                } => {
                    let region = Region {
                        top,
                        bot,
                        left,
                        right,
                    };
                    let duration = if animate {
                        self.scroll_duration
                    } else {
                        Duration::ZERO
                    };
                    self.scrolling
                        .entry(grid)
                        .or_default()
                        .scroll(region, rows, duration, now);
                }
                GridChange::Reset { grid } => {
                    self.scrolling.remove(&grid);
                }
                GridChange::Slide {
                    row_id,
                    start,
                    end,
                    shift,
                } => {
                    if self.text_slide.is_zero() {
                        continue;
                    }
                    let mut from = shift as f32;
                    let duration = self.text_slide;
                    if let Some(i) = self.slides.iter().position(|s| s.row_id == row_id) {
                        let old = self.slides.swap_remove(i);
                        from += slide_offset(
                            old.from,
                            now.saturating_duration_since(old.since),
                            duration,
                        );
                    }
                    self.slides.push(TextSlide {
                        row_id,
                        start,
                        end,
                        from,
                        since: now,
                    });
                }
                GridChange::Typed { row_id, start, end } => {
                    if !self.text_fade.is_zero() {
                        self.fades.push(TextFade {
                            row_id,
                            start,
                            end,
                            since: now,
                        });
                    }
                }
            }
        }
    }

    pub fn render(
        &mut self,
        state: &mut EditorState,
        preview: &Preview,
    ) -> Result<Option<FrameTimings>> {
        let start = Instant::now();
        let shot = self.shot.take();
        self.plain = shot.is_some();
        let frame = match shot {
            Some(_) => None,
            None => match self.gpu.acquire()? {
                Frame::Ready(frame) => Some(frame),
                Frame::Skip => {
                    state.changes.clear();
                    self.scrolling.clear();
                    self.fades.clear();
                    self.slides.clear();
                    self.animating = false;
                    return Ok(None);
                }
            },
        };
        let acquired = Instant::now();
        self.frame += 1;
        log::trace!("frame {} (animation: {})", self.frame, self.animating);
        self.instances.clear();
        self.segments.clear();
        self.cursor_quad = None;
        self.cursor_text = 0..0;
        self.mcursors.clear();
        self.fx.clear();
        self.process_changes(state, acquired);
        if !state.grids.is_empty() {
            self.background = state.hl.defaults().bg;
        }

        let order = state.draw_order();
        if self.images_off.is_some_and(|since| acquired.saturating_duration_since(since) > IMAGES_RETRY) {
            self.images_off = None;
            self.rows.clear();
        }
        if self.fill_atlas(preview, &order, state, acquired).is_err() {
            log::info!("atlas full, rebuilding");
            self.clear_atlas();
            if self.fill_atlas(preview, &order, state, acquired).is_err() {
                log::warn!("the pictures on screen do not fit in the atlas, leaving them out");
                self.images_off = Some(acquired);
                self.clear_atlas();
                if self.fill_atlas(preview, &order, state, acquired).is_err() {
                    log::error!("the visible glyphs do not fit in the atlas");
                }
            }
        }
        if self.images_off.is_some() {
            self.builder.missing.clear();
        }
        self.scrolling.retain(|id, _| state.grids.contains_key(id));
        self.bars.retain(|id, _| state.grids.contains_key(id));
        let mut scrolling = false;
        for s in self.scrolling.values_mut() {
            scrolling |= s.prune(acquired);
        }
        let fade = self.text_fade;
        self.fades
            .retain(|f| acquired.saturating_duration_since(f.since) < fade);
        let slide = self.text_slide;
        self.slides
            .retain(|s| acquired.saturating_duration_since(s.since) < slide);
        let cursor_moving = self.assemble(&order, state, acquired);
        let sparkling = self.push_effects(acquired);
        let ui_start = self.instances.len() as u32;
        self.instances.extend_from_slice(&self.ui_images);
        self.instances.extend_from_slice(&self.mcursors);
        self.instances.extend_from_slice(&self.fx);
        self.ui_range = ui_start..self.instances.len() as u32;
        self.assemble_preview();
        self.animating = scrolling
            || cursor_moving
            || sparkling
            || !self.fades.is_empty()
            || !self.slides.is_empty()
            || self.preview.animating
            || self.floats_moving
            || self.bars.values().any(|b| b.fading(acquired));
        let rows = &self.rows;
        for &(id, _, _) in &order {
            self.scrolling.entry(id).or_default().set_snapshot(
                state.grids[&id]
                    .rows
                    .iter()
                    .map(|row| rows.get(&row.id).map_or_else(|| self.blank.clone(), |r| r.1.clone())),
            );
        }
        let frame_id = self.frame;
        self.rows.retain(|_, (used, _)| *used == frame_id);
        state.clear_dirty();

        let screen = [
            self.gpu.surface_config.width as f32,
            self.gpu.surface_config.height as f32,
        ];
        self.pipeline.upload(
            &self.gpu.device,
            &self.gpu.queue,
            &self.instances,
            screen,
            self.shadow_blur(),
        );
        if let Some((corners, rgb)) = self.cursor_quad {
            self.cursor_pipeline
                .upload(&self.gpu.queue, corners, rgb, screen);
        }
        let image_textures = self.upload_preview_images(preview, screen, acquired);

        let target = shot.map(|_| {
            self.gpu.device.create_texture(&wgpu::TextureDescriptor {
                label: Some("shot"),
                size: wgpu::Extent3d {
                    width: self.gpu.surface_config.width,
                    height: self.gpu.surface_config.height,
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: self.gpu.surface_config.format,
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
                view_formats: &[],
            })
        });
        let Some(texture) = target.as_ref().or(frame.as_ref().map(|f| &f.texture)) else {
            return Ok(None);
        };
        let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
        let opacity = if self.plain { 1.0 } else { self.opacity };
        let mut encoder = self
            .gpu
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("frame"),
            });
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("main"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(to_wgpu_color(self.background, opacity)),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                ..Default::default()
            });
            let size = [
                self.gpu.surface_config.width,
                self.gpu.surface_config.height,
            ];
            let wallpaper = self.wallpaper.as_ref().filter(|_| !self.plain);
            match wallpaper.and_then(|w| Some((&w.texture, w.quad?))) {
                Some((texture, quad)) => {
                    self.images
                        .draw_one(&mut pass, texture, quad, [0, 0, size[0], size[1]], size);
                    for run in self.segments.split_inclusive(|s| s.replace) {
                        self.pipeline.draw(&mut pass, run, size);
                        if let Some(base) = run.last().filter(|s| s.replace)
                            && let Some(scissor) = base.scissor
                        {
                            self.images.draw_one(&mut pass, texture, quad, scissor, size);
                        }
                    }
                }
                None => self.pipeline.draw(&mut pass, &self.segments, size),
            }
            let ui = Segment {
                range: self.ui_range.clone(),
                scissor: None,
                replace: false,
            };
            self.pipeline.draw(&mut pass, &[ui], size);
            if self.cursor_quad.is_some() {
                self.cursor_pipeline.draw(&mut pass, size);
                let text = Segment {
                    range: self.cursor_text.clone(),
                    scissor: None,
                    replace: false,
                };
                self.pipeline.draw(&mut pass, &[text], size);
            }
            if let Some(panel) = self.preview.panel {
                let rects = Segment {
                    range: self.preview.rect_range.clone(),
                    scissor: Some(panel),
                    replace: false,
                };
                self.pipeline.draw(&mut pass, &[rects], size);
                let textures: Vec<&ImageTexture> = image_textures
                    .iter()
                    .filter_map(|url| self.preview.textures.get(url).map(|(t, _)| t))
                    .collect();
                self.images.draw(&mut pass, &textures, panel);
                let glyphs = Segment {
                    range: self.preview.glyph_range.clone(),
                    scissor: Some(panel),
                    replace: false,
                };
                self.pipeline.draw(&mut pass, &[glyphs], size);
            }
        }
        let Some(frame) = frame else {
            if let (Some(cells), Some(target)) = (shot, &target) {
                let (buffer, stride) = self.copy_frame(&mut encoder, target);
                self.gpu.queue.submit([encoder.finish()]);
                self.shot_image = self.read_shot(&buffer, stride, cells);
            }
            self.animating = true;
            return Ok(None);
        };
        let snapshot = self.snapshot.take();
        let readback = (snapshot.is_some() || self.record.is_some())
            .then(|| self.copy_frame(&mut encoder, &frame.texture));
        self.gpu.queue.submit([encoder.finish()]);
        if let Some((buffer, stride)) = readback {
            self.save_frame(snapshot.as_deref(), &buffer, stride);
        }
        self.gpu.queue.present(frame);
        let presented = Instant::now();
        self.last_present = Some(presented);
        Ok(Some(FrameTimings {
            start,
            acquire: acquired - start,
            render: presented - acquired,
            presented,
        }))
    }

    fn fill_atlas(
        &mut self,
        preview: &Preview,
        order: &[Placed],
        state: &EditorState,
        now: Instant,
    ) -> Result<(), AtlasFull> {
        self.prepare_preview(preview, now)?;
        self.update_rows(order, state)?;
        self.prepare_ui_images(state)
    }

    fn prepare_ui_images(&mut self, state: &EditorState) -> Result<(), AtlasFull> {
        self.ui_images.clear();
        if self.images_off.is_some() {
            return Ok(());
        }
        let m = self.fonts.metrics;
        let mut imgs: Vec<_> = state.ui_images.values().collect();
        imgs.sort_by_key(|img| img.opts.zindex);
        for img in imgs {
            let Some((w, h)) = img.box_px((m.width, m.height)) else {
                continue;
            };
            let key = (img.key, w, h);
            let Some(entry) = self.kitty_images.get(&key) else {
                self.builder.missing.push(key);
                continue;
            };
            let Some(fitted) = entry else {
                continue;
            };
            let ag = self.atlas.get_image(key, fitted, &self.gpu.queue)?;
            let x = (img.opts.col - 1) as f32 * m.width + fitted.x as f32;
            let y = (img.opts.row - 1) as f32 * m.height + fitted.y as f32;
            self.ui_images.push(Instance {
                pos: [x, y],
                size: [fitted.width as f32, fitted.height as f32],
                uv: [ag.uv[0] as f32, ag.uv[1] as f32],
                color: u32::MAX,
                kind: pipeline::KIND_COLOR,
            });
        }
        Ok(())
    }

    pub fn apply_config(&mut self, config: &Config) {
        self.cursor_duration = Duration::from_millis(config.cursor_animation_ms);
        self.cursor_trail = config.cursor_trail;
        self.cursor_effect = config.cursor_effect;
        self.scroll_duration = Duration::from_millis(config.scroll_animation_ms);
        self.floating_shadow = config.floating_shadow;
        self.backdrop = config.backdrop;
        self.dim_inactive = config.dim_inactive;
        self.text_fade = Duration::from_millis(config.text_fade_ms);
        self.float_animation = Duration::from_millis(config.float_animation_ms);
        self.text_slide = Duration::from_millis(config.text_slide_ms);
        self.wallpaper_opacity = config.background_image_opacity;
    }

    pub fn clear_wallpaper(&mut self) {
        if self.wallpaper.take().is_some() {
            self.rows.clear();
        }
    }

    pub fn monospace_families(&self) -> Vec<String> {
        let mut names: Vec<String> = self
            .fonts
            .system
            .db()
            .faces()
            .filter(|f| f.monospaced)
            .filter_map(|f| f.families.first().map(|(n, _)| n.clone()))
            .collect();
        names.sort_unstable();
        names.dedup();
        names
    }

    pub fn set_wallpaper(&mut self, image: &image::RgbaImage) {
        let (w, h) = image.dimensions();
        let texture = self
            .images
            .create_texture(&self.gpu.device, &self.gpu.queue, w, h, image);
        self.wallpaper = Some(Wallpaper {
            texture,
            size: (w, h),
            since: Instant::now(),
            quad: None,
        });
        self.rows.clear();
    }

    pub fn take_missing_images(&mut self) -> Vec<FitKey> {
        let mut missing = std::mem::take(&mut self.builder.missing);
        missing.sort_unstable();
        missing.dedup();
        missing.retain(|key| !self.kitty_images.contains_key(key));
        for key in &missing {
            self.kitty_images.insert(*key, None);
        }
        missing
    }

    pub fn add_image(&mut self, key: FitKey, image: Arc<Fitted>) {
        if let Some(entry) = self.kitty_images.get_mut(&key) {
            *entry = Some(image);
            self.rows.clear();
        }
    }

    pub fn forget_images(&mut self, ids: Option<&[u32]>) {
        self.kitty_images
            .retain(|key, _| ids.is_some_and(|ids| !ids.contains(&key.0)));
        self.atlas.forget_images(ids);
        self.rows.clear();
    }

    pub fn images_moved(&mut self) {
        self.rows.clear();
    }

    fn open_floats(&mut self, order: &[Placed], state: &EditorState, now: Instant) {
        let eligible: Vec<(GridId, CellRect)> = order
            .iter()
            .filter(|(id, _, _)| {
                state.placements.get(id).is_some_and(|p| {
                    p.shadow && p.mouse && matches!(p.layer, Layer::Float { .. })
                })
            })
            .filter_map(|&(id, row, col)| {
                let g = state.grids.get(&id)?;
                let (width, height) = (g.width() as i64, g.height() as i64);
                Some((id, CellRect { row, col, width, height }))
            })
            .collect();
        self.float_since.retain(|id, _| eligible.iter().any(|(e, _)| e == id));
        if eligible.is_empty() || self.float_animation.is_zero() {
            self.float_group = None;
            return;
        }
        let done = now.checked_sub(self.float_animation).unwrap_or(now);
        let cursor = order
            .iter()
            .find(|(id, _, _)| *id == state.cursor.grid)
            .map(|&(_, row, col)| CellRect {
                row: row + state.cursor.row as i64,
                col: col + state.cursor.col as i64,
                width: 1,
                height: 1,
            });
        let open: Vec<CellRect> = eligible
            .iter()
            .filter(|(id, _)| self.float_since.contains_key(id))
            .map(|&(_, r)| r)
            .collect();
        for (id, rect) in eligible {
            if self.float_since.contains_key(&id) {
                continue;
            }
            let at_cursor = cursor.is_some_and(|c| rect.touches(&c) && !rect.contains(&c));
            let since = match self.float_group {
                _ if at_cursor => done,
                Some(g) if now.saturating_duration_since(g) < self.float_animation => g,
                _ if open.iter().any(|o| o.touches(&rect)) => done,
                _ => *self.float_group.insert(now),
            };
            self.float_since.insert(id, since);
        }
    }

    pub fn set_bar_hover(&mut self, hover: Option<(GridId, bool)>) {
        self.bar_hover = hover;
    }

    pub fn bar_width(&self) -> f32 {
        (self.fonts.metrics.width * 0.55).round().max(4.0)
    }

    pub fn request_snapshot(&mut self, path: std::path::PathBuf) {
        self.snapshot = Some(path);
    }

    pub fn request_shot(&mut self, cells: [u32; 4]) {
        self.shot = Some(cells);
    }

    pub fn take_shot(&mut self) -> Option<image::RgbImage> {
        self.shot_image.take()
    }

    fn read_shot(&self, buffer: &wgpu::Buffer, stride: u32, cells: [u32; 4]) -> Option<image::RgbImage> {
        let m = self.fonts.metrics;
        let (sw, sh) = (self.gpu.surface_config.width, self.gpu.surface_config.height);
        let [row, col, rows, cols] = cells.map(|c| c as f32);
        let (x0, y0) = ((col * m.width).round() as u32, (row * m.height).round() as u32);
        let x1 = (((col + cols) * m.width).round() as u32).min(sw);
        let y1 = (((row + rows) * m.height).round() as u32).min(sh);
        if x0 >= x1 || y0 >= y1 {
            return None;
        }
        let slice = buffer.slice(..);
        slice.map_async(wgpu::MapMode::Read, |_| {});
        let _ = self.gpu.device.poll(wgpu::PollType::wait_indefinitely());
        let data = match slice.get_mapped_range() {
            Ok(data) => data,
            Err(err) => {
                log::warn!("mapping the frame: {err:?}");
                return None;
            }
        };
        let bgr = matches!(
            self.gpu.surface_config.format,
            wgpu::TextureFormat::Bgra8Unorm | wgpu::TextureFormat::Bgra8UnormSrgb
        );
        let pad = (m.height * 0.6).round() as u32;
        let bg = self.background;
        let fill = image::Rgb([(bg >> 16) as u8, (bg >> 8) as u8, bg as u8]);
        let mut out = image::RgbImage::from_pixel(x1 - x0 + 2 * pad, y1 - y0 + 2 * pad, fill);
        for y in y0..y1 {
            let line = &data[(y * stride) as usize..];
            for x in x0..x1 {
                let px = &line[(x * 4) as usize..(x * 4 + 3) as usize];
                let rgb = if bgr { [px[2], px[1], px[0]] } else { [px[0], px[1], px[2]] };
                out.put_pixel(x - x0 + pad, y - y0 + pad, image::Rgb(rgb));
            }
        }
        Some(out)
    }

    fn copy_frame(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        texture: &wgpu::Texture,
    ) -> (wgpu::Buffer, u32) {
        let (w, h) = (texture.width(), texture.height());
        let stride = (w * 4).next_multiple_of(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT);
        let buffer = self.gpu.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("snapshot"),
            size: (stride * h) as u64,
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        encoder.copy_texture_to_buffer(
            texture.as_image_copy(),
            wgpu::TexelCopyBufferInfo {
                buffer: &buffer,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(stride),
                    rows_per_image: None,
                },
            },
            texture.size(),
        );
        (buffer, stride)
    }

    fn save_frame(&self, path: Option<&std::path::Path>, buffer: &wgpu::Buffer, stride: u32) {
        let slice = buffer.slice(..);
        slice.map_async(wgpu::MapMode::Read, |_| {});
        let _ = self.gpu.device.poll(wgpu::PollType::wait_indefinitely());
        let (w, h) = (self.gpu.surface_config.width, self.gpu.surface_config.height);
        let data = match slice.get_mapped_range() {
            Ok(data) => data,
            Err(err) => return log::warn!("mapping the frame: {err:?}"),
        };
        if let Some(record) = &self.record {
            record.push(data.to_vec(), w, h, stride);
        }
        let Some(path) = path else { return };
        match crate::snapshot::save(path, &data, w, h, stride) {
            Ok(()) => log::info!("snapshot: {}", path.display()),
            Err(err) => log::warn!("snapshot: {err:#}"),
        }
    }

    fn push_effects(&mut self, now: Instant) -> bool {
        self.effects
            .retain(|e| now.saturating_duration_since(e.since) < EFFECT);
        let m = self.fonts.metrics;
        for e in &self.effects {
            let t = now.saturating_duration_since(e.since).as_secs_f32() / EFFECT.as_secs_f32();
            let out = 1.0 - (1.0 - t).powi(3);
            let alpha = |a: f32| pack_rgba(e.color, (a * (1.0 - t) * 255.0) as u8);
            match self.cursor_effect {
                CursorEffect::None => {}
                CursorEffect::Ripple => {
                    let r = m.height * (0.5 + 1.7 * out);
                    self.fx.push(Instance {
                        pos: [e.at[0] - r, e.at[1] - r],
                        size: [2.0 * r, 2.0 * r],
                        uv: [0.0; 2],
                        color: alpha(0.6),
                        kind: KIND_RING,
                    });
                }
                CursorEffect::Sparks => {
                    for i in 0..18 {
                        let angle = noise(e.seed, i) * std::f32::consts::TAU;
                        let reach = m.height * (0.8 + 2.4 * noise(e.seed, i + 100)) * out;
                        let size = (m.width * 0.5 * (1.0 - 0.7 * t)).max(2.0);
                        let x = e.at[0] + angle.cos() * reach;
                        let y = e.at[1] + angle.sin() * reach + m.height * 1.2 * t * t;
                        self.fx.push(Instance {
                            pos: [x - size / 2.0, y - size / 2.0],
                            size: [size, size],
                            uv: [0.0; 2],
                            color: alpha(0.9),
                            kind: KIND_ROUNDED,
                        });
                    }
                }
            }
        }
        !self.effects.is_empty()
    }

    fn update_rows(&mut self, order: &[Placed], state: &EditorState) -> Result<(), AtlasFull> {
        for &(id, _, _) in order {
            let floating = state
                .placements
                .get(&id)
                .is_some_and(|p| matches!(p.layer, Layer::Float { .. }));
            let ctx = RowContext {
                hl: &state.hl,
                text: &state.text,
                metrics: self.fonts.metrics,
                queue: &self.gpu.queue,
                paint_default_bg: id != MAIN_GRID
                    && ((self.opacity >= 1.0 && self.wallpaper.is_none()) || floating),
                placements: &state.images,
                images: if self.images_off.is_some() { &self.no_images } else { &self.kitty_images },
            };
            for row in &state.grids[&id].rows {
                let (used, instances) = self.rows.entry(row.id).or_default();
                let cached = *used != 0;
                *used = self.frame;
                if row.dirty || !cached || instances.default_bg != ctx.paint_default_bg {
                    self.builder.build(
                        row,
                        &ctx,
                        &mut self.fonts,
                        &mut self.raster,
                        &mut self.atlas,
                        Arc::make_mut(instances),
                    )?;
                }
            }
        }
        Ok(())
    }

    fn assemble(&mut self, order: &[Placed], state: &EditorState, now: Instant) -> bool {
        let m = self.fonts.metrics;
        self.floats_moving = false;
        self.open_floats(order, state, now);
        let cursor = state.cursor;
        let plain = self.plain;
        let opacity = if plain { 1.0 } else { self.opacity };
        let mut cursor_at: Option<(f32, f32, f32, Vec<Instance>)> = None;

        let main_size = state.grids.get(&MAIN_GRID).map(|g| (g.width(), g.height()));
        let is_plugin_backdrop = |id: GridId| {
            id != cursor.grid
                && state
                    .placements
                    .get(&id)
                    .is_some_and(|p| !p.mouse && matches!(p.layer, Layer::Float { .. }))
                && main_size == state.grids.get(&id).map(|g| (g.width(), g.height()))
        };
        let plugin_backdrop = order.iter().any(|&(id, _, _)| is_plugin_backdrop(id));
        let in_float = state
            .placements
            .get(&cursor.grid)
            .is_some_and(|p| p.shadow && !p.hidden);
        let (veil, mut fading) = self.backdrop_level(in_float && !plugin_backdrop, now);
        let is_window =
            |id: GridId| state.placements.get(&id).is_some_and(|p| p.layer == Layer::Window && !p.hidden);
        let windows: Vec<GridId> = order.iter().map(|o| o.0).filter(|&id| is_window(id)).collect();
        if windows.contains(&cursor.grid) {
            self.active_window = cursor.grid;
        }
        let dimming =
            self.dim_inactive > 0.0 && windows.len() > 1 && windows.contains(&self.active_window);
        self.dims.retain(|id, _| windows.contains(id));
        for &id in &windows {
            let on = dimming && id != self.active_window;
            let dim = self.dims.entry(id).or_insert(Dim { on: false, from: 0.0, since: None });
            if dim.on != on {
                *dim = Dim { on, from: dim.level(now), since: Some(now) };
            }
        }
        log::trace!(
            "backdrop: cursor g{} in_float={in_float} plugin={plugin_backdrop} veil={veil:.2} positions={:?}",
            cursor.grid,
            state.placements
        );
        let screen = [
            self.gpu.surface_config.width as f32,
            self.gpu.surface_config.height as f32,
        ];
        let veil_quad = |alpha: f32| Instance {
            color: pack_rgba(0x000000, (alpha * 255.0).round() as u8),
            ..Instance::solid(0.0, 0.0, screen[0], screen[1], 0)
        };
        let mut veil_drawn = false;

        let shadowed: Vec<(GridId, CellRect)> = if self.floating_shadow {
            order
                .iter()
                .filter(|&&(id, _, _)| {
                    state
                        .placements
                        .get(&id)
                        .is_some_and(|p| p.shadow && p.mouse && !is_plugin_backdrop(id))
                })
                .map(|&(id, row, col)| {
                    let g = &state.grids[&id];
                    let (width, height) = (g.width() as i64, g.height() as i64);
                    (
                        id,
                        CellRect {
                            row,
                            col,
                            width,
                            height,
                        },
                    )
                })
                .collect()
        } else {
            Vec::new()
        };
        let shadow_groups = group_touching(&shadowed);

        for &(id, top, left) in order {
            let grid = &state.grids[&id];
            let floating = state
                .placements
                .get(&id)
                .is_some_and(|p| matches!(p.layer, Layer::Float { .. }));
            if floating && !veil_drawn && veil > 0.0 {
                let start = self.instances.len() as u32;
                self.instances.push(veil_quad(veil));
                self.segments.push(Segment {
                    range: start..self.instances.len() as u32,
                    scissor: None,
                    replace: false,
                });
                veil_drawn = true;
            }
            if is_plugin_backdrop(id) {
                if self.backdrop > 0.0 {
                    let start = self.instances.len() as u32;
                    self.instances.push(veil_quad(self.backdrop));
                    self.segments.push(Segment {
                        range: start..self.instances.len() as u32,
                        scissor: None,
                        replace: false,
                    });
                }
                continue;
            }
            let opening = self
                .float_since
                .get(&id)
                .is_some_and(|&since| now.saturating_duration_since(since) < self.float_animation);
            let (inst_start, seg_start) = (self.instances.len(), self.segments.len());
            let (ox, oy) = (left as f32 * m.width, top as f32 * m.height);
            let (gw, gh) = (
                grid.width() as f32 * m.width,
                grid.height() as f32 * m.height,
            );
            let rows: Vec<&RowInstances> = grid
                .rows
                .iter()
                .map(|r| self.rows.get(&r.id).map_or(&*self.blank, |r| &*r.1))
                .collect();
            if let Some(group) = shadow_groups.iter().find(|g| g[0].0 == id) {
                let blur = self.shadow_blur();
                let color = pack_rgba(0x000000, shadow_alpha(self.background));
                let start = self.instances.len() as u32;
                for &(_, r) in group {
                    let (x, y) = (r.col as f32 * m.width, r.row as f32 * m.height);
                    let (w, h) = (r.width as f32 * m.width, r.height as f32 * m.height);
                    self.instances.push(Instance {
                        pos: [x - blur, y - blur + blur * 0.4],
                        size: [w + 2.0 * blur, h + 2.0 * blur],
                        uv: [0.0; 2],
                        color,
                        kind: KIND_SHADOW,
                    });
                }
                self.segments.push(Segment {
                    range: start..self.instances.len() as u32,
                    scissor: None,
                    replace: false,
                });
            }
            if state
                .placements
                .get(&id)
                .is_some_and(|p| p.layer == Layer::Window)
            {
                push_base(
                    &mut self.instances,
                    &mut self.segments,
                    self.background,
                    opacity,
                    [ox, oy, gw, gh],
                );
            }
            let start = self.instances.len() as u32;
            let placed: Vec<(f32, &RowInstances)> = rows
                .iter()
                .enumerate()
                .map(|(i, r)| (oy + i as f32 * m.height, *r))
                .collect();
            push_rows(&mut self.instances, ox, &placed);
            if !self.fades.is_empty() || !self.slides.is_empty() {
                let total: usize = rows.iter().map(|r| r.fg.len()).sum();
                let mut at = self.instances.len() - total;
                for (row, instances) in grid.rows.iter().zip(&rows) {
                    let glyphs = &mut self.instances[at..at + instances.fg.len()];
                    at += instances.fg.len();
                    let cells = |start: usize, end: usize| {
                        ox + start as f32 * m.width..ox + end as f32 * m.width
                    };
                    let fades: Vec<_> = self
                        .fades
                        .iter()
                        .filter(|f| f.row_id == row.id)
                        .map(|f| {
                            let alpha =
                                fade_alpha(now.saturating_duration_since(f.since), self.text_fade);
                            (cells(f.start, f.end), alpha)
                        })
                        .collect();
                    let slides: Vec<_> = self
                        .slides
                        .iter()
                        .filter(|s| s.row_id == row.id)
                        .map(|s| {
                            let elapsed = now.saturating_duration_since(s.since);
                            let offset = slide_offset(s.from, elapsed, self.text_slide);
                            (cells(s.start, s.end), -(offset * m.width).round())
                        })
                        .collect();
                    if fades.is_empty() && slides.is_empty() {
                        continue;
                    }
                    for g in glyphs.iter_mut() {
                        let center = g.pos[0] + g.size[0] / 2.0;
                        for (range, alpha) in &fades {
                            if range.contains(&center) {
                                g.color = scale_alpha(g.color, *alpha);
                            }
                        }
                        for (range, dx) in &slides {
                            if range.contains(&center) {
                                g.pos[0] += dx;
                            }
                        }
                    }
                }
            }
            self.segments.push(Segment {
                range: start..self.instances.len() as u32,
                scissor: (id != MAIN_GRID).then(|| scissor(ox, oy, gw, gh)),
                replace: false,
            });

            let mut row_offset = vec![0.0f32; grid.height()];
            for anim in self.scrolling.get(&id).map_or(&[][..], |s| &s.animations) {
                let offset = (anim.offset(now) * m.height).round();
                let Region {
                    top,
                    bot,
                    left,
                    right,
                } = anim.region;
                let (bot, right) = (bot.min(grid.height()), right.min(grid.width()));
                if offset == 0.0 || top >= bot || left >= right {
                    continue;
                }
                let (x0, x1) = (ox + left as f32 * m.width, ox + right as f32 * m.width);
                let (y0, y1) = (oy + top as f32 * m.height, oy + bot as f32 * m.height);
                let mut placed: Vec<(f32, &RowInstances)> = (top..bot)
                    .map(|i| (oy + i as f32 * m.height + offset, rows[i]))
                    .collect();
                for (k, row) in anim.above.iter().rev().enumerate() {
                    let y = y0 + offset - (k + 1) as f32 * m.height;
                    if y + m.height <= y0 {
                        break;
                    }
                    placed.push((y, row));
                }
                for (k, row) in anim.below.iter().enumerate() {
                    let y = y1 + offset + k as f32 * m.height;
                    if y >= y1 {
                        break;
                    }
                    placed.push((y, row));
                }
                push_base(
                    &mut self.instances,
                    &mut self.segments,
                    self.background,
                    opacity,
                    [x0, y0, x1 - x0, y1 - y0],
                );
                let start = self.instances.len() as u32;
                push_rows(&mut self.instances, ox, &placed);
                self.segments.push(Segment {
                    range: start..self.instances.len() as u32,
                    scissor: Some(scissor(x0, y0, x1 - x0, y1 - y0)),
                    replace: false,
                });
                row_offset[top..bot].fill(offset);
            }

            let mut oy = oy;
            if opening {
                let t = now.saturating_duration_since(self.float_since[&id]);
                let p = t.as_secs_f32() / self.float_animation.as_secs_f32();
                let alpha = fade_alpha(t, self.float_animation);
                let dy = ((1.0 - p).powi(3) * m.height * 0.25).round();
                for inst in &mut self.instances[inst_start..] {
                    inst.color = scale_alpha(inst.color, alpha);
                    inst.pos[1] += dy;
                }
                for seg in &mut self.segments[seg_start..] {
                    if let Some(s) = &mut seg.scissor {
                        let y = (s[1] + dy as u32).min(screen[1] as u32);
                        s[3] = s[3].min(screen[1] as u32 - y);
                        s[1] = y;
                    }
                }
                oy += dy;
                self.floats_moving = true;
            }
            if state
                .placements
                .get(&id)
                .is_some_and(|p| p.layer == Layer::Window && !p.hidden && !plain)
            {
                let bar = BarCtx {
                    hover: self.bar_hover,
                    width: self.bar_width(),
                    min: 2.0 * m.height,
                };
                push_scrollbar(
                    &mut self.instances,
                    &mut self.segments,
                    &mut self.bars,
                    bar,
                    id,
                    [ox, oy, gw, gh],
                    state,
                    now,
                );
            }

            if let Some(dim) = self.dims.get(&id).filter(|_| !plain) {
                let level = dim.level(now);
                fading |= dim.moving(now);
                if level > 0.0 {
                    let start = self.instances.len() as u32;
                    self.instances.push(veil_quad(self.dim_inactive * level));
                    self.segments.push(Segment {
                        range: start..self.instances.len() as u32,
                        scissor: Some(scissor(ox, oy, gw, gh)),
                        replace: false,
                    });
                }
            }

            if id == cursor.grid && cursor.row < grid.height() && cursor.col < grid.width() {
                let text = rows[cursor.row]
                    .fg
                    .iter()
                    .map(|i| shifted(i, ox, 0.0))
                    .collect();
                cursor_at = Some((ox, oy, row_offset[cursor.row], text));
            }
        }

        let Some((ox, oy, dy, cursor_row_text)) = cursor_at.filter(|_| !state.busy && !plain) else {
            return fading;
        };
        let row = &state.grids[&cursor.grid].rows[cursor.row];
        let cell = row.cells[cursor.col];
        let wide = row
            .cells
            .get(cursor.col + 1)
            .is_some_and(|c| c.text == CellText::EMPTY);
        let mode = state.cursor_mode();
        let attr = state.hl.attr(mode.attr_id);
        let (fg, bg) =
            if mode.attr_id == 0 || (attr.foreground.is_none() && attr.background.is_none()) {
                let c = state.hl.colors(cell.hl);
                (c.bg, c.fg)
            } else {
                let c = state.hl.colors(mode.attr_id);
                (c.fg, c.bg)
            };
        let x = ox + cursor.col as f32 * m.width;
        let y = oy + cursor.row as f32 * m.height;
        let w = m.width * if wide { 2.0 } else { 1.0 };
        let fraction = mode.cell_percentage as f32 / 100.0;
        let rect = match mode.cursor_shape {
            CursorShape::Block => [x, y, w, m.height],
            CursorShape::Vertical => [x, y, (m.width * fraction).round().max(1.0), m.height],
            CursorShape::Horizontal => {
                let ch = (m.height * fraction).round().max(1.0);
                [x, y + m.height - ch, w, ch]
            }
        };
        let snap = state.terminal_mode || state.terminal_mode != self.cursor_in_terminal;
        self.cursor_in_terminal = state.terminal_mode;
        if let Some(from) = self.landed.replace([x, y])
            && self.cursor_effect != CursorEffect::None
            && !snap
            && ((y - from[1]).abs() >= 2.0 * m.height || (x - from[0]).abs() >= 10.0 * m.width)
        {
            self.effects.push(Effect {
                at: [x + w / 2.0, y + m.height / 2.0],
                color: bg,
                seed: self.frame as u32,
                since: now,
            });
        }
        self.cursor.retarget(
            rect,
            [m.width, m.height],
            if snap {
                Duration::ZERO
            } else {
                self.cursor_duration
            },
            self.cursor_trail,
            now,
        );
        let (corners, settled) = self.cursor.update(now);
        self.cursor_quad = Some((corners.map(|[cx, cy]| [cx, cy + dy]), bg));
        for &(r, c) in &state.mcursors {
            let (x, y) = ((c as f32 - 1.0) * m.width, (r as f32 - 1.0) * m.height);
            match mode.cursor_shape {
                CursorShape::Vertical => {
                    let bw = (m.width * fraction).round().max(1.0);
                    self.mcursors.push(Instance::solid(x, y, bw, m.height, bg));
                }
                CursorShape::Horizontal => {
                    let ch = (m.height * fraction).round().max(1.0);
                    self.mcursors.push(Instance::solid(x, y + m.height - ch, m.width, ch, bg));
                }
                CursorShape::Block => {
                    let t = (m.width / 9.0).round().max(1.0);
                    self.mcursors.extend([
                        Instance::solid(x, y, m.width, t, bg),
                        Instance::solid(x, y + m.height - t, m.width, t, bg),
                        Instance::solid(x, y, t, m.height, bg),
                        Instance::solid(x + m.width - t, y, t, m.height, bg),
                    ]);
                }
            }
        }

        let start = self.instances.len() as u32;
        if settled && mode.cursor_shape == CursorShape::Block {
            let y = y + dy;
            let cell_rect = [x, y, x + w, y + m.height];
            for inst in &cursor_row_text {
                if inst.kind == KIND_SOLID {
                    continue;
                }
                if let Some(clipped) = clip(&shifted(inst, 0.0, y), cell_rect) {
                    self.instances.push(Instance {
                        color: pack_rgb(fg),
                        ..clipped
                    });
                }
            }
        }
        self.cursor_text = start..self.instances.len() as u32;
        !settled || fading
    }

    fn prepare_preview(&mut self, preview: &Preview, now: Instant) -> Result<(), AtlasFull> {
        let panel = self.panel_rect();
        let p = &mut self.preview;
        p.animating = false;
        let (Some(panel), Some(doc)) = (panel, preview.doc.as_ref().filter(|_| preview.open))
        else {
            p.key = None;
            p.rects.clear();
            p.glyphs.clear();
            p.quads.clear();
            p.tick = None;
            return Ok(());
        };
        let [px, py, pw, ph] = panel;

        let target = preview.target_scroll(ph);
        let tau = self.scroll_duration.as_secs_f32() / 3.0;
        match p.tick {
            Some(tick) if tau > 0.0 => {
                let dt = now.saturating_duration_since(tick).as_secs_f32();
                p.scroll += (target - p.scroll) * (1.0 - (-dt / tau).exp());
                if (target - p.scroll).abs() < 0.5 {
                    p.scroll = target;
                } else {
                    p.animating = true;
                }
            }
            _ => p.scroll = target,
        }
        p.tick = Some(now);
        let scroll = p.scroll.round();

        let key = (
            Arc::as_ptr(doc) as usize,
            scroll as i64,
            [px as u32, py as u32, pw as u32, ph as u32],
            self.atlas_epoch,
        );
        if p.key == Some(key) {
            return Ok(());
        }
        p.key = None;
        p.rects.clear();
        p.glyphs.clear();
        p.quads.clear();
        let (top, bottom) = (scroll, scroll + ph);
        p.rects
            .push(Instance::solid(px, py, pw, ph, doc.background));
        for r in &doc.rects {
            if r.y + r.h >= top && r.y <= bottom && r.w > 0.0 && r.h > 0.0 {
                p.rects.push(Instance::solid(
                    px + r.x,
                    py + r.y - scroll,
                    r.w,
                    r.h,
                    r.color,
                ));
            }
        }
        let line = (self.scale as f32).round().max(1.0);
        p.rects.push(Instance::solid(px, py, line, ph, doc.divider));
        for img in &doc.images {
            if img.y + img.h >= top && img.y <= bottom {
                p.quads.push((
                    img.url.clone(),
                    ImageQuad {
                        pos: [px + img.x, py + img.y - scroll],
                        size: [img.w, img.h],
                        alpha: 1.0,
                    },
                ));
            }
        }
        let margin = self.fonts.size_px() * 3.0;
        for g in &doc.glyphs[doc.glyph_range(top - margin, bottom + margin)] {
            let Some(ag) =
                self.atlas
                    .get(g.key, &mut self.fonts, &mut self.raster, &self.gpu.queue)?
            else {
                continue;
            };
            self.preview.glyphs.push(Instance {
                pos: [px + g.x + ag.left as f32, py + g.y - scroll - ag.top as f32],
                size: [ag.size[0] as f32, ag.size[1] as f32],
                uv: [ag.uv[0] as f32, ag.uv[1] as f32],
                color: pack_rgb(g.color),
                kind: match ag.coverage {
                    raster::Coverage::Mask => pipeline::KIND_MASK,
                    raster::Coverage::Subpixel => pipeline::KIND_SUBPIXEL,
                    raster::Coverage::Color => pipeline::KIND_COLOR,
                },
            });
        }
        self.preview.key = Some(key);
        Ok(())
    }

    fn assemble_preview(&mut self) {
        let panel = self.panel_rect();
        let p = &mut self.preview;
        p.panel = None;
        if p.key.is_none() {
            return;
        }
        let start = self.instances.len() as u32;
        self.instances.extend_from_slice(&p.rects);
        let mid = self.instances.len() as u32;
        self.instances.extend_from_slice(&p.glyphs);
        let end = self.instances.len() as u32;
        p.rect_range = start..mid;
        p.glyph_range = mid..end;
        p.panel = panel.map(|[x, y, w, h]| scissor(x, y, w, h));
    }

    fn upload_preview_images(
        &mut self,
        preview: &Preview,
        screen: [f32; 2],
        now: Instant,
    ) -> Vec<String> {
        const KEEP: Duration = Duration::from_secs(2);
        let p = &mut self.preview;
        if p.epoch != preview.image_epoch {
            p.textures.clear();
            p.epoch = preview.image_epoch;
        }
        let visible: std::collections::HashSet<&str> =
            p.quads.iter().map(|(url, _)| url.as_str()).collect();
        p.textures.retain(|url, (_, used)| {
            visible.contains(url.as_str()) || now.saturating_duration_since(*used) < KEEP
        });
        let mut urls = Vec::new();
        let mut quads = Vec::new();
        for (url, quad) in &p.quads {
            if let Some((_, used)) = p.textures.get_mut(url) {
                *used = now;
            } else if let Some(data) = preview.images.get(url) {
                let texture = self.images.create_texture(
                    &self.gpu.device,
                    &self.gpu.queue,
                    data.width,
                    data.height,
                    &data.rgba,
                );
                p.textures.insert(url.clone(), (texture, now));
                p.uploaded.push(url.clone());
            } else {
                p.wanted.push(url.clone());
                continue;
            }
            urls.push(url.clone());
            quads.push(*quad);
        }
        if let Some(wp) = &mut self.wallpaper {
            let s = crate::wallpaper::cover_scale(wp.size, (screen[0] as u32, screen[1] as u32));
            let size = [wp.size.0 as f32 * s, wp.size.1 as f32 * s];
            let t = now.saturating_duration_since(wp.since).as_secs_f32()
                / WALLPAPER_FADE.as_secs_f32();
            wp.quad = Some(quads.len() as u32);
            quads.push(ImageQuad {
                pos: [
                    ((screen[0] - size[0]) / 2.0).round(),
                    ((screen[1] - size[1]) / 2.0).round(),
                ],
                size,
                alpha: self.wallpaper_opacity * t.min(1.0),
            });
            self.animating |= t < 1.0;
        }
        self.images
            .upload(&self.gpu.device, &self.gpu.queue, &quads, screen);
        urls
    }

    pub fn take_uploaded(&mut self) -> Vec<String> {
        std::mem::take(&mut self.preview.uploaded)
    }

    pub fn take_wanted(&mut self) -> Vec<String> {
        let mut wanted = std::mem::take(&mut self.preview.wanted);
        wanted.dedup();
        wanted
    }

    fn backdrop_level(&mut self, active: bool, now: Instant) -> (f32, bool) {
        if !active || self.backdrop <= 0.0 {
            self.backdrop_since = None;
            return (0.0, false);
        }
        let since = *self.backdrop_since.get_or_insert(now);
        let t = now.saturating_duration_since(since).as_secs_f32() / 0.12;
        (self.backdrop * t.min(1.0), t < 1.0)
    }
}

#[derive(Clone, Copy)]
struct BarCtx {
    hover: Option<(GridId, bool)>,
    width: f32,
    min: f32,
}

#[allow(clippy::too_many_arguments)]
fn push_scrollbar(
    instances: &mut Vec<Instance>,
    segments: &mut Vec<Segment>,
    bars: &mut HashMap<GridId, crate::scrollbar::Bar>,
    ctx: BarCtx,
    id: GridId,
    [x, y, w, h]: [f32; 4],
    state: &EditorState,
    now: Instant,
) {
    use crate::scrollbar::{Bar, mark_y, scrollable, thumb};

    let Some(view) = state.viewports.get(&id).copied() else {
        return;
    };
    let marks = state.marks.get(&view.win).map_or(&[][..], Vec::as_slice);
    let digest = {
        use std::hash::{Hash, Hasher};
        let mut hasher = std::collections::hash_map::DefaultHasher::new();
        marks.hash(&mut hasher);
        hasher.finish()
    };
    let bar = bars.entry(id).or_insert(Bar {
        view,
        marks: digest,
        until: now,
    });
    if bar.view != view || bar.marks != digest {
        if bar.view.win == view.win && bar.view.lines != 0 {
            bar.poke(now);
        }
        bar.view = view;
        bar.marks = digest;
    }
    let (hover, dragging) = match ctx.hover {
        Some((g, d)) if g == id => (true, d),
        _ => (false, false),
    };
    if hover {
        bar.poke(now);
    }
    let alpha = bar.alpha(now);
    if alpha <= 0.0 || !(scrollable(&view) || !marks.is_empty()) {
        return;
    }
    let bw = ctx.width;
    let bx = x + w - bw - 2.0;
    let fg = state.hl.defaults().fg;
    let a = |v: f32| (v * alpha * 255.0).round() as u8;
    let start = instances.len() as u32;
    if hover {
        instances.push(Instance {
            color: pack_rgba(fg, a(0.06)),
            kind: KIND_ROUNDED,
            ..Instance::solid(bx, y + 2.0, bw, h - 4.0, 0)
        });
    }
    if scrollable(&view) {
        let (ty, th) = thumb(&view, h - 4.0, ctx.min);
        let level = if dragging { 0.5 } else if hover { 0.4 } else { 0.28 };
        instances.push(Instance {
            color: pack_rgba(fg, a(level)),
            kind: KIND_ROUNDED,
            ..Instance::solid(bx, y + 2.0 + ty, bw, th, 0)
        });
    }
    let mh = (bw / 2.0).round().max(2.0);
    for &(line, kind) in marks {
        let Some(&rgb) = state.mark_colors.get(kind as usize - 1) else {
            continue;
        };
        let my = y + 2.0 + mark_y(line, view.lines, h - 4.0 - mh);
        instances.push(Instance {
            color: pack_rgba(rgb, a(0.9)),
            ..Instance::solid(bx, my.round(), bw, mh, 0)
        });
    }
    segments.push(Segment {
        range: start..instances.len() as u32,
        scissor: Some(scissor(x, y, w, h)),
        replace: false,
    });
}

const DIM_FADE: f32 = 0.15;
const EFFECT: Duration = Duration::from_millis(420);

struct Effect {
    at: [f32; 2],
    color: u32,
    seed: u32,
    since: Instant,
}

fn noise(seed: u32, i: u32) -> f32 {
    let mut x = seed.wrapping_mul(747796405) ^ i.wrapping_mul(2891336453);
    x ^= x >> 16;
    x = x.wrapping_mul(0x7feb352d);
    x ^= x >> 15;
    x = x.wrapping_mul(0x846ca68b);
    x ^= x >> 16;
    x as f32 / u32::MAX as f32
}

struct Dim {
    on: bool,
    from: f32,
    since: Option<Instant>,
}

impl Dim {
    fn progress(&self, now: Instant) -> f32 {
        self.since.map_or(1.0, |since| {
            (now.saturating_duration_since(since).as_secs_f32() / DIM_FADE).min(1.0)
        })
    }

    fn level(&self, now: Instant) -> f32 {
        let to = if self.on { 1.0 } else { 0.0 };
        self.from + (to - self.from) * self.progress(now)
    }

    fn moving(&self, now: Instant) -> bool {
        self.progress(now) < 1.0
    }
}

fn fade_alpha(elapsed: Duration, duration: Duration) -> f32 {
    const START: f32 = 0.3;
    let t = (elapsed.as_secs_f32() / duration.as_secs_f32().max(f32::EPSILON)).clamp(0.0, 1.0);
    let ease = 1.0 - (1.0 - t) * (1.0 - t);
    START + (1.0 - START) * ease
}

fn slide_offset(from: f32, elapsed: Duration, duration: Duration) -> f32 {
    let t = (elapsed.as_secs_f32() / duration.as_secs_f32().max(f32::EPSILON)).clamp(0.0, 1.0);
    from * (1.0 - t).powi(2)
}

fn scale_alpha(color: u32, factor: f32) -> u32 {
    let alpha = ((color >> 24) as f32 * factor).round() as u32;
    (color & 0x00ff_ffff) | (alpha.min(255) << 24)
}

fn shifted(inst: &Instance, dx: f32, dy: f32) -> Instance {
    Instance {
        pos: [inst.pos[0] + dx, inst.pos[1] + dy],
        ..*inst
    }
}

fn push_rows(out: &mut Vec<Instance>, dx: f32, rows: &[(f32, &RowInstances)]) {
    for (y, row) in rows {
        out.extend(row.bg.iter().map(|inst| shifted(inst, dx, *y)));
    }
    for (y, row) in rows {
        out.extend(row.fg.iter().map(|inst| shifted(inst, dx, *y)));
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct CellRect {
    row: i64,
    col: i64,
    width: i64,
    height: i64,
}

impl CellRect {
    fn touches(&self, other: &CellRect) -> bool {
        self.row <= other.row + other.height
            && other.row <= self.row + self.height
            && self.col <= other.col + other.width
            && other.col <= self.col + self.width
    }

    fn contains(&self, other: &CellRect) -> bool {
        other.row >= self.row
            && other.col >= self.col
            && other.row + other.height <= self.row + self.height
            && other.col + other.width <= self.col + self.width
    }
}

fn group_touching(rects: &[(GridId, CellRect)]) -> Vec<Vec<(GridId, CellRect)>> {
    let mut groups: Vec<Vec<(GridId, CellRect)>> = Vec::new();
    for &item in rects {
        let hits: Vec<usize> = (0..groups.len())
            .filter(|&i| groups[i].iter().any(|(_, r)| r.touches(&item.1)))
            .collect();
        match hits.split_first() {
            None => groups.push(vec![item]),
            Some((&first, rest)) => {
                for &i in rest.iter().rev() {
                    let moved = groups.remove(i);
                    groups[first].extend(moved);
                }
                groups[first].push(item);
            }
        }
    }
    let position = |id: GridId| rects.iter().position(|(r, _)| *r == id);
    for g in &mut groups {
        g.sort_by_key(|(id, _)| position(*id));
    }
    groups
}

fn shadow_alpha(background: u32) -> u8 {
    let c = |shift: u32| ((background >> shift) & 0xff) as f32 / 255.0;
    let lightness = 0.30 * c(16) + 0.59 * c(8) + 0.11 * c(0);
    if lightness < 0.35 { 190 } else { 110 }
}

fn push_base(
    instances: &mut Vec<Instance>,
    segments: &mut Vec<Segment>,
    background: u32,
    opacity: f32,
    [x, y, w, h]: [f32; 4],
) {
    let start = instances.len() as u32;
    instances.push(Instance {
        color: pack_rgba(background, (opacity * 255.0).round() as u8),
        ..Instance::solid(x, y, w, h, background)
    });
    segments.push(Segment {
        range: start..instances.len() as u32,
        scissor: Some(scissor(x, y, w, h)),
        replace: true,
    });
}

fn scissor(x: f32, y: f32, w: f32, h: f32) -> [u32; 4] {
    let (x0, y0) = (x.max(0.0), y.max(0.0));
    let (x1, y1) = ((x + w).max(x0), (y + h).max(y0));
    [x0 as u32, y0 as u32, (x1 - x0) as u32, (y1 - y0) as u32]
}

fn clip(inst: &Instance, [x0, y0, x1, y1]: [f32; 4]) -> Option<Instance> {
    let left = inst.pos[0].max(x0);
    let top = inst.pos[1].max(y0);
    let right = (inst.pos[0] + inst.size[0]).min(x1);
    let bottom = (inst.pos[1] + inst.size[1]).min(y1);
    (right > left && bottom > top).then(|| Instance {
        pos: [left, top],
        size: [right - left, bottom - top],
        uv: [
            inst.uv[0] + left - inst.pos[0],
            inst.uv[1] + top - inst.pos[1],
        ],
        ..*inst
    })
}

fn to_wgpu_color(rgb: u32, alpha: f32) -> wgpu::Color {
    let a = alpha as f64;
    let c = |shift: u32| ((rgb >> shift) & 0xff) as f64 / 255.0 * a;
    wgpu::Color {
        r: c(16),
        g: c(8),
        b: c(0),
        a,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rect(row: i64, col: i64, width: i64, height: i64) -> CellRect {
        CellRect {
            row,
            col,
            width,
            height,
        }
    }

    #[test]
    fn fade_starts_visible_and_ends_full() {
        let d = Duration::from_millis(70);
        assert_eq!(fade_alpha(Duration::ZERO, d), 0.3);
        assert_eq!(fade_alpha(d, d), 1.0);
        assert_eq!(fade_alpha(Duration::from_secs(1), d), 1.0);
        let mid = fade_alpha(Duration::from_millis(35), d);
        assert!(mid > 0.65 && mid < 1.0, "{mid}");
        assert_eq!(scale_alpha(0xff12_3456, 0.5), 0x8012_3456);
        assert_eq!(scale_alpha(0x8012_3456, 1.0), 0x8012_3456);
    }

    #[test]
    fn slide_goes_from_shift_to_zero() {
        let d = Duration::from_millis(120);
        assert_eq!(slide_offset(2.0, Duration::ZERO, d), 2.0);
        assert_eq!(slide_offset(2.0, d, d), 0.0);
        assert_eq!(slide_offset(-1.0, Duration::from_secs(1), d), 0.0);
        let mid = slide_offset(1.0, Duration::from_millis(60), d);
        assert!(mid > 0.0 && mid < 0.5, "{mid}");
    }

    #[test]
    fn touching_floats_share_shadows() {
        let input = (2, rect(5, 10, 40, 3));
        let list = (3, rect(8, 10, 40, 20));
        let preview = (4, rect(5, 50, 40, 23));
        let far = (5, rect(40, 0, 10, 2));
        let groups = group_touching(&[input, list, far, preview]);
        assert_eq!(groups, vec![vec![input, list, preview], vec![far]]);
        assert!(!rect(0, 0, 2, 2).touches(&rect(3, 0, 2, 2)));
    }

    #[test]
    fn chain_merges_groups_in_draw_order() {
        let a = (2, rect(0, 0, 5, 5));
        let b = (3, rect(0, 10, 5, 5));
        let bridge = (4, rect(0, 5, 5, 5));
        let groups = group_touching(&[a, b, bridge]);
        assert_eq!(groups, vec![vec![a, b, bridge]]);
    }

    #[test]
    fn clip_moves_uv_with_position() {
        let inst = Instance {
            pos: [8.0, 2.0],
            size: [20.0, 10.0],
            uv: [100.0, 50.0],
            color: 0,
            kind: 1,
        };
        let c = clip(&inst, [11.0, 0.0, 22.0, 21.0]).unwrap();
        assert_eq!(
            (c.pos, c.size, c.uv),
            ([11.0, 2.0], [11.0, 10.0], [103.0, 50.0])
        );
        assert!(clip(&inst, [30.0, 0.0, 41.0, 21.0]).is_none());
    }
}
