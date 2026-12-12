Scene acceptance (compose-once-before, 2026-12-12): seed `green hills`, 1920 × 1080, quality high, light daylight, hour 10.5, NVIDIA GeForce RTX 3060 Ti (595.112.07).

| GPU ms at the view | water | grass | rock | house | landscape |
| --- | --- | --- | --- | --- | --- |
| native (median / p95 of 120 frames) | 6.21 / 10.21 | 6.37 / 9.25 | 5.67 / 8.85 | 7.87 / 11.25 | 8.40 / 11.69 |
| webgpu (median of 120 frames) | 6.99 | 7.14 | 6.62 | 9.02 | 9.79 |
| webgl2 (median of 120 frames) | wall 16.9 | wall 17.1 | wall 16.8 | wall 19.6 | wall 25.2 |
