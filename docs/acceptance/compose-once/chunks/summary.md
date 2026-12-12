Scene acceptance (compose-once-chunks, 2026-12-12): seed `green hills`, 1920 × 1080, quality high, light daylight, hour 10.5, NVIDIA GeForce RTX 3060 Ti (595.112.07).

| GPU ms at the view | water | grass | rock | house | landscape |
| --- | --- | --- | --- | --- | --- |
| native (median / p95 of 120 frames) | 6.22 / 9.94 | 6.33 / 9.54 | 5.66 / 8.96 | 7.94 / 11.08 | 8.21 / 12.25 |
| webgpu (median of 120 frames) | 6.93 | 7.36 | 6.42 | 8.89 | 9.83 |
| webgl2 (median of 120 frames) | wall 17.1 | wall 17.0 | wall 15.8 | wall 18.8 | wall 23.8 |
