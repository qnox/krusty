//! The checked bodies of a class's source constructors and initializers, as the checked frontend
//! hands them to lowering.

use super::{ClassId, DeclarationAnnotations, ExprId};
use crate::types::Ty;

/// One source constructor after checked FIR has been consumed. The stable declaration ordinal
/// distinguishes the primary constructor (`0`) from secondary constructors (`1..`). Delegation is
/// retained as an already-selected checked operation; no later phase may repeat constructor lookup
/// or argument mapping.
#[derive(Clone, Debug)]
pub struct IrCheckedConstructorBody {
    pub class: ClassId,
    pub ordinal: u32,
    /// Fully checked annotations on this source constructor. The transient Pass-2 declaration
    /// metadata handoff attaches them by stable declaration identity before finalization turns a
    /// secondary constructor into its durable common-IR form.
    pub annotations: DeclarationAnnotations,
    /// Checked annotations in written value parameter order.
    pub parameter_annotations: Vec<DeclarationAnnotations>,
    pub parameters: Vec<(String, Ty)>,
    pub defaults: Vec<Option<ExprId>>,
    pub delegation: Option<ExprId>,
    pub body: Option<ExprId>,
    /// The ordinary constructor FIR has been consumed. Signature defaults may be attached to the
    /// predeclared constructor before this becomes true.
    pub body_attached: bool,
}

#[derive(Clone, Debug)]
pub struct IrCheckedClassInitializer {
    pub declaration: crate::fir::DeclarationId,
    pub initialization_order: u32,
    /// The declaration's source position, the key properties (`IrStatic::source_order`,
    /// `IrCheckedProperty::source_order`) and functions (`FunctionFacts::source_order`) order by.
    pub source_order: u32,
    pub class: ClassId,
    pub body: ExprId,
}
