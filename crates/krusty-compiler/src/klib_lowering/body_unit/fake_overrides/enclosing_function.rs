//! The mangled signature of the function a local class is declared in.
//!
//! kotlinc mangles a declaration of a local class from its parents outward. A class contributes no
//! text of its own to a signature mangle, but the function that encloses it contributes its whole
//! mangled signature, so the id of a fake override of a local class begins with that text.

use std::borrow::Cow;

use super::KlibBodyDeclineReason;
use crate::metadata::id_signature::{
    callable_mangled, class_signature, enclosing_callable_mangled, mangled_id, CallableShape,
    ClassScope, DeclarationContainer, ManglingError, Placement, SignatureType, TypeParameterShape,
    TypeView,
};
use crate::metadata::klib_ir::tree::{
    KlibIrArena, KlibIrClass, KlibIrFunction, KlibIrNullability, KlibIrType, KlibIrTypeArgument,
    KlibIrTypeId, KlibIrVariance,
};
use crate::metadata::klib_ir::{KlibIrSignature, KlibIrSymbolKind};
use crate::metadata::semantic::KotlinType;

/// A serialized type, in the form the signature mangler reads.
#[derive(Clone)]
pub(super) enum MangledType {
    Class {
        fq_name: String,
        arguments: Vec<MangledType>,
        nullable: bool,
    },
    Parameter {
        index: u32,
        nullable: bool,
    },
    In(Box<MangledType>),
    Out(Box<MangledType>),
    Star,
}

impl SignatureType for MangledType {
    /// The position of the parameter among its function's type parameters.
    type ParameterId = u32;

    fn view(&self) -> Result<TypeView<'_, Self>, ManglingError> {
        Ok(match self {
            MangledType::Class {
                fq_name,
                arguments,
                nullable,
            } => TypeView::Class {
                fq_name: Cow::Borrowed(fq_name),
                arguments: arguments.iter().collect(),
                nullable: *nullable,
            },
            MangledType::Parameter { index, nullable } => TypeView::Parameter {
                id: *index,
                nullable: *nullable,
            },
            MangledType::In(inner) => TypeView::In(inner),
            MangledType::Out(inner) => TypeView::Out(inner),
            MangledType::Star => TypeView::Star,
        })
    }
}

/// The mangled signature of the function or property accessor serialized under `signature`, as
/// written inside the mangle of a declaration `outer_containers` type-parameter containers deep
/// in it. Standing alone it must hash to the id the signature carries.
pub(super) fn enclosing_function_mangle<'a>(
    arena: &KlibIrArena,
    function: &KlibIrFunction,
    signature: &KlibIrSignature,
    outer_containers: usize,
    class_of: &dyn Fn(&KlibIrSignature) -> Option<(&'a KlibIrArena, &'a KlibIrClass)>,
) -> Result<String, KlibBodyDeclineReason> {
    let (package, declaration_segments, expected_id, mask) = match signature {
        KlibIrSignature::Public(public) => (
            public.package().segments(),
            public.declaration().segments(),
            public.member_id(),
            public.mask(),
        ),
        KlibIrSignature::Accessor(accessor) => {
            if accessor.name() != function.name {
                return Err(KlibBodyDeclineReason::SignatureMismatch(
                    "the mangled signature of a local class's enclosing accessor differs from its function name"
                        .to_owned(),
                ));
            }
            (
                accessor.property().package().segments(),
                accessor.property().declaration().segments(),
                Some(accessor.member_id()),
                accessor.property().mask(),
            )
        }
        _ => {
            return Err(unsupported(
                "a local class declared in a function with no public signature",
            ));
        }
    };
    let Some((_, enclosing_classes)) = declaration_segments.split_last() else {
        return Err(unsupported(
            "a local class declared in a function with no public signature",
        ));
    };
    let mut class_scopes: Vec<ClassScope<'_, MangledType>> =
        Vec::with_capacity(enclosing_classes.len());
    let mut path_scopes: Vec<ClassScope<'_, KotlinType>> =
        Vec::with_capacity(enclosing_classes.len());
    for class_name in enclosing_classes {
        let scope = ClassScope::<KotlinType> {
            name: class_name.as_str(),
            type_parameters: Vec::new(),
            expect: false,
        };
        let path_container = DeclarationContainer::<KotlinType> {
            package,
            classes: &path_scopes,
            native_interop_library: (mask & (1 << 2)) != 0,
        };
        let class_sig = KlibIrSignature::Public(class_signature(path_container, &scope));
        let Some((_, declared)) = class_of(&class_sig) else {
            return Err(unsupported(
                "a local class whose enclosing class the module does not serialize",
            ));
        };
        if !declared.type_parameters.is_empty() {
            return Err(unsupported(
                "a local class declared in a member of a generic class",
            ));
        }
        path_scopes.push(scope);
        class_scopes.push(ClassScope {
            name: class_name.as_str(),
            type_parameters: Vec::new(),
            expect: false,
        });
    }
    let placement = if !enclosing_classes.is_empty() && function.dispatch_receiver.is_none() {
        Placement::Static
    } else {
        Placement::Ordinary
    };
    let owned = OwnedShape::new(arena, function, &Bindings::default())?;
    let shape = owned.shape(&function.name, placement);
    let container = DeclarationContainer {
        package,
        classes: &class_scopes,
        native_interop_library: false,
    };
    let standalone = callable_mangled(container, &shape).map_err(|_| {
        unsupported("a local class declared in a function whose signature has no mangle")
    })?;
    if expected_id != Some(mangled_id(&standalone)) {
        return Err(KlibBodyDeclineReason::SignatureMismatch(
            "the mangled signature of a local class's enclosing function differs from its serialized identity"
                .to_owned(),
        ));
    }
    enclosing_callable_mangled(&shape, outer_containers).map_err(|_| {
        unsupported("a local class declared in a function whose signature has no mangle")
    })
}

/// The parts of a serialized function the signature mangler reads, owned so a [`CallableShape`]
/// can borrow them.
struct OwnedShape {
    contexts: Vec<MangledType>,
    receiver: Option<MangledType>,
    parameters: Vec<MangledType>,
    vararg: Option<usize>,
    bounds: Vec<Vec<MangledType>>,
}

impl OwnedShape {
    fn new(
        arena: &KlibIrArena,
        function: &KlibIrFunction,
        bound: &Bindings,
    ) -> Result<Self, KlibBodyDeclineReason> {
        let types = ParameterScope {
            own: &function.type_parameters,
            bound,
        };
        let convert = |ty: KlibIrTypeId| model(arena, ty, &types);
        let contexts = function
            .context_parameters
            .iter()
            .map(|parameter| convert(parameter.ty))
            .collect::<Result<Vec<_>, _>>()?;
        let receiver = function
            .extension_receiver
            .as_ref()
            .map(|parameter| convert(parameter.ty))
            .transpose()?;
        let mut vararg = None;
        let mut parameters = Vec::new();
        for (index, parameter) in function.regular_parameters.iter().enumerate() {
            if parameter.vararg_element_type.is_some() {
                vararg = Some(index);
            }
            parameters.push(convert(parameter.ty)?);
        }
        let bounds = function
            .type_parameters
            .iter()
            .map(|parameter| {
                parameter
                    .supertypes
                    .iter()
                    .map(|&bound| convert(bound))
                    .collect::<Result<Vec<_>, _>>()
            })
            .collect::<Result<Vec<_>, _>>()?;
        Ok(Self {
            contexts,
            receiver,
            parameters,
            vararg,
            bounds,
        })
    }

    fn shape<'a>(
        &'a self,
        name: &'a str,
        placement: Placement<'a>,
    ) -> CallableShape<'a, MangledType> {
        CallableShape {
            name,
            contexts: self.contexts.iter().collect(),
            receiver: self.receiver.as_ref(),
            params: self.parameters.iter().collect(),
            vararg: self.vararg,
            type_parameters: self
                .bounds
                .iter()
                .enumerate()
                .map(|(index, bounds)| TypeParameterShape {
                    id: index as u32,
                    bounds: bounds.iter().collect(),
                })
                .collect(),
            expect: false,
            placement,
        }
    }
}

/// The mangled signature of a function declared in a local class, as written inside the mangle of a
/// declaration `outer_containers` type-parameter containers deep in it. A local function has no
/// public signature to check it against: kotlinc writes only the function's own text, the classes
/// around it contributing none.
pub(super) fn local_function_mangle(
    arena: &KlibIrArena,
    function: &KlibIrFunction,
    outer_containers: usize,
) -> Result<String, KlibBodyDeclineReason> {
    let owned = OwnedShape::new(arena, function, &Bindings::default())?;
    let shape = owned.shape(&function.name, Placement::Ordinary);
    enclosing_callable_mangled(&shape, outer_containers).map_err(|_| {
        unsupported("a local class declared in a function whose signature has no mangle")
    })
}

/// The mangled signature of an inherited member function `function` as written inside the mangle
/// of a fake override of a local class. `bound` gives the types the type parameters of the declaring
/// class stand for, and `outer` the number of type parameters of each declaration around the fake
/// override, innermost first.
pub(super) fn member_mangled(
    arena: &KlibIrArena,
    function: &KlibIrFunction,
    bound: &Bindings,
    outer: &[usize],
) -> Result<String, KlibBodyDeclineReason> {
    let owned = OwnedShape::new(arena, function, bound)?;
    let shape = owned.shape(&function.name, Placement::Ordinary);
    // The mangler reads the scopes innermost first, and takes them outermost first.
    let classes = outer
        .iter()
        .enumerate()
        .rev()
        .map(|(position, &count)| ClassScope::<MangledType> {
            name: "",
            type_parameters: (0..count)
                .map(|index| TypeParameterShape {
                    id: outer_parameter_id(position + 1, index),
                    bounds: Vec::new(),
                })
                .collect(),
            expect: false,
        })
        .collect::<Vec<_>>();
    let container = DeclarationContainer {
        package: &[],
        classes: &classes,
        native_interop_library: false,
    };
    callable_mangled(container, &shape).map_err(|_| {
        unsupported("a fake override of a member function whose signature has no mangle")
    })
}

/// The mangled signature of the setter of property `name` as written inside the mangle of a fake
/// override of a local class.
pub(super) fn setter_mangled(
    arena: &KlibIrArena,
    name: &str,
    setter: &KlibIrFunction,
) -> Result<String, KlibBodyDeclineReason> {
    if setter.extension_receiver.is_some()
        || !setter.context_parameters.is_empty()
        || !setter.type_parameters.is_empty()
    {
        return Err(unsupported(
            "a fake override of a property setter with a receiver or type parameters",
        ));
    }
    let [parameter] = setter.regular_parameters.as_slice() else {
        return Err(KlibBodyDeclineReason::SignatureMismatch(
            "a property setter does not take one value parameter".to_owned(),
        ));
    };
    let none = Bindings::default();
    let empty = ParameterScope {
        own: &[],
        bound: &none,
    };
    let value = model(arena, parameter.ty, &empty)?;
    let property = crate::metadata::id_signature::PropertyShape {
        name,
        contexts: Vec::new(),
        receiver: None,
        type_parameters: Vec::new(),
        expect: false,
        placement: Placement::Ordinary,
    };
    let container = DeclarationContainer {
        package: &[],
        classes: &[],
        native_interop_library: false,
    };
    crate::metadata::id_signature::accessor_mangled(
        container,
        &property,
        crate::metadata::id_signature::Accessor::Setter { value: &value },
    )
    .map(|(_, mangled)| mangled)
    .map_err(|_| unsupported("a fake override of a setter whose value type has no mangle"))
}

/// The type parameters a serialized type may name: the function's own, which the mangler reads as
/// positions in container zero, and those of declarations around it, which a caller binds to the
/// types they stand for.
struct ParameterScope<'a> {
    own: &'a [crate::metadata::klib_ir::tree::KlibIrTypeParameter],
    bound: &'a Bindings,
}

/// Types standing for the type parameters of the declarations around a function.
pub(super) type Bindings = crate::fx_hash::HashMap<KlibIrSignature, MangledType>;

impl ParameterScope<'_> {
    fn index_of(&self, signature: &KlibIrSignature) -> Option<u32> {
        self.own
            .iter()
            .position(|parameter| parameter.base.symbol.signature == *signature)
            .map(|index| index as u32)
    }
}

/// The id the mangler reads for the type parameter at `index` of the outer type-parameter container
/// `container`, counted from the function (container zero) outward.
pub(super) fn outer_parameter_id(container: usize, index: usize) -> u32 {
    ((container << 16) | index) as u32
}

impl MangledType {
    /// The type parameter the mangler reads under `id`.
    pub(super) fn outer_parameter(id: u32) -> Self {
        MangledType::Parameter {
            index: id,
            nullable: false,
        }
    }

    /// This type, marked nullable when `nullable` is set.
    fn nullable_if(mut self, nullable: bool) -> Self {
        if nullable {
            match &mut self {
                MangledType::Class { nullable, .. } | MangledType::Parameter { nullable, .. } => {
                    *nullable = true;
                }
                MangledType::In(_) | MangledType::Out(_) | MangledType::Star => {}
            }
        }
        self
    }
}

/// The type a supertype argument stands for, as seen from the class that names it.
pub(super) fn model_argument(
    arena: &KlibIrArena,
    argument: &KlibIrTypeArgument,
    bound: &Bindings,
) -> Result<MangledType, KlibBodyDeclineReason> {
    match argument {
        KlibIrTypeArgument::Type {
            variance: KlibIrVariance::Invariant,
            ty,
        } => model(arena, *ty, &ParameterScope { own: &[], bound }),
        _ => Err(unsupported(
            "a local class whose supertype has a projected argument",
        )),
    }
}

fn model(
    arena: &KlibIrArena,
    ty: KlibIrTypeId,
    parameters: &ParameterScope<'_>,
) -> Result<MangledType, KlibBodyDeclineReason> {
    let KlibIrType::Simple {
        classifier,
        nullability,
        arguments,
        ..
    } = arena.ty(ty)
    else {
        return Err(unsupported(
            "a local class declared in a function with a dynamic, error or definitely non-null type",
        ));
    };
    // A class type is serialized as definitely not null when it is not marked nullable; for a type
    // parameter that nullability is the intersection `T & Any`, which the mangler models apart.
    let nullable = match (classifier.kind, nullability) {
        (_, KlibIrNullability::MarkedNullable) => true,
        (KlibIrSymbolKind::TypeParameter, KlibIrNullability::DefinitelyNotNull) => {
            return Err(unsupported(
                "a local class declared in a function with a definitely non-null type parameter",
            ))
        }
        _ => false,
    };
    match classifier.kind {
        KlibIrSymbolKind::TypeParameter => {
            if let Some(index) = parameters.index_of(&classifier.signature) {
                return Ok(MangledType::Parameter { index, nullable });
            }
            parameters
                .bound
                .get(&classifier.signature)
                .map(|bound| bound.clone().nullable_if(nullable))
                .ok_or(unsupported(
                    "a local class declared in a function whose type names a type parameter of another declaration",
                ))
        }
        KlibIrSymbolKind::Class => {
            let KlibIrSignature::Public(public) = &classifier.signature else {
                return Err(unsupported(
                    "a local class declared in a function whose type names a local class",
                ));
            };
            let fq_name = public
                .package()
                .segments()
                .iter()
                .chain(public.declaration().segments())
                .map(String::as_str)
                .collect::<Vec<_>>()
                .join(".");
            let arguments = arguments
                .iter()
                .map(|argument| match argument {
                    KlibIrTypeArgument::Star => Ok(MangledType::Star),
                    KlibIrTypeArgument::Type { variance, ty } => {
                        let inner = model(arena, *ty, parameters)?;
                        Ok(match variance {
                            KlibIrVariance::Invariant => inner,
                            KlibIrVariance::In => MangledType::In(Box::new(inner)),
                            KlibIrVariance::Out => MangledType::Out(Box::new(inner)),
                        })
                    }
                })
                .collect::<Result<Vec<_>, KlibBodyDeclineReason>>()?;
            Ok(MangledType::Class {
                fq_name,
                arguments,
                nullable,
            })
        }
        _ => Err(unsupported(
            "a local class declared in a function whose type names a declaration that is no classifier",
        )),
    }
}

fn unsupported(reason: &'static str) -> KlibBodyDeclineReason {
    KlibBodyDeclineReason::UnsupportedOperation(reason)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::metadata::id_signature::{class_signature, ClassScope, DeclarationContainer};
    use crate::metadata::klib_ir::tree::{KlibIrDeclarationBase, KlibIrParameter};
    use crate::metadata::klib_ir::KlibIrSymbol;
    use crate::metadata::semantic::KotlinType;

    fn boolean_type(arena: &mut KlibIrArena) -> KlibIrTypeId {
        let container = DeclarationContainer::<KotlinType> {
            package: &[String::from("kotlin")],
            classes: &[],
            native_interop_library: false,
        };
        let bool_sig = class_signature(
            container,
            &ClassScope {
                name: "Boolean",
                type_parameters: Vec::new(),
                expect: false,
            },
        );
        arena.push_type(KlibIrType::Simple {
            classifier: KlibIrSymbol {
                kind: KlibIrSymbolKind::Class,
                signature: KlibIrSignature::Public(bool_sig),
            },
            nullability: KlibIrNullability::DefinitelyNotNull,
            arguments: Vec::new(),
            annotations: Vec::new(),
            abbreviation: None,
        })
    }

    fn one_bool_param_function(
        arena: &mut KlibIrArena,
        name: &str,
        param_name: &str,
    ) -> KlibIrFunction {
        let bool_ty = boolean_type(arena);
        let base = KlibIrDeclarationBase {
            symbol: KlibIrSymbol {
                kind: KlibIrSymbolKind::Function,
                signature: KlibIrSignature::FileLocal { file: 0, slot: 1 },
            },
            origin: String::new(),
            flags: 0,
            annotations: Vec::new(),
        };
        KlibIrFunction {
            base: base.clone(),
            name: String::from(name),
            constructor: false,
            dispatch_receiver: None,
            context_parameters: Vec::new(),
            extension_receiver: None,
            regular_parameters: vec![KlibIrParameter {
                base,
                name: String::from(param_name),
                ty: bool_ty,
                vararg_element_type: None,
                default_value: None,
            }],
            type_parameters: Vec::new(),
            return_type: bool_ty,
            overridden: Vec::new(),
            companion_extension_class: None,
            prepared_inline_file: None,
            body: None,
        }
    }

    #[test]
    fn member_and_setter_mangles_match_kotlinc_signatures() {
        let mut arena = KlibIrArena::default();
        let set_negative = one_bool_param_function(&mut arena, "setNegative", "value");
        assert_eq!(
            member_mangled(&arena, &set_negative, &Bindings::default(), &[]).unwrap(),
            "setNegative(kotlin.Boolean){}"
        );
        let setter = one_bool_param_function(&mut arena, "<set-alt>", "<set-?>");
        assert_eq!(
            setter_mangled(&arena, "alt", &setter).unwrap(),
            "<set-alt>(kotlin.Boolean){}"
        );
    }
}
