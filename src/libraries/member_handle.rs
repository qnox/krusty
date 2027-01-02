//! Materializing a selected library overload as an instance-member emit handle.

use super::{FunctionInfo, LibraryMember, MemberRealization};
use crate::types::Ty;

impl FunctionInfo {
    /// Materialize this selected overload as an instance-member emit handle with a caller-chosen logical
    /// return. Metadata flags that affect emission stay coupled to the selected overload.
    pub fn member_with_return(&self, ret: Ty) -> LibraryMember {
        let mut member = LibraryMember::new(
            self.callable.name.to_string(),
            // Selection has already applied receiver and method type arguments to this Kotlin
            // parameter shape. The ABI shape remains independently available below.
            self.selected_semantic_params(),
            ret,
            self.callable.descriptor.to_string(),
        );
        member.physical_params = self.callable.physical_params.to_vec();
        member.physical_name = self
            .callable
            .physical_name
            .clone()
            .map(|text| text.to_string());
        member.physical_parameter_plan = self.callable.physical_parameter_plan.clone();
        member.owner = Some(self.callable.owner);
        member.declaration_owner = self.callable.declaration_owner;
        member.physical_ret = self.callable.physical_ret;
        // Preserve the selected declaration's pre-substitution results when a generic `FunctionInfo`
        // is materialized as an instance-member emit handle. The logical `ret` above is deliberately
        // caller-specialized: `Factory.invoke(): TokenBox<String>` and `List<TokenBox<String>>.get()`
        // both specialize to `TokenBox<String>` and physically return `Object`, and only the
        // declarations say the former hands back an unboxed carrier. Without them every consumer,
        // the operator-invoke path included, would unbox a real carrier as though it were a box.
        member.declared_ret = self.callable.declared_ret;
        member.result_alias = self.callable.result_alias;
        member.overridden_results = self.callable.overridden_results.clone();
        member.enhanced_result = self.callable.enhanced_result.clone();
        member.signature = self.callable.signature.clone().map(|text| text.to_string());
        member.default_values = self.default_values.clone();
        member.default_realization = self.callable.default_realization.clone();
        member.external_default_provider = self.callable.external_default_provider;
        member.nonvirtual_realization = self.callable.nonvirtual_realization.clone();
        member.generic_sig = self.generic_sig.clone();
        member.declared_params = self.callable.declared_params.clone();
        member.projected_return_hazard = self.projected_return_hazard;
        member.inline = self.flags.inline;
        member.inline_body_plan = self.callable.inline_body_plan.clone();
        member.reified = self.flags.reified;
        member.annotations = self.callable.annotations.to_vec();
        member.annotation_applications = self.callable.annotation_applications.to_vec();
        member.deprecation = self.callable.deprecation.clone();
        member.visibility = self.visibility;
        member.set_suspend(self.flags.suspend);
        member.set_is_operator(self.flags.operator);
        member.set_is_infix(self.flags.infix);
        member.set_is_abstract(self.flags.is_abstract);
        member.set_is_final(self.flags.is_final);
        member.set_deprecated_hidden(self.flags.deprecated_hidden);
        member.set_signature_polymorphic(self.flags.signature_polymorphic);
        member.set_is_classifier_static(self.classifier_static);
        member.return_value_status = self.flags.return_value_status;
        // Interface-ness travels with the selected overload for the same reason `suspend` does: it is a
        // fact about the DECLARATION, and the emit site may have no way to re-derive it (a mapped
        // builtin's JVM owner has no class file on a JDK-less classpath). Round-tripping the member
        // through `FunctionInfo` must not lose it, or the call emits `invokevirtual` on an interface.
        member.set_is_interface(self.callable.owner_is_interface);
        member.realization = self
            .callable
            .compiler_intrinsic
            .map(MemberRealization::Intrinsic)
            .unwrap_or(self.callable.member_realization);
        // Keep source call shape coupled to the selected overload.
        member.call_sig = self.call_sig.clone();
        member.context_count = self.context_count;
        member.contract = self.callable.contract.clone();
        member.equality_bound = self.callable.equality_bound;
        member.implicit_classifier_callable = self.implicit_classifier_callable;
        member.plugin_expression = self.callable.plugin_expression;
        member.external_identity = self.callable.external_identity;
        member.external_property_identity = self.callable.external_property_identity;
        member.semantic_role = self.callable.semantic_role;
        member.overridden_declarations = self.callable.overridden_declarations.clone();
        member.singleton_dispatch = self.callable.singleton_dispatch.clone();
        member.stable_declaration = self.stable_declaration;
        member.fake_override_siblings = self.fake_override_siblings.clone();
        member.source_member = self.source_member;
        member
    }
}
