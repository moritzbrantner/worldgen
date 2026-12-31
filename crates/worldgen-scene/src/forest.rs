//! The forests drawn through render-engine (#155): the native viewer's and the browser's WebGPU
//! lane's shared forest layer. [`ForestKit::load`] reads the tree, pine, bush, forest-floor,
//! old-growth and deadwood kits through render-engine's kit reader into the `World` (each level
//! a glTF scene with its materials as the kit states them: base colour, normal and occlusion
//! maps, `TEXCOORD_1`, object-space normals, `_WIND`); [`ForestLayer`] draws them with
//! render-engine's foliage treatment (`render_engine_kits::presets::foliage`, #172), as its
//! vegetation benchmark draws the same kits, and [`ShownForest`] keeps a shown chunk's plants as
//! retained instances at their levels of detail.

use std::collections::{BTreeMap, BTreeSet};

use glam::Vec3;
use render_engine::{
    material::{AlphaMode, DetailNormal, FoliageVolume, StandardMaterial},
    wind::WindWeights,
    world::{
        Appearance, Instance, InstanceId, MaterialId, MeshId, ShadowCasting, TextureId, World,
    },
};
use render_engine_kits::{Files, Kit, Loader, Model as KitScene, presets};

pub use render_engine_kits::presets::{BARK_DETAIL_REPEATS, Plant as FoliagePlant};

use worldgen_forest::{KitName, LevelState, Model, PieceFit, Plant, PlantFit, Role, levels_at};

use crate::{
    chunks::missing_kit,
    kits::{KitLayer, Kits, forest_levels},
};

/// One kit model in the world: its levels, finest first, as render-engine's kit reader added
/// them, the distances where each coarser one takes over for an unscaled instance (the
/// descriptor's `referenceMaxDistance`s) and the crown its descriptor declares
/// (asset-tooling#1023), if it does.
#[derive(Debug, Default)]
pub struct KitModel {
    pub levels: Vec<KitScene>,
    pub switch: Vec<f32>,
    pub crown: Option<Crown>,
}

impl KitModel {
    /// Ends a scatter piece at `max` metres (its kit's `maxDistance`, for an unscaled
    /// instance): levels that would only start there are dropped, and an empty last level takes
    /// over at `max`, so the piece dissolves over the cross-fade band before it and is not drawn
    /// beyond. `switch` has one distance fewer than `levels`, before and after.
    pub fn end_at<P>(levels: &mut Vec<P>, switch: &mut Vec<f32>, max: f32, empty: P) {
        while switch.last().is_some_and(|&s| s >= max) {
            switch.pop();
            levels.pop();
        }
        switch.push(max);
        levels.push(empty);
    }
}

/// The forests' kits in a `World`: the models of [`Model::all`] their kits ship, by [`Model`].
#[derive(Debug, Default)]
pub struct ForestKit {
    pub models: BTreeMap<Model, KitModel>,
}

/// An empty level: a scatter piece beyond its kit's `maxDistance`.
fn nothing() -> KitScene {
    KitScene {
        parts: Vec::new(),
        skins: Vec::new(),
        min: Vec3::ZERO,
        max: Vec3::ZERO,
        triangles: 0,
    }
}

impl ForestKit {
    /// Every model of `kits`' forest releases ([`Self::load_models`]).
    pub fn load(world: &mut World, loader: &mut Loader, kits: &Kits) -> (Self, Vec<String>) {
        Self::load_models(world, loader, kits, &Model::all().collect())
    }

    /// `models` of `kits`' forest releases in `world` (textures once per kit through
    /// `loader`), and the models or kits that could not be read, with why: their plants are not
    /// drawn (#194), and the consumer reports them as errors.
    pub fn load_models(
        world: &mut World,
        loader: &mut Loader,
        kits: &Kits,
        models: &BTreeSet<Model>,
    ) -> (Self, Vec<String>) {
        let mut forest = Self::default();
        let mut failed = Vec::new();
        for name in KitName::ALL {
            let mut models = models.iter().filter(|m| m.entry().kit == name).peekable();
            if models.peek().is_none() {
                continue;
            }
            let Some(kit) = kits.get(name.release()) else {
                failed.push(format!("{}: not fetched", name.release()));
                continue;
            };
            for &model in models {
                match Self::model(world, loader, kit, model) {
                    Ok(Some(loaded)) => {
                        forest.models.insert(model, loaded);
                    }
                    Ok(None) => failed.push(format!("{}: not in {}", model.key(), name.release())),
                    Err(error) => failed.push(format!("{}: {error}", model.key())),
                }
            }
        }
        (forest, failed)
    }

    fn model<F: Files>(
        world: &mut World,
        loader: &mut Loader,
        kit: &Kit<F>,
        model: Model,
    ) -> Result<Option<KitModel>, String> {
        let key = model.key();
        let Some(declared) = forest_levels(kit, model) else {
            return Ok(None);
        };
        let mut levels = Vec::with_capacity(declared.variants.len() + 1);
        for variant in &declared.variants {
            let level = loader
                .model(world, kit, &key, variant)
                .map_err(|e| e.to_string())?;
            // The layer draws its own treatment of each kit material: until the reader can add
            // a scene without its materials (render-engine#555), they go again.
            for part in &level.parts {
                world.remove_material(part.material);
            }
            levels.push(level);
        }
        if levels.is_empty() {
            return Ok(None);
        }
        let mut switch = declared.switch;
        if let Some(max) = declared.max_distance {
            KitModel::end_at(&mut levels, &mut switch, max, nothing());
        }
        let crown = kit
            .piece(&key)
            .and_then(|p| p.crown())
            .map(|c| Crown {
                center: c.center,
                radii: c.radii,
            })
            .filter(|c| c.radii.min_element() > 0.0);
        Ok(Some(KitModel {
            levels,
            switch,
            crown,
        }))
    }
}

/// A piece's fit as its kit declares it: its footprint (`assets[].footprint`: width along x,
/// depth along z, height, m, unscaled) and, for a piece fitted to a host, the length its `fit`
/// declares for how it attaches (`assets[].attach`: a `column`'s `radius`, a `corner`'s `front`,
/// a `foot` ring's `halfWidth`). A bridge beside the reader until it offers the footprint, the
/// attachment and the fit (render-engine#566, render-engine#568).
fn piece_fit<F: Files>(kit: &Kit<F>, key: &str) -> Result<PieceFit, &'static str> {
    let json = &kit.piece(key).ok_or("not in its kit")?.json;
    let length = |value: &serde_json::Value| {
        value
            .as_f64()
            .map(|v| v as f32)
            .filter(|v| v.is_finite() && *v > 0.0)
    };
    let footprint = &json["footprint"];
    let side = |name: &str| length(&footprint[name]);
    let (Some(width), Some(depth), Some(height)) = (side("width"), side("depth"), side("height"))
    else {
        return Err("no footprint");
    };
    let fitted = match json["attach"].as_str() {
        Some("column") => Some("radius"),
        Some("corner") => Some("front"),
        Some("foot") => Some("halfWidth"),
        _ => None,
    };
    let fitted = match fitted {
        Some(name) => length(&json["fit"][name]).ok_or("no fit")?,
        None => 0.0,
    };
    let trunk = match json.get("trunk") {
        None => None,
        Some(data) => {
            let axis = |i: usize| {
                data["centre"][i]
                    .as_f64()
                    .map(|n| n as f32)
                    .filter(|n| n.is_finite())
                    .ok_or("invalid trunk centre")
            };
            Some([
                length(&data["foot"]).ok_or("invalid trunk foot")?,
                length(&data["middle"]).ok_or("invalid trunk middle")?,
                axis(0)?,
                axis(1)?,
            ])
        }
    };
    Ok(PieceFit {
        trunk,
        footprint: [width, depth, height],
        fitted,
    })
}

/// The fit `kit`, the forests' release `name`, declares for each of its models
/// ([`Model::all`]), or the models it declares none for, each an error naming the fetch script.
pub fn kit_footprints<F: Files>(
    name: KitName,
    kit: &Kit<F>,
) -> Result<Vec<(Model, PieceFit)>, Vec<String>> {
    let (mut found, mut errors) = (Vec::new(), Vec::new());
    for model in Model::all().filter(|m| m.entry().kit == name) {
        let key = model.key();
        match piece_fit(kit, &key) {
            Ok(fit) => found.push((model, fit)),
            Err(error) => errors.push(missing_kit(
                KitLayer::Forest,
                &format!("{key}: {error} in {}", name.release()),
            )),
        }
    }
    if errors.is_empty() {
        Ok(found)
    } else {
        Err(errors)
    }
}

/// The plants' fit from the footprints of every forest release ([`kit_footprints`]): what
/// generation roots, litters and clears by (#205), as plain numbers.
pub fn fit_of(footprints: &BTreeMap<Model, PieceFit>) -> Option<PlantFit> {
    Model::all()
        .all(|m| footprints.contains_key(&m))
        .then(|| PlantFit::from_fn(|m| footprints[&m]))
}

/// The plants' fit as the forests' kits in `kits` declare it (#205), which the native viewer
/// hands its generation pool, or the kits that are not there or declare no fit, each an error
/// naming the fetch script (#194): generation plants nothing without it.
pub fn plant_fit(kits: &Kits) -> Result<PlantFit, Vec<String>> {
    let (mut footprints, mut errors) = (BTreeMap::new(), Vec::new());
    for name in KitName::ALL {
        let Some(kit) = kits.get(name.release()) else {
            errors.push(missing_kit(
                KitLayer::Forest,
                &format!("{}: not fetched", name.release()),
            ));
            continue;
        };
        match kit_footprints(name, kit) {
            Ok(found) => footprints.extend(found),
            Err(missing) => errors.extend(missing),
        }
    }
    match fit_of(&footprints) {
        Some(fit) if errors.is_empty() => Ok(fit),
        _ => Err(errors),
    }
}

/// asset-tooling's shared tiling bark normals (its `surface-detail` set), already in the world.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Bark {
    pub broadleaf: Option<TextureId>,
    pub conifer: Option<TextureId>,
}

impl Bark {
    /// The bark detail of a kit's opaque parts: the broadleaf's for the ancient trees and their
    /// roots; none for the deadwood, whose scanned bark and moss are in its own maps
    /// (asset-tooling#1495), nor for the bushes and the forest floor, whose opaque parts are leaf
    /// cores and stems.
    fn of(self, kit: KitName) -> Option<TextureId> {
        match kit {
            KitName::Trees | KitName::OldGrowth => self.broadleaf,
            KitName::Pines => self.conifer,
            KitName::Deadwood
            | KitName::Nature
            | KitName::WoodlandBushes
            | KitName::ForestFloor
            | KitName::Ivy
            | KitName::Moss => None,
        }
    }
}

/// A model's crown (render-engine#342): an ellipsoid in the model's frame, as the tree kits'
/// descriptors declare it (asset-tooling#1023) or as fitted to its leaves.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Crown {
    pub center: Vec3,
    /// Its half-axes along the model's x, y and z.
    pub radii: Vec3,
}

impl Crown {
    /// The ellipsoid inscribed in the box round `positions`, `None` without any: the crown of a
    /// model whose kit declares none (the nature kit's bushes), from its finest level's leaf or
    /// needle cards, as render-engine's kit reader fits one (`FoliageVolume::from_bounds`).
    pub fn around<'a>(positions: impl IntoIterator<Item = &'a Vec3>) -> Option<Self> {
        let (min, max) = positions.into_iter().fold(
            (Vec3::splat(f32::INFINITY), Vec3::splat(f32::NEG_INFINITY)),
            |(min, max), p| (min.min(*p), max.max(*p)),
        );
        (min.x <= max.x).then(|| {
            let volume = FoliageVolume::from_bounds(min, max);
            Self {
                center: volume.centre,
                radii: volume.radii,
            }
        })
    }

    /// render-engine's crown volume for it, as its vegetation benchmark tunes one.
    pub fn volume(self) -> FoliageVolume {
        FoliageVolume::crown(self.center, self.radii)
    }
}

/// The kit material with render-engine's foliage treatment (`render_engine_kits::presets::foliage`,
/// three-lighting's `foliage` on WebGL 2), as its vegetation benchmark draws the kits: leaf and
/// needle cards alpha-to-coverage with Bevy's diffuse transmission and a forward scatter, both
/// faces lit alike, fading as they turn edge-on, fluttering; the whole plant in the wind, by the
/// kits' `_WIND` weights where it has them (else by height); bark with the shared tiling bark
/// normals and moss on the tops of limbs. With the plant's crown (#172) the cards and the last
/// level's hull take its normals, interior shade, sheen and the sun's rim through it, the bark
/// of the nearer levels its shade alone.
pub fn foliage_material(
    material: &StandardMaterial,
    plant: &FoliagePlant,
    bark: Option<TextureId>,
) -> StandardMaterial {
    presets::foliage(material, plant, bark)
}

/// A material of `role`: trees and bushes take the foliage treatment ([`foliage_material`]);
/// ground cover and ivy their cards alike, but their opaque parts (roots, stems, mushrooms) stay
/// still; dead wood is bark without wind; moss mats are the kit's material as it states it. None
/// has a crown.
pub fn material_for(
    role: Role,
    material: &StandardMaterial,
    plant: &FoliagePlant,
    bark: Option<TextureId>,
) -> StandardMaterial {
    let detail = bark.map(|t| DetailNormal::bark(t, BARK_DETAIL_REPEATS));
    match role {
        Role::Tree | Role::Bush => foliage_material(material, plant, bark),
        Role::Cover | Role::Climber if material.alpha_mode != AlphaMode::Opaque => {
            foliage_material(material, plant, None)
        }
        Role::Cover | Role::Wood | Role::Climber => material.clone().bark(None, detail),
        // Moss: the kit's mats as it states them.
        Role::Mat => material.clone(),
    }
}

/// The materials the forests draw with, declared before the kits arrive (render-engine
/// `Warmup::materials`, #322): leaf cards and bark in a crown, with and without `_WIND`.
pub fn declared_materials() -> Vec<StandardMaterial> {
    let card = StandardMaterial {
        alpha_mode: AlphaMode::Mask(0.5),
        double_sided: true,
        ..StandardMaterial::default()
    };
    let bark = StandardMaterial::default();
    let crown = Crown {
        center: Vec3::new(0.0, 7.0, 0.0),
        radii: Vec3::splat(3.0),
    };
    // The understory's: cover cards in the wind without a crown, and still bark.
    let cover = FoliagePlant {
        height: 1.0,
        weights: WindWeights::Height,
        crown: None,
    };
    [WindWeights::Attribute, WindWeights::Height]
        .into_iter()
        .flat_map(|weights| {
            let plant = FoliagePlant {
                height: 10.0,
                weights,
                crown: Some(crown.volume()),
            };
            [
                foliage_material(&card, &plant, None),
                foliage_material(&bark, &plant, None),
            ]
        })
        .chain([
            material_for(Role::Cover, &card, &cover, None),
            material_for(Role::Wood, &bark, &cover, None),
            // The moss's mats, single-sided.
            material_for(
                Role::Mat,
                &StandardMaterial {
                    alpha_mode: AlphaMode::Mask(0.5),
                    ..StandardMaterial::default()
                },
                &cover,
                None,
            ),
        ])
        .collect()
}

pub use crate::transition::FAR_SHADOW_CASCADE;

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
    role: Role,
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
/// shadow casting through the same links.
fn link_levels(world: &mut World, model: Model, levels: &mut [Vec<LayerPart>]) {
    for level in 0..levels.len() {
        for i in 0..levels[level].len() {
            let part = levels[level][i];
            levels[level][i].shadow = crate::transition::link_part(
                world,
                part.mesh,
                levels,
                level,
                model.is_tree(),
                |parts| {
                    parts
                        .iter()
                        .find(|p| p.kit_material == part.kit_material)
                        .map(|p| p.mesh)
                },
            );
        }
    }
}

/// The kits in a [`World`]: every model's levels as meshes and foliage materials, uploaded once.
pub struct ForestLayer {
    // Indexed by the kit entry and its one-based individual. Missing slots
    // retain the same first-individual fallback as partially loaded kits.
    models: Vec<Vec<Option<LayerModel>>>,
    materials: Vec<LayerMaterial>,
    /// The scale of every switch distance (`worldgen_forest::lod_scale`).
    lod_scale: f32,
}

impl ForestLayer {
    /// Draws `kit`'s models, whose meshes it takes over (they go with [`Self::remove`]).
    pub fn new(world: &mut World, kit: ForestKit, bark: Bark, lod_scale: f32) -> Self {
        let mut layer = Self {
            models: worldgen_forest::ENTRIES
                .iter()
                .map(|entry| (0..=entry.individuals).map(|_| None).collect())
                .collect(),
            materials: Vec::new(),
            lod_scale,
        };
        layer.extend(world, kit, bark);
        layer
    }

    /// Draws `kit`'s models too, none of which it has yet: a page fetches a model when a chunk
    /// first grows it.
    pub fn extend(&mut self, world: &mut World, kit: ForestKit, bark: Bark) {
        let Self {
            models, materials, ..
        } = self;
        // Per model, level kind and kit material (its name and maps): the uploaded one.
        type Shared = (Model, bool, String, [Option<TextureId>; 3]);
        let mut shared: BTreeMap<Shared, usize> = BTreeMap::new();
        for (model, source) in kit.models {
            let Some(finest) = source.levels.first() else {
                continue;
            };
            let card = |p: &&render_engine_kits::ModelPart| {
                matches!(
                    p.standard.alpha_mode,
                    AlphaMode::Mask(_) | AlphaMode::AlphaToCoverage
                )
            };
            let cards = finest
                .parts
                .iter()
                .filter(card)
                .flat_map(|part| [&part.min, &part.max]);
            let role = model.role();
            // The crown its kit declares, else one round its cards; none without cards, and
            // none for ground cover or dead wood.
            let plant = FoliagePlant {
                crown: matches!(role, Role::Tree | Role::Bush)
                    .then(|| source.crown.or_else(|| Crown::around(cards)))
                    .flatten()
                    .map(Crown::volume),
                ..FoliagePlant::of(finest, finest)
            };
            let count = source.levels.len();
            let kit_name = model.entry().kit;
            // The kit's material names, the same on every level of a piece.
            let mut names: Vec<&str> = Vec::new();
            let mut levels: Vec<Vec<LayerPart>> = Vec::with_capacity(count);
            for (level, scene) in source.levels.iter().enumerate() {
                let mut parts = Vec::with_capacity(scene.parts.len());
                for part in &scene.parts {
                    // The last level is a hull and the trunk, beyond the detail's fade.
                    let detailed = level + 1 < count.max(2);
                    let base = part.standard;
                    let maps = [
                        base.base_color_texture,
                        base.normal_map_texture,
                        base.occlusion_texture,
                    ];
                    let key = (model, detailed, part.name.clone(), maps);
                    let index = *shared.entry(key).or_insert_with(|| {
                        let detail = bark.of(kit_name).filter(|_| detailed);
                        let id = world.add_material(&material_for(role, &base, &plant, detail));
                        materials.push(LayerMaterial {
                            id,
                            base,
                            plant,
                            kit: kit_name,
                            role,
                            detailed,
                        });
                        materials.len() - 1
                    });
                    let kit_material =
                        names
                            .iter()
                            .position(|n| *n == part.name)
                            .unwrap_or_else(|| {
                                names.push(&part.name);
                                names.len() - 1
                            });
                    parts.push(LayerPart {
                        mesh: part.mesh,
                        material: index,
                        kit_material,
                        shadow: ShadowCasting::ALL,
                    });
                }
                levels.push(parts);
            }
            link_levels(world, model, &mut levels);
            let entry = usize::from(model.entry);
            let individual = usize::from(model.individual);
            models[entry][individual] = Some(LayerModel {
                levels,
                switch: source.switch.clone(),
            });
        }
    }

    /// The model a plant of `model` draws: itself, else its entry's first individual, else none
    /// (its kit was not read, and the plant is not drawn).
    pub fn resolve(&self, model: Model) -> Option<Model> {
        self.lookup(model).map(|(resolved, _)| resolved)
    }

    fn lookup(&self, model: Model) -> Option<(Model, &LayerModel)> {
        let slots = self.models.get(usize::from(model.entry))?;
        let get = |m: Model| Some((m, slots.get(usize::from(m.individual))?.as_ref()?));
        get(model).or_else(|| get(model.first()))
    }

    /// Whether the layer draws `plant` (its kit was read).
    pub fn draws(&self, plant: &Plant) -> bool {
        self.resolve(plant.model).is_some()
    }

    /// Switches levels at the kits' distances times `lod_scale` (`worldgen_forest::lod_scale` of another
    /// quality profile) from the next update on.
    pub fn set_lod_scale(&mut self, lod_scale: f32) {
        self.lod_scale = lod_scale;
    }

    /// The models uploaded.
    pub fn models(&self) -> usize {
        self.models.iter().flatten().flatten().count()
    }

    /// Draws the bark with `bark`'s detail normals (they may arrive after the kits). Materials
    /// change in place, so shown plants take them too.
    pub fn set_bark(&mut self, world: &mut World, bark: Bark) {
        for m in &self.materials {
            if m.base.alpha_mode != AlphaMode::Opaque {
                continue;
            }
            let detail = bark.of(m.kit).filter(|_| m.detailed);
            world.set_material(m.id, &material_for(m.role, &m.base, &m.plant, detail));
        }
    }

    /// The level state `plant` is drawn at from `eye`.
    pub fn state(&self, plant: &Plant, eye: Vec3) -> Option<LevelState> {
        let (_, model) = self.lookup(plant.model)?;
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
        let Some((_, model)) = self.lookup(plant.model) else {
            return Vec::new();
        };
        let levels = &model.levels;
        state
            .draws()
            .filter_map(|(level, fade)| Some((levels.get(level)?, fade)))
            .flat_map(|(parts, fade)| {
                parts.iter().map(move |part| Instance {
                    mesh: part.mesh,
                    material: self.materials[part.material].id,
                    world_from_local: plant.world_from_local,
                    previous_world_from_local: None,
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
        for model in self.models.into_iter().flatten().flatten() {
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
    view: crate::transition::LodView,
    /// Per plant the layer draws, its state and instances.
    shown: Vec<(LevelState, u8, Vec<InstanceId>)>,
}

// A square stream boundary must never be the visible tree line. Disperse the
// last band by world position and finish before a chunk can be evicted. Use
// horizontal range so flying above a grove does not remove its crowns.
fn forest_cover(origin: Vec3, eye: Vec3) -> u8 {
    use worldgen_runtime::{ACTIVE_RADIUS, CHUNK_SIZE};
    let reach = ACTIVE_RADIUS as f32 * CHUNK_SIZE;
    let offset = origin - eye;
    let steps = worldgen_forest::FADE_STEPS;
    // Reject the outer square and accept the inscribed square before hypot.
    // Keep the original distance calculation throughout the transition band.
    let extent = offset.x.abs().max(offset.z.abs());
    if extent >= reach {
        return 0;
    }
    if extent < (reach - CHUNK_SIZE) * 0.7 {
        return steps;
    }
    let distance = offset.x.hypot(offset.z);
    if distance >= reach {
        return 0;
    }
    if distance < reach - CHUNK_SIZE {
        return steps;
    }
    let phase = (origin.x * 0.073 + origin.z * 0.041).sin();
    let end = reach - (1. + phase) * CHUNK_SIZE * 0.25;
    let t = ((end - distance) / (CHUNK_SIZE * 0.5)).clamp(0., 1.);
    (t * t * (3. - 2. * t) * f32::from(steps)).round() as u8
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
        if !self.view.changed(eye, layer.lod_scale) {
            return work;
        }
        for (i, plant) in plants.iter().enumerate() {
            let Some(state) = layer.state(plant, eye) else {
                continue;
            };
            let cover = forest_cover(plant.origin, eye);
            if self
                .shown
                .get(i)
                .is_some_and(|(shown, old, _)| *shown == state && *old == cover)
            {
                continue;
            }
            work.changed += 1;
            let mut instances = if cover == 0 {
                Vec::new()
            } else {
                layer.instances(plant, state)
            };
            for instance in &mut instances {
                instance.appearance.fade *=
                    f32::from(cover) / f32::from(worldgen_forest::FADE_STEPS);
            }
            match self.shown.get_mut(i) {
                Some((shown, old, handles)) => {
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
                    *old = cover;
                }
                None => {
                    let handles: Vec<InstanceId> = instances
                        .into_iter()
                        .map(|instance| world.add_instance(instance))
                        .collect();
                    work.edits += handles.len() as u32;
                    self.shown.push((state, cover, handles));
                }
            }
        }
        work
    }

    /// Removes every instance; returns the edits.
    pub fn clear(&mut self, world: &mut World) -> u32 {
        self.view.clear();
        let mut edits = 0;
        for (_, _, handles) in self.shown.drain(..) {
            for handle in handles {
                world.remove_instance(handle);
                edits += 1;
            }
        }
        edits
    }

    /// How many instances are shown.
    pub fn instances(&self) -> usize {
        self.shown.iter().map(|(_, _, handles)| handles.len()).sum()
    }

    /// The level states shown, per plant drawn.
    pub fn states(&self) -> impl Iterator<Item = LevelState> + '_ {
        self.shown
            .iter()
            .filter(|(_, _, handles)| !handles.is_empty())
            .map(|(state, _, _)| *state)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use glam::{Mat4, Vec2};
    use render_engine::{
        headless::Headless,
        material::BackFaceNormals,
        mesh::{MeshData, Shape},
    };
    use render_engine_kits::ModelPart;
    use worldgen_forest::{ENTRIES, FADE_BAND, KitName};

    /// A level of `parts` (mesh, material, glTF name) in `world`, as render-engine's kit reader
    /// adds one.
    fn level(world: &mut World, parts: &[(&MeshData, StandardMaterial, &str)]) -> KitScene {
        let parts: Vec<ModelPart> = parts
            .iter()
            .map(|(mesh, standard, name)| {
                let (min, max) = mesh
                    .positions
                    .iter()
                    .fold((Vec3::MAX, Vec3::MIN), |(lo, hi), p| {
                        (lo.min(*p), hi.max(*p))
                    });
                ModelPart {
                    mesh: world.add_mesh(mesh),
                    material: world.add_material(standard),
                    standard: *standard,
                    name: (*name).to_owned(),
                    wind_weights: !mesh.wind.is_empty(),
                    skin: None,
                    min,
                    max,
                }
            })
            .collect();
        let min = parts.iter().fold(Vec3::MAX, |lo, p| lo.min(p.min));
        let max = parts.iter().fold(Vec3::MIN, |hi, p| hi.max(p.max));
        KitScene {
            triangles: 0,
            parts,
            skins: Vec::new(),
            min,
            max,
        }
    }

    /// A kit of the first oak only: a trunk and a card crown per level, three levels.
    fn kit(world: &mut World) -> ForestKit {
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
        let bark = StandardMaterial {
            metallic: 0.0,
            ..StandardMaterial::default()
        };
        let leaves = StandardMaterial {
            metallic: 0.0,
            alpha_mode: AlphaMode::Mask(0.5),
            double_sided: true,
            ..StandardMaterial::default()
        };
        let full = [(&trunk, bark, "bark"), (&card, leaves, "leaves")];
        let model = KitModel {
            // The last level is the trunk alone, as the kits' shells are.
            levels: vec![
                level(world, &full),
                level(world, &full),
                level(world, &full[..1]),
            ],
            switch: vec![60.0, 200.0],
            crown: None,
        };
        ForestKit {
            models: BTreeMap::from([(
                Model {
                    entry: 0,
                    individual: 1,
                },
                model,
            )]),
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
    fn tree_line_fades_before_any_chunk_edge() {
        for origin in [Vec3::ZERO, Vec3::new(73., 2., -81.)] {
            let at = |d| forest_cover(origin, origin + Vec3::new(d, 500., 0.));
            assert_eq!(at(100.), worldgen_forest::FADE_STEPS);
            assert_eq!(at(192.), 0);
            // Inside the outer square but beyond circular range.
            assert_eq!(forest_cover(origin, origin + Vec3::new(145., 0., 145.)), 0);
            assert_eq!(
                forest_cover(origin, origin + Vec3::new(88., 0., 88.)),
                worldgen_forest::FADE_STEPS
            );
            let coverage: Vec<_> = (100..=192).map(|d| at(d as f32)).collect();
            assert!(
                coverage
                    .windows(2)
                    .all(|p| p[0] >= p[1] && p[0] - p[1] <= 1)
            );
        }
    }

    #[test]
    fn the_foliage_treatment_is_the_benchmarks() {
        let crown = Crown {
            center: Vec3::new(0.0, 6.0, 0.0),
            radii: Vec3::new(3.0, 2.5, 3.0),
        };
        let plant = FoliagePlant {
            height: 12.0,
            weights: WindWeights::Attribute,
            crown: Some(crown.volume()),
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
        // The cards shade by the crown: its normals, interior shade, sheen and rim.
        assert_eq!(card.foliage_volume, Some(crown.volume()));
        assert!(card.foliage_volume.unwrap().far_share > 0.0);
        let bark = foliage_material(&StandardMaterial::default(), &plant, None);
        assert_eq!(bark.alpha_mode, AlphaMode::Opaque);
        assert!(bark.detail_normal.is_none() && bark.moss.is_none());
        assert_eq!(bark.wind.unwrap().flutter, 0.03);
        // The hull, without bark detail, takes the whole crown (render-engine's preset gives
        // detailed bark inside it only the shade).
        assert_eq!(bark.foliage_volume, Some(crown.volume()));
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
        let first = kit(&mut world);
        let mut layer = ForestLayer::new(&mut world, first, Bark::default(), 1.0);
        // Without a declared crown, the cards' box (x −2..2, y 2..6, z 0) fits one.
        let fitted = Crown {
            center: Vec3::new(0.0, 4.0, 0.0),
            radii: Vec3::new(2.0, 2.0, 1e-3),
        };
        assert!(
            layer
                .materials
                .iter()
                .all(|m| m.plant.crown == Some(fitted.volume()))
        );
        // A declared one wins.
        let declared = Crown {
            center: Vec3::new(0.0, 5.0, 0.0),
            radii: Vec3::new(3.0, 2.0, 3.0),
        };
        let mut with_crown = kit(&mut world);
        with_crown
            .models
            .values_mut()
            .for_each(|m| m.crown = Some(declared));
        let other = ForestLayer::new(&mut world, with_crown, Bark::default(), 1.0);
        assert!(
            other
                .materials
                .iter()
                .all(|m| m.plant.crown == Some(declared.volume()))
        );
        other.remove(&mut world);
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
        // Clearing and changing quality both invalidate a stationary view.
        assert_eq!(shown.clear(&mut world), 4);
        assert_eq!(shown.update(&mut world, &layer, &plants, near).changed, 2);
        layer.set_lod_scale(0.05);
        assert_eq!(shown.update(&mut world, &layer, &plants, near).changed, 2);
        layer.set_lod_scale(1.0);
        assert_eq!(shown.update(&mut world, &layer, &plants, near).changed, 2);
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
        assert_eq!(
            near[0].shadow.proxies,
            [None, Some(next[0].mesh), shell, shell]
        );
        assert_eq!(next[0].shadow.proxies, [None, None, shell, shell]);
        assert_eq!(
            near[1].shadow.proxies,
            [None, Some(next[1].mesh), None, None]
        );
        assert_eq!(next[1].shadow.proxies, [None; 4]);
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
