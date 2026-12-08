Scene acceptance (far-terrain-before, 2026-12-08): seed `green hills`, 1920 × 1080, quality high, light daylight, hour 10.5, NVIDIA GeForce RTX 3060 Ti (595.112.07).

| GPU ms at the view | water | grass | rock | house | landscape |
| --- | --- | --- | --- | --- | --- |
| native (median / p95 of 120 frames) | 4.17 / 16.86 | 4.43 / 4.56 | 4.39 / 4.52 | 4.16 / 4.25 | 4.18 / 4.21 |
| webgpu (median of 120 frames) | 6.26 | 6.36 | 4.80 | 4.12 | 4.54 |
| webgl2 (median of 120 frames) | wall 6.7 | wall 7.0 | wall 6.8 | wall 10.0 | wall 9.6 |
