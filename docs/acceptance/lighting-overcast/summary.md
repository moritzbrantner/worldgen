Scene acceptance (lighting-overcast, 2026-12-08): seed `green hills`, 1920 × 1080, quality high, light overcast, hour 10.5, NVIDIA GeForce RTX 3060 Ti (595.112.07).

| GPU ms at the view | water | grass | rock | house | landscape |
| --- | --- | --- | --- | --- | --- |
| native (median / p95 of 120 frames) | 2.87 / 11.76 | 3.16 / 3.17 | 3.00 / 3.01 | 2.81 / 2.82 | 2.81 / 2.81 |
| webgpu (median of 120 frames) | 3.78 | 3.80 | 2.94 | 2.48 | 2.79 |
| webgl2 (median of 120 frames) | wall 4.6 | wall 5.8 | wall 6.2 | wall 4.9 | wall 4.5 |
