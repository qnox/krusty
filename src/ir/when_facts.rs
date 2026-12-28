//! What common lowering records about a `when` (and every `if` it lowers to one), by common-IR
//! identity, for a backend to emit it without re-deciding.

use super::expression_copy::InheritedFacts;
use super::{ExprId, IrExpr};
use crate::fx_hash::{HashMap, HashSet};
use crate::types::Ty;

#[derive(Clone, Debug, Default)]
pub struct IrWhenFacts {
    /// Checked result types, as fir2ir types them (`Unit` when not exhaustive down an `else if`
    /// chain). Backends use this to preserve value flow and emit the mandatory no-match failure path
    /// without re-running exhaustiveness analysis.
    pub exhaustive: HashMap<ExprId, Ty>,
    /// The `when` expressions the source wrote (fir2ir's `IrStatementOrigin.WHEN`), with the line of
    /// their `when` keyword. An `if`, and a `when` lowering builds, is not one. kotlinc's JVM codegen
    /// marks that line and a `nop` before the branches of such a `when` unless it becomes a switch.
    pub source_lines: HashMap<ExprId, u32>,
    /// Source `when` expressions whose enclosing block holds a generated subject temporary.
    pub temporary_subjects: HashSet<ExprId>,
    /// The `when` each elvis (`a ?: b`) lowers to, as fir2ir builds it, with the elvis's source line
    /// (`0` when it has none): the first branch tests the left value's temporary against `null` and
    /// yields the right side, the `else` yields the left value. A backend whose platform compiler
    /// rebuilds an elvis's branches at the elvis's own position uses this provenance rather than
    /// recognizing the shape.
    pub elvises: HashMap<ExprId, u32>,
    /// The elvis `when`s that are a later link of a chain `a ?: b ?: c`. kotlinc folds a chain into
    /// one block (`JvmSafeCallChainFoldingLowering`), so a later link opens no elvis block of its
    /// own and its code takes the position the chain starts at.
    pub elvis_chain_links: HashSet<ExprId>,
    /// The later chain links that are a safe call whose selector is never null: the elvis folds
    /// into the safe call's guard, which then is the chain's link. Each maps to the line the chain
    /// starts on, where its last link marks the fold's condition.
    pub inlined_chain_links: HashMap<ExprId, u32>,
    /// The guard and cast of an `as?` form one operation. The flag is whether the written target
    /// was nullable before the guard removed its outer nullability.
    pub safe_casts: HashMap<ExprId, bool>,
    /// `Unit`-materialization blocks (`Block { [effect], UnitInstance }`) built by common
    /// lowering around an exhaustive `Unit` `when` (or its subject-binding block). When a backend
    /// lowers that `when` as a value-producing switch, each arm materializes `Unit.INSTANCE`
    /// directly and the wrapper emits no trailing singleton.
    pub unit_value_wrappers: HashSet<ExprId>,
}

impl InheritedFacts for IrWhenFacts {
    fn inherit(&mut self, source: ExprId, target: ExprId) {
        let Self {
            exhaustive,
            source_lines,
            temporary_subjects,
            elvises,
            elvis_chain_links,
            inlined_chain_links,
            safe_casts,
            unit_value_wrappers,
        } = self;
        exhaustive.inherit(source, target);
        source_lines.inherit(source, target);
        temporary_subjects.inherit(source, target);
        elvises.inherit(source, target);
        elvis_chain_links.inherit(source, target);
        inlined_chain_links.inherit(source, target);
        safe_casts.inherit(source, target);
        unit_value_wrappers.inherit(source, target);
    }

    fn truncate_from(&mut self, first: ExprId) {
        self.exhaustive.truncate_from(first);
        self.source_lines.truncate_from(first);
        self.temporary_subjects.truncate_from(first);
        self.elvises.truncate_from(first);
        self.elvis_chain_links.truncate_from(first);
        self.inlined_chain_links.truncate_from(first);
        self.safe_casts.truncate_from(first);
        self.unit_value_wrappers.truncate_from(first);
    }
}

impl super::IrFile {
    /// A `when` built after checking that yields `result`, `Unit` for a statement. Its producer
    /// names the result, as the checker does for a source `when`, so no backend joins its
    /// branches. A `when` with an `else` records it; one without is a `Unit` statement.
    pub fn add_when(&mut self, branches: Vec<(Option<ExprId>, ExprId)>, result: Ty) -> ExprId {
        let has_else = branches.iter().any(|(condition, _)| condition.is_none());
        debug_assert!(
            has_else || result == Ty::Unit,
            "a `when` without an `else` is a `Unit` statement, not a {result:?}"
        );
        let when = self.add_expr(IrExpr::When {
            branches,
            origin: crate::ir::IrWhenOrigin::Synthesized,
        });
        if has_else {
            self.whens.exhaustive.insert(when, result);
        }
        when
    }

    /// The type a value `when` yields: the result common lowering recorded for it (as fir2ir types
    /// it), or the checked type of the node when its producer recorded one there. A backend reads
    /// it and chooses only the carrier; it never joins the branches' values.
    pub fn when_result_type(&self, when: ExprId) -> Option<Ty> {
        self.whens
            .exhaustive
            .get(&when)
            .copied()
            .or_else(|| self.physical_type(when))
            .or_else(|| self.logical_type(when))
    }

    /// The first `when` with an `else` whose result type no producer recorded, if any.
    pub fn unrecorded_when_result(&self) -> Option<ExprId> {
        self.exprs.iter().enumerate().find_map(|(id, expression)| {
            let id = ExprId::try_from(id).expect("too many expressions");
            let IrExpr::When { branches, .. } = expression else {
                return None;
            };
            (branches.iter().any(|(condition, _)| condition.is_none())
                && self.when_result_type(id).is_none())
            .then_some(id)
        })
    }
}
