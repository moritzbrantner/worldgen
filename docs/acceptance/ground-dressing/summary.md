Scene acceptance (ground-dressing, 2026-12-08): seed `green hills`, 1920 × 1080, quality high, light daylight, hour 10.5, NVIDIA GeForce RTX 3060 Ti (595.112.07).

| GPU ms at the view | water | grass | rock | house | landscape |
| --- | --- | --- | --- | --- | --- |
| native (median / p95 of 120 frames) | 4.32 / 12.09 | 4.64 / 4.76 | 4.59 / 4.60 | 4.30 / 4.39 | 4.32 / 4.33 |
| webgpu (median of 120 frames) | 6.47 | 6.53 | 5.25 | 4.18 | 4.70 |
| webgl2 (median of 120 frames) | wall 9.0 | wall 8.9 | wall 10.2 | wall 7.7 | wall 8.7 |
