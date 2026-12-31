// Checks that a request gives the same bytes from the native producer and from its WASM build: bun scripts/plan-parity.ts
// Studio runs the one on a computer and the other in its page (docs/studio-producer.md), and a graph has one result.
import { mkdtemp, readFile, rm, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";

const root = resolve(import.meta.dir, "..");
const directory = await mkdtemp(join(tmpdir(), "worldgen-plan-parity-"));

const producer = join(resolve(root, process.env.CARGO_TARGET_DIR ?? "target"), "release/worldgen-studio");

// A build's output goes straight through: a compile cache's server it starts would hold a pipe open.
async function build(...command: string[]) {
  const child = Bun.spawn(command, { cwd: root, stdout: "inherit", stderr: "inherit" });
  if ((await child.exited) !== 0) throw new Error(`${command.join(" ")} failed`);
}

async function runNative(request: string) {
  const child = Bun.spawn([producer, request, directory], { stdout: "pipe", stderr: "inherit" });
  const manifest = await new Response(child.stdout).text();
  if ((await child.exited) !== 0) throw new Error("worldgen-studio refused the request");
  return JSON.parse(manifest);
}

// Before #298 the first three differed: a road took another line. The last has rules of its own and lies far out.
const area = { centre: [0, 0], halfExtent: 800 };
const requests = [
  { seed: "green hills", area },
  { seed: "other", area },
  { seed: "7", area },
  {
    seed: "blue lake",
    area: { centre: [-20_480, 9_216], halfExtent: 400 },
    biomes: { tundra: { maxTemperature: -0.05 } },
    settlements: { density: 2 },
  },
].map((request) => ({ version: 1, metresPerPixel: 4, ...request }));

try {
  await build("cargo", "build", "--release", "--locked", "-p", "worldgen-studio");
  const pkg = join(directory, "pkg");
  await build("wasm-pack", "build", "crates/worldgen-plan-wasm", "--release", "--target", "web", "--out-dir", pkg);
  const { default: init, produce } = await import(join(pkg, "worldgen_plan_wasm.js"));
  await init({ module_or_path: await readFile(join(pkg, "worldgen_plan_wasm_bg.wasm")) });
  const failures: string[] = [];
  for (const request of requests) {
    const path = join(directory, "request.json");
    await writeFile(path, JSON.stringify(request));
    const manifest = await runNative(path);
    const plan = produce(JSON.stringify(request));
    // It lists each file's digest, so the same manifest is the same bytes, if each build's digests are its files'.
    const same = Bun.deepEquals(JSON.parse(plan.manifest), manifest, true);
    const differ: string[] = [];
    for (const { path: name } of Object.values<{ path: string }>(manifest.files)) {
      if (!(await readFile(join(directory, name))).equals(plan.file(name))) differ.push(name);
    }
    console.log(`${request.seed}: ${differ.length ? differ.join(", ") + " differ" : same ? "the same" : "the manifests differ"}`);
    if (differ.length || !same) failures.push(request.seed);
  }
  if (failures.length) throw new Error(`The native and the WASM producer differ for ${failures.join(", ")}`);
} finally {
  await rm(directory, { recursive: true, force: true });
}
