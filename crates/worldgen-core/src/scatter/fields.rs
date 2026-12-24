//! The context every candidate reads, once over the whole window: slope, moisture, water distance,
//! sun, soil, densities, guide weights and the corridor index, and how a root samples them.

use std::collections::{BTreeMap, BTreeSet, HashMap};

use super::{
    GuideLayer, ScatterRect, ScatterWorkbench, guides::corridor_distance_sq, settings::metres_cm,
};
use crate::Protection;

const CORRIDOR_BUCKET: i64 = 1_600;

/// Bilinear interpolation of a row-major grid at fractional `(fx, fz)`,
/// clamped to the grid.
fn bilinear_grid<T>(
    values: &[T],
    columns: usize,
    rows: usize,
    fx: f64,
    fz: f64,
    read: impl Fn(&T) -> f64,
) -> f64 {
    let fx = fx.clamp(0.0, (columns - 1) as f64);
    let fz = fz.clamp(0.0, (rows - 1) as f64);
    let (c0, r0) = (fx.floor() as usize, fz.floor() as usize);
    let (c1, r1) = ((c0 + 1).min(columns - 1), (r0 + 1).min(rows - 1));
    let (tx, tz) = (fx - c0 as f64, fz - r0 as f64);
    let at = |c: usize, r: usize| read(&values[r * columns + c]);
    let top = at(c0, r0) + (at(c1, r0) - at(c0, r0)) * tx;
    let bottom = at(c0, r1) + (at(c1, r1) - at(c0, r1)) * tx;
    top + (bottom - top) * tz
}

/// Separable box blur of radius `radius`, clamped at the edges.
fn box_blur(values: &[f64], columns: usize, rows: usize, radius: usize) -> Vec<f64> {
    if radius == 0 {
        return values.to_vec();
    }
    let pass = |input: &[f64], horizontal: bool| -> Vec<f64> {
        let mut output = vec![0.0; input.len()];
        let (outer, inner) = if horizontal {
            (rows, columns)
        } else {
            (columns, rows)
        };
        for o in 0..outer {
            let index = |i: usize| {
                if horizontal {
                    o * columns + i
                } else {
                    i * columns + o
                }
            };
            for i in 0..inner {
                let (a, b) = (i.saturating_sub(radius), (i + radius).min(inner - 1));
                let sum: f64 = (a..=b).map(|k| input[index(k)]).sum();
                output[index(i)] = sum / (b - a + 1) as f64;
            }
        }
        output
    };
    pass(&pass(values, true), false)
}

impl ScatterWorkbench {
    /// Sun and soil at a point, bilinear; 1 and 1 where they are not computed.
    fn ecology_at(&self, x: i64, z: i64) -> (f64, f64) {
        if self.sun.is_empty() {
            return (1.0, 1.0);
        }
        (
            self.bilinear(&self.sun, x, z),
            self.bilinear(&self.soil, x, z),
        )
    }

    /// Whether the ground sample nearest a point is authored water.
    pub fn water_at(&self, x: i64, z: i64) -> bool {
        let l = self.ground.lattice;
        let (fx, fz) = self.lattice_coords(x, z);
        let c = (fx.round() as i64).clamp(0, i64::from(l.columns) - 1) as usize;
        let r = (fz.round() as i64).clamp(0, i64::from(l.rows) - 1) as usize;
        self.ground.water[r * l.columns as usize + c]
    }

    /// Each area's rectangle: the squares half a step round its source
    /// samples, with edge samples reaching to the window's edge, clipped to
    /// the window. Only roots inside it can belong to the area.
    pub(super) fn compute_area_bounds(&mut self) {
        let w = self.guides.window;
        let (step, columns, rows) = (i64::from(w.step), w.columns as usize, w.rows as usize);
        let window = self.window_rect();
        let span = |index: usize, count: usize, origin: i32, axis: usize| {
            let at = i64::from(origin) + index as i64 * step;
            let low = if index == 0 {
                window.min[axis]
            } else {
                at - step / 2 - 1
            };
            let high = if index + 1 == count {
                window.max[axis]
            } else {
                at + step / 2 + 2
            };
            (low, high)
        };
        let mut bounds: BTreeMap<u16, ScatterRect> = BTreeMap::new();
        for (index, &area) in self.areas.iter().enumerate() {
            let (x0, x1) = span(index % columns, columns, w.origin[0], 0);
            let (z0, z1) = span(index / columns, rows, w.origin[1], 1);
            bounds
                .entry(area)
                .and_modify(|r| {
                    r.min = [r.min[0].min(x0), r.min[1].min(z0)];
                    r.max = [r.max[0].max(x1), r.max[1].max(z1)];
                })
                .or_insert(ScatterRect {
                    min: [x0, z0],
                    max: [x1, z1],
                });
        }
        self.area_bounds = bounds
            .into_iter()
            .filter_map(|(area, rect)| Some((area, rect.intersect(&window)?)))
            .collect();
    }

    pub(super) fn compute_fields(&mut self) {
        let lattice = self.ground.lattice;
        let (columns, rows) = (lattice.columns as usize, lattice.rows as usize);
        let step = lattice.step as f64 / 100.0;
        let height = |c: usize, r: usize| f64::from(self.ground.heights[r * columns + c]) / 1000.0;
        let mut slope = vec![0.0f32; columns * rows];
        for r in 0..rows {
            for c in 0..columns {
                let (c0, c1) = (c.saturating_sub(1), (c + 1).min(columns - 1));
                let (r0, r1) = (r.saturating_sub(1), (r + 1).min(rows - 1));
                let gx = (height(c1, r) - height(c0, r)) / ((c1 - c0).max(1) as f64 * step);
                let gz = (height(c, r1) - height(c, r0)) / ((r1 - r0).max(1) as f64 * step);
                slope[r * columns + c] = (gx * gx + gz * gz).sqrt() as f32;
            }
        }

        // Chamfer distance (1, √2) to authored water, in metres.
        let far = 1.0e6f32;
        let mut distance: Vec<f32> = self
            .ground
            .water
            .iter()
            .map(|&wet| if wet { 0.0 } else { far })
            .collect();
        let (straight, diagonal) = (step as f32, (step * std::f64::consts::SQRT_2) as f32);
        for r in 0..rows {
            for c in 0..columns {
                let i = r * columns + c;
                let mut best = distance[i];
                if c > 0 {
                    best = best.min(distance[i - 1] + straight);
                }
                if r > 0 {
                    best = best.min(distance[i - columns] + straight);
                    if c > 0 {
                        best = best.min(distance[i - columns - 1] + diagonal);
                    }
                    if c + 1 < columns {
                        best = best.min(distance[i - columns + 1] + diagonal);
                    }
                }
                distance[i] = best;
            }
        }
        for r in (0..rows).rev() {
            for c in (0..columns).rev() {
                let i = r * columns + c;
                let mut best = distance[i];
                if c + 1 < columns {
                    best = best.min(distance[i + 1] + straight);
                }
                if r + 1 < rows {
                    best = best.min(distance[i + columns] + straight);
                    if c + 1 < columns {
                        best = best.min(distance[i + columns + 1] + diagonal);
                    }
                    if c > 0 {
                        best = best.min(distance[i + columns - 1] + diagonal);
                    }
                }
                distance[i] = best;
            }
        }

        // Moisture: drainage area (fourth root, saturating) and water
        // proximity, combined as independent sources, then box-blurred.
        let saturation = self.settings.moisture_area.sqrt().sqrt() - 1.0;
        let reach = self.settings.moisture_reach;
        let raw: Vec<f64> = (0..columns * rows)
            .map(|i| {
                let drain = self.ground.drainage.as_ref().map_or(0.0, |area| {
                    ((area[i].max(0.0).sqrt().sqrt() - 1.0) / saturation).clamp(0.0, 1.0)
                });
                let d = f64::from(distance[i]) / reach;
                let near = 1.0 / (1.0 + d * d);
                1.0 - (1.0 - drain) * (1.0 - near)
            })
            .collect();
        let moisture = box_blur(&raw, columns, rows, self.settings.moisture_blur as usize);
        self.slope = slope;
        self.water_distance = distance;
        self.moisture = moisture.into_iter().map(|m| m as f32).collect();
    }

    /// Whether any band or the grass species read the sun and soil fields.
    fn uses_ecology_fields(&self) -> bool {
        let grass = &self.settings.grass;
        !grass.species.is_empty()
            || !grass.scatter.is_empty()
            || !grass.sun.is_unbounded()
            || !grass.soil.is_unbounded()
            || self.settings.layers.iter().any(|layer| {
                layer
                    .species
                    .iter()
                    .any(|s| !s.sun.is_unbounded() || !s.soil.is_unbounded())
            })
    }

    /// The sun and soil fields (#137), once over the window like slope and
    /// moisture, when something reads them.
    pub(super) fn compute_ecology_fields(&mut self) {
        if !self.uses_ecology_fields() {
            return;
        }
        let l = self.ground.lattice;
        let heights = crate::ecology::Heights {
            millimetres: &self.ground.heights,
            columns: l.columns as usize,
            rows: l.rows as usize,
            step: l.step as f64 / 100.0,
        };
        self.sun = crate::ecology::sun_field(
            &heights,
            self.settings.sun,
            self.settings.sun_reach,
            self.settings.soil_scale / 3.0,
        );
        self.soil = crate::ecology::soil_field(&heights, &self.moisture, self.settings.soil_scale);
    }

    /// Each layer's summed species density at every ground sample. Dart
    /// throwing evaluates its keep probability for every candidate of its
    /// halo, so it reads this field instead of every response and guide.
    pub(super) fn compute_density_fields(&mut self) {
        let l = self.ground.lattice;
        self.density_fields = (0..self.layers.len())
            .map(|layer| {
                // Exact capacity: a flattened iterator would grow by doubling.
                let mut field = Vec::with_capacity(l.len());
                for row in 0..i64::from(l.rows) {
                    for column in 0..i64::from(l.columns) {
                        let density: f64 =
                            self.species_densities(layer, l.x(column), l.z(row)).sum();
                        field.push(density as f32);
                    }
                }
                field
            })
            .collect();
    }

    pub(super) fn compute_guide_fields(&mut self) {
        let window = self.guides.window;
        let samples = window.columns as usize * window.rows as usize;
        // Rules any species or the grass names act as density guides, not
        // blend thinning.
        let mut density_rules: BTreeSet<&str> = BTreeSet::new();
        for layer in &self.settings.layers {
            for species in &layer.species {
                density_rules.extend(species.guides.keys().map(String::as_str));
            }
        }
        density_rules.extend(self.settings.grass.guides.keys().map(String::as_str));
        let blend = self.settings.blend_weight as f32;
        for (slot, guide_layer) in [GuideLayer::Scatter, GuideLayer::Cosmetic]
            .into_iter()
            .enumerate()
        {
            let classes = self.guides.protection(guide_layer);
            let weight = (0..samples)
                .map(|i| match classes[i] {
                    Protection::Exact => 0.0,
                    Protection::Free => 1.0,
                    Protection::Blend if self.guides.rule_bits.is_empty() => blend,
                    Protection::Blend => {
                        let bits = self.guides.rule_bits[i];
                        let thins = self.guides.rules.iter().any(|rule| {
                            let class = match guide_layer {
                                GuideLayer::Scatter => rule.2,
                                GuideLayer::Cosmetic => rule.3,
                            };
                            bits >> rule.0 & 1 == 1
                                && class == Protection::Blend
                                && !density_rules.contains(rule.1.as_str())
                        });
                        if thins { blend } else { 1.0 }
                    }
                })
                .collect();
            self.weight[slot] = weight;
        }

        let mut fields = Vec::new();
        let mut field_for = |guides: &BTreeMap<String, f64>| -> Option<usize> {
            let named: Vec<(u32, f64)> = guides
                .iter()
                .filter_map(|(name, factor)| self.guides.rule_bit(name).map(|bit| (bit, *factor)))
                .collect();
            if named.is_empty() || self.guides.rule_bits.is_empty() {
                return None;
            }
            let field = self
                .guides
                .rule_bits
                .iter()
                .map(|bits| {
                    named
                        .iter()
                        .filter(|(bit, _)| bits >> bit & 1 == 1)
                        .fold(1.0, |product, (_, factor)| product * factor)
                        as f32
                })
                .collect();
            fields.push(field);
            Some(fields.len() - 1)
        };
        for (layer, settings) in self.layers.iter_mut().zip(&self.settings.layers) {
            for (info, species) in layer.species.iter_mut().zip(&settings.species) {
                info.guide_field = field_for(&species.guides);
            }
        }
        self.grass_guide = field_for(&self.settings.grass.guides);
        self.guide_fields = fields;
    }

    /// Buckets every corridor segment, grown by the widest clearance any layer
    /// asks for, so a point's bucket holds every segment that can reach it.
    pub(super) fn index_corridors(&mut self) {
        let margin = self
            .settings
            .layers
            .iter()
            .zip(&self.layers)
            .map(|(layer, info)| {
                metres_cm(layer.road_clearance.max(layer.river_clearance)) + info.max_footprint
            })
            .max()
            .unwrap_or(0);
        let mut index: HashMap<(i64, i64), Vec<(u32, u32)>> = HashMap::new();
        for (c, corridor) in self.guides.corridors.iter().enumerate() {
            let grow = corridor.half_width + margin;
            let segments = corridor.points.len().saturating_sub(1).max(1);
            for s in 0..segments.min(corridor.points.len()) {
                let a = corridor.points[s];
                let b = corridor.points[(s + 1).min(corridor.points.len() - 1)];
                let bucket = |v: i64| v.div_euclid(CORRIDOR_BUCKET);
                for bz in bucket(a[1].min(b[1]) - grow)..=bucket(a[1].max(b[1]) + grow) {
                    for bx in bucket(a[0].min(b[0]) - grow)..=bucket(a[0].max(b[0]) + grow) {
                        index
                            .entry((bx, bz))
                            .or_default()
                            .push((c as u32, s as u32));
                    }
                }
            }
        }
        self.corridor_index = index;
    }

    /// Whether a root lies within a road's `road` or a river's
    /// `halfWidth + river` centimetres of its centre line.
    pub(super) fn corridor_hit(&self, x: i64, z: i64, road: i64, river: i64) -> bool {
        let key = (x.div_euclid(CORRIDOR_BUCKET), z.div_euclid(CORRIDOR_BUCKET));
        self.corridor_index.get(&key).is_some_and(|segments| {
            segments.iter().any(|&(c, s)| {
                let corridor = &self.guides.corridors[c as usize];
                let limit = corridor.half_width + if corridor.river { river } else { road };
                let end = (s as usize + 2).min(corridor.points.len());
                limit > 0
                    && corridor_distance_sq(&corridor.points[s as usize..end], x, z)
                        < (limit * limit) as f64
            })
        })
    }

    fn lattice_coords(&self, x: i64, z: i64) -> (f64, f64) {
        let l = self.ground.lattice;
        (
            (x - l.origin[0]) as f64 / l.step as f64,
            (z - l.origin[1]) as f64 / l.step as f64,
        )
    }

    pub(super) fn bilinear(&self, values: &[f32], x: i64, z: i64) -> f64 {
        let l = self.ground.lattice;
        let (fx, fz) = self.lattice_coords(x, z);
        bilinear_grid(
            values,
            l.columns as usize,
            l.rows as usize,
            fx,
            fz,
            |v: &f32| f64::from(*v),
        )
    }

    /// Final height at a root, millimetres.
    pub(super) fn height_mm(&self, x: i64, z: i64) -> f64 {
        let l = self.ground.lattice;
        let (fx, fz) = self.lattice_coords(x, z);
        bilinear_grid(
            &self.ground.heights,
            l.columns as usize,
            l.rows as usize,
            fx,
            fz,
            |v: &i32| f64::from(*v),
        )
    }

    fn source_coords(&self, x: i64, z: i64) -> (f64, f64) {
        let w = self.guides.window;
        (
            (x - i64::from(w.origin[0])) as f64 / f64::from(w.step),
            (z - i64::from(w.origin[1])) as f64 / f64::from(w.step),
        )
    }

    pub(super) fn source_bilinear(&self, values: &[f32], x: i64, z: i64) -> f64 {
        let w = self.guides.window;
        let (fx, fz) = self.source_coords(x, z);
        bilinear_grid(
            values,
            w.columns as usize,
            w.rows as usize,
            fx,
            fz,
            |v: &f32| f64::from(*v),
        )
    }

    /// The nearest source sample (ties toward the lower index, as the
    /// amplified terrain resolves areas).
    pub(super) fn nearest_source(&self, x: i64, z: i64) -> usize {
        let w = self.guides.window;
        let step = i64::from(w.step);
        let nearest = |value: i64, origin: i32, count: u32| {
            let offset = value - i64::from(origin);
            let index = offset.div_euclid(step);
            let fraction = offset.rem_euclid(step);
            (index + i64::from(2 * fraction > step)).clamp(0, i64::from(count) - 1) as usize
        };
        nearest(z, w.origin[1], w.rows) * w.columns as usize + nearest(x, w.origin[0], w.columns)
    }

    /// Whether a disc of `radius` round a root touches an exact sample of any
    /// protection layer `layer` obeys. Each source sample owns the square of
    /// half a step round it.
    pub(super) fn on_exact(&self, layer: usize, x: i64, z: i64, radius: i64) -> bool {
        let obeyed = &self.layers[layer].exact;
        let exact = |index: usize| {
            obeyed
                .iter()
                .any(|g| self.guides.protection(*g)[index] == Protection::Exact)
        };
        if radius == 0 {
            return exact(self.nearest_source(x, z));
        }
        let w = self.guides.window;
        let (step, half) = (i64::from(w.step), i64::from(w.step) / 2);
        let (ox, oz) = (i64::from(w.origin[0]), i64::from(w.origin[1]));
        let c0 = ((x - radius - half - ox).div_euclid(step)).max(0);
        let c1 = ((x + radius + half - ox).div_euclid(step) + 1).min(i64::from(w.columns) - 1);
        let r0 = ((z - radius - half - oz).div_euclid(step)).max(0);
        let r1 = ((z + radius + half - oz).div_euclid(step) + 1).min(i64::from(w.rows) - 1);
        for r in r0..=r1 {
            for c in c0..=c1 {
                let (sx, sz) = (ox + c * step, oz + r * step);
                let dx = ((x - sx).abs() - half).max(0);
                let dz = ((z - sz).abs() - half).max(0);
                if dx * dx + dz * dz < radius * radius
                    && exact(r as usize * w.columns as usize + c as usize)
                {
                    return true;
                }
            }
        }
        // The root's own nearest sample always counts.
        exact(self.nearest_source(x, z))
    }

    /// Whether a disc round a root touches authored water on the ground lattice.
    pub(super) fn on_water(&self, x: i64, z: i64, radius: i64) -> bool {
        let l = self.ground.lattice;
        let (fx, fz) = self.lattice_coords(x, z);
        let reach = radius as f64 / l.step as f64;
        let c0 = (fx - reach).floor().max(0.0) as i64;
        let c1 = ((fx + reach).ceil() as i64).min(i64::from(l.columns) - 1);
        let r0 = (fz - reach).floor().max(0.0) as i64;
        let r1 = ((fz + reach).ceil() as i64).min(i64::from(l.rows) - 1);
        for r in r0..=r1 {
            for c in c0..=c1 {
                let (sx, sz) = (l.x(c), l.z(r));
                let (dx, dz) = (sx - x, sz - z);
                if (dx * dx + dz * dz <= radius * radius
                    || (c == fx.round() as i64 && r == fz.round() as i64))
                    && self.ground.water[r as usize * l.columns as usize + c as usize]
                {
                    return true;
                }
            }
        }
        false
    }

    pub(super) fn in_window(&self, x: i64, z: i64) -> bool {
        let l = self.ground.lattice;
        x >= l.x(0)
            && z >= l.z(0)
            && x <= l.x(i64::from(l.columns) - 1)
            && z <= l.z(i64::from(l.rows) - 1)
    }

    pub(super) fn densities(&self, layer: usize, x: i64, z: i64) -> Vec<f64> {
        self.species_densities(layer, x, z).collect()
    }

    /// Each species' density at a root, without allocating: the callback of
    /// every dart-throwing candidate, halo included.
    pub(super) fn species_densities(
        &self,
        layer: usize,
        x: i64,
        z: i64,
    ) -> impl Iterator<Item = f64> + '_ {
        let settings = &self.settings.layers[layer];
        let elevation = self.height_mm(x, z) / 1000.0;
        let slope = self.bilinear(&self.slope, x, z);
        let moisture = self.bilinear(&self.moisture, x, z);
        let water = self.bilinear(&self.water_distance, x, z);
        let (sun, soil) = self.ecology_at(x, z);
        settings
            .species
            .iter()
            .zip(&self.layers[layer].species)
            .map(move |(species, info)| {
                let guide = info.guide_field.map_or(1.0, |field| {
                    self.source_bilinear(&self.guide_fields[field], x, z)
                });
                let mut density = species.density
                    * species.elevation.response(elevation)
                    * species.slope.response(slope)
                    * species.moisture.response(moisture)
                    * species.water_distance.response(water)
                    * guide;
                // Only bounded bands multiply, so settings without them keep their bits.
                if !species.sun.is_unbounded() {
                    density *= species.sun.response(sun);
                }
                if !species.soil.is_unbounded() {
                    density *= species.soil.response(soil);
                }
                density
            })
    }

    pub(super) fn area_at(&self, x: i64, z: i64) -> u16 {
        self.areas[self.nearest_source(x, z)]
    }

    pub(super) fn streams_of(&self, layer: usize, area: u16) -> (u64, u64) {
        self.streams
            .get(&area)
            .map_or((0, 0), |streams| streams[layer])
    }
}
