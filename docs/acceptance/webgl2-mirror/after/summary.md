Scene acceptance (after, 2026-12-13): seed `green hills`, 1920 × 1080, quality high, light daylight, hour 10.5, NVIDIA GeForce RTX 3060 Ti (595.112.07).

| GPU ms at the view | water | grass | rock | house | landscape |
| --- | --- | --- | --- | --- | --- |
| native (median / p95 of 120 frames) | 5.89 / 18.39 | 6.13 / 6.33 | 5.43 / 5.60 | 7.61 / 7.80 | 8.01 / 8.18 |
| webgpu (median of 120 frames) | 6.85 | 7.06 | 6.38 | 8.84 | 9.12 |
| webgl2 (median of 120 frames) | wall 14.8 | wall 15.4 | wall 15.6 | wall 18.9 | wall 22.7 |
