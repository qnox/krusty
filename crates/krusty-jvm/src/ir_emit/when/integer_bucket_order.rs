//! The order in which a default-constructed `java.util.HashMap<Integer, …>` iterates its keys.
//!
//! kotlinc fills such a map while lowering a `when` over strings and emits the cases in iteration
//! order. The behaviour below was measured on a real JVM with the programs in
//! `tests/hash_order/`:
//!
//! * The table starts with 16 buckets and doubles once the entry count exceeds 3/4 of its size.
//! * A key's bucket is its spread hash, `h ^ (h >>> 16)`, modulo the table size.
//! * Iteration walks the buckets by index. A bucket lists its entries in insertion order, and
//!   doubling splits it into two without reordering.
//! * Inserting into a bucket that already holds eight entries doubles a table of fewer than 64
//!   buckets, and turns the bucket into a tree in a larger one.
//! * A tree bucket is a red-black tree over the signed spread hash. Its root is listed first, and
//!   a later entry is listed right after its tree parent.
//! * Doubling turns a tree's half with at most six entries back into a list, keeps the tree when
//!   the other half is empty, and otherwise builds a new tree from the half in listed order.
//!
//! Trees need many colliding hashes, so [`iteration_order`] only counts entries per bucket until
//! the first tree appears. Without one, the order is a stable sort by bucket.

/// Entries a bucket holds before the next insertion doubles the table or builds a tree.
const FULL_BUCKET: u8 = 8;
/// The smallest table that builds trees.
const MIN_TREE_TABLE: usize = 64;
/// The most entries of a split tree that become a list.
const MAX_UNTREED: usize = 6;
const INITIAL_TABLE: usize = 16;
/// The absent entry in the links of [`Node`] and [`Bucket`].
const NONE: u32 = u32::MAX;

/// Positions of the distinct `keys`, given in insertion order, in iteration order.
pub(super) fn iteration_order(keys: &[i32]) -> Vec<usize> {
    let mut small = [0u8; MIN_TREE_TABLE];
    let mut large = Vec::new();
    let mut table = INITIAL_TABLE;
    let mut inserted = 0;
    loop {
        let counts = if table <= MIN_TREE_TABLE {
            &mut small[..table]
        } else {
            large.resize(table, 0);
            &mut large[..]
        };
        counts.fill(0);
        for &key in &keys[..inserted] {
            counts[slot(spread(key), table)] += 1;
        }
        // The insertion that exceeds the load limit still goes into the smaller table.
        let stage_end = keys.len().min(load_limit(table) + 1);
        let mut crowded = false;
        while inserted < stage_end && !crowded {
            let count = &mut counts[slot(spread(keys[inserted]), table)];
            crowded = *count >= FULL_BUCKET;
            if crowded && table >= MIN_TREE_TABLE {
                return TreeTable::new(keys, inserted, table).iteration_order(inserted);
            }
            *count += 1;
            inserted += 1;
        }
        if crowded || inserted > load_limit(table) {
            table *= 2;
        } else {
            return if table <= MIN_TREE_TABLE {
                sort_by_slot(keys, counts, &mut [0; MIN_TREE_TABLE][..table])
            } else {
                sort_by_slot(keys, counts, &mut vec![0; table])
            };
        }
    }
}

/// Stable counting sort of the positions of `keys` by slot, given the entry count of each slot.
fn sort_by_slot(keys: &[i32], counts: &[u8], starts: &mut [u32]) -> Vec<usize> {
    let mut start = 0;
    for (slot_start, &count) in starts.iter_mut().zip(counts) {
        *slot_start = start;
        start += u32::from(count);
    }
    let mut order = vec![0; keys.len()];
    for (index, &key) in keys.iter().enumerate() {
        let next = &mut starts[slot(spread(key), counts.len())];
        order[*next as usize] = index;
        *next += 1;
    }
    order
}

/// Distinct keys have distinct spread hashes, because this is invertible.
fn spread(key: i32) -> u32 {
    let key = key as u32;
    key ^ (key >> 16)
}

/// The slot of a spread hash in a table whose size is a power of two.
fn slot(hash: u32, table: usize) -> usize {
    hash as usize & (table - 1)
}

/// The most entries a table holds without doubling.
fn load_limit(table: usize) -> usize {
    table / 4 * 3
}

/// A key's place in its bucket's list and, in a tree bucket, in the tree.
#[derive(Clone, Copy)]
struct Node {
    hash: u32,
    previous: u32,
    next: u32,
    parent: u32,
    /// The smaller and the greater subtree.
    children: [u32; 2],
    red: bool,
}

#[derive(Clone, Copy)]
struct Bucket {
    /// The first listed entry, which is also the root of a tree bucket.
    first: u32,
    is_tree: bool,
}

const EMPTY_BUCKET: Bucket = Bucket {
    first: NONE,
    is_tree: false,
};

/// A table of at least [`MIN_TREE_TABLE`] buckets, some of which are trees.
struct TreeTable {
    nodes: Vec<Node>,
    buckets: Vec<Bucket>,
}

impl TreeTable {
    /// A table of `size` buckets that lists the first `inserted` keys in insertion order.
    fn new(keys: &[i32], inserted: usize, size: usize) -> Self {
        let nodes = keys
            .iter()
            .map(|&key| Node {
                hash: spread(key),
                previous: NONE,
                next: NONE,
                parent: NONE,
                children: [NONE; 2],
                red: false,
            })
            .collect();
        let mut table = Self {
            nodes,
            buckets: vec![EMPTY_BUCKET; size],
        };
        for index in (0..inserted).rev() {
            let bucket = slot(table.nodes[index].hash, size);
            table.list_first(bucket, index as u32);
        }
        table
    }

    /// Insert the keys from position `inserted` on and list all of them.
    fn iteration_order(mut self, inserted: usize) -> Vec<usize> {
        for index in inserted..self.nodes.len() {
            self.insert(index as u32);
            if index + 1 > load_limit(self.buckets.len()) {
                self.double();
            }
        }
        let mut order = Vec::with_capacity(self.nodes.len());
        for bucket in &self.buckets {
            let mut entry = bucket.first;
            while entry != NONE {
                order.push(entry as usize);
                entry = self.nodes[entry as usize].next;
            }
        }
        order
    }

    fn insert(&mut self, entry: u32) {
        let slot = slot(self.nodes[entry as usize].hash, self.buckets.len());
        let Bucket { first, is_tree } = self.buckets[slot];
        if is_tree {
            let (root, parent) = self.insert_into_tree(first, entry);
            self.list_after(parent, entry);
            self.move_first(slot, root);
        } else if first == NONE {
            self.buckets[slot].first = entry;
        } else {
            let mut last = first;
            let mut length = 1;
            while self.nodes[last as usize].next != NONE {
                last = self.nodes[last as usize].next;
                length += 1;
            }
            self.list_after(last, entry);
            if length >= FULL_BUCKET {
                self.build_tree(slot);
            }
        }
    }

    fn list_first(&mut self, slot: usize, entry: u32) {
        let next = std::mem::replace(&mut self.buckets[slot].first, entry);
        self.nodes[entry as usize].previous = NONE;
        self.nodes[entry as usize].next = next;
        if next != NONE {
            self.nodes[next as usize].previous = entry;
        }
    }

    fn list_after(&mut self, previous: u32, entry: u32) {
        let next = std::mem::replace(&mut self.nodes[previous as usize].next, entry);
        self.nodes[entry as usize].previous = previous;
        self.nodes[entry as usize].next = next;
        if next != NONE {
            self.nodes[next as usize].previous = entry;
        }
    }

    fn move_first(&mut self, slot: usize, entry: u32) {
        if self.buckets[slot].first == entry {
            return;
        }
        let Node { previous, next, .. } = self.nodes[entry as usize];
        self.nodes[previous as usize].next = next;
        if next != NONE {
            self.nodes[next as usize].previous = previous;
        }
        self.list_first(slot, entry);
    }

    /// Turn a list into a tree by inserting its entries in listed order.
    fn build_tree(&mut self, slot: usize) {
        let mut root = NONE;
        let mut entry = self.buckets[slot].first;
        while entry != NONE {
            (root, _) = self.insert_into_tree(root, entry);
            entry = self.nodes[entry as usize].next;
        }
        self.buckets[slot].is_tree = true;
        self.move_first(slot, root);
    }

    fn double(&mut self) {
        let size = self.buckets.len();
        self.buckets.resize(size * 2, EMPTY_BUCKET);
        for slot in 0..size {
            let Bucket { first, is_tree } = self.buckets[slot];
            self.buckets[slot] = EMPTY_BUCKET;
            let halves = [slot, slot + size];
            let mut last = [NONE; 2];
            let mut lengths = [0; 2];
            let mut entry = first;
            while entry != NONE {
                let next = std::mem::replace(&mut self.nodes[entry as usize].next, NONE);
                let half = usize::from(self.nodes[entry as usize].hash as usize & size != 0);
                if last[half] == NONE {
                    self.list_first(halves[half], entry);
                } else {
                    self.list_after(last[half], entry);
                }
                last[half] = entry;
                lengths[half] += 1;
                entry = next;
            }
            for half in 0..2 {
                if is_tree && lengths[half] > MAX_UNTREED {
                    if lengths[1 - half] == 0 {
                        self.buckets[halves[half]].is_tree = true;
                    } else {
                        self.build_tree(halves[half]);
                    }
                }
            }
        }
    }

    /// Add `entry` as a leaf below `root` and rebalance. Returns the new root and the parent that
    /// the leaf was added to.
    fn insert_into_tree(&mut self, root: u32, entry: u32) -> (u32, u32) {
        let hash = self.nodes[entry as usize].hash as i32;
        let mut leaf_parent = NONE;
        let mut side = 0;
        let mut below = root;
        while below != NONE {
            leaf_parent = below;
            let node = &self.nodes[below as usize];
            side = usize::from(hash > node.hash as i32);
            below = node.children[side];
        }
        let node = &mut self.nodes[entry as usize];
        node.parent = leaf_parent;
        node.children = [NONE; 2];
        node.red = leaf_parent != NONE;
        if leaf_parent == NONE {
            return (entry, NONE);
        }
        self.nodes[leaf_parent as usize].children[side] = entry;
        (self.rebalance(root, entry), leaf_parent)
    }

    /// Restore the red-black rules after `entry` became red. Returns the new root.
    fn rebalance(&mut self, root: u32, mut entry: u32) -> u32 {
        loop {
            let parent = self.nodes[entry as usize].parent;
            if parent == NONE {
                self.nodes[entry as usize].red = false;
                return root;
            }
            if !self.nodes[parent as usize].red {
                return root;
            }
            // The root is black, so a red parent has a parent.
            let grandparent = self.nodes[parent as usize].parent;
            let side = self.side(grandparent, parent);
            let uncle = self.nodes[grandparent as usize].children[1 - side];
            if uncle != NONE && self.nodes[uncle as usize].red {
                self.nodes[parent as usize].red = false;
                self.nodes[uncle as usize].red = false;
                self.nodes[grandparent as usize].red = true;
                entry = grandparent;
                continue;
            }
            // Put the middle one of the three on top, with the other two as its red children.
            let top = if self.side(parent, entry) == side {
                parent
            } else {
                self.lift(entry, parent);
                entry
            };
            self.lift(top, grandparent);
            self.nodes[top as usize].red = false;
            self.nodes[grandparent as usize].red = true;
            return if grandparent == root { top } else { root };
        }
    }

    fn side(&self, parent: u32, child: u32) -> usize {
        usize::from(self.nodes[parent as usize].children[1] == child)
    }

    /// Rotate `child` into the place of its `parent`.
    fn lift(&mut self, child: u32, parent: u32) {
        let side = self.side(parent, child);
        let inner = std::mem::replace(&mut self.nodes[child as usize].children[1 - side], parent);
        self.nodes[parent as usize].children[side] = inner;
        if inner != NONE {
            self.nodes[inner as usize].parent = parent;
        }
        let above = std::mem::replace(&mut self.nodes[parent as usize].parent, child);
        self.nodes[child as usize].parent = above;
        if above != NONE {
            let above_side = self.side(above, parent);
            self.nodes[above as usize].children[above_side] = child;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::iteration_order;

    #[test]
    fn small_table_keeps_bucket_order() {
        assert_eq!(iteration_order(&[3, 1, 2, 17]), [1, 3, 2, 0]);
    }

    #[test]
    fn ninth_entry_of_a_bucket_doubles_a_small_table() {
        let keys: Vec<i32> = (0..9).map(|i| i * 16).collect();
        assert_eq!(iteration_order(&keys), [0, 2, 4, 6, 8, 1, 3, 5, 7]);
    }

    /// Output of a real JVM: 30 filler keys, then 18 keys sharing one bucket of a tree table.
    #[test]
    fn tree_bucket_lists_its_root_first() {
        let keys: Vec<i32> = (1..=30).chain((0..18).map(|i| i << 26)).collect();
        let expected: Vec<usize> = [
            37, 33, 30, 31, 32, 34, 35, 36, 38, 39, 40, 41, 42, 43, 44, 45, 46, 47,
        ]
        .into_iter()
        .chain(0..30)
        .collect();
        assert_eq!(iteration_order(&keys), expected);
    }

    /// JVM output of `tests/hash_order/Split.java 30 24`: both halves become trees again.
    #[test]
    fn doubling_rebuilds_both_large_halves_of_a_tree() {
        let keys: Vec<i32> = (1..=30).chain((0..24).map(|i| i * 64)).collect();
        assert_eq!(
            iteration_order(&keys),
            [
                36, 30, 32, 34, 38, 40, 42, 44, 46, 48, 50, 52, 0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10,
                11, 12, 13, 14, 15, 16, 17, 18, 19, 20, 21, 22, 23, 24, 25, 26, 27, 28, 29, 37, 33,
                31, 35, 39, 41, 43, 45, 47, 49, 51, 53
            ]
        );
    }

    /// JVM output of `tests/hash_order/Split.java 37 12`: both halves become lists.
    #[test]
    fn doubling_turns_small_halves_of_a_tree_into_lists() {
        let keys: Vec<i32> = (1..=37).chain((0..12).map(|i| i * 64)).collect();
        assert_eq!(
            iteration_order(&keys),
            [
                37, 39, 41, 43, 45, 47, 0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16,
                17, 18, 19, 20, 21, 22, 23, 24, 25, 26, 27, 28, 29, 30, 31, 32, 33, 34, 35, 36, 40,
                38, 42, 44, 46, 48
            ]
        );
    }
}
