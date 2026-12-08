Scene acceptance (buildings-lod, 2026-12-08): seed `green hills`, 1920 × 1080, quality high, hour 10.5, NVIDIA GeForce RTX 3060 Ti (595.112.07).

| GPU ms at the view | water | grass | rock | house | landscape |
| --- | --- | --- | --- | --- | --- |
| native (median / p95 of 120 frames) | 2.50 / 13.81 | 2.62 / 2.64 | 2.54 / 2.55 | 2.36 / 2.36 | 2.31 / 2.32 |
| webgpu (median of 120 frames) | 3.96 | 4.00 | 2.80 | 2.20 | 2.58 |
| webgl2 (median of 120 frames) | wall 6.0 | wall 6.5 | wall 5.1 | wall 5.3 | wall 5.0 |
