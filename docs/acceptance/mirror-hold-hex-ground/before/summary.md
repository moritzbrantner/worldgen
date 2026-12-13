Scene acceptance (before, 2026-12-13): seed `green hills`, 1920 × 1080, quality high, light daylight, hour 10.5, NVIDIA GeForce RTX 3060 Ti (595.112.07).

| GPU ms at the view | water | grass | rock | house | landscape |
| --- | --- | --- | --- | --- | --- |
| native (median / p95 of 120 frames) | 5.89 / 11.95 | 6.14 / 6.26 | 5.46 / 5.47 | 7.58 / 7.68 | 8.01 / 8.05 |
| webgpu (median of 120 frames) | 6.68 | 7.00 | 6.47 | 8.59 | 9.10 |
| webgl2 (median of 120 frames) | wall 17.6 | wall 16.1 | wall 14.5 | wall 22.7 | wall 33.6 |
