//! The scene acceptance route's close views (#129): fixed cameras on the
//! ordinary world's river, chosen from the generated world itself, so every
//! visual slice (water #124, ground and rocks #127, lighting #128, the
//! placeholder structures #126) is captured and timed on the same views natively and in
//! both browser lanes.
//!
//! The river route ([`crate::river_route`]) flies along the river; these
//! views stand still at eye height after it: a shoreline, a meadow, a rock,
//! a house and an eye-level vista down the valley. The house view looks at
//! the building nearest the river ([`crate::chunk_buildings`], #126; an
//! overhang arch before). Each is a pure function of the
//! seed and the streaming chunk size. A view also counts the scenery around
//! its camera, so a generation change that moves or empties a view shows up
//! in the structural fixture (`fixtures/acceptance-green-hills.json`) without
//! comparing pixels.

use std::collections::BTreeMap;

use serde::Serialize;

use crate::math::StableMath;
use crate::{
    Biome, ChunkConfig, ChunkCoord, TerrainSurface, WorldConfig, WorldInstance, chunk_buildings,
    generate_instances,
    route::{RoutePose, river_axis},
};

/// The close views, in the order they are flown and packed.
pub const ACCEPTANCE_VIEWS: [&str; 5] = ["water", "grass", "rock", "house", "landscape"];

/// Distance around a view's camera its scenery is counted in, metres.
pub const ACCEPTANCE_NEARBY_RADIUS: f32 = 40.0;

/// Stretch of the river (world z) the close subjects are chosen from: the
/// first half of the river route's flight.
const SPAN: (f32, f32) = (-200.0, 200.0);
/// Standing eye height, metres.
const EYE: f32 = 1.7;
/// Crouched eye height for the meadow, metres.
const CROUCH: f32 = 1.0;

/// One close view.
#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AcceptanceView {
    pub name: &'static str,
    /// The point the view looks at: on the water, the grass, the rock, the
    /// building, or the river downstream.
    pub subject: [f32; 3],
    pub pose: RoutePose,
    /// Trees, shrubs and rocks within [`ACCEPTANCE_NEARBY_RADIUS`] of the
    /// camera.
    pub nearby: [u32; 3],
}

/// The scenery of the chunks the views look into, generated once per chunk.
struct Scenery<'a> {
    surface: &'a TerrainSurface,
    config: ChunkConfig,
    chunks: BTreeMap<(i32, i32), [Vec<WorldInstance>; 3]>,
}

impl<'a> Scenery<'a> {
    fn new(surface: &'a TerrainSurface, chunk_size: f32) -> Self {
        Self {
            surface,
            config: ChunkConfig::new(chunk_size, 1).expect("a positive chunk size"),
            chunks: BTreeMap::new(),
        }
    }

    fn coord(&self, value: f32) -> i32 {
        ChunkCoord::axis_index(value, self.config.size)
    }

    /// Every tree, shrub and rock (by kind) within `radius` of `(x, z)`, in
    /// chunk and placement order.
    fn around(&mut self, x: f32, z: f32, radius: f32) -> [Vec<WorldInstance>; 3] {
        let mut found: [Vec<WorldInstance>; 3] = Default::default();
        for cz in self.coord(z - radius)..=self.coord(z + radius) {
            for cx in self.coord(x - radius)..=self.coord(x + radius) {
                let (surface, config) = (self.surface, self.config);
                let chunk = self.chunks.entry((cx, cz)).or_insert_with(|| {
                    let (trees, shrubs, rocks) =
                        generate_instances(ChunkCoord::new(cx, cz), config, surface);
                    [trees, shrubs, rocks]
                });
                for (kind, instances) in chunk.iter().enumerate() {
                    found[kind].extend(instances.iter().filter(|instance| {
                        let [ix, _, iz] = instance.position;
                        (ix - x).powi(2) + (iz - z).powi(2) <= radius * radius
                    }));
                }
            }
        }
        found
    }

    fn nearby(&mut self, position: [f32; 3]) -> [u32; 3] {
        self.around(position[0], position[2], ACCEPTANCE_NEARBY_RADIUS)
            .map(|instances| instances.len() as u32)
    }
}

/// Building close-ups (#146), for evidence beside the close views: the
/// building on the steepest ground within `radius` chunks of the origin from
/// its downhill side (`slope`) and at its chimney (`chimney`), the one with
/// the most door steps (`steps`), and the steepest one from 40, 100 and
/// 200 m (`lod-40`, `lod-100`, `lod-200`), where its levels of detail
/// change, and the slate-roofed building nearest it from 150 and 250 m
/// (`slate-150`, `slate-250`, #161). Empty where no building stands.
/// Not in the structural fixture.
pub fn building_views(world: WorldConfig, chunk_size: f32, radius: i32) -> Vec<AcceptanceView> {
    let surface = TerrainSurface::new(world);
    let config = ChunkConfig::new(chunk_size, 16).expect("a chunk size");
    let buildings: Vec<_> = (-radius..=radius)
        .flat_map(|z| (-radius..=radius).map(move |x| ChunkCoord::new(x, z)))
        .flat_map(|coord| chunk_buildings(coord, config, &surface))
        .collect();
    let Some(steep) = buildings
        .iter()
        .max_by(|a, b| a.foundation.total_cmp(&b.foundation))
    else {
        return Vec::new();
    };
    let stepped = buildings
        .iter()
        .max_by(|a, b| a.door_drop.total_cmp(&b.door_drop))
        .unwrap_or(steep);
    let view = |name: &'static str, eye: [f32; 3], subject: [f32; 3]| AcceptanceView {
        name,
        subject,
        pose: look(eye, subject),
        nearby: [0; 3],
    };
    let ground_at = |building: &crate::BuildingPlacement, local: [f32; 2], height: f32| {
        let [x, _, z] = building.to_world([local[0], 0.0, local[1]]);
        clear_of_ground(&surface, x, z, height)
    };
    // Downhill: the side of the footprint whose ground lies lowest.
    let [width, depth] = steep.plan.footprint();
    let downhill = [[1.0, 0.0], [-1.0, 0.0], [0.0, 1.0], [0.0, -1.0]]
        .into_iter()
        .min_by(|a: &[f32; 2], b: &[f32; 2]| {
            let ground =
                |d: &[f32; 2]| ground_at(steep, [d[0] * width * 0.5, d[1] * depth * 0.5], 0.0)[1];
            ground(a).total_cmp(&ground(b))
        })
        .unwrap_or([0.0, 1.0]);
    let reach = width.max(depth) * 0.5;
    let base = steep.position;
    let low = [base[0], base[1] - steep.foundation * 0.5, base[2]];
    let mut views = vec![view(
        "slope",
        ground_at(
            steep,
            [
                downhill[0] * (reach + 9.0) + downhill[1] * 5.0,
                downhill[1] * (reach + 9.0) - downhill[0] * 5.0,
            ],
            EYE,
        ),
        low,
    )];
    let ([cx, cz], yaw) = steep.plan.chimney();
    let (sin, cos) = yaw.to_radians().stable_sin_cos();
    let chimney = steep.to_world([cx, 1.5, cz]);
    views.push(view(
        "chimney",
        ground_at(
            steep,
            [cx + 7.0 * sin + 3.0 * cos, cz + 7.0 * cos - 3.0 * sin],
            EYE,
        ),
        chimney,
    ));
    let [door_x, door_z] = stepped.plan.door();
    let door = stepped.to_world([door_x, -0.3, door_z]);
    views.push(view(
        "steps",
        ground_at(stepped, [door_x + 2.0, door_z + 6.0], EYE),
        door,
    ));
    let centre = [base[0], base[1] + 3.0, base[2]];
    for (name, distance) in [("lod-40", 40.0), ("lod-100", 100.0), ("lod-200", 200.0)] {
        let [x, _, z] = steep.to_world([
            downhill[0] * distance + downhill[1] * distance * 0.4,
            0.0,
            downhill[1] * distance - downhill[0] * distance * 0.4,
        ]);
        views.push(view(
            name,
            clear_of_ground(&surface, x, z, 6.0 + distance * 0.12),
            centre,
        ));
    }
    // The slate-roofed building nearest the steepest one from 150 and 250 m, where its coarser
    // roofs show (#161): from the steepest one's downhill side turned by 45°, so the eye stays
    // within the streamed ring around it (buildings are drawn in the ring only).
    let near_steep = |b: &&crate::BuildingPlacement| {
        (b.position[0] - base[0]).stable_hypot(b.position[2] - base[2])
    };
    if let Some(slate) = buildings
        .iter()
        .filter(|b| b.roof == crate::RoofVariant::Slate)
        .min_by(|a, b| near_steep(a).total_cmp(&near_steep(b)))
    {
        let [dx, _, dz] = steep.to_world([downhill[0], 0.0, downhill[1]]);
        let (dx, dz) = (dx - base[0], dz - base[2]);
        let (dx, dz) = (
            (dx - dz) * std::f32::consts::FRAC_1_SQRT_2,
            (dz + dx) * std::f32::consts::FRAC_1_SQRT_2,
        );
        let centre = [
            slate.position[0],
            slate.position[1] + 3.0,
            slate.position[2],
        ];
        for (name, distance) in [("slate-150", 150.0), ("slate-250", 250.0)] {
            let (x, z) = (
                slate.position[0] + dx * distance,
                slate.position[2] + dz * distance,
            );
            views.push(view(
                name,
                clear_of_ground(&surface, x, z, 6.0 + distance * 0.12),
                centre,
            ));
        }
    }
    views
}

/// A camera at `eye` looking at `target`.
fn look(eye: [f32; 3], target: [f32; 3]) -> RoutePose {
    let [dx, dy, dz] = [0, 1, 2].map(|axis| target[axis] - eye[axis]);
    RoutePose {
        position: eye,
        yaw: dz.stable_atan2(dx),
        pitch: dy.stable_atan2((dx * dx + dz * dz).sqrt()),
    }
}

/// `height` above the highest ground, or water, within 1.5 m of `(x, z)`.
fn clear_of_ground(surface: &TerrainSurface, x: f32, z: f32, height: f32) -> [f32; 3] {
    let ground = [(0.0, 0.0), (1.5, 0.0), (-1.5, 0.0), (0.0, 1.5), (0.0, -1.5)]
        .iter()
        .map(|(dx, dz)| {
            let (x, z) = (x + dx, z + dz);
            let water = surface.water(x, z);
            let height = surface.height(x, z);
            if water.is_wet() {
                height.max(water.surface)
            } else {
                height
            }
        })
        .fold(f32::MIN, f32::max);
    [x, ground + height, z]
}

/// A review view of any spot (#168), named `view`: the eye at standing height
/// above the ground (or water) at `(x, z)`, looking along `yaw` (radians, from
/// +x towards +z, as [`RoutePose`]) and `pitch`. The viewers fly it after the
/// river route's views (natively `--view`, in the browser `?view=`), so a
/// review captures and times the same spot on every lane; its subject is the
/// point 20 m ahead.
pub fn review_view(world: WorldConfig, x: f32, z: f32, yaw: f32, pitch: f32) -> AcceptanceView {
    review_view_above(world, x, z, yaw, pitch, EYE)
}

/// [`review_view`] with the eye `height` metres above the ground (or water) instead of at
/// standing height: a review from the air, such as the ground's tiling seen from 30–60 m up.
pub fn review_view_above(
    world: WorldConfig,
    x: f32,
    z: f32,
    yaw: f32,
    pitch: f32,
    height: f32,
) -> AcceptanceView {
    let surface = TerrainSurface::new(world);
    let eye = clear_of_ground(&surface, x, z, height);
    let ahead = [
        yaw.stable_cos() * pitch.stable_cos(),
        pitch.stable_sin(),
        yaw.stable_sin() * pitch.stable_cos(),
    ];
    AcceptanceView {
        name: "view",
        subject: [0, 1, 2].map(|axis| eye[axis] + 20.0 * ahead[axis]),
        pose: RoutePose {
            position: eye,
            yaw,
            pitch,
        },
        nearby: [0; 3],
    }
}

/// Conservative placement bounds for inspection only. A clear centre ray
/// alone still lets a foreground crown cover both corners of the wall.
struct Obstacle {
    base: [f32; 3],
    radius: f32,
    height: f32,
}

impl Obstacle {
    fn blocks(&self, eye: [f32; 3], target: [f32; 3]) -> bool {
        let [dx, dy, dz] = [0, 1, 2].map(|i| target[i] - eye[i]);
        let [x, y, z] = self.base;
        let t = (((x - eye[0]) * dx + (z - eye[2]) * dz) / (dx * dx + dz * dz)).clamp(0., 1.);
        let h = eye[1] + dy * t;
        h >= y - 0.3
            && h <= y + self.height
            && (x - eye[0] - t * dx).stable_hypot(z - eye[2] - t * dz) <= self.radius
    }
}

/// What may block a view of `house`: the trees, shrubs and rocks round it.
fn blockers_round(scenery: &mut Scenery, house: crate::BuildingPlacement) -> Vec<Obstacle> {
    let [x, _, z] = house.position;
    let [trees, shrubs, rocks] = scenery.around(x, z, ACCEPTANCE_NEARBY_RADIUS);
    let mut blockers = Vec::new();
    for tree in trees {
        blockers.push(Obstacle {
            base: tree.position,
            radius: crate::scenery::TREE_CLEARANCE,
            height: f32::INFINITY,
        });
    }
    for shrub in shrubs {
        blockers.push(Obstacle {
            base: shrub.position,
            radius: crate::scenery::SHRUB_CLEARANCE,
            height: crate::scenery::SHRUB_CLEARANCE,
        });
    }
    for rock in rocks {
        let (radius, height) = crate::rock_extent(&rock).unwrap_or((rock.scale, rock.scale));
        blockers.push(Obstacle {
            base: rock.position,
            radius,
            height,
        });
    }
    blockers
}

fn house_eye(
    surface: &TerrainSurface,
    building: crate::BuildingPlacement,
    obstacles: &[Obstacle],
) -> Option<[f32; 3]> {
    let [width, depth] = building.plan.footprint();
    let (sin, cos) = building.yaw.stable_sin_cos();
    // Try the door side first, then each adjacent face and finally the rear.
    for turn in [0, 1, 3, 2] {
        // The face's outward normal in the plan, then in the world.
        let (lx, lz) = [(0., 1.), (1., 0.), (0., -1.), (-1., 0.)][turn];
        let (nx, nz) = (lx * cos + lz * sin, -lx * sin + lz * cos);
        let (span, depth) = if turn % 2 == 0 {
            (width, depth)
        } else {
            (depth, width)
        };
        let [x, y, z] = building.position;
        let point = |out: f32, along: f32| [x + out * nx + along * nz, z + out * nz - along * nx];
        let mut targets = Vec::new();
        for offset in [-0.5, -0.25, 0., 0.25, 0.5] {
            let [tx, tz] = point(depth * 0.5, span * offset);
            for h in [
                surface.height(tx, tz) + 0.15,
                y + crate::WALL_TOP,
                y + building.plan.ridge_top(),
            ] {
                targets.push([tx, h, tz]);
            }
        }
        for distance in [13.5, 16., 18.] {
            for degrees in [20.0_f32, -20., 10., -10., 30., -30., 0., 40., -40.] {
                let (sin, cos) = degrees.to_radians().stable_sin_cos();
                let [ex, ez] = point(distance * cos, distance * sin);
                if surface.water(ex, ez).is_wet() {
                    continue;
                }
                let eye = clear_of_ground(surface, ex, ez, EYE);
                if eye[1] - surface.height(ex, ez) > EYE + 0.5 {
                    continue;
                }
                if targets
                    .iter()
                    .any(|&target| obstacles.iter().any(|o| o.blocks(eye, target)))
                {
                    continue;
                }
                if targets.iter().all(|&target| {
                    (1..24).all(|step| {
                        let t = step as f32 / 24.;
                        let [sx, sy, sz] = [0, 1, 2].map(|i| eye[i] + (target[i] - eye[i]) * t);
                        surface.height(sx, sz) < sy
                    })
                }) {
                    return Some(eye);
                }
            }
        }
    }
    None
}

/// The close views of `world`'s river, with `chunk_size` the streaming
/// chunk size the scenery is placed in (`worldgen_runtime::CHUNK_SIZE`).
/// Returns an error if no building or clear house camera exists. Never
/// substitute another subject in the fixed-order capture sequence.
pub fn acceptance_views(
    world: WorldConfig,
    chunk_size: f32,
) -> Result<Vec<AcceptanceView>, &'static str> {
    let surface = TerrainSurface::new(world);
    let axis = river_axis(&surface, SPAN.0 - 64.0, SPAN.1 + 256.0);
    let in_span: Vec<(f32, f32, f32)> = axis
        .iter()
        .copied()
        .filter(|(z, _, _)| (SPAN.0..=SPAN.1).contains(z))
        .collect();
    // The river's centre and level at any z on the axis.
    let centre_at = |z: f32| {
        axis.iter()
            .min_by(|a, b| (a.0 - z).abs().total_cmp(&(b.0 - z).abs()))
            .map(|&(_, x, level)| (x, level))
            .expect("the axis covers the span")
    };
    let mut scenery = Scenery::new(&surface, chunk_size);
    let mut views = Vec::with_capacity(ACCEPTANCE_VIEWS.len());
    let mut push = |name, subject, pose: RoutePose, scenery: &mut Scenery| {
        let nearby = scenery.nearby(pose.position);
        views.push(AcceptanceView {
            name,
            subject,
            pose,
            nearby,
        });
    };

    // Water: the lowest natural bank, looking across and down the river
    // from 4 m behind the water's edge.
    let (water_subject, water_pose) = in_span
        .iter()
        .flat_map(|&(z, centre, level)| {
            [1.0_f32, -1.0].map(|side| {
                let edge = (0..160)
                    .map(|step| centre + side * step as f32 * 0.25)
                    .find(|&x| !surface.water(x, z).is_wet())
                    .unwrap_or(centre + side * 40.0);
                let stand = edge + side * 4.0;
                let bank = surface.height(stand, z) - level;
                (bank, z, centre, level, stand)
            })
        })
        .filter(|(bank, ..)| *bank > 0.2)
        .min_by(|a, b| a.0.total_cmp(&b.0).then(a.1.total_cmp(&b.1)))
        .map(|(_, z, centre, level, stand)| {
            let subject = [centre, level, z + 10.0];
            let eye = clear_of_ground(&surface, stand, z - 6.0, EYE);
            (subject, look(eye, subject))
        })
        .expect("the river has a bank in the span");
    push("water", water_subject, water_pose, &mut scenery);

    // Grass: the moistest flat, dry plains point 12–70 m from the river,
    // with no tree within 6 m, seen crouched from 3 m further from the river.
    let grass = in_span
        .iter()
        .flat_map(|&(z, centre, _)| {
            (4..24).flat_map(move |step| {
                [1.0_f32, -1.0].map(move |side| (centre + side * step as f32 * 3.0, z, side))
            })
        })
        .filter_map(|(x, z, side)| {
            let sample = surface.sample(x, z);
            let dry = !sample.water.is_wet() && sample.height - sample.water.surface > 0.8;
            let flat = surface.gradient(x, z).slope < 0.12;
            (sample.biome == Biome::Plains && dry && flat).then_some((
                sample.climate.moisture,
                x,
                z,
                side,
                sample.height,
            ))
        })
        .filter(|&(_, x, z, ..)| scenery.around(x, z, 6.0)[0].is_empty())
        .max_by(|a, b| {
            a.0.total_cmp(&b.0)
                .then(b.2.total_cmp(&a.2))
                .then(b.1.total_cmp(&a.1))
        });
    let (grass_subject, grass_pose) = match grass {
        Some((_, x, z, side, height)) => {
            let subject = [x, height + 0.2, z];
            let eye = clear_of_ground(&surface, x + side * 3.0, z, CROUCH);
            (subject, look(eye, subject))
        }
        // No plains near the river for this seed: look at the bank instead.
        None => (water_subject, water_pose),
    };
    push("grass", grass_subject, grass_pose, &mut scenery);

    // Rock: the largest dry solid rock up to a close view's size (3 m
    // across its footprint's half, `docs/rocks.md`) 6–60 m from the river,
    // seen from its river side at standing height.
    let mut rocks = Vec::new();
    for &(z, centre, _) in in_span.iter().step_by(8) {
        rocks.extend(scenery.around(centre, z, 64.0)[2].iter().copied());
    }
    let extent =
        |rock: &WorldInstance| crate::rock_extent(rock).unwrap_or((rock.scale, rock.scale));
    rocks.retain(|rock| rock.rock.is_some_and(|form| form.kind.solid()) && extent(rock).0 <= 3.0);
    rocks.sort_by(|a, b| {
        extent(b)
            .0
            .total_cmp(&extent(a).0)
            .then(a.position[2].total_cmp(&b.position[2]))
            .then(a.position[0].total_cmp(&b.position[0]))
    });
    rocks.dedup_by(|a, b| a.position == b.position);
    let rock = rocks.into_iter().find(|rock| {
        let [x, y, z] = rock.position;
        let (centre, level) = centre_at(z);
        let distance = (x - centre).abs();
        (SPAN.0..=SPAN.1).contains(&z) && (6.0..=60.0).contains(&distance) && y > level + 0.5
    });
    let (rock_subject, rock_pose) = match rock {
        Some(rock) => {
            let [x, y, z] = rock.position;
            let (centre, _) = centre_at(z);
            let toward_river = (centre - x).signum();
            let (radius, height) = extent(&rock);
            let distance = 2.0 + 2.0 * radius;
            let subject = [x, y + 0.45 * height, z];
            let eye = clear_of_ground(&surface, x + toward_river * distance, z - 1.5, EYE);
            (subject, look(eye, subject))
        }
        None => (water_subject, water_pose),
    };
    push("rock", rock_subject, rock_pose, &mut scenery);

    // The building nearest the river that a clear eye sees: hedges may
    // enclose a house (#259), so the next one is taken.
    let mut buildings = BTreeMap::new();
    for &(z, centre, _) in &in_span {
        let (cz, cx) = (scenery.coord(z), scenery.coord(centre));
        for cx in cx - 2..=cx + 2 {
            buildings.entry((cz, cx)).or_insert_with(|| {
                chunk_buildings(ChunkCoord::new(cx, cz), scenery.config, &surface)
            });
        }
    }
    let mut houses: Vec<_> = buildings
        .into_values()
        .flatten()
        .filter(|b| (SPAN.0..=SPAN.1).contains(&b.position[2]))
        .collect();
    if houses.is_empty() {
        return Err("house view unavailable: no building along the river");
    }
    houses.sort_by(|a, b| {
        let off = |p: [f32; 3]| (p[0] - centre_at(p[2]).0).abs();
        off(a.position)
            .total_cmp(&off(b.position))
            .then(a.position[2].total_cmp(&b.position[2]))
    });
    let (house, eye) = houses
        .into_iter()
        .find_map(|house| {
            let eye = house_eye(&surface, house, &blockers_round(&mut scenery, house))?;
            Some((house, eye))
        })
        .ok_or("house view unavailable: no clear facade and foundation")?;
    let [x, y, z] = house.position;
    let subject = [x, y + 3., z];
    push("house", subject, look(eye, subject), &mut scenery);

    // Landscape: from the highest dry ground 40–160 m beside the river with
    // no tree within 10 m and an open line of sight, eye level, looking at
    // the river corridor 120 m downstream, 3 m above the water.
    let (_, eye, subject) = in_span
        .iter()
        .step_by(2)
        .flat_map(|&(z, centre, _)| {
            (5..=20).flat_map(move |step| {
                [1.0_f32, -1.0].map(move |side| (centre + side * step as f32 * 8.0, z))
            })
        })
        .filter(|&(x, z)| !surface.water(x, z).is_wet())
        .filter_map(|(x, z)| {
            let eye = clear_of_ground(&surface, x, z, EYE);
            let (centre, level) = centre_at(z + 120.0);
            let subject = [centre, level + 3.0, z + 120.0];
            sees(&surface, eye, subject).then_some((eye[1], eye, subject))
        })
        .filter(|&(_, [x, _, z], _)| scenery.around(x, z, 10.0)[0].is_empty())
        .max_by(|a, b| {
            a.0.total_cmp(&b.0)
                .then(b.1[2].total_cmp(&a.1[2]))
                .then(b.1[0].total_cmp(&a.1[0]))
        })
        .unwrap_or((0.0, water_pose.position, water_subject));
    push("landscape", subject, look(eye, subject), &mut scenery);
    Ok(views)
}

/// Whether the ground stays below the line from `eye` to `target`, with
/// half a metre to spare, everywhere but at the target.
fn sees(surface: &TerrainSurface, eye: [f32; 3], target: [f32; 3]) -> bool {
    const STEPS: u32 = 64;
    (1..STEPS - 2).all(|step| {
        let t = step as f32 / STEPS as f32;
        let [x, y, z] = [0, 1, 2].map(|axis| eye[axis] + (target[axis] - eye[axis]) * t);
        surface.height(x, z) < y - 0.5
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const CHUNK_SIZE: f32 = 64.0;

    fn rounded(value: f32, places: i32) -> f64 {
        let scale = 10_f64.powi(places);
        (f64::from(value) * scale).round() / scale
    }

    /// The structural fixture: every view's pose, subject and nearby
    /// scenery, rounded to centimetres and milliradians.
    fn fixture(seed: &str) -> serde_json::Value {
        let world = WorldConfig::from_seed_text(seed);
        let views = acceptance_views(world, CHUNK_SIZE).unwrap();
        serde_json::json!({
            "seed": seed,
            "chunkSize": CHUNK_SIZE,
            "views": views.iter().map(|view| serde_json::json!({
                "name": view.name,
                "position": view.pose.position.map(|v| rounded(v, 2)),
                "yaw": rounded(view.pose.yaw, 3),
                "pitch": rounded(view.pose.pitch, 3),
                "subject": view.subject.map(|v| rounded(v, 2)),
                "nearby": { "trees": view.nearby[0], "shrubs": view.nearby[1], "rocks": view.nearby[2] },
            })).collect::<Vec<_>>(),
        })
    }

    #[test]
    fn views_match_the_structural_fixture() {
        let path = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/fixtures/acceptance-green-hills.json"
        );
        let actual = fixture("green hills");
        if std::env::var_os("WORLDGEN_UPDATE_FIXTURES").is_some() {
            let text = serde_json::to_string_pretty(&actual).unwrap() + "\n";
            std::fs::write(path, text).unwrap();
        }
        let expected: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
        assert_eq!(
            actual, expected,
            "the acceptance views moved; review, then rerun with WORLDGEN_UPDATE_FIXTURES=1"
        );
    }

    #[test]
    fn views_are_pure_and_look_at_their_subjects() {
        let world = WorldConfig::from_seed_text("green hills");
        let views = acceptance_views(world, CHUNK_SIZE).unwrap();
        assert_eq!(views, acceptance_views(world, CHUNK_SIZE).unwrap());
        let names: Vec<_> = views.iter().map(|view| view.name).collect();
        assert_eq!(names, ACCEPTANCE_VIEWS);
        let surface = TerrainSurface::new(world);
        for view in &views {
            let [x, y, z] = view.pose.position;
            assert!(y > surface.height(x, z) + 0.9, "{view:?} in the ground");
            // The camera looks at its subject.
            let [fx, fy, fz] = view.pose.forward();
            let to = [0, 1, 2].map(|axis| view.subject[axis] - view.pose.position[axis]);
            let length = to.iter().map(|v| v * v).sum::<f32>().sqrt();
            let cosine = (fx * to[0] + fy * to[1] + fz * to[2]) / length;
            assert!(cosine > 0.999, "{view:?} looks away from its subject");
        }
        let by = |name| views.iter().find(|view| view.name == name).unwrap();
        // The water view looks at water, from dry ground close to it.
        let water = by("water");
        assert!(surface.water(water.subject[0], water.subject[2]).is_wet());
        let [x, _, z] = water.pose.position;
        assert!(!surface.water(x, z).is_wet());
        // The meadow is plains, dry and flat; the camera is crouched.
        let grass = by("grass");
        let sample = surface.sample(grass.subject[0], grass.subject[2]);
        assert_eq!(sample.biome, Biome::Plains);
        assert!(!sample.water.is_wet());
        let [x, y, z] = grass.pose.position;
        assert!(y - surface.height(x, z) < 1.6);
        // The rock is a close subject: within 10 m.
        let rock = by("rock");
        let distance = [0, 2]
            .map(|axis| rock.subject[axis] - rock.pose.position[axis])
            .iter()
            .map(|v| v * v)
            .sum::<f32>()
            .sqrt();
        assert!((2.5..10.0).contains(&distance), "{distance}");
        // The house view stands back from its subject.
        let house = by("house");
        let distance = [0, 2]
            .map(|axis| house.subject[axis] - house.pose.position[axis])
            .iter()
            .map(|v| v * v)
            .sum::<f32>()
            .sqrt();
        assert!((12.0..25.0).contains(&distance), "{distance}");
        // The vista looks across or down at the river corridor, unobstructed.
        let landscape = by("landscape");
        assert!(landscape.pose.position[1] > landscape.subject[1]);
        assert!(sees(&surface, landscape.pose.position, landscape.subject));
    }

    #[test]
    fn views_follow_the_seed() {
        let first =
            acceptance_views(WorldConfig::from_seed_text("green hills"), CHUNK_SIZE).unwrap();
        let other = acceptance_views(WorldConfig::from_seed_text("other"), CHUNK_SIZE).unwrap();
        assert_ne!(first, other);
        assert_eq!(
            other,
            acceptance_views(WorldConfig::from_seed_text("other"), CHUNK_SIZE).unwrap()
        );
        let camera = |views: &[AcceptanceView]| {
            views
                .iter()
                .find(|v| v.name == "house")
                .unwrap()
                .pose
                .position
        };
        assert_ne!(camera(&first), camera(&other));
    }

    #[test]
    fn a_review_view_stands_at_eye_height_and_looks_its_way() {
        // The owner's forest floor (#168): from (−100, −80), west and a little down.
        let world = WorldConfig::from_seed_text("green hills");
        let surface = TerrainSurface::new(world);
        let (yaw, pitch) = (std::f32::consts::PI, -0.25);
        let view = review_view(world, -100.0, -80.0, yaw, pitch);
        assert_eq!(view.name, "view");
        let [x, y, z] = view.pose.position;
        assert_eq!([x, z], [-100.0, -80.0]);
        let ground = surface.height(x, z);
        assert!(
            y >= ground + EYE - 1e-4 && y < ground + EYE + 1.5,
            "{y} over {ground}"
        );
        assert_eq!((view.pose.yaw, view.pose.pitch), (yaw, pitch));
        // West: its subject lies 20 m out along −x and below the eye.
        assert!((view.subject[0] - (x - 20.0 * pitch.stable_cos())).abs() < 1e-3);
        assert!((view.subject[2] - z).abs() < 1e-3);
        assert!(view.subject[1] < y);
        // From the air: the same spot and direction, 40 m above the ground.
        let above = review_view_above(world, -100.0, -80.0, yaw, pitch, 40.0);
        let [ax, ay, az] = above.pose.position;
        assert_eq!([ax, az], [x, z]);
        assert!(
            ay >= ground + 40.0 - 1e-4 && ay < ground + 41.5,
            "{ay} over {ground}"
        );
        assert_eq!(above.pose.yaw, yaw);
    }

    #[test]
    fn green_hills_house_keeps_the_subject_and_clears_the_foreground() {
        let world = WorldConfig::from_seed_text("green hills");
        let surface = TerrainSurface::new(world);
        let views = acceptance_views(world, CHUNK_SIZE).unwrap();
        let house = views.iter().find(|v| v.name == "house").unwrap();
        let [x, _, z] = house.subject;
        assert!((x + 272.32).abs() < 0.01 && (z + 165.91).abs() < 0.01);
        let [trees, _, _] = Scenery::new(&surface, CHUNK_SIZE).around(x, z, 24.0);
        let [ex, _, ez] = house.pose.position;
        // A two-metre corridor to the middle must be free of tree centres.
        for tree in trees {
            let [tx, _, tz] = tree.position;
            let t = (((tx - ex) * (x - ex) + (tz - ez) * (z - ez))
                / ((x - ex).powi(2) + (z - ez).powi(2)))
            .clamp(0., 1.);
            assert!(
                (tx - ex - (x - ex) * t).stable_hypot(tz - ez - (z - ez) * t) > 1.0,
                "{tree:?} blocks {house:?}"
            );
        }
    }

    #[test]
    fn a_direct_aim_cannot_see_through_a_tree_or_an_enclosed_site() {
        let surface = TerrainSurface::new(WorldConfig::from_seed_text("green hills"));
        let config = ChunkConfig::new(CHUNK_SIZE, 1).unwrap();
        let (house, eye) = (-4..=4)
            .flat_map(|z| (-4..=4).map(move |x| ChunkCoord::new(x, z)))
            .flat_map(|coord| chunk_buildings(coord, config, &surface))
            .find_map(|house| Some((house, house_eye(&surface, house, &[])?)))
            .expect("a house in clear view near the origin");
        let [x, y, z] = house.position;
        let target = [x, y + 3., z];
        let pose = look(eye, target);
        let forward = pose.forward();
        let blocker = Obstacle {
            base: [(x + eye[0]) * 0.5, y - 3., (z + eye[2]) * 0.5],
            radius: 2.,
            height: 20.,
        };
        let midpoint = [
            (x + eye[0]) * 0.5,
            (target[1] + eye[1]) * 0.5,
            (z + eye[2]) * 0.5,
        ];
        let t = (midpoint[0] - eye[0]) / forward[0];
        assert!((eye[2] + forward[2] * t - midpoint[2]).abs() < 0.001);
        assert!(blocker.blocks(pose.position, target));
        assert_ne!(house_eye(&surface, house, &[blocker]), Some(eye));
        let closed = Obstacle {
            base: [x, y - 50., z],
            radius: 30.,
            height: 100.,
        };
        assert_eq!(house_eye(&surface, house, &[closed]), None);
    }
}
