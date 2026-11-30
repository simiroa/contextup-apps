//! Quadrilaterals. A quad lists its corners clockwise on screen: top-left, top-right,
//! bottom-right, bottom-left (y grows downwards).

pub type Point = [f64; 2];
pub type Quad = [Point; 4];

/// What the corners start at when no page is found: 5% inside the image.
pub const FALLBACK: Quad = [[0.05, 0.05], [0.95, 0.05], [0.95, 0.95], [0.05, 0.95]];

pub fn distance(a: Point, b: Point) -> f64 {
    (a[0] - b[0]).hypot(a[1] - b[1])
}

fn cross(o: Point, a: Point, b: Point) -> f64 {
    (a[0] - o[0]) * (b[1] - o[1]) - (a[1] - o[1]) * (b[0] - o[0])
}

/// Signed area (shoelace); positive for the on-screen clockwise order.
pub fn area(quad: &Quad) -> f64 {
    (0..4)
        .map(|i| {
            let (a, b) = (quad[i], quad[(i + 1) % 4]);
            a[0] * b[1] - b[0] * a[1]
        })
        .sum::<f64>()
        / 2.0
}

/// Convex and in the clockwise order: false when corners cross each other or are mirrored.
pub fn is_upright_convex(quad: &Quad) -> bool {
    (0..4).all(|i| cross(quad[i], quad[(i + 1) % 4], quad[(i + 2) % 4]) > 0.0)
}

/// Sort four points clockwise around their centre, starting at the one nearest the top-left.
pub fn order(points: Quad) -> Quad {
    let cx = points.iter().map(|p| p[0]).sum::<f64>() / 4.0;
    let cy = points.iter().map(|p| p[1]).sum::<f64>() / 4.0;
    let mut sorted = points;
    sorted.sort_by(|a, b| (a[1] - cy).atan2(a[0] - cx).total_cmp(&(b[1] - cy).atan2(b[0] - cx)));
    let start = (0..4)
        .min_by(|&a, &b| (sorted[a][0] + sorted[a][1]).total_cmp(&(sorted[b][0] + sorted[b][1])))
        .unwrap_or(0);
    std::array::from_fn(|i| sorted[(start + i) % 4])
}

/// Normalized corners given on the image turned `quarter_turns` times clockwise, mapped back to
/// the image as decoded. Each corner keeps its place in the list, so warping these gives the
/// turned page without turning any pixels.
pub fn to_source_frame(quad: Quad, quarter_turns: u8) -> Quad {
    let mut out = quad;
    for _ in 0..quarter_turns % 4 {
        // The inverse of one clockwise turn, (x, y) -> (1 - y, x).
        out = out.map(|[x, y]| [y, 1.0 - x]);
    }
    out
}

pub fn scale(quad: Quad, width: f64, height: f64) -> Quad {
    quad.map(|[x, y]| [x * width, y * height])
}

/// The 3x3 projection (row major, last element 1) that sends `from[i]` to `to[i]`.
pub fn homography(from: Quad, to: Quad) -> Option<[f64; 9]> {
    let mut m = [[0.0f64; 9]; 8];
    for i in 0..4 {
        let [x, y] = from[i];
        let [u, v] = to[i];
        m[2 * i] = [x, y, 1.0, 0.0, 0.0, 0.0, -u * x, -u * y, u];
        m[2 * i + 1] = [0.0, 0.0, 0.0, x, y, 1.0, -v * x, -v * y, v];
    }
    // Gaussian elimination with partial pivoting.
    for col in 0..8 {
        let pivot = (col..8).max_by(|&a, &b| m[a][col].abs().total_cmp(&m[b][col].abs()))?;
        if m[pivot][col].abs() < 1e-10 {
            return None;
        }
        m.swap(col, pivot);
        for row in 0..8 {
            if row != col {
                let factor = m[row][col] / m[col][col];
                let pivot_row = m[col];
                for (value, p) in m[row].iter_mut().zip(pivot_row).skip(col) {
                    *value -= factor * p;
                }
            }
        }
    }
    let mut h = [1.0; 9];
    for i in 0..8 {
        h[i] = m[i][8] / m[i][i];
    }
    Some(h)
}

pub fn project(h: &[f64; 9], [x, y]: Point) -> Point {
    let w = h[6] * x + h[7] * y + h[8];
    [(h[0] * x + h[1] * y + h[2]) / w, (h[3] * x + h[4] * y + h[5]) / w]
}

#[cfg(test)]
mod tests {
    use super::*;

    const SQUARE: Quad = [[0.0, 0.0], [10.0, 0.0], [10.0, 10.0], [0.0, 10.0]];

    #[test]
    fn order_starts_top_left_and_runs_clockwise_in_any_input_order() {
        let shuffled = [SQUARE[2], SQUARE[0], SQUARE[3], SQUARE[1]];
        assert_eq!(order(shuffled), SQUARE);
        // A page turned 40 degrees, where sorting by y (as 1.0.3 did) pairs the wrong corners.
        let turned = [[470.0, 230.0], [975.0, 654.0], [1129.0, 1370.0], [624.0, 946.0]];
        let ordered = order([turned[2], turned[1], turned[3], turned[0]]);
        assert!(is_upright_convex(&ordered));
        assert_eq!(ordered[0], turned[0]);
    }

    #[test]
    fn crossed_or_mirrored_corners_are_rejected() {
        assert!(is_upright_convex(&SQUARE));
        assert!(!is_upright_convex(&[SQUARE[1], SQUARE[0], SQUARE[2], SQUARE[3]]));
        assert!(!is_upright_convex(&[SQUARE[1], SQUARE[0], SQUARE[3], SQUARE[2]]));
        assert!((area(&SQUARE) - 100.0).abs() < 1e-9);
    }

    #[test]
    fn homography_maps_its_own_points() {
        let to = [[12.0, 8.0], [200.0, 30.0], [180.0, 300.0], [5.0, 260.0]];
        let h = homography(SQUARE, to).unwrap();
        for i in 0..4 {
            assert!(distance(project(&h, SQUARE[i]), to[i]) < 1e-6);
        }
    }

    #[test]
    fn four_turns_come_back_to_the_start() {
        let quad: Quad = [[0.1, 0.2], [0.9, 0.25], [0.8, 0.9], [0.15, 0.7]];
        assert_eq!(to_source_frame(quad, 0), quad);
        let once = to_source_frame(quad, 1);
        // On the turned image the point (x, y) came from (y, 1 - x).
        assert!(distance(once[0], [0.2, 0.9]) < 1e-12);
        let back = to_source_frame(to_source_frame(quad, 3), 1);
        for i in 0..4 {
            assert!(distance(back[i], quad[i]) < 1e-12);
        }
    }
}
