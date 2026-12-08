# inillucent performance scorecard

Label `nightly-20261208-080011`, platform `windows-x86_64`, 30 paired rounds per scale, bootstrap seed 17900001. Every optimization is on, which is the shipped engine.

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

Weighted geometric mean **4.035x**, 95% interval [3.904, 4.118]. The release bound is a lower bound of at least 3.00x.

### By family

| family | weight | ratio | 95% interval | verdict | required floor |
|---|---:|---:|---|---|---|
| `open.prepare` | 0.08 | 2.372x | [2.180, 2.578] | win | met |
| `read.point` | 0.16 | 16.293x | [15.464, 17.108] | win | met |
| `read.range` | 0.12 | 4.455x | [4.256, 4.649] | win | met |
| `read.analytical` | 0.10 | 10.140x | [9.611, 10.723] | win | met |
| `read.join` | 0.08 | 2.748x | [2.608, 2.885] | win | met |
| `write` | 0.20 | 2.885x | [2.504, 3.241] | win | met |
| `transaction` | 0.10 | 2.827x | [2.514, 3.160] | win | met |
| `schema` | 0.04 | 0.744x | [0.545, 1.084] | inconclusive | **below 1.00x** |
| `extension` | 0.08 | 1.064x | [0.953, 1.164] | inconclusive | **below 1.00x** |
| `large.values` | 0.04 | 6.239x | [5.886, 6.553] | win | met |

### By workload

| workload | family | inillucent median | SQLite median | ratio | 95% interval | samples |
|---|---|---:|---:|---:|---|---:|
| `prepare.trivial` | `open.prepare` | 2.46 ms | 2.24 ms | 0.901x | [0.767, 1.024] | 30 |
| `prepare.point` | `open.prepare` | 18.04 ms | 112.29 ms | 6.168x | [6.053, 6.678] | 30 |
| `point.rowid` | `read.point` | 4.62 ms | 102.74 ms | 22.237x | [20.022, 23.267] | 30 |
| `point.index` | `read.point` | 8.97 ms | 83.12 ms | 9.434x | [8.167, 9.564] | 30 |
| `point.miss` | `read.point` | 3.31 ms | 78.11 ms | 22.737x | [21.144, 24.012] | 30 |
| `range.covering` | `read.range` | 2.22 ms | 25.99 ms | 11.560x | [10.535, 12.162] | 30 |
| `range.lookaside` | `read.range` | 41.12 ms | 63.80 ms | 1.546x | [1.499, 1.630] | 30 |
| `range.reverse` | `read.range` | 6.26 ms | 33.56 ms | 5.299x | [4.531, 5.445] | 30 |
| `scan.aggregate` | `read.analytical` | 3.63 ms | 141.18 ms | 39.022x | [33.794, 39.896] | 30 |
| `scan.group` | `read.analytical` | 4.56 ms | 115.77 ms | 26.661x | [20.995, 25.699] | 30 |
| `scan.sort` | `read.analytical` | 38.48 ms | 457.01 ms | 12.142x | [11.121, 12.105] | 30 |
| `scan.distinct` | `read.analytical` | 1.72 ms | 1.74 ms | 1.066x | [0.944, 1.180] | 30 |
| `join.selective` | `read.join` | 7.03 ms | 53.36 ms | 7.736x | [6.831, 7.913] | 30 |
| `join.range` | `read.join` | 40.74 ms | 41.39 ms | 1.021x | [0.966, 1.079] | 30 |
| `correlated.exists` | `read.correlated` | 1.46 ms | 249.00 us | 0.175x | [0.160, 0.203] | 30 |
| `correlated.in` | `read.correlated` | 240.35 us | 157.95 us | 0.635x | [0.576, 0.758] | 30 |
| `correlated.exists.selective` | `read.correlated` | 53.65 us | 34.50 us | 0.627x | [0.495, 0.876] | 30 |
| `correlated.scalar.selective` | `read.correlated` | 48.15 us | 30.45 us | 0.640x | [0.598, 1.109] | 30 |
| `correlated.exists.expression` | `read.correlated` | 13.34 ms | 12.95 ms | 0.954x | [0.918, 1.061] | 30 |
| `correlated.scalar.expression` | `read.correlated` | 13.53 ms | 536.94 ms | 40.689x | [34.655, 40.977] | 30 |
| `write.insert.batch` | `write` | 14.24 ms | 23.45 ms | 1.720x | [1.482, 2.885] | 30 |
| `write.insert.autocommit` | `write` | 127.21 ms | 649.27 ms | 5.087x | [4.584, 5.750] | 30 |
| `write.update.indexed` | `write` | 49.93 ms | 161.10 ms | 3.210x | [2.887, 4.142] | 30 |
| `write.delete` | `write` | 40.94 ms | 159.57 ms | 3.919x | [3.155, 3.980] | 30 |
| `write.upsert` | `write` | 5.76 ms | 9.67 ms | 1.685x | [1.117, 1.974] | 30 |
| `txn.autocommit` | `transaction` | 126.75 ms | 162.54 ms | 1.267x | [0.757, 1.374] | 30 |
| `txn.batched` | `transaction` | 269.99 ms | 1.44 s | 5.183x | [5.260, 7.093] | 30 |
| `txn.large` | `transaction` | 4.19 ms | 14.89 ms | 3.440x | [3.147, 4.123] | 30 |
| `schema.index` | `schema` | 108.32 ms | 73.11 ms | 0.676x | [0.545, 1.084] | 30 |
| `extension.json` | `extension` | 2.01 ms | 1.65 ms | 0.788x | [0.686, 0.850] | 30 |
| `extension.fts.build` | `extension` | 7.41 ms | 6.14 ms | 0.838x | [0.536, 0.914] | 30 |
| `extension.fts.query` | `extension` | 29.99 ms | 20.20 ms | 0.614x | [0.597, 0.699] | 30 |
| `extension.rtree.insert` | `extension` | 3.82 ms | 6.23 ms | 1.610x | [1.097, 1.832] | 30 |
| `extension.rtree.query` | `extension` | 3.89 ms | 10.03 ms | 2.537x | [2.415, 2.798] | 30 |
| `large.read` | `large.values` | 3.18 ms | 39.41 ms | 12.485x | [10.646, 12.423] | 30 |
| `large.write` | `large.values` | 1.62 ms | 5.74 ms | 3.477x | [3.143, 3.557] | 30 |

