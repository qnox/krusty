//! The parameter names a Java declaration wrote, as its class file records them.

use crate::fir::ResolvedParameterIdentity;
use crate::jvm::classreader::MethodSig;
use crate::libraries::LibraryMember;
use crate::types::TypeName;

use super::JvmLibraries;

impl JvmLibraries {
    /// Publish names for every logical parameter after the enclosing-instance prefix. An incomplete
    /// `MethodParameters` attribute leaves the declaration's names unknown. The names become the
    /// declaration's parameter identities, which a Kotlin override's bridge names its locals by, as
    /// kotlinc's does; `param_names` stays empty, since a Java declaration takes no named argument.
    pub(super) fn publish_java_parameter_names(
        &self,
        owner: TypeName,
        member: &mut LibraryMember,
        method: &MethodSig,
        enclosing_prefix: usize,
    ) {
        member.call_sig.non_stable_parameter_names = true;
        let names = method
            .parameter_names
            .iter()
            .skip(enclosing_prefix)
            .cloned()
            .collect::<Option<Vec<_>>>()
            .filter(|names| names.len() == member.params.len())
            .unwrap_or_default();
        let identities = &mut member.call_sig.parameter_identities;
        if identities.len() == names.len() {
            for (identity, name) in identities.iter_mut().zip(&names) {
                if matches!(identity, ResolvedParameterIdentity::Unnamed { .. }) {
                    *identity = ResolvedParameterIdentity::Source(name.as_str().into());
                }
            }
        }
        if !names.is_empty() && !method.is_static() && method.name != "<init>" {
            self.cp.publish_java_member_parameter_names(
                owner,
                &method.name,
                &method.descriptor,
                &names,
            );
        }
    }
}
