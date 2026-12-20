use super::*;

/// A lattice chunk: positions of `surface`, upright normals, one biome,
/// moist ground and water where `water` says.
struct Lattice {
    coord: [i32; 2],
    size: f32,
    resolution: u32,
    positions: Vec<f32>,
    normals: Vec<f32>,
    biomes: Vec<u8>,
    moistures: Vec<f32>,
    water_depths: Vec<f32>,
    /// Empty (dry) unless a test sets it.
    wetness: Vec<f32>,
    /// Empty (open sky) unless a test sets it.
    shade: Vec<f32>,
}

impl Lattice {
    fn new(
        coord: [i32; 2],
        resolution: u32,
        surface: impl Fn(f32, f32) -> f32,
        water: impl Fn(f32, f32) -> f32,
    ) -> Self {
        let size = 64.0;
        let side = resolution as usize + 1;
        let step = size / resolution as f32;
        let mut lattice = Self {
            coord,
            size,
            resolution,
            positions: Vec::new(),
            normals: Vec::new(),
            biomes: vec![0; side * side],
            moistures: vec![0.6; side * side],
            water_depths: Vec::new(),
            wetness: Vec::new(),
            shade: Vec::new(),
        };
        for row in 0..side {
            for column in 0..side {
                let x = coord[0] as f32 * size - size * 0.5 + column as f32 * step;
                let z = coord[1] as f32 * size - size * 0.5 + row as f32 * step;
                lattice.positions.extend([x, surface(x, z), z]);
                lattice.normals.extend([0.0, 1.0, 0.0]);
                lattice.water_depths.push(water(x, z));
            }
        }
        lattice
    }

    fn flat(coord: [i32; 2], resolution: u32) -> Self {
        Self::new(coord, resolution, |_, _| 2.0, |_, _| 0.0)
    }

    fn source(&self) -> Source<'_> {
        Source {
            coord: self.coord,
            size: self.size,
            resolution: self.resolution,
            positions: &self.positions,
            normals: &self.normals,
            biomes: &self.biomes,
            moistures: &self.moistures,
            water_depths: &self.water_depths,
            wetness: &self.wetness,
            shade: &self.shade,
            clearings: &[],
            tended: &[],
            flowers: &[],
            bare: &[],
        }
    }
}

#[test]
fn hashes_match_grass_labs_typescript() {
    // `cellHash` in apps/web-three's tests gives the same values.
    let expected = [
        ((0, 0, 1), 0.427_846_25),
        ((3, -7, 1), 0.152_79),
        ((-120, 64, 6), 0.788_990_3),
    ];
    for ((ix, iz, stream), value) in expected {
        assert!(
            (cell_hash(ix, iz, stream) - value).abs() < 1e-6,
            "{ix} {iz} {stream}: {}",
            cell_hash(ix, iz, stream)
        );
    }
}

#[test]
fn placement_is_deterministic_and_lod_independent() {
    let fine = place(&Lattice::flat([1, -2], 32).source());
    assert_eq!(fine, place(&Lattice::flat([1, -2], 32).source()));
    assert!(fine.len() > 1000, "{} patches", fine.len());
    // The same cells at another lattice step: the same patches, ranks to
    // rounding (the coverage is interpolated over other corners).
    let coarse = place(&Lattice::flat([1, -2], 16).source());
    assert_eq!(fine.len(), coarse.len());
    for (fine, coarse) in fine.iter().zip(&coarse) {
        assert!((fine.rank - coarse.rank).abs() < 1e-5);
        assert_eq!(
            Patch { rank: 0.0, ..*fine },
            Patch {
                rank: 0.0,
                ..*coarse
            }
        );
    }
    // Coarse previews carry none.
    assert!(place(&Lattice::flat([1, -2], 8).source()).is_empty());
}

#[test]
fn patches_stay_in_their_chunk_and_on_the_drawn_triangles() {
    let surface = |x: f32, z: f32| (x * 0.31).sin() * 3.0 + (z * 0.17).cos() * 2.0;
    let lattice = Lattice::new([0, 0], 16, surface, |_, _| 0.0);
    let patches = place(&lattice.source());
    let step = 64.0 / 16.0;
    for patch in &patches {
        let [x, y, z] = patch.position;
        assert!((-32.0..32.0).contains(&x) && (-32.0..32.0).contains(&z));
        // The drawn triangle's plane through its corners.
        let (column, row) = (((x + 32.0) / step).floor(), ((z + 32.0) / step).floor());
        let (u, v) = ((x + 32.0) / step - column, (z + 32.0) / step - row);
        let corner =
            |dc: f32, dr: f32| surface((column + dc) * step - 32.0, (row + dr) * step - 32.0);
        let drawn = if u + v <= 1.0 {
            corner(0.0, 0.0)
                + (corner(1.0, 0.0) - corner(0.0, 0.0)) * u
                + (corner(0.0, 1.0) - corner(0.0, 0.0)) * v
        } else {
            corner(1.0, 1.0)
                + (corner(0.0, 1.0) - corner(1.0, 1.0)) * (1.0 - u)
                + (corner(1.0, 0.0) - corner(1.0, 1.0)) * (1.0 - v)
        };
        assert!((drawn - y).abs() < 1e-3, "{drawn} vs {y}");
        assert!(patch.slope.iter().all(|g| g.abs() <= 0.75));
        assert!((0.0..1.0).contains(&patch.rank));
        assert!((0.8..=1.25).contains(&patch.scale));
    }
}

#[test]
fn water_and_steep_ground_stay_clear_and_banks_grow_tall_grass() {
    // A river along x = 0: 6 m wide under water.
    let lattice = Lattice::new(
        [0, 0],
        32,
        |_, _| 2.0,
        |x, _| if x.abs() <= 3.0 { 1.0 } else { 0.0 },
    );
    let patches = place(&lattice.source());
    assert!(!patches.is_empty());
    let step = 2.0;
    for patch in &patches {
        let x = patch.position[0];
        // Nothing stands in the cells whose corners are mostly under water.
        assert!(x.abs() > 3.0, "patch at x = {x}");
    }
    // Cells with a corner under water (|x| < 4) are banks.
    let banks: Vec<_> = patches
        .iter()
        .filter(|patch| patch.position[0].abs() < 3.0 + step * 0.5)
        .collect();
    assert!(!banks.is_empty());
    assert!(
        banks
            .iter()
            .all(|patch| matches!(patch.species, Species::GrassTall | Species::GrassClump))
    );

    let mut steep = Lattice::flat([0, 0], 32);
    for normal in steep.normals.chunks_mut(3) {
        // 45° everywhere.
        normal.copy_from_slice(&[0.0, 0.707, 0.707]);
    }
    assert!(place(&steep.source()).is_empty());
}

#[test]
fn biomes_choose_species_and_tint() {
    let mut dry = Lattice::flat([2, 2], 32);
    dry.biomes.fill(2);
    let patches = place(&dry.source());
    assert!(!patches.is_empty());
    assert!(patches.iter().all(|patch| patch.tint == 2));
    let dry_grass = patches
        .iter()
        .filter(|patch| patch.species == Species::GrassDry)
        .count();
    assert!(
        dry_grass * 2 > patches.len(),
        "{dry_grass} of {}",
        patches.len()
    );
    // Sparser than the plains.
    assert!(patches.len() * 2 < place(&Lattice::flat([2, 2], 32).source()).len());
    // Plains bloom somewhere.
    let mut flowers = 0;
    for x in -3..3 {
        flowers += place(&Lattice::flat([x, 0], 32).source())
            .iter()
            .filter(|patch| patch.species >= Species::FlowersYellow)
            .count();
    }
    assert!(flowers > 0);
}

#[test]
fn tiles_partition_patches_by_rank() {
    let patches = place(&Lattice::flat([0, 1], 32).source());
    let chunk = MeadowChunk::new(patches.iter().rev().copied());
    assert_eq!(chunk, MeadowChunk::new(patches.iter().copied()));
    assert_eq!(chunk.patches(), patches.len());
    assert_eq!(chunk.tiles.len(), 16);
    for tile in &chunk.tiles {
        for group in &tile.groups {
            assert!(group.patches.is_sorted_by(|a, b| a.rank <= b.rank));
            for patch in &group.patches {
                let [x, y, z] = patch.position;
                assert!((tile.min[0]..tile.max[0]).contains(&x));
                assert!((tile.min[2]..tile.max[2]).contains(&z));
                assert!((tile.min[1]..=tile.max[1]).contains(&y));
                assert_eq!((patch.species, patch.tint), (group.species, group.tint));
            }
            // Fractions keep prefixes.
            assert_eq!(group.shown(0.0), 0);
            assert_eq!(group.shown(1.0), group.patches.len());
            let half = group.shown(0.5);
            assert!(group.patches[..half].iter().all(|p| p.rank < 0.5));
        }
    }
    assert_eq!(MeadowChunk::from_packed(&pack(&patches)), chunk);
}

#[test]
fn fields_nest_and_thin_smoothly() {
    let ladder = Quality::High.ladder();
    let mut last = f32::INFINITY;
    let mut distance = 0.0;
    while distance < 80.0 {
        let fraction = ladder.fraction(distance);
        assert!(fraction <= last + 1e-6, "grew at {distance}");
        assert!(
            last == f32::INFINITY || last - fraction < 0.05,
            "jumped at {distance}"
        );
        last = fraction;
        distance += 0.25;
    }
    assert_eq!(ladder.fraction(0.0), 1.0);
    assert_eq!(ladder.fraction(KIT_MAX_DISTANCE + 7.0), 0.0);
    // Grass Lab's fields: the same values in apps/web-three's tests.
    for (distance, expected) in [
        (0.0, 1.0),
        (21.0, 0.725),
        (30.0, 0.45),
        (42.0, 0.315),
        (50.0, 0.18),
    ] {
        let fraction = visible_fraction(distance, 60.0, 12.0);
        assert!((fraction - expected).abs() < 1e-6, "{distance}: {fraction}");
    }
    // Each rung draws less and nearer than the next.
    for pair in Quality::ALL.windows(2) {
        let (lower, higher) = (pair[0].ladder(), pair[1].ladder());
        assert!(lower.density < higher.density && lower.coverage < higher.coverage);
        assert!(lower.detail < higher.detail);
        for distance in [0.0, 10.0, 25.0, 40.0] {
            assert!(lower.fraction(distance) <= higher.fraction(distance));
        }
    }
}

#[test]
fn tile_distance_measures_to_the_box() {
    let tile = Tile {
        min: [0.0, 1.0, 0.0],
        max: [16.0, 3.0, 16.0],
        groups: Vec::new(),
    };
    assert_eq!(tile.distance([8.0, 2.0, 8.0]), 0.0);
    assert_eq!(tile.distance([-3.0, 2.0, 8.0]), 3.0);
    assert_eq!(tile.distance([20.0, 6.0, 8.0]), 5.0);
}

#[test]
fn the_model_matrix_roots_and_shears_a_patch() {
    let patch = Patch {
        position: [10.0, 4.0, -3.0],
        yaw: 0.7,
        scale: 1.2,
        slope: [0.3, -0.2],
        rank: 0.1,
        species: Species::GrassShort,
        tint: 0,
    };
    let m = glam::Mat4::from_cols_array(&patch.world_from_local());
    assert_eq!(
        m.transform_point3(glam::Vec3::ZERO),
        glam::Vec3::new(10.0, 4.0, -3.0)
    );
    // A card's top stays straight above its foot.
    let up = m.transform_vector3(glam::Vec3::Y);
    assert!(up.x.abs() < 1e-6 && up.z.abs() < 1e-6 && (up.y - 1.2).abs() < 1e-6);
    // A foot out on the ground follows the slope.
    let foot = m.transform_point3(glam::Vec3::new(0.5, 0.0, 0.25));
    let expected = 4.0 + 0.3 * (foot.x - 10.0) - 0.2 * (foot.z + 3.0);
    assert!((foot.y - expected).abs() < 1e-5);
    // The turn is three's and glam's rotation about +Y.
    let turned = glam::Mat4::from_scale_rotation_translation(
        glam::Vec3::splat(1.2),
        glam::Quat::from_rotation_y(0.7),
        glam::Vec3::ZERO,
    );
    let flat = Patch {
        slope: [0.0, 0.0],
        position: [0.0; 3],
        ..patch
    };
    assert!(glam::Mat4::from_cols_array(&flat.world_from_local()).abs_diff_eq(turned, 1e-6));
}

#[test]
fn grass_fields_follow_the_ecology_and_agree_on_shared_borders() {
    use crate::field::{FieldSpecies, grass_field};
    // A river along x = 0, crossing the border between chunks (0, 0) and
    // (1, 0) nowhere, and one along z = 32 through both chunks' shared edge.
    let water = |x: f32, z: f32| {
        if x.abs() < 3.0 || (z - 32.0).abs() < 2.0 {
            1.0
        } else {
            0.0
        }
    };
    let surface = |x: f32, z: f32| (x * 0.11).sin() + (z * 0.07).cos();
    let a = Lattice::new([0, 0], 32, surface, water);
    let b = Lattice::new([0, 1], 32, surface, water);
    let (fa, fb) = (
        grass_field(&a.source()).unwrap(),
        grass_field(&b.source()).unwrap(),
    );
    assert_eq!(fa, grass_field(&a.source()).unwrap());
    assert_eq!((fa.samples, fa.origin, fa.size), (33, [-32.0, -32.0], 64.0));
    assert_eq!(fa.heights[0], surface(-32.0, -32.0));
    // Chunk b's first row is chunk a's last: the same heights and coverage.
    let n = 33;
    for column in 0..n {
        assert_eq!(fa.heights[(n - 1) * n + column], fb.heights[column]);
        assert_eq!(fa.coverage[(n - 1) * n + column], fb.coverage[column]);
    }
    let at = |field: &crate::field::GrassField, x: f32, z: f32| {
        let step = field.size / (field.samples - 1) as f32;
        let column = ((x - field.origin[0]) / step).round() as usize;
        let row = ((z - field.origin[1]) / step).round() as usize;
        field.coverage[row * field.samples as usize + column]
    };
    // Under water nothing; beside it bank grass; out on the plains (biome
    // 0) plains grass and a little dry grass.
    assert_eq!(at(&fa, 0.0, -10.0), [0; crate::field::SPECIES]);
    assert!(at(&fa, 4.0, -10.0)[FieldSpecies::Bank as usize] > 100);
    // Banks fade out within 6 m of the water.
    assert_eq!(at(&fa, 10.0, -10.0)[FieldSpecies::Bank as usize], 0);
    let plains = at(&fa, -20.0, -10.0);
    assert!(plains[FieldSpecies::Plains as usize] > 60, "{plains:?}");
    assert_eq!(plains[FieldSpecies::Short as usize], 0);
    assert_eq!(plains[FieldSpecies::Bank as usize], 0);
    // Beside the river on the shared edge, the bank grows on both sides.
    assert!(at(&fa, -20.0, 30.0)[FieldSpecies::Bank as usize] > 100);
    assert!(at(&fb, -20.0, 34.0)[FieldSpecies::Bank as usize] > 100);
    // Coarse previews carry none.
    assert!(grass_field(&Lattice::flat([0, 0], 8).source()).is_none());
    // The browser's lanes rebuild it from the cover and the lattice (#156).
    use crate::field::{GrassField, grass_cover, grows_field};
    let source = a.source();
    let cover = grass_cover(&source);
    assert!(grows_field(&source, &cover));
    assert_eq!(
        GrassField::on_lattice(
            source.coord,
            source.size,
            source.resolution,
            &a.positions,
            cover
        ),
        fa
    );
    let coarse = Lattice::flat([0, 0], 8);
    let coarse = coarse.source();
    assert!(!grows_field(&coarse, &grass_cover(&coarse)));
}

#[test]
fn grass_fields_keep_steep_ground_clear_and_split_biomes() {
    use crate::field::{FieldSpecies, grass_field};
    let mut forest = Lattice::flat([0, 0], 16);
    forest.biomes.fill(1);
    let field = grass_field(&forest.source()).unwrap();
    assert!(
        field
            .coverage
            .iter()
            .all(|c| c[FieldSpecies::Plains as usize] < c[FieldSpecies::Short as usize])
    );
    let mut steep = Lattice::flat([0, 0], 16);
    for normal in steep.normals.chunks_mut(3) {
        normal.copy_from_slice(&[0.7, 0.71, 0.0]);
    }
    assert!(grass_field(&steep.source()).is_none());
}

#[test]
fn no_grass_grows_in_a_buildings_clearing() {
    let lattice = Lattice::flat([1, -2], 32);
    let open = place(&lattice.source());
    // A turned clearing in the chunk's middle (chunk [1, -2] spans x 32..96,
    // z -160..-96 at 64 m).
    let clearings = [[64.0, -128.0, 8.0, 6.0, 0.6]];
    let source = Source {
        clearings: &clearings,
        ..lattice.source()
    };
    let cleared = place(&source);
    assert!(cleared.len() < open.len());
    assert!(
        cleared
            .iter()
            .all(|p| !source.cleared(p.position[0], p.position[2]))
    );
    assert!(
        open.iter()
            .any(|p| source.cleared(p.position[0], p.position[2]))
    );
    // The grass field's cover is bare there too.
    let cover = crate::field::grass_cover(&source);
    for (vertex, shares) in cover.iter().enumerate() {
        let [x, z] = [0, 2].map(|k| lattice.positions[vertex * 3 + k]);
        if source.cleared(x, z) {
            assert_eq!(*shares, [0; crate::field::SPECIES], "{x} {z}");
        }
    }
}

#[test]
fn grass_fields_close_into_a_sward_and_thin_where_the_ecology_says() {
    use crate::field::{FieldSpecies, grass_cover};
    // Open, flat, moist plains: a sward, whatever the stands.
    let open = Lattice::flat([0, 0], 32);
    let total =
        |cover: &crate::field::Cover| cover.iter().map(|&c| f32::from(c)).sum::<f32>() / 255.0;
    let plains = grass_cover(&open.source());
    assert!(plains.iter().all(|c| total(c) > 0.95), "{:?}", plains[100]);
    // The forest floor in the open and under a light crown: its short grass
    // nearly whole. Under a deep shade: clumps.
    let mut forest = Lattice::flat([0, 0], 32);
    forest.biomes.fill(1);
    let side = 33;
    forest.shade = vec![0.0; side * side];
    let (light, deep) = (10 * side + 10, 20 * side + 20);
    forest.shade[light] = 0.35;
    forest.shade[deep] = 0.9;
    let floor = grass_cover(&forest.source());
    let short = |vertex: usize| f32::from(floor[vertex][FieldSpecies::Short as usize]) / 255.0;
    assert!(
        short(5 * side + 5) > 0.85 && short(light) > 0.85,
        "{}",
        short(light)
    );
    assert!((0.05..0.4).contains(&short(deep)), "{}", short(deep));
    // Thin, dry soil: clumps, not a sward.
    let mut dry = Lattice::flat([0, 0], 32);
    dry.moistures.fill(-0.5);
    assert!(grass_cover(&dry.source()).iter().all(|c| total(c) < 0.5));
    // Steeper ground thins to clumps, then bare.
    let mut slope = Lattice::flat([0, 0], 32);
    for (normal, upright) in slope
        .normals
        .chunks_mut(3)
        .zip([0.97, 0.85, 0.7].iter().cycle())
    {
        normal[1] = *upright;
    }
    let sloped = grass_cover(&slope.source());
    let at = |vertex: usize| total(&sloped[vertex]);
    assert!(at(0) > 0.95 && at(1) < 0.75 && at(1) > 0.2 && at(2) == 0.0);
    // The wet margin by the water stays bare, banks included.
    let mut margin = Lattice::new(
        [0, 0],
        32,
        |_, _| 2.0,
        |x, _| f32::from(u8::from(x < -20.0)),
    );
    margin.wetness = margin
        .positions
        .chunks(3)
        .map(|p| {
            if p[0] < -20.0 {
                1.0
            } else {
                (1.0 - (p[0] + 20.0) / 4.0).max(0.0)
            }
        })
        .collect();
    let banks = grass_cover(&margin.source());
    let column = |x: f32| (x + 32.0) as usize / 2;
    let row = 16 * side;
    assert_eq!(banks[row + column(-20.0)], [0; crate::field::SPECIES]);
    assert_eq!(banks[row + column(-22.0)], [0; crate::field::SPECIES]);
    assert!(banks[row + column(-18.0)][FieldSpecies::Bank as usize] > 50);
    // Rock above 8 m keeps tufts; the pale rock above 12 m none.
    let rock = |height: f32| {
        let lattice = Lattice::new([0, 0], 32, move |_, _| height, |_, _| 0.0);
        grass_cover(&lattice.source())
    };
    assert!(rock(10.0).iter().all(|c| total(c) > 0.05 && total(c) < 0.4));
    assert!(rock(13.0).iter().all(|c| *c == [0; crate::field::SPECIES]));
}

/// The mean [`bloom`] over a lattice's vertices.
fn mean_bloom(source: &Source) -> f32 {
    let vertices = source.positions.len() / 3;
    (0..vertices).map(|v| bloom(source, v)).sum::<f32>() / vertices as f32
}

#[test]
fn meadows_bloom_in_patches_more_by_forests_and_houses() {
    // Open plains bloom in patches: some vertices fully, many not at all.
    let mut open = Vec::new();
    for x in -4..4 {
        let lattice = Lattice::flat([x, 3], 32);
        let source = lattice.source();
        open.extend((0..source.positions.len() / 3).map(|v| bloom(&source, v)));
    }
    let full = open.iter().filter(|&&b| b > 0.9).count() as f32 / open.len() as f32;
    let none = open.iter().filter(|&&b| b == 0.0).count() as f32 / open.len() as f32;
    assert!(
        (0.05..0.4).contains(&full) && none > 0.4,
        "{full} full, {none} none"
    );
    let plains = open.iter().sum::<f32>() / open.len() as f32;
    // A forest edge's light shade blooms more; the forest's gloom not at all.
    let mut edge = Lattice::flat([0, 3], 32);
    edge.shade = vec![0.25; edge.biomes.len()];
    let mut gloom = Lattice::flat([0, 3], 32);
    gloom.shade = vec![0.8; gloom.biomes.len()];
    let open_here = mean_bloom(&Lattice::flat([0, 3], 32).source());
    assert!(mean_bloom(&edge.source()) > open_here + 0.1, "{plains}");
    assert_eq!(mean_bloom(&gloom.source()), 0.0);
    // Round a house's clearing, more than in the open; in it, nothing.
    let lattice = Lattice::flat([1, -2], 32);
    let clearings = [[64.0, -128.0, 6.0, 5.0, 0.6]];
    let house = Source {
        clearings: &clearings,
        ..lattice.source()
    };
    let near = |source: &Source| {
        let (mut sum, mut n) = (0.0, 0);
        for v in 0..source.positions.len() / 3 {
            let [x, z] = [0, 2].map(|k| source.positions[v * 3 + k]);
            if (x - 64.0).abs() < 16.0 && (z + 128.0).abs() < 15.0 {
                sum += bloom(source, v);
                n += 1;
            }
            if house.cleared(x, z) {
                assert_eq!(bloom(&house, v), 0.0);
            }
        }
        sum / n as f32
    };
    assert!(near(&house) > near(&lattice.source()) + 0.1);
    // Never in the forest's biome, under water, on rock or on steep ground.
    let mut forest = Lattice::flat([0, 3], 32);
    forest.biomes.fill(1);
    assert_eq!(mean_bloom(&forest.source()), 0.0);
    let wet = Lattice::new([0, 3], 32, |_, _| 2.0, |_, _| 0.5);
    assert_eq!(mean_bloom(&wet.source()), 0.0);
    let rock = Lattice::new([0, 3], 32, |_, _| 11.0, |_, _| 0.0);
    assert_eq!(mean_bloom(&rock.source()), 0.0);
    let mut steep = Lattice::flat([0, 3], 32);
    for normal in steep.normals.chunks_exact_mut(3) {
        normal.copy_from_slice(&[0.7, 0.71, 0.0]);
    }
    assert_eq!(mean_bloom(&steep.source()), 0.0);
}

#[test]
fn blooming_meadows_grow_flowers_over_a_short_sward() {
    use crate::field::{FieldSpecies, grass_cover};
    let (mut blooming, mut flowers_in_bloom, mut flowers_elsewhere, mut elsewhere) = (0, 0, 0, 0);
    for x in -4..4 {
        let lattice = Lattice::flat([x, 3], 32);
        let source = lattice.source();
        let cover = grass_cover(&source);
        for (vertex, shares) in cover.iter().enumerate() {
            let b = bloom(&source, vertex);
            let [plains, short] =
                [FieldSpecies::Plains, FieldSpecies::Short].map(|s| f32::from(shares[s as usize]));
            if b > 0.9 {
                // The tall plains grass gives way to a short sward.
                assert!(short > 2.0 * plains, "{shares:?} at bloom {b}");
                blooming += 1;
            } else if b == 0.0 {
                assert_eq!(short, 0.0);
            }
        }
        // The kit's flower clusters gather where the meadow blooms.
        let side = 33;
        for patch in place(&source) {
            let [px, _, pz] = patch.position;
            let column = ((px - (x as f32 * 64.0 - 32.0)) / 2.0).round() as usize;
            let row = ((pz - (3.0 * 64.0 - 32.0)) / 2.0).round() as usize;
            let b = bloom(&source, row.min(32) * side + column.min(32));
            let flower = patch.species.is_flower();
            if b > 0.7 {
                flowers_in_bloom += usize::from(flower);
            } else if b < 0.05 {
                flowers_elsewhere += usize::from(flower);
                elsewhere += 1;
            }
        }
    }
    assert!(blooming > 100, "{blooming}");
    assert!(flowers_in_bloom > 1000, "{flowers_in_bloom}");
    assert!(
        flowers_elsewhere * 50 < elsewhere,
        "{flowers_elsewhere} of {elsewhere}"
    );
}

#[test]
fn tended_ground_grows_a_mown_lawn_fading_into_the_meadow() {
    use crate::field::{FieldSpecies, SPECIES, grass_cover};
    // Tended in full within 12 m of x = 32, the border between chunks (0, 0) and (1, 0), fading
    // out over the next 6 m: a function of the world position, as worldgen-core's layer is.
    let tend = |x: f32| {
        let beyond = ((x - 32.0).abs() - 12.0) / 6.0;
        (255.0 * (1.0 - beyond.clamp(0.0, 1.0))).round() as u8
    };
    let layer = |lattice: &Lattice| -> Vec<u8> {
        lattice
            .positions
            .chunks_exact(3)
            .map(|p| tend(p[0]))
            .collect()
    };
    let (a, b) = (Lattice::flat([0, 0], 32), Lattice::flat([1, 0], 32));
    let (ta, tb) = (layer(&a), layer(&b));
    let sa = Source {
        tended: &ta,
        bare: &[],
        ..a.source()
    };
    let sb = Source {
        tended: &tb,
        bare: &[],
        ..b.source()
    };
    let (ca, cb) = (grass_cover(&sa), grass_cover(&sb));
    assert_eq!(ca, grass_cover(&sa));
    // Chunk b's first column is chunk a's last: the same cover.
    for row in 0..33 {
        assert_eq!(ca[row * 33 + 32], cb[row * 33]);
    }
    let wild = grass_cover(&a.source());
    let lawn = FieldSpecies::Lawn as usize;
    let (mut full, mut edge) = (0, 0);
    for (vertex, (cover, wild)) in ca.iter().zip(&wild).enumerate() {
        assert_eq!(wild[lawn], 0, "no lawn on wild ground");
        match ta[vertex] {
            // Untended ground grows the wild meadow as before.
            0 => assert_eq!(cover, wild),
            // Tended ground a mown lawn alone, and nothing blooms there.
            255 => {
                full += 1;
                assert_eq!(cover[lawn], 255);
                assert!(cover[..lawn].iter().all(|&c| c == 0), "{cover:?}");
                assert_eq!(bloom(&sa, vertex), 0.0);
            }
            // The edge hands the lawn over to the meadow.
            tended => {
                edge += 1;
                assert_eq!(cover[lawn], tended);
                let meadow: u32 = cover[..lawn].iter().map(|&c| u32::from(c)).sum();
                let before: u32 = wild[..lawn].iter().map(|&c| u32::from(c)).sum();
                assert!(
                    meadow < before && (meadow > 0 || before == 0),
                    "{cover:?} {wild:?}"
                );
            }
        }
    }
    assert!(full > 100 && edge > 30, "{full} full, {edge} at the edge");
    // The kit's flowers keep off the lawn.
    for patch in place(&sa) {
        if tend(patch.position[0]) == 255 {
            assert!(!patch.species.is_flower(), "{patch:?}");
        }
    }
    // The clearing stays bare, however tended.
    let clearings = [[24.0, 0.0, 4.0, 4.0, 0.0]];
    let cleared = Source {
        clearings: &clearings,
        ..sa
    };
    for (vertex, cover) in grass_cover(&cleared).iter().enumerate() {
        let [x, z] = [0, 2].map(|k| a.positions[vertex * 3 + k]);
        if cleared.cleared(x, z) {
            assert_eq!(*cover, [0; SPECIES]);
        }
    }
}

/// Flowers people grow bloom on the lawn (#268): on a mown lawn nothing wild blooms, but where
/// the front gardens grow flowers (`Source::flowers`) it blooms in clumps and the kit's flower
/// clusters stand there, a pure function of the position, so neighbouring chunks agree.
#[test]
fn grown_flowers_bloom_on_the_lawn() {
    let (a, b) = (Lattice::flat([0, 0], 32), Lattice::flat([1, 0], 32));
    let full = |lattice: &Lattice| vec![255u8; lattice.positions.len() / 3];
    let (ta, tb) = (full(&a), full(&b));
    let lawn = Source {
        tended: &ta,
        ..a.source()
    };
    let (fa, fb) = (full(&a), full(&b));
    let grown = Source {
        tended: &ta,
        flowers: &fa,
        ..a.source()
    };
    let grown_b = Source {
        tended: &tb,
        flowers: &fb,
        ..b.source()
    };
    let vertices = a.positions.len() / 3;
    assert!((0..vertices).all(|v| bloom(&lawn, v) == 0.0));
    let blooming = (0..vertices).filter(|&v| bloom(&grown, v) > 0.5).count();
    // In clumps: much of it, not all.
    assert!(
        blooming * 5 > vertices && blooming < vertices,
        "{blooming} of {vertices}"
    );
    // The shared border blooms alike from both chunks.
    for row in 0..33 {
        assert_eq!(bloom(&grown, row * 33 + 32), bloom(&grown_b, row * 33));
    }
    let flowers = place(&grown)
        .iter()
        .filter(|p| p.species.is_flower())
        .count();
    assert!(flowers > 200, "{flowers} flower clusters");
    assert_eq!(
        place(&lawn)
            .iter()
            .filter(|p| p.species.is_flower())
            .count(),
        0
    );
}
