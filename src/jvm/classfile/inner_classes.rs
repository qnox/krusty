//! The `InnerClasses` table: which nested classes a class names, and in what order.

use crate::fx_hash::{HashMap, HashSet};
use std::collections::BTreeSet;
use std::rc::Rc;

use super::ClassWriter;

/// One candidate `InnerClasses` entry: the nested class, its enclosing class (`None` for an anonymous
/// local), its simple name (`None` when anonymous), and the entry's access flags.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InnerClassSpec {
    pub inner: String,
    pub outer: Option<String>,
    pub name: Option<String>,
    pub access: u16,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InnerClassDetails {
    pub outer: Option<String>,
    pub name: Option<String>,
    pub access: u16,
}

pub type InnerClassResolver =
    std::sync::Arc<dyn Fn(&str) -> Option<InnerClassDetails> + Send + Sync>;

/// kotlinc's `fqNameWhenAvailable` of each class declared in executable code, by internal name.
pub type DeclarationPaths = Rc<HashMap<String, String>>;

/// What a referenced `InnerClasses` table knows of the file's classes declared in executable code.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct LocalDeclarations {
    /// The qualified names their rows sort by.
    paths: DeclarationPaths,
    /// The internal name of the class each is declared in, by its own: kotlinc's `ClassCodegen`
    /// lists every class it generates from its own code, whether or not that code names it.
    declaring: Rc<HashMap<String, String>>,
    /// Declared classes (such as speculative `ContinuationImpl`s) that still participate in
    /// declaring-class ordering and enclosing-row retention, but are retained only when actually
    /// referenced by bytecode rather than unconditionally by their declaring class.
    reference_only_declared: Rc<HashSet<String>>,
    /// Stable source visitation, available only for authenticated source declarations.
    source_orders: Rc<HashMap<String, u32>>,
    /// Specialized suspend lambdas regenerated into a caller. The caller references them without
    /// an `InnerClasses` row; the class itself and classes it encloses still list the row.
    call_sites: Rc<crate::fx_hash::HashSet<String>>,
    /// The launcher class of a `suspend fun main`, when the file has one.
    launcher: Option<Rc<LauncherRow>>,
    /// Runtime capture holders referenced only by instructions copied from an inline declaration,
    /// by the physical caller class that received those instructions. The copied instruction does
    /// not replay the declaration class's `visitInnerClass` event.
    copied_inline_holders: Rc<HashMap<String, HashSet<String>>>,
    /// Capture holders the same physical caller independently introduces in its own source body.
    /// Such an introduction still visits the row even when another reference was copied inline.
    independent_capture_holders: Rc<HashMap<String, HashSet<String>>>,
    /// The table orders the file's writers computed, shared by all of them.
    orders: Rc<TableOrders>,
    /// This writer's rows whose qualified names tie, by group: kotlinc lists them in the order
    /// its pool met their classes, which is known only once the pool is laid out.
    tied: Vec<Vec<String>>,
}

/// kotlinc lists the launcher class of a `suspend fun main` apart from the pool order the other
/// rows of its qualified name follow: behind the continuation classes among them, ahead of the rest.
#[derive(Debug, PartialEq, Eq)]
pub struct LauncherRow {
    /// The launcher class's internal name.
    pub class: String,
    /// The internal names of the file's continuation classes.
    pub continuations: HashSet<String>,
}

/// Table orders already computed for one file's writers.
///
/// Every writer of a file registers the file's whole nest, and most of them order exactly the same
/// candidates. The order is a function of the candidates and the file's declaration paths and
/// declaring classes, plus the pool position of classes whose qualified names tie. An order computed
/// without a tie is therefore reused by any writer whose candidates are equal, instead of every
/// writer sorting the whole nest again.
#[derive(Default)]
pub struct TableOrders {
    known: std::cell::RefCell<Vec<TableOrder>>,
}

/// One equal-name group at the constant-pool boundary. Generated and referenced rows follow
/// final pool order; the current writer's source declarations keep visitation order in their slots.
pub(super) struct TiedInnerRows {
    pub(super) rows: Vec<u16>,
    pub(super) declarations: Vec<u16>,
    /// The group's launcher row, and the continuation rows it follows.
    pub(super) launcher: Option<(u16, Vec<u16>)>,
}

/// Move the launcher of `group` behind its last continuation, or to its front.
pub(super) fn place_launcher<T>(
    group: &mut Vec<T>,
    is_launcher: impl Fn(&T) -> bool,
    is_continuation: impl Fn(&T) -> bool,
) {
    let Some(from) = group.iter().position(is_launcher) else {
        return;
    };
    let launcher = group.remove(from);
    let to = group
        .iter()
        .rposition(is_continuation)
        .map_or(0, |last| last + 1);
    group.insert(to, launcher);
}

struct TableOrder {
    candidates: Vec<Rc<InnerClassSpec>>,
    paths: DeclarationPaths,
    declaring: Rc<HashMap<String, String>>,
    /// The candidate index each table row takes, in table order.
    order: Vec<usize>,
}

/// The orders kept: the registration order a writer starts from and the table order it ends with
/// (which a writer orders again when it is written), with room for a writer's own discoveries.
const KEPT_TABLE_ORDERS: usize = 4;

impl TableOrders {
    fn find(
        &self,
        candidates: &[Rc<InnerClassSpec>],
        local: &LocalDeclarations,
    ) -> Option<Vec<usize>> {
        self.known
            .borrow()
            .iter()
            .find(|known| {
                Rc::ptr_eq(&known.paths, &local.paths)
                    && Rc::ptr_eq(&known.declaring, &local.declaring)
                    && known.candidates == candidates
            })
            .map(|known| known.order.clone())
    }

    fn remember(
        &self,
        candidates: Vec<Rc<InnerClassSpec>>,
        local: &LocalDeclarations,
        order: Vec<usize>,
    ) {
        let mut known = self.known.borrow_mut();
        if known.len() == KEPT_TABLE_ORDERS {
            known.remove(0);
        }
        known.push(TableOrder {
            candidates,
            paths: local.paths.clone(),
            declaring: local.declaring.clone(),
            order,
        });
    }
}

impl PartialEq for TableOrders {
    /// One file's shared orders are the same orders; their contents are a cache.
    fn eq(&self, other: &Self) -> bool {
        std::ptr::eq(self, other)
    }
}

impl Eq for TableOrders {}

impl std::fmt::Debug for TableOrders {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("TableOrders")
            .field("known", &self.known.borrow().len())
            .finish()
    }
}

/// How a class's `InnerClasses` table is built.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum InnerClassTable {
    /// kotlinc's `ClassCodegen`: every nested class the class references or its code declares,
    /// stably sorted by its qualified name. A class declared in executable code is named by the
    /// declarations enclosing it; any other by its outer class's name and its own.
    Referenced(LocalDeclarations),
    /// Every row as it was visited, as ASM writes a class that is copied.
    Visited,
}

impl Default for InnerClassTable {
    fn default() -> Self {
        Self::Referenced(LocalDeclarations::default())
    }
}

impl ClassWriter {
    /// Register a candidate `InnerClasses` entry (a nested class in this file). `finish` emits it only
    /// if `inner` is referenced as a class constant. Register the whole file's nest on every writer —
    /// the per-class filter then yields exactly the entries kotlinc emits for that class.
    pub fn add_inner_class(&mut self, spec: InnerClassSpec) {
        // Preserve the first registration because its order affects byte identity.
        if self
            .inner_class_candidates
            .iter()
            .any(|s| s.inner == spec.inner)
        {
            return;
        }
        self.inner_class_candidates.push(Rc::new(spec));
    }

    /// Register a row of a copied class's `InnerClasses` attribute the way ASM's class visitor does:
    /// `visitInnerClass` interns the inner class, its outer class and its simple name as the row is
    /// visited, then keeps the row.
    pub fn add_visited_inner_class(&mut self, spec: InnerClassSpec) {
        self.seed_class(&spec.inner);
        if let Some(outer) = &spec.outer {
            self.seed_class(outer);
        }
        if let Some(name) = &spec.name {
            self.seed_utf8(name);
        }
        self.add_inner_class(spec);
    }

    /// Register several candidates, in order, exactly as [`Self::add_inner_class`] would one at a
    /// time. A file's whole nest is registered on each of its class writers, so the duplicate check
    /// goes through one set instead of a scan of the candidates per entry.
    pub fn add_inner_classes(&mut self, specs: &[Rc<InnerClassSpec>]) {
        let mut known: HashSet<&str> = self
            .inner_class_candidates
            .iter()
            .map(|spec| spec.inner.as_str())
            .collect();
        let added: Vec<Rc<InnerClassSpec>> = specs
            .iter()
            .filter(|spec| known.insert(spec.inner.as_str()))
            .cloned()
            .collect();
        self.inner_class_candidates.extend(added);
    }

    pub fn set_inner_class_resolver(&mut self, resolver: Option<InnerClassResolver>) {
        self.inner_class_resolver = resolver;
    }

    /// The qualified names the referenced table sorts the file's local classes by.
    pub fn set_declaration_paths(&mut self, paths: DeclarationPaths) {
        if let InnerClassTable::Referenced(own) = &mut self.inner_class_table {
            own.paths = paths;
        }
    }

    /// The class each of the file's local and anonymous classes is declared in. A class lists
    /// the ones its own code declares.
    pub fn set_declaring_classes(&mut self, declaring: Rc<HashMap<String, String>>) {
        if let InnerClassTable::Referenced(own) = &mut self.inner_class_table {
            own.declaring = declaring;
        }
    }

    pub fn set_reference_only_declared(&mut self, classes: Rc<HashSet<String>>) {
        if let InnerClassTable::Referenced(own) = &mut self.inner_class_table {
            own.reference_only_declared = classes;
        }
    }

    pub fn set_launcher_row(&mut self, launcher: Option<Rc<LauncherRow>>) {
        if let InnerClassTable::Referenced(own) = &mut self.inner_class_table {
            own.launcher = launcher;
        }
    }

    pub fn set_declaration_source_orders(&mut self, orders: Rc<HashMap<String, u32>>) {
        if let InnerClassTable::Referenced(own) = &mut self.inner_class_table {
            own.source_orders = orders;
        }
    }

    /// Specialized suspend lambdas a caller constructs without listing them.
    pub fn set_call_site_classes(&mut self, call_sites: Rc<crate::fx_hash::HashSet<String>>) {
        if let InnerClassTable::Referenced(own) = &mut self.inner_class_table {
            own.call_sites = call_sites;
        }
    }

    pub fn set_copied_inline_capture_holders(
        &mut self,
        copied: Rc<HashMap<String, HashSet<String>>>,
        independent: Rc<HashMap<String, HashSet<String>>>,
    ) {
        if let InnerClassTable::Referenced(own) = &mut self.inner_class_table {
            own.copied_inline_holders = copied;
            own.independent_capture_holders = independent;
        }
    }

    /// The table orders shared by the writers of one file.
    pub fn set_table_orders(&mut self, orders: Rc<TableOrders>) {
        if let InnerClassTable::Referenced(own) = &mut self.inner_class_table {
            own.orders = orders;
        }
    }

    /// Write every registered entry, in registration order: the table of a class copied from a
    /// compiled one, whose writer is handed the rows one by one (`ClassVisitor.visitInnerClass`).
    pub fn keep_visited_inner_classes(&mut self) {
        self.inner_class_table = InnerClassTable::Visited;
    }

    /// Whether one registered nested-class declaration belongs in this writer's final
    /// `InnerClasses` table. Keep seeding and attribute construction on this one predicate: adding
    /// constants for a rejected row changes byte identity, while omitting an annotation-only row
    /// changes the class structure.
    pub(super) fn retains_inner_class(&self, spec: &InnerClassSpec) -> bool {
        self.retains_inner_class_with_presence(spec, self.names_class(&spec.inner))
    }

    /// Evaluate the shared retention predicate against an explicit view of the constant pool.
    /// Seeding uses a hypothetical presence bit while it computes the retained-set fixpoint;
    /// attribute construction passes the real pool state through `retains_inner_class`.
    fn retains_inner_class_with_presence(
        &self,
        spec: &InnerClassSpec,
        inner_present: bool,
    ) -> bool {
        if self.copied_inline_capture_holder(&spec.inner) {
            return false;
        }
        if self.call_site_regenerated(&spec.inner) {
            return self.internal_name == spec.inner || self.declared_in_class(&spec.inner);
        }
        self.inner_class_table == InnerClassTable::Visited
            || spec.outer.as_deref() == Some(self.internal_name.as_str())
            || inner_present
            || self.declares(&spec.inner)
            || self.annotation_class_refs.contains(&spec.inner)
            || self.descriptor_mentions(&spec.inner)
    }

    fn copied_inline_capture_holder(&self, inner: &str) -> bool {
        match &self.inner_class_table {
            InnerClassTable::Referenced(local) => {
                local
                    .copied_inline_holders
                    .get(&self.internal_name)
                    .is_some_and(|holders| holders.contains(inner))
                    && !local
                        .independent_capture_holders
                        .get(&self.internal_name)
                        .is_some_and(|holders| holders.contains(inner))
            }
            InnerClassTable::Visited => false,
        }
    }

    /// Whether `inner` is a call-site suspend lambda the referencing class must not list.
    fn call_site_regenerated(&self, inner: &str) -> bool {
        match &self.inner_class_table {
            InnerClassTable::Referenced(local) => local.call_sites.contains(inner),
            InnerClassTable::Visited => false,
        }
    }

    /// Whether this class is declared inside `owner`.
    fn declared_in_class(&self, owner: &str) -> bool {
        match &self.inner_class_table {
            InnerClassTable::Referenced(local) => {
                local.declaring.get(&self.internal_name).map(String::as_str) == Some(owner)
            }
            InnerClassTable::Visited => false,
        }
    }

    /// Whether this class's code declares the local or anonymous class `inner`.
    fn declares(&self, inner: &str) -> bool {
        match &self.inner_class_table {
            InnerClassTable::Referenced(local) => {
                !local.reference_only_declared.contains(inner)
                    && local.declaring.get(inner) == Some(&self.internal_name)
            }
            InnerClassTable::Visited => false,
        }
    }

    /// Seed the `InnerClasses` entries' outer-class refs and simple names at kotlinc's
    /// post-metadata pool position, in the ORDER the finished table will list them (sorted by inner
    /// internal name), and only for the entries that table will actually keep.
    ///
    /// kotlinc interns these as it visits the sorted table, so a class whose table has a sibling
    /// sorting BEFORE its own row must intern that sibling's name first: `Foo$$serializer` sorts
    /// ahead of `Foo$Companion` (`'$'` < `'C'`). Seeding only this class's own row put its name
    /// first and left the two entries transposed in the pool — the class then matched kotlinc in
    /// every other respect while still differing byte-wise.
    pub fn seed_inner_class_names(&mut self) {
        // A referenced dependency nest may not be among the source file's registered candidates.
        // Discover those rows before sorting; resolving them later from `finish` would intern their
        // names after every source row and recreate the very order mismatch this seed prevents.
        self.resolve_inner_classes();
        // kotlinc interns PER ROW, in the attribute's own field order: the inner class, then the
        // outer class, then the simple name. Interning every row's classes first and every name
        // second matches only when no row's INNER class needs interning — true for a flat table
        // (`Foo$$serializer`/`Foo$Companion`, whose inners the class already references) and for a
        // single chain, but wrong as soon as an enclosing row's inner is not otherwise referenced:
        // `A$B$C$Companion` interns `Class(A$B)` at its own row, between two other rows' entries.
        self.intern_retained_inner_rows();
    }

    /// The registered rows the finished `InnerClasses` table keeps, in table order.
    ///
    /// Retention is a FIXPOINT, computed WITHOUT interning: a row is kept once its inner class is
    /// present, and a kept row's outer or authenticated declaring owner makes an enclosing row
    /// present. Anonymous rows omit `outer` in their payload but still have a declaring owner.
    /// kotlinc adds every
    /// enclosing class of a referenced nested class to the table, so `A$B$C` keeps `A$B` even
    /// when that row sorts first and nothing else names `A$B`.
    ///
    /// Presence only ever adds a row, so the kept rows are the least fixpoint however it is reached:
    /// each row is first judged against the pool once, and a row's seeds then revisit only the row
    /// they name.
    fn retained_inner_rows(&self) -> Vec<Rc<InnerClassSpec>> {
        let specs = &self.inner_class_candidates;
        let by_inner: HashMap<&str, usize> = specs
            .iter()
            .enumerate()
            .map(|(index, spec)| (spec.inner.as_str(), index))
            .collect();
        let mut retained: Vec<bool> = specs
            .iter()
            .map(|spec| self.retains_inner_class_with_presence(spec, self.names_class(&spec.inner)))
            .collect();
        let mut pending: Vec<usize> = (0..specs.len()).filter(|&row| retained[row]).collect();
        let mut seeded: HashSet<&str> = HashSet::default();
        while let Some(row) = pending.pop() {
            let spec = &specs[row];
            let declaring_owner = match &self.inner_class_table {
                InnerClassTable::Referenced(local) => {
                    local.declaring.get(&spec.inner).map(String::as_str)
                }
                InnerClassTable::Visited => None,
            };
            for seed in std::iter::once(spec.inner.as_str())
                .chain(spec.outer.as_deref())
                .chain(declaring_owner)
            {
                if !seeded.insert(seed) {
                    continue;
                }
                let Some(&seeded_row) = by_inner.get(seed) else {
                    continue;
                };
                if !retained[seeded_row]
                    && self.retains_inner_class_with_presence(&specs[seeded_row], true)
                {
                    retained[seeded_row] = true;
                    pending.push(seeded_row);
                }
            }
        }
        specs
            .iter()
            .zip(retained)
            .filter(|&(_, keep)| keep)
            .map(|(spec, _)| Rc::clone(spec))
            .collect()
    }

    /// Intern each kept row's inner class, outer class and simple name, row by row. Both the
    /// post-metadata seeding and the class write go through here, so they keep the same rows.
    pub(super) fn intern_retained_inner_rows(&mut self) {
        for spec in self.retained_inner_rows() {
            self.cp.class(&spec.inner);
            if let Some(outer) = &spec.outer {
                self.cp.class(outer);
            }
            if let Some(name) = &spec.name {
                self.cp.utf8(name);
            }
        }
    }

    pub(super) fn resolve_inner_classes(&mut self) {
        if let Some(resolve) = self.inner_class_resolver.clone() {
            // Class constants first, then annotation types (an applied annotation is a reference
            // even though only its descriptor string reaches the pool), then the classes that
            // descriptors and generic signatures name. kotlinc's writer sorts the final table by
            // inner name, so collection order does not leak into the attribute.
            let mut referenced = self.cp.class_names();
            let mut annotation_refs: Vec<String> =
                self.annotation_class_refs.iter().cloned().collect();
            annotation_refs.sort();
            referenced.extend(annotation_refs);
            referenced.extend(self.signature_classes());
            let mut known: HashSet<String> = self
                .inner_class_candidates
                .iter()
                .map(|candidate| candidate.inner.clone())
                .collect();
            let mut discovered = Vec::new();
            // kotlinc lists every enclosing class of a referenced nested class, whether or not
            // anything else names it: a worklist walks each discovered row's outer chain.
            let mut pending: Vec<String> = referenced.iter().rev().cloned().collect();
            while let Some(inner) = pending.pop() {
                if known.contains(&inner) {
                    continue;
                }
                let Some(details) = resolve(&inner) else {
                    continue;
                };
                known.insert(inner.clone());
                if let Some(outer) = &details.outer {
                    pending.push(outer.clone());
                }
                discovered.push(Rc::new(InnerClassSpec {
                    inner,
                    outer: details.outer,
                    name: details.name,
                    access: details.access,
                }));
            }
            self.inner_class_candidates.extend(discovered);
        }
        // kotlinc writes the complete table stably sorted by qualified name (`C.Companion`,
        // `C.NestObj`, `C.Nested`, case-sensitive), classpath-discovered entries included, the
        // classes with an equal name in the order they were met.
        if let InnerClassTable::Referenced(local) = &self.inner_class_table {
            if let Some(order) = local.orders.find(&self.inner_class_candidates, local) {
                let mut rows = std::mem::take(&mut self.inner_class_candidates)
                    .into_iter()
                    .map(Some)
                    .collect::<Vec<_>>();
                self.inner_class_candidates = order
                    .into_iter()
                    .map(|row| rows[row].take().expect("each row is ordered once"))
                    .collect();
                return;
            }
            let candidates = self.inner_class_candidates.clone();
            let keys = qualified_names(&self.inner_class_candidates, &local.paths);
            let mut distinct_keys =
                HashSet::with_capacity_and_hasher(keys.len(), Default::default());
            let tied = !keys.iter().all(|key| distinct_keys.insert(key.as_str()));
            // Pool order follows the methods, the order kotlinc's codegen meets their classes.
            let met: HashMap<String, usize> = self
                .cp
                .class_names()
                .into_iter()
                .enumerate()
                .map(|(rank, class)| (class, rank))
                .collect();
            // A class no constant names is met where the code first names it in a descriptor.
            let in_descriptors = self.code_descriptor_class_order();
            let rows: Vec<_> = keys
                .into_iter()
                .zip(std::mem::take(&mut self.inner_class_candidates))
                .map(|(key, spec)| {
                    let rank = met.get(spec.inner.as_str()).copied().unwrap_or_else(|| {
                        in_descriptors
                            .get(spec.inner.as_str())
                            .map_or(usize::MAX, |place| met.len() + place)
                    });
                    (key, rank, spec)
                })
                .collect();
            let own_orders = own_source_orders(local, &self.internal_name);
            let ordered = declaration_order(
                rows,
                &local.declaring,
                &own_orders,
                local.launcher.as_deref(),
            );
            if tied {
                let groups = tied_groups(&ordered, &local.declaring);
                self.inner_class_candidates =
                    ordered.into_iter().map(|(_, _, spec)| spec).collect();
                if let InnerClassTable::Referenced(local) = &mut self.inner_class_table {
                    local.tied = groups;
                }
                return;
            }
            self.inner_class_candidates = ordered.into_iter().map(|(_, _, spec)| spec).collect();
            let index: HashMap<&str, usize> = candidates
                .iter()
                .enumerate()
                .map(|(row, spec)| (spec.inner.as_str(), row))
                .collect();
            let order = self
                .inner_class_candidates
                .iter()
                .map(|spec| index[spec.inner.as_str()])
                .collect::<Vec<_>>();
            // A table order is reusable only when each row names a class of its own.
            if index.len() == order.len() {
                let identity = (0..order.len()).collect();
                drop(index);
                local.orders.remember(candidates, local, order);
                local
                    .orders
                    .remember(self.inner_class_candidates.clone(), local, identity);
            }
        }
    }
}

impl ClassWriter {
    /// The pool indices of the classes of each group of tied rows (see [`LocalDeclarations`]).
    pub(super) fn tied_inner_rows(&self) -> Vec<TiedInnerRows> {
        let InnerClassTable::Referenced(local) = &self.inner_class_table else {
            return Vec::new();
        };
        let own_orders = own_source_orders(local, &self.internal_name);
        local
            .tied
            .iter()
            .map(|group| {
                let mut declarations = group
                    .iter()
                    .filter_map(|inner| {
                        Some((own_orders.get(inner)?, self.cp.lookup_class(inner)?))
                    })
                    .collect::<Vec<_>>();
                declarations.sort_by_key(|(order, _)| **order);
                let launcher = local.launcher.as_deref().and_then(|launcher| {
                    let row = group.iter().find(|inner| **inner == launcher.class)?;
                    let continuations = group
                        .iter()
                        .filter(|inner| launcher.continuations.contains(*inner))
                        .filter_map(|inner| self.cp.lookup_class(inner))
                        .collect();
                    Some((self.cp.lookup_class(row)?, continuations))
                });
                TiedInnerRows {
                    launcher,
                    rows: group
                        .iter()
                        .filter_map(|inner| self.cp.lookup_class(inner))
                        .collect(),
                    declarations: declarations.into_iter().map(|(_, index)| index).collect(),
                }
            })
            .collect()
    }
}

fn own_source_orders(local: &LocalDeclarations, owner: &str) -> HashMap<String, u32> {
    local
        .source_orders
        .iter()
        .filter(|(inner, _)| local.declaring.get(*inner).map(String::as_str) == Some(owner))
        .map(|(inner, order)| (inner.clone(), *order))
        .collect()
}

/// The rows of `ordered` sharing a qualified name with another, by name, leaving out any row
/// whose declaring ancestor or descendant falls inside the group's index span so permuting
/// tied rows can never reorder a child ahead of its declaring ancestor.
fn tied_groups(
    ordered: &[(String, usize, Rc<InnerClassSpec>)],
    declaring: &HashMap<String, String>,
) -> Vec<Vec<String>> {
    let index_by_inner: HashMap<&str, usize> = ordered
        .iter()
        .enumerate()
        .map(|(index, (_, _, spec))| (spec.inner.as_str(), index))
        .collect();
    let mut ancestors = vec![Vec::new(); ordered.len()];
    let mut descendants = vec![Vec::new(); ordered.len()];
    for (child, (_, _, spec)) in ordered.iter().enumerate() {
        let mut current = declaring.get(&spec.inner).map(String::as_str);
        let mut seen = HashSet::default();
        while let Some(parent) = current.filter(|parent| seen.insert(*parent)) {
            if let Some(&parent_index) = index_by_inner.get(parent) {
                ancestors[child].push(parent_index);
                descendants[parent_index].push(child);
            }
            current = declaring.get(parent).map(String::as_str);
        }
    }
    let mut groups: Vec<(&str, Vec<usize>)> = Vec::new();
    for (index, (key, _, _)) in ordered.iter().enumerate() {
        match groups.iter_mut().find(|(group, _)| *group == key.as_str()) {
            Some((_, group)) => group.push(index),
            None => groups.push((key, vec![index])),
        }
    }
    groups
        .into_iter()
        .filter_map(|(_, indices)| {
            let (&first, &last) = (indices.first()?, indices.last()?);
            let group: Vec<String> = indices
                .into_iter()
                .filter(|&index| {
                    ancestors[index].iter().all(|&parent| parent < first)
                        && descendants[index].iter().all(|&child| child > last)
                })
                .map(|index| ordered[index].2.inner.clone())
                .collect();
            (group.len() > 1).then_some(group)
        })
        .collect()
}

/// Sort by kotlinc's qualified-name/pool order while keeping an exact declaring class before every
/// class generated from its code. The latter is a partial order: mixing it directly into a pairwise
/// comparator can be non-transitive when an unrelated row sorts between a child and its parent.
/// A stable Kahn walk makes the contract a real total order, using the ordinary sorted position as
/// the priority among rows whose declaring ancestors have already been emitted.
fn declaration_order(
    mut rows: Vec<(String, usize, Rc<InnerClassSpec>)>,
    declaring: &HashMap<String, String>,
    source_orders: &HashMap<String, u32>,
    launcher: Option<&LauncherRow>,
) -> Vec<(String, usize, Rc<InnerClassSpec>)> {
    rows.sort_by(|(key, rank, _), (other_key, other_rank, _)| {
        key.cmp(other_key).then(rank.cmp(other_rank))
    });
    // Only permute slots owned by source declarations in this writer. Other rows retain their
    // pool priority. Do this before the ancestor walk so visitation cannot violate its constraints.
    let mut groups: HashMap<String, Vec<usize>> = HashMap::default();
    for (index, (key, _, spec)) in rows.iter().enumerate() {
        if source_orders.contains_key(&spec.inner) {
            groups.entry(key.clone()).or_default().push(index);
        }
    }
    for places in groups.values().filter(|places| places.len() > 1) {
        let mut declarations = places
            .iter()
            .map(|&index| rows[index].clone())
            .collect::<Vec<_>>();
        declarations.sort_by_key(|(_, _, spec)| source_orders[&spec.inner]);
        for (&place, declaration) in places.iter().zip(declarations) {
            rows[place] = declaration;
        }
    }
    if let Some(launcher) = launcher {
        if let Some(key) = rows
            .iter()
            .find(|(_, _, spec)| spec.inner == launcher.class)
            .map(|(key, _, _)| key.clone())
        {
            let start = rows.partition_point(|(other, _, _)| *other < key);
            let end = rows.partition_point(|(other, _, _)| *other <= key);
            let mut group = rows.drain(start..end).collect::<Vec<_>>();
            place_launcher(
                &mut group,
                |(_, _, spec)| spec.inner == launcher.class,
                |(_, _, spec)| launcher.continuations.contains(&spec.inner),
            );
            rows.splice(start..start, group);
        }
    }
    let by_inner: HashMap<&str, usize> = rows
        .iter()
        .enumerate()
        .map(|(index, (_, _, spec))| (spec.inner.as_str(), index))
        .collect();
    let mut children = vec![Vec::new(); rows.len()];
    let mut blocked = vec![false; rows.len()];
    for (child, (_, _, spec)) in rows.iter().enumerate() {
        let mut current = declaring.get(&spec.inner).map(String::as_str);
        let mut seen = HashSet::default();
        while let Some(parent) = current {
            assert!(
                seen.insert(parent),
                "declaring-class ancestry must be acyclic"
            );
            if let Some(&parent) = by_inner.get(parent) {
                children[parent].push(child);
                blocked[child] = true;
                break;
            }
            current = declaring.get(parent).map(String::as_str);
        }
    }

    let mut ready: BTreeSet<usize> = blocked
        .iter()
        .enumerate()
        .filter_map(|(index, &blocked)| (!blocked).then_some(index))
        .collect();
    let mut order = Vec::with_capacity(rows.len());
    while let Some(index) = ready.pop_first() {
        order.push(index);
        for &child in &children[index] {
            blocked[child] = false;
            ready.insert(child);
        }
    }
    assert_eq!(
        order.len(),
        rows.len(),
        "declaring-class ancestry must be acyclic"
    );

    let mut rows = rows.into_iter().map(Some).collect::<Vec<_>>();
    order
        .into_iter()
        .map(|index| rows[index].take().expect("each row is ordered once"))
        .collect()
}

/// kotlinc's `fqNameWhenAvailable` of each row's class: from `paths` for a class declared in
/// executable code, otherwise its outer class's name and its own simple name, or the dotted
/// internal name of a top-level class.
fn qualified_names(rows: &[Rc<InnerClassSpec>], paths: &HashMap<String, String>) -> Vec<String> {
    fn name(
        inner: &str,
        rows: &HashMap<&str, &InnerClassSpec>,
        paths: &HashMap<String, String>,
        depth: usize,
    ) -> String {
        if let Some(path) = paths.get(inner) {
            return path.clone();
        }
        match rows.get(inner) {
            Some(InnerClassSpec {
                outer: Some(outer),
                name: Some(simple),
                ..
            }) if depth < rows.len() => {
                format!("{}.{simple}", name(outer, rows, paths, depth + 1))
            }
            _ => inner.replace('/', "."),
        }
    }
    let by_inner: HashMap<&str, &InnerClassSpec> = rows
        .iter()
        .map(|row| (row.inner.as_str(), &**row))
        .collect();
    rows.iter()
        .map(|row| name(&row.inner, &by_inner, paths, 0))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::{
        declaration_order, tied_groups, HashMap, HashSet, InnerClassSpec, Rc, TableOrders,
    };
    use crate::jvm::classfile::{
        ClassWriter, InnerClassDetails, InnerClassResolver, ACC_FINAL, ACC_PUBLIC, ACC_STATIC,
    };

    #[test]
    fn referenced_inner_classes_are_resolved_from_metadata() {
        let seen = std::sync::Arc::new(crate::worker_cells::SharedCell::new(Vec::new()));
        let seen_by_resolver = seen.clone();
        let resolver: InnerClassResolver = std::sync::Arc::new(move |internal| {
            seen_by_resolver.borrow_mut().push(internal.to_string());
            (internal == "dep/Nested").then(|| InnerClassDetails {
                outer: Some("dep/Outer".to_string()),
                name: Some("Nested".to_string()),
                access: ACC_PUBLIC | ACC_STATIC | ACC_FINAL,
            })
        });

        let mut writer = ClassWriter::new("Use", "java/lang/Object");
        writer.set_inner_class_resolver(Some(resolver));
        writer.class_ref("dep/Nested");
        let info = crate::jvm::classreader::parse_class(&writer.finish()).expect("parse class");

        assert_eq!(
            info.inner_classes,
            vec![crate::jvm::classreader::InnerClassRef {
                inner: "dep/Nested".to_string(),
                outer: Some("dep/Outer".to_string()),
                name: Some("Nested".to_string()),
                access: ACC_PUBLIC | ACC_STATIC | ACC_FINAL,
            }]
        );
        // The enclosing class is asked about too; being top level it has no row of its own.
        let asked: Vec<String> = seen
            .borrow()
            .iter()
            .filter(|name| name.starts_with("dep/"))
            .cloned()
            .collect();
        assert_eq!(asked, ["dep/Nested", "dep/Outer"]);
    }

    /// kotlinc lists every enclosing class of a referenced nested class, even one nothing else
    /// names (`A$B$C` brings `A$B`).
    #[test]
    fn a_referenced_nested_class_brings_its_enclosing_nested_classes() {
        let resolver: InnerClassResolver = std::sync::Arc::new(|internal| match internal {
            "dep/A$B" => Some(InnerClassDetails {
                outer: Some("dep/A".to_string()),
                name: Some("B".to_string()),
                access: ACC_PUBLIC | ACC_STATIC,
            }),
            "dep/A$B$C" => Some(InnerClassDetails {
                outer: Some("dep/A$B".to_string()),
                name: Some("C".to_string()),
                access: ACC_PUBLIC | ACC_STATIC | ACC_FINAL,
            }),
            _ => None,
        });
        let mut writer = ClassWriter::new("Use", "java/lang/Object");
        writer.set_inner_class_resolver(Some(resolver));
        writer.class_ref("dep/A$B$C");
        let info = crate::jvm::classreader::parse_class(&writer.finish()).expect("parse class");
        assert_eq!(
            info.inner_classes
                .iter()
                .map(|entry| (
                    entry.inner.as_str(),
                    entry.outer.as_deref(),
                    entry.name.as_deref()
                ))
                .collect::<Vec<_>>(),
            [
                ("dep/A$B", Some("dep/A"), Some("B")),
                ("dep/A$B$C", Some("dep/A$B"), Some("C")),
            ]
        );
    }

    fn row(key: &str, inner: &str) -> (String, usize, Rc<InnerClassSpec>) {
        (
            key.to_string(),
            usize::MAX,
            Rc::new(InnerClassSpec {
                inner: inner.to_string(),
                outer: None,
                name: None,
                access: 0,
            }),
        )
    }

    #[test]
    fn copied_inline_capture_holder_is_omitted_only_from_recorded_caller() {
        let holder = InnerClassSpec {
            inner: "kotlin/jvm/internal/Ref$ObjectRef".to_string(),
            outer: Some("kotlin/jvm/internal/Ref".to_string()),
            name: Some("ObjectRef".to_string()),
            access: ACC_PUBLIC | ACC_STATIC | ACC_FINAL,
        };
        let mut holders = HashSet::default();
        holders.insert(holder.inner.clone());
        let mut omitted = HashMap::default();
        omitted.insert("CallerKt".to_string(), holders);
        let omitted = Rc::new(omitted);
        let independent = Rc::new(HashMap::default());

        let mut caller = ClassWriter::new("CallerKt", "java/lang/Object");
        caller.add_inner_class(holder.clone());
        caller.set_copied_inline_capture_holders(omitted.clone(), independent.clone());
        caller.class_ref(&holder.inner);
        let caller = crate::jvm::classreader::parse_class(&caller.finish()).expect("parse caller");
        assert!(caller.inner_classes.is_empty());

        let mut specialized = ClassWriter::new("CallerKt$specialized", "java/lang/Object");
        specialized.add_inner_class(holder.clone());
        specialized.set_copied_inline_capture_holders(omitted.clone(), independent);
        specialized.class_ref(&holder.inner);
        let specialized = crate::jvm::classreader::parse_class(&specialized.finish())
            .expect("parse specialized class");
        assert_eq!(specialized.inner_classes.len(), 1);
        assert_eq!(specialized.inner_classes[0].inner, holder.inner);

        let mut holders = HashSet::default();
        holders.insert(holder.inner.clone());
        let mut independent = HashMap::default();
        independent.insert("CallerKt".to_string(), holders);
        let mut mixed = ClassWriter::new("CallerKt", "java/lang/Object");
        mixed.add_inner_class(holder.clone());
        mixed.set_copied_inline_capture_holders(omitted, Rc::new(independent));
        mixed.class_ref(&holder.inner);
        let mixed = crate::jvm::classreader::parse_class(&mixed.finish())
            .expect("parse mixed-origin caller");
        assert_eq!(mixed.inner_classes.len(), 1);
        assert_eq!(mixed.inner_classes[0].inner, holder.inner);
    }

    #[test]
    fn declaration_constraints_form_a_total_order_with_qualified_names() {
        // The old pairwise comparator formed a cycle here: Parent < Child by ancestry,
        // Child < Unrelated and Unrelated < Parent by qualified name.
        let rows = vec![row("z", "Parent"), row("a", "Child"), row("m", "Unrelated")];
        let declaring = HashMap::from_iter([("Child".to_string(), "Parent".to_string())]);

        let ordered = declaration_order(rows, &declaring, &HashMap::default(), None)
            .into_iter()
            .map(|(_, _, spec)| spec.inner.clone())
            .collect::<Vec<_>>();

        assert_eq!(ordered, ["Unrelated", "Parent", "Child"]);
    }

    #[test]
    fn source_visitation_priorities_preserve_referenced_slots_and_declaring_constraints() {
        let mut rows = vec![
            row("same", "Second"),
            row("same", "Child"),
            row("same", "First"),
        ];
        for (rank, row) in rows.iter_mut().enumerate() {
            row.1 = rank;
        }
        let declaring = HashMap::from_iter([("Child".to_string(), "First".to_string())]);
        let orders = HashMap::from_iter([("First".to_string(), 1), ("Second".to_string(), 2)]);
        let ordered = declaration_order(rows.clone(), &declaring, &orders, None)
            .into_iter()
            .map(|(_, _, spec)| spec.inner.clone())
            .collect::<Vec<_>>();
        assert_eq!(ordered, ["First", "Child", "Second"]);
        let referenced = declaration_order(rows, &HashMap::default(), &HashMap::default(), None)
            .into_iter()
            .map(|(_, _, spec)| spec.inner.clone())
            .collect::<Vec<_>>();
        assert_eq!(referenced, ["Second", "Child", "First"]);
    }

    #[test]
    fn an_unlisted_intermediate_owner_still_orders_its_listed_ancestor_first() {
        let rows = vec![row("a", "Child"), row("z", "Root")];
        let declaring = HashMap::from_iter([
            ("Child".to_string(), "Intermediate".to_string()),
            ("Intermediate".to_string(), "Root".to_string()),
        ]);

        let ordered = declaration_order(rows, &declaring, &HashMap::default(), None)
            .into_iter()
            .map(|(_, _, spec)| spec.inner.clone())
            .collect::<Vec<_>>();

        assert_eq!(ordered, ["Root", "Child"]);
    }

    fn nested(inner: &str, outer: &str, name: &str) -> InnerClassSpec {
        InnerClassSpec {
            inner: inner.to_string(),
            outer: Some(outer.to_string()),
            name: Some(name.to_string()),
            access: 0x0019,
        }
    }

    /// What one file shares between its writers, as `InnerClasses::register` hands it over.
    #[derive(Default)]
    struct FileNest {
        paths: super::DeclarationPaths,
        declaring: Rc<HashMap<String, String>>,
        orders: Rc<TableOrders>,
    }

    fn table_order(nest: &[InnerClassSpec], file: Option<&FileNest>) -> Vec<String> {
        let mut writer = ClassWriter::new("app/Outer", "java/lang/Object");
        writer.add_inner_classes(&nest.iter().cloned().map(Rc::new).collect::<Vec<_>>());
        if let Some(file) = file {
            writer.set_declaration_paths(file.paths.clone());
            writer.set_declaring_classes(file.declaring.clone());
            writer.set_table_orders(file.orders.clone());
        }
        writer.resolve_inner_classes();
        // A writer orders its table again when it is written.
        writer.resolve_inner_classes();
        writer
            .inner_class_candidates
            .iter()
            .map(|spec| spec.inner.clone())
            .collect()
    }

    #[test]
    fn writers_of_one_file_share_the_table_order_they_compute() {
        let nest = [
            nested("app/Outer$Zeta", "app/Outer", "Zeta"),
            nested("app/Outer$Alpha", "app/Outer", "Alpha"),
            nested("app/Outer$Alpha$Inner", "app/Outer$Alpha", "Inner"),
        ];
        let alone = table_order(&nest, None);
        assert_eq!(
            alone,
            ["app/Outer$Alpha", "app/Outer$Alpha$Inner", "app/Outer$Zeta"]
        );
        let file = FileNest::default();
        assert_eq!(table_order(&nest, Some(&file)), alone);
        assert_eq!(file.orders.known.borrow().len(), 2);
        // The next writer of the file reuses both orders and keeps no new one.
        assert_eq!(table_order(&nest, Some(&file)), alone);
        assert_eq!(file.orders.known.borrow().len(), 2);
        // A writer of another file, with paths of its own, does not take this file's order.
        let other = FileNest {
            orders: file.orders.clone(),
            ..FileNest::default()
        };
        assert_eq!(table_order(&nest, Some(&other)), alone);
        assert_eq!(file.orders.known.borrow().len(), 4);
    }

    #[test]
    fn a_table_whose_qualified_names_tie_is_not_shared() {
        // `app/B$C` nested in `app/B` and a top-level `app/B.C` row both read `app.B.C`.
        let nest = [
            nested("app/B$C", "app/B", "C"),
            InnerClassSpec {
                inner: "app/B.C".to_string(),
                outer: None,
                name: None,
                access: 0x0019,
            },
        ];
        let file = FileNest::default();
        assert_eq!(table_order(&nest, Some(&file)), table_order(&nest, None));
        assert!(file.orders.known.borrow().is_empty());
    }

    #[test]
    fn reference_only_declared_rows_keep_order_without_unreferenced_retention() {
        let mut writer = ClassWriter::new("app/FacadeKt", "java/lang/Object");
        let cont = Rc::new(InnerClassSpec {
            inner: "app/FacadeKt$elided$1".to_string(),
            outer: None,
            name: None,
            access: 0x0018,
        });
        let box_carrier = Rc::new(InnerClassSpec {
            inner: "app/FacadeKt$box$1$1".to_string(),
            outer: None,
            name: None,
            access: 0x1018,
        });
        let nested_cont = Rc::new(InnerClassSpec {
            inner: "app/FacadeKt$box$1$1$invoke$1".to_string(),
            outer: None,
            name: None,
            access: 0x0018,
        });
        writer.add_inner_classes(&[nested_cont.clone(), cont.clone(), box_carrier.clone()]);
        writer.set_declaration_paths(Rc::new(HashMap::from_iter([
            (
                "app/FacadeKt$elided$1".to_string(),
                "app.FacadeKt.elided.<no name provided>".to_string(),
            ),
            (
                "app/FacadeKt$box$1$1".to_string(),
                "app.FacadeKt.box.<anonymous>".to_string(),
            ),
            (
                "app/FacadeKt$box$1$1$invoke$1".to_string(),
                "app.FacadeKt.box.<anonymous>.invoke.<no name provided>".to_string(),
            ),
        ])));
        writer.set_declaring_classes(Rc::new(HashMap::from_iter([
            (
                "app/FacadeKt$elided$1".to_string(),
                "app/FacadeKt".to_string(),
            ),
            (
                "app/FacadeKt$box$1$1".to_string(),
                "app/FacadeKt".to_string(),
            ),
            (
                "app/FacadeKt$box$1$1$invoke$1".to_string(),
                "app/FacadeKt$box$1$1".to_string(),
            ),
        ])));
        writer.set_reference_only_declared(Rc::new(HashSet::from_iter([
            "app/FacadeKt$elided$1".to_string(),
            "app/FacadeKt$box$1$1$invoke$1".to_string(),
        ])));
        writer.resolve_inner_classes();

        // Unreferenced `elided$1` is not retained on the declaring facade.
        assert!(!writer.retains_inner_class(&cont));
        // Once `nested_cont` is referenced in bytecode/pool, `retained_inner_rows` keeps both
        // its declaring owner `box$1$1` and `nested_cont` in declaring-ancestor-first order.
        writer.cp.class("app/FacadeKt$box$1$1$invoke$1");
        let retained: Vec<String> = writer
            .retained_inner_rows()
            .into_iter()
            .map(|spec| spec.inner.clone())
            .collect();
        assert_eq!(
            retained,
            ["app/FacadeKt$box$1$1", "app/FacadeKt$box$1$1$invoke$1"]
        );
    }

    #[test]
    fn tied_groups_keep_rows_whose_descendants_follow_the_group_span() {
        let rows = vec![
            row("app.Facade.runAll.<anonymous>", "app/Facade$runAll$1"),
            row("app.Facade.runAll.<anonymous>", "app/Facade$runAll$2"),
            row(
                "app.Facade.runAll.<anonymous>.getResult.<anonymous>",
                "app/Facade$runAll$2$getResult$1",
            ),
        ];
        let declaring = HashMap::from_iter([(
            "app/Facade$runAll$2$getResult$1".to_string(),
            "app/Facade$runAll$2".to_string(),
        )]);
        assert_eq!(
            tied_groups(&rows, &declaring),
            vec![vec![
                "app/Facade$runAll$1".to_string(),
                "app/Facade$runAll$2".to_string(),
            ]]
        );

        let same_key_rows = vec![
            row("app.Facade.runAll.<anonymous>", "app/Facade$runAll$2"),
            row("app.Facade.runAll.<anonymous>", "app/Facade$runAll$1"),
            row("app.Facade.runAll.<anonymous>", "app/Facade$runAll$2$child"),
        ];
        let same_key_declaring = HashMap::from_iter([(
            "app/Facade$runAll$2$child".to_string(),
            "app/Facade$runAll$2".to_string(),
        )]);
        assert!(tied_groups(&same_key_rows, &same_key_declaring).is_empty());
    }

    #[test]
    fn unmapped_marker_interfaces_and_signature_suffixes_omit_inner_class_rows_unless_mapped() {
        let resolver: InnerClassResolver = std::sync::Arc::new(|internal| match internal {
            "java/util/Map$Entry" => Some(InnerClassDetails {
                outer: Some("java/util/Map".to_string()),
                name: Some("Entry".to_string()),
                access: 0x0609,
            }),
            "kotlin/jvm/internal/markers/KMutableMap$Entry" => Some(InnerClassDetails {
                outer: Some("kotlin/jvm/internal/markers/KMutableMap".to_string()),
                name: Some("Entry".to_string()),
                access: 0x0609,
            }),
            _ => None,
        });
        let declared =
            "<K:Ljava/lang/Object;V:Ljava/lang/Object;>Ljava/lang/Object;Ljava/util/Map$Entry<TK;TV;>;";
        let full = format!("{declared}Lkotlin/jvm/internal/markers/KMutableMap$Entry;");

        let mut implicit =
            ClassWriter::new_generic("app/ImplicitEntry", Some(&full), "java/lang/Object");
        implicit.set_inner_class_resolver(Some(resolver.clone()));
        implicit.set_signature_with_mapped_prefix(&full, declared.len());
        implicit.add_interface("java/util/Map$Entry");
        implicit.add_unmapped_interface("kotlin/jvm/internal/markers/KMutableMap$Entry");
        let implicit_info =
            crate::jvm::classreader::parse_class(&implicit.finish()).expect("parse implicit class");
        let implicit_inners: Vec<&str> = implicit_info
            .inner_classes
            .iter()
            .map(|row| row.inner.as_str())
            .collect();
        assert_eq!(implicit_inners, ["java/util/Map$Entry"]);

        let mut explicit =
            ClassWriter::new_generic("app/ExplicitEntry", Some(&full), "java/lang/Object");
        explicit.set_inner_class_resolver(Some(resolver));
        explicit.set_signature_with_mapped_prefix(&full, declared.len());
        explicit.add_interface("java/util/Map$Entry");
        explicit.add_unmapped_interface("kotlin/jvm/internal/markers/KMutableMap$Entry");
        explicit.add_abstract_method(
            ACC_PUBLIC | 0x0400,
            "marker",
            "()Lkotlin/jvm/internal/markers/KMutableMap$Entry;",
        );
        let explicit_info =
            crate::jvm::classreader::parse_class(&explicit.finish()).expect("parse explicit class");
        let explicit_inners: Vec<&str> = explicit_info
            .inner_classes
            .iter()
            .map(|row| row.inner.as_str())
            .collect();
        assert!(explicit_inners.contains(&"java/util/Map$Entry"));
        assert!(explicit_inners.contains(&"kotlin/jvm/internal/markers/KMutableMap$Entry"));
    }
}
