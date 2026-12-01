//! Synthetic geography fixtures in the MMORPG geography-fixture format, for
//! the erosion workbench's demo (`erode_fixture --synthetic`) and tests.

use serde_json::{Value, json};
use worldgen_core::{GeographyFixture, ImportedGeography};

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
        },
        "protection": {
            "height": grid(|c, r| protection(kind, c, r).0),
            "erosion": grid(|c, r| protection(kind, c, r).1),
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
