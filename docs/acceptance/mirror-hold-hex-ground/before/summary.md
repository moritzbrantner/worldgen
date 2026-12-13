Scene acceptance (before, 2026-12-13): seed `green hills`, 1920 × 1080, quality high, light daylight, hour 10.5, NVIDIA GeForce RTX 3060 Ti (595.112.07).

| GPU ms at the view | water | grass | rock | house | landscape |
| --- | --- | --- | --- | --- | --- |
| native (median / p95 of 120 frames) | 5.28 / 10.36 | 5.28 / 5.40 | 4.39 / 4.65 | 6.43 / 6.52 | 5.89 / 6.25 |
| webgpu (median of 120 frames) | 6.01 | 6.07 | 5.17 | 7.34 | 6.98 |
| webgl2 (median of 120 frames) | wall 11.7 | wall 12.0 | wall 10.4 | wall 14.3 | wall 17.5 |
