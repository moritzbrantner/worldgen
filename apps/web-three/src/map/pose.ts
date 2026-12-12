/**
 * Where the camera is and which way it looks on the ground plane (#195): written once a frame by
 * `MapPose` inside the canvas, read by the maps a few times a second. Plain mutable state, not
 * React state.
 */
export type MapPoseState = {
  /** Whether the canvas has written a pose since the page loaded. */
  known: boolean;
  x: number;
  z: number;
  /** The view direction on the ground plane (unit, +x east, +z south). */
  headingX: number;
  headingZ: number;
};

export const mapPose: MapPoseState = { known: false, x: 0, z: 0, headingX: 0, headingZ: -1 };

/** Writes the pose from a camera's position and forward direction. */
export function writeMapPose(
  pose: MapPoseState,
  position: { x: number; z: number },
  forward: { x: number; z: number },
): void {
  pose.known = true;
  pose.x = position.x;
  pose.z = position.z;
  const length = Math.hypot(forward.x, forward.z);
  // Looking straight down or up keeps the last heading.
  if (length > 1e-4) {
    pose.headingX = forward.x / length;
    pose.headingZ = forward.z / length;
  }
}
