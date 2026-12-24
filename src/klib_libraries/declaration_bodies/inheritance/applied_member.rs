//! The member id a supertype's declaration has once the class applies the supertype's arguments.
//!
//! kotlinc hashes a fake override's mangled signature from the parameter types as the inheriting
//! class sees them: `DurationUnit.compareTo(DurationUnit)` for `Enum<E>.compareTo(E)`. A call
//! naming the fake override therefore carries an id no declaration of a supertype has. Matching it
//! takes the supertype's declared parameters with each class type parameter replaced by the
//! argument the inheriting class applies.

use crate::metadata::id_signature::KlibPublicIdSignature;
use crate::metadata::id_signature::{
    callable_signature, CallableShape, ClassScope, DeclarationContainer, Placement,
    TypeParameterShape,
};
use crate::metadata::klib_ir::tree::{
    KlibIrArena, KlibIrClass, KlibIrFunction, KlibIrNullability, KlibIrType, KlibIrTypeArgument,
    KlibIrTypeId,
};
use crate::metadata::klib_ir::{KlibIrSignature, KlibIrSymbol, KlibIrSymbolKind};
use crate::metadata::semantic::{KotlinType, KotlinTypeParameterId};

/// The public identity a class private to its file has, which the mangler spells it by.
pub(super) type PrivateClassIdentity<'a> =
    &'a dyn Fn(&KlibIrSignature) -> Option<KlibPublicIdSignature>;

/// What each type parameter of a class stands for where an inheriting class applies it, by the
/// symbol of the parameter's declaration.
///
/// The class whose fake override is being matched has its own type parameters, which a supertype's
/// argument may name: the mangler writes such a parameter as its position in that class.
#[derive(Clone, Default)]
pub(super) struct Application {
    bindings: Vec<(KlibIrSymbol, KotlinType)>,
    own: Option<Vec<KlibIrSymbol>>,
}

impl Application {
    /// This application for the fake overrides of `class`, whose type parameters are in scope.
    pub(super) fn rooted_at(mut self, class: &KlibIrClass) -> Self {
        if self.own.is_none() {
            self.own = Some(
                class
                    .type_parameters
                    .iter()
                    .map(|parameter| parameter.base.symbol.clone())
                    .collect(),
            );
        }
        self
    }

    /// The application of the type parameters of `supertype`'s class, given the arguments the
    /// type `supertype` (written in `arena`, by a class applied as `self`) supplies. A parameter
    /// whose argument is not a type this model writes is left out.
    pub(super) fn of_supertype(
        &self,
        arena: &KlibIrArena,
        supertype: KlibIrTypeId,
        parameters: &[KlibIrSymbol],
        private_class: PrivateClassIdentity<'_>,
    ) -> Self {
        let KlibIrType::Simple { arguments, .. } = arena.ty(supertype) else {
            return Self::default();
        };
        let bindings = parameters
            .iter()
            .zip(arguments)
            .filter_map(|(parameter, argument)| match argument {
                KlibIrTypeArgument::Type { ty, .. } => self
                    .written(arena, *ty, private_class)
                    .map(|written| (parameter.clone(), written)),
                KlibIrTypeArgument::Star => None,
            })
            .collect();
        Self {
            bindings,
            own: self.own.clone(),
        }
    }

    /// `ty` as the mangler reads it: a class type of plain class arguments, or a type parameter
    /// this application binds. Anything else (a parameter it does not bind, a flexible or
    /// definitely-non-null type) has no spelling here.
    fn written(
        &self,
        arena: &KlibIrArena,
        ty: KlibIrTypeId,
        private_class: PrivateClassIdentity<'_>,
    ) -> Option<KotlinType> {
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
                if let Some((_, bound)) = self
                    .bindings
                    .iter()
                    .find(|(symbol, _)| symbol == classifier)
                {
                    let mut bound = bound.clone();
                    match &mut bound {
                        KotlinType::Class { nullable: flag, .. }
                        | KotlinType::Param { nullable: flag, .. } => *flag |= nullable,
                        _ => {}
                    }
                    return Some(bound);
                }
                let position = self
                    .own
                    .as_ref()?
                    .iter()
                    .position(|own| own == classifier)?;
                Some(KotlinType::Param {
                    name: String::new(),
                    id: KotlinTypeParameterId(position as u64),
                    nullable,
                    type_annotations: Box::default(),
                })
            }
            (
                KlibIrSymbolKind::Class,
                signature @ (KlibIrSignature::Public(_) | KlibIrSignature::FileLocal { .. }),
            ) => {
                // A class private to its file is spelled by the identity it would have in a
                // public class.
                let class = match signature {
                    KlibIrSignature::Public(class) => class.clone(),
                    private => private_class(private)?,
                };
                let internal = format!(
                    "{}/{}",
                    class.package().segments().join("/"),
                    class.declaration().segments().join(".")
                );
                let args = arguments
                    .iter()
                    .map(|argument| match argument {
                        KlibIrTypeArgument::Type { ty, .. } => {
                            self.written(arena, *ty, private_class)
                        }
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
    /// class. Only a member function without a context or type parameter and without a vararg,
    /// whose extension receiver and every parameter this spells, has one.
    pub(super) fn member_id(
        &self,
        arena: &KlibIrArena,
        function: &KlibIrFunction,
        private_class: PrivateClassIdentity<'_>,
    ) -> Option<u64> {
        if function.constructor
            || function.dispatch_receiver.is_none()
            || !function.context_parameters.is_empty()
            || !function.type_parameters.is_empty()
            || function
                .regular_parameters
                .iter()
                .any(|parameter| parameter.vararg_element_type.is_some())
        {
            return None;
        }
        let receiver = match &function.extension_receiver {
            Some(receiver) => Some(self.written(arena, receiver.ty, private_class)?),
            None => None,
        };
        let parameters = function
            .regular_parameters
            .iter()
            .map(|parameter| self.written(arena, parameter.ty, private_class))
            .collect::<Option<Vec<_>>>()?;
        let shape = CallableShape {
            name: &function.name,
            contexts: Vec::new(),
            receiver: receiver.as_ref(),
            params: parameters.iter().collect(),
            vararg: None,
            type_parameters: Vec::new(),
            expect: false,
            placement: Placement::Ordinary,
        };
        let own = self.own.as_ref().map_or(0, Vec::len);
        let classes = [ClassScope {
            name: "",
            type_parameters: (0..own)
                .map(|position| TypeParameterShape {
                    id: KotlinTypeParameterId(position as u64),
                    bounds: Vec::new(),
                })
                .collect(),
            expect: false,
        }];
        let container = DeclarationContainer {
            package: &[],
            classes: &classes,
            native_interop_library: false,
        };
        callable_signature(container, &shape).ok()?.member_id()
    }
}
