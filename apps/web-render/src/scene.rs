//! The browser's WebGPU world in one render-engine `World` (#123).
//!
//! render-engine owns the GPU resources and the drawing; this module owns the
//! scene's composition, as the native viewer's `scene.rs` does (#123 PR A).
//! The page shows the chunks its streaming chose (a chunk's own LOD, or a
//! cached LOD standing in for it) and hands each one here once
//! ([`ChunkScene::add`]): its terrain, overhang and water meshes are uploaded
//! and retained instances draw them and its trees, shrubs and rocks, which
//! are instances of meshes the whole world shares. A chunk the page stops
//! showing is removed with every handle ([`ChunkScene::remove`]). Every layer
//! has its own material, so later material work changes a layer without
//! touching the chunk lifecycle.
//!
//! The frame's light is the outdoor light (#128, `worldgen_light`), which the
//! page hands to both lanes, so both draw one composition ([`frame_scene`]).

use std::collections::BTreeMap;

use glam::{Mat4, Quat, Vec2, Vec3, Vec4};
use render_engine::{
    grass::{GrassTile, GrassView},
    layered::{Cover, LayerProjection, LayeredSurface, Overlay, SurfaceLayer},
    material::{
        Channel, DetailNormal, FlowSpace, Mapping, Moss, Sampling, StandardMaterial, SurfaceMask,
        TextureData, WaterMaterial, WaterReflections, Wetness,
    },
    mesh::{MeshData, Shape},
    quality::{QualityProfile, ResolvedQuality},
    renderer::{Renderer, Viewport, Warmup},
    scene::{Camera, Scene, ShadowFilter, Tonemapping},
    world::{
        GrassTileId, Instance, InstanceId, MaterialId, MeshId, ShadowCasting, TextureId, World,
    },
};
use worldgen_forest::{
    Plant, Source,
    render::{Bark, ForestKit, ForestLayer, ForestWork, ShownForest, declared_materials},
};
use worldgen_meadow::{
    MeadowChunk, Quality as MeadowQuality,
    field::GrassField,
    render::{Kit, MeadowLayer, MeadowWork, ShownMeadow, field_species, field_tile, field_view},
};
use worldgen_outpost::{
    BuildingPlacement, Tier,
    render::{BuildingLayer, Kit as OutpostKit, LodView, ShownBuildings},
};
use worldgen_rocks::{
    Rock,
    render::{Detail as RockDetail, RockKit, RockLayer, RockWork, ShownRocks},
};

/// Terrain vertices are compact on this grid (the native viewer's), so
/// neighbouring chunks keep identical borders.
pub const POSITION_QUANTUM: f32 = 1.0 / 128.0;
/// Water depth (m) at which the water's vertex alpha reaches 1; the
/// material's fallback depth where nothing is drawn behind the surface.
pub const WATER_FALLBACK_DEPTH: f32 = 3.0;
/// Floats per vertex of the snapshot's water attributes
/// (`worldgen_core::WATER_ATTRIBUTES`): u, v, current, foam.
pub const WATER_ATTRIBUTES: usize = 4;
/// Floats per packed scenery instance: x, y, z, rotation, scale.
pub const INSTANCE_FLOATS: usize = 5;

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
    /// The outpost kit's buildings (#126): many materials, so not in
    /// [`Layer::ALL`].
    Building,
    /// The simplified far terrain beyond the shown chunks (#150).
    Far,
    /// The forests' kit plants (#155): many materials, so not in
    /// [`Layer::ALL`].
    Forest,
    /// The rock kits' pieces (`docs/rocks.md`): many materials, so not in
    /// [`Layer::ALL`]; [`Layer::Rock`] draws the stand-ins.
    Rocks,
}

impl Layer {
    /// The layers with one material each.
    pub const ALL: [Self; 8] = [
        Self::Terrain,
        Self::Overhang,
        Self::Water,
        Self::Trunk,
        Self::Crown,
        Self::Shrub,
        Self::Rock,
        Self::Far,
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

/// The world's per-layer materials and the scenery's shared meshes.
struct Layers {
    materials: BTreeMap<Layer, MaterialId>,
    shared: BTreeMap<Layer, MeshId>,
    /// Each rock piece's stand-in (`worldgen_rocks::primitive`), by piece, drawn with the rock
    /// material where its kit is not here.
    rocks: Vec<MeshId>,
}

/// A rock piece's stand-in as a mesh (`worldgen_rocks::primitive`).
pub fn rock_primitive(piece: usize) -> MeshData {
    let (positions, normals, indices) = worldgen_rocks::primitive(piece);
    MeshData {
        positions: positions.into_iter().map(Vec3::from_array).collect(),
        normals: normals.into_iter().map(Vec3::from_array).collect(),
        indices,
        ..MeshData::default()
    }
}

impl Detail {
    /// The rock layer's form of it (`worldgen_rocks::render::Detail`).
    fn rocks(self) -> RockDetail {
        RockDetail {
            texture: self.texture,
            tile_metres: self.tile_metres,
            strength: self.strength,
            fade: self.fade,
        }
    }
}

/// The surface-detail maps (#127) by name: texture, tile size (m) and strength.
pub type DetailMaps = BTreeMap<String, (TextureData, f32, f32)>;

/// A layer's detail normal map from asset-tooling's surface-detail set
/// (#127): its texture in the `World`, the metres one repeat covers, the
/// descriptor's strength and fade.
#[derive(Clone, Copy, Debug)]
pub struct Detail {
    pub texture: TextureId,
    pub tile_metres: f32,
    pub strength: f32,
    pub fade: [f32; 2],
}

/// The detail maps of the dressed layers (#127): `None` until they arrive.
#[derive(Clone, Copy, Debug, Default)]
struct Dressing {
    terrain: Option<Detail>,
    rock: Option<Detail>,
    trunk: Option<Detail>,
    /// The broadleaves' bark (#155); the conifers' is `trunk`'s.
    bark_broadleaf: Option<Detail>,
}

impl Dressing {
    /// The bark the forests' kits draw with (#155).
    fn bark(&self) -> Bark {
        Bark {
            broadleaf: self.bark_broadleaf.map(|d| d.texture),
            conifer: self.trunk.map(|d| d.texture),
        }
    }
}

/// World-mapped sampling of the detail map: the layers have no UVs, and the
/// ground's mapping runs on across chunks and instances. Triplanar, so slopes,
/// boulders and trunks do not smear; flat ground reads one projection.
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

/// The ground (#127; the native viewer and the WebGL 2 lane take the same
/// values): the chunk's vertex colours, soil and litter detail, and wet
/// banks from the vertex alpha (`ChunkSnapshot::wetness`). Wet ground is
/// already darkened in the colours, so wetness only smooths it to a sheen.
/// With the terrain kit's layers (`ground`), the ground is textured instead:
/// the layers bring their own normals, so it takes no detail normal.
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

/// The textured ground (#127), as the native viewer's `scene.rs` and the
/// WebGL 2 lane's `terrainKit.ts` blend it: asset-tooling's scanned ground
/// materials as render-engine layers, mapped in the world. Grass lies
/// everywhere; the forests' litter covers by each vertex's red mask, the
/// banks' gravel by its blue and exposed rock by its green.
#[derive(Clone, Copy, Debug)]
pub struct GroundLayers {
    pub surface: LayeredSurface,
    /// Each layer's mean colour (linear), in the blend's order.
    pub means: [Vec3; 4],
}

impl GroundLayers {
    /// Grass, forest litter, gravel and rock (`terrainKit.ts`'s order).
    pub fn new(layers: [SurfaceLayer; 4], means: [Vec3; 4]) -> Self {
        let [grass, forest, gravel, rock] = layers;
        let overlay = |layer, channel| {
            Some(Overlay {
                layer,
                cover: Cover::mask(channel),
            })
        };
        Self {
            surface: LayeredSurface {
                overlays: [
                    overlay(forest, Channel::R),
                    overlay(gravel, Channel::B),
                    overlay(rock, Channel::G),
                ],
                projection: LayerProjection::World,
                ..LayeredSurface::new(grass)
            },
            means,
        }
    }

    /// The vertex colour `color` as a tint of the layers: the colour over the
    /// mean colour the blend has there. The textured ground keeps its colour
    /// on average, so it meets the far terrain, which draws the colours alone.
    pub fn tint(&self, color: Vec4, mask: [u8; 4]) -> Vec4 {
        let mask = Vec4::from_array(mask.map(|m| f32::from(m) / 255.0));
        let mean = self
            .surface
            .shares(mask, Vec3::Y)
            .color(self.means, Vec3::ONE);
        (color.truncate() / mean.max(Vec3::splat(0.01))).extend(color.w)
    }

    /// `terrain` with its masks (RGBA8 a vertex, `terrainMesh.ts`'s
    /// `surfaceMask`) and its colours as tints; vertices past `mask` mask
    /// nothing.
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

impl Layers {
    fn new(world: &mut World) -> Self {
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
                Layer::Overhang,
                world.add_material(&StandardMaterial {
                    double_sided: true,
                    // The buildings' collision massing (#126), until this lane draws
                    // the outpost kit.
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
            (Layer::Trunk, world.add_mesh(&cylinder(0.28, 0.18, 2.1, 7))),
            (Layer::Crown, world.add_mesh(&cone(1.05, 2.9, 8))),
            (Layer::Shrub, world.add_mesh(&sphere(1.0))),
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
}

/// The river and lakes' water (#124; the native viewer and the browser's
/// WebGL 2 lane take the same values). The mesh carries the flow plane as
/// UVs in metres, u downstream, and the local current and the foam its shore
/// allows as vertex colour ([`ChunkPayload`]): a clear stream, fastest
/// mid-river, slack at the banks and still on the lakes, with small waves,
/// foam only in the shallowest margins and caustics on the visible bed.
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
/// The water's quality tier on `viewport` (#124): the profile's effects, and
/// local reflections of the banks and trees unless the profile is low.
pub fn apply_water(renderer: &Renderer, viewport: &mut Viewport, quality: &ResolvedQuality) {
    quality.apply_water(viewport);
    // Every plane draws: render-engine's hidden-water skip (`skip_hidden`, #307) begins
    // occlusion queries in a main-pass part without a query set on WebGPU, which invalidates
    // the frame's command buffer (a black frame).
    let reflections = (quality.profile != QualityProfile::Low).then(|| WaterReflections {
        skip_hidden: false,
        ..WaterReflections::default()
    });
    viewport.set_water_reflections(renderer, reflections);
}

/// One chunk as the page hands it over: the arrays of its snapshot (the
/// terrain already built by the page's `terrainMesh`) and its scenery packed
/// [`INSTANCE_FLOATS`] floats an instance.
#[derive(Debug, Default)]
pub struct ChunkPayload {
    pub terrain: Option<MeshData>,
    pub overhang: Option<MeshData>,
    pub water: Option<MeshData>,
    pub trees: Vec<f32>,
    pub shrubs: Vec<f32>,
    /// Its rocks as kit pieces at their transforms (`docs/rocks.md`), placed by
    /// `worldgen_rocks::pack` in the generation worker.
    pub rocks: Vec<Rock>,
    /// Grass Lab's meadow patches (#125), from the generation worker.
    pub meadow: Option<MeadowChunk>,
    /// Its grass field tile (#142, #156), from the generation worker's cover
    /// ([`Self::with_grass`]); `None` where it grows no field.
    pub grass: Option<GrassTile>,
    /// Its building, if it has one (#126), drawn from the outpost kit.
    pub buildings: Vec<BuildingPlacement>,
    /// Its trees and shrubs as the kits' plants (#155), from the generation
    /// worker ([`Self::with_plants`]).
    pub plants: Vec<(Source, Plant)>,
    /// The textured ground's masks (#127), RGBA8 a terrain vertex
    /// (`terrainMesh.ts`'s `surfaceMask`, [`Self::with_surface_mask`]).
    pub surface_mask: Vec<u8>,
}

impl ChunkPayload {
    /// With the terrain's masks for the textured ground (#127).
    pub fn with_surface_mask(self, mask: &[u8]) -> Self {
        Self {
            surface_mask: mask.to_vec(),
            ..self
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub fn from_arrays(
        positions: &[f32],
        normals: &[f32],
        colors: &[f32],
        indices: Vec<u32>,
        water_positions: &[f32],
        water_depths: &[f32],
        water_attributes: &[f32],
        water_indices: &[u32],
        cave_positions: &[f32],
        cave_indices: &[u32],
        trees: Vec<f32>,
        shrubs: Vec<f32>,
        rocks: &[f32],
        meadow: &[f32],
        buildings: &[f32],
    ) -> Self {
        Self {
            terrain: (!indices.is_empty()).then(|| channels(positions, normals, colors, indices)),
            overhang: flat_shaded(cave_positions, cave_indices),
            water: water_surface(
                water_positions,
                water_depths,
                water_attributes,
                water_indices,
            ),
            trees,
            shrubs,
            // Malformed rows are left out.
            rocks: worldgen_rocks::unpack(rocks)
                .into_iter()
                .flatten()
                .map(|(_, rock)| rock)
                .collect(),
            meadow: (!meadow.is_empty()).then(|| MeadowChunk::from_packed(meadow)),
            grass: None,
            buildings: worldgen_outpost::unpack(buildings),
            plants: Vec::new(),
            surface_mask: Vec::new(),
        }
    }

    /// The chunk's plants (#155), packed by `worldgen_forest::pack` in the
    /// generation worker; malformed rows are left out (their primitives draw).
    pub fn with_plants(mut self, packed: &[f32]) -> Self {
        self.plants = worldgen_forest::unpack(packed)
            .into_iter()
            .flatten()
            .collect();
        self
    }

    /// Grows the chunk's grass field (#156): `cover` (`worldgen_meadow`'s
    /// `grass_cover`, four bytes a vertex, as the generation worker hands it
    /// over) on the lattice of the chunk at `coord`, `size` metres across at
    /// `resolution`, whose vertices are the first of `positions`, as
    /// `worldgen_meadow::field::grass_field` builds it natively. An empty
    /// `cover` grows none.
    pub fn with_grass(
        mut self,
        positions: &[f32],
        cover: &[u8],
        coord: [i32; 2],
        size: f32,
        resolution: u32,
    ) -> Self {
        self.grass = (!cover.is_empty()).then(|| {
            let coverage = cover.as_chunks::<4>().0.to_vec();
            field_tile(&GrassField::on_lattice(
                coord, size, resolution, positions, coverage,
            ))
        });
        self
    }

    pub fn meshes(&self) -> impl Iterator<Item = (Layer, &MeshData)> {
        [
            (Layer::Terrain, self.terrain.as_ref()),
            (Layer::Overhang, self.overhang.as_ref()),
            (Layer::Water, self.water.as_ref()),
        ]
        .into_iter()
        .filter_map(|(layer, mesh)| mesh.map(|mesh| (layer, mesh)))
    }

    pub fn triangles(&self) -> u64 {
        self.meshes()
            .map(|(_, mesh)| mesh.indices.len() as u64 / 3)
            .sum()
    }

    /// The scenery's placements, as the native viewer and the WebGL 2 lane
    /// place them, but for the trees and shrubs `forest` draws from its kits
    /// (#155), which are returned as plants.
    pub fn scenery(&self, forest: Option<&ForestLayer>) -> (Vec<(Layer, Mat4)>, Vec<Plant>) {
        let mut drawn_trees = std::collections::BTreeSet::new();
        let mut drawn_shrubs = std::collections::BTreeSet::new();
        let mut plants = Vec::new();
        for (source, plant) in &self.plants {
            if !forest.is_some_and(|f| f.draws(plant)) {
                continue;
            }
            match *source {
                Source::Tree(i) => drawn_trees.insert(i),
                Source::Shrub(i) => drawn_shrubs.insert(i),
                // The understory has no primitive: it is drawn from its kit or not at all.
                Source::Cover(_) => false,
            };
            plants.push(*plant);
        }
        let packed = |values: &[f32]| {
            values
                .as_chunks::<INSTANCE_FLOATS>()
                .0
                .iter()
                .map(|[x, y, z, rotation, scale]| (Vec3::new(*x, *y, *z), *rotation, *scale))
                .collect::<Vec<_>>()
        };
        let upright = |(position, rotation, scale): (Vec3, f32, f32), lift: f32| {
            Mat4::from_scale_rotation_translation(
                Vec3::splat(scale),
                Quat::from_rotation_y(rotation),
                position + Vec3::Y * lift * scale,
            )
        };
        let mut placements = Vec::new();
        for (i, tree) in packed(&self.trees).into_iter().enumerate() {
            if drawn_trees.contains(&i) {
                continue;
            }
            placements.push((Layer::Trunk, upright(tree, 1.05)));
            placements.push((Layer::Crown, upright(tree, 2.5)));
        }
        for (i, shrub) in packed(&self.shrubs).into_iter().enumerate() {
            if drawn_shrubs.contains(&i) {
                continue;
            }
            placements.push((Layer::Shrub, upright(shrub, 0.0)));
        }
        (placements, plants)
    }

    /// The chunk's rocks `layer` draws from its kits, and those whose kit is not here, which
    /// draw their stand-ins.
    pub fn rocks(&self, layer: Option<&RockLayer>) -> (Vec<Rock>, Vec<Rock>) {
        self.rocks
            .iter()
            .partition(|rock| layer.is_some_and(|l| l.draws(rock)))
    }
}

fn vectors(values: &[f32]) -> Vec<Vec3> {
    values
        .as_chunks::<3>()
        .0
        .iter()
        .map(|value| Vec3::from_array(*value))
        .collect()
}

/// A mesh from the page's arrays: colours RGB (opaque) or, one more float per
/// vertex, RGBA (the terrain's, its wetness as alpha, #127).
pub fn channels(positions: &[f32], normals: &[f32], colors: &[f32], indices: Vec<u32>) -> MeshData {
    let rgba = colors.len() == positions.len() / 3 * 4;
    MeshData {
        positions: vectors(positions),
        normals: vectors(normals),
        colors: if rgba {
            colors
                .as_chunks::<4>()
                .0
                .iter()
                .map(|c| Vec4::from_array(*c))
                .collect()
        } else {
            colors
                .as_chunks::<3>()
                .0
                .iter()
                .map(|[r, g, b]| Vec4::new(*r, *g, *b, 1.0))
                .collect()
        },
        indices,
        ..MeshData::default()
    }
}

/// The overhang trimesh with one normal per face, as the browser drew it.
fn flat_shaded(positions: &[f32], indices: &[u32]) -> Option<MeshData> {
    if indices.is_empty() {
        return None;
    }
    let source = vectors(positions);
    let mut mesh = MeshData::default();
    for triangle in indices.as_chunks::<3>().0 {
        let [a, b, c] = triangle.map(|index| source[index as usize]);
        let normal = (b - a).cross(c - a).normalize_or(Vec3::Y);
        let first = mesh.positions.len() as u32;
        mesh.positions.extend([a, b, c]);
        mesh.normals.extend([normal; 3]);
        mesh.indices.extend([first, first + 1, first + 2]);
    }
    Some(mesh)
}

/// The water surface (#124): the flow plane's downstream and across metres
/// as UVs, the local current and the foam allowed as the colour's red and
/// green (`WaterMaterial::vertex_inputs`), the depth as its alpha for the
/// material's fallback where nothing is drawn behind it. Only referenced
/// vertices are kept; a chunk without attributes gets still water.
fn water_surface(
    positions: &[f32],
    depths: &[f32],
    attributes: &[f32],
    indices: &[u32],
) -> Option<MeshData> {
    if indices.is_empty() {
        return None;
    }
    let source = vectors(positions);
    let mut remap = vec![u32::MAX; source.len()];
    let mut mesh = MeshData::default();
    for &index in indices {
        let slot = &mut remap[index as usize];
        if *slot == u32::MAX {
            *slot = mesh.positions.len() as u32;
            mesh.positions.push(source[index as usize]);
            mesh.normals.push(Vec3::Y);
            let depth = depths.get(index as usize).copied().unwrap_or(0.0);
            let alpha = (depth / WATER_FALLBACK_DEPTH).clamp(0.0, 1.0);
            let at = index as usize * WATER_ATTRIBUTES;
            let [u, v, current, foam] = attributes
                .get(at..at + WATER_ATTRIBUTES)
                .map_or([0.0; 4], |a| [a[0], a[1], a[2], a[3]]);
            mesh.uvs.push(Vec2::new(u, v));
            mesh.colors.push(Vec4::new(current, foam, 0.0, alpha));
        }
        mesh.indices.push(*slot);
    }
    Some(mesh)
}

/// Which shadow views a layer casts into: scenery small enough to vanish in
/// the far cascades stays out of them.
fn casting(layer: Layer) -> ShadowCasting {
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

/// One shown chunk: its own meshes and every instance it draws.
struct Shown {
    meshes: Vec<(Layer, MeshId)>,
    instances: Vec<(Layer, InstanceId)>,
    triangles: u64,
    bytes: u64,
    /// Its meadow patches (#125) and the instances the eye keeps.
    meadow: Option<MeadowChunk>,
    meadow_shown: ShownMeadow,
    /// Its grass field tile (#156) and, while the field is on, its handle.
    grass: Option<GrassTile>,
    grass_shown: Option<GrassTileId>,
    /// Its buildings (#126) and their instances at their levels of detail
    /// (#146).
    buildings: Vec<BuildingPlacement>,
    buildings_shown: ShownBuildings,
    /// Its trees and shrubs the forest layer draws (#155) and their instances
    /// at their levels of detail.
    plants: Vec<Plant>,
    forest_shown: ShownForest,
    /// Its rocks the rock layer draws (`docs/rocks.md`) and their instances at
    /// their levels of detail.
    rocks: Vec<Rock>,
    rocks_shown: ShownRocks,
}

/// A shown chunk's handles.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ChunkHandles {
    pub meshes: Vec<(Layer, MeshId)>,
    pub instances: Vec<(Layer, InstanceId)>,
}

/// One chunk's upload.
#[derive(Debug, Clone, Copy, Default)]
pub struct UploadStats {
    pub bytes: u64,
    pub meshes: u32,
    pub instances: u32,
}

pub struct ChunkScene {
    world: World,
    layers: Layers,
    chunks: BTreeMap<u32, Shown>,
    /// Bytes the shared materials and scenery meshes uploaded.
    shared_bytes: u64,
    /// The meadow kit's meshes and materials (#125), when grass is drawn.
    meadow: Option<MeadowLayer>,
    /// The grass field's quality (#156), when it draws the grass.
    field: Option<MeadowQuality>,
    /// The outpost kit (#126) once the page has handed it over; until then
    /// the buildings' collision massing is drawn.
    buildings: Option<BuildingLayer>,
    /// The kit tier the buildings' levels of detail follow (#146).
    pub building_tier: Tier,
    /// The far terrain (#150), per part (#152): its mesh, instance and triangles.
    far: Vec<Option<(MeshId, InstanceId, u64)>>,
    /// The detail maps the ground, rocks and trunks draw with (#127), once
    /// they arrived.
    dressing: Dressing,
    /// The Greyhaven kits' trees and bushes (#155), once the page has handed
    /// them over; until then the primitives are drawn.
    forest: Option<ForestLayer>,
    /// The rock kits (`docs/rocks.md`), once the page has handed them over;
    /// until then each piece's stand-in is drawn.
    rocks: Option<RockLayer>,
    /// The textured ground's layers (#127), once the page has handed the
    /// terrain kit over; until then the ground keeps its vertex colours.
    ground: Option<GroundLayers>,
}

/// One terrain kit layer as the page hands it over: its colour (sRGB) and
/// normal map, metres per repeat, roughness and mean colour (linear).
pub type TerrainLayerData = (TextureData, TextureData, f32, f32, Vec3);

impl ChunkScene {
    pub fn new(renderer: &Renderer) -> Self {
        let mut world = World::new(renderer);
        let layers = Layers::new(&mut world);
        let shared_bytes = world.work().upload_bytes;
        Self {
            world,
            layers,
            chunks: BTreeMap::new(),
            shared_bytes,
            meadow: None,
            field: None,
            buildings: None,
            building_tier: Tier::High,
            far: Vec::new(),
            dressing: Dressing::default(),
            forest: None,
            rocks: None,
            ground: None,
        }
    }

    /// Textures the ground with the terrain kit's four layers (#127), in
    /// `terrainKit.ts`'s order. Chunks added before keep their plain colours:
    /// the page adds them again.
    pub fn set_terrain_layers(&mut self, layers: [&TerrainLayerData; 4]) {
        let surface = layers.map(|(color, normal, tile_metres, roughness, _)| SurfaceLayer {
            normal: Some(self.world.add_texture(normal)),
            perceptual_roughness: *roughness,
            ..SurfaceLayer::new(self.world.add_texture(color), *tile_metres)
        });
        let ground = GroundLayers::new(surface, layers.map(|layer| layer.4));
        self.world.set_material(
            self.layers.materials[&Layer::Terrain],
            &terrain_material(self.dressing.terrain, Some(&ground)),
        );
        self.ground = Some(ground);
    }

    /// The pipeline variants the scene draws (#157), for `Renderer::warm_up`:
    /// the world's materials, water, and the dressed ground, rocks and trunks
    /// (#127) declared ahead, so detail maps arriving mid-flight compile
    /// nothing on the frame that first draws them, and the forests' foliage
    /// materials (#155) before their kits arrive.
    pub fn warmup(&self) -> Warmup {
        let Dressing {
            terrain,
            rock,
            trunk,
            ..
        } = self.dressing;
        let warmup = Warmup::of(&self.world)
            .materials(&[
                terrain_material(terrain, self.ground.as_ref()),
                rock_material(rock),
                trunk_material(trunk),
            ])
            .materials(&declared_materials());
        Warmup {
            water: true,
            // The grass field's placement and blades (#156), declared while it is
            // on, before the first tile arrives.
            grass: warmup.grass || self.field.is_some(),
            ..warmup
        }
    }

    /// Draws the ground, rocks and trunks with asset-tooling's surface-detail
    /// maps (#127), by map name with their tile size and strength, fading over
    /// `fade` metres. Materials change in place, so shown chunks take them too.
    pub fn set_surface_detail(&mut self, maps: &DetailMaps, fade: [f32; 2]) {
        let mut detail = |name: &str| {
            maps.get(name)
                .map(|(texture, tile_metres, strength)| Detail {
                    texture: self.world.add_texture(texture),
                    tile_metres: *tile_metres,
                    strength: *strength,
                    fade,
                })
        };
        self.dressing = Dressing {
            terrain: detail("ground-soil-litter"),
            rock: detail("stone-rough"),
            trunk: detail("bark-conifer"),
            bark_broadleaf: detail("bark-broadleaf"),
        };
        if let Some(forest) = &mut self.forest {
            forest.set_bark(&mut self.world, self.dressing.bark());
        }
        if let Some(rocks) = &mut self.rocks {
            rocks.set_detail(&mut self.world, self.dressing.rock.map(Detail::rocks));
        }
        let materials = [
            (
                Layer::Terrain,
                terrain_material(self.dressing.terrain, self.ground.as_ref()),
            ),
            (Layer::Rock, rock_material(self.dressing.rock)),
            (Layer::Trunk, trunk_material(self.dressing.trunk)),
        ];
        for (layer, material) in materials {
            self.world
                .set_material(self.layers.materials[&layer], &material);
        }
    }

    /// Draws the buildings from `kit` (#126), as the native viewer's scene
    /// does. Chunks added before keep what they drew: the page adds them
    /// again.
    pub fn set_buildings(&mut self, kit: &OutpostKit) -> Result<(), String> {
        if let Some(layer) = self.buildings.take() {
            layer.remove(&mut self.world);
        }
        self.buildings = Some(BuildingLayer::new(&mut self.world, kit)?);
        Ok(())
    }

    pub fn draws_buildings(&self) -> bool {
        self.buildings.is_some()
    }

    /// Draws the trees and shrubs from the Greyhaven kits (#155), as the
    /// native viewer's scene does, their levels switching at the kits'
    /// distances times `lod_scale`. Chunks added before keep what they drew:
    /// the page adds them again.
    pub fn set_forest(&mut self, kit: &ForestKit, lod_scale: f32) {
        if let Some(layer) = self.forest.take() {
            for shown in self.chunks.values_mut() {
                shown.forest_shown.clear(&mut self.world);
            }
            layer.remove(&mut self.world);
        }
        self.forest = Some(ForestLayer::new(
            &mut self.world,
            kit,
            self.dressing.bark(),
            lod_scale,
        ));
    }

    /// Whether the trees and shrubs are drawn from the kits (#155).
    pub fn has_forest(&self) -> bool {
        self.forest.is_some()
    }

    /// Switches the forests' levels at the kits' distances times `lod_scale`
    /// (another quality profile's).
    pub fn set_forest_lod_scale(&mut self, lod_scale: f32) {
        if let Some(forest) = &mut self.forest {
            forest.set_lod_scale(lod_scale);
        }
    }

    /// Shows each chunk's plants at their levels of detail seen from `eye`,
    /// cross-faded across each switch, as the native viewer's scene does
    /// (#155). An unchanged view edits nothing.
    pub fn update_forest(&mut self, eye: Vec3) -> ForestWork {
        let mut work = ForestWork::default();
        let Some(layer) = &self.forest else {
            return work;
        };
        for shown in self.chunks.values_mut() {
            if !shown.plants.is_empty() {
                work += shown
                    .forest_shown
                    .update(&mut self.world, layer, &shown.plants, eye);
            }
        }
        work
    }

    /// Draws the rocks from their kits (`docs/rocks.md`), as the native
    /// viewer's scene does, their levels switching at the kits' distances
    /// times `lod_scale`. Chunks added before keep their stand-ins: the page
    /// adds them again.
    pub fn set_rocks(&mut self, kit: &RockKit, lod_scale: f32) {
        if let Some(layer) = self.rocks.take() {
            for shown in self.chunks.values_mut() {
                shown.rocks_shown.clear(&mut self.world);
            }
            layer.remove(&mut self.world);
        }
        self.rocks = Some(RockLayer::new(
            &mut self.world,
            kit,
            self.dressing.rock.map(Detail::rocks),
            lod_scale,
        ));
    }

    /// Whether the rocks are drawn from their kits.
    pub fn has_rocks(&self) -> bool {
        self.rocks.is_some()
    }

    /// The kit pieces the rock layer draws.
    pub fn rock_pieces(&self) -> usize {
        self.rocks.as_ref().map_or(0, RockLayer::pieces)
    }

    /// Switches the rocks' levels at the kits' distances times `lod_scale`.
    pub fn set_rocks_lod_scale(&mut self, lod_scale: f32) {
        if let Some(rocks) = &mut self.rocks {
            rocks.set_lod_scale(lod_scale);
        }
    }

    /// Shows each chunk's kit rocks at their levels of detail seen from
    /// `eye`, as the native viewer's scene does. An unchanged view edits
    /// nothing.
    pub fn update_rocks(&mut self, eye: Vec3) -> RockWork {
        let mut work = RockWork::default();
        let Some(layer) = &self.rocks else {
            return work;
        };
        for shown in self.chunks.values_mut() {
            if !shown.rocks.is_empty() {
                work += shown
                    .rocks_shown
                    .update(&mut self.world, layer, &shown.rocks, eye);
            }
        }
        work
    }

    /// The shown kit rocks per level of detail (finest first, the last
    /// counting every coarser one), and how many are beyond their drawing
    /// distance.
    pub fn rock_levels(&self) -> ([u32; 4], u32) {
        let mut levels = [0; 4];
        let mut hidden = 0;
        for level in self.chunks.values().flat_map(|s| s.rocks_shown.levels()) {
            match level {
                Some(level) => levels[level.min(3)] += 1,
                None => hidden += 1,
            }
        }
        (levels, hidden)
    }

    /// The shown plants per level of detail, and how many are cross-fading
    /// between two (#155).
    pub fn forest_levels(&self) -> ([u32; 3], u32) {
        let mut levels = [0; 3];
        let mut fading = 0;
        for state in self.chunks.values().flat_map(|s| s.forest_shown.states()) {
            levels[usize::from(state.level).min(2)] += 1;
            fading += u32::from(state.step > 0);
        }
        (levels, fading)
    }

    /// Draws the meadow from `kit` at `quality` (#125), or no grass for
    /// `None`, as the native viewer's scene does: only its flowers while the
    /// grass field draws the grass ([`Self::set_grass_field`]).
    pub fn set_meadow(&mut self, meadow: Option<(&Kit, MeadowQuality)>) {
        for shown in self.chunks.values_mut() {
            shown.meadow_shown.clear(&mut self.world);
        }
        if let Some(layer) = self.meadow.take() {
            layer.remove(&mut self.world);
        }
        self.meadow = meadow.map(|(kit, quality)| {
            let mut layer = MeadowLayer::new(&mut self.world, kit, quality);
            layer.set_grass(self.field.is_none());
            layer
        });
    }

    /// Draws the meadow's grass as render-engine's grass field at `quality`
    /// (#156), the kit keeping only its flowers, or leaves the grass to the
    /// kit for `None`, as the native viewer's scene does (#142). The viewport
    /// draws the field at [`Self::grass_view`]. The page tints the terrain it
    /// hands over under the grass.
    pub fn set_grass_field(&mut self, quality: Option<MeadowQuality>) {
        self.field = quality;
        if quality.is_some() {
            self.world.set_grass_species(&field_species());
        }
        for shown in self.chunks.values_mut() {
            shown.meadow_shown.clear(&mut self.world);
            if let Some(tile) = shown.grass_shown.take() {
                self.world.remove_grass_tile(tile);
            }
            if let (Some(_), Some(tile)) = (quality, &shown.grass) {
                shown.grass_shown = Some(self.world.add_grass_tile(tile));
            }
        }
        if let Some(layer) = &mut self.meadow {
            layer.set_grass(quality.is_none());
        }
    }

    /// The grass view the viewport draws the field with, when it is on.
    pub fn grass_view(&self) -> Option<GrassView> {
        self.field.map(field_view)
    }

    /// The grass field's quality, when it draws the grass.
    pub fn grass_field(&self) -> Option<MeadowQuality> {
        self.field
    }

    /// Grass tiles shown.
    pub fn grass_tiles(&self) -> usize {
        self.chunks
            .values()
            .filter(|shown| shown.grass_shown.is_some())
            .count()
    }

    pub fn meadow_quality(&self) -> Option<MeadowQuality> {
        self.meadow.as_ref().map(MeadowLayer::quality)
    }

    /// Shows each chunk's meadow as seen from `eye`; an unchanged view edits
    /// nothing.
    pub fn update_meadow(&mut self, eye: Vec3) -> MeadowWork {
        let mut work = MeadowWork::default();
        let Some(layer) = &self.meadow else {
            return work;
        };
        for shown in self.chunks.values_mut() {
            if let Some(meadow) = &shown.meadow {
                work += shown
                    .meadow_shown
                    .update(&mut self.world, layer, meadow, eye.to_array());
            }
        }
        work
    }

    /// Shows each chunk's buildings at their levels of detail seen from `eye`
    /// through a vertical field of view of `fov_y` radians, as the native
    /// viewer's scene does (#146); returns the instance edits.
    pub fn update_buildings(&mut self, eye: Vec3, fov_y: f32) -> u32 {
        let Some(layer) = &self.buildings else {
            return 0;
        };
        let view = LodView {
            eye,
            tan_half_fov: (fov_y * 0.5).tan(),
            tier: self.building_tier,
        };
        let mut edits = 0;
        for shown in self.chunks.values_mut() {
            if !shown.buildings.is_empty() {
                edits +=
                    shown
                        .buildings_shown
                        .update(&mut self.world, layer, &shown.buildings, &view);
            }
        }
        edits
    }

    /// Draws `mesh` as part `index` of the far terrain beyond the shown chunks
    /// (#150, #152), in compact vertices on a grid of `quantum` metres,
    /// replacing what that part drew; `None` draws nothing there. Returns the
    /// bytes uploaded.
    pub fn set_far_part(&mut self, index: usize, mesh: Option<&MeshData>, quantum: f32) -> u64 {
        if self.far.len() <= index {
            self.far.resize(index + 1, None);
        }
        let Some(data) = mesh else {
            if let Some((mesh, instance, _)) = self.far[index].take() {
                self.world.remove_instance(instance);
                self.world.remove_mesh(mesh);
            }
            return 0;
        };
        let before = self.world.work().upload_bytes;
        let mesh = self
            .world
            .add_compact_mesh(data, quantum)
            .unwrap_or_else(|_| self.world.add_mesh(data));
        let instance = Instance {
            mesh,
            material: self.layers.materials[&Layer::Far],
            world_from_local: Mat4::IDENTITY,
            previous_world_from_local: None,
            skin: None,
            shadow: casting(Layer::Far),
            appearance: Default::default(),
        };
        let triangles = data.indices.len() as u64 / 3;
        let instance = match self.far[index] {
            // The part's instance stays; only its mesh is new.
            Some((old, instance_id, _)) => {
                self.world.set_instance(instance_id, instance);
                self.world.remove_mesh(old);
                instance_id
            }
            None => self.world.add_instance(instance),
        };
        self.far[index] = Some((mesh, instance, triangles));
        self.world.work().upload_bytes - before
    }

    /// Draws no far terrain.
    pub fn clear_far(&mut self) {
        for index in 0..self.far.len() {
            self.set_far_part(index, None, 1.0);
        }
    }

    /// The far terrain's triangles, when it is drawn.
    pub fn far_triangles(&self) -> Option<u64> {
        let parts = self.far.iter().flatten();
        (parts.clone().count() > 0).then(|| parts.map(|(_, _, triangles)| triangles).sum())
    }

    pub fn world(&self) -> &World {
        &self.world
    }

    pub fn world_mut(&mut self) -> &mut World {
        &mut self.world
    }

    /// Uploads a chunk's meshes and adds the instances that draw it and its
    /// scenery, replacing whatever `id` showed.
    pub fn add(&mut self, id: u32, payload: &ChunkPayload) -> UploadStats {
        self.remove(id);
        let before = self.world.work().upload_bytes;
        let mut meshes = Vec::new();
        for (layer, mesh) in payload.meshes() {
            // With the kit, the buildings replace their collision massing.
            if layer == Layer::Overhang && self.buildings.is_some() {
                continue;
            }
            let handle = match layer {
                // The textured ground (#127): its masks, and its colours as
                // the layers' tints. Compact vertices carry no masks.
                Layer::Terrain if let Some(ground) = &self.ground => self
                    .world
                    .add_mesh(&ground.dress(mesh, &payload.surface_mask)),
                // Compact vertices where the chunk fits the quantum's range.
                Layer::Terrain => self
                    .world
                    .add_compact_mesh(mesh, POSITION_QUANTUM)
                    .unwrap_or_else(|_| self.world.add_mesh(mesh)),
                _ => self.world.add_mesh(mesh),
            };
            meshes.push((layer, handle));
        }
        let instance =
            |layers: &Layers, layer: Layer, mesh: MeshId, world_from_local: Mat4| Instance {
                mesh,
                material: layers.materials[&layer],
                world_from_local,
                previous_world_from_local: None,
                skin: None,
                shadow: casting(layer),
                appearance: Default::default(),
            };
        let mut instances = Vec::new();
        for &(layer, mesh) in &meshes {
            let drawn = instance(&self.layers, layer, mesh, Mat4::IDENTITY);
            instances.push((layer, self.world.add_instance(drawn)));
        }
        // Trees and shrubs whose kit is here are the kits' plants (#155), which
        // follow the camera ([`Self::update_forest`]).
        let (placements, plants) = payload.scenery(self.forest.as_ref());
        for (layer, transform) in placements {
            let drawn = instance(&self.layers, layer, self.layers.shared[&layer], transform);
            instances.push((layer, self.world.add_instance(drawn)));
        }
        // Rocks whose kit is here follow the camera ([`Self::update_rocks`]); the
        // others draw their piece's stand-in.
        let (rocks, stand_ins) = payload.rocks(self.rocks.as_ref());
        for rock in stand_ins {
            let mesh = self.layers.rocks[rock.piece];
            let drawn = instance(&self.layers, Layer::Rock, mesh, rock.world_from_local);
            instances.push((Layer::Rock, self.world.add_instance(drawn)));
        }
        if let Some(buildings) = &self.buildings {
            // The modules follow the camera ([`Self::update_buildings`], #146); a
            // kit without socles draws a plain stone foundation, which the chunk owns.
            for building in &payload.buildings {
                if let Some(foundation) = buildings.foundation(building) {
                    let mesh = self.world.add_mesh(&foundation);
                    meshes.push((Layer::Building, mesh));
                    let drawn = Instance {
                        mesh,
                        material: buildings.stone(),
                        world_from_local: Mat4::IDENTITY,
                        previous_world_from_local: None,
                        skin: None,
                        shadow: ShadowCasting::ALL,
                        appearance: Default::default(),
                    };
                    instances.push((Layer::Building, self.world.add_instance(drawn)));
                }
            }
        }
        let stats = UploadStats {
            bytes: self.world.work().upload_bytes - before,
            meshes: meshes.len() as u32,
            instances: instances.len() as u32,
        };
        let grass_shown = match (self.field, &payload.grass) {
            (Some(_), Some(tile)) => Some(self.world.add_grass_tile(tile)),
            _ => None,
        };
        self.chunks.insert(
            id,
            Shown {
                meshes,
                instances,
                triangles: payload.triangles(),
                bytes: stats.bytes,
                meadow: payload.meadow.clone(),
                meadow_shown: ShownMeadow::default(),
                grass: payload.grass.clone(),
                grass_shown,
                buildings: payload.buildings.clone(),
                buildings_shown: ShownBuildings::default(),
                plants,
                forest_shown: ShownForest::default(),
                rocks,
                rocks_shown: ShownRocks::default(),
            },
        );
        stats
    }

    /// Removes a chunk's instances and meshes. True if it was shown.
    pub fn remove(&mut self, id: u32) -> bool {
        let Some(mut shown) = self.chunks.remove(&id) else {
            return false;
        };
        shown.meadow_shown.clear(&mut self.world);
        shown.buildings_shown.clear(&mut self.world);
        shown.forest_shown.clear(&mut self.world);
        shown.rocks_shown.clear(&mut self.world);
        if let Some(tile) = shown.grass_shown {
            self.world.remove_grass_tile(tile);
        }
        for (_, instance) in shown.instances {
            self.world.remove_instance(instance);
        }
        for (_, mesh) in shown.meshes {
            self.world.remove_mesh(mesh);
        }
        true
    }

    pub fn handles(&self, id: u32) -> Option<ChunkHandles> {
        self.chunks.get(&id).map(|shown| ChunkHandles {
            meshes: shown.meshes.clone(),
            instances: shown.instances.clone(),
        })
    }

    pub fn chunks(&self) -> usize {
        self.chunks.len()
    }

    /// The shown chunks' own triangles, and the bytes every shown mesh
    /// uploaded with the shared ones.
    pub fn triangles_and_bytes(&self) -> (u64, u64) {
        self.chunks
            .values()
            .fold((0, self.shared_bytes), |(triangles, bytes), shown| {
                (triangles + shown.triangles, bytes + shown.bytes)
            })
    }

    /// The retained instances, per layer.
    pub fn instances(&self) -> BTreeMap<Layer, u64> {
        let mut counts = BTreeMap::new();
        for (layer, _) in self.chunks.values().flat_map(|shown| &shown.instances) {
            *counts.entry(*layer).or_insert(0) += 1;
        }
        let plants: usize = self
            .chunks
            .values()
            .map(|shown| shown.forest_shown.instances())
            .sum();
        if plants > 0 {
            counts.insert(Layer::Forest, plants as u64);
        }
        let rocks: usize = self
            .chunks
            .values()
            .map(|shown| shown.rocks_shown.instances())
            .sum();
        if rocks > 0 {
            counts.insert(Layer::Rocks, rocks as u64);
        }
        counts
    }
}

/// The camera of a frame.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct View {
    pub eye: Vec3,
    pub forward: Vec3,
    /// Vertical field of view in radians.
    pub fov_y: f32,
    pub near: f32,
}

/// The frame's scene: the camera under the page's outdoor light (#128) within
/// the quality profile. `time` drives the water.
pub fn frame_scene(
    view: View,
    light: &worldgen_light::SceneLight,
    time: f32,
    quality: &ResolvedQuality,
) -> Scene {
    let camera = Camera {
        eye: view.eye,
        target: view.eye + view.forward,
        fov_y: view.fov_y,
        near: view.near,
        ev100: light.ev100,
        shadow_filter: ShadowFilter::Gaussian,
        tonemapping: Tonemapping::TonyMcMapface,
    };
    worldgen_light::render::scene(light, camera, time, quality)
}

/// A tapered cylinder of `sides` faces with caps, centred on its middle,
/// like three's `CylinderGeometry(top, bottom, height, sides)`.
pub fn cylinder(bottom: f32, top: f32, height: f32, sides: u32) -> MeshData {
    let mut mesh = MeshData::default();
    let half = height * 0.5;
    let slope = (bottom - top) / height;
    for side in 0..sides {
        let angles = [side, side + 1].map(|i| i as f32 / sides as f32 * std::f32::consts::TAU);
        let [a, b] = angles.map(|angle| Vec3::new(angle.cos(), 0.0, angle.sin()));
        let base = mesh.positions.len() as u32;
        mesh.positions.extend([
            a * bottom - Vec3::Y * half,
            b * bottom - Vec3::Y * half,
            b * top + Vec3::Y * half,
            a * top + Vec3::Y * half,
        ]);
        mesh.normals
            .extend([a, b, b, a].map(|around| (around + Vec3::Y * slope).normalize()));
        mesh.indices
            .extend([base, base + 2, base + 1, base, base + 3, base + 2]);
        for (y, radius, normal, order) in [
            (-half, bottom, -Vec3::Y, [0, 1, 2]),
            (half, top, Vec3::Y, [0, 2, 1]),
        ] {
            let base = mesh.positions.len() as u32;
            mesh.positions.extend([
                Vec3::Y * y,
                a * radius + Vec3::Y * y,
                b * radius + Vec3::Y * y,
            ]);
            mesh.normals.extend([normal; 3]);
            mesh.indices.extend(order.map(|i| base + i));
        }
    }
    mesh
}

/// A cone centred on its middle, like three's `ConeGeometry`.
pub fn cone(radius: f32, height: f32, sides: u32) -> MeshData {
    cylinder(radius, 0.0, height, sides)
}

/// A low sphere, like three's `SphereGeometry(radius, 6, 5)`.
pub fn sphere(radius: f32) -> MeshData {
    MeshData::shape(Shape::Sphere {
        radius,
        sectors: 6,
        stacks: 5,
    })
}

#[cfg(test)]
mod tests {
    use render_engine::headless::Headless;

    use super::*;

    /// A 2 × 2 cell chunk with a pond, an overhang triangle and one of each
    /// scenery kind.
    fn payload(x: f32) -> ChunkPayload {
        let mut positions = Vec::new();
        for z in 0..3 {
            for column in 0..3 {
                positions.extend([x + column as f32, 0.5, z as f32]);
            }
        }
        let normals = [0.0, 1.0, 0.0].repeat(9);
        let colors = [0.3, 0.5, 0.2].repeat(9);
        let indices = vec![
            0, 3, 1, 1, 3, 4, 1, 4, 2, 2, 4, 5, 3, 6, 4, 4, 6, 7, 4, 7, 5, 5, 7, 8,
        ];
        ChunkPayload::from_arrays(
            &positions,
            &normals,
            &colors,
            indices,
            &[
                x,
                1.0,
                0.0,
                x + 2.0,
                1.0,
                0.0,
                x,
                1.0,
                2.0,
                x + 9.0,
                1.0,
                9.0,
            ],
            &[1.5, 6.0, 0.0, 9.0],
            &[],
            &[0, 2, 1],
            &[x, 0.0, 0.0, x, 1.0, 0.0, x, 0.0, 1.0],
            &[0, 1, 2],
            vec![x, 0.5, 1.0, 0.3, 1.0],
            vec![x + 1.0, 0.5, 1.0, 0.0, 0.8],
            &rock(x),
            &[],
            &[],
        )
    }

    /// One packed rock (`worldgen_rocks::pack`): the first river boulder.
    fn rock(x: f32) -> Vec<f32> {
        let at = Vec3::new(x + 2.0, 0.5, 1.0);
        let transform =
            Mat4::from_scale_rotation_translation(Vec3::splat(1.2), Quat::from_rotation_y(1.0), at);
        let mut packed = vec![0.0, 13.0, 1.2, at.x, at.y, at.z];
        packed.extend(transform.to_cols_array());
        packed
    }

    #[test]
    fn payloads_carry_every_layer() {
        let chunk = payload(0.0);
        assert_eq!(chunk.triangles(), 8 + 1 + 1);
        let water = chunk.water.as_ref().unwrap();
        // The unreferenced fourth vertex is dropped; depth becomes alpha.
        assert_eq!(water.positions.len(), 3);
        assert_eq!(
            water.colors.iter().map(|c| c.w).collect::<Vec<_>>(),
            [0.5, 0.0, 1.0]
        );
        let overhang = chunk.overhang.as_ref().unwrap();
        assert_eq!(overhang.normals, [Vec3::X; 3]);
        let layers: Vec<Layer> = chunk
            .scenery(None)
            .0
            .iter()
            .map(|(layer, _)| *layer)
            .collect();
        assert_eq!(layers, [Layer::Trunk, Layer::Crown, Layer::Shrub]);
        // A crown stands 2.5 m × scale above its root.
        let crown = chunk.scenery(None).0[1].1;
        assert!((crown.w_axis.y - 3.0).abs() < 1e-6);
        // The rock is its piece at its transform; without its kit, its stand-in draws.
        let (kit, stand_ins) = chunk.rocks(None);
        assert!(kit.is_empty());
        assert_eq!(stand_ins.len(), 1);
        assert_eq!(
            worldgen_rocks::PIECES[stand_ins[0].piece].key,
            "river-stones.kit.boulder-1"
        );
        assert_eq!(stand_ins[0].world_from_local.w_axis.x, 2.0);
    }

    #[test]
    fn props_are_closed_outward_shells() {
        for mesh in [cylinder(0.28, 0.18, 2.1, 7), cone(1.05, 2.9, 8)] {
            for triangle in mesh.indices.as_chunks::<3>().0 {
                let [a, b, c] = triangle.map(|i| mesh.positions[i as usize]);
                let face = (b - a).cross(c - a);
                if face.length() < 1e-6 {
                    continue;
                }
                assert!(
                    face.dot((a + b + c) / 3.0) > 0.0,
                    "{triangle:?} faces inward"
                );
                assert!(mesh.normals[triangle[0] as usize].dot(face) > 0.0);
            }
        }
    }

    /// Handles live exactly while a chunk is shown, and another chunk's
    /// edits leave them alone.
    #[test]
    fn chunk_handles_follow_what_the_page_shows() {
        let Ok(gpu) = Headless::new() else {
            eprintln!("no GPU adapter: skipped");
            return;
        };
        let mut scene = ChunkScene::new(gpu.renderer());
        let upload = scene.add(1, &payload(0.0));
        assert_eq!(upload.meshes, 3);
        assert_eq!(upload.instances, 3 + 4);
        assert!(upload.bytes > 0);
        let first = scene.handles(1).unwrap();
        scene.add(2, &payload(64.0));
        assert_eq!(scene.handles(1), Some(first.clone()));
        assert_eq!(scene.instances()[&Layer::Rock], 2);
        assert!(scene.remove(2));
        assert!(!scene.remove(2));
        assert_eq!(scene.handles(1), Some(first));
        assert_eq!(scene.chunks(), 1);
        // Showing a chunk again replaces its handles.
        scene.add(1, &payload(0.0));
        assert_eq!(scene.chunks(), 1);
        assert_eq!(scene.instances().values().sum::<u64>(), 7);
        assert!(scene.remove(1));
        assert_eq!(scene.triangles_and_bytes().0, 0);
        assert!(scene.instances().is_empty());
    }

    /// A chunk with a cover grows its field on its own lattice; tiles live
    /// while the chunk is shown and the field is on (#156), as natively.
    #[test]
    fn grass_tiles_follow_the_shown_chunks_with_the_field_on() {
        let with_grass = |x: f32, coord: [i32; 2]| {
            let mut positions = Vec::new();
            for z in 0..3 {
                for column in 0..3 {
                    positions.extend([x + column as f32, 0.5, z as f32]);
                }
            }
            payload(x).with_grass(&positions, &[200, 0, 0, 40].repeat(9), coord, 2.0, 2)
        };
        let chunk = with_grass(0.0, [0, 0]);
        let tile = chunk.grass.as_ref().unwrap();
        assert_eq!(
            (tile.origin, tile.size, tile.samples),
            (Vec2::splat(-1.0), 2.0, 3)
        );
        assert_eq!(tile.split, render_engine::grass::TileSplit::AntiDiagonal);
        assert_eq!((tile.heights[4], tile.coverage[4]), (0.5, [200, 0, 0, 40]));
        assert!(
            payload(0.0)
                .with_grass(&[], &[], [0, 0], 2.0, 2)
                .grass
                .is_none()
        );

        let Ok(gpu) = Headless::new() else {
            eprintln!("no GPU adapter: skipped");
            return;
        };
        let mut scene = ChunkScene::new(gpu.renderer());
        scene.add(1, &chunk);
        scene.add(2, &with_grass(64.0, [32, 0]));
        scene.add(3, &payload(128.0));
        // The kit draws the grass: no tiles, no view.
        assert_eq!((scene.grass_tiles(), scene.grass_view()), (0, None));
        scene.set_grass_field(Some(MeadowQuality::Medium));
        assert_eq!(scene.grass_tiles(), 2);
        assert_eq!(scene.grass_view(), Some(field_view(MeadowQuality::Medium)));
        assert!(scene.remove(2));
        assert_eq!(scene.grass_tiles(), 1);
        scene.add(2, &with_grass(64.0, [32, 0]));
        assert_eq!(scene.grass_tiles(), 2);
        scene.set_grass_field(None);
        assert_eq!((scene.grass_tiles(), scene.grass_view()), (0, None));
    }
}
