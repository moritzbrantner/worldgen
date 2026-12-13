Scene acceptance (before2, 2026-12-13): seed `green hills`, 1920 × 1080, quality high, light daylight, hour 10.5, NVIDIA GeForce RTX 3060 Ti (595.112.07).

| GPU ms at the view | water | grass | rock | house | landscape |
| --- | --- | --- | --- | --- | --- |
| native (median / p95 of 120 frames) | 5.84 / 18.23 | 6.07 / 6.28 | 5.44 / 5.59 | 7.54 / 7.72 | 7.96 / 8.12 |
| webgpu (median of 120 frames) | 6.67 | 6.95 | 6.42 | 8.80 | 9.10 |
| webgl2 (median of 120 frames) | wall 15.5 | wall 16.5 | wall 15.0 | wall 17.4 | wall 18.7 |
