# Medium grass by default (2026-12-13)

The grass defaults to medium: natively at most medium under any `--quality`, on the page the
Grass quality setting's default. `--grass high` and `?grass=high` still draw high.

![High (left) against medium (right): the grass, landscape, water and low views](high-vs-medium.jpg)

Native river route, 1280 × 720, `main` after #206. Each side is one run under `heavy --gpu` and
the timing lease. **Contaminated:** Brave's GPU process was on the GPU.

| GPU ms (median) | high | medium | no grass |
| --- | ---: | ---: | ---: |
| water view | 4.80 | 3.86 | 3.18 |
| grass view | 4.72 | 3.78 | 2.88 |
| rock view | 4.28 | 3.23 | 2.10 |
| house view | 5.79 | 4.67 | 3.83 |
| landscape view | 6.32 | 4.45 | 3.30 |
| flight p50 | 5.76 | 5.52 | 4.83 |

At high the grass field costs its own pass (0.8–0.9 ms) and 0.9–2.2 ms of blades inside the lit
opaque pass. Medium reaches 90 m instead of 120 m, at 0.7 of the density, with at most 250 000
blades instead of 400 000 (render-engine's `GrassView::MEDIUM`), and the meadow kit's medium rung.
The views look the same; only the far dry grass in the `low` view is a little sparser.
