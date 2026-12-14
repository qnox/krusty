//! The member id a supertype's declaration has once the class applies the supertype's arguments.
//!
//! kotlinc hashes a fake override's mangled signature from the parameter types as the inheriting
//! class sees them: `DurationUnit.compareTo(DurationUnit)` for `Enum<E>.compareTo(E)`. A call
//! naming the fake override therefore carries an id no declaration of a supertype has. Matching it
//! takes the supertype's declared parameters with each class type parameter replaced by the
//! argument the inheriting class applies.

use super::ClassSite;
use crate::metadata::id_signature::{
    callable_signature, CallableShape, ClassScope, DeclarationContainer, Placement,
    TypeParameterShape,
};
use crate::metadata::klib_ir::tree::{
    KlibIrFunction, KlibIrNullability, KlibIrType, KlibIrTypeArgument, KlibIrTypeId,
};
use crate::metadata::klib_ir::{KlibIrModuleTrees, KlibIrSymbol, KlibIrSymbolKind};
use crate::metadata::semantic::{KotlinType, KotlinTypeParameterId};

/// What each type parameter of a class stands for where an inheriting class applies it, by the
/// symbol of the parameter's declaration.
///
/// The class whose fake override is being matched has its own type parameters, which a supertype's
/// argument may name: the mangler writes such a parameter as its position in that class.
#[derive(Clone, Default)]
pub(super) struct Application<'a> {
    bindings: Vec<(KlibIrSymbol, KotlinType)>,
    binding_producer: Option<&'a KlibIrModuleTrees>,
    own: Option<OwnFormals<'a>>,
}

#[derive(Clone)]
struct OwnFormals<'a> {
    producer: &'a KlibIrModuleTrees,
    symbols: Vec<KlibIrSymbol>,
}

impl<'a> Application<'a> {
    /// This application for the fake overrides of `class`, whose type parameters are in scope.
    pub(super) fn rooted_at(mut self, site: ClassSite<'a>) -> Self {
        if self.own.is_none() {
            self.own = Some(OwnFormals {
                producer: site.trees,
                symbols: site
                    .class
                    .type_parameters
                    .iter()
                    .map(|parameter| parameter.base.symbol.clone())
                    .collect(),
            });
        }
        self
    }

    /// The application of the type parameters of `supertype`'s class, given the arguments the
    /// type `supertype` (written in `arena`, by a class applied as `self`) supplies. A parameter
    /// whose argument is not a type this model writes is left out.
    pub(super) fn of_supertype(
        &self,
        site: ClassSite<'a>,
        supertype: KlibIrTypeId,
        inherited: ClassSite<'a>,
    ) -> Self {
        let KlibIrType::Simple { arguments, .. } = site.arena.ty(supertype) else {
            return Self::default();
        };
        let bindings = inherited
            .class
            .type_parameters
            .iter()
            .zip(arguments)
            .filter_map(|(parameter, argument)| match argument {
                KlibIrTypeArgument::Type { ty, .. } => self
                    .written(site, *ty)
                    .map(|written| (parameter.base.symbol.clone(), written)),
                KlibIrTypeArgument::Star => None,
            })
            .collect();
        Self {
            bindings,
            binding_producer: Some(inherited.trees),
            own: self.own.clone(),
        }
    }

    /// `ty` as the mangler reads it: a class type of plain class arguments, or a type parameter
    /// this application binds. Anything else (a parameter it does not bind, a flexible or
    /// definitely-non-null type) has no spelling here.
    fn written(&self, site: ClassSite<'a>, ty: KlibIrTypeId) -> Option<KotlinType> {
        let KlibIrType::Simple {
            classifier,
            nullability,
            arguments,
            ..
        } = site.arena.ty(ty)
        else {
            return None;
        };
        let nullable = *nullability == KlibIrNullability::MarkedNullable;
        match classifier.kind {
            KlibIrSymbolKind::TypeParameter => {
                let bound = self
                    .binding_producer
                    .filter(|producer| std::ptr::eq(*producer, site.trees))
                    .and_then(|_| {
                        self.bindings
                            .iter()
                            .find(|(symbol, _)| symbol == classifier)
                    });
                if let Some((_, bound)) = bound {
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
                    .in_producer(site.trees)?
                    .iter()
                    .position(|own| own == classifier)?;
                Some(KotlinType::Param {
                    name: String::new(),
                    id: KotlinTypeParameterId(position as u64),
                    nullable,
                    type_annotations: Box::default(),
                })
            }
            KlibIrSymbolKind::Class => {
                let class = site.classifier_signature(&classifier.signature)?;
                let internal = format!(
                    "{}/{}",
                    class.package().segments().join("/"),
                    class.declaration().segments().join(".")
                );
                let args = arguments
                    .iter()
                    .map(|argument| match argument {
                        KlibIrTypeArgument::Type { ty, .. } => self.written(site, *ty),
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
    pub(super) fn member_id(&self, site: ClassSite<'a>, function: &KlibIrFunction) -> Option<u64> {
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
            Some(receiver) => Some(self.written(site, receiver.ty)?),
            None => None,
        };
        let parameters = function
            .regular_parameters
            .iter()
            .map(|parameter| self.written(site, parameter.ty))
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
        let own = self.own.as_ref().map_or(0, |own| own.symbols.len());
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

impl OwnFormals<'_> {
    fn in_producer(&self, producer: &KlibIrModuleTrees) -> Option<&[KlibIrSymbol]> {
        std::ptr::eq(self.producer, producer).then_some(&self.symbols)
    }
}
