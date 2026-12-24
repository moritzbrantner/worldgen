//! Generation: dart throwing per area, the spacing pass across areas and species, the guide
//! filters and the placement of each survivor.

use std::collections::HashMap;

use hash_kernels::{cell_key2, fmix64};
use point_process_kernels::{Window, priority_dart_throwing};

use super::{
    Placement, PlacementOrigin, ScatterRect, ScatterWorkbench, settings::metres_cm, sort_placements,
};

/// A dart-throwing survivor of one area, before the cross-area and
/// cross-species spacing pass: a pure function of its candidate address
/// `(cx, cz, k)` and the shared context.
#[derive(Debug, Clone, Copy)]
struct Raw {
    area: u16,
    cx: i64,
    cz: i64,
    k: u32,
    x: i64,
    z: i64,
    species: usize,
    priority: u64,
}

impl Raw {
    /// Priority order of the spacing pass; ties break by the unique address.
    fn beats(&self, other: &Self) -> bool {
        (self.priority, self.cz, self.cx, self.k) > (other.priority, other.cz, other.cx, other.k)
    }

    /// A per-candidate value of `stream`: the cell hash with the candidate
    /// index folded into the salt.
    fn hash(&self, stream: u64, salt: u32) -> u64 {
        cell_hash(stream, self.cx, self.cz, salt | (self.k << 8))
    }
}

const SALT_SPECIES: u32 = 4;

const SALT_PRIORITY: u32 = 5;

const SALT_YAW: u32 = 11;

const SALT_SCALE: u32 = 12;

const SALT_STRETCH: u32 = 13;

const SALT_ASSET: u32 = 14;

const SALT_LOD: u32 = 15;

const SALT_BLEND: u32 = 16;

/// A hash of a key, a cell and a salt stream: no state is advanced, so a value
/// depends only on its own inputs. rust-kernels' `cell_key2` (unique per cell
/// for one stream key), finished with `fmix64` so every bit avalanches and
/// `% n` stays fair. Cells are far fewer than 2^31 per axis in any window.
fn cell_hash(key: u64, cx: i64, cz: i64, salt: u32) -> u64 {
    fmix64(cell_key2(key, cx as i32, cz as i32, salt))
}

fn unit(hash: u64) -> f64 {
    (hash >> 11) as f64 / (1u64 << 53) as f64
}

impl ScatterWorkbench {
    /// The area owning the centre of the kernel cell `(cx, cz)`.
    fn cell_area(&self, layer: usize, cx: i64, cz: i64) -> u16 {
        let cell = self.layers[layer].cell;
        let centre = |c: i64| ((c as f64 + 0.5) * cell).floor() as i64;
        self.area_at(centre(cx), centre(cz))
    }

    /// The dart-throwing survivors of every area with roots in `rect`. Each
    /// area throws with its own ecology stream over the candidates whose cell
    /// centre it owns; the kernel evaluates its own halo, so the result is
    /// the global set cut to `rect` for any `rect`.
    fn darts(&self, layer: usize, rect: ScatterRect) -> Vec<Raw> {
        let info = &self.layers[layer];
        let candidates = f64::from(info.dart.candidates_per_cell);
        // Keep probability per unit density: a cell's area in m² over its
        // candidates, so the kept candidates have the ecological density.
        let per_density = (info.cell / 100.0) * (info.cell / 100.0) / candidates;
        let mut raws = Vec::new();
        for (&area, bounds) in &self.area_bounds {
            let Some(clip) = bounds.intersect(&rect) else {
                continue;
            };
            let (ecology, _) = self.streams_of(layer, area);
            let keep = |p: [f64; 2]| {
                let (x, z) = (p[0].floor() as i64, p[1].floor() as i64);
                let (cx, cz) = (
                    (p[0] / info.cell).floor() as i64,
                    (p[1] / info.cell).floor() as i64,
                );
                if !self.in_window(x, z) || self.cell_area(layer, cx, cz) != area {
                    return 0.0;
                }
                self.bilinear(&self.density_fields[layer], x, z) * per_density
            };
            let block = info.block;
            for bz in clip.min[1].div_euclid(block)..=(clip.max[1] - 1).div_euclid(block) {
                for bx in clip.min[0].div_euclid(block)..=(clip.max[0] - 1).div_euclid(block) {
                    let Some(part) = clip.intersect(&ScatterRect {
                        min: [bx * block, bz * block],
                        max: [(bx + 1) * block, (bz + 1) * block],
                    }) else {
                        continue;
                    };
                    let window = Window::new(
                        [part.min[0] as f64, part.min[1] as f64],
                        [part.max[0] as f64, part.max[1] as f64],
                    );
                    let thrown = priority_dart_throwing(ecology, window, &info.dart, keep)
                        .expect("validated dart-throwing parameters and block size");
                    for point in thrown.points {
                        let (cx, cz) = (i64::from(point.id.cell[0]), i64::from(point.id.cell[1]));
                        let (x, z) = (
                            point.position[0].floor() as i64,
                            point.position[1].floor() as i64,
                        );
                        // Exact ownership even where the callback's floor
                        // and the kernel's cell disagree by rounding.
                        if self.cell_area(layer, cx, cz) != area {
                            continue;
                        }
                        let mut raw = Raw {
                            area,
                            cx,
                            cz,
                            k: point.id.k,
                            x,
                            z,
                            species: 0,
                            priority: 0,
                        };
                        let densities = self.densities(layer, x, z);
                        let total: f64 = densities.iter().sum();
                        if total <= 0.0 {
                            continue;
                        }
                        let mut pick = unit(raw.hash(ecology, SALT_SPECIES)) * total;
                        raw.species = densities.len() - 1;
                        for (index, density) in densities.iter().enumerate() {
                            if pick < *density {
                                raw.species = index;
                                break;
                            }
                            pick -= density;
                        }
                        if densities[raw.species] <= 0.0 {
                            let Some(last) = densities.iter().rposition(|d| *d > 0.0) else {
                                continue;
                            };
                            raw.species = last;
                        }
                        raw.priority = raw.hash(ecology, SALT_PRIORITY);
                        raws.push(raw);
                    }
                }
            }
        }
        raws
    }

    /// The final placements of one layer with roots in `rect`, at full detail.
    /// `earlier` holds the final placements of the layers this one keeps
    /// clear of, at least within their clearance of `rect`.
    fn layer_placements(
        &self,
        layer: usize,
        rect: ScatterRect,
        earlier: &[Placement],
    ) -> Vec<Placement> {
        let info = &self.layers[layer];
        // Spacing context: every dart within one reach of `rect`.
        let raws = self.darts(layer, rect.grow(info.reach));
        let bucket = info.reach.max(1);
        let mut grid: HashMap<(i64, i64), Vec<usize>> = HashMap::with_capacity(raws.len());
        for (index, raw) in raws.iter().enumerate() {
            grid.entry((raw.x.div_euclid(bucket), raw.z.div_euclid(bucket)))
                .or_default()
                .push(index);
        }
        let accepted: Vec<&Placement> = self
            .accepted
            .iter()
            .filter(|p| {
                let grown = rect.grow(info.reach + info.clearance + 2 * info.max_footprint);
                grown.contains(p.position[0], p.position[2])
            })
            .collect();

        let mut placements = Vec::new();
        for raw in raws.iter().filter(|raw| rect.contains(raw.x, raw.z)) {
            // Matérn II across areas and spacings: within one area the kernel
            // already keeps the smallest spacing.
            let spacing = info.species[raw.species].spacing;
            let (bx, bz) = (raw.x.div_euclid(bucket), raw.z.div_euclid(bucket));
            let suppressed = (bz - 1..=bz + 1).any(|gz| {
                (bx - 1..=bx + 1).any(|gx| {
                    grid.get(&(gx, gz)).into_iter().flatten().any(|&other| {
                        let other = &raws[other];
                        let limit = spacing.max(info.species[other.species].spacing);
                        let (dx, dz) = (other.x - raw.x, other.z - raw.z);
                        dx * dx + dz * dz < limit * limit && other.beats(raw)
                    })
                })
            });
            if suppressed {
                continue;
            }
            let placement = self.place(layer, raw);
            if self.excluded(layer, raw, &placement, earlier, &accepted) {
                continue;
            }
            placements.push(placement);
        }
        placements.extend(
            self.accepted
                .iter()
                .filter(|p| self.settings.layers[layer].id == p.layer)
                .filter(|p| rect.contains(p.position[0], p.position[2]))
                .cloned(),
        );
        placements
    }

    /// The guide filters: they only ever remove a placement.
    fn excluded(
        &self,
        layer: usize,
        raw: &Raw,
        placement: &Placement,
        earlier: &[Placement],
        accepted: &[&Placement],
    ) -> bool {
        let settings = &self.settings.layers[layer];
        let info = &self.layers[layer];
        let (x, z) = (placement.position[0], placement.position[2]);
        let footprint = i64::from(placement.footprint);
        let tested = self.footprint_for(placement);
        if self.on_exact(layer, x, z, tested)
            || self.on_water(x, z, tested)
            || self.guides.on_settlement(x, z, footprint)
        {
            return true;
        }
        // Blend: survive with the local weight, from the scatter stream.
        let weight = info
            .exact
            .iter()
            .map(|g| self.source_bilinear(&self.weight[*g as usize], x, z))
            .fold(1.0f64, f64::min);
        let (_, scatter) = self.streams_of(layer, raw.area);
        if weight < 1.0 && unit(raw.hash(scatter, SALT_BLEND)) >= weight {
            return true;
        }
        let road = metres_cm(settings.road_clearance) + footprint;
        let river = metres_cm(settings.river_clearance) + footprint;
        if self.corridor_hit(x, z, road, river) {
            return true;
        }
        let point = metres_cm(settings.point_clearance) + footprint;
        if self.guides.points.iter().any(|p| {
            let (dx, dz) = (p.at[0] - x, p.at[1] - z);
            dx * dx + dz * dz < point * point
        }) {
            return true;
        }
        let spacing = metres_cm(
            settings.species[self.species_index(layer, &placement.species)]
                .spacing
                .unwrap_or(settings.spacing),
        );
        for other in accepted {
            if other.id == placement.id {
                return true;
            }
            let (dx, dz) = (other.position[0] - x, other.position[2] - z);
            let limit = if other.layer == placement.layer {
                spacing.max(self.accepted_spacing(other))
            } else if self.clears(layer, &other.layer) {
                info.clearance + footprint + i64::from(other.footprint)
            } else {
                0
            };
            if dx * dx + dz * dz < limit * limit {
                return true;
            }
        }
        earlier.iter().any(|other| {
            let limit = info.clearance + footprint + i64::from(other.footprint);
            let (dx, dz) = (other.position[0] - x, other.position[2] - z);
            dx * dx + dz * dz < limit * limit
        })
    }

    /// The placement of a raw candidate: root height, yaw, scale, asset and
    /// LOD from the scatter stream.
    fn place(&self, layer: usize, raw: &Raw) -> Placement {
        let settings = &self.settings.layers[layer];
        let species = &settings.species[raw.species];
        let (cx, cz, k) = (raw.cx, raw.cz, raw.k);
        let (_, scatter) = self.streams_of(layer, raw.area);
        let pick = |salt| unit(raw.hash(scatter, salt));
        let lerp = |[a, b]: [f64; 2], t: f64| a + (b - a) * t;
        let horizontal = lerp(species.scale, pick(SALT_SCALE));
        let vertical = horizontal * lerp(species.stretch, pick(SALT_STRETCH));
        let thousandths = |s: f64| (s * 1000.0).round().max(1.0) as u32;
        let asset =
            &species.assets[(raw.hash(scatter, SALT_ASSET) % species.assets.len() as u64) as usize];
        let lod = if settings.lod_levels > 1 {
            (pick(SALT_LOD) * f64::from(settings.lod_levels)).floor() as u8
        } else {
            0
        };
        Placement {
            id: format!("{}:{cx}:{cz}:{k}", settings.id),
            layer: settings.id.clone(),
            species: species.id.clone(),
            asset: asset.clone(),
            kind: settings.kind,
            origin: PlacementOrigin::Generated,
            position: [
                raw.x,
                (self.height_mm(raw.x, raw.z) / 10.0).round() as i64,
                raw.z,
            ],
            yaw: (raw.hash(scatter, SALT_YAW) >> 48) as u16,
            scale: [
                thousandths(horizontal),
                thousandths(vertical),
                thousandths(horizontal),
            ],
            footprint: (species.footprint * horizontal * 100.0).round() as u32,
            collision: species.collision,
            lod: lod.min(settings.lod_levels - 1),
        }
    }

    /// Every placement with its root in `rect`, at LOD `lod` and coarser
    /// (`u8::MAX` for full detail), in canonical order. Any tiling of a
    /// window, in any order, at any LOD, yields subsets of the same records.
    pub fn generate(&self, rect: ScatterRect, lod: u8) -> Vec<Placement> {
        // Each layer once, over `rect` grown by the context later layers
        // need of it for their clearances.
        let count = self.layers.len();
        let mut grow = vec![0i64; count];
        for layer in (0..count).rev() {
            let info = &self.layers[layer];
            for &other in &info.clear_of {
                let reach = grow[layer]
                    + info.clearance
                    + info.max_footprint
                    + self.layers[other].max_footprint;
                grow[other] = grow[other].max(reach);
            }
        }
        let mut layers: Vec<Vec<Placement>> = Vec::with_capacity(count);
        for layer in 0..count {
            let earlier: Vec<Placement> = self.layers[layer]
                .clear_of
                .iter()
                .flat_map(|&other| layers[other].iter().cloned())
                .collect();
            layers.push(self.layer_placements(layer, rect.grow(grow[layer]), &earlier));
        }
        let mut placements: Vec<Placement> = layers
            .into_iter()
            .flatten()
            .filter(|p| p.lod <= lod && rect.contains(p.position[0], p.position[2]))
            .collect();
        sort_placements(&mut placements, &self.settings);
        placements
    }
}
