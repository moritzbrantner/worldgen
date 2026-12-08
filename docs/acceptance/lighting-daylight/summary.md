Scene acceptance (lighting-daylight, 2026-12-08): seed `green hills`, 1920 × 1080, quality high, light daylight, hour 10.5, NVIDIA GeForce RTX 3060 Ti (595.112.07).

| GPU ms at the view | water | grass | rock | house | landscape |
| --- | --- | --- | --- | --- | --- |
| native (median / p95 of 120 frames) | 4.09 / 15.29 | 4.46 / 4.59 | 4.52 / 4.53 | 4.32 / 4.41 | 4.24 / 4.24 |
| webgpu (median of 120 frames) | 6.26 | 6.42 | 5.00 | 4.16 | 4.74 |
| webgl2 (median of 120 frames) | wall 8.6 | wall 9.3 | wall 11.2 | wall 9.4 | wall 11.7 |
