//! Image quality of a route frame against the full-source reference frame,
//! with the measures of render-engine's terrain LOD report (render-engine
//! #216, `docs/terrain-lod.md`) so the numbers compare.

use std::collections::VecDeque;

/// A pixel is off when any channel differs from the reference by more than this.
pub const OFF_THRESHOLD: u8 = 8;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FrameQuality {
    /// Share of pixels off the reference (0..1).
    pub off: f64,
    /// Sky pixels enclosed by terrain (4-connected, touching no frame edge)
    /// where the reference has terrain: seams and cracks. A crack that runs
    /// out to the silhouette joins the open sky, so this is a lower bound.
    pub holes: u64,
}

/// The clear colour's 8-bit sRGB value (the frame is an sRGB target cleared
/// to the linear sky colour).
pub fn sky_srgb(linear: [f32; 3]) -> [u8; 3] {
    linear.map(|channel| {
        let encoded = if channel <= 0.003_130_8 {
            channel * 12.92
        } else {
            1.055 * channel.powf(1.0 / 2.4) - 0.055
        };
        (encoded.clamp(0.0, 1.0) * 255.0).round() as u8
    })
}

/// Compares two RGBA8 frames of `width` x `height`.
pub fn compare(
    reference: &[u8],
    candidate: &[u8],
    width: usize,
    height: usize,
    sky: [u8; 3],
) -> FrameQuality {
    let pixels = width * height;
    assert_eq!(reference.len(), pixels * 4);
    assert_eq!(candidate.len(), pixels * 4);
    let is_sky = |frame: &[u8], index: usize| {
        let pixel = &frame[index * 4..index * 4 + 3];
        pixel
            .iter()
            .zip(sky)
            .all(|(value, sky)| value.abs_diff(sky) <= 1)
    };

    let off = (0..pixels)
        .filter(|&index| {
            reference[index * 4..index * 4 + 3]
                .iter()
                .zip(&candidate[index * 4..index * 4 + 3])
                .any(|(a, b)| a.abs_diff(*b) > OFF_THRESHOLD)
        })
        .count();

    // Sky reachable from the frame edge through the candidate's sky.
    let mut open = vec![false; pixels];
    let mut queue = VecDeque::new();
    for index in (0..width)
        .flat_map(|x| [x, (height - 1) * width + x])
        .chain((0..height).flat_map(|y| [y * width, y * width + width - 1]))
    {
        if !open[index] && is_sky(candidate, index) {
            open[index] = true;
            queue.push_back(index);
        }
    }
    while let Some(index) = queue.pop_front() {
        let (x, y) = (index % width, index / width);
        let neighbours = [
            (x > 0).then(|| index - 1),
            (x + 1 < width).then(|| index + 1),
            (y > 0).then(|| index - width),
            (y + 1 < height).then(|| index + width),
        ];
        for next in neighbours.into_iter().flatten() {
            if !open[next] && is_sky(candidate, next) {
                open[next] = true;
                queue.push_back(next);
            }
        }
    }
    let holes = (0..pixels)
        .filter(|&index| !open[index] && is_sky(candidate, index) && !is_sky(reference, index))
        .count();

    FrameQuality {
        off: off as f64 / pixels as f64,
        holes: holes as u64,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SKY: [u8; 3] = [10, 20, 30];
    const ROCK: [u8; 3] = [120, 110, 100];

    fn frame(width: usize, height: usize, paint: impl Fn(usize, usize) -> [u8; 3]) -> Vec<u8> {
        (0..height)
            .flat_map(|y| (0..width).map(move |x| (x, y)))
            .flat_map(|(x, y)| {
                let [r, g, b] = paint(x, y);
                [r, g, b, 255]
            })
            .collect()
    }

    #[test]
    fn identical_frames_have_no_error() {
        let reference = frame(8, 6, |x, _| if x < 4 { SKY } else { ROCK });
        let quality = compare(&reference, &reference, 8, 6, SKY);
        assert_eq!(quality, FrameQuality { off: 0.0, holes: 0 });
    }

    #[test]
    fn enclosed_sky_is_a_hole_and_open_sky_is_a_silhouette_change() {
        // Rock below row 2; the candidate opens a crack enclosed in the rock
        // and lowers the silhouette at the left edge.
        let reference = frame(8, 6, |_, y| if y < 2 { SKY } else { ROCK });
        let candidate = frame(8, 6, |x, y| match (x, y) {
            (4, 4) | (5, 4) => SKY,
            (0, 2) => SKY,
            (_, y) if y < 2 => SKY,
            _ => ROCK,
        });
        let quality = compare(&reference, &candidate, 8, 6, SKY);
        assert_eq!(quality.holes, 2);
        assert_eq!(quality.off, 3.0 / 48.0);
    }

    #[test]
    fn sky_colour_is_srgb_encoded() {
        assert_eq!(sky_srgb([0.0, 1.0, 0.5]), [0, 255, 188]);
    }
}
