Scene acceptance (baseline, 2026-12-08): seed `green hills`, 1920 × 1080, quality high, hour 10.5, NVIDIA GeForce RTX 3060 Ti (595.112.07).

| GPU ms at the view | water | grass | rock | house | landscape |
| --- | --- | --- | --- | --- | --- |
| native (median / p95 of 120 frames) | 2.54 / 11.07 | 2.68 / 2.95 | 1.77 / 1.98 | 1.44 / 1.46 | 1.77 / 1.79 |
| webgpu (median of 120 frames) | 2.64 | 2.71 | 1.82 | 1.54 | 1.87 |
| webgl2 (median of 120 frames) | wall 11.0 | wall 10.2 | wall 7.5 | wall 7.0 | wall 7.1 |
