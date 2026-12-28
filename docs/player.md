# The player

The browser's player walks the world as a person, seen from behind. Rapier owns the body; the
figure only follows it, so a player that is stuck stands still and one that floats shows it.

| Key | Does | URL |
| --- | --- | --- |
| `W A S D` | run (8 m/s) | |
| `Shift` | run faster (13 m/s) | |
| `C` | stroll (1.6 m/s) | |
| `Space` | jump | |
| `V` | from behind, or through the player's own eyes | `?camera=behind`, `?camera=eyes` |
| `B` | the collision shapes round the player | `?collision=1` |

`?view=`, `?look=` and the scripted benchmarks look through the eyes unless `?camera=behind` is
set, so captures and numbers stay comparable.

## The figure

`worldgen-scene`'s `figure` module draws one dressed humanoid per walker, on both browser lanes.

- **Kits.** asset-tooling's `humanoid-body-male` and `humanoid-clothing`, fetched by
  `apps/web-three/scripts/fetch-figure-kits.sh` and read by render-engine's kit reader
  (`Loader::dressed`, `Kit::clips`). A visitor downloads 12 MB of them: the body, its base clips
  and the garments in `OUTFIT`.
- **Animation.** Standing and the walk, run and sprint cycles are blended by speed over one shared
  stride phase. The stride follows the speed, so planted feet stay planted. A fall and a landing go
  over it. A test measures the speed of the planted foot in the kit's clips and holds `GAITS` to it.
- **Another person** is one more `Walker` in the list the page hands over each frame (`walkers` in
  `src/player/body.ts`). All of them wear the same outfit so far, and the figure has one level of
  detail. The native viewer has no walker.

## How the body moves

`src/player/movement.ts` drives a Rapier capsule once per physics step, so the walk is the same at
every frame rate. The rules are those of the usual character controllers (slope limit, step offset
and ground snapping, as in Unity's and Unreal's):

- **No friction.** Rapier averages the friction of two colliders. The capsule's 0 alone left the
  ground and every trunk half their hold, and a stroll at 1.6 m/s went 0.7.
- **Slopes.** It stands on and climbs up to 60 degrees, at its speed along the ground. It does not
  push into anything steeper. Before, it ran up 75 degree cliffs. The limit is higher than the usual
  45 to 50 because generated valleys can have walls of 50 to 60 degrees all round.
- **Ground.** On ground it can stand on it has no gravity and follows the surface, so it neither
  creeps down a slope nor takes off over a crest.
- **Steps** up to 35 cm lift it.

The camera behind casts a ball back from the shoulders and stays in front of walls and ground. Tree
trunks do not stop it.

## Finding where the player gets stuck

**The collision view** (`B`) draws every collider within 12 m over the picture: ground blue,
buildings yellow, trees green, rocks pink. It also draws the capsule, its contacts (red), the places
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
| `wall`, `cliff` | something upright, or too steep to walk up: as it should be |
| `step` | a rise it should have stepped up |
| `snag` | nothing that stands against it |
| trap | no direction frees it |
| fall | it left the world through the ground |

`?benchmark=roam` shows the same bot in the page. `window.__worldgenPlayer` has what it found.
`scripts/figure-smoke.py` captures every gait and the collision view on both lanes.

### Measured

2026-12-28, 30 minutes of roaming a seed at 8 m/s, with the rules above: no trap, fall or snag.
One `step` on `worldgen`: it hesitates 0.6 s on a slope right at the 60 degree limit and then climbs
it.

| Start | Way made of way asked | Waypoints reached / missed |
| --- | --- | --- |
| `green hills` | 12.5 of 14.3 km | 715 / 11 |
| `green hills`, the village at 289, −464 | 9.9 of 14.3 km | 445 / 38 |
| `canyon` | 9.9 of 14.4 km | 323 / 51 |
| `river valley` | 9.3 of 14.4 km | 191 / 57 |
| `worldgen` | 8.0 of 14.4 km | 67 / 72 |

The missed waypoints lie behind cliffs or inside houses; the bot does not plan a way round.
`worldgen` spawns in a pit 14 to 22 m deep, which the player leaves only by its steep walls.

Shrubs, hedges and fallen logs have [no collision](terrain-collision.md): the player walks through
them.
