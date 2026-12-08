#[cfg(windows)]
mod dwrite;

use cosmic_text::{CacheKey, SwashContent, SwashImage};

use super::font::Fonts;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Coverage {
    Mask,
    Subpixel,
    Color,
}

pub struct RasterGlyph {
    pub width: u32,
    pub height: u32,
    pub left: i32,
    pub top: i32,
    pub coverage: Coverage,
    pub rgba: Vec<u8>,
}

#[derive(Debug, Clone, Copy)]
pub struct TextParams {
    pub gamma_ratios: [f32; 4],
    pub enhanced_contrast: f32,
    pub grayscale_enhanced_contrast: f32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Antialias {
    Subpixel,
    Grayscale,
}

pub struct Rasterizer {
    #[cfg(windows)]
    dwrite: Option<dwrite::DWrite>,
    #[cfg(not(windows))]
    scale: swash::scale::ScaleContext,
    subpixel: bool,
    params: TextParams,
}

fn default_params() -> TextParams {
    TextParams {
        gamma_ratios: gamma_ratios(1.8),
        enhanced_contrast: 1.0,
        grayscale_enhanced_contrast: 1.0,
    }
}

impl Rasterizer {
    #[cfg(windows)]
    pub fn new(wanted: Antialias, dual_source: bool) -> Self {
        let (dwrite, params, subpixel) = match dwrite::DWrite::new() {
            Ok(dw) => {
                let s = dw.settings;
                log::info!(
                    "DirectWrite: gamma {:.2}, contrast {:.2}/{:.2}, ClearType {:.2}, geometry {}",
                    s.gamma,
                    s.enhanced_contrast,
                    s.grayscale_enhanced_contrast,
                    s.cleartype_level,
                    if s.flat {
                        "flat"
                    } else if s.bgr {
                        "BGR"
                    } else {
                        "RGB"
                    },
                );
                let params = TextParams {
                    gamma_ratios: gamma_ratios(s.gamma),
                    enhanced_contrast: s.enhanced_contrast,
                    grayscale_enhanced_contrast: s.grayscale_enhanced_contrast,
                };
                let subpixel = wanted == Antialias::Subpixel
                    && dual_source
                    && s.cleartype_level > 0.0
                    && !s.flat;
                (Some(dw), params, subpixel)
            }
            Err(err) => {
                log::warn!("DirectWrite unavailable, using swash: {err}");
                (None, default_params(), false)
            }
        };
        log::info!(
            "text antialiasing: {}",
            if subpixel {
                "subpixel (ClearType)"
            } else {
                "grayscale"
            }
        );
        Self {
            dwrite,
            subpixel,
            params,
        }
    }

    #[cfg(not(windows))]
    pub fn new(wanted: Antialias, dual_source: bool) -> Self {
        let subpixel = wanted == Antialias::Subpixel && dual_source;
        log::info!(
            "text antialiasing: {}",
            if subpixel { "subpixel" } else { "grayscale" }
        );
        Self {
            scale: swash::scale::ScaleContext::new(),
            subpixel,
            params: default_params(),
        }
    }

    pub fn params(&self) -> TextParams {
        self.params
    }

    pub fn rasterize(&mut self, fonts: &mut Fonts, key: CacheKey) -> Option<RasterGlyph> {
        #[cfg(windows)]
        if let Some(dw) = &mut self.dwrite {
            match dw.rasterize(&fonts.system, key, self.subpixel) {
                Ok(Some(glyph)) => return glyph,
                Ok(None) => {}
                Err(err) => log::debug!(
                    "DirectWrite: glyph {} not rasterized: {err}",
                    key.glyph_id
                ),
            }
        }
        #[cfg(not(windows))]
        if self.subpixel {
            return glyph(subpixel_image(&mut self.scale, &mut fonts.system, key)?);
        }
        glyph(fonts.swash.get_image_uncached(&mut fonts.system, key)?)
    }
}

#[cfg(not(windows))]
fn subpixel_image(
    scale: &mut swash::scale::ScaleContext,
    fonts: &mut cosmic_text::FontSystem,
    key: CacheKey,
) -> Option<SwashImage> {
    use cosmic_text::{Angle, CacheKeyFlags, Transform};
    use swash::scale::{Render, Source, StrikeWith};
    use swash::zeno::{Format, Vector};

    let font = fonts.get_font(key.font_id, key.font_weight)?;
    let face = font.as_swash();
    let wght = swash::Tag::from_be_bytes(*b"wght");
    let mut builder = scale
        .builder(face)
        .size(f32::from_bits(key.font_size_bits))
        .hint(!key.flags.contains(CacheKeyFlags::DISABLE_HINTING));
    if let Some(axis) = face.variations().find_by_tag(wght) {
        let weight = f32::from(key.font_weight.0).clamp(axis.min_value(), axis.max_value());
        builder = builder.normalized_coords(face.variations().normalized_coords([(wght, weight)]));
    }
    let mut scaler = builder.build();
    let italic = key.flags.contains(CacheKeyFlags::FAKE_ITALIC);
    Render::new(&[
        Source::ColorOutline(0),
        Source::ColorBitmap(StrikeWith::BestFit),
        Source::Outline,
    ])
    .format(Format::Subpixel)
    .offset(Vector::new(key.x_bin.as_float(), key.y_bin.as_float()))
    .transform(italic.then(|| Transform::skew(Angle::from_degrees(14.0), Angle::from_degrees(0.0))))
    .render(&mut scaler, key.glyph_id)
}

fn glyph(image: SwashImage) -> Option<RasterGlyph> {
    let (width, height) = (image.placement.width, image.placement.height);
    if width == 0 || height == 0 {
        return None;
    }
    let (coverage, rgba) = match image.content {
        SwashContent::Mask => (
            Coverage::Mask,
            image
                .data
                .iter()
                .flat_map(|&a| [255, 255, 255, a])
                .collect(),
        ),
        SwashContent::SubpixelMask => (
            Coverage::Subpixel,
            image
                .data
                .as_chunks::<4>()
                .0
                .iter()
                .flat_map(|&[r, g, b, _]| [r, g, b, r.max(g).max(b)])
                .collect(),
        ),
        SwashContent::Color => (Coverage::Color, image.data),
    };
    Some(RasterGlyph {
        width,
        height,
        left: image.placement.left,
        top: image.placement.top,
        coverage,
        rgba,
    })
}

// alpha correction table from Direct2D/DirectWrite, via windows terminal's dwrite.hlsl (MIT)
pub fn gamma_ratios(gamma: f32) -> [f32; 4] {
    const RATIOS: [[f32; 4]; 13] = [
        [0.0000, 0.0000, 0.0000, 0.0000], // 1.0
        [0.0166, -0.0807, 0.2227, -0.0751],
        [0.0350, -0.1760, 0.4325, -0.1370],
        [0.0543, -0.2821, 0.6302, -0.1876],
        [0.0739, -0.3963, 0.8167, -0.2287],
        [0.0933, -0.5161, 0.9926, -0.2616],
        [0.1121, -0.6395, 1.1588, -0.2877],
        [0.1300, -0.7649, 1.3159, -0.3080],
        [0.1469, -0.8911, 1.4644, -0.3234], // 1.8
        [0.1627, -1.0170, 1.6051, -0.3347],
        [0.1773, -1.1420, 1.7385, -0.3426],
        [0.1908, -1.2652, 1.8650, -0.3476],
        [0.2031, -1.3864, 1.9851, -0.3501], // 2.2
    ];
    let index = ((gamma * 10.0).round() as i32).clamp(10, 22) - 10;
    RATIOS[index as usize].map(|r| r / 4.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gamma_ratio_lookup_clamps() {
        assert_eq!(gamma_ratios(1.0), [0.0; 4]);
        assert_eq!(gamma_ratios(1.8)[0], 0.1469 / 4.0);
        assert_eq!(gamma_ratios(5.0), gamma_ratios(2.2));
        assert_eq!(gamma_ratios(0.5), gamma_ratios(1.0));
    }
}
