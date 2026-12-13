//! The layers a chunk draws and the one material each draws with (#123, #127): terrain,
//! overhang, water, the primitives' trunks, crowns, shrubs and rock stand-ins, and the far
//! terrain. The native viewer and the browser's WebGPU lane both build their `World`'s layers
//! here ([`Layers::new`]); the WebGL 2 lane mirrors these values in three-lighting.

use std::collections::BTreeMap;

use glam::{Vec2, Vec3, Vec4};
use render_engine::{
    layered::{Cover, LayerLibrary, LayerProjection, LayeredSurface, Overlay, SurfaceLayer},
    material::{
        Channel, DetailNormal, FlowSpace, Mapping, Moss, Sampling, StandardMaterial, SurfaceMask,
        TextureData, WaterMaterial, WaterReflections, Wetness,
    },
    mesh::MeshData,
    quality::{QualityProfile, ResolvedQuality},
    renderer::{Renderer, Viewport},
    world::{MaterialId, MeshId, ShadowCasting, TextureId, World},
};

use render_engine_kits::{
    Files, Kit, Loader,
    scene::{TextureRef, read_materials},
    surface::SurfaceDetailSet,
    texture::{self, Encoding},
};

use crate::{
    forest::Bark,
    kits::{TERRAIN_LAYERS, terrain_entry},
    props,
    rocks::Detail as RockDetail,
};

/// The mean of channel `channel` of a texture's RGBA8 `levels`, from its smallest mip.
fn mean_channel(levels: &[Vec<u8>], channel: usize) -> f32 {
    let Some(level) = levels.last() else {
        return 0.95;
    };
    let texels = level.chunks_exact(4);
    let count = texels.len().max(1) as f32;
    texels.map(|texel| f32::from(texel[channel])).sum::<f32>() / count / 255.0
}

/// Grid quantum of compact terrain positions, metres: a power of two, so a world coordinate on
/// the grid is exact in `f32` and neighbouring chunks, which share border vertices, keep sharing
/// them in render-engine's compact vertices (#76).
pub const POSITION_QUANTUM: f32 = 1.0 / 128.0;
/// Water depth, metres, at which a water vertex's alpha reaches 1: the water material reads
/// `fallback_depth × alpha` where nothing is drawn behind it.
pub const WATER_FALLBACK_DEPTH: f32 = 3.0;

/// The layers a chunk draws, each with its own material.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Layer {
    Terrain,
    Overhang,
    Water,
    Trunk,
    Crown,
    Shrub,
    Rock,
    /// The outpost kit's buildings (#126): many materials, so not in [`Layer::ALL`].
    Building,
    /// The forests' kit plants (#155): many materials, so not in [`Layer::ALL`].
    Forest,
    /// The rock kits' pieces (`docs/rocks.md`): many materials, so not in [`Layer::ALL`];
    /// [`Layer::Rock`] draws the stand-ins.
    Rocks,
    /// The simplified far terrain beyond the shown chunks (#150).
    Far,
}

impl Layer {
    /// The layers with one material each.
    pub const ALL: [Self; 8] = [
        Self::Far,
        Self::Terrain,
        Self::Overhang,
        Self::Water,
        Self::Trunk,
        Self::Crown,
        Self::Shrub,
        Self::Rock,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Self::Terrain => "terrain",
            Self::Overhang => "overhang",
            Self::Water => "water",
            Self::Trunk => "trunk",
            Self::Crown => "crown",
            Self::Shrub => "shrub",
            Self::Rock => "rock",
            Self::Building => "building",
            Self::Far => "far",
            Self::Forest => "forest",
            Self::Rocks => "rocks",
        }
    }
}

/// A linear colour from an sRGB hex value.
pub fn srgb(hex: u32) -> Vec4 {
    let channel = |shift: u32| {
        let encoded = ((hex >> shift) & 0xff) as f32 / 255.0;
        if encoded <= 0.040_45 {
            encoded / 12.92
        } else {
            ((encoded + 0.055) / 1.055).powf(2.4)
        }
    };
    Vec4::new(channel(16), channel(8), channel(0), 1.0)
}

/// The river and lakes' water (#124; the WebGL 2 lane takes the same values). The mesh carries
/// the flow plane as UVs in metres, u downstream, and the local current and the foam its shore
/// allows as vertex colour: a clear stream, fastest mid-river, slack at the banks and still on
/// the lakes, with small waves, foam only in the shallowest margins and caustics on the visible
/// bed.
pub fn water_material() -> WaterMaterial {
    WaterMaterial {
        flow: Vec2::new(0.6, 0.0),
        flow_space: FlowSpace::Uv,
        vertex_inputs: true,
        ripple_scale: 0.9,
        ripple_strength: 0.05,
        waves: 0.04,
        wave_length: 0.6,
        foam: 0.45,
        foam_depth: 0.15,
        foam_width: 0.5,
        caustics: 0.15,
        caustic_scale: 0.6,
        fallback_depth: WATER_FALLBACK_DEPTH,
        ..WaterMaterial::default()
    }
}

/// The water's local reflections of the banks and trees on `viewport` (#124) unless the profile
/// is low: a device's only, WebGL 2 draws none. The profile's water effects are in the scene's
/// view settings ([`crate::chunks::ChunkScene::view_settings`]).
pub fn apply_water_reflections(
    renderer: &Renderer,
    viewport: &mut Viewport,
    quality: &ResolvedQuality,
) {
    // Every plane draws: render-engine's hidden-water skip (`skip_hidden`, #307) begins
    // occlusion queries in a main-pass part without a query set on WebGPU, which invalidates
    // the frame's command buffer (a black frame).
    let reflections = (quality.profile != QualityProfile::Low).then(|| WaterReflections {
        skip_hidden: false,
        ..WaterReflections::default()
    });
    viewport.set_water_reflections(renderer, reflections);
}

/// A layer's detail normal map from asset-tooling's surface-detail set (#127): its texture in
/// the `World`, the metres one repeat covers, the descriptor's strength and fade.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Detail {
    pub texture: TextureId,
    pub tile_metres: f32,
    pub strength: f32,
    pub fade: [f32; 2],
}

impl Detail {
    /// The rock layer's form of it ([`crate::rocks::Detail`]).
    pub fn rocks(self) -> RockDetail {
        RockDetail {
            texture: self.texture,
            tile_metres: self.tile_metres,
            strength: self.strength,
            fade: self.fade,
        }
    }
}

/// The surface-detail maps the dressed layers use (#127), by the set's map names.
pub const DETAIL_MAPS: [&str; 4] = [
    "ground-soil-litter",
    "stone-rough",
    "bark-conifer",
    // The broadleaves' bark (#155).
    "bark-broadleaf",
];

/// The detail maps of the dressed layers (#127): `None` until they are set.
#[derive(Clone, Copy, Debug, Default)]
pub struct Dressing {
    pub terrain: Option<Detail>,
    pub rock: Option<Detail>,
    pub trunk: Option<Detail>,
    /// The broadleaves' bark (#155); the conifers' is `trunk`'s.
    pub bark_broadleaf: Option<Detail>,
}

impl Dressing {
    /// asset-tooling's surface-detail set (#127) through render-engine's kit reader
    /// (`SurfaceDetailSet`): the maps of [`DETAIL_MAPS`] in `world` (once through `loader`),
    /// with the descriptor's tile size, strength and fade.
    pub fn load<F: Files>(
        world: &mut World,
        loader: &mut Loader,
        kit: &Kit<F>,
    ) -> Result<Self, String> {
        let set = SurfaceDetailSet::read(kit).map_err(|e| e.to_string())?;
        let mut failed = None;
        let dressing = Self::from_maps(|name| {
            let map = set.maps.get(name)?;
            match loader.texture(world, kit, &map.texture) {
                Ok(texture) => Some(Detail {
                    texture,
                    tile_metres: map.tile_metres,
                    strength: map.strength,
                    fade: [set.fade.0, set.fade.1],
                }),
                Err(error) => {
                    failed = Some(error.to_string());
                    None
                }
            }
        });
        match failed {
            Some(error) => Err(error),
            None if DETAIL_MAPS.iter().all(|m| set.maps.contains_key(*m)) => Ok(dressing),
            None => Err(format!("{} of {} maps", set.maps.len(), DETAIL_MAPS.len())),
        }
    }

    /// The dressing of [`DETAIL_MAPS`], each looked up by its map name.
    pub fn from_maps(mut detail: impl FnMut(&str) -> Option<Detail>) -> Self {
        let [terrain, rock, trunk, bark_broadleaf] = DETAIL_MAPS.map(&mut detail);
        Self {
            terrain,
            rock,
            trunk,
            bark_broadleaf,
        }
    }

    /// The bark the forests' kits draw with (#155).
    pub fn bark(&self) -> Bark {
        Bark {
            broadleaf: self.bark_broadleaf.map(|d| d.texture),
            conifer: self.trunk.map(|d| d.texture),
        }
    }

    /// The stone detail the rock kits' pieces draw with (`docs/rocks.md`).
    pub fn rock_detail(&self) -> Option<RockDetail> {
        self.rock.map(Detail::rocks)
    }
}

/// World-mapped sampling of the detail map: the layers have no UVs, and the ground's mapping
/// runs on across chunks and instances. Triplanar, so slopes, boulders and trunks do not smear;
/// flat ground reads one projection.
fn world_mapped(detail: Option<Detail>) -> (Option<Sampling>, Option<DetailNormal>) {
    let Some(detail) = detail else {
        return (None, None);
    };
    let sampling = Sampling {
        mapping: Mapping::Triplanar {
            metres_per_tile: detail.tile_metres,
            sharpness: 4.0,
            skip_below: 0.05,
        },
        ..Sampling::default()
    };
    let normal = DetailNormal {
        texture: detail.texture,
        uv_scale: 1.0,
        strength: detail.strength,
        fade_start: detail.fade[0],
        fade_end: detail.fade[1],
    };
    (Some(sampling), Some(normal))
}

/// The ground (#127; the WebGL 2 lane takes the same values): the chunk's vertex colours, soil
/// and litter detail, and wet banks from the vertex alpha (`ChunkSnapshot::wetness`). Wet ground
/// is already darkened in the colours, so wetness only smooths it to a sheen. With the terrain
/// kit's layers (`ground`), the ground is textured instead: the layers bring their own normals,
/// so it takes no detail normal.
pub fn terrain_material(detail: Option<Detail>, ground: Option<&GroundLayers>) -> StandardMaterial {
    let (sampling, detail_normal) = match ground {
        Some(_) => (None, None),
        None => world_mapped(detail),
    };
    StandardMaterial {
        base_color: Vec4::ONE,
        perceptual_roughness: 0.92,
        sampling,
        detail_normal,
        layered: ground.map(|ground| ground.surface),
        wetness: Some(Wetness {
            darkening: 0.0,
            perceptual_roughness: 0.3,
            mask: SurfaceMask::VertexColor(Channel::A),
            ..Wetness::SOAKED
        }),
        ..StandardMaterial::default()
    }
}

/// The textured ground (#127; the WebGL 2 lane's `terrainKit.ts` blends the same):
/// asset-tooling's scanned ground materials as render-engine layers, mapped in the world so they
/// run on across chunks. Grass lies everywhere; the forests' litter covers by each vertex's red
/// mask, the banks' gravel by its blue and exposed rock by its green ([`Self::mask`]).
#[derive(Clone, Copy, Debug)]
pub struct GroundLayers {
    pub surface: LayeredSurface,
    /// Each layer's mean colour (linear), in the blend's order.
    pub means: [Vec3; 4],
}

impl GroundLayers {
    /// Grass, forest litter, gravel and rock ([`TERRAIN_LAYERS`]' order), their textures layers
    /// of `library`.
    pub fn new(library: LayerLibrary, layers: [SurfaceLayer; 4], means: [Vec3; 4]) -> Self {
        let [grass, forest, gravel, rock] = layers;
        let overlay = |layer, channel| Overlay {
            layer,
            cover: Cover::mask(channel),
        };
        Self {
            surface: LayeredSurface {
                projection: LayerProjection::World,
                ..LayeredSurface::new(library, grass)
                    .with(overlay(forest, Channel::R))
                    .with(overlay(gravel, Channel::B))
                    .with(overlay(rock, Channel::G))
            },
            means,
        }
    }

    /// asset-tooling's greyhaven-terrain set (#127) through render-engine's kit reader: each
    /// layer of [`TERRAIN_LAYERS`] as its glTF material states it (its colour and normal map
    /// decoded by the reader, each one layer of the library's two texture arrays in `world`), at
    /// the descriptor's `tileMetres`, with the mean of its ARM map's roughness and its
    /// `meanColor`.
    ///
    /// A bridge until render-engine's kit reader reads the terrain set's layers itself
    /// (render-engine#554): the descriptor's `layers` entries are read here, and the maps put
    /// into the arrays render-engine#552's layered surfaces read.
    pub fn load<F: Files>(world: &mut World, kit: &Kit<F>) -> Result<Self, String> {
        let descriptor = kit.descriptor().ok_or("the set has no descriptor")?;
        let mut layers = Vec::with_capacity(TERRAIN_LAYERS.len());
        let mut means = Vec::with_capacity(TERRAIN_LAYERS.len());
        let mut colors = Vec::with_capacity(TERRAIN_LAYERS.len());
        let mut normals = Vec::with_capacity(TERRAIN_LAYERS.len());
        for name in TERRAIN_LAYERS {
            let entry =
                terrain_entry(descriptor, name).ok_or_else(|| format!("no {name} layer"))?;
            let key = entry["key"].as_str().ok_or("a layer without a key")?;
            let path = kit
                .scene_path(key, "default")
                .ok_or_else(|| format!("{key}: not in the manifest"))?;
            let material = read_materials(kit.files(), path)
                .map_err(|e| e.to_string())?
                .into_iter()
                .find(|m| m.base_color_texture.is_some())
                .ok_or_else(|| format!("{key}: no colour map"))?;
            let decode = |t: &TextureRef| -> Result<TextureData, String> {
                let bytes = kit.read(&t.path).map_err(|e| e.to_string())?;
                texture::decode(&bytes, t.srgb, t.sampler, Encoding::Rgba8)
                    .map_err(|e| format!("{}: {e}", t.path))
            };
            let color = colors.len() as u32;
            colors.push(decode(
                material.base_color_texture.as_ref().expect("a colour map"),
            )?);
            let normal = match &material.normal_map_texture {
                Some(t) => {
                    normals.push(decode(t)?);
                    Some(normals.len() as u32 - 1)
                }
                None => None,
            };
            // The ARM map's mean roughness (its smallest mip's green).
            let roughness = match &material.metallic_roughness_texture {
                Some(arm) => {
                    let bytes = kit.read(&arm.path).map_err(|e| e.to_string())?;
                    let arm = texture::decode(&bytes, false, arm.sampler, Encoding::Rgba8)
                        .map_err(|e| format!("{}: {e}", arm.path))?;
                    mean_channel(&arm.levels, 1)
                }
                None => material.material.perceptual_roughness,
            };
            let tile_metres = entry["tileMetres"].as_f64().ok_or("no tileMetres")? as f32;
            let mean = entry["meanColor"]
                .as_array()
                .filter(|mean| mean.len() == 3)
                .ok_or_else(|| format!("{key}: no meanColor"))?;
            layers.push(SurfaceLayer {
                normal,
                perceptual_roughness: roughness,
                ..SurfaceLayer::new(color, tile_metres)
            });
            means.push(Vec3::from_array(std::array::from_fn(|i| {
                mean[i].as_f64().unwrap_or(0.0) as f32
            })));
        }
        let array = |maps: &[TextureData], what: &str| -> Result<(), String> {
            let first = &maps[0];
            match maps.iter().all(|m| {
                (m.width, m.height, m.format, m.levels.len())
                    == (first.width, first.height, first.format, first.levels.len())
            }) {
                true => Ok(()),
                false => Err(format!("the layers' {what} differ in size or format")),
            }
        };
        array(&colors, "colour maps")?;
        let library = LayerLibrary {
            colors: world.add_texture_array(&colors),
            normals: match normals.is_empty() {
                true => None,
                false => {
                    array(&normals, "normal maps")?;
                    Some(world.add_texture_array(&normals))
                }
            },
        };
        let layers = layers.try_into().expect("four layers");
        let means = means.try_into().expect("four layers");
        Ok(Self::new(library, layers, means))
    }

    /// A vertex's masks: the litter under the crowns (`worldgen_forest::canopy`) as red, then its
    /// exposed rock and bank gravel (`ChunkSnapshot::ground`).
    pub fn mask(litter: u8, ground: [u8; 2]) -> [u8; 4] {
        [litter, ground[0], ground[1], 0]
    }

    /// The masks of every vertex ([`Self::mask`]), RGBA8 a vertex, from `litter` and `ground`
    /// (one and two bytes a vertex); empty ones mask nothing. The browser's `terrainMesh.ts`
    /// packs the same (`surfaceMask`).
    pub fn masks(vertices: usize, litter: &[u8], ground: &[u8]) -> Vec<u8> {
        let at = |values: &[u8], index: usize| values.get(index).copied().unwrap_or(0);
        (0..vertices)
            .flat_map(|vertex| {
                Self::mask(
                    at(litter, vertex),
                    [at(ground, vertex * 2), at(ground, vertex * 2 + 1)],
                )
            })
            .collect()
    }

    /// The vertex colour `color` as a tint of the layers: the colour over the mean colour the
    /// blend has there. The textured ground keeps its colour on average, so it meets the far
    /// terrain, which draws the colours alone.
    pub fn tint(&self, color: Vec4, mask: [u8; 4]) -> Vec4 {
        let mask = Vec4::from_array(mask.map(|m| f32::from(m) / 255.0));
        let mean = self
            .surface
            .shares([mask, Vec4::ZERO], Vec3::Y)
            .color(&self.means, Vec3::ONE);
        (color.truncate() / mean.max(Vec3::splat(0.01))).extend(color.w)
    }

    /// `terrain` with its masks (RGBA8 a vertex, [`Self::masks`]) and its colours as tints;
    /// vertices past `mask` mask nothing.
    pub fn dress(&self, terrain: &MeshData, mask: &[u8]) -> MeshData {
        let surface_mask: Vec<[u8; 4]> = (0..terrain.positions.len())
            .map(|vertex| {
                std::array::from_fn(|channel| mask.get(vertex * 4 + channel).copied().unwrap_or(0))
            })
            .collect();
        let colors = terrain
            .colors
            .iter()
            .zip(&surface_mask)
            .map(|(color, mask)| self.tint(*color, *mask))
            .collect();
        MeshData {
            colors,
            surface_mask,
            ..terrain.clone()
        }
    }
}

/// The rocks (#127): rough split stone, with damp moss on their flat tops.
pub fn rock_material(detail: Option<Detail>) -> StandardMaterial {
    let (sampling, detail_normal) = world_mapped(detail);
    StandardMaterial {
        base_color: srgb(0x77756f),
        perceptual_roughness: 0.98,
        sampling,
        detail_normal,
        moss: Some(Moss {
            amount: 0.5,
            facing: 0.82,
            softness: 0.1,
            ..Moss::FOREST
        }),
        ..StandardMaterial::default()
    }
}

/// The trunks (#127): conifer bark, its plates stacking along the trunk.
pub fn trunk_material(detail: Option<Detail>) -> StandardMaterial {
    let (sampling, detail_normal) = world_mapped(detail);
    StandardMaterial {
        base_color: srgb(0x5a3b22),
        perceptual_roughness: 1.0,
        sampling,
        detail_normal,
        ..StandardMaterial::default()
    }
}

/// How a layer casts into the sun's cascades: the scenery's small shapes stay out of the far
/// ones, and the water and the far terrain cast nothing.
pub fn casting(layer: Layer) -> ShadowCasting {
    match layer {
        // The far terrain lies beyond the sun's shadow distance.
        Layer::Water | Layer::Far => ShadowCasting::NONE,
        Layer::Shrub | Layer::Rock => ShadowCasting {
            sun_cascades: 2,
            ..ShadowCasting::ALL
        },
        _ => ShadowCasting::ALL,
    }
}

/// A rock piece's stand-in (`worldgen_rocks::primitive`) as a mesh.
pub fn rock_primitive(piece: usize) -> MeshData {
    let (positions, normals, indices) = worldgen_rocks::primitive(piece);
    MeshData {
        positions: positions.into_iter().map(Vec3::from_array).collect(),
        normals: normals.into_iter().map(Vec3::from_array).collect(),
        indices,
        ..MeshData::default()
    }
}

/// The world's per-layer materials and the scenery's shared meshes.
pub struct Layers {
    pub materials: BTreeMap<Layer, MaterialId>,
    pub shared: BTreeMap<Layer, MeshId>,
    /// Each rock piece's stand-in (`worldgen_rocks::primitive`), by index into
    /// `worldgen_rocks::PIECES`, drawn with the rock material where its kit is not here.
    pub rocks: Vec<MeshId>,
}

impl Layers {
    pub fn new(world: &mut World) -> Self {
        let lit = |base_color: Vec4, roughness: f32| StandardMaterial {
            base_color,
            perceptual_roughness: roughness,
            ..StandardMaterial::default()
        };
        let materials = BTreeMap::from([
            // Terrain colours are the chunk's vertex colours.
            (
                Layer::Terrain,
                world.add_material(&terrain_material(None, None)),
            ),
            // The far terrain's are its coarse biome tint (#150).
            (Layer::Far, world.add_material(&lit(Vec4::ONE, 0.92))),
            (
                // A building's collision massing (#126), drawn in plain plaster only where the
                // outpost kit is not here.
                Layer::Overhang,
                world.add_material(&StandardMaterial {
                    double_sided: true,
                    ..lit(srgb(0xb8ae9c), 0.9)
                }),
            ),
            (Layer::Water, world.add_water_material(&water_material())),
            (Layer::Trunk, world.add_material(&trunk_material(None))),
            (Layer::Crown, world.add_material(&lit(srgb(0x245b2c), 0.94))),
            (Layer::Shrub, world.add_material(&lit(srgb(0x3e6f2e), 1.0))),
            (Layer::Rock, world.add_material(&rock_material(None))),
        ]);
        let shared = BTreeMap::from([
            (
                Layer::Trunk,
                world.add_mesh(&props::cylinder(0.28, 0.18, 2.1, 7)),
            ),
            (Layer::Crown, world.add_mesh(&props::cone(1.05, 2.9, 8))),
            (Layer::Shrub, world.add_mesh(&props::sphere(1.0))),
        ]);
        let rocks = (0..worldgen_rocks::PIECES.len())
            .map(|piece| world.add_mesh(&rock_primitive(piece)))
            .collect();
        Self {
            materials,
            shared,
            rocks,
        }
    }

    /// Redraws the dressed layers (terrain, rock stand-ins, trunks) with `dressing` and the
    /// textured ground: their materials change in place, so shown chunks take them too.
    pub fn dress(&self, world: &mut World, dressing: &Dressing, ground: Option<&GroundLayers>) {
        let materials = [
            (Layer::Terrain, terrain_material(dressing.terrain, ground)),
            (Layer::Rock, rock_material(dressing.rock)),
            (Layer::Trunk, trunk_material(dressing.trunk)),
        ];
        for (layer, material) in materials {
            world.set_material(self.materials[&layer], &material);
        }
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use render_engine::headless::Headless;

    use super::*;

    #[test]
    fn every_layer_has_its_own_material() {
        let Ok(headless) = Headless::new().inspect_err(|e| eprintln!("skipped: {e:?}")) else {
            return;
        };
        let mut world = World::new(headless.renderer());
        let layers = Layers::new(&mut world);
        let materials: BTreeSet<_> = layers.materials.values().collect();
        assert_eq!(materials.len(), Layer::ALL.len());
        assert!(
            Layer::ALL
                .iter()
                .all(|layer| layers.materials.contains_key(layer))
        );
    }

    #[test]
    fn ground_masks_pack_litter_rock_and_gravel() {
        assert_eq!(
            GroundLayers::masks(2, &[9], &[1, 2, 3, 4]),
            [9, 1, 2, 0, 0, 3, 4, 0]
        );
    }
}
