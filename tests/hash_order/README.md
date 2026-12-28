# HashMap iteration-order experiments

These programs put `Integer` keys into a default `java.util.HashMap` and print the resulting
iteration order. `crates/krusty-jvm/src/ir_emit/when/integer_bucket_order.rs` implements the
behaviour they show. Run one with `java <Program>.java <args>`.

1. `BucketGrowth`: the keys `i * 16` share bucket 0 of a 16-bucket table. Up to 8 keys iterate in
   insertion order. The 9th splits them into even and odd `i`, and the 17th splits them again, so
   a bucket that already holds eight entries doubles a small table on the next insertion.
2. `TreeBucket 30`: 30 other keys grow the table to 64 buckets, and the keys `i << 26` share
   bucket 0. From the 9th key on, `i = 3` comes first, and from the 18th, `i = 7`. These are the
   roots of a red-black tree after the same insertions, so a crowded bucket of a large table is
   such a tree and lists its root first.
3. `Split 30 24` and `Split 37 12`: doubling the table splits a tree. A half of more than six
   entries is a tree again, and a smaller half is a list.
4. `Generate <seed> <cases>`: random key sets (uniform, dense, clustered, and many keys in one
   bucket), printed as `keys in insertion order | their positions in iteration order`. The
   implementation reproduces every set that was tried.
