Scene acceptance (before, 2026-12-13): seed `green hills`, 1920 × 1080, quality high, light daylight, hour 10.5, NVIDIA GeForce RTX 3060 Ti (595.112.07).

| GPU ms at the view | water | grass | rock | house | landscape |
| --- | --- | --- | --- | --- | --- |
| native (median / p95 of 120 frames) | 5.83 / 9.87 | 6.09 / 6.25 | 5.41 / 5.42 | 7.53 / 7.72 | 7.95 / 8.12 |
| webgpu (median of 120 frames) | 6.76 | 6.92 | 6.34 | 8.79 | 9.19 |
| webgl2 (median of 120 frames) | wall 16.8 | wall 14.6 | wall 12.3 | wall 16.8 | wall 21.2 |
