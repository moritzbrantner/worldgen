# The player

The browser's player walks the world as a person, seen from behind. Rapier owns the body; the
figure only follows it, so a player that is stuck stands still and one that floats shows it.

| Key | Does | URL |
| --- | --- | --- |
| `W A S D` | run (8 m/s); on a cliff climb up, down and across; in deep water swim, and dive by looking down | |
| `Shift` | run faster (13 m/s) | |
| `C` | stroll (1.6 m/s) | |
| `Space` | jump; on a cliff let go of it; under water, held, come up | |
| `V` | from behind, or through the player's own eyes | `?camera=behind`, `?camera=eyes` |
| `B` | the collision shapes round the player | `?collision=1` |

`?view=`, `?look=` and the scripted benchmarks look through the eyes unless `?camera=behind` is
set, so captures and numbers stay comparable.

## The figure

`worldgen-scene`'s `figure` module draws one dressed humanoid per walker, on both browser lanes.

- **Kits.** asset-tooling's `humanoid-body-male` and `humanoid-clothing`, fetched by
  `apps/web-three/scripts/fetch-figure-kits.sh` and read by render-engine's kit reader
  (`Loader::dressed`, `Kit::clips`). A visitor downloads about 14 MB of them: the body, its base,
  traversal and swim clips and the garments in `OUTFIT`.
- **Animation.** Standing and the walk, run and sprint cycles are blended by speed over one shared
  stride phase. The stride follows the speed, so planted feet stay planted. A fall and a landing go
  over it. A test measures the speed of the planted foot in the kit's clips and holds `GAITS` to it.
- **Climbing** plays the kit's `Climb_*` cycles by the way the body goes along the face, at the rate
  that keeps the hands on their holds (`CLIMBS`, measured like the gaits). The figure turns to the
  face and leans to lie along it, 36 cm off, as the clips are made for.
- **Swimming** plays the kit's `Swim_*` strokes at the rate of the way it makes: treading water, a
  crawl at the surface, a breaststroke under it and a quicker one on the way up. The clips are
  upright. The figure is leaned into them about its chest, 70 degrees at the surface and level under
  it, head down into a dive, as mmorpg does with the same clips.
- **Another person** is one more `Walker` in the list the page hands over each frame (`walkers` in
  `src/player/body.ts`). All of them wear the same outfit so far, and the figure has one level of
  detail. The native viewer has no walker.

## How the body moves

`src/player/movement.ts` drives a Rapier capsule once per physics step, so the walk is the same at
every frame rate. The rules are those of the usual character controllers (slope limit, step offset
and ground snapping, as in Unity's and Unreal's):

- **No friction.** Rapier averages the friction of two colliders. The capsule's 0 alone left the
  ground and every trunk half their hold, and a stroll at 1.6 m/s went 0.7.
- **Slopes.** It stands on and runs up to 60 degrees, at its speed along the ground. It does not
  push into anything steeper. Before, it ran up 75 degree cliffs. The limit is higher than the usual
  45 to 50 because generated valleys can have walls of 50 to 60 degrees all round.
- **Cliffs** of 60 to 82 degrees it climbs, on ground and rock but not on buildings and trunks. It
  takes hold after 0.15 s of pressing against one, on foot or in the air, and goes 0.9 m/s at a
  stroll, 1.6 at a run and 2.1 at a sprint. The keys go by the face, not by the camera. Without a key
  it hangs there. It walks again where the ground is flatter than 50 degrees; between 50 and 60 it
  keeps what it does, so a slope near the limit is not climbed and run by turns. Next to no generated
  ground is steeper than 80 degrees (0.02 % within 288 m of the start on `river valley`, under 0.01 %
  on the other three seeds).
- **Ground.** On ground it can stand on it has no gravity and follows the surface, so it neither
  creeps down a slope nor takes off over a crest.
- **Steps** up to 35 cm lift it.
- **Walls and ceilings** stop it where they stand. A step of a sprint is 22 cm, and Rapier lets a body
  end that deep in a wall before it pushes it out. So the body looks ahead along its next step and
  goes no faster than to the wall. Ground it can walk up and faces it can climb it runs into all the
  same, and keeps its speed. Rapier's soft CCD did this too, but took up to two fifths of the speed on
  bumpy slopes.

The camera behind casts a ball back from the shoulders and stays in front of walls and ground. Tree
trunks do not stop it.

### In water

The rules are mmorpg's (`water.rs` in `mmorpg-core`), whose swimmer uses the same clips. The level
comes from the water on the near chunks' lattice (`src/world/water.ts`).

- **Wading** slows it from 40 cm on, to 45 % of its speed where it starts to swim.
- **Swimming** starts at 1.4 m and ends on ground less than 1.15 m deep. Afloat its feet are 1.3 m
  down, head and shoulders out. It goes 2.8 m/s, 1.0 at a stroll and 4.2 at a sprint.
- **Diving.** With `W` it goes where the camera looks, up and down as well, once that is more than
  30 degrees down. It stays as deep as it is until it looks up or holds `Space`; doing nothing it
  drifts up slowly. Whoever falls in or runs off a bank without diving comes up by itself.
- **The current** carries whoever swims, down the river and round its bends, at the speed the water
  is drawn with: up to 1.45 m/s in midstream (`worldgen_core::RIVER_SPEED`), a seventh of that
  at the banks, nothing on a lake. A run gets on against it, a stroll does not. Who stands on the
  bed stays put. The strokes go by the way through the water, so a swimmer who only drifts treads
  water.
- **Out of it.** It walks out over a shore, climbs a cliff of 60 to 82 degrees from the surface, and
  jumps off a bank or rock it touches.
- **Splashes** (`worldgen_scene::splash`): a fall into the water throws it up, the harder the faster,
  and so do every stride of a wader, every stroke at the surface and a diver who comes up. Each is a
  burst of drops and of froth from two of render-engine's particle emitters, the same on WebGPU and
  WebGL 2. They follow the figures drawn, so whoever looks through the player's own eyes sees none
  of its own.
- **Not modelled:** breath, and rings that spread over the water. The camera follows it under the
  surface and sees the water from inside ([river surfaces](river-surfaces.md)).

![A crawl from behind and from the side, treading water, a dive, coming up, and back to the shore](acceptance/swimming/swimming.jpg)

![Wading, falling in, a crawl, and drifting with the river while treading water, on WebGL 2](acceptance/swimming/splashes.jpg)

## Finding where the player gets stuck

**The collision view** (`B`) draws every collider within 12 m over the picture: ground blue,
buildings yellow, trees and dead wood green, rocks pink. It also draws the capsule, its contacts (red), the places
it got stuck (orange), and what it touches in words. It draws on a canvas of its own; the scene
never draws collision.

**The roam** is a bot that runs from waypoint to waypoint round its start and tries round what holds
it. It runs without a browser or a GPU, on the page's movement code, Rapier build and collision
meshes:

```sh
cd apps/web-three && bun run build:wasm
bun scripts/roam.ts                                       # four seeds, 15 minutes each
bun scripts/roam.ts --start 289,-464 "green hills"        # a village
```

It says what held the player and exits non-zero for what should not have:

| Kind | Meaning |
| --- | --- |
| `wall` | a building, a trunk, a log, what is too steep to climb, or a roof over a climb: as it should be |
| `climb` | a face it should have climbed |
| `step` | a rise it should have stepped up |
| `snag` | nothing that stands against it |
| trap | no direction frees it |
| fall | it left the world through the ground |

`?benchmark=roam` shows the same bot in the page. `window.__worldgenPlayer` has what it found.
`scripts/figure-smoke.py` captures every gait, a climb and the collision view on both lanes.

### Measured

2026-12-28, 30 minutes of roaming a start at 8 m/s, with the rules above: no trap, fall, `climb`,
`step` or `snag`.

| Start | Way made of way asked | Waypoints reached / missed | Missed without climbing | Climbing |
| --- | --- | --- | --- | --- |
| `green hills` | 13.2 of 14.3 km | 827 / 0 | 11 | 74 s |
| `green hills`, the village at 289, −464 | 9.8 of 14.3 km | 441 / 38 | 38 | 18 s |
| `canyon` | 12.5 of 14.3 km | 780 / 0 | 51 | 150 s |
| `river valley` | 10.0 of 14.3 km | 627 / 1 | 57 | 505 s |
| `worldgen` | 11.6 of 14.3 km | 730 / 0 | 72 | 256 s |

With the trees' [convex pieces](terrain-collision.md#trees), 2026-12-29, 15 minutes each on the same
five starts and in the densest wood (`--start 192,384 "green hills"`, 7.1 of 7.1 km): still no trap,
fall, `climb`, `step` or `snag`.

With the rocks' and the dead wood's [convex pieces](terrain-collision.md#rocks-and-dead-wood),
2026-12-29, 15 minutes each on the same six starts: again none of them. The player makes 4.8 to 7.0
of 7.1 km, 3.6 in the village, as before the pieces but on `green hills` (5.3 km, before 6.3): there
the bot looks for two minutes for a way past an upright ledge on a steep bank, and misses seven
waypoints. Four more starts on the rockiest ground of each seed gave no trap and no fall, one `snag`
on bare ground that was there before, and one `climb` in the corner between a cliff and the upright
side of a crag.

With the houses' [solids](terrain-collision.md#houses-and-furniture) and the look ahead at walls,
2026-12-29, 15 minutes each on the four seeds' starts and in four villages, there at a run and a
sprint: no trap, fall, `climb`, `step` or `snag`. At a run the villages went, against the old meshes
and rules on the same kits:

| Village | Waypoints reached / missed, before | After |
| --- | --- | --- |
| `green hills` at 289, −464 | 77 / 32 | 208 / 20 |
| `river valley` at −392, −336 | 193 / 21 | 344 / 6 |
| `worldgen` at −203, −370 | 152 / 24 | 169 / 22 |
| `seed 7` at −421, 157 | 408 / 0 | 408 / 0 |

The bot does not plan a way round the village's houses. `worldgen` spawns in a pit 14 to 22 m deep,
which the player now climbs out of.

Shrubs, hedges and piles of branches have [no collision](terrain-collision.md): the player walks
through them.
