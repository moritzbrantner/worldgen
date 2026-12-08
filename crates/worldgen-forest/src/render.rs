//! The forests drawn through render-engine (#155): the native viewer's and the browser's WebGPU
//! lane's shared forest layer. Each consumer reads the kits its own way (files and `basisu`
//! natively, the page's fetch in the browser) into a [`ForestKit`]; [`ForestLayer`] uploads it
//! once with render-engine's foliage treatment, as its vegetation benchmark draws the same kits
//! (`examples/vegetation.rs`'s `after_material`), and [`ShownForest`] keeps a shown chunk's
//! plants as retained instances at their levels of detail.

use std::collections::BTreeMap;

use glam::{Vec3, Vec4};
use render_engine::{
    material::{
        AlphaMode, BackFaceNormals, CardFade, DetailNormal, Moss, StandardMaterial, TextureData,
        Translucency,
    },
    mesh::MeshData,
    wind::{FoliageWind, WindWeights},
    world::{
        Appearance, CoarserLevel, Instance, InstanceId, MaterialId, MeshId, ShadowCasting,
        TextureId, World,
    },
};

use crate::{KitName, LevelState, Model, Plant, foliage, levels_at};

/// One material of a kit: its base colour texture by index into [`ForestKit::textures`].
#[derive(Debug, Clone, PartialEq)]
pub struct KitMaterial {
    pub base_color: Vec4,
    pub base_color_texture: Option<usize>,
    pub metallic: f32,
    pub roughness: f32,
    /// glTF `MASK`'s cutoff; `None` for an opaque material.
    pub alpha_cutoff: Option<f32>,
    pub double_sided: bool,
}

/// One primitive of a model level, in the entry's frame: positions, normals, UVs, the tint in
/// `COLOR_0` and, from the tree kits, the wind weights of `_WIND` (`MeshData::wind`).
#[derive(Debug)]
pub struct KitPart {
    pub mesh: MeshData,
    pub material: usize,
}

/// One kit model as a consumer read it: its levels, finest first, and the distances where each
/// coarser one takes over for an unscaled instance (the descriptor's `referenceMaxDistance`s).
#[derive(Debug)]
pub struct KitModel {
    pub levels: Vec<Vec<KitPart>>,
    pub switch: Vec<f32>,
}

/// The kits as a consumer read them: the models of [`Model::all`] it found, by [`Model`].
#[derive(Debug, Default)]
pub struct ForestKit {
    pub models: BTreeMap<Model, KitModel>,
    pub materials: Vec<KitMaterial>,
    pub textures: Vec<TextureData>,
}

/// asset-tooling's shared tiling bark normals (its `surface-detail` set), already in the world.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Bark {
    pub broadleaf: Option<TextureId>,
    pub conifer: Option<TextureId>,
}

impl Bark {
    fn of(self, kit: KitName) -> Option<TextureId> {
        match kit {
            KitName::Trees => self.broadleaf,
            KitName::Pines => self.conifer,
            KitName::Nature => None,
        }
    }
}

pub use crate::foliage::BARK_DETAIL_REPEATS;

/// A model's crown as a sphere in the model's frame: the bounds of its finest level's leaf or
/// needle cards.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Crown {
    pub center: Vec3,
    pub radius: f32,
}

impl Crown {
    /// The sphere round `positions` (their bounding box's), `None` without any.
    pub fn around<'a>(positions: impl IntoIterator<Item = &'a Vec3>) -> Option<Self> {
        let (min, max) = positions.into_iter().fold(
            (Vec3::splat(f32::INFINITY), Vec3::splat(f32::NEG_INFINITY)),
            |(min, max), p| (min.min(*p), max.max(*p)),
        );
        (min.x <= max.x).then(|| Self {
            center: (min + max) * 0.5,
            radius: (max - min).length() * 0.5,
        })
    }
}

/// What a model's foliage treatment depends on beyond its kit material.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FoliagePlant {
    /// The model's height (m): where its wind's main bend is full.
    pub height: f32,
    /// Where its branch and leaf weights come from: the kits' `_WIND`, else its height.
    pub weights: WindWeights,
    /// Its crown. The hook for render-engine#342 (crown-volume normals, interior shade and leaf
    /// sheen, which shade a card by where it lies in its crown): [`foliage_material`] is the one
    /// place every foliage material of every lane is made, so a lock update that brings them sets
    /// them there from this.
    pub crown: Crown,
}

/// The kit material with render-engine's foliage treatment, as its vegetation benchmark draws the
/// kits: leaf and needle cards alpha-to-coverage with Bevy's diffuse transmission and a forward
/// scatter, both faces lit alike, fading as they turn edge-on, fluttering; the whole plant in
/// the wind, by the kits' `_WIND` weights where it has them (else by height); bark with the
/// shared tiling bark normals and moss on the tops of limbs.
pub fn foliage_material(
    material: &StandardMaterial,
    plant: &FoliagePlant,
    bark: Option<TextureId>,
) -> StandardMaterial {
    let FoliagePlant {
        height,
        weights,
        // render-engine#342 reads the crown here once the lock has it.
        crown: _,
    } = *plant;
    let wind = FoliageWind {
        sway: foliage::SWAY_PER_METRE * height,
        height,
        branch: foliage::BRANCH,
        // By height the trunk would flutter too; `_WIND` keeps the flutter to the leaves.
        flutter: if weights == WindWeights::Attribute {
            foliage::FLUTTER
        } else {
            0.0
        },
        weights,
    };
    match material.alpha_mode {
        AlphaMode::Mask(_) | AlphaMode::AlphaToCoverage => StandardMaterial {
            alpha_mode: AlphaMode::AlphaToCoverage,
            double_sided: true,
            back_face_normals: BackFaceNormals::Keep,
            translucency: Some(Translucency::FOLIAGE),
            card_fade: Some(CardFade::FOLIAGE),
            wind: Some(FoliageWind {
                flutter: foliage::FLUTTER,
                ..wind
            }),
            ..*material
        },
        _ => StandardMaterial {
            wind: Some(wind),
            // Trees are seen from farther than the ground the set's 8–24 m fade is for.
            detail_normal: bark.map(|texture| DetailNormal {
                strength: foliage::BARK_DETAIL_STRENGTH,
                fade_start: foliage::BARK_DETAIL_FADE[0],
                fade_end: foliage::BARK_DETAIL_FADE[1],
                ..DetailNormal::new(texture, BARK_DETAIL_REPEATS)
            }),
            moss: bark.map(|_| Moss {
                amount: foliage::BARK_MOSS.amount,
                facing: foliage::BARK_MOSS.facing,
                softness: foliage::BARK_MOSS.softness,
                ..Moss::FOREST
            }),
            ..*material
        },
    }
}

/// The materials the forests draw with, declared before the kits arrive (render-engine
/// `Warmup::materials`, #322): leaf cards and bark, with and without `_WIND`.
pub fn declared_materials() -> Vec<StandardMaterial> {
    let card = StandardMaterial {
        alpha_mode: AlphaMode::Mask(0.5),
        double_sided: true,
        ..StandardMaterial::default()
    };
    let bark = StandardMaterial::default();
    [WindWeights::Attribute, WindWeights::Height]
        .into_iter()
        .flat_map(|weights| {
            let plant = FoliagePlant {
                height: 10.0,
                weights,
                crown: Crown::default(),
            };
            [
                foliage_material(&card, &plant, None),
                foliage_material(&bark, &plant, None),
            ]
        })
        .collect()
}

/// The first sun cascade, nearest first, a tree casts into through its last level's shell: from
/// about 27 m of the default four over 200 m, whose texels are a decimetre and more.
pub const FAR_SHADOW_CASCADE: usize = 2;

/// How a part of `level` casts: into the near cascades itself; into the far ones
/// ([`FAR_SHADOW_CASCADE`] on) through the same part of the last level, the trunk and crown
/// shell (render-engine `ShadowCasting::proxies`), and the leaf and needle cards, which the shell
/// replaces, not at all: fewer, smoother crown shadows at distance, and cheaper. Bushes stay out
/// of the far cascades, as the primitives' shrubs did.
fn casting(
    model: Model,
    levels: &[Vec<LayerPart>],
    level: usize,
    kit_material: usize,
) -> ShadowCasting {
    let mut shadow = ShadowCasting::ALL;
    if model.is_bush() {
        shadow.sun_cascades = FAR_SHADOW_CASCADE as u8;
        return shadow;
    }
    let last = levels.len() - 1;
    if level == last {
        return shadow;
    }
    match levels[last].iter().find(|p| p.kit_material == kit_material) {
        Some(shell) => {
            for proxy in &mut shadow.proxies[FAR_SHADOW_CASCADE..] {
                *proxy = Some(shell.mesh);
            }
        }
        None => shadow.sun_cascades = FAR_SHADOW_CASCADE as u8,
    }
    shadow
}

/// One part of a model level in the world.
#[derive(Clone, Copy, Debug)]
struct LayerPart {
    mesh: MeshId,
    /// Index into [`ForestLayer::materials`].
    material: usize,
    /// The kit material it was read with: the same part of another level has the same.
    kit_material: usize,
    shadow: ShadowCasting,
}

/// One uploaded material: the kit's, the inputs of its foliage treatment and its handle, so the
/// bark detail can arrive later ([`ForestLayer::set_bark`]).
struct LayerMaterial {
    id: MaterialId,
    base: StandardMaterial,
    plant: FoliagePlant,
    kit: KitName,
    /// Whether it is a level that takes the bark detail (all but the last).
    detailed: bool,
}

/// One model in the world: per level, its parts' meshes and materials (indices into
/// [`ForestLayer::materials`]).
struct LayerModel {
    levels: Vec<Vec<LayerPart>>,
    switch: Vec<f32>,
}

/// Links each part to the same part of the next level (render-engine `World::set_coarser_level`,
/// #294), so the water reflections draw one level coarser than the camera; a part the next level
/// does not have is dropped there (render-engine `CoarserLevel::Dropped`). Sets each part's
/// shadow casting ([`casting`]).
fn link_levels(world: &mut World, model: Model, levels: &mut [Vec<LayerPart>]) {
    for level in 0..levels.len() {
        for i in 0..levels[level].len() {
            let part = levels[level][i];
            if let Some(next) = levels.get(level + 1) {
                let coarser = next
                    .iter()
                    .find(|p| p.kit_material == part.kit_material)
                    .map_or(CoarserLevel::Dropped, |p| CoarserLevel::Mesh(p.mesh));
                world.set_coarser_level(part.mesh, Some(coarser));
            }
            levels[level][i].shadow = casting(model, levels, level, part.kit_material);
        }
    }
}

/// The kits in a [`World`]: every model's levels as meshes and foliage materials, uploaded once.
pub struct ForestLayer {
    models: BTreeMap<Model, LayerModel>,
    materials: Vec<LayerMaterial>,
    /// The scale of every switch distance (`crate::lod_scale`).
    lod_scale: f32,
}

impl ForestLayer {
    pub fn new(world: &mut World, kit: &ForestKit, bark: Bark, lod_scale: f32) -> Self {
        let textures: Vec<TextureId> = kit.textures.iter().map(|t| world.add_texture(t)).collect();
        let texture = |index: Option<usize>| index.and_then(|i| textures.get(i).copied());
        let mut materials = Vec::new();
        // Per kit material, model and level kind: the uploaded one.
        let mut shared: BTreeMap<(usize, Model, bool), usize> = BTreeMap::new();
        let mut models = BTreeMap::new();
        for (&model, source) in &kit.models {
            let Some(finest) = source.levels.first() else {
                continue;
            };
            let height = finest
                .iter()
                .flat_map(|part| &part.mesh.positions)
                .fold(0.5f32, |high, p| high.max(p.y));
            let weights = if finest.iter().any(|part| !part.mesh.wind.is_empty()) {
                WindWeights::Attribute
            } else {
                WindWeights::Height
            };
            let cards = finest
                .iter()
                .filter(|part| {
                    kit.materials
                        .get(part.material)
                        .is_some_and(|m| m.alpha_cutoff.is_some())
                })
                .flat_map(|part| &part.mesh.positions);
            let plant = FoliagePlant {
                height,
                weights,
                crown: Crown::around(cards).unwrap_or_default(),
            };
            let count = source.levels.len();
            let kit_name = model.entry().kit;
            let mut levels: Vec<Vec<LayerPart>> = source
                .levels
                .iter()
                .enumerate()
                .map(|(level, parts)| {
                    parts
                        .iter()
                        .filter_map(|part| {
                            let m = kit.materials.get(part.material)?;
                            // The last level is a hull and the trunk, beyond the detail's fade.
                            let detailed = level + 1 < count.max(2);
                            let key = (part.material, model, detailed);
                            let index = *shared.entry(key).or_insert_with(|| {
                                let base = StandardMaterial {
                                    base_color: m.base_color,
                                    base_color_texture: texture(m.base_color_texture),
                                    metallic: m.metallic,
                                    perceptual_roughness: m.roughness,
                                    alpha_mode: m
                                        .alpha_cutoff
                                        .map_or(AlphaMode::Opaque, AlphaMode::Mask),
                                    double_sided: m.double_sided,
                                    ..StandardMaterial::default()
                                };
                                let detail = bark.of(kit_name).filter(|_| detailed);
                                let id =
                                    world.add_material(&foliage_material(&base, &plant, detail));
                                materials.push(LayerMaterial {
                                    id,
                                    base,
                                    plant,
                                    kit: kit_name,
                                    detailed,
                                });
                                materials.len() - 1
                            });
                            Some(LayerPart {
                                mesh: world.add_mesh(&part.mesh),
                                material: index,
                                kit_material: part.material,
                                shadow: ShadowCasting::ALL,
                            })
                        })
                        .collect()
                })
                .collect();
            link_levels(world, model, &mut levels);
            models.insert(
                model,
                LayerModel {
                    levels,
                    switch: source.switch.clone(),
                },
            );
        }
        Self {
            models,
            materials,
            lod_scale,
        }
    }

    /// The model a plant of `model` draws: itself, else its entry's first individual, else none
    /// (its kit was not read: the consumer draws its primitive).
    pub fn resolve(&self, model: Model) -> Option<Model> {
        [model, model.first()]
            .into_iter()
            .find(|m| self.models.contains_key(m))
    }

    /// Whether the layer draws `plant` (its kit was read).
    pub fn draws(&self, plant: &Plant) -> bool {
        self.resolve(plant.model).is_some()
    }

    /// Switches levels at the kits' distances times `lod_scale` (`crate::lod_scale` of another
    /// quality profile) from the next update on.
    pub fn set_lod_scale(&mut self, lod_scale: f32) {
        self.lod_scale = lod_scale;
    }

    /// The models uploaded.
    pub fn models(&self) -> usize {
        self.models.len()
    }

    /// Draws the bark with `bark`'s detail normals (they may arrive after the kits). Materials
    /// change in place, so shown plants take them too.
    pub fn set_bark(&mut self, world: &mut World, bark: Bark) {
        for m in &self.materials {
            if m.base.alpha_mode != AlphaMode::Opaque {
                continue;
            }
            let detail = bark.of(m.kit).filter(|_| m.detailed);
            world.set_material(m.id, &foliage_material(&m.base, &m.plant, detail));
        }
    }

    /// The level state `plant` is drawn at from `eye`.
    pub fn state(&self, plant: &Plant, eye: Vec3) -> Option<LevelState> {
        let model = &self.models[&self.resolve(plant.model)?];
        // Switch distances scaled by the plant and the profile: the distance scaled down instead.
        let scale = plant.scale * self.lod_scale;
        Some(levels_at(
            &model.switch,
            model.levels.len(),
            (plant.origin - eye).length() / scale.max(1e-3),
        ))
    }

    /// `plant`'s instances at `state`: each drawn level's parts with its fade.
    pub fn instances(&self, plant: &Plant, state: LevelState) -> Vec<Instance> {
        let Some(model) = self.resolve(plant.model) else {
            return Vec::new();
        };
        let levels = &self.models[&model].levels;
        state
            .draws()
            .filter_map(|(level, fade)| Some((levels.get(level)?, fade)))
            .flat_map(|(parts, fade)| {
                parts.iter().map(move |part| Instance {
                    mesh: part.mesh,
                    material: self.materials[part.material].id,
                    world_from_local: plant.world_from_local,
                    skin: None,
                    shadow: part.shadow,
                    appearance: Appearance {
                        tint: plant.tint,
                        fade,
                    },
                })
            })
            .collect()
    }

    /// Removes the kits' meshes from `world` (materials and textures stay, as render-engine keeps
    /// them).
    pub fn remove(self, world: &mut World) {
        for model in self.models.into_values() {
            for part in model.levels.into_iter().flatten() {
                world.remove_mesh(part.mesh);
            }
        }
    }
}

/// What [`ShownForest::update`] changed.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ForestWork {
    /// Retained instances added, changed and removed.
    pub edits: u32,
    /// Plants whose level or fade changed.
    pub changed: u32,
}

impl std::ops::AddAssign for ForestWork {
    fn add_assign(&mut self, other: Self) {
        self.edits += other.edits;
        self.changed += other.changed;
    }
}

/// A shown chunk's plants as retained instances at their levels of detail: each frame
/// [`ShownForest::update`] edits the plants whose level or cross-fade step changed; an unchanged
/// view edits nothing.
#[derive(Debug, Default)]
pub struct ShownForest {
    /// Per plant the layer draws, its state and instances.
    shown: Vec<(LevelState, Vec<InstanceId>)>,
}

impl ShownForest {
    /// Shows `plants` at their levels seen from `eye`: plants the layer draws
    /// ([`ForestLayer::draws`]), the same ones every frame.
    pub fn update(
        &mut self,
        world: &mut World,
        layer: &ForestLayer,
        plants: &[Plant],
        eye: Vec3,
    ) -> ForestWork {
        let mut work = ForestWork::default();
        if self.shown.len() != plants.len() {
            work.edits += self.clear(world);
        }
        for (i, plant) in plants.iter().enumerate() {
            let Some(state) = layer.state(plant, eye) else {
                continue;
            };
            if self.shown.get(i).is_some_and(|(shown, _)| *shown == state) {
                continue;
            }
            work.changed += 1;
            let instances = layer.instances(plant, state);
            match self.shown.get_mut(i) {
                Some((shown, handles)) => {
                    // Same levels, another fade: the instances change in place.
                    if shown.level == state.level
                        && (shown.step > 0) == (state.step > 0)
                        && handles.len() == instances.len()
                    {
                        for (&handle, instance) in handles.iter().zip(instances) {
                            world.set_instance(handle, instance);
                            work.edits += 1;
                        }
                    } else {
                        for handle in handles.drain(..) {
                            world.remove_instance(handle);
                            work.edits += 1;
                        }
                        for instance in instances {
                            handles.push(world.add_instance(instance));
                            work.edits += 1;
                        }
                    }
                    *shown = state;
                }
                None => {
                    let handles: Vec<InstanceId> = instances
                        .into_iter()
                        .map(|instance| world.add_instance(instance))
                        .collect();
                    work.edits += handles.len() as u32;
                    self.shown.push((state, handles));
                }
            }
        }
        work
    }

    /// Removes every instance; returns the edits.
    pub fn clear(&mut self, world: &mut World) -> u32 {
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

    /// The level states shown, per plant drawn.
    pub fn states(&self) -> impl Iterator<Item = LevelState> + '_ {
        self.shown.iter().map(|(state, _)| *state)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{ENTRIES, FADE_BAND, KitName};
    use glam::{Mat4, Vec2};
    use render_engine::{headless::Headless, mesh::Shape};

    fn part(mesh: MeshData, material: usize) -> KitPart {
        KitPart { mesh, material }
    }

    /// A kit of the first oak only: a trunk and a card crown per level, three levels.
    fn kit() -> ForestKit {
        let mut trunk = MeshData::shape(Shape::Sphere {
            radius: 0.5,
            sectors: 6,
            stacks: 4,
        });
        trunk.wind = vec![[0, 0, 0, 0]; trunk.positions.len()];
        let mut card = MeshData {
            positions: vec![
                Vec3::new(-2.0, 2.0, 0.0),
                Vec3::new(2.0, 2.0, 0.0),
                Vec3::new(2.0, 6.0, 0.0),
                Vec3::new(-2.0, 6.0, 0.0),
            ],
            normals: vec![Vec3::Z; 4],
            uvs: vec![Vec2::ZERO, Vec2::X, Vec2::ONE, Vec2::Y],
            indices: vec![0, 1, 2, 0, 2, 3],
            ..MeshData::default()
        };
        card.wind = vec![[255, 255, 0, 0]; card.positions.len()];
        let model = KitModel {
            // The last level is the trunk alone, as the kits' shells are.
            levels: vec![
                vec![part(trunk.clone(), 0), part(card.clone(), 1)],
                vec![part(trunk.clone(), 0), part(card.clone(), 1)],
                vec![part(trunk.clone(), 0)],
            ],
            switch: vec![60.0, 200.0],
        };
        ForestKit {
            models: BTreeMap::from([(
                Model {
                    entry: 0,
                    individual: 1,
                },
                model,
            )]),
            materials: vec![
                KitMaterial {
                    base_color: Vec4::ONE,
                    base_color_texture: None,
                    metallic: 0.0,
                    roughness: 1.0,
                    alpha_cutoff: None,
                    double_sided: false,
                },
                KitMaterial {
                    base_color: Vec4::ONE,
                    base_color_texture: None,
                    metallic: 0.0,
                    roughness: 1.0,
                    alpha_cutoff: Some(0.5),
                    double_sided: true,
                },
            ],
            textures: Vec::new(),
        }
    }

    fn oak(individual: u8, at: Vec3) -> Plant {
        Plant {
            model: Model {
                entry: 0,
                individual,
            },
            world_from_local: Mat4::from_translation(at),
            origin: at,
            scale: 1.0,
            tint: Vec3::ONE,
        }
    }

    #[test]
    fn the_foliage_treatment_is_the_benchmarks() {
        let plant = FoliagePlant {
            height: 12.0,
            weights: WindWeights::Attribute,
            crown: Crown::default(),
        };
        let card = foliage_material(
            &StandardMaterial {
                alpha_mode: AlphaMode::Mask(0.5),
                ..StandardMaterial::default()
            },
            &plant,
            None,
        );
        assert_eq!(card.alpha_mode, AlphaMode::AlphaToCoverage);
        assert!(card.double_sided && card.translucency.is_some() && card.card_fade.is_some());
        assert_eq!(card.back_face_normals, BackFaceNormals::Keep);
        assert_eq!(card.wind.unwrap().weights, WindWeights::Attribute);
        let bark = foliage_material(&StandardMaterial::default(), &plant, None);
        assert_eq!(bark.alpha_mode, AlphaMode::Opaque);
        assert!(bark.detail_normal.is_none() && bark.moss.is_none());
        assert_eq!(bark.wind.unwrap().flutter, 0.03);
        assert!(
            declared_materials()
                .iter()
                .any(|m| m.alpha_mode == AlphaMode::AlphaToCoverage)
        );
        assert_eq!(ENTRIES[0].kit, KitName::Trees);
    }

    #[test]
    fn shown_plants_follow_the_camera_with_cross_fades() {
        let Ok(headless) = Headless::new().inspect_err(|e| eprintln!("skipped: {e:?}")) else {
            return;
        };
        let mut world = World::new(headless.renderer());
        let layer = ForestLayer::new(&mut world, &kit(), Bark::default(), 1.0);
        // Its third individual is not in the kit: the first draws it.
        let plants = [oak(1, Vec3::ZERO), oak(3, Vec3::new(10.0, 0.0, 0.0))];
        assert!(plants.iter().all(|p| layer.draws(p)));
        let mut shown = ShownForest::default();
        let near = Vec3::new(0.0, 0.0, 5.0);
        let work = shown.update(&mut world, &layer, &plants, near);
        assert_eq!((work.changed, shown.instances()), (2, 4));
        // An unchanged view edits nothing.
        assert_eq!(
            shown.update(&mut world, &layer, &plants, near),
            ForestWork::default()
        );
        // In the first band both levels draw, dithered; past it the next level alone.
        let band = Vec3::new(0.0, 0.0, 60.0 * (1.0 - FADE_BAND / 2.0));
        shown.update(&mut world, &layer, &plants[..1], band);
        assert_eq!(shown.instances(), 4);
        let state = shown.states().next().unwrap();
        assert_eq!(state.level, 0);
        assert!(state.step > 0);
        shown.update(&mut world, &layer, &plants[..1], Vec3::new(0.0, 0.0, 100.0));
        assert_eq!(shown.instances(), 2);
        assert_eq!(
            shown.states().next().unwrap(),
            LevelState { level: 1, step: 0 }
        );
        assert_eq!(shown.clear(&mut world), 2);

        // The far cascades take the last level's shell, or nothing past it.
        let whole = |level| LevelState { level, step: 0 };
        let near = layer.instances(&plants[0], whole(0));
        let next = layer.instances(&plants[0], whole(1));
        let last = layer.instances(&plants[0], whole(2));
        let shell = Some(last[0].mesh);
        assert_eq!(near[0].shadow.proxies, [None, None, shell, shell]);
        assert_eq!(next[0].shadow.proxies, [None, None, shell, shell]);
        assert_eq!(near[1].shadow.sun_cascades, FAR_SHADOW_CASCADE as u8);
        assert_eq!(next[1].shadow.sun_cascades, FAR_SHADOW_CASCADE as u8);
        assert_eq!(last[0].shadow, ShadowCasting::ALL);
        assert!(
            Crown::around(&[Vec3::ZERO, Vec3::new(2.0, 4.0, 0.0)])
                .is_some_and(|c| c.center == Vec3::new(1.0, 2.0, 0.0))
        );
        assert_eq!(shown.instances(), 0);
    }
}
