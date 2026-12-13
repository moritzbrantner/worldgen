Scene acceptance (no-placeholders, 2026-12-13): seed `green hills`, 1920 × 1080, quality high, light daylight, hour 10.5, NVIDIA GeForce RTX 3060 Ti (595.112.07).

| GPU ms at the view | water | grass | rock | house | landscape |
| --- | --- | --- | --- | --- | --- |
| native (median / p95 of 120 frames) | 5.88 / 18.59 | 6.15 / 6.28 | 5.45 / 5.46 | 7.59 / 7.70 | 8.02 / 8.08 |
| webgpu (median of 120 frames) | 6.75 | 6.95 | 6.21 | 8.81 | 9.11 |
| webgl2 (median of 120 frames) | wall 22.5 | wall 15.9 | wall 15.1 | wall 19.7 | wall 22.4 |
