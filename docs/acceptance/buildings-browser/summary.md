Scene acceptance (buildings-browser, 2026-12-08): seed `green hills`, 1920 × 1080, quality high, hour 10.5, NVIDIA GeForce RTX 3060 Ti (595.112.07).

| GPU ms at the view | water | grass | rock | house | landscape |
| --- | --- | --- | --- | --- | --- |
| native (median / p95 of 120 frames) | 2.69 / 20.89 | 2.74 / 2.93 | 1.81 / 1.83 | 1.61 / 1.62 | 1.76 / 1.77 |
| webgpu (median of 120 frames) | 2.77 | 2.78 | 1.95 | 1.72 | 1.92 |
| webgl2 (median of 120 frames) | wall 6.8 | wall 7.1 | wall 6.7 | wall 5.7 | wall 5.6 |
