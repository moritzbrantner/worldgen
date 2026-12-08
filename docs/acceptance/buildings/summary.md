Scene acceptance (buildings, 2026-12-08): seed `green hills`, 1920 × 1080, quality high, hour 10.5, NVIDIA GeForce RTX 3060 Ti (595.112.07).

| GPU ms at the view | water | grass | rock | house | landscape |
| --- | --- | --- | --- | --- | --- |
| native (median / p95 of 120 frames) | 2.96 / 4.66 | 2.76 / 4.12 | 3.05 / 4.31 | 1.60 / 1.61 | 1.81 / 1.83 |
| webgpu (median of 120 frames) | 4.04 | 2.73 | 1.89 | 1.66 | 1.80 |
| webgl2 (median of 120 frames) | wall 8.4 | wall 8.0 | wall 5.0 | wall 5.7 | wall 6.1 |
