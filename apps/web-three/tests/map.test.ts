import { describe, expect, test } from "bun:test";
import { chunkOf, ExploredChunks, parseChunkKey, REVEAL_RADIUS } from "../src/map/explored";
import { scaleBar, scaleLabel, toScreen, toWorld } from "../src/map/mapDraw";
import { isTextTarget, mapKeyAction } from "../src/map/mapKeys";
import { mapPose, writeMapPose } from "../src/map/pose";
import { nextTileRequests } from "../src/map/worldMap";
import type { StorageLike } from "../src/settings/worldgenSettings";

function memoryStorage(): StorageLike & { values: Map<string, string> } {
  const values = new Map<string, string>();
  return {
    values,
    getItem: (key) => values.get(key) ?? null,
    setItem: (key, value) => void values.set(key, value),
    removeItem: (key) => void values.delete(key),
  };
}

describe("explored chunks", () => {
  test("chunks are the runtime's: chunk 0 is centred on the origin", () => {
    expect(chunkOf(0, 64)).toBe(0);
    expect(chunkOf(31.9, 64)).toBe(0);
    expect(chunkOf(32, 64)).toBe(1);
    expect(chunkOf(-32, 64)).toBe(0);
    expect(chunkOf(-32.1, 64)).toBe(-1);
  });

  test("revealing marks the square around the player once", () => {
    const explored = new ExploredChunks("seed:a", null);
    const side = REVEAL_RADIUS * 2 + 1;
    expect(explored.reveal(0, 0)).toHaveLength(side * side);
    expect(explored.reveal(0, 0)).toHaveLength(0);
    // One chunk east: one new column.
    expect(explored.reveal(1, 0)).toHaveLength(side);
    expect(explored.has(1 + REVEAL_RADIUS, 0)).toBe(true);
    expect(explored.has(2 + REVEAL_RADIUS, 0)).toBe(false);
    expect(explored.bounds()).toEqual({
      minX: -REVEAL_RADIUS,
      maxX: 1 + REVEAL_RADIUS,
      minZ: -REVEAL_RADIUS,
      maxZ: REVEAL_RADIUS,
    });
  });

  test("a reload on the same world keeps its chunks; another world starts dark", () => {
    const storage = memoryStorage();
    const first = new ExploredChunks("seed:green hills", storage);
    first.reveal(3, -2, 0);
    first.reveal(4, -2, 0);
    first.save();

    const reloaded = new ExploredChunks("seed:green hills", storage);
    expect(reloaded.size).toBe(2);
    expect(reloaded.has(3, -2)).toBe(true);
    expect(reloaded.has(4, -2)).toBe(true);

    const other = new ExploredChunks("seed:other", storage);
    expect(other.size).toBe(0);
    const spec = new ExploredChunks("spec:green hills", storage);
    expect(spec.size).toBe(0);
  });

  test("saving writes only when something changed, and clearing forgets", () => {
    const storage = memoryStorage();
    let writes = 0;
    const counting: StorageLike = {
      ...storage,
      setItem: (key, value) => {
        writes++;
        storage.setItem(key, value);
      },
    };
    const explored = new ExploredChunks("seed:a", counting);
    explored.save();
    expect(writes).toBe(0);
    explored.reveal(0, 0, 0);
    explored.save();
    explored.save();
    expect(writes).toBe(1);
    explored.clear();
    expect(new ExploredChunks("seed:a", storage).size).toBe(0);
  });

  test("broken or foreign storage reads as no exploration", () => {
    const storage = memoryStorage();
    storage.values.set("worldgen.map.explored.v1:seed:a", "{not json");
    expect(new ExploredChunks("seed:a", storage).size).toBe(0);
    storage.values.set("worldgen.map.explored.v1:seed:b", JSON.stringify(["1,2", "x", 3, "1.5,2"]));
    const explored = new ExploredChunks("seed:b", storage);
    expect(explored.size).toBe(1);
    expect(explored.has(1, 2)).toBe(true);
    const throwing: StorageLike = {
      getItem: () => {
        throw new Error("denied");
      },
      setItem: () => {
        throw new Error("full");
      },
      removeItem: () => {},
    };
    const refused = new ExploredChunks("seed:c", throwing);
    refused.reveal(0, 0);
    expect(() => refused.save()).not.toThrow();
  });

  test("chunk keys round-trip", () => {
    expect(parseChunkKey("-3,7")).toEqual({ x: -3, z: 7 });
    expect(parseChunkKey("1,2,3")).toBeNull();
  });
});

describe("tile requests", () => {
  test("the nearest missing tiles go first, at most the limit", () => {
    const missing = [
      { x: 5, z: 0 },
      { x: 1, z: 1 },
      { x: 0, z: 0 },
      { x: -1, z: 0 },
    ];
    expect(nextTileRequests(missing, { x: 0, z: 0 }, 2)).toEqual([
      { x: 0, z: 0 },
      { x: -1, z: 0 },
    ]);
    expect(nextTileRequests(missing, { x: 0, z: 0 }, 0)).toEqual([]);
    expect(nextTileRequests(missing, { x: 5, z: 0 }, 1)).toEqual([{ x: 5, z: 0 }]);
  });
});

describe("map keys", () => {
  const body = { tagName: "BODY", closest: () => null };

  test("M toggles the map, Esc closes it only when open", () => {
    expect(mapKeyAction({ code: "KeyM", target: body }, false)).toBe("toggle");
    expect(mapKeyAction({ code: "KeyM", target: body }, true)).toBe("toggle");
    expect(mapKeyAction({ code: "Escape", target: body }, true)).toBe("close");
    expect(mapKeyAction({ code: "Escape", target: body }, false)).toBeNull();
    expect(mapKeyAction({ code: "KeyW", target: body }, false)).toBeNull();
  });

  test("M works with the pointer locked: the event targets the page", () => {
    // With the pointer locked, keys go to the body (or the locked canvas).
    expect(mapKeyAction({ code: "KeyM", target: { tagName: "CANVAS" } }, false)).toBe("toggle");
    expect(mapKeyAction({ code: "KeyM", target: null }, false)).toBe("toggle");
  });

  test("M does nothing while a text field or dialog has the focus, on repeat or with modifiers", () => {
    const input = { tagName: "INPUT", closest: () => null };
    expect(mapKeyAction({ code: "KeyM", target: input }, false)).toBeNull();
    expect(mapKeyAction({ code: "KeyM", target: { tagName: "TEXTAREA" } }, true)).toBeNull();
    expect(mapKeyAction({ code: "KeyM", target: { isContentEditable: true } }, false)).toBeNull();
    const inSettings = { tagName: "BUTTON", closest: (selector: string) => selector };
    expect(mapKeyAction({ code: "KeyM", target: inSettings }, false)).toBeNull();
    expect(mapKeyAction({ code: "KeyM", target: body, repeat: true }, false)).toBeNull();
    expect(mapKeyAction({ code: "KeyM", target: body, ctrlKey: true }, false)).toBeNull();
    // Esc still closes the map from a text field.
    expect(mapKeyAction({ code: "Escape", target: input }, true)).toBe("close");
    expect(isTextTarget({ tagName: "select" })).toBe(true);
  });
});

describe("map drawing", () => {
  test("north is up: +x goes right, +z goes down, and back", () => {
    const view = { centerX: 100, centerZ: -50, metresPerPixel: 2, width: 200, height: 100 };
    expect(toScreen(view, 100, -50)).toEqual([100, 50]);
    expect(toScreen(view, 120, -50)).toEqual([110, 50]);
    expect(toScreen(view, 100, -70)).toEqual([100, 40]);
    expect(toWorld(view, 110, 40)).toEqual([120, -70]);
  });

  test("the scale bar is the longest round length that fits", () => {
    expect(scaleBar(2, 70)).toEqual({ metres: 100, pixels: 50 });
    expect(scaleBar(1, 70)).toEqual({ metres: 50, pixels: 50 });
    expect(scaleBar(16, 140)).toEqual({ metres: 2000, pixels: 125 });
    expect(scaleLabel(2000)).toBe("2 km");
    expect(scaleLabel(250)).toBe("250 m");
  });

  test("the pose keeps a unit ground heading", () => {
    writeMapPose(mapPose, { x: 3, z: 4 }, { x: 0, z: -2 });
    expect(mapPose).toMatchObject({ known: true, x: 3, z: 4, headingX: 0, headingZ: -1 });
    // Looking straight down keeps the last heading.
    writeMapPose(mapPose, { x: 3, z: 4 }, { x: 0, z: 0 });
    expect(mapPose.headingZ).toBe(-1);
  });
});
