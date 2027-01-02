//! The exceptional edge into a catch: which lexical bindings a try body writes.
//!
//! A catch can begin after any point of its try body, so it keeps the try's entry facts minus the
//! narrowings of every binding the body writes. Writes are recorded by resolved binding identity
//! while the body is checked, never by spelling: a same-named inner declaration is another value.

use crate::fx_hash::{HashMap, HashSet};

use crate::ast::ExprId;
use crate::diag::Span;
use crate::types::Ty;

use super::lexical_bindings::BindingIdentity;
use super::scope::{Ns, PathRoot};
use super::{Checker, CheckerScope, Local, ReceiverFnValueOrigin, ScopeBinding};

pub(super) struct LocalAssignmentFlow<'a> {
    pub(super) name: &'a str,
    pub(super) storage_ty: Ty,
    pub(super) value: ExprId,
    pub(super) value_ty: Ty,
    pub(super) target_span: Span,
    pub(super) compound: bool,
    pub(super) scoped: Option<Local>,
}

/// Exact outer bindings written by one checked control-flow region. Every write invalidates
/// ordinary path/local flow at an exceptional successor. Saved Boolean implications distinguish
/// direct/replacement writes from in-place compound calls.
#[derive(Default)]
pub(super) struct TryBodyWrites {
    all: HashMap<BindingIdentity, WrittenReads>,
    implication_replacements: HashSet<BindingIdentity>,
}

impl TryBodyWrites {
    /// Whether the region wrote the binding with this identity.
    pub(super) fn writes(&self, identity: u32) -> bool {
        self.all.contains_key(&BindingIdentity::new(identity))
    }
}

/// The read types the writes of one binding leave behind. A write that leaves no narrower read
/// type than the declaration makes the binding unknown at every successor of the region.
#[derive(Default)]
struct WrittenReads {
    types: Vec<Ty>,
    declared: bool,
}

impl WrittenReads {
    fn record(&mut self, narrowed: Option<Ty>) {
        match narrowed {
            Some(ty) if !self.types.contains(&ty) => self.types.push(ty),
            Some(_) => {}
            None => self.declared = true,
        }
    }
}

impl TryBodyWrites {
    pub(super) fn extend(&mut self, other: Self) {
        for (identity, reads) in other.all {
            let merged = self.all.entry(identity).or_default();
            for ty in reads.types {
                merged.record(Some(ty));
            }
            merged.declared |= reads.declared;
        }
        self.implication_replacements
            .extend(other.implication_replacements);
    }
}

impl Checker<'_> {
    /// The exact read type a completed assignment leaves behind, when Kotlin flow permits that
    /// narrowing: a capturing closure that writes the binding must store only values of that type.
    /// A missing result means the binding must be read through its declared storage type instead.
    pub(super) fn assignment_narrowing(
        &self,
        name: &str,
        storage: Ty,
        actual: Ty,
        site: Span,
    ) -> Option<Ty> {
        let flow = if actual == Ty::Null {
            Ty::nullable(Ty::Nothing)
        } else if actual.is_platform_nullable() && !storage.admits_null() {
            // The write already held the value to the variable's non-null type.
            actual.non_null()
        } else {
            actual
        };
        (flow != storage
            && !matches!(actual, Ty::Error | Ty::Nothing)
            && self.closure_writes_conform(name, site, flow)
            && self.receiver_is_assignable(flow, storage))
        .then_some(flow)
    }

    /// Record the flow-narrowed read type a write leaves on the innermost `name` binding, and note
    /// that binding as written by every try body being checked. The write replaces the value, so
    /// every path fact rooted at the old one goes.
    pub(super) fn set_local_narrow(
        &mut self,
        scope: &CheckerScope<'_>,
        name: &str,
        narrowed: Option<Ty>,
    ) {
        self.set_local_narrow_with_implications(scope, name, narrowed, true);
    }

    /// Commit a compound replacement's ordinary read type while retaining Kotlin's saved Boolean
    /// implication on normal flow. An exception from the selected `op` call can enter a catch
    /// without completing the write, so that exceptional edge still drops the implication.
    pub(super) fn set_local_narrow_preserving_implications(
        &mut self,
        scope: &CheckerScope<'_>,
        name: &str,
        narrowed: Option<Ty>,
    ) {
        self.set_local_narrow_with_implications(scope, name, narrowed, false);
    }

    fn set_local_narrow_with_implications(
        &mut self,
        scope: &CheckerScope<'_>,
        name: &str,
        narrowed: Option<Ty>,
        forget_on_normal_flow: bool,
    ) {
        // A statement after `throw` or `return` is still type-checked, then erased. Recording its
        // write would publish a value that does not run into a later `finally`.
        if self.unreachable_statement_depth != 0 {
            return;
        }
        if let Some(local) = self.lookup(scope, name) {
            scope.forget_paths_rooted_at(&PathRoot::Value(local.flow_identity));
            if forget_on_normal_flow {
                self.forget_implied_facts(scope, local.flow_identity);
            }
            if let Some(identity) = local.lexical_capture_identity {
                for written in &mut self.try_body_writes {
                    let identity = BindingIdentity::new(identity);
                    written.all.entry(identity).or_default().record(narrowed);
                    written.implication_replacements.insert(identity);
                }
            }
        }
        self.record_local_read_fact(scope, name, narrowed);
    }

    /// Record the read type a write or a join leaves on `name`, or drop it. Dropping a fact makes
    /// reads fall back to the nearest lexical binding, and a smart-cast proof shadow still carries
    /// the narrowed type there: the proof says nothing about a value the edge replaced or about
    /// edges that disagree. The declared type is then recorded as the flow fact, so the proof
    /// stays untouched for sibling edges and ends with the frame that lost it.
    pub(super) fn record_local_read_fact(
        &self,
        scope: &CheckerScope<'_>,
        name: &str,
        fact: Option<Ty>,
    ) {
        scope.narrow_local(name, fact);
        if fact.is_some() {
            return;
        }
        if let Some(local) = self.lookup(scope, name) {
            if local.is_var && local.ty != local.declared_ty {
                scope.record_local_flow_fact(name, local.declared_ty);
            }
        }
    }

    /// Check a try body and return the bindings it writes, including writes in nested trys.
    pub(super) fn try_body_written_bindings(
        &mut self,
        check_body: impl FnOnce(&mut Self) -> Ty,
    ) -> (Ty, TryBodyWrites) {
        self.try_body_writes.push(TryBodyWrites::default());
        let ty = check_body(self);
        let written = self
            .try_body_writes
            .pop()
            .expect("the try body's write set is still open");
        (ty, written)
    }

    /// Drop the narrowings of the written bindings still visible at a catch.
    pub(super) fn clear_narrowings_a_try_body_writes(
        &mut self,
        scope: &CheckerScope<'_>,
        written: &TryBodyWrites,
    ) {
        for (&identity, reads) in &written.all {
            if let Some((name, local)) = self.visible_local_binding(scope, identity) {
                // The region can be left after any of its writes or before all of them, so the
                // binding reads as the join of the entry read and every written read. kotlinc
                // keeps a type every such point proves: `s = "a"; try { s = "b" } catch ...`
                // leaves `s` a `String` in the catch.
                let entry = self.local_narrowing(scope, &name).unwrap_or(local.ty);
                scope.forget_paths_rooted_at(&PathRoot::Value(local.flow_identity));
                if written.implication_replacements.contains(&identity) {
                    self.forget_implied_facts(scope, local.flow_identity);
                }
                let joined = self.proved_by_every_write(local.declared_ty, entry, reads);
                self.record_local_read_fact(scope, &name, joined);
            }
        }
    }

    /// The read type a variable has after a loop that wrote it: what the entry and every checked
    /// write of the loop prove together. A binding the loop wrote without a recorded write proves
    /// nothing.
    pub(super) fn loop_exit_read(
        &self,
        declared: Ty,
        entry: Ty,
        writes: &TryBodyWrites,
        identity: u32,
    ) -> Option<Ty> {
        let reads = writes.all.get(&BindingIdentity::new(identity))?;
        self.proved_by_every_write(declared, entry, reads)
    }

    /// The narrower-than-declared read type the entry and every write of a region prove together.
    fn proved_by_every_write(&self, declared: Ty, entry: Ty, reads: &WrittenReads) -> Option<Ty> {
        if reads.declared {
            return None;
        }
        let reads = reads
            .types
            .iter()
            .copied()
            .chain(Some(entry))
            .collect::<Vec<_>>();
        let no_facets = vec![&[][..]; reads.len()];
        let (joined, _) = self.joined_edge_reads(&reads, &no_facets);
        let joined = joined?;
        (joined != declared
            && joined != Ty::Error
            && !joined.mentions_pending()
            && self.receiver_is_assignable(joined, declared))
        .then_some(joined)
    }

    /// Record the smart-cast flow fact and any closure proof updates from writing a `var` local.
    pub(super) fn record_local_assignment_flow(
        &mut self,
        scope: &CheckerScope<'_>,
        write: LocalAssignmentFlow<'_>,
    ) {
        if self.unreachable_statement_depth != 0 {
            return;
        }
        if let Some(local) = write
            .scoped
            .filter(|binding| matches!(binding.origin, ReceiverFnValueOrigin::Local))
        {
            self.update_enhanced_local(&local);
            self.record_flexible_local_assignment(&local);
        }
        let flow_ty = self.conditional_assignment_flow_type(write.value, write.value_ty);
        let narrowing =
            self.assignment_narrowing(write.name, write.storage_ty, flow_ty, write.target_span);
        if write.compound {
            self.set_local_narrow_preserving_implications(scope, write.name, narrowing);
        } else {
            self.set_local_narrow(scope, write.name, narrowing);
        }
        // A write under a live smart-cast shadow ends that proof only for the edge it runs on: a
        // branch's write must not reach its sibling edge, so the proof binding stays as it was and
        // the write's own read fact, recorded above, hides it from reads below the write. A closure
        // body is no edge of the enclosing flow. Once it exists it may write at any later point, so
        // its write moves the PROOF binding itself.
        if let Some(cur) = write.scoped {
            let declared = cur.write_ty.unwrap_or(cur.ty);
            if matches!(cur.origin, ReceiverFnValueOrigin::Local)
                && cur.is_var
                && cur.ty != declared
                && scope.binding_crosses_function_rung(write.name, Ns::Value)
            {
                // This assignment may be sequential for reads in its own lambda, but the closure
                // still invalidates a proof owned by the enclosing scope once that closure exists,
                // unless the value it stores is already of the proven type.
                if self.closure_assignment_breaks_proof(
                    write.name,
                    write.target_span,
                    flow_ty,
                    cur.ty,
                ) {
                    scope.decline_cast_at_binding(write.name, cur.ty);
                }
                let flow = narrowing.unwrap_or(declared);
                let context = crate::assignable::TyCtx::new();
                // The join of the old proof and the new fact: the wider of the two when
                // comparable, the declared type otherwise (kotlinc's LUB — `if (t != null) { run {
                // t = null } }` rejoins to `String?`).
                let joined = if crate::assignable::is_subtype(&context, self, flow, cur.ty) {
                    cur.ty
                } else if crate::assignable::is_subtype(&context, self, cur.ty, flow) {
                    flow
                } else {
                    declared
                };
                scope.rebind_nearest(write.name, Ns::Value, |_, depth| {
                    ScopeBinding::Value(Local {
                        ty: if depth == 0 { flow } else { joined },
                        ..cur
                    })
                });
            }
        }
    }

    /// The final read fact left by each binding a finalizer writes. Capture this before restoring
    /// the normal try continuation: when the conservative finalizer entry and exit happen to have
    /// the same map delta, the finalizer's assignment must still dominate that continuation.
    pub(super) fn written_local_flow(
        &self,
        scope: &CheckerScope<'_>,
        written: &TryBodyWrites,
    ) -> Vec<(String, Option<Ty>)> {
        written
            .all
            .keys()
            .filter_map(|&identity| {
                let (name, _) = self.visible_local_binding(scope, identity)?;
                Some((name.clone(), scope.local_narrowing(&name)))
            })
            .collect()
    }
}
