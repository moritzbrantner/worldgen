// Bundle selected producer assets without interpreting scene or texture formats.
import { join, resolve } from "node:path";
import { createHash } from "node:crypto";
import { copyFileSync } from "node:fs";
import assert from "node:assert/strict";

const snapshot = resolve(import.meta.dir, "../interior-kit");
const manifest = (dir: string) => Bun.file(join(dir, "manifest.json")).json();
type Resource = { path: string; sha256: string };
type Entry = Resource & { key: string; variant: string; resources?: Resource[] };
async function copy(dir: string, target: string, entry: Entry) {
  for (const file of [entry, ...(entry.resources ?? [])]) {
    const bytes = await Bun.file(join(dir, file.path)).arrayBuffer();
    assert.equal(
      createHash("sha256").update(new Uint8Array(bytes)).digest("hex"),
      file.sha256,
      file.path,
    );
    await Bun.write(join(target, file.path), bytes);
  }
}
const [mode, first, second] = Bun.argv.slice(2);
if (mode === "import" && first && second) {
  const floor = await manifest(first);
  const garden = await manifest(second);
  const assets: Entry[] = [];
  for (const [dir, source, keys] of [
    [first, floor, ["outpost-floor.kit.tile"]],
    [
      second,
      garden,
      ["table", "bench", "chair", "sofa", "plant", "flower"].map((k) => "infinigen-" + k),
    ],
  ] as const) {
    for (const key of keys) {
      const variant = dir === first ? "default" : /-(flower|plant)$/.test(key) ? "lod2" : "lod1";
      const entry = source.assets.find((a: Entry) => a.key === key && a.variant === variant);
      assert(entry, key);
      await copy(dir, snapshot, entry);
      assets.push(entry);
    }
  }
  await Bun.write(join(snapshot, "manifest.json"), JSON.stringify({ assets }, null, 2) + "\n");
} else if (mode === "install" && first) {
  const collision = await Bun.file(
    resolve(import.meta.dir, "../../../crates/worldgen-core/data/collision.json"),
  ).json();
  assert.equal(collision.schema, "kit-collision-v1");
  for (const [path, expected] of [
    [join(first, "descriptor.json"), collision.descriptorSha256],
    [join(snapshot, "manifest.json"), collision.manifestSha256],
    [join(snapshot, "collision-recipe.json"), collision.recipeSha256],
  ]) {
    const actual = createHash("sha256")
      .update(new Uint8Array(await Bun.file(path).arrayBuffer()))
      .digest("hex");
    assert.equal(
      actual,
      expected,
      `Collision inputs changed at ${path}. Rebuild with Asset Tooling kit-collision.ts (docs/techniques.md).`,
    );
  }
  const outpost = await manifest(first);
  const { assets } = await manifest(snapshot);
  for (const entry of assets) await copy(snapshot, first, entry);
  for (const name of ["Infinigen-LICENSE", "ProcFunc-LICENSE"])
    copyFileSync(join(snapshot, name), join(first, name));
  outpost.assets = outpost.assets.filter(
    (a: Entry) => !assets.some((b: Entry) => a.key === b.key && a.variant === b.variant),
  );
  outpost.assets.push(...assets);
  await Bun.write(join(first, "manifest.json"), JSON.stringify(outpost));
} else throw Error("interior-kit.ts import FLOOR_BUNDLE STUDIO_LODS | install OUTPOST");
