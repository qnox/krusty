//! The member id a supertype's declaration has once the class applies the supertype's arguments.
//!
//! kotlinc hashes a fake override's mangled signature from the parameter types as the inheriting
//! class sees them: `DurationUnit.compareTo(DurationUnit)` for `Enum<E>.compareTo(E)`. A call
//! naming the fake override therefore carries an id no declaration of a supertype has. Matching it
//! takes the supertype's declared parameters with each class type parameter replaced by the
//! argument the inheriting class applies.

use crate::metadata::id_signature::{
    callable_signature, CallableShape, DeclarationContainer, Placement,
};
use crate::metadata::klib_ir::tree::{
    KlibIrArena, KlibIrFunction, KlibIrNullability, KlibIrType, KlibIrTypeArgument, KlibIrTypeId,
};
use crate::metadata::klib_ir::{KlibIrSignature, KlibIrSymbol, KlibIrSymbolKind};
use crate::metadata::semantic::KotlinType;

/// What each type parameter of a class stands for where an inheriting class applies it, by the
/// symbol of the parameter's declaration.
#[derive(Clone, Default)]
pub(super) struct Application(Vec<(KlibIrSymbol, KotlinType)>);

impl Application {
    /// The application of the type parameters of `supertype`'s class, given the arguments the
    /// type `supertype` (written in `arena`, by a class applied as `self`) supplies. A parameter
    /// whose argument is not a type this model writes is left out.
    pub(super) fn of_supertype(
        &self,
        arena: &KlibIrArena,
        supertype: KlibIrTypeId,
        parameters: &[KlibIrSymbol],
    ) -> Self {
        let KlibIrType::Simple { arguments, .. } = arena.ty(supertype) else {
            return Self::default();
        };
        Self(
            parameters
                .iter()
                .zip(arguments)
                .filter_map(|(parameter, argument)| match argument {
                    KlibIrTypeArgument::Type { ty, .. } => self
                        .written(arena, *ty)
                        .map(|written| (parameter.clone(), written)),
                    KlibIrTypeArgument::Star => None,
                })
                .collect(),
        )
    }

    /// `ty` as the mangler reads it: a class type of plain class arguments, or a type parameter
    /// this application binds. Anything else (a parameter it does not bind, a flexible or
    /// definitely-non-null type) has no spelling here.
    fn written(&self, arena: &KlibIrArena, ty: KlibIrTypeId) -> Option<KotlinType> {
        let KlibIrType::Simple {
            classifier,
            nullability,
            arguments,
            ..
        } = arena.ty(ty)
        else {
            return None;
        };
        let nullable = *nullability == KlibIrNullability::MarkedNullable;
        match (classifier.kind, &classifier.signature) {
            (KlibIrSymbolKind::TypeParameter, _) => {
                let (_, bound) = self.0.iter().find(|(symbol, _)| symbol == classifier)?;
                let mut bound = bound.clone();
                if let KotlinType::Class { nullable: flag, .. } = &mut bound {
                    *flag |= nullable;
                }
                Some(bound)
            }
            (KlibIrSymbolKind::Class, KlibIrSignature::Public(class)) => {
                let internal = format!(
                    "{}/{}",
                    class.package().segments().join("/"),
                    class.declaration().segments().join(".")
                );
                let args = arguments
                    .iter()
                    .map(|argument| match argument {
                        KlibIrTypeArgument::Type { ty, .. } => self.written(arena, *ty),
                        KlibIrTypeArgument::Star => Some(KotlinType::Star),
                    })
                    .collect::<Option<Vec<_>>>()?;
                Some(KotlinType::Class {
                    internal,
                    args,
                    nullable,
                    shape: Default::default(),
                })
            }
            _ => None,
        }
    }

    /// The member id `function`, a member of a supertype, has as a fake override of the inheriting
    /// class. Only a plain member function (no receiver, context or type parameter, no vararg)
    /// whose every parameter this spells has one.
    pub(super) fn member_id(&self, arena: &KlibIrArena, function: &KlibIrFunction) -> Option<u64> {
        if function.constructor
            || function.dispatch_receiver.is_none()
            || function.extension_receiver.is_some()
            || !function.context_parameters.is_empty()
            || !function.type_parameters.is_empty()
            || function
                .regular_parameters
                .iter()
                .any(|parameter| parameter.vararg_element_type.is_some())
        {
            return None;
        }
        let parameters = function
            .regular_parameters
            .iter()
            .map(|parameter| self.written(arena, parameter.ty))
            .collect::<Option<Vec<_>>>()?;
        let shape = CallableShape {
            name: &function.name,
            contexts: Vec::new(),
            receiver: None,
            params: parameters.iter().collect(),
            vararg: None,
            type_parameters: Vec::new(),
            expect: false,
            placement: Placement::Ordinary,
        };
        let container = DeclarationContainer {
            package: &[],
            classes: &[],
            native_interop_library: false,
        };
        callable_signature(container, &shape).ok()?.member_id()
    }
}
