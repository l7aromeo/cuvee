//! The upsample pass (`upsample` and `upsample_depth` in interp.metal):
//! depth and vectors at the size the game renders, brought up to the
//! colour's size before the other passes read them.

/// A size, width then height.
pub type Size = (u32, u32);

/// Depth and vectors at `to` from depth and vectors at `from`, row by row,
/// as the upsample writes them. `jitter` is where in its pixel each input
/// texel was sampled, in input pixels, as the generator holds it (within one
/// either way). The vectors stay in the game's units.
pub fn upsample(
    depth: &[f32],
    motion: &[[f32; 2]],
    from: Size,
    to: Size,
    jitter: [f32; 2],
    depth_inverted: bool,
) -> (Vec<f32>, Vec<[f32; 2]>) {
    let key = |d: f32| if depth_inverted { 1.0 - d } else { d };
    let at = |x: i32, y: i32| {
        let x = x.clamp(0, from.0 as i32 - 1) as usize;
        let y = y.clamp(0, from.1 as i32 - 1) as usize;
        y * from.0 as usize + x
    };
    let mut out_depth = Vec::with_capacity((to.0 * to.1) as usize);
    let mut out_motion = Vec::with_capacity((to.0 * to.1) as usize);
    for py in 0..to.1 {
        for px in 0..to.0 {
            let (bx, on_x) = texel(px, from.0, to.0, jitter[0]);
            let (by, on_y) = texel(py, from.1, to.1, jitter[1]);
            // The nearest-depth texel of those the centre lies between.
            let reach = [i32::from(!on_x), i32::from(!on_y)];
            let mut best = at(bx, by);
            for i in 1..4 {
                let q = at(bx + (i & 1) * reach[0], by + (i >> 1) * reach[1]);
                if key(depth[q]) < key(depth[best]) {
                    best = q;
                }
            }
            out_depth.push(depth[best]);
            out_motion.push(motion[best]);
        }
    }
    (out_depth, out_motion)
}

/// `texel` in interp.metal: floor(c) of output pixel `p`'s texel
/// coordinate c = (p + 0.5) n / m - 0.5 - j along an axis of `n` input and
/// `m` output pixels, and whether c is that texel exactly. Integer
/// arithmetic and compared products, so that it rounds as a GPU does.
fn texel(p: u32, n: u32, m: u32, j: f32) -> (i32, bool) {
    let d = 2 * m as i32;
    let num = ((2 * p + 1) * n) as i32 + m as i32;
    let whole = num / d - 1;
    let rest = (num % d) as f32;
    let mut k = -1;
    while k < 2 && ((k + 1) as f32 + j) * d as f32 <= rest {
        k += 1;
    }
    let exact = (k as f32 + j) * d as f32 == rest;
    (whole + k, exact)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// c in f64, for checking `texel` away from texel lines.
    fn coordinate(p: u32, n: u32, m: u32, j: f32) -> f64 {
        (f64::from(p) + 0.5) * f64::from(n) / f64::from(m) - 0.5 - f64::from(j)
    }

    #[test]
    fn texels_are_the_floor_of_the_coordinate() {
        for (n, m) in [(1280, 1920), (960, 1920), (1920, 1920), (1, 7), (5, 7)] {
            for j in [0.0, 0.3, -0.3, 0.49, -0.49, 0.5, -0.5, 0.95, -0.95] {
                for p in 0..m {
                    let c = coordinate(p, n, m, j);
                    let (k, exact) = texel(p, n, m, j);
                    if (c - c.round()).abs() > 1e-4 {
                        assert_eq!(f64::from(k), c.floor(), "{p} {n} {m} {j}");
                        assert!(!exact);
                    }
                }
            }
        }
    }

    #[test]
    fn a_centre_on_a_texel_is_exact() {
        // At the same size and no jitter, pixel p's centre is texel p's.
        for p in 0..16 {
            assert_eq!(texel(p, 16, 16, 0.0), (p as i32, true));
        }
        // At 2/3 and j = -0.5, c = (2p + 1) / 3: a texel every third pixel.
        for p in 0..30u32 {
            let (_, exact) = texel(p, 20, 30, -0.5);
            assert_eq!(exact, (2 * p + 1) % 3 == 0, "{p}");
        }
        // Jitter moves the texel lines: with j = 0.5 at one size, every
        // centre lies halfway; with j = 1, on the texel before.
        assert_eq!(texel(3, 8, 8, 0.5), (2, false));
        assert_eq!(texel(3, 8, 8, 1.0), (2, true));
    }

    #[test]
    fn a_jitter_past_the_held_range_stops_the_search() {
        // The generator holds the jitter within one pixel; past it the
        // search stops two texels on rather than running further.
        assert_eq!(texel(0, 8, 8, -3.0).0, 2);
        assert_eq!(texel(0, 8, 8, 3.0).0, -1);
    }

    /// A 4x2 input with one near texel at (1, 0).
    fn input() -> (Vec<f32>, Vec<[f32; 2]>) {
        let mut depth = vec![0.9; 8];
        depth[1] = 0.1;
        let motion = (0..8).map(|i| [i as f32, -(i as f32)]).collect();
        (depth, motion)
    }

    #[test]
    fn the_same_size_without_jitter_is_a_copy() {
        let (depth, motion) = input();
        let (d, m) = upsample(&depth, &motion, (4, 2), (4, 2), [0.0, 0.0], false);
        assert_eq!(d, depth);
        assert_eq!(m, motion);
    }

    #[test]
    fn depth_and_vectors_are_the_nearest_surface() {
        let (depth, motion) = input();
        // Twice the size: output pixel p's centre is at (2p - 1) / 4.
        let (d, m) = upsample(&depth, &motion, (4, 2), (8, 4), [0.0, 0.0], false);
        let row = |v: &[f32], y: usize| v[y * 8..y * 8 + 8].to_vec();
        // c = -0.25, 0.25, 0.75, 1.25, 1.75, 2.25, 2.75, 3.25: texel 1 is
        // among those of every centre between 0 and 2 (pixels 1 to 4), and
        // pixel 0 clamps to texels 0 and 0.
        assert_eq!(row(&d, 0), [0.9, 0.1, 0.1, 0.1, 0.1, 0.9, 0.9, 0.9]);
        let xs: Vec<f32> = m[..8].iter().map(|v| v[0]).collect();
        assert_eq!(xs, [0.0, 1.0, 1.0, 1.0, 1.0, 2.0, 2.0, 3.0]);
        // Rows 1 and 2 lie between input rows 0 and 1, so they reach the near texel too.
        assert_eq!(m[8 + 2], [1.0, -1.0]);
        assert_eq!(m[16 + 2], [1.0, -1.0]);
        // Row 3 lies between input row 1 and its clamped copy: no near texel,
        // and of equals the first.
        assert_eq!(m[24 + 2], [4.0, -4.0]);
    }

    #[test]
    fn the_search_stays_on_the_footprint_and_inside_the_input() {
        // One near texel at (0, 1), the first of the second row.
        let mut depth = vec![0.9; 8];
        depth[4] = 0.1;
        let motion: Vec<[f32; 2]> = (0..8).map(|i| [i as f32, 0.0]).collect();
        let (_, m) = upsample(&depth, &motion, (4, 2), (8, 4), [0.0, 0.0], false);
        // Pixel (1, 1) lies between texels 0 and 1 of both rows: it finds
        // the near texel below its first.
        assert_eq!(m[8 + 1], [4.0, 0.0]);
        // Pixel (7, 0) lies past texel 3 of row 0: clamped, it does not
        // run on into the next row's first texel.
        assert_eq!(m[7], [3.0, 0.0]);
        // At the same size every centre is on its texel, in both directions,
        // so nothing reaches the row below.
        let (_, same) = upsample(&depth, &motion, (4, 2), (4, 2), [0.0, 0.0], false);
        assert_eq!(same, motion);
    }

    #[test]
    fn inverted_depth_takes_the_largest_as_nearest() {
        let (mut depth, motion) = input();
        depth.iter_mut().for_each(|d| *d = 1.0 - *d);
        let (_, m) = upsample(&depth, &motion, (4, 2), (8, 4), [0.0, 0.0], true);
        assert_eq!(m[3], [1.0, -1.0]);
        let (_, plain) = upsample(&depth, &motion, (4, 2), (8, 4), [0.0, 0.0], false);
        assert_eq!(plain[3], [2.0, -2.0]);
        // Inverted depths compare as 1 - d, as on the GPU: 0 and 1e-10 are
        // then one depth, and the first texel stays.
        let mut close = vec![0.0; 8];
        close[1] = 1e-10;
        let (_, m) = upsample(&close, &motion, (4, 2), (8, 4), [0.0, 0.0], true);
        assert_eq!(m[1], [0.0, 0.0]);
    }

    #[test]
    fn depth_and_vector_come_from_one_texel() {
        // A near surface moving right over a still far one, edge between
        // input columns 2 and 3, upsampled twice the size: no pixel may take
        // the near surface's vector with the far surface's depth, or the
        // other way round.
        let (from, to) = ((6, 4), (12, 8));
        let depth: Vec<f32> = (0..24).map(|i| if i % 6 < 3 { 0.1 } else { 0.9 }).collect();
        let motion: Vec<[f32; 2]> = depth
            .iter()
            .map(|&d| if d < 0.5 { [4.0, 0.0] } else { [0.0, 0.0] })
            .collect();
        for jitter in [[0.0, 0.0], [0.3, 0.0], [-0.3, 0.0], [0.5, 0.25]] {
            let (d, m) = upsample(&depth, &motion, from, to, jitter, false);
            for (i, (d, m)) in d.iter().zip(&m).enumerate() {
                let near = *d < 0.5;
                assert_eq!(near, m[0] > 0.0, "pixel {i}, jitter {jitter:?}");
            }
        }
    }

    #[test]
    fn jitter_moves_where_each_texel_lands() {
        let (depth, motion) = input();
        // Texel 1 sampled half a pixel right lands half a pixel right:
        // c = -0.75 .. 2.75 reaches it from pixels 2 to 5.
        let (d, _) = upsample(&depth, &motion, (4, 2), (8, 4), [0.5, 0.0], false);
        assert_eq!(d[..8], [0.9, 0.9, 0.1, 0.1, 0.1, 0.1, 0.9, 0.9]);
        // Half a pixel left: c = 0.25 .. 3.75, pixels 0 to 3.
        let (d, _) = upsample(&depth, &motion, (4, 2), (8, 4), [-0.5, 0.0], false);
        assert_eq!(d[..8], [0.1, 0.1, 0.1, 0.1, 0.9, 0.9, 0.9, 0.9]);
    }
}
