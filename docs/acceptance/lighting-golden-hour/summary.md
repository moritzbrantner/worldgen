Scene acceptance (lighting-golden-hour, 2026-12-08): seed `green hills`, 1920 × 1080, quality high, light golden-hour, hour 17.537837982177734, NVIDIA GeForce RTX 3060 Ti (595.112.07).

| GPU ms at the view | water | grass | rock | house | landscape |
| --- | --- | --- | --- | --- | --- |
| native (median / p95 of 120 frames) | 4.27 / 9.85 | 4.55 / 5.00 | 4.46 / 4.64 | 4.24 / 4.69 | 4.21 / 4.55 |
| webgpu (median of 120 frames) | 6.56 | 6.62 | 5.09 | 4.17 | 4.82 |
| webgl2 (median of 120 frames) | wall 9.9 | wall 10.9 | wall 8.7 | wall 8.9 | wall 7.5 |
