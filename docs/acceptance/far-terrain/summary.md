Scene acceptance (far-terrain, 2026-12-08): seed `green hills`, 1920 × 1080, quality high, light daylight, hour 10.5, NVIDIA GeForce RTX 3060 Ti (595.112.07).

| GPU ms at the view | water | grass | rock | house | landscape |
| --- | --- | --- | --- | --- | --- |
| native (median / p95 of 120 frames) | 4.17 / 9.22 | 4.44 / 4.57 | 4.41 / 4.42 | 4.19 / 4.29 | 4.20 / 4.21 |
| webgpu (median of 120 frames) | 6.27 | 6.38 | 4.81 | 4.14 | 4.67 |
| webgl2 (median of 120 frames) | wall 7.8 | wall 7.4 | wall 5.9 | wall 6.0 | wall 6.4 |
