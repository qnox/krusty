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
    /// The type parameters of the member being matched, which the mangler numbers after those of
    /// its class.
    member: Vec<KlibIrSymbol>,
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
            member: Vec::new(),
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
                let own = self.own.as_deref().unwrap_or_default();
                let position = match own.iter().position(|own| own == classifier) {
                    Some(position) => position,
                    None => own.len() + self.member.iter().position(|own| own == classifier)?,
                };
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
    /// class. Only a member function without a context parameter and without a vararg, whose
    /// extension receiver, every parameter and every type parameter bound this spells, has one.
    pub(super) fn member_id(
        &self,
        arena: &KlibIrArena,
        function: &KlibIrFunction,
        private_class: PrivateClassIdentity<'_>,
    ) -> Option<u64> {
        if function.constructor
            || function.dispatch_receiver.is_none()
            || !function.context_parameters.is_empty()
            || function
                .regular_parameters
                .iter()
                .any(|parameter| parameter.vararg_element_type.is_some())
        {
            return None;
        }
        let scope = Self {
            member: function
                .type_parameters
                .iter()
                .map(|parameter| parameter.base.symbol.clone())
                .collect(),
            ..self.clone()
        };
        let own = scope.own.as_ref().map_or(0, Vec::len);
        let receiver = match &function.extension_receiver {
            Some(receiver) => Some(scope.written(arena, receiver.ty, private_class)?),
            None => None,
        };
        let parameters = function
            .regular_parameters
            .iter()
            .map(|parameter| scope.written(arena, parameter.ty, private_class))
            .collect::<Option<Vec<_>>>()?;
        // A bound the default `Any?` states is left out, as the mangler reads an empty list.
        let bounds = function
            .type_parameters
            .iter()
            .map(|parameter| {
                parameter
                    .supertypes
                    .iter()
                    .map(|&bound| scope.written(arena, bound, private_class))
                    .filter(|bound| !matches!(bound, Some(KotlinType::Class { internal, nullable: true, args, .. }) if internal == "kotlin/Any" && args.is_empty()))
                    .collect::<Option<Vec<_>>>()
            })
            .collect::<Option<Vec<_>>>()?;
        let type_parameters = bounds
            .iter()
            .enumerate()
            .map(|(position, bounds)| TypeParameterShape {
                id: KotlinTypeParameterId((own + position) as u64),
                bounds: bounds.iter().collect(),
            })
            .collect();
        let shape = CallableShape {
            name: &function.name,
            contexts: Vec::new(),
            receiver: receiver.as_ref(),
            params: parameters.iter().collect(),
            vararg: None,
            type_parameters,
            expect: false,
            placement: Placement::Ordinary,
        };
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::metadata::klib_ir::tree::{
        KlibIrDeclarationBase, KlibIrParameter, KlibIrTypeParameter,
    };

    fn type_parameter(slot: u32) -> KlibIrSymbol {
        KlibIrSymbol {
            kind: KlibIrSymbolKind::TypeParameter,
            signature: KlibIrSignature::FileLocal { file: 0, slot },
        }
    }

    fn base(symbol: KlibIrSymbol) -> KlibIrDeclarationBase {
        KlibIrDeclarationBase {
            symbol,
            origin: "DEFINED".to_owned(),
            flags: 0,
            annotations: Vec::new(),
        }
    }

    fn parameter(name: &str, ty: KlibIrTypeId) -> KlibIrParameter {
        KlibIrParameter {
            base: base(KlibIrSymbol {
                kind: KlibIrSymbolKind::ValueParameter,
                signature: KlibIrSignature::FileLocal { file: 0, slot: 9 },
            }),
            name: name.to_owned(),
            ty,
            vararg_element_type: None,
            default_value: None,
        }
    }

    /// `AbstractCoroutine<T>.start<R>(receiver: R)`: the member's own type parameter is numbered
    /// after the class's, as the mangler numbers it for the fake override in a subclass, and a
    /// member without type parameters of its own keeps its id.
    #[test]
    fn a_members_own_type_parameter_is_numbered_after_the_classes() {
        let class_parameter = type_parameter(1);
        let own_parameter = type_parameter(2);
        let mut arena = KlibIrArena::default();
        let written = arena.push_type(KlibIrType::Simple {
            classifier: own_parameter.clone(),
            nullability: KlibIrNullability::NotSpecified,
            arguments: Vec::new(),
            annotations: Vec::new(),
            abbreviation: None,
        });
        let unit = arena.push_type(KlibIrType::Error {
            annotations: Vec::new(),
        });
        let start = crate::metadata::klib_ir::tree::KlibIrFunction {
            base: base(KlibIrSymbol {
                kind: KlibIrSymbolKind::Function,
                signature: KlibIrSignature::FileLocal { file: 0, slot: 3 },
            }),
            name: "start".to_owned(),
            constructor: false,
            type_parameters: vec![KlibIrTypeParameter {
                base: base(own_parameter),
                name: "R".to_owned(),
                supertypes: Vec::new(),
            }],
            dispatch_receiver: Some(parameter("this", unit)),
            context_parameters: Vec::new(),
            extension_receiver: None,
            regular_parameters: vec![parameter("receiver", written)],
            return_type: unit,
            overridden: Vec::new(),
            companion_extension_class: None,
            prepared_inline_file: None,
            body: None,
        };
        let application = Application {
            bindings: Vec::new(),
            own: Some(vec![class_parameter]),
            member: Vec::new(),
        };
        let private_class = |_: &KlibIrSignature| None;

        let id = application.member_id(&arena, &start, &private_class);

        let parameter = KotlinType::Param {
            name: String::new(),
            id: KotlinTypeParameterId(1),
            nullable: false,
            type_annotations: Box::default(),
        };
        let shape = CallableShape {
            name: "start",
            contexts: Vec::new(),
            receiver: None,
            params: vec![&parameter],
            vararg: None,
            type_parameters: vec![TypeParameterShape {
                id: KotlinTypeParameterId(1),
                bounds: Vec::new(),
            }],
            expect: false,
            placement: Placement::Ordinary,
        };
        let classes = [ClassScope {
            name: "",
            type_parameters: vec![TypeParameterShape {
                id: KotlinTypeParameterId(0),
                bounds: Vec::new(),
            }],
            expect: false,
        }];
        let container = DeclarationContainer {
            package: &[],
            classes: &classes,
            native_interop_library: false,
        };
        let expected = callable_signature(container, &shape)
            .expect("the shape is signable")
            .member_id();
        assert!(expected.is_some());
        assert_eq!(id, expected);
    }
}
