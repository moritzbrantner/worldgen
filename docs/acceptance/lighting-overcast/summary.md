Scene acceptance (lighting-overcast, 2026-12-08): seed `green hills`, 1920 × 1080, quality high, light overcast, hour 10.5, NVIDIA GeForce RTX 3060 Ti (595.112.07).

| GPU ms at the view | water | grass | rock | house | landscape |
| --- | --- | --- | --- | --- | --- |
| native (median / p95 of 120 frames) | 3.71 / 12.40 | 4.13 / 4.15 | 2.97 / 2.98 | 2.49 / 2.49 | 2.73 / 2.74 |
| webgpu (median of 120 frames) | 3.75 | 3.79 | 2.91 | 2.47 | 2.70 |
| webgl2 (median of 120 frames) | wall 2.7 | wall 2.8 | wall 2.1 | wall 3.2 | wall 3.3 |
