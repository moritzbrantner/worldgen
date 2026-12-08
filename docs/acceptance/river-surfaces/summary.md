Scene acceptance (river-surfaces, 2026-12-08): seed `green hills`, 1920 × 1080, quality high, hour 10.5, NVIDIA GeForce RTX 3060 Ti (595.112.07).

| GPU ms at the view | water | grass | rock | house | landscape |
| --- | --- | --- | --- | --- | --- |
| native (median / p95 of 120 frames) | 2.66 / 11.65 | 2.74 / 2.77 | 1.76 / 2.00 | 1.51 / 1.54 | 1.76 / 2.08 |
| webgpu (median of 120 frames) | 2.72 | 2.71 | 1.89 | 1.64 | 1.81 |
| webgl2 (median of 120 frames) | wall 9.3 | wall 8.4 | wall 5.5 | wall 9.4 | wall 9.9 |
