//! Synthetic geography fixtures in the MMORPG geography-fixture format (feature
//! `synthetic`, #137): the erosion and scatter workbenches' demos and tests use
//! them, and consumers run the real amplify → erode → scatter chain on them
//! (`docs/scatter.md`, "Synthetic fixtures as API").

use crate::{GeographyFixture, ImportedGeography};
use serde_json::{Value, json};

pub const STEP: i64 = 400;
pub const ORIGIN: [i64; 2] = [-4_000, 2_000];

/// What the synthetic window looks like.
#[allow(dead_code, reason = "each user builds only some of them")]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Synthetic {
    /// A river valley between rough hillsides: a cliff band, a level pad, a
    /// road, a lake, a flat plateau, an authored closed hollow and a block
    /// whose erosion (not height) is locked.
    Valley,
    /// One level plain, all free.
    Flat,
    /// One steep, rough slope, all free.
    Steep,
    /// The valley with every sample exact in both layers.
    Locked,
}

pub const COLUMNS: i64 = 72;
pub const ROWS: i64 = 56;
pub const RIVER_COLUMN: i64 = 36;
pub const ROAD_ROW: i64 = 30;
pub const HOLLOW: (i64, i64) = (14, 12);
pub const ROCK_GARDEN: [i64; 4] = [44, 40, 48, 44];
pub const PAD: [i64; 4] = [60, 8, 64, 12];
pub const LAKE: (i64, i64) = (20, 44);

pub fn at(c: i64, r: i64) -> (i64, i64) {
    (ORIGIN[0] + c * STEP, ORIGIN[1] + r * STEP)
}

fn inside([c0, r0, c1, r1]: [i64; 4], c: i64, r: i64) -> bool {
    (c0..c1).contains(&c) && (r0..r1).contains(&r)
}

fn rough(c: i64, r: i64) -> i64 {
    ((c * 7 + r * 13) % 17) * 9 + ((c * 3 + r * 5) % 7) * 11
}

/// Centimetres.
fn height(kind: Synthetic, c: i64, r: i64) -> i64 {
    match kind {
        Synthetic::Flat => 5_000,
        Synthetic::Steep => 9_000 - 160 * c - 40 * r + rough(c, r) * 2,
        Synthetic::Valley | Synthetic::Locked => {
            if inside(PAD, c, r) {
                return 6_400;
            }
            if c < 8 {
                return 4_600;
            }
            let across = (c - RIVER_COLUMN).abs();
            let mut h = 3_000 - 20 * r + 45 * across + rough(c, r);
            if c > 52 {
                h += 180 * (c - 52);
            }
            let (hc, hr) = HOLLOW;
            let d = (c - hc).abs().max((r - hr).abs());
            if d <= 2 {
                h -= 100 * (3 - d);
            }
            h
        }
    }
}

fn area(c: i64, _: i64) -> u16 {
    if c >= 52 {
        9
    } else if c < RIVER_COLUMN {
        3
    } else {
        7
    }
}

/// `(height, erosion)` protection classes.
fn protection(kind: Synthetic, c: i64, r: i64) -> (u8, u8) {
    match kind {
        Synthetic::Flat | Synthetic::Steep => (0, 0),
        Synthetic::Locked => (2, 2),
        Synthetic::Valley => {
            let (lc, lr) = LAKE;
            let lake = (c - lc).abs() <= 1 && (r - lr).abs() <= 1;
            if inside(PAD, c, r) || r == ROAD_ROW || c == RIVER_COLUMN || lake {
                (2, 2)
            } else if inside(ROCK_GARDEN, c, r) {
                (0, 2)
            } else if (r - ROAD_ROW).abs() == 1 {
                (1, 1)
            } else {
                (0, 0)
            }
        }
    }
}

/// The valley's scatter rules, as the producer's policy names them:
/// `(bit, name, scatter class, cosmetic class)`.
pub const RULES: [(u32, &str, &str, &str); 9] = [
    (0, "water", "exact", "free"),
    (1, "road", "exact", "free"),
    (2, "road-bank", "blend", "free"),
    (3, "pad", "exact", "free"),
    (4, "forest", "blend", "free"),
    (5, "rockfield", "blend", "free"),
    (6, "terrain-patch", "exact", "exact"),
    (7, "site", "exact", "free"),
    (8, "placement", "exact", "free"),
];
pub const FOREST: [i64; 4] = [8, 2, 30, 22];
pub const ROCKFIELD: [i64; 4] = [40, 36, 52, 48];
pub const PATCH: [i64; 4] = [10, 50, 14, 54];
pub const PLACEMENT: (i64, i64) = (24, 36);
pub const SITE: (i64, i64) = (60, 40);

/// Rule bits of a valley sample.
fn rules(kind: Synthetic, c: i64, r: i64) -> u64 {
    if kind != Synthetic::Valley {
        return 0;
    }
    let (lc, lr) = LAKE;
    let mut bits = 0u64;
    let mut set = |bit: u32, on: bool| bits |= u64::from(on) << bit;
    set(
        0,
        c == RIVER_COLUMN || ((c - lc).abs() <= 1 && (r - lr).abs() <= 1),
    );
    set(1, r == ROAD_ROW);
    set(2, (r - ROAD_ROW).abs() == 1);
    set(3, inside(PAD, c, r));
    set(4, inside(FOREST, c, r));
    set(5, inside(ROCKFIELD, c, r));
    set(6, inside(PATCH, c, r));
    set(7, (c, r) == SITE);
    set(8, (c, r) == PLACEMENT);
    bits
}

/// The strictest class of a sample's rules on one layer (2 scatter, 3
/// cosmetic in [`RULES`]); the locked valley is exact everywhere.
fn scatter_class(kind: Synthetic, c: i64, r: i64, layer: usize) -> u8 {
    if kind == Synthetic::Locked {
        return 2;
    }
    let bits = rules(kind, c, r);
    RULES
        .iter()
        .filter(|rule| bits >> rule.0 & 1 == 1)
        .map(|rule| match if layer == 2 { rule.2 } else { rule.3 } {
            "exact" => 2,
            "blend" => 1,
            _ => 0,
        })
        .max()
        .unwrap_or(0)
}

fn grid<T: Into<Value>>(value: impl Fn(i64, i64) -> T) -> Vec<Value> {
    (0..ROWS)
        .flat_map(|r| (0..COLUMNS).map(move |c| (c, r)))
        .map(|(c, r)| value(c, r).into())
        .collect()
}

pub fn import(fixture: Value) -> ImportedGeography {
    let fixture: GeographyFixture = serde_json::from_value(fixture).expect("a valid fixture");
    ImportedGeography::from_fixture(fixture).expect("an importable fixture")
}

/// The fixture as JSON, with road, river and lake profiles sampled from its
/// own authored ground as the producer does.
pub fn fixture(kind: Synthetic) -> Value {
    let mut fixture = json!({
        "format": "mmorpg.greyhaven.geography-fixture",
        "version": 1,
        "fingerprint": format!("synthetic-{kind:?}").to_lowercase(),
        "contentRevision": "synthetic",
        "window": {"origin": ORIGIN, "step": STEP, "columns": COLUMNS, "rows": ROWS},
        "layers": {
            "height": grid(|c, r| height(kind, c, r)),
            "area": grid(area),
            "biome": grid(|_, r| (r / 8 % 2) as u8),
            "rules": grid(|c, r| rules(kind, c, r)),
        },
        "protection": {
            "height": grid(|c, r| protection(kind, c, r).0),
            "erosion": grid(|c, r| protection(kind, c, r).1),
            "scatter": grid(|c, r| scatter_class(kind, c, r, 2)),
            "cosmetic": grid(|c, r| scatter_class(kind, c, r, 3)),
        },
        "subject": {"area": 3, "name": "Synthetic"},
        "seeds": {"region": {"value": "0x45524f44"}},
    });
    if matches!(kind, Synthetic::Flat | Synthetic::Steep) {
        return fixture;
    }
    let geography = import(fixture.clone());
    let (_, road_z) = at(0, ROAD_ROW);
    let road: Vec<Value> = (0..(COLUMNS - 1) * STEP / 100)
        .map(|k| {
            let x = ORIGIN[0] + k * 100;
            json!([k * 100, x, road_z, geography.ground_at(x, road_z)])
        })
        .collect();
    let (river_x, _) = at(RIVER_COLUMN, 0);
    let mut surface = i64::MIN;
    let mut river: Vec<Value> = (0..(ROWS - 1) * STEP / 100)
        .rev()
        .map(|k| {
            let z = ORIGIN[1] + k * 100;
            let ground = i64::from(geography.ground_at(river_x, z));
            surface = surface.max(ground + 60);
            json!([k * 100, river_x, z, ground, surface])
        })
        .collect();
    river.reverse();
    let (lake_x, lake_z) = at(LAKE.0, LAKE.1);
    fixture["rules"] = json!(RULES
        .iter()
        .map(|(bit, name, scatter, cosmetic)| json!({"bit": bit, "name": name, "scatter": scatter, "cosmetic": cosmetic}))
        .collect::<Vec<_>>());
    let (px, pz) = at(PLACEMENT.0, PLACEMENT.1);
    fixture["edits"] = json!([{"id": "synthetic-crate", "at": [px, pz], "rule": "placement", "source": "synthetic"}]);
    let (sx, sz) = at(SITE.0, SITE.1);
    fixture["sites"] = json!([{"id": "1", "kind": "landmark", "name": "synthetic cairn", "at": [sx, sz, geography.ground_at(sx, sz)]}]);
    fixture["roads"] = json!([{"name": "Valley Road", "points": [], "profile": road}]);
    fixture["hydrology"] = json!({
        "riverDepth": 70,
        "rivers": [{"name": "Valley Run", "halfWidth": 200, "points": [], "profile": river}],
        "lakes": [{
            "name": "Valley Tarn",
            "centre": [lake_x, lake_z],
            "radii": [300, 300],
            "surface": geography.ground_at(lake_x, lake_z) + 100,
        }],
        "fords": [],
        "bridges": [],
    });
    fixture
}
