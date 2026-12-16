//! Apply the same render-engine dither pair to every primitive of a level.
use render_engine::world::{Instance, InstanceId, World};
use worldgen_forest::LevelState;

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
