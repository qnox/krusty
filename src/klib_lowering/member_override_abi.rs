//! The authenticated compiled declaration shape an override's dispatch entry carries.

use super::decline::KlibBodyDeclineReason;
use super::function_lowering::{raw_function_header_with_class, HeaderPurpose};
use crate::fir::ResolvedParameterIdentity;
use crate::klib_libraries::KlibDeclarationBodies;
use crate::libraries::KlibBodyCallable;
use crate::types::Ty;

pub(super) struct MemberSignature {
    pub(super) params: Vec<Ty>,
    pub(super) ret: Ty,
    pub(super) identities: Vec<ResolvedParameterIdentity>,
}

impl MemberSignature {
    /// The compiled entry's parameters, when a provider paired a transformed declaration.
    pub(super) fn compiled(
        selected: KlibBodyCallable<'_>,
        bodies: &KlibDeclarationBodies,
    ) -> Result<Option<Self>, KlibBodyDeclineReason> {
        let Some(compiled) = selected.compiled_parameters() else {
            return Ok(None);
        };
        let class = super::class_headers::authenticate(selected, bodies)?;
        super::class_headers::authenticate_receiver(class.contract, class.arena, class.function)?;
        let header = raw_function_header_with_class(
            Some(selected),
            HeaderPurpose::External,
            class.arena,
            class.function,
            class.types,
        )?;
        let mut identities = selected.parameter_identities().to_vec();
        identities.extend(compiled.appended_identities());
        if identities.len() != header.params().len() {
            return Err(KlibBodyDeclineReason::SignatureMismatch(
                "the compiled member parameters disagree with their identities".to_owned(),
            ));
        }
        Ok(Some(Self {
            params: header.params().to_vec(),
            ret: header.ret(),
            identities,
        }))
    }

    pub(super) fn selected(
        selected: KlibBodyCallable<'_>,
        bodies: &KlibDeclarationBodies,
    ) -> Result<Self, KlibBodyDeclineReason> {
        Ok(Self::compiled(selected, bodies)?.unwrap_or_else(|| Self {
            params: selected.params().to_vec(),
            ret: selected.ret(),
            identities: selected.parameter_identities().to_vec(),
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::klib_libraries::{KlibLibraries, KlibLibraryInput};
    use crate::symbol_source::SymbolSource;
    use crate::types::type_name;

    #[test]
    fn a_compiled_interface_override_retains_its_generated_slots_and_applies_its_formal() {
        // Kotlin/Wasm 2.5.0 with the Compose plugin, from a library module that declares an
        // interface with a composable `render` member and a class overriding it.
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/fixtures/klib_compiled_member_override/compiledMemberOverride.klib");
        let libraries = KlibLibraries::open(&[KlibLibraryInput::dependency(path)])
            .expect("open the kotlinc producer library");
        let select = |owner| {
            let class = libraries.classifier(owner).expect("the fixture class");
            let [function] = class.declared_callables["render"].functions() else {
                panic!("the fixture declares one renderer method");
            };
            libraries
                .external_callable(function.callable.external_identity.unwrap())
                .expect("the selected provider realization")
        };
        let owner = type_name("compiled/dispatch/Renderer");
        let interface = select(owner);
        let implementation = select(type_name("compiled/dispatch/StringRenderer"));
        let interface = interface
            .klib_body_callable()
            .expect("the interface method");
        let implementation = implementation
            .klib_body_callable()
            .expect("the implementation");
        let bodies = libraries.declaration_bodies();
        let edge = super::super::same_library_class::declared_override(
            interface.identity().clone(),
            &libraries,
            bodies,
            &[Ty::obj_args_name(owner, &[Ty::String])],
            false,
            &|_, _| None,
        )
        .expect("authenticate the exact override declaration")
        .expect("the provider publishes the overridden member");
        let generated_types = [
            Ty::nullable(Ty::obj("androidx/compose/runtime/Composer")),
            Ty::Int,
        ];
        assert_eq!(
            edge.declared_parameters,
            [interface.params(), &generated_types].concat()
        );
        assert_eq!(
            edge.applied_parameters,
            [[Ty::String].as_slice(), &generated_types].concat()
        );
        let compiled = MemberSignature::selected(implementation, bodies)
            .expect("authenticate the exact implementation declaration");
        assert_eq!(compiled.params, edge.applied_parameters);
        assert_eq!(compiled.ret, edge.applied_result);
        assert_eq!(compiled.identities, edge.declared_parameter_identities);
        assert!(matches!(
            &compiled.identities[..],
            [
                ResolvedParameterIdentity::Source(_),
                ResolvedParameterIdentity::ProducerValue(_),
                ResolvedParameterIdentity::ProducerValue(_)
            ]
        ));
    }
}
