//! The layers a chunk draws and the one material each of its own draws with (#123, #127):
//! terrain, water and the far terrain; the kits' layers (forests, rocks, buildings) bring their
//! own materials. The native viewer and both browser lanes build their `World`'s layers here
//! ([`Layers::new`]); on WebGL 2 the same `World`, mirrored, carries these values to three-lighting.
//! No layer draws a stand-in for a kit (#194).

use std::collections::BTreeMap;

use glam::{Vec2, Vec3, Vec4};
use render_engine::{
    layered::{Cover, LayerLibrary, LayerProjection, LayeredSurface, Overlay, SurfaceLayer},
    material::{
        Channel, DetailNormal, FlowSpace, HexRotation, HexTiling, HexWeight, Mapping,
        NormalMapSpace, Sampler, Sampling, StandardMaterial, Stochastic, SurfaceMask, TextureData,
        UvChannel, WaterMaterial, WaterReflections, Wetness,
    },
    mesh::MeshData,
    quality::{QualityProfile, ResolvedQuality},
    renderer::{Renderer, Viewport},
    wgpu,
    world::{MaterialId, ShadowCasting, TextureId, World},
};

use render_engine_kits::{
    Files, Kit, Loader,
    scene::{TextureRef, read_materials},
    surface::SurfaceDetailSet,
    texture::Encoding,
};

use worldgen_core::{NormalMap, RIVER_SPEED, settlements::WaySurface};

use crate::{
    forest::Bark,
    kits::{TERRAIN_LAYERS, terrain_entry},
    rocks::Detail as RockDetail,
    ways::way_surfaces,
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
    Water,
    /// The outpost kit's buildings (#126): many materials, so not in [`Layer::ALL`].
    Building,
    /// The forests' kit plants (#155): many materials, so not in [`Layer::ALL`].
    Forest,
    /// The rock kits' pieces (`docs/rocks.md`): many materials, so not in [`Layer::ALL`].
    Rocks,
    /// The simplified far terrain beyond the shown chunks (#150).
    Far,
    /// The ways' own surfaces over the ground (#266): one material per surface, so not in
    /// [`Layer::ALL`].
    Ways,
}

impl Layer {
    /// The layers with one material each.
    pub const ALL: [Self; 3] = [Self::Far, Self::Terrain, Self::Water];

    pub fn name(self) -> &'static str {
        match self {
            Self::Terrain => "terrain",
            Self::Water => "water",
            Self::Building => "building",
            Self::Far => "far",
            Self::Forest => "forest",
            Self::Rocks => "rocks",
            Self::Ways => "ways",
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

/// The water surface (#124): the flow plane's downstream and across metres
/// as UVs, the local current and the foam allowed as the colour's red and
/// green (`WaterMaterial::vertex_inputs`), the depth as its alpha for the
/// material's fallback where nothing is drawn behind it. Only referenced
/// vertices are kept; a chunk without attributes gets still water.
pub fn water_surface(
    positions: &[f32],
    depths: &[f32],
    attributes: &[f32],
    indices: &[u32],
) -> Option<MeshData> {
    if indices.is_empty() {
        return None;
    }
    let source = positions.as_chunks::<3>().0;
    let mut remap = vec![u32::MAX; source.len()];
    let mut mesh = MeshData::default();
    for &index in indices {
        let slot = &mut remap[index as usize];
        if *slot == u32::MAX {
            *slot = mesh.positions.len() as u32;
            mesh.positions
                .push(Vec3::from_array(source[index as usize]));
            let depth = depths.get(index as usize).copied().unwrap_or(0.0);
            let alpha = (depth / WATER_FALLBACK_DEPTH).clamp(0.0, 1.0);
            let at = index as usize * worldgen_core::WATER_ATTRIBUTES;
            let [u, v, current, foam] = attributes
                .get(at..at + worldgen_core::WATER_ATTRIBUTES)
                .map_or([0.0; 4], |a| [a[0], a[1], a[2], a[3]]);
            let fall = if current > 0.0 {
                worldgen_core::river_fall(u)
            } else {
                0.0
            };
            mesh.normals.push(Vec3::new(0.0, 1.0, fall).normalize());
            mesh.uvs.push(Vec2::new(u, v));
            mesh.colors.push(Vec4::new(current, foam, 0.0, alpha));
        }
        mesh.indices.push(*slot);
    }
    Some(mesh)
}

/// The river and lakes' water (#124). The mesh carries
/// the flow plane as UVs in metres, u downstream, and the local current and the foam its shore
/// allows as vertex colour: a clear stream, fastest mid-river, slack at the banks and still on
/// the lakes, with small waves, foam only in the shallowest margins and caustics on the visible
/// bed.
pub fn water_material() -> WaterMaterial {
    WaterMaterial {
        absorption: Vec3::new(1.45, 0.58, 0.44),
        scattering: Vec3::new(0.018, 0.105, 0.125),
        flow: Vec2::new(RIVER_SPEED, 0.0),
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
    // Keep adjoining reaches on one reflection across a riffle. A plane whose water
    // is hidden or a sliver draws no pass (#301, #357). It has no effect in browsers, where
    // render-engine leaves the queries off (render-engine #317, #318).
    let reflections = (quality.profile != QualityProfile::Low).then_some(WaterReflections {
        plane_tolerance: 2.25,
        ..Default::default()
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
    /// The rock kits' stone.
    pub rock: Option<Detail>,
    /// The conifers' bark.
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

/// World-mapped sampling of the detail map: the ground has no UVs, and its mapping runs on
/// across chunks. Triplanar, so slopes do not smear; flat ground reads one projection.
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

/// The ground (#127): the chunk's vertex colours, soil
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

/// The far terrain (#150): its colours are its coarse biome tint.
pub fn far_material() -> StandardMaterial {
    StandardMaterial {
        base_color: Vec4::ONE,
        perceptual_roughness: 0.92,
        ..StandardMaterial::default()
    }
}

/// A baked object-space normal map (#158, `worldgen_core::NormalMap`) as a texture: linear
/// RGBA8 with its mip chain, clamped at its edges (its border texels sit on the border).
pub fn normal_texture(map: &NormalMap) -> TextureData {
    let mut levels = vec![map.rgba.clone()];
    levels.extend(map.mips());
    TextureData {
        width: map.size[0],
        height: map.size[1],
        format: wgpu::TextureFormat::Rgba8Unorm,
        levels,
        sampler: Sampler {
            address_mode_u: wgpu::AddressMode::ClampToEdge,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            ..Sampler::default()
        },
    }
}

/// `material` over the object-space normal map `texture` (#158, render-engine#609), read at
/// `TEXCOORD_0` ([`with_map_uvs`]): the map's normal is the base the material shades and, for
/// the textured ground, its layers build on.
pub fn mapped(material: StandardMaterial, texture: TextureId) -> StandardMaterial {
    StandardMaterial {
        normal_map_texture: Some(texture),
        normal_map_space: NormalMapSpace::Object,
        normal_map_channel: UvChannel::Uv0,
        ..material
    }
}

/// `mesh` with `TEXCOORD_0` reading `map` at each vertex's world x and z ([`NormalMap::uv`]).
pub fn with_map_uvs(mut mesh: MeshData, map: &NormalMap) -> MeshData {
    mesh.uvs = mesh
        .positions
        .iter()
        .map(|p| Vec2::from_array(map.uv(p.x, p.z)))
        .collect();
    mesh
}

/// Each ground layer's hex-tiling seed ([`TERRAIN_LAYERS`]' order, render-engine#550): grass and
/// gravel share their 2 m tile, and layers sharing a seed and a tile share the lattice, so each
/// gets its own.
pub const GROUND_HEX_SEEDS: [u32; 4] = [0x9e37_79b9, 0x85eb_ca6b, 0xc2b2_ae35, 0x27d4_eb2f];

/// The ways' layers' hex-tiling seeds ([`WaySurface::ALL`]' order, #266): their own, so a road
/// does not repeat the ground's lattice beside it.
pub const WAY_HEX_SEEDS: [u32; 4] = [0x1656_67b1, 0xd3a2_646c, 0xfd70_46c5, 0xb55a_4f09];

/// A terrain layer's stochastic sampling from its descriptor entry's `sampling` (asset-tooling's
/// `docs/material-sampling.md`: `stochastic`, `rotation`, `weight`, `latticeScaleRepeats`), with
/// `seed`; render-engine's defaults for the rest. A layer the kit does not declare `hex` tiles
/// plainly. A bridge beside the reader until it reads the terrain set's layers
/// (render-engine#554).
pub fn ground_stochastic(sampling: &serde_json::Value, seed: u32) -> Result<Stochastic, String> {
    match sampling["stochastic"].as_str() {
        Some("hex") => {}
        None | Some("none") => return Ok(Stochastic::None),
        Some(other) => return Err(format!("unknown stochastic sampling {other}")),
    }
    let defaults = HexTiling::default();
    let rotation = match sampling["rotation"].as_str() {
        None | Some("free") => HexRotation::Free,
        Some("flip") => HexRotation::Flip,
        Some("none") => HexRotation::None,
        Some(other) => return Err(format!("unknown hex rotation {other}")),
    };
    let weight = match sampling["weight"].as_str() {
        None | Some("luminance") => HexWeight::Luminance,
        Some("height") => HexWeight::HeightAlpha,
        Some(other) => return Err(format!("unknown hex weight {other}")),
    };
    let scale = sampling["latticeScaleRepeats"]
        .as_f64()
        .map_or(defaults.scale, |s| s as f32);
    Ok(Stochastic::Hex(HexTiling {
        scale,
        rotation,
        weight,
        seed,
        ..defaults
    }))
}

/// The textured ground (#127):
/// asset-tooling's scanned ground materials as render-engine layers, mapped in the world so they
/// run on across chunks. Grass lies everywhere; the forests' litter covers by each vertex's red
/// mask, the banks' gravel by its blue and exposed rock by its green ([`Self::mask`]).
#[derive(Clone, Copy, Debug)]
pub struct GroundLayers {
    pub surface: LayeredSurface,
    /// Each layer's mean colour (linear), in the blend's order.
    pub means: [Vec3; 4],
    /// The layer each way surface draws with (#266, [`WaySurface::ALL`]' order), in the same
    /// library; `None` where the set has none.
    pub ways: [Option<SurfaceLayer>; 4],
    /// Each way layer's mean colour (linear), as [`Self::ways`] (#268): the ribbons are tinted
    /// by it as the ground's layers are by [`Self::means`].
    pub way_means: [Vec3; 4],
}

/// What the ground's maps are transcoded to on every lane: texture arrays, which WebGL 2 draws in
/// RGBA8 only, and ARM maps whose smallest mip is read here.
pub const GROUND_ENCODING: Encoding = Encoding::Rgba8;

impl GroundLayers {
    /// Grass, forest litter, gravel and rock ([`TERRAIN_LAYERS`]' order), their textures layers
    /// of `library`; no way layers.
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
            ways: [None; 4],
            way_means: [Vec3::ONE; 4],
        }
    }

    /// The layer way surface `surface` draws with (#266), if the set has it.
    pub fn way(&self, surface: WaySurface) -> Option<SurfaceLayer> {
        self.ways[usize::from(surface.index())]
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
    ///
    /// The ways' layers (#266, [`WaySurface::layer`]) go into the same arrays: each the set has,
    /// with a hex seed of its own ([`WAY_HEX_SEEDS`]); gravel shares the ground's maps. A way
    /// surface the settlement rules draw ([`way_surfaces`]) that the set lacks is an error.
    pub fn load<F: Files>(world: &mut World, kit: &Kit<F>) -> Result<Self, String> {
        let descriptor = kit.descriptor().ok_or("the set has no descriptor")?;
        let mut colors: Vec<TextureData> = Vec::new();
        let mut normals: Vec<TextureData> = Vec::new();
        // Each named layer's maps once, in the arrays' order.
        let mut read: Vec<(&str, SurfaceLayer, Vec3)> = Vec::new();
        let mut layer = |name: &'static str| -> Result<Option<(SurfaceLayer, Vec3)>, String> {
            if let Some((_, layer, mean)) = read.iter().find(|(n, _, _)| *n == name) {
                return Ok(Some((*layer, *mean)));
            }
            let Some(entry) = terrain_entry(descriptor, name) else {
                return Ok(None);
            };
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
                kit.texture_data(t, GROUND_ENCODING)
                    .map_err(|e| e.to_string())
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
                    let arm = kit
                        .texture_data(arm, GROUND_ENCODING)
                        .map_err(|e| e.to_string())?;
                    mean_channel(&arm.levels, 1)
                }
                None => material.material.perceptual_roughness,
            };
            let tile_metres = entry["tileMetres"].as_f64().ok_or("no tileMetres")? as f32;
            let mean = entry["meanColor"]
                .as_array()
                .filter(|mean| mean.len() == 3)
                .ok_or_else(|| format!("{key}: no meanColor"))?;
            // Hex tiling as the set declares it; each user sets its seed.
            let stochastic =
                ground_stochastic(&entry["sampling"], 0).map_err(|e| format!("{key}: {e}"))?;
            let layer = SurfaceLayer {
                normal,
                perceptual_roughness: roughness,
                stochastic,
                ..SurfaceLayer::new(color, tile_metres)
            };
            let mean = Vec3::from_array(std::array::from_fn(|i| {
                mean[i].as_f64().unwrap_or(0.0) as f32
            }));
            read.push((name, layer, mean));
            Ok(Some((layer, mean)))
        };
        let seeded = |mut layer: SurfaceLayer, seed: u32| {
            if let Stochastic::Hex(hex) = &mut layer.stochastic {
                hex.seed = seed;
            }
            layer
        };
        let mut layers = Vec::with_capacity(TERRAIN_LAYERS.len());
        let mut means = Vec::with_capacity(TERRAIN_LAYERS.len());
        for (k, name) in TERRAIN_LAYERS.into_iter().enumerate() {
            let (found, mean) = layer(name)?.ok_or_else(|| format!("no {name} layer"))?;
            layers.push(seeded(found, GROUND_HEX_SEEDS[k]));
            means.push(mean);
        }
        let mut ways = [None; 4];
        let mut way_means = [Vec3::ONE; 4];
        for surface in WaySurface::ALL {
            let found = layer(surface.layer())?;
            if found.is_none() && way_surfaces().contains(&surface) {
                return Err(format!(
                    "no {} layer, which the settlements' {surface:?} ways draw with",
                    surface.layer()
                ));
            }
            if let Some((_, mean)) = found {
                way_means[usize::from(surface.index())] = mean;
            }
            ways[usize::from(surface.index())] =
                found.map(|(found, _)| seeded(found, WAY_HEX_SEEDS[usize::from(surface.index())]));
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
        Ok(Self {
            ways,
            way_means,
            ..Self::new(library, layers, means)
        })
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

/// How a layer casts into the sun's cascades: the water and the far terrain cast nothing.
pub fn casting(layer: Layer) -> ShadowCasting {
    match layer {
        // The far terrain lies beyond the sun's shadow distance.
        Layer::Water | Layer::Far | Layer::Ways => ShadowCasting::NONE,
        _ => ShadowCasting::ALL,
    }
}

/// The world's materials of the chunks' own layers ([`Layer::ALL`]).
pub struct Layers {
    pub materials: BTreeMap<Layer, MaterialId>,
}

impl Layers {
    pub fn new(world: &mut World) -> Self {
        let materials = BTreeMap::from([
            // Terrain colours are the chunk's vertex colours.
            (
                Layer::Terrain,
                world.add_material(&terrain_material(None, None)),
            ),
            // The far terrain's are its coarse biome tint (#150).
            (Layer::Far, world.add_material(&far_material())),
            (Layer::Water, world.add_water_material(&water_material())),
        ]);
        Self { materials }
    }

    /// Redraws the ground with `dressing`'s soil detail and the textured ground: its material
    /// changes in place, so shown chunks take it too.
    pub fn dress(&self, world: &mut World, dressing: &Dressing, ground: Option<&GroundLayers>) {
        world.set_material(
            self.materials[&Layer::Terrain],
            &terrain_material(dressing.terrain, ground),
        );
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use render_engine::headless::Headless;

    use super::*;
    use crate::supplied_maps::{SuppliedMaps, header};

    /// The ground's colour, normal and ARM maps come from the kit reader in RGBA8, the encoding
    /// the page asks its workers for.
    #[test]
    fn ground_maps_are_taken_as_the_page_supplies_them() {
        let names: BTreeSet<&str> = TERRAIN_LAYERS
            .into_iter()
            .chain(WaySurface::ALL.map(WaySurface::layer))
            .collect();
        let mut files = std::collections::HashMap::new();
        let (mut assets, mut layers) = (Vec::new(), Vec::new());
        for name in &names {
            let (key, scene) = (format!("ground.{name}"), format!("{name}.gltf"));
            let maps = ["color", "arm", "normal"].map(|map| format!("{name}-{map}.ktx2"));
            let textures = [0, 1, 2].map(
                |i| serde_json::json!({ "extensions": { "KHR_texture_basisu": { "source": i } } }),
            );
            let images = maps.clone().map(|uri| serde_json::json!({ "uri": uri }));
            files.insert(
                scene.clone(),
                serde_json::json!({
                    "materials": [{
                        "pbrMetallicRoughness": {
                            "baseColorTexture": { "index": 0 },
                            "metallicRoughnessTexture": { "index": 1 },
                        },
                        "normalTexture": { "index": 2 },
                    }],
                    "textures": textures,
                    "images": images,
                })
                .to_string()
                .into_bytes(),
            );
            files.extend(maps.map(|map| (map, header(16))));
            assets.push(serde_json::json!({ "key": key, "variant": "default", "path": scene }));
            layers.push(serde_json::json!({
                "layer": name, "key": key, "tileMetres": 2.0, "meanColor": [0.5, 0.5, 0.5],
            }));
        }
        assets[0]["attachments"] = serde_json::json!([{
            "name": "ground-descriptor", "mediaType": "application/json", "path": "ground.json",
        }]);
        let json = |value: serde_json::Value| value.to_string().into_bytes();
        files.insert(
            "ground.json".into(),
            json(serde_json::json!({ "layers": layers })),
        );
        files.insert(
            "manifest.json".into(),
            json(serde_json::json!({ "assets": assets })),
        );
        let kit = Kit::open(SuppliedMaps::new(files)).unwrap();
        let ground = GroundLayers::load(&mut World::mirrored(), &kit).unwrap();
        // The blank ARM maps' green.
        let roughness = ground.surface.base.perceptual_roughness;
        assert!((roughness - 128.0 / 255.0).abs() < 1e-6, "{roughness}");
        let taken = kit.files().taken.take();
        assert_eq!(taken.len(), names.len() * 3);
        let release = crate::kits::TERRAIN;
        for encoding in Encoding::ALL {
            let asked = crate::kits::map_encoding(release, encoding);
            assert!(taken.iter().all(|(_, taken)| *taken == asked));
        }
    }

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

    #[test]
    fn ground_layers_hex_tile_as_the_kit_declares_each_with_its_own_seed() {
        let declared = serde_json::json!({
            "latticeScaleRepeats": 1, "rotation": "free", "stochastic": "hex", "weight": "height",
        });
        let Stochastic::Hex(hex) = ground_stochastic(&declared, 7).unwrap() else {
            panic!("hex declared");
        };
        assert_eq!(
            hex,
            HexTiling {
                scale: 1.0,
                rotation: HexRotation::Free,
                weight: HexWeight::HeightAlpha,
                seed: 7,
                ..HexTiling::default()
            }
        );
        assert_eq!(
            ground_stochastic(&serde_json::Value::Null, 7),
            Ok(Stochastic::None)
        );
        assert!(ground_stochastic(&serde_json::json!({ "stochastic": "wang" }), 7).is_err());
        let seeds: BTreeSet<_> = GROUND_HEX_SEEDS.iter().collect();
        assert_eq!(seeds.len(), GROUND_HEX_SEEDS.len());
    }
}
