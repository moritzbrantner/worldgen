//! Plane geometry of the plan: bounds, oriented rectangles (plots) and
//! polylines with a width (roads and streets), in world x and z.

use crate::math::StableMath;

use serde::Serialize;

/// Axis-aligned bounds in world x and z.
#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
pub struct Bounds {
    pub min: [f32; 2],
    pub max: [f32; 2],
}

impl Bounds {
    pub const EMPTY: Self = Self {
        min: [f32::INFINITY; 2],
        max: [f32::NEG_INFINITY; 2],
    };

    pub fn around(points: impl IntoIterator<Item = [f32; 2]>) -> Self {
        points
            .into_iter()
            .fold(Self::EMPTY, |bounds, p| bounds.with(p))
    }

    pub fn with(self, [x, z]: [f32; 2]) -> Self {
        Self {
            min: [self.min[0].min(x), self.min[1].min(z)],
            max: [self.max[0].max(x), self.max[1].max(z)],
        }
    }

    pub fn union(self, other: Self) -> Self {
        Self {
            min: [self.min[0].min(other.min[0]), self.min[1].min(other.min[1])],
            max: [self.max[0].max(other.max[0]), self.max[1].max(other.max[1])],
        }
    }

    pub fn grow(self, by: f32) -> Self {
        Self {
            min: [self.min[0] - by, self.min[1] - by],
            max: [self.max[0] + by, self.max[1] + by],
        }
    }

    pub fn intersects(&self, other: &Self) -> bool {
        self.min[0] <= other.max[0]
            && other.min[0] <= self.max[0]
            && self.min[1] <= other.max[1]
            && other.min[1] <= self.max[1]
    }

    pub fn contains(&self, [x, z]: [f32; 2]) -> bool {
        (self.min[0]..=self.max[0]).contains(&x) && (self.min[1]..=self.max[1]).contains(&z)
    }
}

/// An oriented rectangle: centre, half extents along its own x and z, and
/// yaw, in [`crate::BuildingPlacement`]'s convention: its +z (a plot's front)
/// faces world `[sin, cos]` of the yaw.
#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
pub struct Rect {
    pub centre: [f32; 2],
    pub half: [f32; 2],
    pub yaw: f32,
}

impl Rect {
    /// The rectangle whose front (+z) faces world direction `front` (a unit
    /// vector) with its front edge's middle at `front_middle`.
    pub fn behind(front_middle: [f32; 2], front: [f32; 2], half: [f32; 2]) -> Self {
        Self {
            centre: [
                front_middle[0] - front[0] * half[1],
                front_middle[1] - front[1] * half[1],
            ],
            half,
            yaw: front[0].stable_atan2(front[1]),
        }
    }

    /// World `(x, z)` in the rectangle's frame.
    pub fn local(&self, [x, z]: [f32; 2]) -> [f32; 2] {
        let (sin, cos) = self.yaw.stable_sin_cos();
        let (dx, dz) = (x - self.centre[0], z - self.centre[1]);
        // The inverse of `world`'s turn, as `in_clearing`.
        [dx * cos - dz * sin, dx * sin + dz * cos]
    }

    /// A point of the rectangle's frame in the world.
    pub fn world(&self, [x, z]: [f32; 2]) -> [f32; 2] {
        let (sin, cos) = self.yaw.stable_sin_cos();
        [
            self.centre[0] + x * cos + z * sin,
            self.centre[1] - x * sin + z * cos,
        ]
    }

    pub fn contains(&self, point: [f32; 2]) -> bool {
        let [x, z] = self.local(point);
        x.abs() <= self.half[0] && z.abs() <= self.half[1]
    }

    /// How far outside the rectangle `point` lies, metres; 0 inside.
    pub fn outside(&self, point: [f32; 2]) -> f32 {
        let [x, z] = self.local(point);
        (x.abs() - self.half[0])
            .max(0.0)
            .stable_hypot((z.abs() - self.half[1]).max(0.0))
    }

    pub fn corners(&self) -> [[f32; 2]; 4] {
        let [hx, hz] = self.half;
        [[-hx, -hz], [hx, -hz], [hx, hz], [-hx, hz]].map(|c| self.world(c))
    }

    pub fn bounds(&self) -> Bounds {
        Bounds::around(self.corners())
    }

    /// The rectangle `by` metres larger on every side.
    pub fn grow(&self, by: f32) -> Self {
        Self {
            half: [self.half[0] + by, self.half[1] + by],
            ..*self
        }
    }

    /// As `[x, z, half x, half z, yaw]`, [`crate::BuildingPlacement::clearing`]'s form.
    pub fn as_clearing(&self) -> [f32; 5] {
        [
            self.centre[0],
            self.centre[1],
            self.half[0],
            self.half[1],
            self.yaw,
        ]
    }

    /// Whether the two rectangles overlap (separating axes).
    pub fn overlaps(&self, other: &Self) -> bool {
        let separated = |a: &Self, b: &Self| {
            let local = b.corners().map(|c| a.local(c));
            (0..2).any(|axis| {
                local.iter().all(|p| p[axis] > a.half[axis])
                    || local.iter().all(|p| p[axis] < -a.half[axis])
            })
        };
        !separated(self, other) && !separated(other, self)
    }

    /// Whether segment `a`–`b` passes through the rectangle (Liang–Barsky in
    /// its frame).
    pub fn crosses(&self, a: [f32; 2], b: [f32; 2]) -> bool {
        let (p, q) = (self.local(a), self.local(b));
        let d = [q[0] - p[0], q[1] - p[1]];
        let (mut enter, mut leave) = (0.0f32, 1.0f32);
        for axis in 0..2 {
            let half = self.half[axis];
            if d[axis].abs() < 1e-9 {
                if p[axis].abs() > half {
                    return false;
                }
                continue;
            }
            let t0 = (-half - p[axis]) / d[axis];
            let t1 = (half - p[axis]) / d[axis];
            enter = enter.max(t0.min(t1));
            leave = leave.min(t0.max(t1));
            if enter > leave {
                return false;
            }
        }
        true
    }
}

/// Distance from `p` to segment `a`–`b`.
pub fn segment_distance(p: [f32; 2], a: [f32; 2], b: [f32; 2]) -> f32 {
    let d = [b[0] - a[0], b[1] - a[1]];
    let length = d[0] * d[0] + d[1] * d[1];
    let t = if length > 0.0 {
        (((p[0] - a[0]) * d[0] + (p[1] - a[1]) * d[1]) / length).clamp(0.0, 1.0)
    } else {
        0.0
    };
    (p[0] - a[0] - d[0] * t).stable_hypot(p[1] - a[1] - d[1] * t)
}

/// Distance from `p` to a polyline.
pub fn polyline_distance(p: [f32; 2], points: &[[f32; 2]]) -> f32 {
    match points {
        [] => f32::INFINITY,
        [only] => (p[0] - only[0]).stable_hypot(p[1] - only[1]),
        _ => points
            .windows(2)
            .map(|pair| segment_distance(p, pair[0], pair[1]))
            .fold(f32::INFINITY, f32::min),
    }
}

/// `points` simplified by the Ramer–Douglas–Peucker algorithm: the fewest
/// of them, ends kept, that leave none of the rest farther than `tolerance`
/// from the line. A least-cost route's lattice steps zigzag where the
/// ground is even; this keeps its bends and drops the steps.
pub fn simplify(points: &[[f32; 2]], tolerance: f32) -> Vec<[f32; 2]> {
    if points.len() < 3 || tolerance <= 0.0 {
        return points.to_vec();
    }
    let mut keep = vec![false; points.len()];
    keep[0] = true;
    keep[points.len() - 1] = true;
    let mut spans = vec![(0, points.len() - 1)];
    while let Some((first, last)) = spans.pop() {
        let (mut farthest, mut index) = (0.0f32, first);
        for (k, &point) in points.iter().enumerate().take(last).skip(first + 1) {
            let distance = segment_distance(point, points[first], points[last]);
            if distance > farthest {
                (farthest, index) = (distance, k);
            }
        }
        if farthest > tolerance {
            keep[index] = true;
            spans.push((first, index));
            spans.push((index, last));
        }
    }
    points
        .iter()
        .zip(keep)
        .filter_map(|(&point, keep)| keep.then_some(point))
        .collect()
}

/// `points` rounded by `passes` of Chaikin's corner cutting, ends kept.
pub fn chaikin(points: &[[f32; 2]], passes: u32) -> Vec<[f32; 2]> {
    let mut points = points.to_vec();
    for _ in 0..passes {
        if points.len() < 3 {
            break;
        }
        let mut next = Vec::with_capacity(points.len() * 2);
        next.push(points[0]);
        for pair in points.windows(2) {
            let [a, b] = [pair[0], pair[1]];
            next.push([a[0] * 0.75 + b[0] * 0.25, a[1] * 0.75 + b[1] * 0.25]);
            next.push([a[0] * 0.25 + b[0] * 0.75, a[1] * 0.25 + b[1] * 0.75]);
        }
        next.push(*points.last().unwrap());
        // The first and last cuts sit on the end segments; drop them so the
        // ends keep their direction.
        next.remove(1);
        next.remove(next.len() - 2);
        points = next;
    }
    points
}

pub fn direction(from: [f32; 2], to: [f32; 2]) -> [f32; 2] {
    let d = [to[0] - from[0], to[1] - from[1]];
    let length = d[0].stable_hypot(d[1]).max(1e-6);
    [d[0] / length, d[1] / length]
}

pub fn along(from: [f32; 2], direction: [f32; 2], distance: f32) -> [f32; 2] {
    [
        from[0] + direction[0] * distance,
        from[1] + direction[1] * distance,
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rectangles_turn_overlap_and_cross_like_their_corners_say() {
        let rect = Rect {
            centre: [10.0, 5.0],
            half: [4.0, 2.0],
            yaw: 0.6,
        };
        for corner in rect.corners() {
            assert!(rect.outside(corner) < 1e-4);
        }
        let back = rect.world(rect.local([3.0, -7.0]));
        assert!((back[0] - 3.0).abs() < 1e-4 && (back[1] + 7.0).abs() < 1e-4);
        let far = Rect {
            centre: [30.0, 5.0],
            ..rect
        };
        assert!(!rect.overlaps(&far));
        assert!(rect.overlaps(&Rect {
            centre: [13.0, 6.0],
            ..rect
        }));
        assert!(rect.crosses([0.0, 5.0], [20.0, 5.0]));
        assert!(!rect.crosses([0.0, 20.0], [20.0, 20.0]));
        // A rectangle's front faces its yaw's direction.
        let front = [0.6f32.stable_sin(), 0.6f32.stable_cos()];
        let behind = Rect::behind([0.0, 0.0], front, [3.0, 5.0]);
        let middle = behind.world([0.0, 5.0]);
        assert!(middle[0].abs() < 1e-4 && middle[1].abs() < 1e-4);
    }

    #[test]
    fn chaikin_keeps_the_ends_and_rounds_the_corners() {
        let points = [[0.0, 0.0], [10.0, 0.0], [10.0, 10.0]];
        let round = chaikin(&points, 2);
        assert_eq!(round.first(), Some(&[0.0, 0.0]));
        assert_eq!(round.last(), Some(&[10.0, 10.0]));
        assert!(round.len() > points.len());
        assert!(polyline_distance([10.0, 0.0], &round) > 1.0);
    }
}
