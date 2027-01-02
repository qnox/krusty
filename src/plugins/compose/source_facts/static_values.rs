//! kotlinc's `isStatic`: whether a composable call's argument is a value no recomposition changes,
//! which the call passes as `Static` instead of leaving its state uncertain.
//!
//! A value is static when it is a constant or an object, a read of a `val` local whose initializer
//! is static, or a call of a function kotlinc knows to build a value out of its arguments
//! (`listOf`, `mapOf`, `to`, …, or any function marked `@Stable` with a result type it infers
//! stable) whose arguments are all static. A parameter, a `var`, and every other operation is not.
use crate::ir::{Callee, ExprId, FunId, IrExpr, IrFile, IrTypeOp};
use crate::plugins::runtime_declarations::PluginRuntime;
use crate::plugins::PluginSourceView;
use crate::types::{type_name, Ty};

use super::super::class_stability::{parameter_stability, ParameterStability};

/// `androidx.compose.runtime.Stable`.
const STABLE: &str = "androidx/compose/runtime/Stable";

/// The functions of `kotlin.collections` and `kotlinx.collections.immutable` kotlinc's
/// `KnownStableConstructs.stableFunctions` lists, by declaring package.
const STABLE_FUNCTIONS: [(&str, &[&str]); 3] = [
    (
        "kotlin/collections",
        &[
            "emptyList",
            "listOf",
            "listOfNotNull",
            "mapOf",
            "emptyMap",
            "setOf",
            "emptySet",
        ],
    ),
    ("kotlin", &["to"]),
    (
        "kotlinx/collections/immutable",
        &[
            "immutableListOf",
            "immutableSetOf",
            "immutableMapOf",
            "persistentListOf",
            "persistentSetOf",
            "persistentMapOf",
        ],
    ),
];

/// What `is_static` reads of the file a body is in.
#[derive(Clone, Copy)]
pub(in super::super) struct StaticValues<'a> {
    pub(in super::super) ir: &'a IrFile,
    pub(in super::super) source: &'a PluginSourceView<'a>,
    pub(in super::super) runtime: &'a dyn PluginRuntime,
}

impl StaticValues<'_> {
    /// kotlinc's `isStatic` of `expression`, in the body of `function`.
    pub(in super::super) fn is_static(&self, function: FunId, expression: ExprId) -> bool {
        let ir = self.ir;
        match &ir.exprs[expression as usize] {
            IrExpr::Const(_) | IrExpr::SingletonValue { .. } => true,
            IrExpr::TypeOp {
                op: IrTypeOp::ImplicitCoercion,
                arg,
                ..
            } => self.is_static(function, *arg),
            IrExpr::GetValue(index) => self.local_is_static(function, expression, *index),
            IrExpr::StringConcat(parts, ..) => {
                parts.iter().all(|&part| self.is_static(function, part))
            }
            IrExpr::Call {
                callee,
                dispatch_receiver,
                args,
            } => self.call_is_static(function, expression, callee, *dispatch_receiver, args),
            _ => false,
        }
    }

    /// Whether the read `read` of the value `index` of `function`'s frame is of a `val` local
    /// declared once whose initializer is static.
    fn local_is_static(&self, function: FunId, read: ExprId, index: u32) -> bool {
        let ir = self.ir;
        let declared = &ir.functions[function as usize];
        let frame = declared.params.len() + usize::from(declared.dispatch_receiver.is_some());
        if (index as usize) < frame
            || ir.binding_read_stability.get(&read) != Some(&crate::ir::IrBindingStability::Stable)
        {
            return false;
        }
        super::call_values::local_initializer(ir, function, index)
            .is_some_and(|initializer| self.is_static(function, initializer))
    }

    fn call_is_static(
        &self,
        function: FunId,
        call: ExprId,
        callee: &Callee,
        receiver: Option<ExprId>,
        args: &[ExprId],
    ) -> bool {
        let stable = match callee {
            Callee::External {
                target,
                operator: None,
                ret,
                ..
            } => {
                let checked = self.source.checked;
                let Some(declaration) = checked.dependency_callable(*target) else {
                    return false;
                };
                let listed = STABLE_FUNCTIONS.iter().any(|(package, names)| {
                    declaration.owner == type_name(package) && names.contains(&declaration.name)
                });
                listed
                    || (checked
                        .dependency_annotations(*target)
                        .contains(&type_name(STABLE))
                        && self.is_known_stable(self.ir.logical_type(call).unwrap_or(*ret)))
            }
            Callee::Local {
                function: target, ..
            } => {
                self.ir
                    .function_annotations
                    .get(target)
                    .is_some_and(|annotations| {
                        annotations
                            .applications()
                            .any(|annotation| annotation.internal == type_name(STABLE))
                    })
                    && self.is_known_stable(
                        self.ir
                            .logical_type(call)
                            .unwrap_or(self.ir.functions[*target as usize].ret),
                    )
            }
            _ => false,
        };
        stable
            && receiver
                .iter()
                .chain(args)
                .all(|&argument| self.argument_is_static(function, argument))
    }

    /// kotlinc's `areAllArgumentsStatic` for one argument: each element of a `vararg` is static.
    fn argument_is_static(&self, function: FunId, argument: ExprId) -> bool {
        match &self.ir.exprs[argument as usize] {
            IrExpr::Vararg { elements, .. } => elements
                .iter()
                .all(|&element| self.is_static(function, element)),
            _ => self.is_static(function, argument),
        }
    }

    /// kotlinc's `knownStable` of `stabilityOf(ty)`.
    fn is_known_stable(&self, ty: Ty) -> bool {
        parameter_stability(self.ir, self.runtime, ty) == Ok(ParameterStability::Stable)
    }
}
