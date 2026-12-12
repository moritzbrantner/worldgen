import { useFrame } from "@react-three/fiber";
import { useMemo } from "react";
import { Vector3 } from "three";
import { mapPose, writeMapPose } from "./pose";

/** Copies the camera's ground position and heading to the maps' pose each frame (#195). */
export function MapPose() {
  const forward = useMemo(() => new Vector3(), []);
  useFrame(({ camera }) => {
    camera.getWorldDirection(forward);
    writeMapPose(mapPose, camera.position, forward);
  });
  return null;
}
