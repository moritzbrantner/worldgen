//! The rocks (`docs/rocks.md`, #127): worldgen-core's rocks as asset-tooling's rock-kit pieces.
//!
//! `worldgen-core` places each rock by its geology ([`worldgen_core::generate_rocks`]) and says
//! what it is ([`RockForm`]: a kind and a variant, the up direction it is turned to). This crate
//! is the presentation's side of it, shared by every lane:
//!
//! - [`PIECES`]: each kind's variants as kit pieces (`limestone-rocks`, `river-stones`,
//!   `crag-kit`'s freestanding outcrops, `greyhaven-old-growth`'s mossy stones), with the
//!   collision the kit's piece carries ([`Collider`]);
//! - [`place`]: a rock's transform, the same in every lane and for its collider;
//! - [`pack`] and [`unpack`]: a chunk's placed rocks as the page's generation worker hands them
//!   to both browser lanes ([`ROCK_FLOATS`] floats each);
//! - [`primitive`]: the shape a lane draws for a piece whose kit was not fetched, fitted to the
//!   piece's footprint and height;
//! - with `render`, the [`render`] layer: the kits' pieces uploaded once into a render-engine
//!   `World` and each shown chunk's rocks as retained instances at their levels of detail.
//!
//! Presentation only: placement, scale and the colliders' transforms come from `worldgen-core`.

#[cfg(feature = "render")]
pub mod render;

use glam::{Mat4, Quat, Vec3};
use serde_json::json;
use worldgen_core::{RockForm, RockKind, WorldInstance};

/// The rock kits, each one rolling release of asset-tooling
/// (`apps/web-three/scripts/fetch-rock-kits.sh`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum KitName {
    /// Greyhaven's limestone: outcrops, a ledge, fallen blocks and scree.
    Limestone,
    /// Water-worn stones: boulders, stepping stones, bed cobbles, bank stones and gravel bars.
    RiverStones,
    /// The crag kit's freestanding outcrops: buttresses, a spire and talus blocks.
    CragKit,
    /// The old-growth kit's mossy boulder, mossy stones and pebbles.
    OldGrowth,
}

impl KitName {
    pub const ALL: [Self; 4] = [
        Self::Limestone,
        Self::RiverStones,
        Self::CragKit,
        Self::OldGrowth,
    ];

    /// Its release, and its directory under the page's `public/kits`.
    pub fn release(self) -> &'static str {
        match self {
            Self::Limestone => "limestone-rocks",
            Self::RiverStones => "river-stones",
            Self::CragKit => "crag-kit",
            Self::OldGrowth => "greyhaven-old-growth",
        }
    }

    /// Whether its levels draw their baked variants (an object-space normal map on unique UVs,
    /// asset-tooling#1038): the crag kit's outcrops ship their tangent-space levels without
    /// tangents, and their baked ones need none.
    pub fn baked(self) -> bool {
        self == Self::CragKit
    }

    /// Whether its stones take the moss treatment on their tops (`render-engine`'s `Moss`): the
    /// bare limestone and crag rock do; the river's water-worn stones do not, and the old-growth
    /// stones have their moss painted.
    pub fn mossy(self) -> bool {
        matches!(self, Self::Limestone | Self::CragKit)
    }
}

/// The collision a piece's kit declares, as the browser's Rapier world builds it
/// (`docs/terrain-collision.md`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Collider {
    /// The convex hull of the piece's `collisionMesh`: compact rocks (the kit standard's rule).
    Hull,
    /// The piece's `collisionMesh` itself, a closed triangle mesh: concave outcrops and blocks.
    Mesh,
    /// Walk-on debris: none, as the kit declares.
    None,
}

/// One kit piece a kind's variant draws.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Piece {
    pub kind: RockKind,
    pub variant: u8,
    pub kit: KitName,
    /// The kit's entry key.
    pub key: &'static str,
}

impl Piece {
    /// The collision it takes.
    pub fn collider(&self) -> Collider {
        match self.kind {
            RockKind::Boulder | RockKind::Step | RockKind::MossyBoulder => Collider::Hull,
            RockKind::Outcrop
            | RockKind::Ledge
            | RockKind::Block
            | RockKind::Crag
            | RockKind::Talus => Collider::Mesh,
            _ => Collider::None,
        }
    }
}

const fn piece(kind: RockKind, variant: u8, kit: KitName, key: &'static str) -> Piece {
    Piece {
        kind,
        variant,
        kit,
        key,
    }
}

/// Every piece the rocks draw, by index: each [`RockKind`]'s variants in
/// [`RockKind::shapes`] order. `worldgen-core`'s shapes are these pieces' bounds.
pub const PIECES: [Piece; 27] = {
    use KitName::*;
    use RockKind::*;
    [
        piece(Outcrop, 0, Limestone, "limestone-rocks.kit.outcrop-1"),
        piece(Outcrop, 1, Limestone, "limestone-rocks.kit.outcrop-2"),
        piece(Ledge, 0, Limestone, "limestone-rocks.kit.ledge"),
        piece(Block, 0, Limestone, "limestone-rocks.kit.block-1"),
        piece(Block, 1, Limestone, "limestone-rocks.kit.block-2"),
        piece(Block, 2, Limestone, "limestone-rocks.kit.block-3"),
        piece(Scree, 0, Limestone, "limestone-rocks.kit.scree-1"),
        piece(Scree, 1, Limestone, "limestone-rocks.kit.scree-2"),
        piece(Crag, 0, CragKit, "crag.kit.outcrop-buttress-1"),
        piece(Crag, 1, CragKit, "crag.kit.outcrop-buttress-2"),
        piece(Crag, 2, CragKit, "crag.kit.outcrop-spire"),
        piece(Talus, 0, CragKit, "crag.kit.outcrop-talus-1"),
        piece(Talus, 1, CragKit, "crag.kit.outcrop-talus-2"),
        piece(Boulder, 0, RiverStones, "river-stones.kit.boulder-1"),
        piece(Boulder, 1, RiverStones, "river-stones.kit.boulder-2"),
        piece(Boulder, 2, RiverStones, "river-stones.kit.boulder-3"),
        piece(Step, 0, RiverStones, "river-stones.kit.step-1"),
        piece(Step, 1, RiverStones, "river-stones.kit.step-2"),
        piece(Bed, 0, RiverStones, "river-stones.kit.bed-1"),
        piece(Bed, 1, RiverStones, "river-stones.kit.bed-2"),
        piece(Bank, 0, RiverStones, "river-stones.kit.bank-1"),
        piece(Bank, 1, RiverStones, "river-stones.kit.bank-2"),
        piece(Bar, 0, RiverStones, "river-stones.kit.bar-1"),
        piece(Bar, 1, RiverStones, "river-stones.kit.bar-2"),
        piece(
            MossyBoulder,
            0,
            OldGrowth,
            "greyhaven-old-growth.kit.boulder-mossy",
        ),
        piece(
            MossyStones,
            0,
            OldGrowth,
            "greyhaven-old-growth.kit.stones-mossy",
        ),
        piece(Pebbles, 0, OldGrowth, "greyhaven-old-growth.kit.pebbles"),
    ]
};

/// The piece of a rock's kind and variant (`None` for a variant the kind does not have).
pub fn piece_of(form: RockForm) -> Option<usize> {
    PIECES
        .iter()
        .position(|p| p.kind == form.kind && p.variant == form.variant)
}

/// Where each coarser level takes over for an unscaled piece whose descriptor states none: the
/// rock kits' 60 m and 180 m.
pub const ROCK_SWITCH: [f32; 2] = [60.0, 180.0];

/// One rock as a lane draws it: its piece, its transform and where its levels of detail are
/// measured from.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Rock {
    /// Index into [`PIECES`].
    pub piece: usize,
    /// `translate(position) · arc(+y → up) · rotate_y(rotation) · scale(scale)`
    /// ([`RockForm`]'s rule).
    pub world_from_local: Mat4,
    pub origin: Vec3,
    /// The instance's scale, which scales its switch distances as the kits' rule does.
    pub scale: f32,
}

/// `instance`'s rock, `None` for an instance that is no rock or names no piece.
pub fn place(instance: &WorldInstance) -> Option<Rock> {
    let form = instance.rock?;
    let piece = piece_of(form)?;
    let up = Vec3::from_array(form.up).normalize_or(Vec3::Y);
    let turn = Quat::from_rotation_arc(Vec3::Y, up) * Quat::from_rotation_y(instance.rotation);
    let origin = Vec3::from_array(instance.position);
    Some(Rock {
        piece,
        world_from_local: Mat4::from_scale_rotation_translation(
            Vec3::splat(instance.scale),
            turn,
            origin,
        ),
        origin,
        scale: instance.scale,
    })
}

/// A chunk's rocks placed ([`place`]), with their index in the chunk's `rocks`.
pub fn rocks(instances: &[WorldInstance]) -> Vec<(usize, Rock)> {
    instances
        .iter()
        .enumerate()
        .filter_map(|(i, instance)| Some((i, place(instance)?)))
        .collect()
}

/// Floats per packed rock: its index in the chunk's `rocks`, its piece, its scale, its origin
/// and the 16 of its column-major `world_from_local`.
pub const ROCK_FLOATS: usize = 22;

/// A chunk's rocks packed for the browser ([`ROCK_FLOATS`] floats each), as the page's
/// generation worker hands them to both lanes.
pub fn pack(instances: &[WorldInstance]) -> Vec<f32> {
    let mut packed = Vec::new();
    for (index, rock) in rocks(instances) {
        packed.extend([index as f32, rock.piece as f32, rock.scale]);
        packed.extend(rock.origin.to_array());
        packed.extend(rock.world_from_local.to_cols_array());
    }
    packed
}

/// [`pack`]'s rocks, `None` for a row naming no piece.
pub fn unpack(packed: &[f32]) -> Vec<Option<(usize, Rock)>> {
    packed
        .as_chunks::<ROCK_FLOATS>()
        .0
        .iter()
        .map(|row| {
            let piece = row[1] as usize;
            (piece < PIECES.len() && row[1] >= 0.0).then(|| {
                let mut matrix = [0.0; 16];
                matrix.copy_from_slice(&row[6..22]);
                (
                    row[0] as usize,
                    Rock {
                        piece,
                        scale: row[2],
                        origin: Vec3::new(row[3], row[4], row[5]),
                        world_from_local: Mat4::from_cols_array(&matrix),
                    },
                )
            })
        })
        .collect()
}

/// A piece's stand-in where its kit was not fetched, in the piece's frame: a flat-shaded
/// icosahedron fitted to its footprint and height, its foot sunk a quarter of its height as the
/// kits bury theirs. Positions, normals and indices.
pub fn primitive(piece: usize) -> (Vec<[f32; 3]>, Vec<[f32; 3]>, Vec<u32>) {
    let p = PIECES[piece];
    let shape = p.kind.shape(p.variant);
    let [hx, hz] = shape.half;
    let scale = Vec3::new(hx * 0.85, shape.height * 0.62, hz * 0.85);
    let lift = shape.height * 0.38;
    let t = (1.0 + 5.0_f32.sqrt()) * 0.5;
    let corners = [
        [-1.0, t, 0.0],
        [1.0, t, 0.0],
        [-1.0, -t, 0.0],
        [1.0, -t, 0.0],
        [0.0, -1.0, t],
        [0.0, 1.0, t],
        [0.0, -1.0, -t],
        [0.0, 1.0, -t],
        [t, 0.0, -1.0],
        [t, 0.0, 1.0],
        [-t, 0.0, -1.0],
        [-t, 0.0, 1.0],
    ]
    .map(|c| Vec3::from_array(c).normalize() * scale + Vec3::Y * lift);
    const FACES: [[usize; 3]; 20] = [
        [0, 11, 5],
        [0, 5, 1],
        [0, 1, 7],
        [0, 7, 10],
        [0, 10, 11],
        [1, 5, 9],
        [5, 11, 4],
        [11, 10, 2],
        [10, 7, 6],
        [7, 1, 8],
        [3, 9, 4],
        [3, 4, 2],
        [3, 2, 6],
        [3, 6, 8],
        [3, 8, 9],
        [4, 9, 5],
        [2, 4, 11],
        [6, 2, 10],
        [8, 6, 7],
        [9, 8, 1],
    ];
    let mut positions = Vec::with_capacity(60);
    let mut normals = Vec::with_capacity(60);
    for [a, b, c] in FACES {
        let (a, b, c) = (corners[a], corners[b], corners[c]);
        let normal = (b - a).cross(c - a).normalize();
        for v in [a, b, c] {
            positions.push(v.to_array());
            normals.push(normal.to_array());
        }
    }
    let indices = (0..positions.len() as u32).collect();
    (positions, normals, indices)
}

/// The pieces as the page reads them (`worldgen-wasm`'s `rock_pieces`): each one's kit release,
/// key, kind, variant, footprint and height, collision and stand-in, so the browser's lanes and
/// its Rapier world read one table.
pub fn pieces_json() -> serde_json::Value {
    let pieces: Vec<_> = PIECES
        .iter()
        .enumerate()
        .map(|(index, p)| {
            let shape = p.kind.shape(p.variant);
            let (positions, normals, indices) = primitive(index);
            json!({
                "release": p.kit.release(),
                "key": p.key,
                "kind": p.kind,
                "variant": p.variant,
                "half": shape.half,
                "height": shape.height,
                "solid": p.kind.solid(),
                "baked": p.kit.baked(),
                "mossy": p.kit.mossy(),
                "collider": match p.collider() {
                    Collider::Hull => "hull",
                    Collider::Mesh => "mesh",
                    Collider::None => "none",
                },
                "primitive": {
                    "positions": positions.concat(),
                    "normals": normals.concat(),
                    "indices": indices,
                },
            })
        })
        .collect();
    json!({ "rockFloats": ROCK_FLOATS, "switch": ROCK_SWITCH, "pieces": pieces })
}

#[cfg(test)]
mod tests {
    use super::*;
    use worldgen_core::{ChunkConfig, ChunkCoord, WorldConfig, generate_chunk};

    #[test]
    fn every_kind_and_variant_has_one_piece() {
        for kind in RockKind::ALL {
            for variant in 0..kind.shapes().len() as u8 {
                let form = RockForm {
                    kind,
                    variant,
                    up: [0.0, 1.0, 0.0],
                };
                let index = piece_of(form).unwrap_or_else(|| panic!("{kind:?} {variant}"));
                assert_eq!(PIECES[index].kind, kind);
            }
        }
        assert_eq!(
            PIECES.len(),
            RockKind::ALL
                .iter()
                .map(|k| k.shapes().len())
                .sum::<usize>()
        );
        // Solid rocks collide; debris does not.
        for p in &PIECES {
            assert_eq!(p.kind.solid(), p.collider() != Collider::None, "{p:?}");
            assert!(p.key.starts_with(match p.kit {
                KitName::CragKit => "crag.kit.",
                kit => kit.release(),
            }));
        }
    }

    #[test]
    fn a_rock_is_turned_about_its_up_then_tipped_onto_the_ground() {
        let up = Vec3::new(0.3, 1.0, -0.2).normalize();
        let instance = WorldInstance {
            position: [4.0, 2.0, -3.0],
            rotation: 0.8,
            scale: 1.5,
            species: None,
            rock: Some(RockForm {
                kind: RockKind::Block,
                variant: 1,
                up: up.to_array(),
            }),
        };
        let rock = place(&instance).unwrap();
        assert_eq!(PIECES[rock.piece].key, "limestone-rocks.kit.block-2");
        // The piece's up is the form's up, its origin the position, its size the scale.
        let axis = rock.world_from_local.transform_vector3(Vec3::Y);
        assert!((axis.normalize() - up).length() < 1e-5);
        assert!((axis.length() - 1.5).abs() < 1e-5);
        assert_eq!(
            rock.world_from_local.transform_point3(Vec3::ZERO),
            rock.origin
        );
        // Upright, the turn is the yaw about +y.
        let upright = WorldInstance {
            rock: Some(RockForm {
                up: [0.0, 1.0, 0.0],
                ..instance.rock.unwrap()
            }),
            ..instance
        };
        let x = place(&upright)
            .unwrap()
            .world_from_local
            .transform_vector3(Vec3::X);
        let expected = Quat::from_rotation_y(0.8) * Vec3::X * 1.5;
        assert!((x - expected).length() < 1e-5);
    }

    #[test]
    fn packed_rocks_unpack_to_the_placed_ones() {
        let chunk = generate_chunk(
            WorldConfig::from_seed_text("green hills"),
            ChunkCoord::new(0, 0),
            ChunkConfig::new(64.0, 16).unwrap(),
        )
        .unwrap();
        assert!(!chunk.rocks.is_empty());
        let packed = pack(&chunk.rocks);
        assert_eq!(packed.len(), chunk.rocks.len() * ROCK_FLOATS);
        let unpacked: Vec<_> = unpack(&packed).into_iter().map(Option::unwrap).collect();
        assert_eq!(unpacked, rocks(&chunk.rocks));
        let mut broken = packed[..ROCK_FLOATS].to_vec();
        broken[1] = 99.0;
        assert_eq!(unpack(&broken), vec![None]);
    }

    #[test]
    fn a_stand_in_fits_its_piece() {
        for (index, p) in PIECES.iter().enumerate() {
            let shape = p.kind.shape(p.variant);
            let (positions, normals, indices) = primitive(index);
            assert_eq!(indices.len(), 60);
            assert_eq!(normals.len(), positions.len());
            let top = positions.iter().map(|p| p[1]).fold(f32::MIN, f32::max);
            let foot = positions.iter().map(|p| p[1]).fold(f32::MAX, f32::min);
            let wide = positions.iter().map(|p| p[0].abs()).fold(0.0, f32::max);
            // The icosahedron's top vertices stand 0.85 of its radius up.
            assert!((0.85..=1.0).contains(&(top / shape.height)), "{p:?} {top}");
            assert!(foot < 0.0 && wide <= shape.half[0] + 1e-4, "{p:?}");
            // Faces wind outward.
            for (tri, n) in positions.chunks(3).zip(normals.chunks(3)) {
                let centre =
                    Vec3::from_array(tri[0]) + Vec3::from_array(tri[1]) + Vec3::from_array(tri[2]);
                let centre = centre / 3.0 - Vec3::Y * shape.height * 0.38;
                assert!(centre.dot(Vec3::from_array(n[0])) > 0.0);
            }
        }
        let json = pieces_json();
        assert_eq!(json["pieces"].as_array().unwrap().len(), PIECES.len());
        assert_eq!(json["rockFloats"], ROCK_FLOATS);
    }

    /// What the browser's mirror is checked against (`apps/web-three/tests/rocks.test.ts`): the
    /// pieces' table, a chunk's packed rocks, the stand-in collider of its first solid rock in
    /// the world, and the level choice.
    fn rocks_fixture() -> serde_json::Value {
        // The first chunk east of the origin with a solid rock.
        let chunk = (0..)
            .map(|x| {
                generate_chunk(
                    WorldConfig::from_seed_text("green hills"),
                    ChunkCoord::new(x, 0),
                    ChunkConfig::new(64.0, 16).unwrap(),
                )
                .unwrap()
            })
            .find(|chunk| chunk.rocks.iter().any(|r| r.rock.unwrap().kind.solid()))
            .unwrap();
        let packed = pack(&chunk.rocks);
        let (index, solid) = rocks(&chunk.rocks)
            .into_iter()
            .find(|(_, rock)| PIECES[rock.piece].kind.solid())
            .expect("a solid rock");
        let (positions, _, _) = primitive(solid.piece);
        let world: Vec<f32> = positions
            .iter()
            .flat_map(|p| {
                solid
                    .world_from_local
                    .transform_point3(Vec3::from_array(*p))
                    .to_array()
            })
            .collect();
        let levels: Vec<_> = [
            (10.0, 3),
            (59.0, 3),
            (61.0, 3),
            (179.0, 3),
            (500.0, 3),
            (500.0, 2),
        ]
        .into_iter()
        .map(|(distance, levels)| {
            json!({
                "distance": distance,
                "levels": levels,
                "level": render_level(&ROCK_SWITCH, levels, distance),
            })
        })
        .collect();
        rounded(json!({
            "table": pieces_json(),
            "packed": packed,
            "standIn": { "rock": index, "piece": solid.piece, "vertices": world },
            "levels": levels,
        }))
    }

    /// `value` with every fraction at 10 µm, which JSON reads back exactly.
    fn rounded(value: serde_json::Value) -> serde_json::Value {
        use serde_json::Value;
        match value {
            Value::Number(n) if n.is_f64() => {
                json!((n.as_f64().unwrap() * 1e5).round() / 1e5)
            }
            Value::Array(values) => Value::Array(values.into_iter().map(rounded).collect()),
            Value::Object(fields) => {
                Value::Object(fields.into_iter().map(|(k, v)| (k, rounded(v))).collect())
            }
            other => other,
        }
    }

    /// `render::level_at`, without the renderer.
    fn render_level(switch: &[f32], levels: usize, distance: f32) -> usize {
        switch
            .iter()
            .position(|&end| distance < end)
            .unwrap_or(switch.len())
            .min(levels.saturating_sub(1))
    }

    /// The committed fixture holds these values; `WORLDGEN_WRITE_FIXTURES=1` rewrites it.
    #[test]
    fn the_rocks_fixture_holds_the_table_and_a_chunk() {
        let path = concat!(env!("CARGO_MANIFEST_DIR"), "/fixtures/rocks.json");
        let expected = rocks_fixture();
        if std::env::var_os("WORLDGEN_WRITE_FIXTURES").is_some() {
            let text = serde_json::to_string(&expected).expect("json");
            std::fs::write(path, text + "\n").expect("write the fixture");
        }
        let committed: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(path).expect("the fixture"))
                .expect("json");
        assert_eq!(
            committed, expected,
            "the rocks changed: WORLDGEN_WRITE_FIXTURES=1 rewrites {path}"
        );
    }
}
