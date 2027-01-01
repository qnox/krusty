//! The record of a function a module declares itself, in the shape a KLIB body is lowered against.
//!
//! A compiler plugin returns the functions of the module it transformed. Lowering one into the
//! module's own checked IR needs the same declaration record a provider publishes for a library
//! function: the declared shape of the function it replaces and of every module function its
//! body calls. A module has no provider, so the record is built from the checked declaration and
//! the public signature the serialized copy of the function carries.

use super::BackendCallableFact;
use crate::fir::ResolvedParameterIdentity;
use crate::ir::{FunId, IrFile, IrParameterProvenance, IrParameterRole};
use crate::libraries::{
    ExternalCallableKind, InlineKind, KlibDeclarationSignature, KlibDependencyCallable,
    MemberRealization,
};
use crate::types::{TypeName, Visibility};

impl BackendCallableFact {
    /// The record of `function`, a top-level function of `module` declared as `declaration`, or why
    /// the function is not one a plugin's body can be lowered against yet: only a top-level
    /// function of plain source value parameters is.
    pub fn source_function(
        module: &str,
        declaration: KlibDeclarationSignature,
        ir: &IrFile,
        function: FunId,
        visibility: Visibility,
    ) -> Result<Self, String> {
        let declared = &ir.functions[function as usize];
        if declared.dispatch_receiver.is_some() {
            return Err(format!("the member function `{}`", declared.name));
        }
        let parameter_identities = ir
            .function_facts
            .get(function)
            .params
            .as_ref()
            .map(|info| info.identities.as_slice())
            .unwrap_or_default()
            .iter()
            .map(
                |identity| match (&identity.source_name, identity.role, identity.provenance) {
                    (Some(name), IrParameterRole::Value, IrParameterProvenance::SourceDeclared) => {
                        Ok(ResolvedParameterIdentity::Source(name.as_str().into()))
                    }
                    _ => Err(format!(
                        "the function `{}`, which has a parameter that is not a plain source value",
                        declared.name
                    )),
                },
            )
            .collect::<Result<Box<[_]>, _>>()?;
        if parameter_identities.len() != declared.params.len() {
            return Err(format!(
                "the function `{}`, which does not name each parameter",
                declared.name
            ));
        }
        let function = declared;
        Ok(Self {
            name: function.name.clone(),
            physical_name: None,
            reflection_name: None,
            multifile_facade: None,
            physical_owner: TypeName::ROOT,
            visibility,
            declaration_owner: None,
            singleton_dispatch: None,
            kind: ExternalCallableKind::TopLevel,
            owner_is_interface: false,
            compiler_intrinsic: None,
            semantic_role: None,
            overridden_declarations: Box::new([]),
            collection_barrier: None,
            overridden_interface_slots: Box::new([]),
            builtin_implementations: Box::new([]),
            member_realization: MemberRealization::Dispatch,
            params: function.params.clone(),
            physical_params: function.params.clone(),
            parameter_identities,
            physical_parameter_plan: None,
            ret: function.ret,
            physical_ret: function.ret,
            descriptor: String::new(),
            inline: InlineKind::None,
            source_receiver: None,
            context_count: 0,
            declared_params: None,
            declared_ret: None,
            inline_modifiers: Box::new([]),
            default_realization: None,
            nonvirtual_realization: None,
            overridden_call_realizations: Box::new([]),
            generic_sig: None,
            reified_type_parameter_ordinals: Box::new([]),
            declaration_signature: Some(declaration.clone()),
            dependency_callable: Some(KlibDependencyCallable {
                module: module.to_owned(),
                declaration,
            }),
            direct_c_function: None,
            struct_member: None,
            klib_body_companion_receiver: None,
            klib_body_type_parameters: Box::new([]),
            klib_body_declaration_modifiers: None,
            klib_body_class_contract: None,
            klib_body_accessor: None,
            klib_body_vararg_index: None,
            klib_body_parameter_defaults: None,
            declares_parameter_defaults: false,
            default_parameters: Default::default(),
            composable_parameters: Default::default(),
            synthetic_parameters: Default::default(),
            companion_extension: false,
            klib_compiled_function_parameters: None,
            target_scheme: None,
            annotations: Box::new([]),
            signature_polymorphic: false,
            contract: None,
        })
    }
}
