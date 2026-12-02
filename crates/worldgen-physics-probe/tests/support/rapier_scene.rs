//! Rapier's terrain as the demo builds it: every near-field chunk's rendered mesh
//! (`positions` / `indices`) and overhang (`cave_positions` / `cave_indices`) as fixed trimesh
//! colliders (`@react-three/rapier`'s `colliders="trimesh"` in `Terrain.tsx` and `Caves.tsx`),
//! plus the player's controller settings mirrored onto Physics Engine's character defaults.
//! Shared by the parity tests and the `probe_bench` example.

#![allow(dead_code)]

use std::collections::HashMap;

use rapier3d::control::{CharacterLength, KinematicCharacterController};
use rapier3d::parry::query::{DefaultQueryDispatcher, ShapeCastOptions};
use rapier3d::prelude::*;
use worldgen_core::ChunkSnapshot;
use worldgen_physics_probe::{CHARACTER_HALF_SEGMENT, CHARACTER_RADIUS, ShapeKind};

pub struct RapierScene {
    pub world: PhysicsWorld,
    pub kinds: HashMap<ColliderHandle, (ShapeKind, i32, i32)>,
}

pub struct RapierHit {
    pub kind: ShapeKind,
    pub chunk: (i32, i32),
    /// Distance along the (unit) cast direction.
    pub distance: f32,
}

fn vertices(scalars: &[f32]) -> Vec<Vector> {
    scalars
        .as_chunks::<3>()
        .0
        .iter()
        .map(|p| Vector::new(p[0], p[1], p[2]))
        .collect()
}

fn triangles(indices: &[u32]) -> Vec<[u32; 3]> {
    indices
        .as_chunks::<3>()
        .0
        .iter()
        .map(|t| [t[0], t[1], t[2]])
        .collect()
}

/// The trimesh colliders of one chunk, without inserting them.
pub fn chunk_colliders(chunk: &ChunkSnapshot) -> Vec<(ShapeKind, Collider)> {
    let mut colliders = vec![(
        ShapeKind::Ground,
        ColliderBuilder::trimesh(vertices(&chunk.positions), triangles(&chunk.indices))
            .expect("chunk mesh")
            .build(),
    )];
    if !chunk.cave_indices.is_empty() {
        colliders.push((
            ShapeKind::Overhang,
            ColliderBuilder::trimesh(
                vertices(&chunk.cave_positions),
                triangles(&chunk.cave_indices),
            )
            .expect("overhang mesh")
            .build(),
        ));
    }
    colliders
}

impl RapierScene {
    pub fn new(chunks: &[ChunkSnapshot]) -> Self {
        let mut world = PhysicsWorld::new();
        let mut kinds = HashMap::new();
        for chunk in chunks {
            for (kind, collider) in chunk_colliders(chunk) {
                let handle = world.colliders.insert(collider);
                kinds.insert(handle, (kind, chunk.coord.x, chunk.coord.z));
            }
        }
        world.detect_collisions(&(), &());
        Self { world, kinds }
    }

    pub fn queries(&self) -> QueryPipeline<'_> {
        self.world.broad_phase.as_query_pipeline(
            &DefaultQueryDispatcher,
            &self.world.bodies,
            &self.world.colliders,
            QueryFilter::default(),
        )
    }

    fn hit(&self, handle: ColliderHandle, distance: f32) -> RapierHit {
        let (kind, x, z) = self.kinds[&handle];
        RapierHit {
            kind,
            chunk: (x, z),
            distance,
        }
    }

    /// A ray from `origin` along the unit `direction`, up to `reach`.
    pub fn ray(&self, origin: [f32; 3], direction: [f32; 3], reach: f32) -> Option<RapierHit> {
        let ray = Ray::new(
            Vector::new(origin[0], origin[1], origin[2]),
            Vector::new(direction[0], direction[1], direction[2]),
        );
        self.queries()
            .cast_ray(&ray, reach, true)
            .map(|(handle, distance)| self.hit(handle, distance))
    }

    /// The player capsule cast from `centre` along the unit `direction`, up to `reach`.
    pub fn capsule(&self, centre: [f32; 3], direction: [f32; 3], reach: f32) -> Option<RapierHit> {
        let shape = Capsule::new_y(CHARACTER_HALF_SEGMENT, CHARACTER_RADIUS);
        self.queries()
            .cast_shape(
                &Pose::from_translation(Vector::new(centre[0], centre[1], centre[2])),
                Vector::new(direction[0], direction[1], direction[2]),
                &shape,
                ShapeCastOptions {
                    max_time_of_impact: reach,
                    target_distance: 0.0,
                    stop_at_penetration: true,
                    compute_impact_geometry_on_penetration: true,
                },
            )
            .map(|(handle, hit)| self.hit(handle, hit.time_of_impact))
    }

    /// Rapier's controller with Physics Engine's character defaults: 2.5 mm offset, 45° climb
    /// and slide, 5 cm snap beyond the offset, no autostep.
    pub fn controller() -> KinematicCharacterController {
        KinematicCharacterController {
            up: Vector::Y,
            offset: CharacterLength::Absolute(0.0025),
            slide: true,
            autostep: None,
            max_slope_climb_angle: core::f32::consts::FRAC_PI_4,
            min_slope_slide_angle: core::f32::consts::FRAC_PI_4,
            snap_to_ground: Some(CharacterLength::Absolute(0.0025 + 0.05)),
            normal_nudge_factor: KinematicCharacterController::default().normal_nudge_factor,
        }
    }

    /// Walks the player capsule from `start` with Rapier's controller, one tick per entry of
    /// `horizontal` (metres per second), with the probe's gravity and timestep, as
    /// `PhysicsProbe::traverse` does with Physics Engine's.
    pub fn traverse(&self, start: [f32; 3], horizontal: &[[f32; 2]]) -> Vec<([f32; 3], bool)> {
        let controller = Self::controller();
        let shape = Capsule::new_y(CHARACTER_HALF_SEGMENT, CHARACTER_RADIUS);
        let dt = worldgen_physics_probe::TIMESTEP_SECONDS as f32;
        let mut position = Vector::new(start[0], start[1], start[2]);
        let mut grounded = false;
        let mut vertical_speed = 0.0f32;
        let mut path = Vec::with_capacity(horizontal.len());
        for &[vx, vz] in horizontal {
            let dy = if grounded {
                vertical_speed = 0.0;
                -worldgen_physics_probe::GROUND_STICK
            } else {
                vertical_speed = (vertical_speed - 24.0 * dt).max(-40.0);
                vertical_speed * dt
            };
            let movement = controller.move_shape(
                dt,
                &self.queries(),
                &shape,
                &Pose::from_translation(position),
                Vector::new(vx * dt, dy, vz * dt),
                |_| {},
            );
            position += movement.translation;
            grounded = movement.grounded;
            path.push(([position.x, position.y, position.z], grounded));
        }
        path
    }
}
