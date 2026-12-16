//! Plan-space furniture envelopes in metres, shared by collision and rendering.
//! Each item's origin is the centre of its base. Keep the primary aisle clear.
use crate::BuildingPlan;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Furnishing {
    Floor,
    Table,
    Chair,
    Bench,
    Sofa,
    Plant,
    Flower,
}

#[derive(Clone, Copy, Debug)]
pub struct Fixture {
    pub kind: Furnishing,
    pub base: [f32; 3],
    pub size: [f32; 3],
    pub quarter: u8,
}

impl Furnishing {
    pub fn key(self) -> &'static str {
        match self {
            Self::Floor => "outpost-floor.kit.tile",
            Self::Table => "infinigen-table",
            Self::Chair => "infinigen-chair",
            Self::Bench => "infinigen-bench",
            Self::Sofa => "infinigen-sofa",
            Self::Flower => "infinigen-flower",
            Self::Plant => "infinigen-plant",
        }
    }
}

impl BuildingPlan {
    pub fn fixtures(self) -> Vec<Fixture> {
        use Furnishing::*;
        let mut items = Vec::new();
        let mut place = |kind, x, y, z, size, quarter| {
            items.push(Fixture {
                kind,
                base: [x, y, z],
                size,
                quarter,
            })
        };
        let [width, depth] = self.footprint();
        let (hx, hz) = (width * 0.5, depth * 0.5);
        for row in 0..depth as usize {
            place(
                Floor,
                0.0,
                -0.03,
                row as f32 + 0.5 - hz,
                [width - 0.42, 0.03, 1.0],
                0,
            );
        }
        let work = self == Self::Smithy;
        let x = if work { -1.58 } else { -2.15 };
        let z = if work { -hz + 1.0 } else { -0.42 };
        let height = if work { 0.92 } else { 0.78 };
        place(
            Table,
            x,
            0.0,
            z,
            [if work { 1.88 } else { 1.65 }, height, 0.88],
            0,
        );
        place(Bench, x, 0.0, z + 0.9, [1.48, 0.94, 0.52], 2);
        if !work {
            for dx in [-0.48, 0.48] {
                place(Chair, x + dx, 0.0, z - 0.87, [0.51, 0.98, 0.54], 0);
            }
            place(Flower, x, height, z, [0.36, 0.46, 0.36], 0);
            place(Sofa, hx - 1.04, 0.0, 0.40, [2.12, 1.04, 0.98], 3);
        } else {
            place(Table, hx - 0.94, 0.0, 0.0, [2.5, height, 0.94], 3);
            place(Chair, hx - 1.85, 0.0, 0.0, [0.53, 1.0, 0.54], 1);
        }
        if self == Self::Farmhouse {
            place(Bench, 2.38, 0.0, 2.44, [1.7, 0.94, 0.52], 2);
            place(Table, 2.45, 0.0, -2.61, [1.6, 0.78, 0.76], 0);
        }
        place(Plant, -hx + 0.91, 0.0, hz - 0.98, [0.85, 1.23, 0.85], 1);
        place(
            Plant,
            hx - 0.90,
            0.0,
            -hz + if self == Self::Farmhouse { 1.92 } else { 0.92 },
            [0.75, 1.12, 0.75],
            2,
        );
        items
    }
}
