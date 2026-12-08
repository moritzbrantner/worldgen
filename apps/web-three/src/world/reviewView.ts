/** A review view of one spot (#168): x and z in metres, yaw and pitch in degrees. */
export type ReviewView = readonly [x: number, z: number, yaw: number, pitch: number];

/**
 * `?view=x,z,yaw,pitch` (#168): a review view of one spot, in metres and degrees, yaw from +x
 * towards +z (the native viewer's `--view`). The river route flies it after its views; otherwise
 * the player starts there looking that way. `null` without one or when malformed.
 */
export function reviewViewParam(search: string): ReviewView | null {
  const text = new URLSearchParams(search).get("view");
  if (text === null) return null;
  const values = text.split(",").map((value) => (value.trim() === "" ? Number.NaN : Number(value)));
  if (values.length !== 4 || !values.every(Number.isFinite)) return null;
  const [x = 0, z = 0, yaw = 0, pitch = 0] = values;
  return [x, z, yaw, pitch];
}

/**
 * The camera's Euler angles (radians, order `YXZ`) that look along a review view's yaw and pitch:
 * three's camera looks down −Z, and the view's yaw turns from +x towards +z.
 */
export function reviewViewRotation(view: ReviewView): [x: number, y: number] {
  const radians = Math.PI / 180;
  return [view[3] * radians, -view[2] * radians - Math.PI / 2];
}
