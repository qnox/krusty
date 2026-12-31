//! Hand-built IR files for testing class tables: classes, methods and the override edges the
//! frontend would record between them. Shared by every target's class-layout tests.

use crate::fir::ResolvedFunctionOverrideTarget;
use crate::ir::{ClassId, FunId, IrClass, IrField, IrFile, IrFunction, IrProperty, IrfFlags};
use crate::types::Ty;

pub fn function(name: &str, owner: &str, params: Vec<Ty>, ret: Ty, abstract_: bool) -> IrFunction {
    IrFunction {
        name: name.to_string(),
        params,
        ret,
        body: if abstract_ { None } else { Some(0) },
        is_static: false,
        dispatch_receiver: Some(crate::types::type_name(owner)),
        param_checks: Vec::new(),
    }
}

pub fn field(name: &str, ty: Ty) -> IrField {
    IrField {
        name: name.to_string(),
        ty,
        // A debug coordinate for a primary-constructor store, which a synthesized fixture has
        // no source line for; zero is what "none retained" is spelled as.
        constructor_store_line: 0,
        source_order: None,
        type_param: None,
        default: None,
        flags: IrfFlags::default(),
    }
}

pub fn stored_property(name: &str, ty: Ty, field: u32) -> IrProperty {
    IrProperty::stored_value(name.to_string(), ty, field)
}

pub fn class(ir: &mut IrFile, name: &str, superclass: &str, depth: u32) -> ClassId {
    let mut class = IrClass::synthetic(crate::types::type_name(name));
    class.superclass = crate::types::type_name(superclass);
    class.is_open = true;
    let id = ir.classes.len() as ClassId;
    ir.classes.push(class);
    let mut applied = vec![crate::ir::IrAppliedClassifier {
        classifier: crate::types::type_name(name),
        applied: Ty::obj(name),
        depth: 0,
    }];
    if depth > 0 {
        applied.push(crate::ir::IrAppliedClassifier {
            classifier: crate::types::type_name(superclass),
            applied: Ty::obj(superclass),
            depth,
        });
    }
    ir.classifier_hierarchies
        .insert(crate::types::type_name(name), applied);
    id
}

pub fn add_method(ir: &mut IrFile, class: ClassId, function: IrFunction) -> FunId {
    let fid = ir.functions.len() as FunId;
    ir.functions.push(function);
    ir.classes[class as usize].methods.push(fid);
    fid
}

pub fn record_override(ir: &mut IrFile, class: ClassId, implementation: FunId, overridden: FunId) {
    // The frontend records overrides by callable identity; the test uses the function index
    // as that identity, which is what `checked_callable_functions` maps back.
    use crate::fir::CallableId;
    let implementation_id = CallableId::from_raw(1000 + implementation);
    let overridden_id = CallableId::from_raw(1000 + overridden);
    ir.checked_callable_functions
        .insert(implementation_id, implementation);
    ir.checked_callable_functions
        .insert(overridden_id, overridden);
    let name = ir.functions[implementation as usize].name.clone();
    let owner = ir.classes[class as usize].fq_name_id();
    ir.function_overrides
        .entry(owner)
        .or_default()
        .push(crate::ir::IrFunctionOverride {
            implementation: ResolvedFunctionOverrideTarget::Module(implementation_id),
            implementation_function: None,
            implementation_forwarder: None,
            implementation_owner: owner,
            overridden: ResolvedFunctionOverrideTarget::Module(overridden_id),
            overridden_owner: ir.functions[overridden as usize]
                .dispatch_receiver
                .expect("instance method"),
            overridden_semantic_role: None,
            collection_barrier: None,
            overridden_is_interface: false,
            name,
            declared_parameters: Vec::new(),
            declared_result: Ty::Unit,
            applied_parameters: Vec::new(),
            applied_result: Ty::Unit,
            implementation_parameters: Vec::new(),
            implementation_parameter_identities: Vec::new(),
            overridden_parameter_identities: Vec::new(),
            implementation_result: Ty::Unit,
            suspend: false,
            has_kotlin_superclass_override: false,
            depth: 1,
        });
}

/// An override of a `kotlin.Any` member a dependency published without a semantic role: the edge
/// names the exact external declaration and its declared signature, nothing more.
pub fn record_any_override(
    ir: &mut IrFile,
    class: ClassId,
    implementation: FunId,
    parameters: Vec<Ty>,
    result: Ty,
) {
    use crate::fir::{CallableId, ExternalCallableId};
    let owner = ir.classes[class as usize].fq_name_id();
    let name = ir.functions[implementation as usize].name.clone();
    ir.function_overrides
        .entry(owner)
        .or_default()
        .push(crate::ir::IrFunctionOverride {
            implementation: ResolvedFunctionOverrideTarget::Module(CallableId::from_raw(
                3000 + implementation,
            )),
            implementation_function: Some(implementation),
            implementation_forwarder: None,
            implementation_owner: owner,
            overridden: ResolvedFunctionOverrideTarget::External(ExternalCallableId::from_raw(2)),
            overridden_owner: crate::types::wk::any(),
            overridden_semantic_role: None,
            collection_barrier: None,
            overridden_is_interface: false,
            name,
            declared_parameters: parameters,
            declared_result: result,
            applied_parameters: Vec::new(),
            applied_result: Ty::Unit,
            implementation_parameters: Vec::new(),
            implementation_parameter_identities: Vec::new(),
            overridden_parameter_identities: Vec::new(),
            implementation_result: Ty::Unit,
            suspend: false,
            has_kotlin_superclass_override: false,
            depth: 1,
        });
}

pub fn record_semantic_override(
    ir: &mut IrFile,
    class: ClassId,
    implementation: FunId,
    role: crate::types::SemanticCallRole,
) {
    use crate::fir::{CallableId, ExternalCallableId};
    let owner = ir.classes[class as usize].fq_name_id();
    let name = ir.functions[implementation as usize].name.clone();
    ir.function_overrides
        .entry(owner)
        .or_default()
        .push(crate::ir::IrFunctionOverride {
            implementation: ResolvedFunctionOverrideTarget::Module(CallableId::from_raw(
                3000 + implementation,
            )),
            implementation_function: Some(implementation),
            implementation_forwarder: None,
            implementation_owner: owner,
            overridden: ResolvedFunctionOverrideTarget::External(ExternalCallableId::from_raw(2)),
            overridden_owner: crate::types::type_name("fixture/Root"),
            overridden_semantic_role: Some(role),
            collection_barrier: None,
            overridden_is_interface: false,
            name,
            declared_parameters: Vec::new(),
            declared_result: Ty::Unit,
            applied_parameters: Vec::new(),
            applied_result: Ty::Unit,
            implementation_parameters: Vec::new(),
            implementation_parameter_identities: Vec::new(),
            overridden_parameter_identities: Vec::new(),
            implementation_result: Ty::Unit,
            suspend: false,
            has_kotlin_superclass_override: false,
            depth: 1,
        });
}

/// Record that `implementation` implements a member of a dependency interface, which the program
/// names only by its external identity.
pub fn record_external_interface_override(ir: &mut IrFile, class: ClassId, implementation: FunId) {
    use crate::fir::{CallableId, ExternalCallableId};
    let owner = ir.classes[class as usize].fq_name_id();
    let name = ir.functions[implementation as usize].name.clone();
    ir.function_overrides
        .entry(owner)
        .or_default()
        .push(crate::ir::IrFunctionOverride {
            implementation: ResolvedFunctionOverrideTarget::Module(CallableId::from_raw(
                4000 + implementation,
            )),
            implementation_function: Some(implementation),
            implementation_forwarder: None,
            implementation_owner: owner,
            overridden: ResolvedFunctionOverrideTarget::External(ExternalCallableId::from_raw(3)),
            overridden_owner: crate::types::type_name("fixture/Collection"),
            overridden_semantic_role: None,
            collection_barrier: None,
            overridden_is_interface: true,
            name,
            declared_parameters: Vec::new(),
            declared_result: Ty::Int,
            applied_parameters: Vec::new(),
            applied_result: Ty::Int,
            implementation_parameters: Vec::new(),
            implementation_parameter_identities: Vec::new(),
            overridden_parameter_identities: Vec::new(),
            implementation_result: Ty::Int,
            suspend: false,
            has_kotlin_superclass_override: false,
            depth: 0,
        });
}
