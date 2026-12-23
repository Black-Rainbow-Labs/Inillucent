# inillucent performance scorecard

Label `nightly-20261223-080003`, platform `windows-x86_64`, 30 paired rounds per scale, bootstrap seed 17900001. Every optimization is on, which is the shipped engine.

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

Weighted geometric mean **3.722x**, 95% interval [3.668, 3.778]. The release bound is a lower bound of at least 3.00x.

### By family

| family | weight | ratio | 95% interval | verdict | required floor |
|---|---:|---:|---|---|---|
| `open.prepare` | 0.08 | 2.131x | [2.045, 2.218] | win | met |
| `read.point` | 0.16 | 16.310x | [15.847, 16.779] | win | met |
| `read.range` | 0.12 | 4.440x | [4.310, 4.576] | win | met |
| `read.analytical` | 0.10 | 10.366x | [10.194, 10.557] | win | met |
| `read.join` | 0.08 | 2.575x | [2.508, 2.643] | win | met |
| `write` | 0.20 | 2.545x | [2.472, 2.635] | win | met |
| `transaction` | 0.10 | 2.209x | [2.113, 2.302] | win | met |
| `schema` | 0.04 | 0.544x | [0.534, 0.553] | loss | **below 1.00x** |
| `extension` | 0.08 | 1.074x | [1.056, 1.091] | inconclusive | met |
| `large.values` | 0.04 | 5.942x | [5.816, 6.067] | win | met |

### By workload

| workload | family | inillucent median | SQLite median | ratio | 95% interval | samples |
|---|---|---:|---:|---:|---|---:|
| `prepare.trivial` | `open.prepare` | 2.60 ms | 2.24 ms | 0.875x | [0.752, 0.870] | 30 |
| `prepare.point` | `open.prepare` | 17.16 ms | 95.94 ms | 5.533x | [5.489, 5.731] | 30 |
| `point.rowid` | `read.point` | 4.13 ms | 85.30 ms | 21.076x | [20.263, 21.739] | 30 |
| `point.index` | `read.point` | 7.61 ms | 73.70 ms | 9.412x | [9.070, 9.804] | 30 |
| `point.miss` | `read.point` | 3.00 ms | 68.29 ms | 22.084x | [21.010, 22.722] | 30 |
| `range.covering` | `read.range` | 2.05 ms | 22.98 ms | 10.998x | [10.777, 11.488] | 30 |
| `range.lookaside` | `read.range` | 33.40 ms | 51.77 ms | 1.557x | [1.506, 1.618] | 30 |
| `range.reverse` | `read.range` | 5.73 ms | 29.47 ms | 5.007x | [4.873, 5.224] | 30 |
| `scan.aggregate` | `read.analytical` | 3.49 ms | 125.35 ms | 36.584x | [35.460, 37.181] | 30 |
| `scan.group` | `read.analytical` | 4.14 ms | 104.40 ms | 25.264x | [24.865, 25.821] | 30 |
| `scan.sort` | `read.analytical` | 33.01 ms | 408.21 ms | 12.223x | [12.063, 12.503] | 30 |
| `scan.distinct` | `read.analytical` | 1.63 ms | 1.73 ms | 1.017x | [0.983, 1.063] | 30 |
| `join.selective` | `read.join` | 6.43 ms | 44.68 ms | 6.906x | [6.636, 7.050] | 30 |
| `join.range` | `read.join` | 36.41 ms | 35.96 ms | 0.979x | [0.942, 0.996] | 30 |
| `correlated.exists` | `read.correlated` | 1.37 ms | 244.30 us | 0.176x | [0.169, 0.186] | 30 |
| `correlated.in` | `read.correlated` | 231.05 us | 159.35 us | 0.699x | [0.659, 0.718] | 30 |
| `correlated.exists.selective` | `read.correlated` | 48.55 us | 34.00 us | 0.697x | [0.632, 0.745] | 30 |
| `correlated.scalar.selective` | `read.correlated` | 44.45 us | 30.90 us | 0.685x | [0.649, 0.839] | 30 |
| `correlated.exists.expression` | `read.correlated` | 12.30 ms | 11.82 ms | 0.945x | [0.912, 0.965] | 30 |
| `correlated.scalar.expression` | `read.correlated` | 12.19 ms | 483.26 ms | 39.618x | [38.613, 42.170] | 30 |
| `write.insert.batch` | `write` | 13.21 ms | 21.66 ms | 1.639x | [1.619, 2.001] | 30 |
| `write.insert.autocommit` | `write` | 121.01 ms | 430.84 ms | 3.545x | [3.428, 3.751] | 30 |
| `write.update.indexed` | `write` | 43.26 ms | 125.86 ms | 2.877x | [2.840, 2.996] | 30 |
| `write.delete` | `write` | 36.32 ms | 123.83 ms | 3.447x | [3.329, 4.091] | 30 |
| `write.upsert` | `write` | 5.25 ms | 8.35 ms | 1.609x | [1.569, 1.637] | 30 |
| `txn.autocommit` | `transaction` | 118.85 ms | 121.96 ms | 1.014x | [1.008, 1.144] | 30 |
| `txn.batched` | `transaction` | 247.41 ms | 880.62 ms | 3.527x | [3.170, 3.824] | 30 |
| `txn.large` | `transaction` | 4.05 ms | 11.88 ms | 2.899x | [2.849, 2.970] | 30 |
| `schema.index` | `schema` | 105.05 ms | 57.61 ms | 0.549x | [0.534, 0.553] | 30 |
| `extension.json` | `extension` | 1.97 ms | 1.49 ms | 0.753x | [0.737, 0.775] | 30 |
| `extension.fts.build` | `extension` | 6.98 ms | 5.70 ms | 0.802x | [0.738, 0.824] | 30 |
| `extension.fts.query` | `extension` | 25.98 ms | 16.76 ms | 0.646x | [0.629, 0.653] | 30 |
| `extension.rtree.insert` | `extension` | 3.82 ms | 5.60 ms | 1.453x | [1.427, 1.506] | 30 |
| `extension.rtree.query` | `extension` | 3.72 ms | 9.56 ms | 2.598x | [2.481, 2.619] | 30 |
| `large.read` | `large.values` | 3.07 ms | 34.02 ms | 10.974x | [10.765, 11.250] | 30 |
| `large.write` | `large.values` | 1.59 ms | 5.03 ms | 3.163x | [3.121, 3.305] | 30 |

