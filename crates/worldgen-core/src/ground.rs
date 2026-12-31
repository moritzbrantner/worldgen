//! The drawn ground: the final surface levelled under the settlements' ways, with the colour,
//! wetness and texture layers of what covers it. Chunks, the far terrain's seams and the map
//! share it, so they agree where they meet.

use crate::{
    Biome, SettlementPlan, ShoreSample, SurfaceGradient, SurfaceSample, TerrainSurface,
    noise::smoothstep, settlements, surface::WaterMemo,
};

/// How far (m) either side of a vertex the levelled ground's slope is
/// measured: the finest lattice's step (#268), so the normal is the slope of
/// the drawn triangles round it at every level of detail that grows grass.
/// Finer (0.5 m before), it caught the 1 m shoulder at a way's edge as a bank
/// too steep for grass (to 38°), which the 2 m lattice draws at about 20°:
/// the grass thinned there and a pale band of ground showed along the
/// streets, in front of the houses that stand at them.
const LEVEL_PROBE: f32 = 2.0;

/// One vertex of the drawn ground: what a chunk's lattice and the far
/// terrain's seams along it both draw there (#266), so the two meshes meet.
pub(crate) struct GroundVertex {
    pub sample: SurfaceSample,
    pub gradient: SurfaceGradient,
    pub shore: ShoreSample,
    /// The ground's height and normal, levelled under the ways.
    pub height: f32,
    pub normal: [f32; 3],
    pub color: [f32; 3],
    /// How much of it a way's surface covers ([`SettlementPlan::surface_at`]).
    pub way: f32,
    /// The same under water: a ford, its gravel on the bed (#263).
    pub ford: f32,
    /// How much of it people keep bare ([`SettlementPlan::bare_at`]).
    pub bare: f32,
}

/// The drawn ground at `point` with the settlements' `plan` reaching it, if
/// any: the land's sample, levelled under the ways, its colour worn where
/// people keep it bare. On dry ground a way draws its own surface over it
/// (#266, `ChunkSnapshot::ways`).
pub(crate) fn ground_vertex(
    surface: &TerrainSurface,
    plan: Option<&SettlementPlan>,
    point: [f32; 2],
    memo: &mut WaterMemo,
) -> GroundVertex {
    let [x, z] = point;
    let sample = surface.sample_with(x, z, memo);
    let gradient = surface.gradient_with(x, z, memo);
    let shore = surface.shore_with(x, z, memo);
    let (worn_surface, way) = plan
        .and_then(|plan| plan.surface_at(point))
        .map_or((ROAD, 0.0), |(surface, share)| (surface, share));
    let ford = if sample.water.is_wet() { way } else { 0.0 };
    let house = plan.map_or(0.0, |plan| plan.house_bare(point));
    let bare = house.max(way);
    let (height, normal) = match plan {
        Some(plan) => levelled_ground(surface, plan, point, &sample, &gradient, &shore, memo),
        None => (sample.height, gradient.normal),
    };
    // Worn ground takes the colour of what wears it (#268): a way's or a bed's
    // surface, trodden earth round a house.
    let worn_color = if way >= house { worn_surface } else { ROAD }.color();
    let color = mix(
        shore_color(
            terrain_color(sample.height, gradient.slope, sample.biome),
            sample.height,
            sample.water_depth(),
            &shore,
        ),
        worn_color,
        worn(bare),
    );
    GroundVertex {
        sample,
        gradient,
        shore,
        height,
        normal,
        color,
        way,
        ford,
        bare,
    }
}

/// The ground at lattice vertex `point` where the settlements' ways level it
/// (#266, [`SettlementPlan::levelled`]): its height and normal. Not under
/// water nor on a bank within a metre of it, so fords and shores keep their
/// beds; elsewhere the land's (`sample`, `gradient`) where no way levels it.
/// The chunks and the far terrain's seams share it, so their vertices agree.
pub(crate) fn levelled_ground(
    surface: &TerrainSurface,
    plan: &SettlementPlan,
    point: [f32; 2],
    sample: &SurfaceSample,
    gradient: &SurfaceGradient,
    shore: &ShoreSample,
    memo: &mut WaterMemo,
) -> (f32, [f32; 3]) {
    let natural = (sample.height, gradient.normal);
    if sample.water.is_wet() {
        return natural;
    }
    let dry = smoothstep(0.3, 1.2, shore.bank_height(sample.height));
    if dry <= 0.0 {
        return natural;
    }
    let level = |p: [f32; 2], land: f32| land + (plan.levelled(p, land) - land) * dry;
    let height = level(point, sample.height);
    if height == sample.height {
        return natural;
    }
    let [x, z] = point;
    let mut at = |dx: f32, dz: f32| {
        let p = [x + dx, z + dz];
        level(p, surface.sample_with(p[0], p[1], memo).height)
    };
    let gx = (at(LEVEL_PROBE, 0.0) - at(-LEVEL_PROBE, 0.0)) / (2.0 * LEVEL_PROBE);
    let gz = (at(0.0, LEVEL_PROBE) - at(0.0, -LEVEL_PROBE)) / (2.0 * LEVEL_PROBE);
    let length = (gx * gx + 1.0 + gz * gz).sqrt();
    (height, [-gx / length, 1.0 / length, -gz / length])
}

/// The height of the drawn ground at `point`, [`ground_vertex`]'s (levelled under `plan`'s
/// ways), without the rest of the vertex.
pub(crate) fn drawn_height(
    surface: &TerrainSurface,
    plan: Option<&SettlementPlan>,
    point: [f32; 2],
    memo: &mut WaterMemo,
) -> f32 {
    let [x, z] = point;
    let Some(plan) = plan else {
        return surface.height_with(x, z, memo);
    };
    let sample = surface.sample_with(x, z, memo);
    if sample.water.is_wet() {
        return sample.height;
    }
    let shore = surface.shore_with(x, z, memo);
    let dry = smoothstep(0.3, 1.2, shore.bank_height(sample.height));
    if dry <= 0.0 {
        return sample.height;
    }
    sample.height + (plan.levelled(point, sample.height) - sample.height) * dry
}

/// What the ground round a house is worn to (#259, #268): trodden earth, in
/// its colour ([`settlements::WaySurface::color`]). A way's ground takes its
/// own surface's colour.
const ROAD: settlements::WaySurface = settlements::WaySurface::Earth;

/// How far worn ground takes its wearer's colour.
const ROAD_TINT: f32 = 0.85;

/// The share of bare ground (`ChunkSnapshot::bare`) from which it is
/// coloured as a road in full (#263): where the grass thins out at a road's
/// verge, round a house's walls and on its path, the ground under it is
/// already trodden earth, not the pale green of grass-coloured ground
/// without its blades.
const WORN_FULL: f32 = 0.6;

/// How far ground kept `bare` (0 to 1) takes [`ROAD`]'s colour.
fn worn(bare: f32) -> f32 {
    ROAD_TINT * smoothstep(0.0, WORN_FULL, bare)
}

/// How much of a road's ground is gravel in the ground's layers.
pub(crate) const ROAD_GRAVEL: f32 = 0.9;

/// Exposed gravel along the waterline and on shallow beds (#124).
const GRAVEL: [f32; 3] = [0.40, 0.37, 0.31];

/// Silt on the deeper bed.
const SILT: [f32; 3] = [0.30, 0.27, 0.20];

/// Earth where the grass thins out on a slope: the hue of the soil in the ground's textures.
const EARTH: [f32; 3] = [0.31, 0.26, 0.16];
/// Rock on steep slopes and the heights, and snow above it.
const ROCK: [f32; 3] = [0.39, 0.38, 0.34];
const SNOW: [f32; 3] = [0.72, 0.73, 0.70];
/// The height from which the ground is bare rock (m), pale as the snow above it.
pub const ROCK_LINE: f32 = 8.0;
/// The height from which it is snow (m).
const SNOW_LINE: f32 = 12.0;

pub(crate) fn mix(a: [f32; 3], b: [f32; 3], t: f32) -> [f32; 3] {
    [0, 1, 2].map(|i| a[i] + (b[i] - a[i]) * t)
}

/// How wet the ground is at a vertex (#127): soaked under water, and on a bank
/// near water up to a metre above its level, where [`shore_color`] lays wet
/// gravel and darkens the ground.
pub(crate) fn bank_wetness(height: f32, water_depth: f32, shore: &ShoreSample) -> f32 {
    if water_depth > 0.0 {
        return 1.0;
    }
    smoothstep(4.0, 0.5, shore.outside) * smoothstep(1.0, 0.1, height - shore.level)
}

/// What the ground at a vertex is made of besides soil and grass (#127), each
/// in `0..=1`: exposed rock, as much as [`terrain_color`] paints
/// ([`exposed_rock`]), and bank gravel where [`shore_color`] lays gravel (the
/// bed, the waterline), each softened across its
/// threshold so the textures blend.
pub(crate) fn ground_layers(
    height: f32,
    slope: f32,
    water_depth: f32,
    shore: &ShoreSample,
) -> [f32; 2] {
    if water_depth > 0.0 {
        return [0.0, 1.0];
    }
    let rock = exposed_rock(height, slope);
    let near = smoothstep(4.0, 0.5, shore.outside);
    let gravel = smoothstep(0.5, 0.05, height - shore.level) * near;
    [rock * (1.0 - gravel), gravel]
}

/// The ground's colour where it meets water (#124): the bed is silt, turning
/// to gravel as it shallows; above the waterline a gravel margin, then wet,
/// darker soil, both fading within a few metres of the water.
pub(crate) fn shore_color(
    color: [f32; 3],
    height: f32,
    water_depth: f32,
    shore: &ShoreSample,
) -> [f32; 3] {
    if water_depth > 0.0 {
        return mix(SILT, GRAVEL, smoothstep(1.2, 0.2, water_depth));
    }
    let near = smoothstep(4.0, 0.5, shore.outside);
    if near <= 0.0 {
        return color;
    }
    let above = height - shore.level;
    let gravel = smoothstep(0.35, 0.05, above) * near;
    let wet = smoothstep(0.8, 0.25, above) * near * (1.0 - gravel);
    mix(color, GRAVEL, gravel).map(|channel| channel * (1.0 - 0.4 * wet))
}

/// How much of the ground is bare rock: all of it on steep slopes and the heights.
fn exposed_rock(height: f32, slope: f32) -> f32 {
    smoothstep(1.0, 1.4, slope).max(smoothstep(7.0, 8.5, height))
}

pub(crate) fn terrain_color(height: f32, slope: f32, biome: Biome) -> [f32; 3] {
    ground_color(height, slope, biome_ground_color(biome))
}

/// The ground's colour where its biome is `covered`: earth on slopes, over the range on which the
/// meadow's grasses thin out (`scatter::settings`), then rock, there and on the heights, and snow
/// on top. Beaches follow local shore distance.
pub(crate) fn ground_color(height: f32, slope: f32, covered: [f32; 3]) -> [f32; 3] {
    if height > SNOW_LINE {
        return SNOW;
    }
    let earth = mix(covered, EARTH, smoothstep(0.7, 1.1, slope));
    mix(earth, ROCK, exposed_rock(height, slope))
}

/// The greens keep to the hue of the meadow's grass (render-engine's `GrassSpecies::ground_color`),
/// which stands on them: with more blue, ground without grass came out minty over its brown texture.
fn biome_ground_color(biome: Biome) -> [f32; 3] {
    match biome {
        Biome::Plains => [0.32, 0.48, 0.17],
        Biome::Forest => [0.17, 0.33, 0.11],
        Biome::Drylands => [0.55, 0.42, 0.18],
        Biome::Alpine => [0.36, 0.38, 0.34],
        Biome::Tundra => [0.42, 0.50, 0.34],
    }
}
