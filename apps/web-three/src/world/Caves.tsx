import { RigidBody, TrimeshCollider } from "@react-three/rapier";
import type { SolidData } from "../player/movement";
import type { ChunkSnapshot } from "./types";

const BUILDING: SolidData = { solid: "building" };

/** The overhangs' collision: their trimesh as generated. The render lane draws them (#123). */
export function CaveCollider({ world }: { world: ChunkSnapshot }) {
  if (world.caveIndices.length === 0) return null;
  return (
    <RigidBody type="fixed" colliders={false} userData={BUILDING}>
      <TrimeshCollider
        // Typed as number arrays; Rapier takes the typed arrays as they are.
        args={[
          world.cavePositions as unknown as number[],
          world.caveIndices as unknown as number[],
        ]}
      />
    </RigidBody>
  );
}
