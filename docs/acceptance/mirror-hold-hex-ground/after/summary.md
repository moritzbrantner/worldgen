Scene acceptance (after, 2026-12-13): seed `green hills`, 1920 × 1080, quality high, light daylight, hour 10.5, NVIDIA GeForce RTX 3060 Ti (595.112.07).

| GPU ms at the view | water | grass | rock | house | landscape |
| --- | --- | --- | --- | --- | --- |
| native (median / p95 of 120 frames) | 5.49 / 17.31 | 5.54 / 5.65 | 4.55 / 4.81 | 6.66 / 6.77 | 6.01 / 6.38 |
| webgpu (median of 120 frames) | 6.25 | 6.35 | 5.35 | 7.60 | 7.14 |
| webgl2 (median of 120 frames) | wall 12.1 | wall 12.3 | wall 10.4 | wall 14.4 | wall 17.2 |
