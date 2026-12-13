/**
 * A review view of one spot (#168): x and z in metres, yaw and pitch in degrees, and optionally
 * the eye's height above the ground in metres (standing height without).
 */
export type ReviewView = readonly [
  x: number,
  z: number,
  yaw: number,
  pitch: number,
  height?: number,
];

/**
 * `?view=x,z,yaw,pitch[,height]` (#168): a review view of one spot, in metres and degrees, yaw
 * from +x towards +z, at standing height or `height` m up (the native viewer's `--view`). The
 * river route flies it after its views; otherwise the player starts there looking that way.
 * `null` without one or when malformed.
 */
export function reviewViewParam(search: string): ReviewView | null {
  const text = new URLSearchParams(search).get("view");
  if (text === null) return null;
  const values = text.split(",").map((value) => (value.trim() === "" ? Number.NaN : Number(value)));
  if (values.length < 4 || values.length > 5 || !values.every(Number.isFinite)) return null;
  const [x = 0, z = 0, yaw = 0, pitch = 0, height] = values;
  if (height === undefined) return [x, z, yaw, pitch];
  return height > 0 ? [x, z, yaw, pitch, height] : null;
}

/**
 * The camera's Euler angles (radians, order `YXZ`) that look along a review view's yaw and pitch:
 * three's camera looks down −Z, and the view's yaw turns from +x towards +z.
 */
export function reviewViewRotation(view: ReviewView): [x: number, y: number] {
  const radians = Math.PI / 180;
  return [view[3] * radians, -view[2] * radians - Math.PI / 2];
}
