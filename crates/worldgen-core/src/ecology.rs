//! Ecological fields of the scatter's final surface beyond slope, moisture and water distance
//! (#137): direct-sun exposure, soil and the shade of placed crowns. Like the scatter's other
//! decisions they use integers and `f64` `+ − × /`, `sqrt` and `floor` only, so they are the same
//! bits on every platform.

/// A smooth step from 0 at `a` to 1 at `b` (a cubic, no transcendental function).
pub(crate) fn smooth(a: f64, b: f64, x: f64) -> f64 {
    if b <= a {
        return if x >= b { 1.0 } else { 0.0 };
    }
    let t = ((x - a) / (b - a)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// A height lattice in metres: `columns × rows` samples `step` metres apart, row-major.
pub(crate) struct Heights<'a> {
    pub millimetres: &'a [i32],
    pub columns: usize,
    pub rows: usize,
    pub step: f64,
}

impl Heights<'_> {
    fn at(&self, c: usize, r: usize) -> f64 {
        f64::from(self.millimetres[r * self.columns + c]) / 1000.0
    }

    /// Bilinear height at fractional lattice coordinates, clamped to the lattice.
    fn bilinear(&self, fc: f64, fr: f64) -> f64 {
        let max_c = (self.columns - 1) as f64;
        let max_r = (self.rows - 1) as f64;
        let (fc, fr) = (fc.clamp(0.0, max_c), fr.clamp(0.0, max_r));
        let (c0, r0) = (fc.floor() as usize, fr.floor() as usize);
        let (c1, r1) = ((c0 + 1).min(self.columns - 1), (r0 + 1).min(self.rows - 1));
        let (tc, tr) = (fc - c0 as f64, fr - r0 as f64);
        let bottom = self.at(c0, r0) + (self.at(c1, r0) - self.at(c0, r0)) * tc;
        let top = self.at(c0, r1) + (self.at(c1, r1) - self.at(c0, r1)) * tc;
        bottom + (top - bottom) * tr
    }

    /// The central-difference gradient (dh/dx, dh/dz) at a sample over `span` samples to
    /// each side.
    fn gradient(&self, c: usize, r: usize, span: usize) -> (f64, f64) {
        let (c0, c1) = (c.saturating_sub(span), (c + span).min(self.columns - 1));
        let (r0, r1) = (r.saturating_sub(span), (r + span).min(self.rows - 1));
        (
            (self.at(c1, r) - self.at(c0, r)) / ((c1 - c0).max(1) as f64 * self.step),
            (self.at(c, r1) - self.at(c, r0)) / ((r1 - r0).max(1) as f64 * self.step),
        )
    }
}

/// The sun's unit direction (towards it) from any non-zero vector with a positive y.
pub(crate) fn sun_direction(towards: [f64; 3]) -> [f64; 3] {
    let length = (towards[0] * towards[0] + towards[1] * towards[1] + towards[2] * towards[2])
        .sqrt()
        .max(1e-12);
    towards.map(|v| v / length)
}

/// Direct-sun exposure of every sample, relative to flat open ground (1): the cosine between
/// the surface normal and the sun over the flat ground's, 0 where the surface faces away, and 0
/// where the terrain within `reach` metres towards the sun rises above the sun's ray (a march in
/// lattice steps). The surface's aspect is read at the landform scale: its gradient over `scale`
/// metres to each side, and the field blurred over as many samples.
pub(crate) fn sun_field(h: &Heights, towards: [f64; 3], reach: f64, scale: f64) -> Vec<f32> {
    let span = ((scale / h.step).round() as usize).max(1);
    let s = sun_direction(towards);
    let flat = s[1].max(1e-6);
    let horizontal = (s[0] * s[0] + s[2] * s[2]).sqrt();
    let steps = if horizontal > 1e-9 {
        (reach / h.step).floor().max(0.0) as usize
    } else {
        0
    };
    let (dc, dr) = if horizontal > 1e-9 {
        (s[0] / horizontal, s[2] / horizontal)
    } else {
        (0.0, 0.0)
    };
    // The ray rises this far per lattice step along the ground.
    let rise = if horizontal > 1e-9 {
        s[1] / horizontal * h.step
    } else {
        0.0
    };
    let mut raw = vec![0.0f64; h.columns * h.rows];
    for r in 0..h.rows {
        for c in 0..h.columns {
            let (gx, gz) = h.gradient(c, r, span);
            let n_len = (gx * gx + 1.0 + gz * gz).sqrt();
            let cosine = (-gx * s[0] + s[1] - gz * s[2]) / n_len;
            let mut exposure = (cosine / flat).max(0.0);
            if exposure > 0.0 {
                let base = h.at(c, r) + 0.05;
                for k in 1..=steps {
                    let fc = c as f64 + dc * k as f64;
                    let fr = r as f64 + dr * k as f64;
                    if fc < 0.0
                        || fr < 0.0
                        || fc > (h.columns - 1) as f64
                        || fr > (h.rows - 1) as f64
                    {
                        break;
                    }
                    if h.bilinear(fc, fr) > base + rise * k as f64 {
                        exposure = 0.0;
                        break;
                    }
                }
            }
            raw[r * h.columns + c] = exposure;
        }
    }
    blur(&raw, h.columns, h.rows, span)
}

/// A soil depth and fertility proxy of every sample, 0 (bare rock) to 1 (deep, fertile): deeper
/// in hollows and on gentle, moist ground, thinner on ridges and steep slopes.
///
/// `soil = 0.5 + 6 m · curvature − 0.6 · min(slope, 1.5) + 0.35 · (moisture − 0.5)`, clamped,
/// where the curvature is the heights' Laplacian with a stencil `scale` metres to each side
/// (positive in hollows, 1/m), box-blurred over three quarters of `scale`, and the slope is
/// read over a third of `scale`: the landform's hollows, ridges and steeps, not the roughness
/// of single samples.
pub(crate) fn soil_field(h: &Heights, moisture: &[f32], scale: f64) -> Vec<f32> {
    let span = ((scale / h.step).round() as usize).max(1);
    let mut curvature = vec![0.0f64; h.columns * h.rows];
    let mut slope = vec![0.0f64; h.columns * h.rows];
    for r in 0..h.rows {
        for c in 0..h.columns {
            let (c0, c1) = (c.saturating_sub(span), (c + span).min(h.columns - 1));
            let (r0, r1) = (r.saturating_sub(span), (r + span).min(h.rows - 1));
            let centre = h.at(c, r);
            let dx = ((c1 - c0).max(1) as f64 * 0.5 * h.step).max(1e-6);
            let dz = ((r1 - r0).max(1) as f64 * 0.5 * h.step).max(1e-6);
            let along_x = (h.at(c0, r) + h.at(c1, r) - 2.0 * centre) / (dx * dx);
            let along_z = (h.at(c, r0) + h.at(c, r1) - 2.0 * centre) / (dz * dz);
            curvature[r * h.columns + c] = along_x + along_z;
            let (gx, gz) = h.gradient(c, r, (span / 3).max(1));
            slope[r * h.columns + c] = (gx * gx + gz * gz).sqrt();
        }
    }
    let curvature = blur(&curvature, h.columns, h.rows, (span * 3 / 4).max(1));
    curvature
        .iter()
        .zip(slope.iter().zip(moisture))
        .map(|(&k, (&s, &m))| {
            let soil = 0.5 + 6.0 * f64::from(k) - 0.6 * s.min(1.5) + 0.35 * (f64::from(m) - 0.5);
            soil.clamp(0.0, 1.0) as f32
        })
        .collect()
}

/// A crown that shades the ground: its centre (centimetres) and radius (metres).
pub(crate) struct Crown {
    pub x: i64,
    pub z: i64,
    pub radius: f64,
}

/// The share of light the crowns take at every sample of a lattice whose sample `(c, r)` lies at
/// `origin + step · (c, r)` centimetres: `1 − Π (1 − shade · w)` over the crowns, `w` 1 inside
/// `(1 − edge)` of a crown's radius and falling smoothly to 0 at its edge.
pub(crate) fn canopy_field(
    origin: [i64; 2],
    step: i64,
    columns: usize,
    rows: usize,
    crowns: &[Crown],
    shade: f64,
    edge: f64,
) -> Vec<f32> {
    let mut light = vec![1.0f64; columns * rows];
    for crown in crowns {
        let reach = (crown.radius * 100.0).floor() as i64 + 1;
        let to_index = |v: i64, o: i64| (v - o).div_euclid(step);
        let c0 = to_index(crown.x - reach, origin[0]).max(0);
        let c1 = to_index(crown.x + reach, origin[0]).min(columns as i64 - 1);
        let r0 = to_index(crown.z - reach, origin[1]).max(0);
        let r1 = to_index(crown.z + reach, origin[1]).min(rows as i64 - 1);
        let inner = crown.radius * (1.0 - edge.clamp(0.0, 1.0));
        for r in r0..=r1 {
            for c in c0..=c1 {
                let dx = (origin[0] + c * step - crown.x) as f64 / 100.0;
                let dz = (origin[1] + r * step - crown.z) as f64 / 100.0;
                let d = (dx * dx + dz * dz).sqrt();
                if d >= crown.radius {
                    continue;
                }
                let w = 1.0 - smooth(inner, crown.radius, d);
                light[r as usize * columns + c as usize] *= 1.0 - shade * w;
            }
        }
    }
    light.into_iter().map(|l| (1.0 - l) as f32).collect()
}

/// A box blur of `radius` samples, clamped at the lattice's edges.
fn blur(values: &[f64], columns: usize, rows: usize, radius: usize) -> Vec<f32> {
    if radius == 0 {
        return values.iter().map(|&v| v as f32).collect();
    }
    let pass = |input: &[f64], horizontal: bool| -> Vec<f64> {
        let mut out = vec![0.0; input.len()];
        for r in 0..rows {
            for c in 0..columns {
                let (along, count) = if horizontal { (c, columns) } else { (r, rows) };
                let (lo, hi) = (
                    along.saturating_sub(radius),
                    (along + radius).min(count - 1),
                );
                let mut sum = 0.0;
                for k in lo..=hi {
                    sum += if horizontal {
                        input[r * columns + k]
                    } else {
                        input[k * columns + c]
                    };
                }
                out[r * columns + c] = sum / (hi - lo + 1) as f64;
            }
        }
        out
    };
    pass(&pass(values, true), false)
        .into_iter()
        .map(|v| v as f32)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn plane(columns: usize, rows: usize, height: impl Fn(f64, f64) -> f64) -> Vec<i32> {
        (0..rows)
            .flat_map(|r| (0..columns).map(move |c| (c, r)))
            .map(|(c, r)| (height(c as f64, r as f64) * 1000.0).round() as i32)
            .collect()
    }

    #[test]
    fn slopes_facing_the_sun_are_sunnier_and_shadowed_ground_is_dark() {
        // Ground rising along +x (it faces −x), the sun low in the −x sky.
        let mm = plane(40, 10, |c, _| 0.3 * c);
        let h = Heights {
            millimetres: &mm,
            columns: 40,
            rows: 10,
            step: 1.0,
        };
        let facing = sun_field(&h, [-1.0, 0.6, 0.0], 0.0, 1.0);
        let away = sun_field(&h, [1.0, 0.6, 0.0], 0.0, 1.0);
        assert!(facing[5 * 40 + 20] > 1.2 && away[5 * 40 + 20] < 0.8);
        // A wall on the sun's side shades the ground behind it.
        let mm = plane(
            40,
            10,
            |c, _| if (20.0..22.0).contains(&c) { 8.0 } else { 0.0 },
        );
        let h = Heights {
            millimetres: &mm,
            ..h
        };
        let sun = sun_field(&h, [1.0, 0.5, 0.0], 30.0, 1.0);
        assert!(sun[5 * 40 + 15] < 0.05, "{}", sun[5 * 40 + 15]);
        assert!((sun[5 * 40 + 30] - 1.0).abs() < 1e-6);
    }

    #[test]
    fn hollows_hold_deeper_soil_than_ridges() {
        let (columns, rows) = (40, 40);
        let bowl = plane(columns, rows, |c, r| {
            let (x, z) = (c - 20.0, r - 20.0);
            0.01 * (x * x + z * z)
        });
        let dome: Vec<i32> = bowl.iter().map(|v| -v).collect();
        let damp = vec![0.5f32; columns * rows];
        let soil = |mm: &[i32]| {
            let h = Heights {
                millimetres: mm,
                columns,
                rows,
                step: 1.0,
            };
            soil_field(&h, &damp, 4.0)[20 * columns + 20]
        };
        assert!(
            soil(&bowl) > 0.6 && soil(&dome) < 0.4,
            "{} {}",
            soil(&bowl),
            soil(&dome)
        );
    }

    #[test]
    fn crowns_shade_with_a_soft_edge() {
        let crowns = [Crown {
            x: 1000,
            z: 1000,
            radius: 4.0,
        }];
        let field = canopy_field([0, 0], 100, 21, 21, &crowns, 0.8, 0.5);
        let at = |c: usize, r: usize| field[r * 21 + c];
        assert!((at(10, 10) - 0.8).abs() < 1e-6);
        assert!(at(13, 10) > 0.0 && at(13, 10) < 0.8);
        assert_eq!(at(15, 10), 0.0);
    }
}
