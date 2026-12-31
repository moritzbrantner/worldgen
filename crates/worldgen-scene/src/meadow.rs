//! The meadow drawn through render-engine: the native viewer's and the
//! browser WebGPU lane's shared meadow layer (#125).
//!
//! The kit's pieces are uploaded once into the consumer's `World`, one
//! alpha-masked, double-sided material per tint over the kit's atlas
//! ([`MeadowLayer`]). Each shown chunk keeps its patches as retained
//! instances ([`ShownMeadow`]): per tile and group, the prefix of its
//! rank-sorted patches that the eye's distance keeps, on the full-detail or
//! the `lod1` meshes. Moving the eye only adds or removes instances at the end
//! of a prefix, or swaps a tile's meshes when it crosses the detail distance,
//! so an unchanged view edits nothing.

use glam::{Vec3, Vec4};
use render_engine::{
    grass::{GrassSpecies, GrassTile, GrassView, TileSplit},
    material::{AlphaMode, BackFaceNormals, StandardMaterial, TextureData},
    mesh::MeshData,
    world::{Instance, InstanceId, MaterialId, MeshId, ShadowCasting, TextureId, World},
};

use render_engine_kits::{Files, Kit as ReadKit, texture::Encoding};
use worldgen_meadow::{
    Ladder, MeadowChunk, Patch, Quality, Species, TINTS, TileView, VARIANTS,
    field::{Cover, FieldSpecies, GrassField, SPECIES},
};

/// The kit as the consumer loaded it: per species (in [`Species::ALL`]
/// order) its meshes in [`worldgen_meadow::VARIANTS`] order, and the atlas they share.
#[derive(Clone, Debug)]
pub struct Kit {
    pub meshes: Vec<[MeshData; 2]>,
    pub atlas: TextureData,
}

impl Kit {
    /// The `greyhaven-meadow` kit through render-engine's kit reader: every species' pieces in
    /// [`worldgen_meadow::VARIANTS`] (one glTF scene of one mesh each: positions, normals, UVs
    /// and `COLOR_0`) and the atlas they share (KTX2, transcoded to RGBA8 with its mips).
    pub fn read<F: Files>(kit: &ReadKit<F>) -> Result<Self, String> {
        Self::read_with_encoding(kit, Encoding::Rgba8)
    }

    /// Decode from the original kit for the current device, preserving the mip chain.
    pub fn read_with_encoding<F: Files>(
        kit: &ReadKit<F>,
        encoding: Encoding,
    ) -> Result<Self, String> {
        let mut atlas: Option<render_engine_kits::scene::TextureRef> = None;
        let mut meshes = Vec::new();
        for species in Species::ALL {
            let mut pair = Vec::new();
            for variant in VARIANTS {
                let scene = kit
                    .scene(species.key(), variant)
                    .map_err(|e| e.to_string())?;
                let part = scene
                    .parts
                    .into_iter()
                    .next()
                    .ok_or_else(|| format!("{} {variant}: no mesh", species.key()))?;
                let image = part
                    .material
                    .base_color_texture
                    .ok_or_else(|| format!("{} {variant}: no atlas", species.key()))?;
                match &atlas {
                    None => atlas = Some(image),
                    Some(first) if first.path != image.path => {
                        return Err(format!("{} {variant} uses another atlas", species.key()));
                    }
                    Some(_) => {}
                }
                pair.push(part.mesh);
            }
            let [full, lod1]: [MeshData; 2] = pair.try_into().expect("two variants");
            meshes.push([full, lod1]);
        }
        let atlas = atlas.ok_or("no pieces")?;
        let atlas = kit
            .texture_data(&atlas, encoding)
            .map_err(|e| e.to_string())?;
        Ok(Self { meshes, atlas })
    }

    /// Triangles of each species' meshes, full detail first.
    pub fn triangles(&self) -> Vec<[u32; 2]> {
        self.meshes
            .iter()
            .map(|meshes| meshes.each_ref().map(|mesh| mesh.indices.len() as u32 / 3))
            .collect()
    }
}

/// The kit's resources in one `World`, and the quality it draws at.
pub struct MeadowLayer {
    meshes: Vec<[MeshId; 2]>,
    materials: Vec<MaterialId>,
    atlas: TextureId,
    quality: Quality,
    ladder: Ladder,
    /// Whether it draws the kit's grass; flowers always.
    grass: bool,
}

impl MeadowLayer {
    pub fn new(world: &mut World, kit: &Kit, quality: Quality) -> Self {
        assert_eq!(
            kit.meshes.len(),
            Species::ALL.len(),
            "one mesh pair per species"
        );
        let atlas = world.add_texture(&kit.atlas);
        let meshes = kit
            .meshes
            .iter()
            .map(|pair| pair.each_ref().map(|mesh| world.add_mesh(mesh)))
            .collect();
        let materials = TINTS
            .iter()
            .map(|&[r, g, b]| {
                world.add_material(&StandardMaterial {
                    base_color: Vec4::new(r, g, b, 1.0),
                    base_color_texture: Some(atlas),
                    // Grass and flower cards point their normals skyward on both faces.
                    alpha_mode: AlphaMode::Mask(0.5),
                    double_sided: true,
                    back_face_normals: BackFaceNormals::Keep,
                    metallic: 0.0,
                    perceptual_roughness: 0.92,
                    ..StandardMaterial::default()
                })
            })
            .collect();
        Self {
            meshes,
            materials,
            atlas,
            quality,
            ladder: quality.ladder(),
            grass: true,
        }
    }

    pub fn quality(&self) -> Quality {
        self.quality
    }

    pub fn ladder(&self) -> Ladder {
        self.ladder
    }

    /// Draws at `quality` from now on. Shadow casting is fixed per instance,
    /// so every [`ShownMeadow`] must be cleared first.
    pub fn set_quality(&mut self, quality: Quality) {
        self.quality = quality;
        self.ladder = quality.ladder();
    }

    /// Draws the kit's grass (the default) or, where a grass field (#142)
    /// draws the grass, only its flowers. Every [`ShownMeadow`] must be
    /// cleared first.
    pub fn set_grass(&mut self, grass: bool) {
        self.grass = grass;
    }

    /// Whether it draws `species`.
    pub fn draws(&self, species: Species) -> bool {
        self.grass || species.is_flower()
    }

    fn instance(&self, patch: &Patch, detailed: bool) -> Instance {
        let cascades = self.ladder.shadow_cascades;
        Instance {
            mesh: self.meshes[patch.species as usize][usize::from(!detailed)],
            material: self.materials[usize::from(patch.tint)],
            world_from_local: glam::Mat4::from_cols_array(&patch.world_from_local()),
            previous_world_from_local: None,
            skin: None,
            appearance: Default::default(),
            shadow: if cascades == 0 {
                ShadowCasting::NONE
            } else {
                ShadowCasting {
                    sun_cascades: cascades,
                    ..ShadowCasting::ALL
                }
            },
        }
    }

    /// Removes the kit's meshes, materials and atlas. Every [`ShownMeadow`]
    /// must be cleared first.
    pub fn remove(self, world: &mut World) {
        for material in self.materials {
            world.remove_material(material);
        }
        for mesh in self.meshes.into_iter().flatten() {
            world.remove_mesh(mesh);
        }
        world.remove_texture(self.atlas);
    }
}

/// What a meadow update drew and changed.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct MeadowWork {
    /// Patches shown (before render-engine's culling).
    pub patches: u32,
    /// Retained instances added, changed and removed.
    pub edits: u32,
}

impl std::ops::AddAssign for MeadowWork {
    fn add_assign(&mut self, other: Self) {
        self.patches += other.patches;
        self.edits += other.edits;
    }
}

#[derive(Clone, Debug, Default)]
struct ShownGroup {
    instances: Vec<InstanceId>,
    detailed: bool,
}

/// One shown chunk's meadow instances, per tile and group, and what each
/// tile last showed.
#[derive(Clone, Debug, Default)]
pub struct ShownMeadow {
    tiles: Vec<Vec<ShownGroup>>,
    views: Vec<Option<TileView>>,
}

impl ShownMeadow {
    /// Shows what `chunk` draws seen from `eye` at the layer's quality.
    pub fn update(
        &mut self,
        world: &mut World,
        layer: &MeadowLayer,
        chunk: &MeadowChunk,
        eye: [f32; 3],
    ) -> MeadowWork {
        let mut work = MeadowWork::default();
        self.tiles.resize_with(chunk.tiles.len(), Vec::new);
        self.views.resize(chunk.tiles.len(), None);
        for ((tile, shown), last) in chunk.tiles.iter().zip(&mut self.tiles).zip(&mut self.views) {
            let view = layer.ladder.view(tile, eye);
            if *last == Some(view) {
                // Nothing to edit: count what it shows.
                work.patches += shown.iter().map(|g| g.instances.len() as u32).sum::<u32>();
                continue;
            }
            *last = Some(view);
            shown.resize_with(tile.groups.len(), ShownGroup::default);
            for (group, shown) in tile.groups.iter().zip(shown) {
                let target = if layer.draws(group.species) {
                    group.shown(view.fraction)
                } else {
                    0
                };
                while shown.instances.len() > target {
                    if let Some(instance) = shown.instances.pop() {
                        world.remove_instance(instance);
                        work.edits += 1;
                    }
                }
                if shown.detailed != view.detailed {
                    shown.detailed = view.detailed;
                    for (instance, patch) in shown.instances.iter().zip(&group.patches) {
                        world.set_instance(*instance, layer.instance(patch, view.detailed));
                        work.edits += 1;
                    }
                }
                while shown.instances.len() < target {
                    let patch = &group.patches[shown.instances.len()];
                    shown
                        .instances
                        .push(world.add_instance(layer.instance(patch, view.detailed)));
                    work.edits += 1;
                }
                work.patches += target as u32;
            }
        }
        work
    }

    /// Removes every instance; returns how many.
    pub fn clear(&mut self, world: &mut World) -> u32 {
        let mut removed = 0;
        self.views.clear();
        for instance in self
            .tiles
            .drain(..)
            .flatten()
            .flat_map(|group| group.instances)
        {
            world.remove_instance(instance);
            removed += 1;
        }
        removed
    }

    /// Instances shown.
    pub fn instances(&self) -> usize {
        self.tiles
            .iter()
            .flatten()
            .map(|group| group.instances.len())
            .sum()
    }
}

/// The grass field's species (#142) in [`FieldSpecies`] order: render-engine's
/// presets, the forest floor's darker and the banks' taller and lusher, and the gardens' mown
/// lawn (#255, render-engine's `LAWN` as it is).
///
/// Where a body walks through them (#254, [`crate::trample`]) each stands up
/// again over its own `recovery` and lies under its own `trail_tint`: the
/// plains as render-engine's meadow (4 s, the lighter, warmer undersides of
/// laid grass); the forest floor's short grass springs back quickly (2 s) and
/// shows little sheen in the shade; the tall dry stalks stay down longest
/// (9 s, a pale straw trail); the banks' wet, lush grass lies flat longer than
/// the plains' (6 s) with a cooler sheen; the lawn keeps render-engine's (2 s,
/// a mown lawn's stripes).
pub fn field_species() -> [GrassSpecies; SPECIES] {
    let plains = GrassSpecies {
        recovery: 4.0,
        trail_tint: Vec3::new(1.25, 1.2, 0.95),
        ..GrassSpecies::MEADOW
    };
    let short = GrassSpecies {
        height: [0.09, 0.24],
        clump_size: 0.4,
        tip_color: Vec3::new(0.115, 0.235, 0.045),
        recovery: 2.0,
        trail_tint: Vec3::new(1.1, 1.08, 1.0),
        ..GrassSpecies::SHORT
    };
    let dry = GrassSpecies {
        height: [0.35, 0.85],
        recovery: 9.0,
        trail_tint: Vec3::new(1.1, 1.05, 0.9),
        ..GrassSpecies::TALL_DRY
    };
    let bank = GrassSpecies {
        density: 450.0,
        height: [0.3, 0.75],
        width: 0.014,
        curvature: 0.65,
        lean: 0.25,
        clump_size: 0.55,
        clumping: 0.7,
        root_color: Vec3::new(0.024, 0.06, 0.018),
        tip_color: Vec3::new(0.12, 0.29, 0.065),
        dryness: 0.08,
        stiffness: 0.9,
        recovery: 6.0,
        trail_tint: Vec3::new(1.15, 1.2, 1.05),
        ..GrassSpecies::MEADOW
    };
    let species = [plains, short, dry, bank, GrassSpecies::LAWN];
    debug_assert_eq!(species.len(), FieldSpecies::ALL.len());
    species
}

/// A chunk's grass field as render-engine's grass tile, its cells split
/// along the same diagonal as the chunk's triangles (`[a, c, b]`,
/// `[b, c, d]`), so every blade roots on the drawn ground. Species 0 to 3 go in
/// its first coverage set and the lawn in its second (render-engine#591), which
/// a tile without lawn leaves empty, so it uploads what it did before #255.
pub fn field_tile(field: &GrassField) -> GrassTile {
    let set = |cover: &Cover, first: usize| -> [u8; 4] {
        std::array::from_fn(|k| cover.get(first + k).copied().unwrap_or(0))
    };
    let second = field
        .coverage
        .iter()
        .any(|cover| cover[4..].iter().any(|&c| c > 0));
    GrassTile {
        origin: glam::Vec2::from_array(field.origin),
        size: field.size,
        samples: field.samples,
        heights: field.heights.clone(),
        coverage: field.coverage.iter().map(|cover| set(cover, 0)).collect(),
        coverage_1: if second {
            field.coverage.iter().map(|cover| set(cover, 4)).collect()
        } else {
            Vec::new()
        },
        // Nothing scattered through the field (render-engine#368).
        scatter: Vec::new(),
        split: TileSplit::AntiDiagonal,
    }
}

/// How far the ground under full grass turns to the grass's ground colour.
const GROUND_TINT: f32 = 0.9;
/// How much darker the ground under full grass is: the shade at the blades'
/// feet (#163).
const GROUND_SHADE: f32 = 0.4;
/// How far the ground's own brightness may lift or lower the grass's colour
/// under it (#163): the soil's value, not its hue.
const GROUND_VALUE: [f32; 2] = [0.75, 1.15];

/// Linear RGB's luminance (Rec. 709).
fn luminance(c: Vec3) -> f32 {
    c.dot(Vec3::new(0.2126, 0.7152, 0.0722))
}

/// Tints terrain vertex colours (linear) towards the grass field's ground
/// colour (render-engine's `GrassSpecies::ground_color`, the blades seen
/// from above) by the grass's cover at each vertex ([`grass_cover`]'s, one
/// per vertex), so the blades stand on ground of their own colour and hand
/// over to the terrain beyond the field's reach without a line (#142).
///
/// Under grass the ground takes the grass's hue most of the way already at
/// half cover (the blades' litter between them), keeps its own brightness
/// only as value around the grass's (pale sand a little lighter, dark humus
/// darker), and darkens where the grass is dense, the shade at the blades'
/// feet (#163). Bare ground, paths and wet banks without grass keep their
/// colour, and the alpha (the wetness) is untouched.
///
/// `litter` is the leaf litter at each vertex (`worldgen_forest::canopy`, 0 to 255; empty
/// without), which lies over this ground: the grass is cleared for it, but what shows between the
/// leaves is a wood's ground, not the biome's bare colour, so the grass's ground counts there,
/// in full from half the litter on. Lay the litter's own colour (`worldgen_forest::litter`) after.
///
/// [`grass_cover`]: worldgen_meadow::field::grass_cover
pub fn tint_ground(colors: &mut [Vec4], cover: &[Cover], litter: &[u8]) {
    let grounds = field_species().map(|species| species.ground_color());
    for (vertex, (color, cover)) in colors.iter_mut().zip(cover).enumerate() {
        let mut weights = cover.map(|c| f32::from(c) / 255.0);
        let under = litter
            .get(vertex)
            .map_or(0.0, |&l| (f32::from(l) / 127.5).min(1.0));
        weights[0] += (under - weights.iter().sum::<f32>()).max(0.0);
        let total: f32 = weights.iter().sum();
        if total <= 0.0 {
            continue;
        }
        let ground = grounds
            .iter()
            .zip(weights)
            .map(|(ground, weight)| *ground * weight)
            .sum::<Vec3>()
            / total;
        let dense = total.min(1.0);
        let base = color.truncate();
        let value = (luminance(base) / luminance(ground).max(1e-4))
            .sqrt()
            .clamp(GROUND_VALUE[0], GROUND_VALUE[1]);
        let share = GROUND_TINT * (1.0 - (1.0 - dense) * (1.0 - dense));
        let tinted = base.lerp(ground * value, share) * (1.0 - GROUND_SHADE * dense);
        *color = tinted.extend(color.w);
    }
}

/// How far and how densely a meadow quality draws the grass field:
/// render-engine's views of the same names, their blade caps included. A list
/// over its cap thins evenly on every lane (render-engine#365, as
/// three-lighting's on WebGL 2), so the field keeps the default caps again
/// (#172; #168 had raised them by half, when blades over the cap dropped in no
/// set order).
///
/// The trail a body leaves (#254) keeps render-engine's trample windows too:
/// 64, 48 and 32 m around the eye in 25, 30 and 33 cm texels at high, medium
/// and low. Each rung's window reaches past its near field (12, 9 and 6 m),
/// where a walker sees the blades bend, and the player's 70 cm wide body
/// spans two or more texels on every rung.
pub fn field_view(quality: Quality) -> GrassView {
    let mut view = match quality {
        Quality::Low => GrassView::LOW,
        Quality::Medium => GrassView::MEDIUM,
        Quality::High => GrassView::HIGH,
    };
    // Morph from seven to three segments as density starts falling. The
    // renderer morphs over the last quarter, so keep full curvature up to near.
    view.lod_distance = view.near * (4.0 / 3.0);
    view
}

#[cfg(test)]
mod tests {
    use render_engine::{headless::Headless, wgpu};

    use super::*;
    use worldgen_meadow::{Patch, TILE};

    #[test]
    fn blade_morph_keeps_the_dense_foreground_and_placement_budget() {
        for (quality, original) in [
            (Quality::Low, GrassView::LOW),
            (Quality::Medium, GrassView::MEDIUM),
            (Quality::High, GrassView::HIGH),
        ] {
            let view = field_view(quality);
            assert_eq!(view.lod_distance * 0.75, original.near);
            assert!(view.lod_distance < original.lod_distance);
            assert_eq!(
                GrassView {
                    lod_distance: original.lod_distance,
                    ..view
                },
                original
            );
        }
    }

    /// Trails (#254): every species stands up again within render-engine's limit, the short
    /// forest-floor grass first and the dry stalks last, each laid blade lighter; every rung's
    /// trample window reaches past its near field in texels the player's body spans twice.
    #[test]
    fn trails_recover_by_species_and_fit_every_rung() {
        let [plains, short, dry, bank, lawn] = field_species();
        for species in [plains, short, dry, bank, lawn] {
            assert!(species.recovery > 0.0);
            assert!(species.recovery <= render_engine::grass::MAX_TRAMPLE_RECOVERY);
            assert!(species.trail_tint.min_element() >= 0.9);
            assert!(species.trail_tint.max_element() > 1.0, "a visible trail");
        }
        assert!(short.recovery < plains.recovery);
        assert!(plains.recovery < bank.recovery);
        assert!(bank.recovery < dry.recovery);
        for quality in [Quality::Low, Quality::Medium, Quality::High] {
            let view = field_view(quality);
            assert!(view.trample_extent > view.near * 2.0, "{quality:?}");
            let texel = view.trample_extent / view.trample_texels as f32;
            assert!(texel * 2.0 <= 0.7, "{quality:?}: {texel} m texels");
        }
    }

    fn quad() -> MeshData {
        MeshData {
            positions: [[-0.5, 0.0, 0.0], [0.5, 0.0, 0.0], [0.0, 0.5, 0.0]]
                .map(glam::Vec3::from_array)
                .to_vec(),
            normals: vec![glam::Vec3::Y; 3],
            uvs: vec![glam::Vec2::ZERO; 3],
            colors: vec![Vec4::ONE; 3],
            indices: vec![0, 1, 2],
            ..MeshData::default()
        }
    }

    fn kit() -> Kit {
        Kit {
            meshes: vec![[quad(), quad()]; Species::ALL.len()],
            atlas: TextureData {
                width: 1,
                height: 1,
                format: wgpu::TextureFormat::Rgba8UnormSrgb,
                levels: vec![vec![255; 4]],
                sampler: Default::default(),
            },
        }
    }

    #[test]
    fn cards_keep_authored_normals_without_duplicate_triangles() {
        let mut world = World::mirrored();
        let kit = kit();
        let _layer = MeadowLayer::new(&mut world, &kit, Quality::High);
        let frame = world.mirror_changes(&[]);
        let commands: Vec<serde_json::Value> = serde_json::from_str(&frame.commands).unwrap();
        let meshes = commands
            .iter()
            .filter(|c| c["op"] == "mesh")
            .collect::<Vec<_>>();
        assert_eq!(meshes.len(), kit.meshes.len() * 2);
        for mesh in meshes {
            assert_eq!(mesh["indices"][1], 3, "one triangle at each level");
        }
        let materials = commands
            .iter()
            .filter(|c| c["op"] == "material")
            .collect::<Vec<_>>();
        assert_eq!(materials.len(), TINTS.len());
        for material in materials {
            assert_eq!(material["lit"]["doubleSided"], true);
            assert_eq!(material["lit"]["backFaceNormals"], "keep");
        }
    }

    fn chunk() -> MeadowChunk {
        MeadowChunk::new((0..40).map(|i| Patch {
            position: [(i % 8) as f32 * 4.0 + 0.5, 0.0, (i / 8) as f32 * 4.0 + 0.5],
            yaw: 0.0,
            scale: 1.0,
            slope: [0.0, 0.0],
            rank: i as f32 / 40.0,
            species: Species::ALL[i % 3],
            tint: (i % 2) as u8,
        }))
    }

    /// Bare ground keeps its colour; under full plains grass it takes the
    /// grass's ground colour (lifted a little by the pale sand's value) and
    /// the shade at the blades' feet; at half cover most of the hue already
    /// (#163). The wetness alpha stays.
    #[test]
    fn the_ground_under_grass_takes_its_colour() {
        let sand = Vec4::new(0.6, 0.55, 0.4, 0.3);
        let mut colors = [sand; 3];
        tint_ground(
            &mut colors,
            &[[0; SPECIES], [255, 0, 0, 0, 0], [128, 0, 0, 0, 0]],
            &[],
        );
        assert_eq!(colors[0], sand);
        let ground = field_species()[0].ground_color();
        let full =
            sand.truncate().lerp(ground * GROUND_VALUE[1], GROUND_TINT) * (1.0 - GROUND_SHADE);
        assert!((colors[1].truncate() - full).length() < 1e-6);
        // Half cover: well on the way to the grass's hue, and darker than sand.
        let hue = |c: Vec3| c / c.element_sum();
        let towards = (hue(colors[2].truncate()) - hue(sand.truncate())).length()
            / (hue(ground) - hue(sand.truncate())).length();
        assert!(towards > 0.3 && towards < 0.9, "{towards}");
        assert!(luminance(colors[2].truncate()) < luminance(sand.truncate()));
        assert_eq!(colors[1].w, 0.3);
        // Dark humus under grass stays darker than sand under the same grass.
        let mut humus = [Vec4::new(0.045, 0.034, 0.024, 1.0)];
        tint_ground(&mut humus, &[[255, 0, 0, 0, 0]], &[]);
        assert!(luminance(humus[0].truncate()) < luminance(colors[1].truncate()));
    }

    /// Leaf litter lies on a wood's ground, and its colour leaves its texture's hue alone: the
    /// textured ground draws the vertex colour over the texture's mean, which was teal under
    /// every log and litter piece while the biome's own green showed through.
    #[test]
    fn litter_keeps_the_hue_of_its_leaves() {
        // greyhaven-terrain's `meanColor` of its grass and forest layers.
        let means = [
            Vec3::new(0.2948, 0.2512, 0.1226),
            Vec3::new(0.2971, 0.1785, 0.0588),
        ];
        for litter in [90u8, 180, 255] {
            // The meadow's vertex colour, cleared of grass for a log.
            let mut color = [Vec4::new(0.17, 0.33, 0.11, 1.0)];
            tint_ground(&mut color, &[[0; SPECIES]], &[litter]);
            let [r, g, b] = worldgen_forest::litter(color[0].truncate().to_array(), litter);
            let tint = Vec3::new(r, g, b) / means[0].lerp(means[1], f32::from(litter) / 255.0);
            assert!(tint.z < tint.y, "{litter}: bluer than green, {tint}");
            assert!(tint.z < 1.5 * tint.x, "{litter}: teal, {tint}");
        }
    }

    /// The grass field as the page tints the ground under it (#156,
    /// `apps/web-three/src/render/grassField.ts`), in three-lighting's names:
    /// the species, their ground colours and the ground tint of a sand
    /// vertex under a few covers, to six decimals.
    fn field_fixture() -> serde_json::Value {
        let round = |v: f32| (f64::from(v) * 1e6).round() / 1e6;
        let rgb = |c: Vec3| c.to_array().map(round);
        let species: Vec<_> = field_species()
            .iter()
            .map(|s| {
                serde_json::json!({
                    "density": round(s.density),
                    "height": s.height.map(round),
                    "width": round(s.width),
                    "curvature": round(s.curvature),
                    "lean": round(s.lean),
                    "clumpSize": round(s.clump_size),
                    "clumping": round(s.clumping),
                    "coverClumping": round(s.cover_clumping),
                    "rootColor": rgb(s.root_color),
                    "tipColor": rgb(s.tip_color),
                    "dryColor": rgb(s.dry_color),
                    "dryness": round(s.dryness),
                    "variation": round(s.variation),
                    "perceptualRoughness": round(s.perceptual_roughness),
                    "translucency": round(s.translucency),
                    "rootOcclusion": round(s.root_occlusion),
                    "stiffness": round(s.stiffness),
                    "edgeNoise": round(s.edge_noise),
                    "broadBlades": round(s.broad_blades),
                    // How trampled blades rise and tint (render-engine#590).
                    "recovery": round(s.recovery),
                    "trailTint": rgb(s.trail_tint),
                })
            })
            .collect();
        let sand = Vec4::new(0.6, 0.55, 0.4, 1.0);
        // The last two lie under leaf litter: cleared of grass, and half cleared.
        let litter = [0, 0, 0, 0, 0, 0, 0, 255, 180];
        let covers: [Cover; 9] = [
            [0; SPECIES],
            [255, 0, 0, 0, 0],
            [0, 128, 64, 0, 0],
            [40, 0, 0, 200, 0],
            [255, 255, 255, 255, 0],
            // A lawn, and its edge into the meadow (#255).
            [0, 0, 0, 0, 255],
            [120, 0, 10, 0, 128],
            [0; SPECIES],
            [60, 0, 0, 30, 0],
        ];
        let mut tinted = [sand; 9];
        tint_ground(&mut tinted, &covers, &litter);
        serde_json::json!({
            "species": species,
            "groundColors": field_species().map(|s| rgb(s.ground_color())),
            "groundTint": round(GROUND_TINT),
            "groundShade": round(GROUND_SHADE),
            "groundValue": GROUND_VALUE.map(round),
            "tint": {
                "color": sand.to_array().map(round),
                "covers": covers,
                "litter": litter,
                "tinted": tinted.map(|c| c.to_array().map(round)),
            },
        })
    }

    /// The committed fixture the page's ground tint is checked against
    /// (`apps/web-three/tests/grassField.test.ts`) holds these values;
    /// `WORLDGEN_WRITE_FIXTURES=1` rewrites it.
    #[test]
    fn the_field_fixture_holds_the_species_and_the_tint() {
        let path = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../worldgen-meadow/fixtures/grass-field.json"
        );
        let expected = field_fixture();
        if std::env::var_os("WORLDGEN_WRITE_FIXTURES").is_some() {
            let text = serde_json::to_string_pretty(&expected).expect("json");
            std::fs::write(path, text + "\n").expect("write the fixture");
        }
        let committed: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(path).expect("the fixture"))
                .expect("json");
        assert_eq!(
            committed, expected,
            "the field changed: WORLDGEN_WRITE_FIXTURES=1 rewrites {path}"
        );
    }

    /// A field's tile roots blades on the chunk's own triangles `[a, c, b]`,
    /// `[b, c, d]`, twisted cells included.
    #[test]
    fn a_field_tile_lies_on_the_chunks_triangles() {
        let field = GrassField {
            origin: [-1.0, 2.0],
            size: 2.0,
            samples: 3,
            // Rows along +Z; the first cell twists.
            heights: vec![0.0, 0.0, 0.5, 0.0, 1.0, 0.5, 0.2, 0.3, 0.4],
            coverage: vec![[255, 0, 0, 0, 0]; 9],
        };
        let tile = field_tile(&field);
        // Without lawn the tile carries only the first coverage set (render-engine#591); with
        // it, the lawn is the second set's first species.
        assert_eq!(tile.coverage, vec![[255, 0, 0, 0]; 9]);
        assert!(tile.coverage_1.is_empty());
        let mut lawn = field.clone();
        lawn.coverage[4] = [20, 0, 0, 0, 200];
        let lawn = field_tile(&lawn);
        assert_eq!(lawn.coverage[4], [20, 0, 0, 0]);
        assert_eq!(lawn.coverage_1.len(), 9);
        assert_eq!(lawn.coverage_1[4], [200, 0, 0, 0]);
        assert_eq!(lawn.coverage_1[0], [0; 4]);
        assert_eq!(
            (tile.samples, tile.size, tile.split),
            (3, 2.0, TileSplit::AntiDiagonal)
        );
        // Cell (0, 0): a = 0, b = 0, c = 0, d = 1. Below the b–c diagonal the
        // ground is flat at 0; above it, it rises towards d.
        let at = |u: f32, v: f32| tile.height_at(glam::Vec2::new(-1.0 + u, 2.0 + v));
        assert!(at(0.4, 0.5).abs() < 1e-6);
        assert!((at(0.8, 0.7) - 0.5).abs() < 1e-6);
        assert_eq!(field_species().len(), FieldSpecies::ALL.len());
    }

    /// Prefixes follow the eye; an unchanged eye edits nothing; clearing
    /// removes every instance.
    #[test]
    fn instances_follow_the_eye() {
        let Ok(gpu) = Headless::new() else {
            eprintln!("no GPU adapter: skipped");
            return;
        };
        let mut world = World::new(gpu.renderer());
        let layer = MeadowLayer::new(&mut world, &kit(), Quality::High);
        let chunk = chunk();
        assert_eq!(chunk.tiles.len(), 2 * 2);
        let mut shown = ShownMeadow::default();
        let near = shown.update(&mut world, &layer, &chunk, [TILE, 1.0, TILE]);
        assert_eq!(near.patches, 40);
        assert_eq!(near.edits, 40);
        assert_eq!(
            shown.update(&mut world, &layer, &chunk, [TILE, 1.0, TILE]),
            MeadowWork {
                patches: 40,
                edits: 0
            }
        );
        // Far away: fewer patches, on the lod1 meshes.
        let far = shown.update(&mut world, &layer, &chunk, [TILE, 1.0, TILE + 50.0]);
        assert!(far.patches < 40 && far.patches > 0, "{far:?}");
        assert_eq!(shown.instances(), far.patches as usize);
        let gone = shown.update(&mut world, &layer, &chunk, [TILE, 1.0, 500.0]);
        assert_eq!(gone.patches, 0);
        assert_eq!(
            shown
                .update(&mut world, &layer, &chunk, [TILE, 1.0, TILE])
                .patches,
            40
        );
        assert_eq!(shown.clear(&mut world), 40);
        assert_eq!(shown.instances(), 0);
        layer.remove(&mut world);
    }
}
