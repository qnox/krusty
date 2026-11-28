//! The parameter names a Java declaration wrote, as its class file records them.

use crate::jvm::classreader::MethodSig;
use crate::libraries::LibraryMember;
use crate::types::TypeName;

use super::JvmLibraries;

impl JvmLibraries {
    /// Publish names for every logical parameter after the enclosing-instance prefix. An incomplete
    /// `MethodParameters` attribute leaves the declaration's names unknown.
    pub(super) fn publish_java_parameter_names(
        &self,
        owner: TypeName,
        member: &mut LibraryMember,
        method: &MethodSig,
        enclosing_prefix: usize,
    ) {
        let names = method
            .parameter_names
            .iter()
            .skip(enclosing_prefix)
            .cloned()
            .collect::<Option<Vec<_>>>()
            .filter(|names| names.len() == member.params.len())
            .unwrap_or_default();
        member.call_sig.declared_parameter_names = names;
        let names = &member.call_sig.declared_parameter_names;
        if !names.is_empty() && !method.is_static() && method.name != "<init>" {
            self.cp.publish_java_member_parameter_names(
                owner,
                &method.name,
                &method.descriptor,
                names,
            );
        }
    }
}
