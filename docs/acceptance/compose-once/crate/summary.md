Scene acceptance (compose-once-crate, 2026-12-12): seed `green hills`, 1920 × 1080, quality high, light daylight, hour 10.5, NVIDIA GeForce RTX 3060 Ti (595.112.07).

| GPU ms at the view | water | grass | rock | house | landscape |
| --- | --- | --- | --- | --- | --- |
| native (median / p95 of 120 frames) | 5.99 / 9.15 | 6.12 / 9.23 | 5.45 / 8.84 | 7.58 / 11.08 | 7.96 / 12.36 |
| webgpu (median of 120 frames) | 6.78 | 6.97 | 6.20 | 9.04 | 9.68 |
| webgl2 (median of 120 frames) | wall 16.5 | wall 18.1 | wall 16.2 | wall 18.4 | wall 22.4 |
