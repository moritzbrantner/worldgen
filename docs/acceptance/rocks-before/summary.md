Scene acceptance (rocks-before, 2026-12-12): seed `green hills`, 1920 × 1080, quality high, light daylight, hour 10.5, NVIDIA GeForce RTX 3060 Ti (595.112.07).

| GPU ms at the view | water | grass | rock | house | landscape |
| --- | --- | --- | --- | --- | --- |
| native (median / p95 of 120 frames) | 5.61 / 11.27 | 5.85 / 5.99 | 7.88 / 7.98 | 7.23 / 7.30 | 7.59 / 7.65 |
| webgpu (median of 120 frames) | 6.39 | 6.65 | 9.38 | 8.40 | 8.93 |
| webgl2 (median of 120 frames) | wall 12.0 | wall 13.2 | wall 17.1 | wall 14.6 | wall 19.6 |
