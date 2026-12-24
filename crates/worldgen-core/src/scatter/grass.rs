//! The runtime grass and scatter-species coverage over the ground lattice.

use noise_kernels::{Lattice, value2};

use super::{GuideLayer, SCATTER_CHANNELS, ScatterWorkbench};
use crate::{Protection, SampleLattice, derive_seed};

/// One grass species' coverage (`ScatterWorkbench::grass_species`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GrassSpeciesCoverage {
    pub id: String,
    pub coverage: GrassCoverage,
}

/// One scatter species' coverage (`ScatterWorkbench::scatter_species`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScatterSpeciesCoverage {
    pub id: String,
    pub channel: u8,
    pub coverage: GrassCoverage,
}

/// The scatter's coverage channels over the ground lattice (#173), in
/// render-engine's `GrassTile::scatter` layout: [`SCATTER_CHANNELS`] UNORM8
/// per sample, columns along +X, rows along +Z.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScatterChannels {
    pub lattice: SampleLattice,
    pub channels: Vec<[u8; SCATTER_CHANNELS]>,
}

/// Runtime grass coverage over the ground lattice: linear UNORM8 weight per
/// sample, columns along +X, rows along +Z (asset-tooling's mask layout).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GrassCoverage {
    pub lattice: SampleLattice,
    pub coverage: Vec<u8>,
}

/// Smooth value noise in [0, 1) on the integer lattice of `key`.
fn value_noise(key: u64, x: f64, z: f64) -> f64 {
    value2(&Lattice::new(key), x, z) * 0.5 + 0.5
}

/// A coverage value 0–1 as UNORM8.
fn quantize(value: f64) -> u8 {
    (value.clamp(0.0, 1.0) * 255.0).round() as u8
}

impl ScatterWorkbench {
    /// The runtime grass coverage over the whole ground lattice. Pointwise
    /// over the shared context, so any tile of it is the same bytes.
    pub fn grass(&self) -> GrassCoverage {
        let (values, _) = self.grass_values();
        GrassCoverage {
            lattice: self.ground.lattice,
            coverage: values.iter().map(|v| quantize(*v)).collect(),
        }
    }

    /// The grass coverage split between `GrassSettings::species` (#137): at
    /// every sample each species takes its weight times its responses (its
    /// `sun` the exposure under the canopy) over the sum of all of them. Empty
    /// without grass species. Pointwise like `grass`, so tile-invariant.
    pub fn grass_species(&self) -> Vec<GrassSpeciesCoverage> {
        let species = &self.settings.grass.species;
        if species.is_empty() {
            return Vec::new();
        }
        let l = self.ground.lattice;
        let (values, canopy) = self.grass_values();
        let shares = self.grass_shares(&values, &canopy);
        species
            .iter()
            .zip(shares)
            .map(|(s, values)| GrassSpeciesCoverage {
                id: s.id.clone(),
                coverage: GrassCoverage {
                    lattice: l,
                    coverage: values.iter().map(|v| quantize(*v)).collect(),
                },
            })
            .collect()
    }

    /// Each grass species' coverage before quantization (`grass_species`),
    /// from the total coverage and the canopy shade per sample.
    fn grass_shares(&self, values: &[f64], canopy: &[f32]) -> Vec<Vec<f64>> {
        let species = &self.settings.grass.species;
        let mut out: Vec<Vec<f64>> = vec![Vec::with_capacity(values.len()); species.len()];
        let mut responses = vec![0.0f64; species.len()];
        for (i, &total) in values.iter().enumerate() {
            let elevation = f64::from(self.ground.heights[i]) / 1000.0;
            let shade = canopy.get(i).map_or(0.0, |s| f64::from(*s));
            let sun = f64::from(self.sun[i]) * (1.0 - shade);
            let mut sum = 0.0;
            for (k, s) in species.iter().enumerate() {
                responses[k] = s.weight
                    * s.elevation.response(elevation)
                    * s.slope.response(f64::from(self.slope[i]))
                    * s.moisture.response(f64::from(self.moisture[i]))
                    * s.water_distance.response(f64::from(self.water_distance[i]))
                    * s.sun.response(sun)
                    * s.soil.response(f64::from(self.soil[i]));
                sum += responses[k];
            }
            for (k, column) in out.iter_mut().enumerate() {
                column.push(if sum > 0.0 {
                    total * responses[k] / sum
                } else {
                    0.0
                });
            }
        }
        out
    }

    /// Each scatter species' coverage (`GrassSettings::scatter`, #173): its
    /// `coverage` times its responses (elevation, slope, moisture, water
    /// distance, the shaded sun, soil and the canopy's shade), times its grass
    /// species' coverage when it names one. None where the grass is excluded
    /// (water, settlements, exactly protected ground). Empty without scatter
    /// species. Pointwise like `grass`, so tile-invariant.
    pub fn scatter_species(&self) -> Vec<ScatterSpeciesCoverage> {
        let scatter = &self.settings.grass.scatter;
        if scatter.is_empty() {
            return Vec::new();
        }
        let l = self.ground.lattice;
        let (values, canopy) = self.grass_values();
        let shares = if scatter.iter().any(|s| s.grass.is_some()) {
            self.grass_shares(&values, &canopy)
        } else {
            Vec::new()
        };
        let columns = l.columns as usize;
        scatter
            .iter()
            .map(|s| {
                let grass = s
                    .grass
                    .as_deref()
                    .and_then(|id| self.settings.grass.species.iter().position(|g| g.id == id));
                let coverage = (0..l.len())
                    .map(|i| {
                        let (c, r) = ((i % columns) as i64, (i / columns) as i64);
                        if self.bare(l.x(c), l.z(r), i) {
                            return 0;
                        }
                        let elevation = f64::from(self.ground.heights[i]) / 1000.0;
                        let shade = canopy.get(i).map_or(0.0, |v| f64::from(*v));
                        let sun = f64::from(self.sun[i]) * (1.0 - shade);
                        let among = grass.map_or(1.0, |g| shares[g][i]);
                        quantize(
                            s.coverage
                                * among
                                * s.elevation.response(elevation)
                                * s.slope.response(f64::from(self.slope[i]))
                                * s.moisture.response(f64::from(self.moisture[i]))
                                * s.water_distance.response(f64::from(self.water_distance[i]))
                                * s.sun.response(sun)
                                * s.soil.response(f64::from(self.soil[i]))
                                * s.canopy.response(shade),
                        )
                    })
                    .collect();
                ScatterSpeciesCoverage {
                    id: s.id.clone(),
                    channel: s.channel,
                    coverage: GrassCoverage {
                        lattice: l,
                        coverage,
                    },
                }
            })
            .collect()
    }

    /// The scatter species' coverage merged into render-engine's
    /// [`SCATTER_CHANNELS`] channels per sample (#173), its
    /// `GrassTile::scatter`: each channel the largest coverage of its species,
    /// 0 where none grows on it. Empty without scatter species.
    pub fn scatter_channels(&self) -> ScatterChannels {
        let lattice = self.ground.lattice;
        let species = self.scatter_species();
        if species.is_empty() {
            return ScatterChannels {
                lattice,
                channels: Vec::new(),
            };
        }
        let mut channels = vec![[0u8; SCATTER_CHANNELS]; lattice.len()];
        for s in &species {
            let k = usize::from(s.channel);
            for (sample, &v) in channels.iter_mut().zip(&s.coverage.coverage) {
                sample[k] = sample[k].max(v);
            }
        }
        ScatterChannels { lattice, channels }
    }

    /// Whether the ground at sample `i` (at `x`, `z`) grows neither grass nor
    /// scatter: water, a settlement or exactly protected ground.
    fn bare(&self, x: i64, z: i64, i: usize) -> bool {
        self.ground.water[i]
            || self.guides.on_settlement(x, z, 0)
            || [GuideLayer::Scatter, GuideLayer::Cosmetic]
                .iter()
                .any(|g| self.guides.protection(*g)[self.nearest_source(x, z)] == Protection::Exact)
    }

    /// The grass coverage before quantization, and the canopy shade per sample
    /// (empty without `GrassSettings::canopy`).
    fn grass_values(&self) -> (Vec<f64>, Vec<f32>) {
        let l = self.ground.lattice;
        let grass = &self.settings.grass;
        let canopy = self.canopy_shade();
        let seed = grass.seed.unwrap_or_else(|| {
            derive_seed(
                derive_seed(self.base_seed, "layer", "scatter"),
                "scatter-layer",
                "grass",
            )
        });
        let wavelength = (grass.patch * 100.0).max(1.0);
        let mut coverage = Vec::with_capacity(l.len());
        let obeyed = [GuideLayer::Scatter, GuideLayer::Cosmetic];
        for r in 0..i64::from(l.rows) {
            for c in 0..i64::from(l.columns) {
                let (x, z) = (l.x(c), l.z(r));
                let i = r as usize * l.columns as usize + c as usize;
                if self.bare(x, z, i) {
                    coverage.push(0.0);
                    continue;
                }
                let weight = obeyed
                    .iter()
                    .map(|g| self.source_bilinear(&self.weight[*g as usize], x, z))
                    .fold(1.0f64, f64::min);
                let guide = self
                    .grass_guide
                    .map_or(1.0, |f| self.source_bilinear(&self.guide_fields[f], x, z));
                let noise = value_noise(seed, x as f64 / wavelength, z as f64 / wavelength);
                let patch = 1.0 - grass.contrast * (1.0 - noise);
                let mut value = grass.slope.response(f64::from(self.slope[i]))
                    * grass.moisture.response(f64::from(self.moisture[i]))
                    * grass
                        .water_distance
                        .response(f64::from(self.water_distance[i]))
                    * guide
                    * weight
                    * patch;
                // #137: each term only when set, so the default keeps its bits.
                let shade = canopy.get(i).map_or(0.0, |s| f64::from(*s));
                if !canopy.is_empty() {
                    value *= 1.0 - shade;
                }
                if !grass.sun.is_unbounded() {
                    value *= grass.sun.response(f64::from(self.sun[i]) * (1.0 - shade));
                }
                if !grass.soil.is_unbounded() {
                    value *= grass.soil.response(f64::from(self.soil[i]));
                }
                coverage.push(value.clamp(0.0, 1.0));
            }
        }
        (coverage, canopy)
    }

    /// The canopy's shade per ground sample (#137): the crowns of the
    /// `GrassSettings::canopy` layers' final placements over the window.
    pub(super) fn canopy_shade(&self) -> Vec<f32> {
        let Some(canopy) = &self.settings.grass.canopy else {
            return Vec::new();
        };
        let crowns: Vec<crate::ecology::Crown> = self
            .generate(self.window_rect(), u8::MAX)
            .into_iter()
            .filter(|p| canopy.layers.contains(&p.layer))
            .map(|p| crate::ecology::Crown {
                x: p.position[0],
                z: p.position[2],
                radius: canopy.radius * f64::from(p.scale[0]) / 1000.0,
            })
            .collect();
        let l = self.ground.lattice;
        crate::ecology::canopy_field(
            [l.x(0), l.z(0)],
            l.step,
            l.columns as usize,
            l.rows as usize,
            &crowns,
            canopy.shade,
            canopy.edge,
        )
    }
}
