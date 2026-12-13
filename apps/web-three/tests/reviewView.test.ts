import { describe, expect, test } from "bun:test";
import { Euler, Vector3 } from "three";
import { reviewViewParam, reviewViewRotation } from "../src/world/reviewView";

describe("review views (#168)", () => {
  test("?view= reads x, z, yaw and pitch", () => {
    expect(reviewViewParam("?view=-100,-80,180,-14")).toEqual([-100, -80, 180, -14]);
    expect(reviewViewParam("?route=river&view=1.5, 2,90,0")).toEqual([1.5, 2, 90, 0]);
    expect(reviewViewParam("?look=90,-14")).toBeNull();
    expect(reviewViewParam("?view=1,2,3")).toBeNull();
    expect(reviewViewParam("?view=1,2,,4")).toBeNull();
    expect(reviewViewParam("?view=a,2,3,4")).toBeNull();
  });

  test("?view= takes the eye's height above the ground as a fifth value", () => {
    expect(reviewViewParam("?view=10,20,90,-40,45")).toEqual([10, 20, 90, -40, 45]);
    expect(reviewViewParam("?view=10,20,90,-40,0")).toBeNull();
    expect(reviewViewParam("?view=10,20,90,-40,45,1")).toBeNull();
  });

  test("the camera looks along the view's yaw from +x towards +z, as natively", () => {
    const forward = (view: [number, number, number, number]) => {
      const [x, y] = reviewViewRotation(view);
      return new Vector3(0, 0, -1).applyEuler(new Euler(x, y, 0, "YXZ"));
    };
    const close = (a: Vector3, b: Vector3) => expect(a.distanceTo(b)).toBeLessThan(1e-6);
    // West, east and +z, level.
    close(forward([0, 0, 180, 0]), new Vector3(-1, 0, 0));
    close(forward([0, 0, 0, 0]), new Vector3(1, 0, 0));
    close(forward([0, 0, 90, 0]), new Vector3(0, 0, 1));
    // The native forward (cos yaw cos pitch, sin pitch, sin yaw cos pitch).
    const [yaw, pitch] = [(-35 * Math.PI) / 180, (-14 * Math.PI) / 180];
    close(
      forward([0, 0, -35, -14]),
      new Vector3(
        Math.cos(yaw) * Math.cos(pitch),
        Math.sin(pitch),
        Math.sin(yaw) * Math.cos(pitch),
      ),
    );
  });
});
