//! "단색 배경 지우기": find the solid colour around the edges and clear it, flooding inwards from
//! the edges only, so the same colour inside the picture (eye whites, a white shirt) stays.

use image::RgbaImage;

fn close(a: &[u8], b: [u8; 3], tolerance: u8) -> bool {
    (0..3).all(|i| a[i].abs_diff(b[i]) <= tolerance)
}

/// The colour most of the opaque edge pixels share, when at least half of them do.
pub fn background_color(image: &RgbaImage, tolerance: u8) -> Option<[u8; 3]> {
    let (w, h) = image.dimensions();
    if w == 0 || h == 0 {
        return None;
    }
    let edge = (0..w)
        .flat_map(|x| [(x, 0), (x, h - 1)])
        .chain((0..h).flat_map(|y| [(0, y), (w - 1, y)]))
        .map(|(x, y)| image.get_pixel(x, y).0)
        .filter(|p| p[3] >= 128)
        .collect::<Vec<_>>();
    // Coarse buckets find the dominant colour; its mean is the key colour.
    let mut buckets = std::collections::HashMap::<[u8; 3], (u64, [u64; 3])>::new();
    for p in &edge {
        let entry = buckets.entry([p[0] >> 4, p[1] >> 4, p[2] >> 4]).or_default();
        entry.0 += 1;
        for (i, sum) in entry.1.iter_mut().enumerate() {
            *sum += u64::from(p[i]);
        }
    }
    let (count, sum) = buckets.into_iter().max_by_key(|(key, (count, _))| (*count, *key))?.1;
    let color = sum.map(|s| (s / count) as u8);
    let matching = edge.iter().filter(|p| close(&p[..3], color, tolerance)).count();
    (matching * 2 >= edge.len()).then_some(color)
}

/// Make the background transparent. `None` when the edges have no dominant solid colour; the
/// image is then left as it was.
pub fn remove_background(image: &mut RgbaImage, tolerance: u8) -> Option<[u8; 3]> {
    let color = background_color(image, tolerance)?;
    let (w, h) = image.dimensions();
    let (w, h) = (w as usize, h as usize);
    let pixels: &mut [u8] = image;
    let mut seen = vec![false; w * h];
    let mut stack = Vec::new();
    let visit = |index: usize, pixels: &[u8], seen: &mut [bool], stack: &mut Vec<usize>| {
        if !seen[index] {
            seen[index] = true;
            let p = &pixels[index * 4..index * 4 + 4];
            // Already transparent pixels belong to the background and let the flood pass.
            if p[3] < 128 || close(p, color, tolerance) {
                stack.push(index);
            }
        }
    };
    for x in 0..w {
        visit(x, pixels, &mut seen, &mut stack);
        visit((h - 1) * w + x, pixels, &mut seen, &mut stack);
    }
    for y in 0..h {
        visit(y * w, pixels, &mut seen, &mut stack);
        visit(y * w + w - 1, pixels, &mut seen, &mut stack);
    }
    while let Some(index) = stack.pop() {
        pixels[index * 4 + 3] = 0;
        let (x, y) = (index % w, index / w);
        if x > 0 {
            visit(index - 1, pixels, &mut seen, &mut stack);
        }
        if x + 1 < w {
            visit(index + 1, pixels, &mut seen, &mut stack);
        }
        if y > 0 {
            visit(index - w, pixels, &mut seen, &mut stack);
        }
        if y + 1 < h {
            visit(index + w, pixels, &mut seen, &mut stack);
        }
    }
    Some(color)
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::Rgba;

    const WHITE: Rgba<u8> = Rgba([250, 250, 250, 255]);
    const RED: Rgba<u8> = Rgba([200, 20, 20, 255]);

    #[test]
    fn clears_the_edge_colour_but_keeps_it_inside_shapes() {
        // A red ring on white, with white inside the ring.
        let mut image = RgbaImage::from_pixel(20, 20, WHITE);
        for y in 5..15 {
            for x in 5..15 {
                if !(8..12).contains(&x) || !(8..12).contains(&y) {
                    image.put_pixel(x, y, RED);
                }
            }
        }
        assert_eq!(remove_background(&mut image, 20), Some([250, 250, 250]));
        assert_eq!(image.get_pixel(0, 0)[3], 0);
        assert_eq!(image.get_pixel(4, 10)[3], 0);
        assert_eq!(image.get_pixel(6, 6)[3], 255);
        assert_eq!(image.get_pixel(10, 10)[3], 255, "the white inside the ring stays");
    }

    #[test]
    fn leaves_a_busy_edge_alone() {
        let mut image = RgbaImage::from_fn(16, 16, |x, y| Rgba([(x * 16) as u8, (y * 16) as u8, 0, 255]));
        let before = image.clone();
        assert_eq!(remove_background(&mut image, 10), None);
        assert_eq!(image, before);
    }
}
