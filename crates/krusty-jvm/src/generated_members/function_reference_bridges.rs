//! The `access$<name>` bridge a callable reference to a private value-class accessor calls.
//!
//! The reference's carrier class cannot call a private declaration, so kotlinc gives the value
//! class a `public static final synthetic` method that forwards to the accessor's static `-impl`
//! method. The bridge takes exactly the accessor's parameters, stands on its owner's declaration
//! line (before the call, unless the accessor suspends, where the whole body does), and names its
//! parameters after the accessor's, with an extension receiver spelled `$receiver`.

use krusty::fx_hash::HashMap;
use krusty::ir::{
    Callee, FnParamInfo, FunId, IrExpr, IrFile, IrFunction, IrParameterIdentity,
    IrParameterProvenance, IrParameterRole,
};
use krusty::jvm::method_descriptors::jvm_declared_ty;
use krusty::jvm::names::method_descriptor;
use krusty::libraries::InlineKind;
use krusty::types::{Ty, TypeName};

use crate::ir_emit::{jvm_function_params, jvm_static_members};

/// The class a bridge is declared on, and the line that class is declared on.
struct Owner {
    class: TypeName,
    line: u32,
}

/// Add the bridge of every function a callable reference reaches, keyed by the target.
pub(super) fn lower(ir: &mut IrFile) -> HashMap<FunId, FunId> {
    let mut targets = Vec::new();
    for class in &ir.classes {
        let line = if class.decl_start_line == 0 {
            class.decl_line
        } else {
            class.decl_start_line
        };
        for &function in &class.methods {
            if ir.function_reference_access_bridges.contains(&function) {
                targets.push((
                    function,
                    Owner {
                        class: class.fq_name_id(),
                        line,
                    },
                ));
            }
        }
    }
    targets
        .into_iter()
        .map(|(target, owner)| (target, bridge(ir, target, &owner)))
        .collect()
}

/// Build the bridge to `target`: `return <target>(<parameters>)` over the target's own physical
/// signature.
fn bridge(ir: &mut IrFile, target: FunId, owner: &Owner) -> FunId {
    let declared = &ir.functions[target as usize];
    assert!(
        declared.is_static || jvm_static_members::singleton_static_owner(ir, target).is_some(),
        "a callable reference bridges a static accessor"
    );
    let parameters = jvm_function_params(ir, target);
    let result = jvm_declared_ty(&declared.ret);
    let suspend = ir.suspend_funs.contains(&target);
    let name = format!("access${}", declared.name);
    let callee = Callee::Static {
        owner: owner.class,
        name: declared.name.clone(),
        descriptor: method_descriptor(&parameters, result),
        inline: InlineKind::None,
    };
    let identities = crate::parameter_names::access_bridge_locals(ir, target, &parameters)
        .expect("an access bridge target carries exact parameter identities")
        .into_iter()
        .map(parameter_identity)
        .collect();
    let vararg = ir.declared_parameters(target).vararg;

    let arguments = (0..parameters.len() as u32)
        .map(|value| ir.add_expr(IrExpr::GetValue(value)))
        .collect();
    let call = ir.add_expr(IrExpr::Call {
        callee: Box::new(callee),
        dispatch_receiver: None,
        args: arguments,
    });
    let body = if result == Ty::Unit {
        let exit = ir.add_expr(IrExpr::Return(None));
        ir.add_expr(IrExpr::Block {
            stmts: vec![call, exit],
            value: None,
        })
    } else {
        ir.add_expr(IrExpr::Return(Some(call)))
    };
    // kotlinc loads the arguments before it marks the declaration line, so the line stands on the
    // call alone; a suspend target's whole body stands on it, from the first load.
    if suspend {
        ir.position_generated_tree(body, owner.line);
    } else if owner.line != 0 {
        ir.set_start_line_if_absent(call, owner.line);
        ir.set_source_line_if_absent(call, owner.line);
        ir.set_end_line_if_absent(call, owner.line);
    }

    let bridge = ir.add_fun(IrFunction {
        name,
        params: parameters,
        ret: result,
        body: Some(body),
        is_static: true,
        dispatch_receiver: None,
        param_checks: Vec::new(),
    });
    ir.synthetic_methods.insert(bridge);
    let facts = ir.facts_mut(bridge);
    facts.params = Some(FnParamInfo::identities(identities));
    facts.debug_locals = true;
    ir.declared_parameters_mut(bridge).vararg = vararg;
    bridge
}

/// A bridge parameter named as the target's local table names it; a target parameter that has no
/// name in that table has none here.
fn parameter_identity(name: Option<String>) -> IrParameterIdentity {
    IrParameterIdentity {
        source_name: name,
        role: IrParameterRole::Value,
        provenance: IrParameterProvenance::CompilerGenerated,
    }
}
