Scene acceptance (no-placeholders-before, 2026-12-13): seed `green hills`, 1920 × 1080, quality high, light daylight, hour 10.5, NVIDIA GeForce RTX 3060 Ti (595.112.07).

| GPU ms at the view | water | grass | rock | house | landscape |
| --- | --- | --- | --- | --- | --- |
| native (median / p95 of 120 frames) | 5.88 / 11.35 | 6.12 / 6.25 | 5.40 / 5.42 | 7.59 / 7.68 | 7.93 / 8.03 |
| webgpu (median of 120 frames) | 6.90 | 7.09 | 6.44 | 8.83 | 9.11 |
| webgl2 (median of 120 frames) | wall 14.3 | wall 15.2 | wall 13.6 | wall 17.9 | wall 21.0 |
