Scene acceptance (compose-once-kits, 2026-12-12): seed `green hills`, 1920 × 1080, quality high, light daylight, hour 10.5, NVIDIA GeForce RTX 3060 Ti (595.112.07).

| GPU ms at the view | water | grass | rock | house | landscape |
| --- | --- | --- | --- | --- | --- |
| native (median / p95 of 120 frames) | 6.11 / 9.33 | 6.28 / 9.54 | 5.49 / 9.06 | 8.04 / 11.21 | 8.34 / 11.52 |
| webgpu (median of 120 frames) | 7.11 | 7.37 | 6.45 | 9.04 | 9.67 |
| webgl2 (median of 120 frames) | wall 16.4 | wall 18.2 | wall 16.6 | wall 18.8 | wall 24.5 |
