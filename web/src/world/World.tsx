import { Scenery } from "./Scenery";
import { Terrain } from "./Terrain";
import type { WorldSnapshot } from "./types";

type WorldProps = {
  world: WorldSnapshot;
};

export function World({ world }: WorldProps) {
  return (
    <group>
      <Terrain world={world} />
      <Scenery trees={world.trees} rocks={world.rocks} />
    </group>
  );
}
