//! The levels of detail: switch distances and the dithered cross-fade before each.

/// The switch distances of a kit without a descriptor (the nature kit's bushes): render-engine's
/// vegetation benchmark's.
pub const BUSH_SWITCH: [f32; 2] = [40.0, 120.0];

/// The tree kits' switch distances where their descriptor names none: its usual
/// `referenceMaxDistance`s.
pub const TREE_SWITCH: [f32; 2] = [90.0, 300.0];

/// The share of each switch distance, before it, over which the outgoing level dissolves into
/// the incoming one.
pub const FADE_BAND: f32 = 0.08;

/// Cross-fade steps: the fade is kept in steps of `1 / FADE_STEPS`, so a camera standing still
/// edits nothing and one moving edits a tree about once every `FADE_BAND · switch / FADE_STEPS`
/// metres.
pub const FADE_STEPS: u8 = 16;

/// The scale of the switch distances per quality profile (render-engine's names): the high
/// profile draws the kits' own distances.
pub fn lod_scale(profile: &str) -> f32 {
    match profile {
        "low" => 0.5,
        "medium" => 0.7,
        _ => 1.0,
    }
}

/// Which levels a plant draws: `level` whole when `step` is 0, else cross-faded into
/// `level + 1` at `step / FADE_STEPS`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct LevelState {
    pub level: u8,
    pub step: u8,
}

impl LevelState {
    /// The levels to draw and their render-engine fades (`Appearance::fade`): the outgoing level
    /// keeps `1 − t` of its pixels, the incoming one exactly the others (`−t`).
    pub fn draws(self) -> impl Iterator<Item = (usize, f32)> {
        let level = usize::from(self.level);
        let t = f32::from(self.step) / f32::from(FADE_STEPS);
        let next = (self.step > 0).then_some((level + 1, -t));
        std::iter::once((level, 1.0 - t)).chain(next)
    }
}

/// The level state at `distance` for `switch` distances (already scaled) and `levels` levels.
pub fn levels_at(switch: &[f32], levels: usize, distance: f32) -> LevelState {
    let last = levels.saturating_sub(1);
    let level = switch.iter().filter(|&&s| distance >= s).count().min(last);
    let step = match switch.get(level) {
        Some(&s) if level < last && distance > (1.0 - FADE_BAND) * s => {
            let t = (distance - (1.0 - FADE_BAND) * s) / (FADE_BAND * s);
            (t * f32::from(FADE_STEPS)).round() as u8
        }
        _ => 0,
    };
    if step >= FADE_STEPS {
        // Wholly the next level: drawn so, without a dither.
        return LevelState {
            level: (level + 1).min(last) as u8,
            step: 0,
        };
    }
    LevelState {
        level: level as u8,
        step,
    }
}
