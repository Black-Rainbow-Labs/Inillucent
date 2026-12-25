# inillucent performance scorecard

Label `nightly-20261225-080003`, platform `windows-x86_64`, 30 paired rounds per scale, bootstrap seed 17900001. Every optimization is on, which is the shipped engine.

Both engines read the same plan file. The ratio is SQLite over inillucent, so **above one means inillucent is faster**. A workload whose two engines returned different answers is reported as a correctness failure and is not timed.

## Fair configuration

| setting | value |
|---|---|
| journal mode | `delete` |
| synchronous | `full` |
| page size | 4096 |
| cache | -2000 in SQLite's units: positive is pages, negative is KiB |
| statement reuse | prepared once except the `open.prepare` family |
| database | on disk, cloned from one pristine image per round |

**On memory, which is the setting most easily got wrong.** This scorecard measures the bytecode engine, whose page cache and SQLite's are both governed by the `cache_size` above, so the two arms are given the same memory by construction.

That is *not* automatic for the vectorised engine, and the Phase 1 numbers were inflated because it was not: the prototype's trees were fully resident while SQLite ran at the plan's 2 MB cache. Phase 2's gate (`inillucent-readgate`) closes it by deriving SQLite's `cache_size` from the byte size of inillucent's own buffer pool, so `--frames` moves both sides together and neither engine can be given memory the other is not. The gate prints both figures before it times anything. A ratio measured without that is a ratio between two different machines.

## Scale `medium` - 100000 rows

Weighted geometric mean **3.792x**, 95% interval [3.476, 3.808]. The release bound is a lower bound of at least 3.00x.

### By family

| family | weight | ratio | 95% interval | verdict | required floor |
|---|---:|---:|---|---|---|
| `open.prepare` | 0.08 | 2.007x | [1.934, 2.079] | win | met |
| `read.point` | 0.16 | 15.418x | [15.151, 15.692] | win | met |
| `read.range` | 0.12 | 4.353x | [4.313, 4.395] | win | met |
| `read.analytical` | 0.10 | 10.188x | [10.098, 10.271] | win | met |
| `read.join` | 0.08 | 2.469x | [2.439, 2.500] | win | met |
| `write` | 0.20 | 2.813x | [2.387, 3.290] | win | met |
| `transaction` | 0.10 | 1.907x | [1.588, 2.254] | win | met |
| `schema` | 0.04 | 0.449x | [0.323, 0.559] | loss | **below 1.00x** |
| `extension` | 0.08 | 1.118x | [1.108, 1.127] | inconclusive | met |
| `large.values` | 0.04 | 5.875x | [5.762, 5.973] | win | met |

### By workload

| workload | family | inillucent median | SQLite median | ratio | 95% interval | samples |
|---|---|---:|---:|---:|---|---:|
| `prepare.trivial` | `open.prepare` | 1.98 ms | 1.63 ms | 0.833x | [0.708, 0.811] | 30 |
| `prepare.point` | `open.prepare` | 12.74 ms | 67.70 ms | 5.305x | [5.229, 5.383] | 30 |
| `point.rowid` | `read.point` | 3.04 ms | 61.78 ms | 19.975x | [19.448, 20.419] | 30 |
| `point.index` | `read.point` | 6.32 ms | 52.41 ms | 8.549x | [8.245, 8.938] | 30 |
| `point.miss` | `read.point` | 2.26 ms | 48.36 ms | 21.153x | [21.148, 21.779] | 30 |
| `range.covering` | `read.range` | 1.54 ms | 16.36 ms | 10.448x | [10.439, 10.748] | 30 |
| `range.lookaside` | `read.range` | 22.91 ms | 37.47 ms | 1.630x | [1.591, 1.643] | 30 |
| `range.reverse` | `read.range` | 4.28 ms | 20.48 ms | 4.786x | [4.734, 4.917] | 30 |
| `scan.aggregate` | `read.analytical` | 2.49 ms | 91.59 ms | 36.860x | [35.966, 37.002] | 30 |
| `scan.group` | `read.analytical` | 3.03 ms | 75.99 ms | 25.119x | [24.764, 25.312] | 30 |
| `scan.sort` | `read.analytical` | 24.98 ms | 293.95 ms | 11.715x | [11.563, 11.866] | 30 |
| `scan.distinct` | `read.analytical` | 1.24 ms | 1.23 ms | 1.005x | [0.981, 1.030] | 30 |
| `join.selective` | `read.join` | 4.87 ms | 31.45 ms | 6.480x | [6.311, 6.562] | 30 |
| `join.range` | `read.join` | 26.75 ms | 25.27 ms | 0.944x | [0.937, 0.957] | 30 |
| `correlated.exists` | `read.correlated` | 1.07 ms | 173.25 us | 0.163x | [0.161, 0.169] | 30 |
| `correlated.in` | `read.correlated` | 168.55 us | 112.15 us | 0.666x | [0.615, 0.694] | 30 |
| `correlated.exists.selective` | `read.correlated` | 35.20 us | 24.15 us | 0.683x | [0.652, 0.718] | 30 |
| `correlated.scalar.selective` | `read.correlated` | 36.05 us | 21.70 us | 0.613x | [0.603, 0.633] | 30 |
| `correlated.exists.expression` | `read.correlated` | 8.61 ms | 8.68 ms | 1.018x | [0.999, 1.040] | 30 |
| `correlated.scalar.expression` | `read.correlated` | 8.12 ms | 353.07 ms | 43.629x | [42.728, 47.470] | 30 |
| `write.insert.batch` | `write` | 9.96 ms | 20.92 ms | 2.080x | [2.010, 5.469] | 30 |
| `write.insert.autocommit` | `write` | 113.87 ms | 387.52 ms | 3.388x | [2.677, 4.183] | 30 |
| `write.update.indexed` | `write` | 32.56 ms | 109.65 ms | 3.314x | [2.975, 3.350] | 30 |
| `write.delete` | `write` | 26.88 ms | 103.92 ms | 3.809x | [3.055, 3.857] | 30 |
| `write.upsert` | `write` | 4.28 ms | 7.52 ms | 1.778x | [1.026, 1.823] | 30 |
| `txn.autocommit` | `transaction` | 114.38 ms | 111.46 ms | 0.974x | [0.478, 1.071] | 30 |
| `txn.batched` | `transaction` | 228.70 ms | 790.95 ms | 3.454x | [3.167, 4.564] | 30 |
| `txn.large` | `transaction` | 3.16 ms | 10.01 ms | 3.166x | [1.683, 3.221] | 30 |
| `schema.index` | `schema` | 90.17 ms | 49.42 ms | 0.553x | [0.323, 0.559] | 30 |
| `extension.json` | `extension` | 1.50 ms | 1.13 ms | 0.756x | [0.746, 0.769] | 30 |
| `extension.fts.build` | `extension` | 5.59 ms | 5.21 ms | 0.915x | [0.900, 0.935] | 30 |
| `extension.fts.query` | `extension` | 18.83 ms | 12.03 ms | 0.637x | [0.632, 0.643] | 30 |
| `extension.rtree.insert` | `extension` | 3.06 ms | 4.88 ms | 1.582x | [1.550, 1.628] | 30 |
| `extension.rtree.query` | `extension` | 2.74 ms | 6.83 ms | 2.485x | [2.452, 2.521] | 30 |
| `large.read` | `large.values` | 2.32 ms | 24.28 ms | 10.559x | [10.443, 10.694] | 30 |
| `large.write` | `large.values` | 1.42 ms | 4.68 ms | 3.288x | [3.163, 3.365] | 30 |

