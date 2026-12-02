//! vtracer with the app's presets, giving paths in the picture's own pixel coordinates.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::time::Duration;

use image::RgbaImage;
use serde::{Deserialize, Serialize};
use visioncortex::{PathSimplifyMode, PointF64};
use vtracer::{ColorImage, ColorMode, Config, Hierarchical};

use crate::error::{Error, Result};

/// Pixels at least this opaque are part of the picture; vtracer has no notion of half transparency.
pub const OPAQUE_FROM: u8 = 128;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Preset {
    #[default]
    Logo,
    Photo,
    Lineart,
    Pixel,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Curve {
    #[default]
    Spline,
    Polygon,
    /// Follow the pixel edges exactly.
    Pixel,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(default)]
pub struct TraceSettings {
    pub preset: Preset,
    /// Patches smaller than this many pixels on a side are dropped.
    pub speckle: u32,
    /// Significant bits per colour channel.
    pub color_precision: u8,
    /// Colour distance between stacked layers.
    pub layer_difference: u32,
    /// Degrees; sharper turns than this stay corners.
    pub corner_threshold: u32,
    pub curve: Curve,
    /// Line art: darker than this (over white) is ink.
    pub threshold: u8,
}

impl Default for TraceSettings {
    fn default() -> Self {
        Self::preset(Preset::Logo)
    }
}

impl TraceSettings {
    pub fn preset(preset: Preset) -> Self {
        // Logo: what the previous app (1.0.3) used. Photo: vtracer's own photo preset.
        let base = Self {
            preset,
            speckle: 4,
            color_precision: 6,
            layer_difference: 16,
            corner_threshold: 60,
            curve: Curve::Spline,
            threshold: 128,
        };
        match preset {
            Preset::Logo | Preset::Lineart => base,
            Preset::Photo => Self { speckle: 10, color_precision: 8, layer_difference: 48, corner_threshold: 180, ..base },
            Preset::Pixel => Self { speckle: 0, color_precision: 8, layer_difference: 0, curve: Curve::Pixel, ..base },
        }
    }

    /// Values from the UI or a settings file, brought into range.
    pub fn clamped(mut self) -> Self {
        self.speckle = self.speckle.min(100);
        self.color_precision = self.color_precision.clamp(1, 8);
        self.layer_difference = self.layer_difference.min(128);
        self.corner_threshold = self.corner_threshold.min(180);
        self
    }

    /// The same look on a copy of the picture scaled by `scale` (the preview).
    pub fn scaled(mut self, scale: f64) -> Self {
        if scale < 1.0 && self.speckle > 0 {
            self.speckle = ((f64::from(self.speckle) * scale).round() as u32).max(1);
        }
        self
    }

    fn config(&self, color_mode: ColorMode) -> Config {
        Config {
            color_mode,
            hierarchical: Hierarchical::Stacked,
            mode: match self.curve {
                Curve::Spline => PathSimplifyMode::Spline,
                Curve::Polygon => PathSimplifyMode::Polygon,
                Curve::Pixel => PathSimplifyMode::None,
            },
            filter_speckle: self.speckle as usize,
            color_precision: i32::from(self.color_precision),
            layer_difference: self.layer_difference as i32,
            corner_threshold: self.corner_threshold as i32,
            length_threshold: 4.0,
            max_iterations: 10,
            // vtracer's 45 degrees pinches thin strokes where splines join (about 2% of a 5 px line
            // lost); line art splices at 20.
            splice_threshold: if self.preset == Preset::Lineart { 20 } else { 45 },
            path_precision: Some(3),
        }
    }
}

/// One filled SVG path. `d` is relative to the translation (`x`, `y`).
#[derive(Debug, Clone, PartialEq)]
pub struct Path {
    pub d: String,
    pub fill: [u8; 3],
    pub x: f64,
    pub y: f64,
    pub even_odd: bool,
}

fn run(image: ColorImage, config: Config, shift: f64) -> Result<Vec<Path>> {
    let svg = vtracer::convert(image, config).map_err(Error::read)?;
    Ok(svg
        .paths
        .iter()
        .filter_map(|p| {
            let (d, offset) = p.path.to_svg_string(true, PointF64::default(), svg.path_precision);
            // vtracer can write a lone move ("M0,0 Z") that fills nothing.
            let drawn = d.contains(['L', 'C']);
            let fill = [p.color.r, p.color.g, p.color.b];
            drawn.then_some(Path { d, fill, x: offset.x + shift, y: offset.y + shift, even_odd: false })
        })
        .collect())
}

fn ink(pixel: [u8; 4], threshold: u8) -> bool {
    let [r, g, b, a] = pixel.map(u32::from);
    let luma = (299 * r + 587 * g + 114 * b) / 1000;
    let over_white = (luma * a + 255 * (255 - a)) / 255;
    over_white < u32::from(threshold)
}

/// Traces running on their own threads, abandoned ones included.
static RUNNING: AtomicUsize = AtomicUsize::new(0);
/// The one in use and two that were given up (a preview and a cancelled conversion can both be
/// finishing): abandoned traces must not pile up.
const MAX_RUNNING: usize = 3;

struct Slot;

impl Drop for Slot {
    fn drop(&mut self) {
        RUNNING.fetch_sub(1, Ordering::SeqCst);
    }
}

/// `trace` that gives up (`None`) as soon as `stop` says so. vtracer cannot be interrupted and a
/// noisy picture can take it half a minute, so it runs on its own thread; an abandoned trace
/// finishes in the background and its result is dropped.
pub fn trace_unless(image: RgbaImage, settings: TraceSettings, stop: &dyn Fn() -> bool) -> Result<Option<Vec<Path>>> {
    while RUNNING.fetch_update(Ordering::SeqCst, Ordering::SeqCst, |n| (n < MAX_RUNNING).then_some(n + 1)).is_err() {
        if stop() {
            return Ok(None);
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    let slot = Slot;
    let (send, receive) = mpsc::channel();
    std::thread::spawn(move || {
        let _slot = slot;
        let _ = send.send(trace(&image, &settings));
    });
    loop {
        match receive.recv_timeout(Duration::from_millis(50)) {
            Ok(result) => return result.map(Some),
            Err(RecvTimeoutError::Timeout) if stop() => return Ok(None),
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => return Err(Error::read("the tracer stopped")),
        }
    }
}

/// Trace a picture. Transparent parts stay empty; a fully transparent picture gives no paths.
pub fn trace(image: &RgbaImage, settings: &TraceSettings) -> Result<Vec<Path>> {
    let (width, height) = (image.width() as usize, image.height() as usize);
    if width == 0 || height == 0 {
        return Ok(Vec::new());
    }

    if settings.preset == Preset::Lineart {
        let mut any = false;
        let mut pixels = Vec::with_capacity(width * height * 4);
        for p in image.pixels() {
            let black = ink(p.0, settings.threshold);
            any |= black;
            let v = if black { 0 } else { 255 };
            pixels.extend_from_slice(&[v, v, v, 255]);
        }
        return match any {
            true => run(ColorImage { pixels, width, height }, settings.config(ColorMode::Binary), 0.0),
            false => Ok(Vec::new()),
        };
    }

    let transparent = image.pixels().any(|p| p.0[3] < OPAQUE_FROM);
    if transparent && image.pixels().all(|p| p.0[3] < OPAQUE_FROM) {
        return Ok(Vec::new());
    }
    // vtracer only leaves transparency empty when much of a few sampled rows is transparent. A
    // transparent one-pixel border always makes it do so; the paths are shifted back by it.
    let pad = usize::from(transparent);
    let (padded_width, padded_height) = (width + 2 * pad, height + 2 * pad);
    let mut pixels = vec![0u8; padded_width * padded_height * 4];
    for (x, y, p) in image.enumerate_pixels() {
        if p.0[3] >= OPAQUE_FROM {
            let at = ((y as usize + pad) * padded_width + x as usize + pad) * 4;
            pixels[at..at + 4].copy_from_slice(&[p.0[0], p.0[1], p.0[2], 255]);
        }
    }
    run(
        ColorImage { pixels, width: padded_width, height: padded_height },
        settings.config(ColorMode::Color),
        -(pad as f64),
    )
}
