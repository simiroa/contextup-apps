//! Finding the page in a photo.
//!
//! 1.0.3 took the largest outline of a full-size Canny image and gave up unless it simplified
//! to exactly four points, so a broken edge or a sticky note decided the result. Here several
//! methods propose quadrilaterals on a small copy (edge outlines, bright regions, straight
//! lines), each is scored by how much of its four sides is a real edge, and the best one is
//! refined on a larger copy.

use image::{GrayImage, ImageBuffer, Luma, RgbImage};
use imageproc::contours::find_contours;
use imageproc::contrast::{otsu_level, threshold, ThresholdType};
use imageproc::distance_transform::Norm;
use imageproc::edges::canny;
use imageproc::geometry::{approximate_polygon_dp, arc_length, convex_hull};
use imageproc::gradients::{horizontal_sobel, vertical_sobel};
use imageproc::morphology;
use imageproc::point::Point as Pixel;
use imageproc::region_labelling::{connected_components, Connectivity};
use rayon::prelude::*;

use super::geometry::{self, Point, Quad};

/// Long side of the copy the candidates are searched on.
const WORK_SIDE: u32 = 900;
/// Long side of the copy the winner's corners are refined on.
const REFINE_SIDE: u32 = 2200;
/// A page smaller than this share of the picture is not taken for the page.
const MIN_AREA: f64 = 0.09;

#[derive(Debug, Clone, Copy)]
pub struct Detection {
    /// Normalized corners; `geometry::FALLBACK` when nothing was found.
    pub corners: Quad,
    pub found: bool,
}

fn shrink(image: &RgbImage, side: u32) -> RgbImage {
    let (w, h) = image.dimensions();
    if w.max(h) <= side {
        return image.clone();
    }
    let ratio = f64::from(side) / f64::from(w.max(h));
    let size = |v: u32| ((f64::from(v) * ratio).round() as u32).max(1);
    image::imageops::thumbnail(image, size(w), size(h))
}

fn luminance(image: &RgbImage) -> GrayImage {
    image::imageops::grayscale(image)
}

/// The lowest channel: high on white paper, low on coloured surfaces of the same brightness.
fn whiteness(image: &RgbImage) -> GrayImage {
    GrayImage::from_fn(image.width(), image.height(), |x, y| {
        let p = image.get_pixel(x, y).0;
        Luma([p[0].min(p[1]).min(p[2])])
    })
}

/// 255 for a grey pixel, lower the more colourful it is. Unlike brightness, it does not
/// change when a shadow falls across the paper.
fn neutrality(image: &RgbImage) -> GrayImage {
    GrayImage::from_fn(image.width(), image.height(), |x, y| {
        let p = image.get_pixel(x, y).0;
        let (low, high) = (p[0].min(p[1]).min(p[2]), p[0].max(p[1]).max(p[2]));
        // Near black the ratio is noise.
        let saturation = if high < 40 { 0 } else { u32::from(high - low) * 255 / u32::from(high) };
        Luma([255 - saturation as u8])
    })
}

/// The small copy and what scoring reads from it.
struct Maps {
    width: u32,
    height: u32,
    gray: GrayImage,
    neutral: GrayImage,
    gx: ImageBuffer<Luma<i16>, Vec<i16>>,
    gy: ImageBuffer<Luma<i16>, Vec<i16>>,
    /// Heavily blurred, to ask which side of an edge is brighter without texture deciding it.
    soft: GrayImage,
    colour: RgbImage,
}

type Colour = [f64; 3];

fn alike(a: Colour, b: Colour) -> bool {
    (0..3).map(|c| (a[c] - b[c]).powi(2)).sum::<f64>() < 24.0 * 24.0
}

/// Sobel response of a real edge on the small copy; a brightness step of about 10.
const EDGE_MIN: f64 = 28.0;

/// A separable gaussian on all cores (imageproc's runs on one).
fn blur(image: &GrayImage, sigma: f32) -> GrayImage {
    let radius = (2.0 * sigma).ceil() as isize;
    let mut kernel: Vec<f32> = (-radius..=radius).map(|i| (-((i * i) as f32) / (2.0 * sigma * sigma)).exp()).collect();
    let sum: f32 = kernel.iter().sum();
    kernel.iter_mut().for_each(|k| *k /= sum);
    let (w, h) = (image.width() as usize, image.height() as usize);
    let source = image.as_raw();
    let mut across = vec![0.0f32; w * h];
    across.par_chunks_mut(w).enumerate().for_each(|(y, row)| {
        for (x, value) in row.iter_mut().enumerate() {
            *value = kernel
                .iter()
                .enumerate()
                .map(|(i, k)| k * f32::from(source[y * w + (x as isize + i as isize - radius).clamp(0, w as isize - 1) as usize]))
                .sum();
        }
    });
    let mut out = GrayImage::new(image.width(), image.height());
    out.par_chunks_mut(w).enumerate().for_each(|(y, row)| {
        for (x, value) in row.iter_mut().enumerate() {
            let sum: f32 = kernel
                .iter()
                .enumerate()
                .map(|(i, k)| k * across[(y as isize + i as isize - radius).clamp(0, h as isize - 1) as usize * w + x])
                .sum();
            *value = sum.round() as u8;
        }
    });
    out
}

impl Maps {
    fn new(work: &RgbImage) -> Self {
        let gray = luminance(work);
        let ((gx, gy), (soft, neutral)) = rayon::join(
            || {
                let blurred = blur(&gray, 1.2);
                rayon::join(|| horizontal_sobel(&blurred), || vertical_sobel(&blurred))
            },
            || rayon::join(|| blur(&gray, 2.5), || neutrality(work)),
        );
        Self { width: work.width(), height: work.height(), gx, gy, soft, neutral, gray, colour: work.clone() }
    }

    /// The colour around `p`, or `None` outside the picture.
    fn colour_at(&self, p: Point) -> Option<Colour> {
        if !(0.0..=f64::from(self.width - 1)).contains(&p[0]) || !(0.0..=f64::from(self.height - 1)).contains(&p[1]) {
            return None;
        }
        let mut sum = [0.0; 3];
        for [dx, dy] in [[0.0, 0.0], [-2.0, 0.0], [2.0, 0.0], [0.0, -2.0], [0.0, 2.0]] {
            let (x, y) = self.clamp([p[0] + dx, p[1] + dy]);
            for (total, value) in sum.iter_mut().zip(self.colour.get_pixel(x, y).0) {
                *total += f64::from(value) / 5.0;
            }
        }
        Some(sum)
    }

    /// 1 when each side separates the page from something else. It drops when a side reaches out
    /// over the background (the band just inside it is not page coloured and matches what lies
    /// beyond the neighbouring sides at those corners), or stops short of the page's edge (the
    /// same colour continues on its other side).
    fn bands(&self, quad: &Quad, paper: Colour) -> f64 {
        const SAMPLES: usize = 12;
        let shortest = (0..4).map(|i| geometry::distance(quad[i], quad[(i + 1) % 4])).fold(f64::MAX, f64::min);
        let depth = (shortest * 0.03).clamp(6.0, 20.0);
        let band = |i: usize, offset: f64| {
            let (a, b) = (quad[i], quad[(i + 1) % 4]);
            let length = geometry::distance(a, b);
            let inward = [-(b[1] - a[1]) / length, (b[0] - a[0]) / length];
            (0..SAMPLES).map(move |k| {
                let t = 0.1 + 0.8 * (k as f64 + 0.5) / SAMPLES as f64;
                // The lightest of three depths: paper between the lines of text, not the ink.
                [0.7, 1.0, 1.4]
                    .into_iter()
                    .filter_map(|d| {
                        let p = [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t];
                        self.colour_at([p[0] + inward[0] * offset * d, p[1] + inward[1] * offset * d])
                    })
                    .max_by(|x, y| x.iter().sum::<f64>().total_cmp(&y.iter().sum()))
            })
        };
        let outside: [Vec<Option<Colour>>; 4] = std::array::from_fn(|i| band(i, -depth).collect());
        let mut factor = 1.0;
        for (i, beyond) in outside.iter().enumerate() {
            // Only the halves next to this side's corners: light and shadow change across a photo.
            let around = || outside[(i + 3) % 4][SAMPLES / 2..].iter().chain(&outside[(i + 1) % 4][..SAMPLES / 2]).flatten();
            let within: Vec<Option<Colour>> = band(i, depth).collect();
            let over_background = within.iter().flatten().filter(|&&c| !alike(c, paper) && around().any(|&o| alike(c, o))).count();
            // Compared point by point, so a shadow across the photo does not matter.
            let paper_beyond = within.iter().zip(beyond).filter(|(&a, &b)| matches!((a, b), (Some(a), Some(b)) if alike(a, b))).count();
            factor *= (1.0 - 0.5 * over_background as f64 / SAMPLES as f64) * (1.0 - 0.6 * paper_beyond as f64 / SAMPLES as f64);
        }
        factor
    }

    fn clamp(&self, p: Point) -> (u32, u32) {
        (p[0].round().clamp(0.0, f64::from(self.width - 1)) as u32, p[1].round().clamp(0.0, f64::from(self.height - 1)) as u32)
    }

    fn gradient(&self, p: Point) -> Point {
        let (x, y) = self.clamp(p);
        [f64::from(self.gx.get_pixel(x, y).0[0]), f64::from(self.gy.get_pixel(x, y).0[0])]
    }

    fn on_border(&self, a: Point, b: Point) -> bool {
        const NEAR: f64 = 3.0;
        let (w, h) = (f64::from(self.width), f64::from(self.height));
        (a[0] <= NEAR && b[0] <= NEAR)
            || (a[1] <= NEAR && b[1] <= NEAR)
            || (a[0] >= w - 1.0 - NEAR && b[0] >= w - 1.0 - NEAR)
            || (a[1] >= h - 1.0 - NEAR && b[1] >= h - 1.0 - NEAR)
    }

    /// Cheap shape checks, done before any pixel is read.
    fn plausible(&self, quad: &Quad) -> Option<f64> {
        let min_side = f64::from(self.width.min(self.height)) * 0.12;
        let share = geometry::area(quad) / (f64::from(self.width) * f64::from(self.height));
        if !(MIN_AREA..=1.001).contains(&share) || !geometry::is_upright_convex(quad) {
            return None;
        }
        for i in 0..4 {
            let (previous, corner, next) = (quad[(i + 3) % 4], quad[i], quad[(i + 1) % 4]);
            let a = [previous[0] - corner[0], previous[1] - corner[1]];
            let b = [next[0] - corner[0], next[1] - corner[1]];
            let (la, lb) = (a[0].hypot(a[1]), b[0].hypot(b[1]));
            if lb < min_side {
                return None;
            }
            // Interior angles between 45 and 135 degrees.
            if ((a[0] * b[0] + a[1] * b[1]) / (la * lb)).abs() > 0.708 {
                return None;
            }
        }
        Some(share)
    }

    /// How convincing `quad` is as the outline of a page; `None` when it is not one, or when it
    /// cannot score more than `floor`.
    fn score(&self, quad: &Quad, floor: f64) -> Option<f64> {
        const SAMPLES: usize = 40;
        // Samples at each end of a side that tell whether the edge reaches the corner.
        const END: usize = 6;
        let share = self.plausible(quad)?;
        let (mut total, mut worst) = (0.0f64, 1.0f64);
        let (mut brighter_inside, mut edges, mut border_sides) = (0usize, 0usize, 0);
        let mut bare_ends = 0;
        for i in 0..4 {
            let (a, b) = (quad[i], quad[(i + 1) % 4]);
            let length = geometry::distance(a, b);
            // Points into the quad for the clockwise order.
            let inward = [-(b[1] - a[1]) / length, (b[0] - a[0]) / length];
            let support = if self.on_border(a, b) {
                border_sides += 1;
                0.45
            } else {
                // +1 where the inside is lighter, -1 where it is darker, 0 where there is no edge.
                let mut hits = [0i8; SAMPLES];
                for (k, hit) in hits.iter_mut().enumerate() {
                    let t = 0.04 + 0.92 * (k as f64 + 0.5) / SAMPLES as f64;
                    let p = [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t];
                    let at = |d: f64| [p[0] + inward[0] * d, p[1] + inward[1] * d];
                    // The strongest gradient across the side within two pixels of it.
                    let mut best = 0.0f64;
                    for offset in -2..=2 {
                        let g = self.gradient(at(f64::from(offset)));
                        let across = g[0] * inward[0] + g[1] * inward[1];
                        if across.abs() >= 0.85 * g[0].hypot(g[1]) && across.abs() > best.abs() {
                            best = across;
                        }
                    }
                    if best.abs() < EDGE_MIN {
                        continue;
                    }
                    let level = |d: f64| {
                        let (x, y) = self.clamp(at(d));
                        f64::from(self.soft.get_pixel(x, y).0[0])
                    };
                    let step = level(5.0) - level(-5.0);
                    if step.abs() >= 8.0 && step.signum() == best.signum() {
                        *hit = if best > 0.0 { 1 } else { -1 };
                    }
                }
                let lighter = hits.iter().filter(|&&h| h > 0).count();
                let darker = hits.iter().filter(|&&h| h < 0).count();
                brighter_inside += lighter;
                edges += lighter + darker;
                // One side of a page keeps the same polarity; texture does not.
                let polarity = if lighter >= darker { 1 } else { -1 };
                // A quad stretched past the page has no edge where its sides meet.
                for end in [&hits[..END], &hits[SAMPLES - END..]] {
                    if end.iter().filter(|&&h| h == polarity).count() < 2 {
                        bare_ends += 1;
                    }
                }
                lighter.max(darker) as f64 / SAMPLES as f64
            };
            // A side that is nearly all edge counts as whole, so that among well supported
            // outlines the size decides: a header bar or a shadow line must not win by being crisper.
            let support = f64::min(1.0, support / 0.9);
            total += support;
            worst = worst.min(support);
        }
        let mean = total / 4.0;
        if mean < 0.58 || worst < 0.24 || border_sides > 2 {
            return None;
        }

        // How grey the inside is: a coloured folder around the page must lose to the page. The
        // lower quartile, so that a coloured header or stamp on the page does not count.
        let to_quad = geometry::homography([[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]], *quad)?;
        let mut inside = [0u8; 49];
        let mut channels = [[0u8; 49]; 3];
        for (i, value) in inside.iter_mut().enumerate() {
            let p = geometry::project(&to_quad, [((i % 7) as f64 + 0.5) / 7.0, ((i / 7) as f64 + 0.5) / 7.0]);
            let (x, y) = self.clamp(p);
            *value = self.neutral.get_pixel(x, y).0[0];
            for (channel, &v) in channels.iter_mut().zip(&self.colour.get_pixel(x, y).0) {
                channel[i] = v;
            }
        }
        inside.sort_unstable();
        let paper = f64::from(inside[12]) / 255.0;
        // The page's own colour: the median, which text does not move.
        let page_colour: Colour = channels.map(|mut channel| {
            channel.sort_unstable();
            f64::from(channel[24])
        });
        let polarity = if edges == 0 { 0.5 } else { brighter_inside as f64 / edges as f64 };

        let edges_only = mean
            * (0.5 + 0.5 * worst)
            * (0.35 + 0.65 * share.sqrt())
            * (0.92 + 0.08 * polarity)
            * (0.4 + 0.6 * paper * paper)
            * 0.93f64.powi(bare_ends);
        // `bands` is at most 1 and costs the most, so it is only read when it can matter.
        if edges_only <= floor {
            return None;
        }
        Some(edges_only * self.bands(quad, page_colour)).filter(|&score| score > floor)
    }
}

/// A slid outline must be clearly better than any proposed one: a sliver of background beside
/// the page scores about the same as the page.
const WORTH_MOVING: f64 = 0.012;

/// Slide each side along its two neighbours and keep the best place, which finds an edge that
/// no candidate proposed (a faint one beside a crisper line inside the page).
fn slide_sides(maps: &Maps, score: f64, quad: Quad) -> (f64, Quad) {
    let (w, h) = (f64::from(maps.width - 1), f64::from(maps.height - 1));
    let mut best = (score, quad);
    for _ in 0..2 {
        for i in 0..4 {
            let q = best.1;
            // The two corners of side `i`, and the way each moves outwards along its other side.
            let ends = [(i, (i + 3) % 4), ((i + 1) % 4, (i + 2) % 4)].map(|(corner, from)| {
                let length = geometry::distance(q[from], q[corner]);
                (corner, [(q[corner][0] - q[from][0]) / length, (q[corner][1] - q[from][1]) / length], length)
            });
            let reach = (ends[0].2.min(ends[1].2) * 0.25) as i32;
            let mut moved_to = None;
            let mut floor = best.0 + WORTH_MOVING;
            for step in (-reach..=reach).step_by(2) {
                let mut moved = q;
                for (corner, outwards, _) in ends {
                    moved[corner] = [
                        (q[corner][0] + outwards[0] * f64::from(step)).clamp(0.0, w),
                        (q[corner][1] + outwards[1] * f64::from(step)).clamp(0.0, h),
                    ];
                }
                if let Some(score) = maps.score(&moved, floor) {
                    floor = score;
                    moved_to = Some((score, moved));
                }
            }
            if let Some(found) = moved_to {
                best = found;
            }
        }
    }
    best
}

/// The largest quadrilateral whose corners are corners of the (simplified) hull.
fn quad_from_hull(points: Vec<Pixel<i32>>) -> Option<Quad> {
    let hull = convex_hull(points);
    if hull.len() < 4 {
        return None;
    }
    let mut epsilon = (0.006 * arc_length(&hull, true)).max(1.0);
    let mut polygon = approximate_polygon_dp(&hull, epsilon, true);
    while polygon.len() > 16 {
        epsilon *= 1.4;
        polygon = approximate_polygon_dp(&hull, epsilon, true);
    }
    let p: Vec<Point> = polygon.iter().map(|p| [f64::from(p.x), f64::from(p.y)]).collect();
    let n = p.len();
    let mut best: Option<(f64, Quad)> = None;
    for i in 0..n {
        for j in i + 1..n {
            for k in j + 1..n {
                for l in k + 1..n {
                    let quad = [p[i], p[j], p[k], p[l]];
                    let size = geometry::area(&quad).abs();
                    if best.is_none_or(|(b, _)| size > b) {
                        best = Some((size, quad));
                    }
                }
            }
        }
    }
    best.map(|(_, quad)| geometry::order(quad))
}

fn outline_candidates(edges: &GrayImage, out: &mut Vec<Quad>) {
    // One dilation joins the small gaps Canny leaves; the borders of the holes are then page
    // interiors even when the desk's own lines touch the page.
    let thick = morphology::dilate(edges, Norm::LInf, 1);
    let min_box = MIN_AREA * f64::from(edges.width()) * f64::from(edges.height());
    for contour in find_contours::<i32>(&thick) {
        let xs = contour.points.iter().map(|p| p.x);
        let ys = contour.points.iter().map(|p| p.y);
        let width = xs.clone().max().unwrap_or(0) - xs.min().unwrap_or(0);
        let height = ys.clone().max().unwrap_or(0) - ys.min().unwrap_or(0);
        if f64::from(width) * f64::from(height) >= min_box {
            out.extend(quad_from_hull(contour.points));
        }
    }
}

fn region_candidates(channel: &GrayImage, out: &mut Vec<Quad>) {
    let mask = threshold(channel, otsu_level(channel), ThresholdType::Binary);
    // Close over the text, then open to cut thin bridges to a bright background.
    let mask = morphology::open(&morphology::close(&mask, Norm::LInf, 3), Norm::LInf, 3);
    let labels = connected_components(&mask, Connectivity::Eight, Luma([0u8]));
    let (w, h) = labels.dimensions();
    let mut sizes = std::collections::HashMap::<u32, u32>::new();
    for p in labels.pixels().filter(|p| p.0[0] != 0) {
        *sizes.entry(p.0[0]).or_default() += 1;
    }
    let mut large: Vec<(u32, u32)> = sizes.into_iter().filter(|&(_, n)| f64::from(n) >= MIN_AREA * f64::from(w * h)).collect();
    large.sort_by_key(|&(label, n)| (std::cmp::Reverse(n), label));
    for &(label, _) in large.iter().take(3) {
        let inside = |x: u32, y: u32| labels.get_pixel(x, y).0[0] == label;
        let mut border = Vec::new();
        for y in 0..h {
            for x in 0..w {
                let edge = x == 0 || y == 0 || x == w - 1 || y == h - 1;
                if inside(x, y) && (edge || !inside(x - 1, y) || !inside(x + 1, y) || !inside(x, y - 1) || !inside(x, y + 1)) {
                    border.push(Pixel::new(x as i32, y as i32));
                }
            }
        }
        out.extend(quad_from_hull(border));
    }
}

/// `x*cos(theta) + y*sin(theta) = rho`, theta in whole degrees 0..180.
#[derive(Clone, Copy)]
struct Line {
    degrees: f64,
    rho: f64,
}

impl Line {
    fn normal(&self) -> Point {
        let t = self.degrees.to_radians();
        [t.cos(), t.sin()]
    }

    fn intersect(&self, other: &Line) -> Option<Point> {
        let (a, b) = (self.normal(), other.normal());
        let det = a[0] * b[1] - a[1] * b[0];
        (det.abs() > 1e-6).then(|| [(self.rho * b[1] - a[1] * other.rho) / det, (a[0] * other.rho - self.rho * b[0]) / det])
    }

    /// The point of the line nearest to `p`.
    fn foot(&self, p: Point) -> Point {
        let n = self.normal();
        let d = self.rho - (p[0] * n[0] + p[1] * n[1]);
        [p[0] + n[0] * d, p[1] + n[1] * d]
    }
}

/// The angle between two undirected lines, 0..=90 degrees.
fn angle_between(a: f64, b: f64) -> f64 {
    let d = (a - b).rem_euclid(180.0);
    d.min(180.0 - d)
}

/// Hough transform where each edge pixel only votes for lines across its own gradient.
fn straight_lines(edges: &GrayImage, maps: &Maps) -> Vec<Line> {
    const KEEP: usize = 32;
    const STEP: f64 = 2.0;
    let diagonal = f64::from(edges.width()).hypot(f64::from(edges.height()));
    let bins = (2.0 * diagonal / STEP) as usize + 2;
    let mut votes = vec![0u32; 180 * bins];
    let directions: Vec<Point> = (0..180).map(|d| [f64::from(d).to_radians().cos(), f64::from(d).to_radians().sin()]).collect();
    for (x, y, p) in edges.enumerate_pixels() {
        if p.0[0] == 0 {
            continue;
        }
        let g = maps.gradient([f64::from(x), f64::from(y)]);
        let degrees = g[1].atan2(g[0]).to_degrees().round() as i32;
        for offset in -3..=3 {
            let d = (degrees + offset).rem_euclid(180) as usize;
            let rho = f64::from(x) * directions[d][0] + f64::from(y) * directions[d][1];
            votes[d * bins + ((rho + diagonal) / STEP) as usize] += 1;
        }
    }
    let enough = edges.width().min(edges.height()) / 10;
    let mut peaks: Vec<(u32, usize)> = votes.iter().enumerate().filter(|(_, &v)| v >= enough).map(|(i, &v)| (v, i)).collect();
    peaks.sort_by_key(|&(v, i)| (std::cmp::Reverse(v), i));
    let mut lines: Vec<Line> = Vec::new();
    for (_, index) in peaks {
        let line = Line { degrees: (index / bins) as f64, rho: (index % bins) as f64 * STEP - diagonal + STEP / 2.0 };
        let duplicate = lines.iter().any(|other| {
            // Across 0/180 degrees the same line has the opposite rho.
            let flipped = (line.degrees - other.degrees).abs() > 90.0;
            let other_rho = if flipped { -other.rho } else { other.rho };
            angle_between(line.degrees, other.degrees) < 7.0 && (line.rho - other_rho).abs() < 12.0
        });
        if !duplicate {
            lines.push(line);
            if lines.len() == KEEP {
                break;
            }
        }
    }
    lines
}

/// Every quadrilateral made of two roughly parallel lines crossed by two others.
fn line_candidates(edges: &GrayImage, maps: &Maps, out: &mut Vec<Quad>) {
    let (w, h) = (f64::from(maps.width), f64::from(maps.height));
    let mut lines = straight_lines(edges, maps);
    // The picture's own edges, for a page that runs out of the frame.
    lines.extend([
        Line { degrees: 0.0, rho: 1.0 },
        Line { degrees: 0.0, rho: w - 2.0 },
        Line { degrees: 90.0, rho: 1.0 },
        Line { degrees: 90.0, rho: h - 2.0 },
    ]);
    let centre = [w / 2.0, h / 2.0];
    let apart = w.min(h) * 0.2;
    let mut pairs: Vec<(usize, usize, f64)> = Vec::new();
    for i in 0..lines.len() {
        for j in i + 1..lines.len() {
            let (a, b) = (lines[i], lines[j]);
            if angle_between(a.degrees, b.degrees) < 35.0 && geometry::distance(a.foot(centre), b.foot(centre)) >= apart {
                let mut other = b.degrees;
                if (other - a.degrees).abs() > 90.0 {
                    other += if other < a.degrees { 180.0 } else { -180.0 };
                }
                pairs.push((i, j, ((a.degrees + other) / 2.0).rem_euclid(180.0)));
            }
        }
    }
    let inside = |p: &Point| p[0] >= -0.02 * w && p[0] <= 1.02 * w && p[1] >= -0.02 * h && p[1] <= 1.02 * h;
    for (n, &(a, b, first)) in pairs.iter().enumerate() {
        for &(c, d, second) in &pairs[n + 1..] {
            if angle_between(first, second) < 50.0 {
                continue;
            }
            let corners = [(a, c), (a, d), (b, d), (b, c)].map(|(x, y)| lines[x].intersect(&lines[y]));
            let [Some(p), Some(q), Some(r), Some(s)] = corners else { continue };
            let quad = [p, q, r, s];
            if quad.iter().all(inside) {
                let quad = geometry::order(quad.map(|p| [p[0].clamp(0.0, w - 1.0), p[1].clamp(0.0, h - 1.0)]));
                if maps.plausible(&quad).is_some() {
                    out.push(quad);
                }
            }
        }
    }
}

// ------------------------------------------------------------------------- refinement

fn bilinear(image: &GrayImage, p: Point) -> f64 {
    let x = p[0].clamp(0.0, f64::from(image.width() - 1));
    let y = p[1].clamp(0.0, f64::from(image.height() - 1));
    let (x0, y0) = (x as u32, y as u32);
    let (x1, y1) = ((x0 + 1).min(image.width() - 1), (y0 + 1).min(image.height() - 1));
    let (tx, ty) = (x - f64::from(x0), y - f64::from(y0));
    let at = |x, y| f64::from(image.get_pixel(x, y).0[0]);
    let top = at(x0, y0) + (at(x1, y0) - at(x0, y0)) * tx;
    let bottom = at(x0, y1) + (at(x1, y1) - at(x0, y1)) * tx;
    top + (bottom - top) * ty
}

/// A fitted line as a point on it and its unit direction.
struct Fit {
    at: Point,
    along: Point,
}

impl Fit {
    fn off(&self, p: Point) -> f64 {
        ((p[0] - self.at[0]) * self.along[1] - (p[1] - self.at[1]) * self.along[0]).abs()
    }

    fn intersect(&self, other: &Fit) -> Option<Point> {
        let det = self.along[0] * other.along[1] - self.along[1] * other.along[0];
        if det.abs() < 1e-6 {
            return None;
        }
        let t = ((other.at[0] - self.at[0]) * other.along[1] - (other.at[1] - self.at[1]) * other.along[0]) / det;
        Some([self.at[0] + self.along[0] * t, self.at[1] + self.along[1] * t])
    }

    /// Total least squares.
    fn through(points: &[Point]) -> Fit {
        let n = points.len() as f64;
        let mean = points.iter().fold([0.0, 0.0], |m, p| [m[0] + p[0] / n, m[1] + p[1] / n]);
        let (mut xx, mut xy, mut yy) = (0.0, 0.0, 0.0);
        for p in points {
            let (dx, dy) = (p[0] - mean[0], p[1] - mean[1]);
            xx += dx * dx;
            xy += dx * dy;
            yy += dy * dy;
        }
        let angle = 0.5 * (2.0 * xy).atan2(xx - yy);
        Fit { at: mean, along: [angle.cos(), angle.sin()] }
    }

    /// The line most points agree on (a deterministic RANSAC), so fingers and cables over part
    /// of a side do not bend it.
    fn robust(points: &[Point], needed: usize) -> Option<Fit> {
        const NEAR: f64 = 1.6;
        let n = points.len();
        if n < needed {
            return None;
        }
        let mut best: Vec<Point> = Vec::new();
        for k in 0..200 {
            let (i, j) = ((k * 7919) % n, (k * 104_729 + 13) % n);
            let span = geometry::distance(points[i], points[j]);
            if span < 4.0 {
                continue;
            }
            let along = [(points[j][0] - points[i][0]) / span, (points[j][1] - points[i][1]) / span];
            let line = Fit { at: points[i], along };
            let close: Vec<Point> = points.iter().copied().filter(|&p| line.off(p) <= NEAR).collect();
            if close.len() > best.len() {
                best = close;
            }
        }
        (best.len() >= needed).then(|| Fit::through(&best))
    }
}

/// Move each side onto the strongest edge near it, and the corners to where the sides cross.
fn refine(large: &RgbImage, corners: Quad) -> Quad {
    const SAMPLES: usize = 80;
    let (w, h) = (f64::from(large.width()), f64::from(large.height()));
    let gray = luminance(large);
    // Corner positions are measured between pixels; the field is indexed by pixel centres.
    let quad = geometry::scale(corners, w, h).map(|p| [p[0] - 0.5, p[1] - 0.5]);
    let reach = (w.hypot(h) * 0.007).max(5.0).round() as i32;

    let sides: [Option<Fit>; 4] = std::array::from_fn(|i| {
        let (a, b) = (quad[i], quad[(i + 1) % 4]);
        let length = geometry::distance(a, b);
        let inward = [-(b[1] - a[1]) / length, (b[0] - a[0]) / length];
        let along = [(b[0] - a[0]) / length, (b[1] - a[1]) / length];
        let mut profiles = Vec::with_capacity(SAMPLES);
        for k in 0..SAMPLES {
            let t = 0.04 + 0.92 * (k as f64 + 0.5) / SAMPLES as f64;
            let p = [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t];
            // Averaged along the side, which quietens noise without softening the step across it.
            let value = |s: f64| {
                let q = [p[0] + inward[0] * s, p[1] + inward[1] * s];
                [-2.0, -1.0, 0.0, 1.0, 2.0].iter().map(|d| bilinear(&gray, [q[0] + along[0] * d, q[1] + along[1] * d])).sum::<f64>() / 5.0
            };
            let profile: Vec<f64> = (-reach..=reach).map(|s| (value(f64::from(s) + 1.0) - value(f64::from(s) - 1.0)) / 2.0).collect();
            profiles.push((p, profile));
        }
        // Which way the brightness steps across this side, by majority of its strongest edges.
        let vote: f64 = profiles
            .iter()
            .map(|(_, profile)| profile.iter().copied().fold(0.0f64, |m, v| if v.abs() > m.abs() { v } else { m }).signum())
            .sum();
        let sign = if vote >= 0.0 { 1.0 } else { -1.0 };
        let mut points = Vec::new();
        for (p, profile) in &profiles {
            let (index, peak) = profile
                .iter()
                .enumerate()
                .map(|(i, v)| (i, v * sign))
                .fold((0, f64::MIN), |best, item| if item.1 > best.1 { item } else { best });
            if peak < 3.0 || index == 0 || index + 1 == profile.len() {
                continue;
            }
            // A parabola through the peak and its neighbours gives the sub-pixel position.
            let (left, right) = (profile[index - 1] * sign, profile[index + 1] * sign);
            let curve = left - 2.0 * peak + right;
            let nudge = if curve.abs() > 1e-9 { (0.5 * (left - right) / curve).clamp(-0.5, 0.5) } else { 0.0 };
            let s = index as f64 - f64::from(reach) + nudge;
            points.push([p[0] + inward[0] * s, p[1] + inward[1] * s]);
        }
        Fit::robust(&points, SAMPLES / 3)
    });

    std::array::from_fn(|i| {
        let (before, after) = (&sides[(i + 3) % 4], &sides[i]);
        // A side without a clear edge keeps the line between its two corners.
        let own = |j: usize| {
            let (a, b) = (quad[j], quad[(j + 1) % 4]);
            let length = geometry::distance(a, b).max(1e-9);
            Fit { at: a, along: [(b[0] - a[0]) / length, (b[1] - a[1]) / length] }
        };
        let (own_before, own_after) = (own((i + 3) % 4), own(i));
        let moved = before.as_ref().unwrap_or(&own_before).intersect(after.as_ref().unwrap_or(&own_after));
        let corner = match moved {
            Some(p) if geometry::distance(p, quad[i]) <= f64::from(reach) * 1.5 => p,
            _ => quad[i],
        };
        [((corner[0] + 0.5) / w).clamp(0.0, 1.0), ((corner[1] + 0.5) / h).clamp(0.0, 1.0)]
    })
}

/// A flat scan or a screenshot of a page: paper all along the picture's edges, and nothing
/// inside it that stands out as a lighter sheet.
fn fills_the_frame(maps: &Maps, best: Option<Quad>) -> bool {
    let (w, h) = (maps.width, maps.height);
    let rim = (w.min(h) / 50).max(2);
    let level = |x: u32, y: u32| maps.soft.get_pixel(x, y).0[0];
    let mut sides: [Vec<u8>; 4] = Default::default();
    for depth in 0..rim {
        for x in 0..w {
            sides[0].push(level(x, depth));
            sides[1].push(level(x, h - 1 - depth));
        }
        for y in 0..h {
            sides[2].push(level(depth, y));
            sides[3].push(level(w - 1 - depth, y));
        }
    }
    let mut medians = [0.0f64; 4];
    for (side, median) in sides.iter_mut().zip(&mut medians) {
        side.sort_unstable();
        let middle = side[side.len() / 2];
        // Bright, and even apart from at most a tenth of it.
        if middle < 205 || middle.saturating_sub(side[side.len() / 10]) > 18 {
            return false;
        }
        *median = f64::from(middle);
    }
    let rim_level = medians.iter().sum::<f64>() / 4.0;
    if medians.iter().any(|m| (m - rim_level).abs() > 14.0) {
        return false;
    }
    let Some(quad) = best else { return true };
    let Some(to_quad) = geometry::homography([[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]], quad) else { return true };
    let mut inside: Vec<u8> = (0..81)
        .map(|i| {
            let p = geometry::project(&to_quad, [((i % 9) as f64 + 0.5) / 9.0, ((i / 9) as f64 + 0.5) / 9.0]);
            let (x, y) = maps.clamp(p);
            level(x, y)
        })
        .collect();
    inside.sort_unstable();
    f64::from(inside[40]) < rim_level + 8.0
}

pub fn detect(image: &RgbImage) -> Detection {
    let nothing = Detection { corners: geometry::FALLBACK, found: false };
    if image.width() < 32 || image.height() < 32 {
        return nothing;
    }
    let large = shrink(image, REFINE_SIDE);
    let work = shrink(&large, WORK_SIDE);
    let maps = Maps::new(&work);
    // Canny thresholds, and whether to trace outlines too. The faintest pass only feeds the
    // straight lines: a pale edge such as a dark header on a dark desk shows nowhere else.
    let passes = [(8.0, 24.0, false), (18.0, 50.0, true), (45.0, 120.0, true)];
    let (mut candidates, regions): (Vec<Quad>, Vec<Quad>) = rayon::join(
        || {
            passes
                .par_iter()
                .flat_map_iter(|&(low, high, outlines)| {
                    let edges = canny(&maps.gray, low, high);
                    let mut out = Vec::new();
                    if outlines {
                        outline_candidates(&edges, &mut out);
                    }
                    line_candidates(&edges, &maps, &mut out);
                    out
                })
                .collect()
        },
        || {
            [maps.gray.clone(), whiteness(&work)]
                .par_iter()
                .flat_map_iter(|channel| {
                    let mut out = Vec::new();
                    region_candidates(channel, &mut out);
                    out
                })
                .collect()
        },
    );
    candidates.extend(regions);

    let mut scored: Vec<(f64, Quad)> = candidates.par_iter().filter_map(|quad| maps.score(quad, 0.0).map(|score| (score, *quad))).collect();
    // A stable sort of an ordered list: the result does not depend on the threads.
    scored.sort_by(|a, b| b.0.total_cmp(&a.0));
    let mut leaders: Vec<(f64, Quad)> = Vec::new();
    for (score, quad) in scored {
        let new = leaders.iter().all(|(_, other)| (0..4).any(|i| geometry::distance(quad[i], other[i]) > 24.0));
        if new {
            leaders.push((score, quad));
            if leaders.len() == 6 {
                break;
            }
        }
    }
    let slid = leaders
        .par_iter()
        .map(|&(score, quad)| slide_sides(&maps, score, quad))
        // `reduce_with` keeps the earlier of two equal scores.
        .reduce_with(|a, b| if b.0 > a.0 { b } else { a });
    let best = match (leaders.first(), slid) {
        (Some(&first), Some(slid)) if slid.0 > first.0 + WORTH_MOVING => Some(slid),
        (first, _) => first.copied(),
    };
    if fills_the_frame(&maps, best.map(|(_, quad)| quad)) {
        return Detection { corners: [[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]], found: true };
    }
    match best {
        Some((_, quad)) => {
            // Pixel indices on the small copy to positions between pixels, then normalized.
            let (w, h) = (f64::from(maps.width), f64::from(maps.height));
            let normalized = quad.map(|p| [((p[0] + 0.5) / w).clamp(0.0, 1.0), ((p[1] + 0.5) / h).clamp(0.0, 1.0)]);
            Detection { corners: geometry::order(refine(&large, normalized)), found: true }
        }
        None => nothing,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::Rgb;

    /// A light page with dark text lines on a darker desk, seen at an angle.
    fn photo(corners: Quad, width: u32, height: u32, desk: u8, paper: u8) -> RgbImage {
        let to_page = geometry::homography(corners, [[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]]).unwrap();
        RgbImage::from_fn(width, height, |x, y| {
            let [u, v] = geometry::project(&to_page, [f64::from(x) + 0.5, f64::from(y) + 0.5]);
            let grain = ((x * 37 + y * 91) % 7) as u8;
            if !(0.0..1.0).contains(&u) || !(0.0..1.0).contains(&v) {
                return Rgb([desk + grain; 3]);
            }
            let text = (0.1..0.9).contains(&u) && (0.1..0.8).contains(&v) && ((v * 40.0) as u32).is_multiple_of(3);
            Rgb([if text && !((u * 90.0) as u32).is_multiple_of(4) { 60 } else { paper - grain }; 3])
        })
    }

    fn worst_error(found: Quad, truth: Quad, width: f64, height: f64) -> f64 {
        (0..4).map(|i| geometry::distance([found[i][0] * width, found[i][1] * height], truth[i])).fold(0.0, f64::max)
    }

    #[test]
    fn finds_a_page_in_perspective() {
        let truth: Quad = [[330.0, 150.0], [1130.0, 190.0], [1185.0, 1420.0], [280.0, 1385.0]];
        let found = detect(&photo(truth, 1500, 1600, 60, 240));
        assert!(found.found);
        let error = worst_error(found.corners, truth, 1500.0, 1600.0);
        assert!(error < 3.0, "worst corner off by {error:.1} px: {:?}", found.corners);
    }

    #[test]
    fn finds_a_turned_page_in_the_right_order() {
        let truth: Quad = [[470.0, 230.0], [975.0, 654.0], [624.0, 1370.0 - 300.0], [180.0, 640.0]];
        let truth = geometry::order(truth);
        let found = detect(&photo(truth, 1300, 1300, 55, 235));
        assert!(found.found);
        let error = worst_error(found.corners, truth, 1300.0, 1300.0);
        assert!(error < 3.0, "worst corner off by {error:.1} px: {:?}", found.corners);
    }

    #[test]
    fn a_bare_desk_has_no_page() {
        let desk = RgbImage::from_fn(900, 900, |x, y| Rgb([90 + ((x * 13 + y * 7) % 23) as u8; 3]));
        let found = detect(&desk);
        assert!(!found.found);
        assert_eq!(found.corners, geometry::FALLBACK);
    }

    #[test]
    fn tiny_pictures_are_left_alone() {
        assert!(!detect(&RgbImage::new(8, 8)).found);
    }
}
