//! The declared types of the headers hosted status transformers are shown, read from what signature
//! resolution recorded. kotlinc's status phase runs before types are inferred, so a declaration the
//! source gives no type sends none.

use crate::fir::{
    DeclarationFlags, DeclarationId, DeclarationKind, DeclarationStub, HeaderDeclarationKind,
    HeaderParameter, HeaderResultType, HeaderTypeParameterRange, LookupNameId,
};
use crate::fx_hash::HashMap;
use crate::plugin_ir::types::{class_name, identity, TypeParameters};
use crate::types::{type_parameter_source_name, Ty, TyParamName, TypeName, TypeVariance};
use krusty_plugin_api::fir::{
    AnnotationHeader, CapturedTypeParameter, MemberHeader, ParameterHeader, TypeParameterHeader,
    Variance,
};
use krusty_plugin_api::ir::{Classifier, TypeArgument, TypeIdentity};

use super::super::streaming_signature_bridge::stable_function_signature;
use super::super::SymbolTable;
use super::Declarations;

/// The classes a type may name the type parameters of, innermost first.
struct Enclosing {
    classes: Vec<(TypeName, Vec<String>)>,
    admitting_null: Vec<String>,
}

impl Enclosing {
    fn borrowed(&self) -> Vec<(TypeName, &[String])> {
        self.classes
            .iter()
            .map(|(name, parameters)| (*name, parameters.as_slice()))
            .collect()
    }
}

/// A callable or property as signature resolution typed it.
struct DeclaredTypes {
    formals: Vec<TyParamName>,
    /// Parallel to `formals`; an empty slot is the implicit `Any?`.
    bounds: Vec<Vec<Ty>>,
    receiver: Option<Ty>,
    /// The context parameters, then the value parameters.
    parameters: Vec<Ty>,
    context_count: usize,
    result: Ty,
}

/// The type parameters of each property that has any, by its declaration: only an extension
/// property or a property with context parameters does. Read once, since every property asks.
pub(super) struct PropertyTypeParameters(HashMap<DeclarationId, (Vec<TyParamName>, Vec<Vec<Ty>>)>);

impl PropertyTypeParameters {
    pub(super) fn read(table: &SymbolTable) -> Self {
        let single = |formals: &[TyParamName], bounds: &[Ty]| {
            (
                formals.to_vec(),
                bounds.iter().map(|bound| vec![*bound]).collect(),
            )
        };
        let extensions = table.ext_props.values().flatten().map(|property| {
            (
                property.stable_declaration,
                single(&property.formals, &property.formal_bounds),
            )
        });
        let top_level = table.source_props.values().map(|property| {
            (
                property.stable_declaration,
                single(&property.formals, &property.formal_bounds),
            )
        });
        let members = table
            .class_declarations()
            .flat_map(|class| class.member_ext_props.values().flatten())
            .map(|property| {
                (
                    property.stable_declaration(),
                    (property.type_params.clone(), property.formal_bounds.clone()),
                )
            });
        Self(
            extensions
                .chain(top_level)
                .chain(members)
                .filter_map(|(declaration, parameters)| Some((declaration?, parameters)))
                .collect(),
        )
    }
}

#[derive(Default)]
pub(super) struct ClassTypes {
    pub(super) type_parameters: Vec<TypeParameterHeader>,
    pub(super) captured_type_parameters: Vec<CapturedTypeParameter>,
    pub(super) supertypes: Vec<TypeIdentity>,
}

impl Declarations<'_> {
    /// The classes enclosing a declaration whose innermost class is `owner`, with the type
    /// parameters each one's types number: its own, then those it captures from functions.
    fn enclosing(&self, owner: Option<DeclarationId>) -> Enclosing {
        let mut classes: Vec<(TypeName, Vec<String>)> = Vec::new();
        let mut captures = Vec::new();
        let mut admitting_null = Vec::new();
        let mut next = owner;
        while let Some(declaration) = next {
            next = self
                .headers
                .declarations
                .anchor(declaration)
                .and_then(|anchor| anchor.owner);
            let Some(&name) = self.classifier_types.get(&declaration) else {
                continue;
            };
            let Some(class) = self.table.class_with_declaration(name, declaration) else {
                continue;
            };
            for formals in [&class.type_parameters, &class.captured_type_parameters] {
                admitting_null.extend(
                    formals
                        .type_params()
                        .iter()
                        .zip(formals.type_param_bounds())
                        .filter(|(_, bound)| bound.upper_bound_admits_null())
                        .map(|(name, _)| name.clone()),
                );
            }
            classes.push((name, class.type_parameters.type_params().clone()));
            captures.push(class.captured_type_parameters.type_params());
        }
        for position in 0..classes.len() {
            let foreign: Vec<String> = captures[position]
                .iter()
                .filter(|name| !classes.iter().any(|(_, own)| own.contains(name)))
                .cloned()
                .collect();
            classes[position].1.extend(foreign);
        }
        Enclosing {
            classes,
            admitting_null,
        }
    }

    /// The type parameters and supertypes of the class `stub` declares.
    pub(super) fn class_types(
        &self,
        stub: &DeclarationStub,
        classifier: TypeName,
    ) -> Result<ClassTypes, String> {
        let Some(class) = self.table.class_with_declaration(classifier, stub.id) else {
            return Ok(ClassTypes::default());
        };
        let enclosing = self.enclosing(Some(stub.id));
        let classes = enclosing.borrowed();
        let parameters = TypeParameters {
            callable: &[],
            classes: &classes,
            admitting_null: &enclosing.admitting_null,
        };
        let own = &class.type_parameters;
        let type_parameters = own
            .type_params()
            .iter()
            .enumerate()
            .map(|(ordinal, name)| {
                let extra = class.type_parameter_extra_bounds.get(ordinal);
                Ok(TypeParameterHeader {
                    name: type_parameter_source_name(name).to_string(),
                    variance: variance(own.type_param_variances()[ordinal]),
                    reified: false,
                    bounds: own
                        .type_param_bounds()
                        .get(ordinal)
                        .into_iter()
                        .chain(extra.into_iter().flatten())
                        .map(|bound| identity(*bound, parameters))
                        .collect::<Result<_, _>>()?,
                })
            })
            .collect::<Result<_, String>>()?;
        let captured = &class.captured_type_parameters;
        let captured_type_parameters = captured
            .type_params()
            .iter()
            .enumerate()
            .map(|(ordinal, name)| {
                let of_class = classes.iter().skip(1).find_map(|(owner, formals)| {
                    let index = formals.iter().position(|formal| formal == name)?;
                    Some(CapturedTypeParameter::Class {
                        owner: class_name(*owner),
                        index: index as u32,
                    })
                });
                if let Some(of_class) = of_class {
                    return Ok(of_class);
                }
                Ok(CapturedTypeParameter::Callable(TypeParameterHeader {
                    name: type_parameter_source_name(name).to_string(),
                    variance: Variance::Invariant,
                    reified: false,
                    bounds: captured
                        .type_param_bounds()
                        .get(ordinal)
                        .map(|bound| identity(*bound, parameters))
                        .into_iter()
                        .collect::<Result<_, _>>()?,
                }))
            })
            .collect::<Result<_, String>>()?;
        let superclass = class
            .super_internal
            .map(|name| Ty::obj_args_name(name, &class.super_type_args));
        let interfaces = class.interfaces.iter().enumerate().map(|(ordinal, name)| {
            let arguments = class
                .interface_type_args
                .get(ordinal)
                .map_or(&[][..], Vec::as_slice);
            Ty::obj_args_name(name, arguments)
        });
        let supertypes = superclass
            .into_iter()
            .chain(interfaces)
            .map(|supertype| identity(supertype, parameters))
            .collect::<Result<_, _>>()?;
        Ok(ClassTypes {
            type_parameters,
            captured_type_parameters,
            supertypes,
        })
    }

    /// Fills `header`'s types with those `stub` declares.
    pub(super) fn member_types(
        &self,
        stub: &DeclarationStub,
        header: &mut MemberHeader,
        generics: &PropertyTypeParameters,
    ) -> Result<(), String> {
        if stub.flags.has(DeclarationFlags::COMPILER_GENERATED) {
            return Ok(());
        }
        let Some(declaration) = self.headers.syntax.declaration(stub.id) else {
            return Ok(());
        };
        let (packed, type_parameters, explicit) = match declaration.kind {
            HeaderDeclarationKind::Callable {
                parameters,
                type_parameters,
                result,
                ..
            } => (
                self.headers.syntax.parameters(parameters),
                type_parameters,
                result != HeaderResultType::Inferred,
            ),
            HeaderDeclarationKind::Property {
                context_parameters,
                type_parameters,
                declared_type,
                getter_type,
                ..
            } => (
                self.headers.syntax.parameters(context_parameters),
                type_parameters,
                declared_type.is_some() || getter_type.is_some(),
            ),
            HeaderDeclarationKind::Constructor {
                context_parameters,
                parameters,
            } => {
                if !self
                    .headers
                    .syntax
                    .parameters(context_parameters)
                    .is_empty()
                {
                    return Err("a constructor with context parameters".into());
                }
                (
                    self.headers.syntax.parameters(parameters),
                    HeaderTypeParameterRange::default(),
                    false,
                )
            }
            HeaderDeclarationKind::Classifier { .. } | HeaderDeclarationKind::TypeAlias { .. } => {
                return Ok(())
            }
        };
        let owner = self
            .headers
            .declarations
            .anchor(stub.id)
            .and_then(|anchor| anchor.owner);
        let enclosing = self.enclosing(owner);
        let classes = enclosing.borrowed();
        let declared = self
            .declared_types(stub, generics)
            .ok_or_else(|| "a declaration without a resolved signature".to_string())?;
        if packed.len() != declared.parameters.len() {
            return Err("a declaration whose parameters were not all resolved".into());
        }
        let mut admitting_null = enclosing.admitting_null.clone();
        for (ordinal, formal) in declared.formals.iter().enumerate() {
            let bounds = declared.bounds.get(ordinal).map_or(&[][..], Vec::as_slice);
            if bounds.iter().all(|bound| bound.upper_bound_admits_null()) {
                admitting_null.push(formal.as_str().to_string());
            }
        }
        let parameters = TypeParameters {
            callable: &declared.formals,
            classes: &classes,
            admitting_null: &admitting_null,
        };
        header.type_parameters = self
            .headers
            .syntax
            .type_parameters(type_parameters)
            .iter()
            .enumerate()
            .map(|(ordinal, parameter)| {
                Ok(TypeParameterHeader {
                    name: self.spelling(parameter.name),
                    variance: Variance::Invariant,
                    reified: parameter.flags.is_reified(),
                    bounds: declared
                        .bounds
                        .get(ordinal)
                        .into_iter()
                        .flatten()
                        .map(|bound| identity(*bound, parameters))
                        .collect::<Result<_, _>>()?,
                })
            })
            .collect::<Result<_, String>>()?;
        let mut sent = packed
            .iter()
            .zip(&declared.parameters)
            .map(|(parameter, ty)| Ok(self.parameter(stub, parameter, identity(*ty, parameters)?)))
            .collect::<Result<Vec<_>, String>>()?;
        header.parameters = sent.split_off(declared.context_count);
        header.context_parameters = sent;
        header.receiver = declared
            .receiver
            .map(|receiver| identity(receiver, parameters))
            .transpose()?;
        header.ty = explicit
            .then(|| identity(declared.result, parameters))
            .transpose()?;
        Ok(())
    }

    fn parameter(
        &self,
        stub: &DeclarationStub,
        parameter: &HeaderParameter,
        ty: TypeIdentity,
    ) -> ParameterHeader {
        let annotations = self
            .headers
            .syntax
            .type_operands(parameter.annotations)
            .iter()
            .filter_map(|annotation| {
                let span = self.headers.syntax.ty(*annotation)?.span;
                let key = (stub.source.raw(), span.lo, span.hi);
                let bound = self.table.resolved_annotations.get(&key)?;
                Some(AnnotationHeader::bare(class_name(bound.classifier)))
            })
            .collect();
        let vararg = parameter.flags.is_vararg();
        ParameterHeader {
            ty: if vararg { projected_array(ty) } else { ty },
            name: self.spelling(parameter.name),
            vararg,
            has_default: parameter.flags.has_default(),
            annotations,
        }
    }

    fn spelling(&self, name: LookupNameId) -> String {
        self.headers
            .lookup_names
            .get(name)
            .unwrap_or_default()
            .to_string()
    }

    /// What signature resolution recorded for `stub`.
    fn declared_types(
        &self,
        stub: &DeclarationStub,
        generics: &PropertyTypeParameters,
    ) -> Option<DeclaredTypes> {
        if self.in_enum_entry_body(stub.id) {
            return self.enum_entry_member_types(stub.id);
        }
        match stub.kind {
            DeclarationKind::Function => {
                let (signature, receiver) = stable_function_signature(
                    self.table,
                    self.headers,
                    self.classifier_types,
                    stub.id,
                )?;
                let generic = signature.generic_sig.as_ref();
                Some(DeclaredTypes {
                    formals: generic.map_or_else(Vec::new, |generic| generic.formals.clone()),
                    bounds: generic.map_or_else(Vec::new, |generic| generic.formal_bounds.clone()),
                    receiver: generic.and_then(|generic| generic.receiver).or(receiver),
                    parameters: generic.map_or_else(
                        || signature.params.clone(),
                        |generic| generic.params.clone(),
                    ),
                    context_count: signature.context_count,
                    result: generic.map_or(signature.ret, |generic| generic.ret),
                })
            }
            DeclarationKind::Property => {
                let (parameters, result, receiver) = self.members.property(stub.id)?;
                let (formals, bounds) = generics.0.get(&stub.id).cloned().unwrap_or_default();
                Some(DeclaredTypes {
                    formals,
                    bounds,
                    receiver,
                    context_count: parameters.len(),
                    parameters,
                    result,
                })
            }
            DeclarationKind::Constructor => {
                let (parameters, result, receiver) = self.members.constructor(stub.id)?;
                Some(DeclaredTypes {
                    formals: Vec::new(),
                    bounds: Vec::new(),
                    receiver,
                    context_count: 0,
                    parameters,
                    result,
                })
            }
            DeclarationKind::Classifier
            | DeclarationKind::EnumEntry
            | DeclarationKind::TypeAlias
            | DeclarationKind::Accessor
            | DeclarationKind::Initializer => None,
        }
    }

    fn in_enum_entry_body(&self, declaration: DeclarationId) -> bool {
        self.headers
            .declarations
            .anchor(declaration)
            .and_then(|anchor| anchor.owner)
            .and_then(|owner| self.headers.stub(owner))
            .is_some_and(|owner| owner.kind == DeclarationKind::EnumEntry)
    }

    /// A member of an enum entry's body is in no class table; signature solving alone types it.
    /// It records no type parameters, so a generic one is refused.
    fn enum_entry_member_types(&self, declaration: DeclarationId) -> Option<DeclaredTypes> {
        let signature = self.index.signature(declaration)?;
        let generic = match self.headers.syntax.declaration(declaration)?.kind {
            HeaderDeclarationKind::Callable {
                type_parameters, ..
            }
            | HeaderDeclarationKind::Property {
                type_parameters, ..
            } => !self
                .headers
                .syntax
                .type_parameters(type_parameters)
                .is_empty(),
            _ => false,
        };
        if generic {
            return None;
        }
        let parameters: Vec<Ty> = signature.parameters.iter().map(|ty| ty.get()).collect();
        let context_count = match self.headers.syntax.declaration(declaration)?.kind {
            HeaderDeclarationKind::Callable { context_count, .. } => context_count as usize,
            HeaderDeclarationKind::Property {
                context_parameters, ..
            } => self.headers.syntax.parameters(context_parameters).len(),
            _ => 0,
        };
        Some(DeclaredTypes {
            formals: Vec::new(),
            bounds: Vec::new(),
            receiver: self
                .receivers
                .get(&declaration)
                .map(|receiver| receiver.get()),
            context_count,
            parameters,
            result: signature.result.get(),
        })
    }
}

/// kotlinc's type of a `vararg` parameter: an array of references is projected `out`.
fn projected_array(mut ty: TypeIdentity) -> TypeIdentity {
    if let Classifier::Class { arguments, .. } = &mut ty.classifier {
        for argument in arguments {
            if let TypeArgument::Invariant(element) = argument {
                *argument = TypeArgument::Out(element.clone());
            }
        }
    }
    ty
}

fn variance(variance: TypeVariance) -> Variance {
    match variance {
        TypeVariance::Invariant => Variance::Invariant,
        TypeVariance::In => Variance::In,
        TypeVariance::Out => Variance::Out,
    }
}
