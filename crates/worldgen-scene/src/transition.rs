//! Link kit levels for shadows and reflections and apply a shared dither pair to their parts.
use render_engine::world::{CoarserLevel, Instance, InstanceId, MeshId, ShadowCasting, World};
use worldgen_forest::LevelState;

/// Retained placements are immutable until the chunk or layer is cleared.
/// Only eye position and quality affect distance selection, even when the
/// camera turns or wind and lighting continue to animate.
#[derive(Debug, Default)]
pub(crate) struct LodView(Option<(glam::Vec3, f32)>);

impl LodView {
    pub fn changed(&mut self, eye: glam::Vec3, scale: f32) -> bool {
        self.0.replace((eye, scale)) != Some((eye, scale))
    }

    pub fn clear(&mut self) {
        self.0 = None;
    }
}

/// The first far sun cascade, counting outwards from zero.
pub const FAR_SHADOW_CASCADE: usize = 2;

/// Resolve the reflection and shadow geometry once when a kit is uploaded.
/// A proxy inherits this mesh's material and transform, so the caller matches
/// parts by kit material. Keep the camera mesh for local lights and close sun
/// shadows. In the second cascade use at least LOD1 where that part exists.
/// Beyond it only large objects cast, through the final level's matching part.
pub(crate) fn link_part<T>(
    world: &mut World,
    mesh: MeshId,
    levels: &[Vec<T>],
    level: usize,
    casts_far: bool,
    matching: impl Fn(&[T]) -> Option<MeshId>,
) -> ShadowCasting {
    let mut shadow = ShadowCasting::ALL;
    if let Some(next) = levels.get(level + 1) {
        let proxy = matching(next);
        world.set_coarser_level(
            mesh,
            Some(proxy.map_or(CoarserLevel::Dropped, CoarserLevel::Mesh)),
        );
        if level == 0 {
            shadow.proxies[1] = proxy;
        }
    }
    let last = levels.len() - 1;
    if !casts_far {
        shadow.sun_cascades = FAR_SHADOW_CASCADE as u8;
    } else if level < last {
        if let Some(shell) = matching(&levels[last]) {
            shadow.proxies[FAR_SHADOW_CASCADE..].fill(Some(shell));
        } else {
            shadow.sun_cascades = FAR_SHADOW_CASCADE as u8;
        }
    }
    shadow
}

/// Reuse retained slots during a fade. Only the surplus slots leave the world.
pub(crate) fn show<I: IntoIterator<Item = Instance>>(
    world: &mut World,
    handles: &mut Vec<InstanceId>,
    state: Option<LevelState>,
    mut instances: impl FnMut(usize) -> I,
) -> u32 {
    let mut count = 0;
    for (index, fade) in state.into_iter().flat_map(LevelState::draws) {
        for mut instance in instances(index) {
            instance.appearance.fade = fade;
            if let Some(&id) = handles.get(count) {
                world.set_instance(id, instance);
            } else {
                handles.push(world.add_instance(instance));
            }
            count += 1;
        }
    }
    let edits = handles.len() as u32;
    for id in handles.drain(count..) {
        world.remove_instance(id);
    }
    edits
}

#[cfg(test)]
mod tests {
    use super::*;
    use render_engine::mesh::{MeshData, Shape};

    #[test]
    fn missing_middle_part_keeps_its_near_shadow_and_never_uses_an_unrelated_mesh() {
        let mut world = World::mirrored();
        let mut mesh = || {
            world.add_mesh(&MeshData::shape(Shape::Sphere {
                radius: 1.0,
                sectors: 4,
                stacks: 3,
            }))
        };
        let (card, bark, hull) = (mesh(), mesh(), mesh());
        let levels = [vec![(0, card)], vec![(1, bark)], vec![(1, hull)]];
        let cast = link_part(&mut world, card, &levels, 0, true, |parts| {
            parts.iter().find(|p| p.0 == 0).map(|p| p.1)
        });
        assert_eq!(cast.proxies, [None; 4]);
        assert_eq!(cast.sun_cascades, 2);
        let small = link_part(&mut world, bark, &levels, 1, false, |parts| {
            Some(parts[0].1)
        });
        assert_eq!(small.proxies, [None; 4]);
        assert_eq!(small.sun_cascades, 2);
    }
}
