Scene acceptance (lighting-daylight, 2026-12-08): seed `green hills`, 1920 × 1080, quality high, light daylight, hour 10.5, NVIDIA GeForce RTX 3060 Ti (595.112.07).

| GPU ms at the view | water | grass | rock | house | landscape |
| --- | --- | --- | --- | --- | --- |
| native (median / p95 of 120 frames) | 6.04 / 11.96 | 6.67 / 6.80 | 4.85 / 4.88 | 4.04 / 4.13 | 4.55 / 4.57 |
| webgpu (median of 120 frames) | 6.31 | 6.33 | 4.89 | 4.12 | 4.53 |
| webgl2 (median of 120 frames) | wall 6.9 | wall 7.2 | wall 5.6 | wall 5.2 | wall 5.8 |
