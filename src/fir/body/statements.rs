//! Checked statement nodes and compiler-generated operand-temporary provenance.

use super::*;

/// Checked statement shapes. Assignments and convention operations are already represented as
/// selected expression nodes, so this enum contains no source-name-based write variant.
#[derive(Clone, Debug, PartialEq)]
pub enum FirStatementKind {
    Local {
        target: LocalValueId,
        ty: ResolvedTy,
        mutable: bool,
        lateinit: bool,
        /// The source omitted an initializer (`var value: T`), so the initializer expression is
        /// the parser's semantic zero placeholder rather than a written expression.
        deferred: bool,
        initializer: Option<FirExprId>,
        conversion: Option<FirConversion>,
    },
    /// One initializer evaluation followed by the checker-selected component calls. A positional
    /// underscore has neither a target nor a component expression. A name-based underscore still
    /// carries the property read it must evaluate before discarding the value.
    Destructure {
        initializer: FirExprId,
        entries: Box<[FirDestructureEntry]>,
    },
    /// The checker-selected superclass/peer action of a primary or secondary constructor. The
    /// target, argument mapping, omitted defaults, and vararg packing are final; lowering only
    /// chooses their representation.
    ConstructorDelegation(FirConstructorCall),
    /// Evaluate one already-resolved interface-delegate value in a named classifier's primary
    /// constructor and store it into that delegation's generated field. The classifier and ordinal
    /// are stable identities; lowering only materializes storage and assignment.
    InterfaceDelegationInitializer {
        classifier: DeclarationId,
        delegation: u32,
        value: FirExprId,
        /// The type of the field that stores the delegate.
        storage: ResolvedTy,
    },
    Expression(FirExprId),
    Loop {
        target: ControlTargetId,
        header: FirLoopHeader,
        body: FirExprId,
    },
    /// A checked local type alias has no runtime realization. All uses after this declaration already
    /// carry their expanded semantic [`ResolvedTy`], so retaining the alias spelling or its syntax
    /// would only reintroduce source lookup into later phases.
    LocalTypeAlias,
    LocalDeclaration {
        declaration: DeclarationId,
        captures: Box<[FirLocalClassCapture]>,
        /// The capture fields in kotlinc's first-use order, which the JVM backend lays the
        /// fields and constructor prefix out in. Every other phase keeps field order.
        capture_order: Box<[u32]>,
    },
    LocalFunction {
        declaration: BodyLocalCallableDeclarationId,
        callable: LocalCallableId,
        suspend: bool,
        operator: bool,
        /// The source declared this local function `tailrec`. Carried like `suspend` because it is
        /// a fact about the DECLARATION that lowering needs and cannot recover from the body: a
        /// self-call in a tail position looks the same whether or not the author asked for the
        /// loop, and only this says the constant-stack promise was made.
        tailrec: bool,
        body: Box<FirBody>,
    },
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum FirDestructureEntry {
    Ignored {
        origin: OriginId,
        /// The property read a name-based `_ = prop` must evaluate. `None` for a positional `_`,
        /// which performs no `componentN` call.
        component: Option<FirExprId>,
    },
    Binding {
        origin: OriginId,
        target: LocalValueId,
        ty: ResolvedTy,
        mutable: bool,
        component: FirExprId,
        conversion: Option<FirConversion>,
    },
}

#[derive(Clone, Debug, PartialEq)]
pub struct FirStatement {
    pub origin: OriginId,
    pub kind: FirStatementKind,
}

impl FirBody {
    pub(crate) fn record_foldable_temporary(&mut self, value: LocalValueId) {
        self.foldable_temporaries.insert(value);
    }

    pub(crate) fn is_foldable_temporary(&self, value: LocalValueId) -> bool {
        self.foldable_temporaries.contains(&value)
    }
}
