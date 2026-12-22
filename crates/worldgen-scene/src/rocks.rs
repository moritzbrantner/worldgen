//! The rocks drawn through render-engine: the native viewer's and the browser's WebGPU lane's
//! shared rock layer. [`RockKit::load`] reads the rock kits through render-engine's kit reader
//! (every piece of `worldgen_rocks::PIECES` its kit ships, each level the glTF scene its LOD
//! chain names, the crag kit's baked object-space levels among them, with the kits' materials
//! as they state them); [`RockLayer`] uploads it once, and [`ShownRocks`] keeps a shown chunk's
//! rocks as retained instances at their levels of detail.
//!
//! The kits' baked colour, normal, roughness and occlusion maps carry the sculpt; the layer adds
//! the `surface-detail` set's `stone-rough` normals up close, at a constant size in metres over
//! the pieces' even texel density ([`metres_per_uv`]), and moss on the tops of the limestone and
//! crag rock ([`KitName::mossy`]), as the primitives' rock material had (#127).

use std::collections::BTreeMap;

use glam::Vec3;
use render_engine::{
    material::{DetailNormal, Moss, StandardMaterial, TextureData},
    mesh::MeshData,
    world::{
        Appearance, Instance, InstanceId, MaterialId, MeshId, ShadowCasting, TextureId, World,
    },
};
use render_engine_kits::{
    Files, Kit,
    scene::{KitMaterial, TextureRef},
    texture::Encoding,
};
use worldgen_forest::{LevelState, levels_at};

use worldgen_rocks::{KitName, PIECES, Rock};

use crate::kits::{Kits, rock_levels};

/// The largest texture edge the rocks upload: the crag outcrops' 4096 px atlas is drawn from
/// its 2048 px level. A bridge until render-engine's kit reader takes a texture budget
/// (render-engine#553): the maps are decoded by the reader and their finer mips dropped
/// here.
pub const MAX_EDGE: u32 = 2048;

/// One material of a kit: the glTF material as render-engine's kit reader states it (factors,
/// alpha, sides, normal map space, UV channels), its maps by index into [`RockKit::textures`].
#[derive(Debug, Clone)]
pub struct RockMaterial {
    pub kit: KitName,
    /// The glTF material's name.
    pub name: String,
    /// The material without its maps.
    pub material: StandardMaterial,
    pub base_color_texture: Option<usize>,
    pub metallic_roughness_texture: Option<usize>,
    pub normal_texture: Option<usize>,
    pub occlusion_texture: Option<usize>,
}

impl RockMaterial {
    fn same(&self, other: &Self) -> bool {
        self.kit == other.kit
            && self.name == other.name
            && self.base_color_texture == other.base_color_texture
            && self.metallic_roughness_texture == other.metallic_roughness_texture
            && self.normal_texture == other.normal_texture
            && self.occlusion_texture == other.occlusion_texture
    }
}

/// One primitive of a piece level, in the piece's frame.
#[derive(Debug)]
pub struct KitPart {
    pub mesh: MeshData,
    pub material: usize,
}

/// One kit piece as read: its levels, finest first, the distances where each coarser one takes
/// over for an unscaled piece (the descriptor's `referenceMaxDistance`s) and, for scatter (the
/// pebbles), the distance beyond which it is not drawn at all.
#[derive(Debug, Default)]
pub struct KitPiece {
    pub levels: Vec<Vec<KitPart>>,
    pub switch: Vec<f32>,
    pub max_distance: Option<f32>,
}

/// The kits as read: the pieces of [`PIECES`] they ship, by index.
#[derive(Debug, Default)]
pub struct RockKit {
    pub pieces: BTreeMap<usize, KitPiece>,
    pub materials: Vec<RockMaterial>,
    pub textures: Vec<TextureData>,
}

/// `data` without its mip levels wider or taller than `edge`: the first level that fits is its
/// new base.
fn cap(mut data: TextureData, edge: u32) -> TextureData {
    while (data.width > edge || data.height > edge) && data.levels.len() > 1 {
        data.levels.remove(0);
        data.width = (data.width / 2).max(1);
        data.height = (data.height / 2).max(1);
    }
    data
}

impl RockKit {
    /// Every piece of `kits`' rock releases, and the pieces or kits that could not be read,
    /// with why: those rocks are not drawn (#194), and the consumer reports them as errors.
    /// Their KTX2 maps are transcoded to `encoding`.
    pub fn load(kits: &Kits, encoding: Encoding) -> (Self, Vec<String>) {
        let mut loader = RockLoader {
            encoding,
            ..RockLoader::default()
        };
        let mut failed = Vec::new();
        for name in KitName::ALL {
            let Some(kit) = kits.get(name.release()) else {
                failed.push(format!("{}: not fetched", name.release()));
                continue;
            };
            for (index, piece) in PIECES.iter().enumerate().filter(|(_, p)| p.kit == name) {
                match loader.piece(kit, name, piece.key) {
                    Ok(Some(loaded)) => {
                        loader.kit.pieces.insert(index, loaded);
                    }
                    Ok(None) => failed.push(format!("{}: not in {}", piece.key, name.release())),
                    Err(error) => failed.push(format!("{}: {error}", piece.key)),
                }
            }
        }
        (loader.kit, failed)
    }
}

/// Shares textures and materials across pieces: a kit's pieces share its atlas.
#[derive(Default)]
struct RockLoader {
    kit: RockKit,
    encoding: Encoding,
    texture_paths: BTreeMap<(KitName, String, bool), usize>,
}

impl RockLoader {
    /// One piece's levels, switch distances and maximum distance.
    fn piece<F: Files>(
        &mut self,
        kit: &Kit<F>,
        name: KitName,
        key: &str,
    ) -> Result<Option<KitPiece>, String> {
        let Some(declared) = rock_levels(kit, name, key) else {
            return Ok(None);
        };
        let mut levels = Vec::with_capacity(declared.variants.len());
        for variant in &declared.variants {
            let scene = kit.scene(key, variant).map_err(|e| e.to_string())?;
            let mut parts = Vec::with_capacity(scene.parts.len());
            for part in scene.parts {
                let material = self.material(kit, name, &part.material)?;
                parts.push(KitPart {
                    mesh: part.mesh,
                    material,
                });
            }
            if parts.is_empty() {
                return Err(format!("{variant} has no triangles"));
            }
            levels.push(parts);
        }
        Ok(Some(KitPiece {
            levels,
            switch: declared.switch,
            max_distance: declared.max_distance,
        }))
    }

    fn texture<F: Files>(
        &mut self,
        kit: &Kit<F>,
        name: KitName,
        t: &Option<TextureRef>,
    ) -> Result<Option<usize>, String> {
        let Some(t) = t else {
            return Ok(None);
        };
        let key = (name, t.path.clone(), t.srgb);
        if let Some(&index) = self.texture_paths.get(&key) {
            return Ok(Some(index));
        }
        let data = kit
            .texture_data(t, self.encoding)
            .map_err(|e| e.to_string())?;
        self.kit.textures.push(cap(data, MAX_EDGE));
        let index = self.kit.textures.len() - 1;
        self.texture_paths.insert(key, index);
        Ok(Some(index))
    }

    fn material<F: Files>(
        &mut self,
        kit: &Kit<F>,
        name: KitName,
        m: &KitMaterial,
    ) -> Result<usize, String> {
        let loaded = RockMaterial {
            kit: name,
            name: m.name.clone(),
            material: m.material,
            base_color_texture: self.texture(kit, name, &m.base_color_texture)?,
            metallic_roughness_texture: self.texture(kit, name, &m.metallic_roughness_texture)?,
            normal_texture: self.texture(kit, name, &m.normal_map_texture)?,
            occlusion_texture: self.texture(kit, name, &m.occlusion_texture)?,
        };
        if let Some(existing) = self.kit.materials.iter().position(|m| m.same(&loaded)) {
            return Ok(existing);
        }
        self.kit.materials.push(loaded);
        Ok(self.kit.materials.len() - 1)
    }
}

/// asset-tooling's `stone-rough` detail map, already in the world: its texture, the metres one
/// repeat covers, its strength and fade (`surface-detail`'s descriptor).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Detail {
    pub texture: TextureId,
    pub tile_metres: f32,
    pub strength: f32,
    pub fade: [f32; 2],
}

/// How many metres one UV unit covers on `parts`' surface: the square root of their surface
/// area over their UV area. A kit bakes its pieces at an even texel density, so a detail map
/// tiles at a constant size in metres with `uv_scale = metres_per_uv / tile_metres`.
pub fn metres_per_uv<'a>(parts: impl IntoIterator<Item = &'a MeshData>) -> Option<f32> {
    let (mut area, mut uv_area) = (0.0f64, 0.0f64);
    for mesh in parts {
        if mesh.uvs.len() != mesh.positions.len() {
            continue;
        }
        for tri in mesh.indices.as_chunks::<3>().0 {
            let [a, b, c] = [0, 1, 2].map(|k| tri[k] as usize);
            let p = |i: usize| mesh.positions[i];
            let t = |i: usize| mesh.uvs[i];
            area += f64::from((p(b) - p(a)).cross(p(c) - p(a)).length() * 0.5);
            let (u, v) = (t(b) - t(a), t(c) - t(a));
            uv_area += f64::from((u.x * v.y - u.y * v.x).abs() * 0.5);
        }
    }
    (uv_area > 1e-9).then(|| (area / uv_area).sqrt() as f32)
}

/// A kit material in the world with the rocks' treatment: the kit's material and maps, the
/// stone detail at its UV scale (`metres_per_uv`), and moss on the tops of the kits that take it
/// (as the primitives' rock material: `Moss::FOREST` facing up).
pub fn rock_material(
    material: &RockMaterial,
    textures: &[TextureId],
    detail: Option<Detail>,
    metres_per_uv: Option<f32>,
) -> StandardMaterial {
    let texture = |index: Option<usize>| index.and_then(|i| textures.get(i).copied());
    let detail_normal = detail.zip(metres_per_uv).map(|(d, metres)| DetailNormal {
        texture: d.texture,
        uv_scale: metres / d.tile_metres.max(1e-3),
        strength: d.strength,
        fade_start: d.fade[0],
        fade_end: d.fade[1],
    });
    StandardMaterial {
        base_color_texture: texture(material.base_color_texture),
        metallic_roughness_texture: texture(material.metallic_roughness_texture),
        normal_map_texture: texture(material.normal_texture),
        occlusion_texture: texture(material.occlusion_texture),
        detail_normal,
        moss: material.kit.mossy().then_some(Moss {
            amount: 0.4,
            facing: 0.84,
            softness: 0.12,
            ..Moss::FOREST
        }),
        ..material.material
    }
}

pub use crate::transition::FAR_SHADOW_CASCADE;

#[derive(Clone, Copy, Debug)]
struct LayerPart {
    mesh: MeshId,
    material: usize,
    shadow: ShadowCasting,
}

struct LayerMaterial {
    id: MaterialId,
    source: RockMaterial,
    metres_per_uv: Option<f32>,
}

struct LayerPiece {
    levels: Vec<Vec<LayerPart>>,
    switch: Vec<f32>,
    max_distance: Option<f32>,
}

/// The kits in a [`World`]: every piece's levels as meshes, one material per kit material,
/// uploaded once.
pub struct RockLayer {
    pieces: BTreeMap<usize, LayerPiece>,
    materials: Vec<LayerMaterial>,
    textures: Vec<TextureId>,
    lod_scale: f32,
}

impl RockLayer {
    pub fn new(world: &mut World, kit: &RockKit, detail: Option<Detail>, lod_scale: f32) -> Self {
        let textures: Vec<TextureId> = kit.textures.iter().map(|t| world.add_texture(t)).collect();
        let materials: Vec<LayerMaterial> = kit
            .materials
            .iter()
            .enumerate()
            .map(|(index, source)| {
                // The pieces' finest levels on it, whose density the bake follows.
                let metres = metres_per_uv(
                    kit.pieces
                        .values()
                        .filter_map(|p| p.levels.first())
                        .flatten()
                        .filter(|part| part.material == index)
                        .map(|part| &part.mesh),
                );
                LayerMaterial {
                    id: world.add_material(&rock_material(source, &textures, detail, metres)),
                    source: source.clone(),
                    metres_per_uv: metres,
                }
            })
            .collect();
        let mut pieces = BTreeMap::new();
        for (&index, source) in &kit.pieces {
            let solid = PIECES[index].kind.solid();
            let mut levels: Vec<Vec<LayerPart>> = source
                .levels
                .iter()
                .map(|parts| {
                    parts
                        .iter()
                        .filter(|part| part.material < materials.len())
                        .map(|part| LayerPart {
                            mesh: world.add_mesh(&part.mesh),
                            material: part.material,
                            shadow: ShadowCasting::ALL,
                        })
                        .collect()
                })
                .collect();
            levels.retain(|parts: &Vec<LayerPart>| !parts.is_empty());
            if levels.is_empty() {
                continue;
            }
            // Water reflections draw a level coarser (#294); the far cascades take the last
            // level of a solid rock, and no debris.
            for level in 0..levels.len() {
                for i in 0..levels[level].len() {
                    let part = levels[level][i];
                    levels[level][i].shadow = crate::transition::link_part(
                        world,
                        part.mesh,
                        &levels,
                        level,
                        solid,
                        |parts| {
                            parts
                                .iter()
                                .find(|p| p.material == part.material)
                                .map(|p| p.mesh)
                        },
                    );
                }
            }
            pieces.insert(
                index,
                LayerPiece {
                    levels,
                    switch: source.switch.clone(),
                    max_distance: source.max_distance,
                },
            );
        }
        Self {
            pieces,
            materials,
            textures,
            lod_scale,
        }
    }

    /// Whether the layer draws `rock` (its kit was read).
    pub fn draws(&self, rock: &Rock) -> bool {
        self.pieces.contains_key(&rock.piece)
    }

    /// The pieces uploaded.
    pub fn pieces(&self) -> usize {
        self.pieces.len()
    }

    /// Switches levels at the kits' distances times `lod_scale` from the next update on.
    pub fn set_lod_scale(&mut self, lod_scale: f32) {
        self.lod_scale = lod_scale;
    }

    /// Draws with `detail`'s stone normals (they may arrive after the kits). Materials change in
    /// place, so shown rocks take them too.
    pub fn set_detail(&mut self, world: &mut World, detail: Option<Detail>) {
        for m in &self.materials {
            world.set_material(
                m.id,
                &rock_material(&m.source, &self.textures, detail, m.metres_per_uv),
            );
        }
    }

    /// The level `rock` is drawn at from `eye`, `None` where it is not drawn (beyond a scatter
    /// piece's maximum distance) or not read.
    fn state(&self, rock: &Rock, eye: Vec3) -> Option<(LevelState, usize)> {
        let piece = self.pieces.get(&rock.piece)?;
        let distance = (rock.origin - eye).length();
        let scale = (rock.scale * self.lod_scale).max(1e-3);
        if let Some(end) = piece.max_distance {
            if distance >= end {
                return None;
            }
            // Debris dissolves to an empty level at its world-space visibility limit.
            // Reserve the entire final band for disappearance, even when scaling
            // would put a mesh switch inside it. The next index is intentionally empty.
            let start = end * (1.0 - worldgen_forest::FADE_BAND);
            let last = piece
                .switch
                .partition_point(|&s| s * scale <= start)
                .min(piece.levels.len() - 1);
            let cutoff = levels_at(&[end], 2, distance);
            if cutoff.level != 0 {
                return None;
            }
            if cutoff.step > 0 {
                return Some((
                    LevelState {
                        level: last as u8,
                        step: cutoff.step,
                    },
                    last,
                ));
            }
            return Some((
                levels_at(&piece.switch[..last], last + 1, distance / scale),
                last,
            ));
        }
        Some((
            levels_at(&piece.switch, piece.levels.len(), distance / scale),
            piece.levels.len() - 1,
        ))
    }

    /// `rock`'s instances at `level`.
    pub fn instances(&self, rock: &Rock, level: usize) -> Vec<Instance> {
        let Some(parts) = self
            .pieces
            .get(&rock.piece)
            .and_then(|p| p.levels.get(level))
        else {
            return Vec::new();
        };
        parts
            .iter()
            .map(|part| Instance {
                mesh: part.mesh,
                material: self.materials[part.material].id,
                world_from_local: rock.world_from_local,
                previous_world_from_local: None,
                skin: None,
                shadow: part.shadow,
                appearance: Appearance::default(),
            })
            .collect()
    }

    /// Removes the kits' meshes from `world` (materials and textures stay, as render-engine
    /// keeps them).
    pub fn remove(self, world: &mut World) {
        for piece in self.pieces.into_values() {
            for part in piece.levels.into_iter().flatten() {
                world.remove_mesh(part.mesh);
            }
        }
    }
}

/// What [`ShownRocks::update`] changed.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct RockWork {
    /// Retained instances added, updated or removed.
    pub edits: u32,
    /// Rocks whose level changed.
    pub changed: u32,
}

impl std::ops::AddAssign for RockWork {
    fn add_assign(&mut self, other: Self) {
        self.edits += other.edits;
        self.changed += other.changed;
    }
}

/// A shown chunk's rocks as retained instances at their levels of detail: each update edits
/// only the rocks whose level changed; an unchanged view edits nothing.
#[derive(Debug, Default)]
pub struct ShownRocks {
    view: crate::transition::LodView,
    shown: Vec<(Option<LevelState>, Vec<InstanceId>)>,
}

impl ShownRocks {
    /// Shows `rocks` (those the layer draws, the same ones every frame) at their levels from
    /// `eye`.
    pub fn update(
        &mut self,
        world: &mut World,
        layer: &RockLayer,
        rocks: &[Rock],
        eye: Vec3,
    ) -> RockWork {
        let mut work = RockWork::default();
        if self.shown.len() != rocks.len() {
            work.edits += self.clear(world);
            self.shown = vec![(None, Vec::new()); rocks.len()];
        }
        if !self.view.changed(eye, layer.lod_scale) {
            return work;
        }
        for (rock, (shown, handles)) in rocks.iter().zip(&mut self.shown) {
            let state = layer.state(rock, eye);
            let level = state.map(|(level, _)| level);
            if level == *shown && (level.is_none() || !handles.is_empty()) {
                continue;
            }
            work.changed += 1;
            work.edits += crate::transition::show(world, handles, level, |index| {
                if state.is_some_and(|(_, last)| index > last) {
                    Vec::new()
                } else {
                    layer.instances(rock, index)
                }
            });
            *shown = level;
        }
        work
    }

    /// Removes every instance; returns the edits.
    pub fn clear(&mut self, world: &mut World) -> u32 {
        self.view.clear();
        let mut edits = 0;
        for (_, handles) in self.shown.drain(..) {
            for handle in handles {
                world.remove_instance(handle);
                edits += 1;
            }
        }
        edits
    }

    /// How many instances are shown.
    pub fn instances(&self) -> usize {
        self.shown.iter().map(|(_, handles)| handles.len()).sum()
    }

    /// The level each rock is shown at (`None`: not drawn).
    pub fn levels(&self) -> impl Iterator<Item = Option<usize>> + '_ {
        self.shown
            .iter()
            .map(|(state, _)| state.map(|s| usize::from(s.level)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use glam::{Mat4, Vec2};
    use render_engine::{headless::Headless, mesh::Shape};
    use std::collections::HashMap;

    use crate::supplied_maps::{SuppliedMaps, header};

    /// A rock's maps come from the kit reader in the scene's encoding, once each: the workers
    /// transcoded them.
    #[test]
    fn rock_maps_are_taken_as_the_page_supplies_them() {
        let kit = Kit::open(SuppliedMaps::new(HashMap::from([
            ("manifest.json".to_owned(), br#"{"assets":[]}"#.to_vec()),
            ("rock.ktx2".to_owned(), header(4096)),
        ])))
        .unwrap();
        for encoding in Encoding::ALL {
            let mut loader = RockLoader {
                encoding,
                ..RockLoader::default()
            };
            let map = Some(TextureRef {
                path: "rock.ktx2".into(),
                srgb: true,
                sampler: Default::default(),
            });
            for _ in 0..2 {
                let index = loader.texture(&kit, KitName::ALL[0], &map).unwrap();
                assert_eq!(index, Some(0));
            }
            let loaded = &loader.kit.textures[0];
            assert_eq!(loaded.format, encoding.format(true));
            // Capped as before: its finer levels dropped.
            assert_eq!(loaded.width, MAX_EDGE);
            let taken = kit.files().taken.take();
            assert_eq!(taken, [("rock.ktx2".to_owned(), encoding)]);
        }
    }

    fn kit() -> RockKit {
        let mut fine = MeshData::shape(Shape::Sphere {
            radius: 1.0,
            sectors: 8,
            stacks: 6,
        });
        fine.uvs = fine
            .positions
            .iter()
            .map(|p| Vec2::new(p.x, p.z) * 0.25)
            .collect();
        let coarse = MeshData::shape(Shape::Sphere {
            radius: 1.0,
            sectors: 4,
            stacks: 3,
        });
        RockKit {
            pieces: BTreeMap::from([(
                3,
                KitPiece {
                    levels: vec![
                        vec![KitPart {
                            mesh: fine,
                            material: 0,
                        }],
                        vec![KitPart {
                            mesh: coarse,
                            material: 0,
                        }],
                    ],
                    switch: vec![60.0],
                    max_distance: None,
                },
            )]),
            materials: vec![RockMaterial {
                kit: KitName::Limestone,
                name: "limestone".into(),
                material: StandardMaterial {
                    metallic: 0.0,
                    double_sided: true,
                    ..StandardMaterial::default()
                },
                base_color_texture: None,
                metallic_roughness_texture: None,
                normal_texture: None,
                occlusion_texture: None,
            }],
            textures: Vec::new(),
        }
    }

    #[test]
    fn levels_follow_the_scaled_distance() {
        assert_eq!(levels_at(&[60.0, 180.0], 3, 10.0).level, 0);
        assert_eq!(levels_at(&[60.0, 180.0], 3, 61.0).level, 1);
        assert_eq!(levels_at(&[60.0, 180.0], 3, 500.0).level, 2);
        assert_eq!(levels_at(&[60.0, 180.0], 2, 500.0).level, 1);
        // A quad 2 m wide on a quarter of the UV square: 4 m per UV unit.
        let quad = MeshData {
            positions: vec![
                Vec3::ZERO,
                Vec3::new(2.0, 0.0, 0.0),
                Vec3::new(2.0, 0.0, 2.0),
                Vec3::new(0.0, 0.0, 2.0),
            ],
            uvs: vec![
                Vec2::ZERO,
                Vec2::new(0.5, 0.0),
                Vec2::new(0.5, 0.5),
                Vec2::new(0.0, 0.5),
            ],
            indices: vec![0, 1, 2, 0, 2, 3],
            ..MeshData::default()
        };
        assert!((metres_per_uv([&quad]).unwrap() - 4.0).abs() < 1e-4);
        let m = rock_material(&kit().materials[0], &[], None, Some(4.0));
        assert!(m.moss.is_some() && m.detail_normal.is_none() && m.double_sided);
    }

    #[test]
    fn shown_rocks_switch_levels_and_edit_only_what_changed() {
        let Ok(headless) = Headless::new().inspect_err(|e| eprintln!("skipped: {e:?}")) else {
            return;
        };
        let mut world = World::new(headless.renderer());
        let mut layer = RockLayer::new(&mut world, &kit(), None, 1.0);
        let levels = &layer.pieces[&3].levels;
        assert_eq!(levels[0][0].shadow.proxies[0], None);
        assert_eq!(levels[0][0].shadow.proxies[1], Some(levels[1][0].mesh));
        assert_eq!(levels[1][0].shadow.proxies, [None; 4]);
        let rock = |at: Vec3, scale: f32| Rock {
            piece: 3,
            world_from_local: Mat4::from_scale_rotation_translation(
                Vec3::splat(scale),
                Default::default(),
                at,
            ),
            origin: at,
            scale,
        };
        let rocks = [rock(Vec3::ZERO, 1.0), rock(Vec3::new(50.0, 0.0, 0.0), 2.0)];
        assert!(rocks.iter().all(|r| layer.draws(r)));
        assert!(!layer.draws(&Rock {
            piece: 4,
            ..rocks[0]
        }));
        let mut shown = ShownRocks::default();
        let work = shown.update(&mut world, &layer, &rocks, Vec3::ZERO);
        assert_eq!((work.changed, shown.instances()), (2, 2));
        assert_eq!(
            shown.update(&mut world, &layer, &rocks, Vec3::ZERO),
            RockWork::default()
        );
        // Halfway through the 8% handover, the two meshes must partition screen coverage.
        let mid = Vec3::X * 57.6;
        shown.update(&mut world, &layer, &rocks, mid);
        assert_eq!(shown.instances(), 3);
        let fades = || {
            shown.shown[0]
                .1
                .iter()
                .map(|&id| world.instance(id).appearance.fade)
                .collect::<Vec<_>>()
        };
        assert_eq!(fades(), [0.5, -0.5]);
        assert_eq!(
            shown.update(&mut world, &layer, &rocks, mid),
            RockWork::default()
        );
        layer.set_lod_scale(2.);
        assert_eq!(shown.update(&mut world, &layer, &rocks, mid).changed, 1);
        assert_eq!(shown.instances(), 2);
        layer.set_lod_scale(1.);
        assert_eq!(shown.update(&mut world, &layer, &rocks, mid).changed, 1);
        assert_eq!(shown.instances(), 3);
        // At 70 m the near rock takes its coarser level; the far one, twice as large, is 20 m
        // from the eye and keeps its finest.
        let eye = Vec3::new(70.0, 0.0, 0.0);
        let work = shown.update(&mut world, &layer, &rocks, eye);
        assert_eq!(work.changed, 1);
        assert_eq!(shown.levels().collect::<Vec<_>>(), vec![Some(1), Some(0)]);
        assert_eq!(shown.clear(&mut world), 2);
        // The visibility limit wins over a simultaneous switch. Debris dissolves
        // to empty rather than popping to another mesh just as it leaves.
        layer.pieces.get_mut(&3).unwrap().max_distance = Some(60.);
        shown.update(&mut world, &layer, &rocks[..1], mid);
        assert_eq!(shown.instances(), 1);
        assert_eq!(world.instance(shown.shown[0].1[0]).appearance.fade, 0.5);
        shown.update(&mut world, &layer, &rocks[..1], Vec3::X * 60.);
        assert_eq!(shown.instances(), 0);
        shown.update(&mut world, &layer, &rocks[..1], Vec3::ZERO);
        assert_eq!(world.instance(shown.shown[0].1[0]).appearance.fade, 1.);
        shown.clear(&mut world);
        layer.remove(&mut world);
    }
}
