//! Lists that live in the frame of the function that builds them.
//!
//! A new, empty `ArrayList` bound to a local that is only filled and walked here is never seen
//! once the function returns. Its header and the array of its first four elements are built in the
//! frame (`kt_mutable_list_new_in_frame`); a list that outgrows them moves its elements to the
//! heap the way any list does. The collector reads the frame word by word, so what the slots hold
//! stays alive and a pointer into the frame resolves to no heap object.
//!
//! A use keeps the list in the frame when it is one of the runtime's list members that neither
//! stores nor returns the list it is called on, or a walk whose iterator is itself in the frame.
//! The runtime's member table is the one place that says what those members do; the names below
//! are the Kotlin members `list_symbol` and `collection_symbol` answer with a function of that
//! kind. Anything else, a call of another kind included, keeps the list on the heap.

use super::*;
use krusty::ir::IrTypeOp;

/// Members of `List` and `MutableList` the runtime answers with a function that reads or writes
/// the elements and holds on to nothing: the receiver is neither stored nor handed back.
const KEEP_RECEIVER: &[&str] = &["add", "size", "getSize", "isEmpty", "get", "contains"];

/// How many nodes up the chain of copies and casts a use is followed before it counts as escaping.
const DEPTH: u32 = 64;

impl BodyLowering<'_, '_, '_> {
    /// The constructions of an empty `ArrayList` in `body` that may be built in this frame.
    /// Called after `frame_iterators` is known, since a walk keeps the list only through an
    /// iterator that stays in the frame too.
    pub(in super::super) fn frame_list_constructions(
        &self,
        body: ExprId,
        locals: &LocalUses,
    ) -> HashSet<ExprId> {
        let ir = self.file.ir;
        if std::env::var_os("KRUSTY_DBG_LISTS").is_some() {
            for (&slot, inits) in &locals.declarations {
                if let [Some(init)] = inits[..] {
                    if let IrExpr::New { internal, args, .. } = ir.expr(init) {
                        if internal.matches("kotlin/collections/ArrayList") { eprintln!("DBG arraylist fn {:?} slot {slot} args {} assigned {} uses {}", match self.scope { krusty::ir::IrEnclosure::Function(f) => ir.functions[f as usize].name.clone(), _ => String::new() }, args.len(), locals.assigned.contains(&slot), locals.uses.get(&slot).map_or(0, |u| u.len())); }
                    }
                }
            }
        }
        let candidates: Vec<(u32, ExprId)> = locals
            .declarations
            .iter()
            .filter_map(|(&slot, inits)| {
                let [Some(init)] = inits[..] else {
                    return None;
                };
                (!locals.assigned.contains(&slot) && self.is_empty_array_list(init))
                    .then_some((slot, init))
            })
            .collect();
        if candidates.is_empty() {
            return HashSet::default();
        }
        let mut parents: HashMap<ExprId, Vec<ExprId>> = HashMap::default();
        let mut pending = vec![body];
        let mut seen = HashSet::default();
        while let Some(parent) = pending.pop() {
            if !seen.insert(parent) {
                continue;
            }
            krusty::ir::for_each_child(&ir.exprs, parent, &mut |child| {
                parents.entry(child).or_default().push(parent);
                pending.push(child);
            });
        }
        candidates
            .into_iter()
            .inspect(|&(slot, init)| if std::env::var_os("KRUSTY_DBG_LISTS").is_some() { eprintln!("DBG candidate slot {slot} init {init} uses {} stays {}", locals.uses.get(&slot).map_or(0, |u| u.len()), self.list_stays_in_frame(locals, &parents, slot, 0)); })
            .filter(|&(slot, _)| self.list_stays_in_frame(locals, &parents, slot, 0))
            .map(|(_, init)| init)
            .collect()
    }

    fn is_empty_array_list(&self, construction: ExprId) -> bool {
        matches!(
            self.file.ir.expr(construction),
            IrExpr::New { internal, args, .. }
                if args.is_empty() && internal.matches("kotlin/collections/ArrayList")
        )
    }

    /// Whether every read of `slot` is a use that keeps the list in this frame.
    fn list_stays_in_frame(
        &self,
        locals: &LocalUses,
        parents: &HashMap<ExprId, Vec<ExprId>>,
        slot: u32,
        depth: u32,
    ) -> bool {
        depth < DEPTH
            && locals.uses.get(&slot).is_none_or(|uses| {
                uses.iter()
                    .all(|&(read, reader)| self.use_keeps_list(locals, parents, read, reader, depth))
            })
    }

    fn use_keeps_list(
        &self,
        locals: &LocalUses,
        parents: &HashMap<ExprId, Vec<ExprId>>,
        held: ExprId,
        reader: ExprId,
        depth: u32,
    ) -> bool {
        let result = self.use_keeps_list_inner(locals, parents, held, reader, depth);
        if std::env::var_os("KRUSTY_DBG_LISTS").is_some() {
            eprintln!("DBG use d{depth} {result} {}", format!("{:?}", self.file.ir.expr(reader)).chars().take(60).collect::<String>());
        }
        result
    }

    /// Whether `reader`, which holds the list `held`, lets it leave the frame.
    fn use_keeps_list_inner(
        &self,
        locals: &LocalUses,
        parents: &HashMap<ExprId, Vec<ExprId>>,
        held: ExprId,
        reader: ExprId,
        depth: u32,
    ) -> bool {
        let ir = self.file.ir;
        let holders_of = |node: ExprId| {
            parents.get(&node).is_some_and(|holders| {
                holders
                    .iter()
                    .all(|&holder| self.use_keeps_list(locals, parents, node, holder, depth + 1))
            })
        };
        if depth >= DEPTH {
            return false;
        }
        match ir.expr(reader) {
            // A test of the type holds nothing; a cast or coercion answers the same list.
            IrExpr::TypeOp {
                op: IrTypeOp::InstanceOf | IrTypeOp::NotInstanceOf,
                arg,
                ..
            } => *arg == held,
            IrExpr::TypeOp { arg, .. } if *arg == held => holders_of(reader),
            // A value handed up out of a block is held by the block's own parents.
            IrExpr::Block { stmts, value, .. } => {
                if *value == Some(held) {
                    holders_of(reader)
                } else {
                    stmts.contains(&held)
                }
            }
            // A local that only copies the list is the list.
            IrExpr::Variable {
                index,
                init: Some(init),
                ..
            } if *init == held => {
                !locals.assigned.contains(index)
                    && locals.declarations.get(index).is_some_and(|d| d.len() == 1)
                    && self.list_stays_in_frame(locals, parents, *index, depth + 1)
            }
            IrExpr::Call {
                callee,
                dispatch_receiver: Some(receiver),
                args,
            } if *receiver == held && !args.contains(&held) => {
                let krusty::ir::Callee::External { target, .. } = &**callee else {
                    if std::env::var_os("KRUSTY_DBG_LISTS").is_some() { eprintln!("DBG reject non-external call"); }
                    return false;
                };
                let Some(member) = self.file.callables.callable(*target) else {
                    return false;
                };
                if !member.is_member_function() {
                    if std::env::var_os("KRUSTY_DBG_LISTS").is_some() { eprintln!("DBG reject non-member {}", member.name); }
                    return false;
                }
                let name = member.reflection_name.as_deref().unwrap_or(&member.name);
                if std::env::var_os("KRUSTY_DBG_LISTS").is_some() { eprintln!("DBG call {name} iter {}", self.frame_iterators.contains(&reader)); }
                // A walk keeps the list only as far as its iterator does: the call must be one the
                // lowering builds in the frame.
                KEEP_RECEIVER.contains(&name)
                    || (name == "iterator" && self.frame_iterators.contains(&reader))
            }
            other => {
                if let (true, IrExpr::Call { callee, .. }) = (std::env::var_os("KRUSTY_DBG_LISTS").is_some(), other) {
                    if let krusty::ir::Callee::External { target, .. } = &**callee {
                        if let Some(m) = self.file.callables.callable(*target) { eprintln!("DBG rejectcall {} {:?}", m.name, m.kind); }
                    }
                }
                if std::env::var_os("KRUSTY_DBG_LISTS").is_some() {
                    eprintln!("DBG reject {}", format!("{other:?}").chars().take(150).collect::<String>());
                }
                false
            }
        }
    }
}
