//! Type parameters a serialized body names but none of its declarations declares.
//!
//! A compiler plugin may write a type that names another public declaration's own type parameter.
//! Kotlin 2.2.0's atomicfu Native transformation did so wherever it built a type from a
//! declaration it never substituted: kotlinx-coroutines 1.11.0 types an `atomicArrayOfNulls`
//! field `AtomicArray<T>` with `kotlin.concurrent.AtomicArray`'s own `T`, and the
//! `arrayOfNulls<Any?>` call that fills it `Array<T?>` with `kotlin.arrayOfNulls`'s own `T`.
//! kotlinc-native links such a symbol to that declaration like any other and never substitutes
//! it; its backend reads every type through its erasure, so such a type parameter means nothing
//! but its declared bound erased. It is read as that erasure here: the field above is an
//! `AtomicArray<Any?>`, the type Kotlin 2.4.21's transformation writes for it.

use std::sync::{Mutex, OnceLock};

use super::decline::KlibBodyDeclineReason;
use super::klib_types::{semantic_type, KlibTypeParameters};
use crate::fx_hash::HashMap;
use crate::klib_libraries::KlibDeclarationBodies;
use crate::metadata::id_signature::KlibPublicIdSignature;
use crate::metadata::klib_ir::tree::{KlibIrArena, KlibIrTypeParameter};
use crate::metadata::klib_ir::{KlibIrSignature, KlibIrSymbol, KlibIrSymbolKind};
use crate::types::Ty;

/// The formal identity minted for each (declaration, ordinal), as a provider mints one per
/// declaration. It only reads the declaration's bounds, which may name its formals.
type MintedFormals = HashMap<(KlibPublicIdSignature, u32), &'static str>;

static FOREIGN_FORMALS: OnceLock<Mutex<MintedFormals>> = OnceLock::new();

/// `types` with every type parameter the types of `arena` name that no declaration of `arena`
/// declares and `types` leaves unbound, bound to its erasure as its public class or function, or
/// the compiler's function class, declares it. A type parameter of another declaration, or one whose bounds name a formal of an
/// enclosing declaration, is left unbound, so its first use still declines.
pub(super) fn bind(
    types: &mut KlibTypeParameters,
    arena: &KlibIrArena,
    bodies: &KlibDeclarationBodies,
    module: &str,
) -> Result<(), KlibBodyDeclineReason> {
    for signature in arena.classifier_signatures_in_types() {
        let KlibIrSignature::TypeParameter { owner, index } = signature else {
            continue;
        };
        let symbol = type_parameter(owner, *index);
        if types.binds(&symbol) || arena.declares_type_parameter(&symbol) {
            continue;
        }
        let erasure = match bodies.public_type_parameters(module, owner) {
            Some((owner_arena, parameters)) => {
                serialized_erasure(owner, *index, owner_arena, parameters)?
            }
            None => function_class_erasure(owner, *index),
        };
        let Some(erasure) = erasure else {
            continue;
        };
        if !types.bind_erasure(&symbol, erasure) {
            return Err(KlibBodyDeclineReason::SignatureMismatch(
                "a type parameter is bound twice".to_owned(),
            ));
        }
    }
    Ok(())
}

/// The erasure of the type parameter `index` of `owner`, whose serialized type parameters are
/// `parameters`. `None` when it has no such parameter or its bounds name a formal of an
/// enclosing declaration.
fn serialized_erasure(
    owner: &KlibPublicIdSignature,
    index: u32,
    owner_arena: &KlibIrArena,
    parameters: &[KlibIrTypeParameter],
) -> Result<Option<Ty>, KlibBodyDeclineReason> {
    let Some(ordinal) = usize::try_from(index)
        .ok()
        .filter(|&ordinal| ordinal < parameters.len())
    else {
        return Ok(None);
    };
    // The bounds are read with every formal of the owner in scope, so an F-bound such as
    // `Enum`'s `E : Enum<E>` reads and erases to `Enum<*>`.
    let mut scope = KlibTypeParameters::default();
    let mut formals = Vec::with_capacity(parameters.len());
    for (position, parameter) in (0u32..).zip(parameters) {
        if parameter.base.symbol != type_parameter(owner, position) {
            return Err(KlibBodyDeclineReason::SignatureMismatch(
                "a type parameter is serialized under another identity".to_owned(),
            ));
        }
        let name = *FOREIGN_FORMALS
            .get_or_init(|| Mutex::new(HashMap::default()))
            .lock()
            .unwrap()
            .entry((owner.clone(), position))
            .or_insert_with(|| crate::types::metadata_type_parameter(&parameter.name));
        scope.bind(
            &parameter.base.symbol,
            Ty::ty_param(name, Ty::nullable(Ty::obj("kotlin/Any"))),
        );
        formals.push(name.to_owned());
    }
    let Ok(bounds) = parameters
        .iter()
        .map(|parameter| {
            parameter
                .supertypes
                .iter()
                .map(|bound| semantic_type(owner_arena, &scope, *bound))
                .collect::<Result<Vec<_>, _>>()
        })
        .collect::<Result<Vec<_>, _>>()
    else {
        return Ok(None);
    };
    Ok(Some(
        crate::types::formal_erasures(&formals, &bounds)[ordinal],
    ))
}

/// The erasure of the type parameter `index` of `owner` when it is a function class, which the
/// compiler declares rather than a library: `kotlin.Function1`'s `P1` and `R` are unbounded.
fn function_class_erasure(owner: &KlibPublicIdSignature, index: u32) -> Option<Ty> {
    let function = crate::libraries::function_classifiers::classifier(
        super::klib_types::classifier_name(owner).ok()?,
    )?;
    let declaration = crate::libraries::function_classifiers::synthetic(function);
    let parameters = &declaration.type_parameters;
    crate::types::formal_erasures(&parameters.type_params, &parameters.type_param_bounds)
        .get(usize::try_from(index).ok()?)
        .copied()
}

fn type_parameter(owner: &KlibPublicIdSignature, index: u32) -> KlibIrSymbol {
    KlibIrSymbol {
        kind: KlibIrSymbolKind::TypeParameter,
        signature: KlibIrSignature::TypeParameter {
            owner: owner.clone(),
            index,
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::metadata::klib_ir::tree::{
        KlibIrClass, KlibIrDeclarationBase, KlibIrFunction, KlibIrMember, KlibIrNullability,
        KlibIrType, KlibIrTypeArgument, KlibIrTypeId, KlibIrVariance,
    };
    use crate::metadata::klib_ir::{KlibIrDeclarationTree, KlibIrModuleTrees};

    fn atomic_array() -> KlibPublicIdSignature {
        KlibPublicIdSignature::classifier(crate::types::type_name("kotlin/concurrent/AtomicArray"))
    }

    fn base(symbol: KlibIrSymbol) -> KlibIrDeclarationBase {
        KlibIrDeclarationBase {
            symbol,
            origin: "DEFINED".to_owned(),
            flags: 0,
            annotations: Vec::new(),
        }
    }

    fn parameter(owner: KlibPublicIdSignature, index: u32) -> KlibIrSymbol {
        KlibIrSymbol {
            kind: KlibIrSymbolKind::TypeParameter,
            signature: KlibIrSignature::TypeParameter { owner, index },
        }
    }

    fn simple(
        arena: &mut KlibIrArena,
        classifier: KlibIrSymbol,
        arguments: Vec<KlibIrTypeArgument>,
    ) -> KlibIrTypeId {
        arena.push_type(KlibIrType::Simple {
            classifier,
            nullability: KlibIrNullability::NotSpecified,
            arguments,
            annotations: Vec::new(),
            abbreviation: None,
        })
    }

    /// The stdlib declaring `class AtomicArray<T>`, with no other member.
    fn stdlib() -> KlibDeclarationBodies {
        library(atomic_array(), "AtomicArray", false)
    }

    /// A library declaring only the class `owner` with one type parameter `T`, bounded by
    /// `owner<T>` when `self_bounded`.
    fn library(
        owner: KlibPublicIdSignature,
        name: &str,
        self_bounded: bool,
    ) -> KlibDeclarationBodies {
        let mut arena = KlibIrArena::default();
        let supertypes = if self_bounded {
            let argument = simple(&mut arena, parameter(owner.clone(), 0), Vec::new());
            let class = KlibIrSymbol {
                kind: KlibIrSymbolKind::Class,
                signature: KlibIrSignature::Public(owner.clone()),
            };
            vec![simple(
                &mut arena,
                class,
                vec![KlibIrTypeArgument::Type {
                    variance: KlibIrVariance::Invariant,
                    ty: argument,
                }],
            )]
        } else {
            Vec::new()
        };
        let class = arena.push_class(KlibIrClass {
            base: base(KlibIrSymbol {
                kind: KlibIrSymbolKind::Class,
                signature: KlibIrSignature::Public(owner.clone()),
            }),
            name: name.to_owned(),
            this_receiver: None,
            type_parameters: vec![KlibIrTypeParameter {
                base: base(parameter(owner, 0)),
                name: "T".to_owned(),
                supertypes,
            }],
            supertypes: Vec::new(),
            members: Vec::new(),
            value_class_representation: None,
            sealed_subclasses: Vec::new(),
        });
        let trees = KlibIrModuleTrees::from_trees(vec![KlibIrDeclarationTree {
            arena,
            declaration: KlibIrMember::Class(class),
        }])
        .expect("one class");
        KlibDeclarationBodies::from_libraries(vec![("stdlib".to_owned(), trees)])
            .expect("one module")
    }

    fn holder() -> KlibPublicIdSignature {
        KlibPublicIdSignature::classifier(crate::types::type_name("fixture/Holder"))
    }

    /// A library declaring only the function `signature`, `fun <T : Number> fill(): T`.
    fn generic_function(signature: KlibPublicIdSignature) -> KlibDeclarationBodies {
        let mut arena = KlibIrArena::default();
        let number = KlibIrSymbol {
            kind: KlibIrSymbolKind::Class,
            signature: KlibIrSignature::Public(KlibPublicIdSignature::classifier(
                crate::types::type_name("kotlin/Number"),
            )),
        };
        let bound = simple(&mut arena, number, Vec::new());
        let result = simple(&mut arena, parameter(signature.clone(), 0), Vec::new());
        let function = arena.push_function(KlibIrFunction {
            base: base(KlibIrSymbol {
                kind: KlibIrSymbolKind::Function,
                signature: KlibIrSignature::Public(signature.clone()),
            }),
            name: "fill".to_owned(),
            constructor: false,
            type_parameters: vec![KlibIrTypeParameter {
                base: base(parameter(signature, 0)),
                name: "T".to_owned(),
                supertypes: vec![bound],
            }],
            dispatch_receiver: None,
            context_parameters: Vec::new(),
            extension_receiver: None,
            regular_parameters: Vec::new(),
            return_type: result,
            overridden: Vec::new(),
            companion_extension_class: None,
            prepared_inline_file: None,
            body: None,
        });
        let trees = KlibIrModuleTrees::from_trees(vec![KlibIrDeclarationTree {
            arena,
            declaration: KlibIrMember::Function(function),
        }])
        .expect("one function");
        KlibDeclarationBodies::from_libraries(vec![("stdlib".to_owned(), trees)])
            .expect("one module")
    }

    /// A consumer body's `AtomicArray<T>` whose argument is the class's own `T`, as atomicfu
    /// writes the type of a field it generates.
    fn consumer(owner: KlibPublicIdSignature) -> (KlibIrArena, KlibIrTypeId) {
        application_of(atomic_array(), owner)
    }

    /// A body's `class<T>` whose argument is the type parameter 0 of `owner`.
    fn application_of(
        class: KlibPublicIdSignature,
        owner: KlibPublicIdSignature,
    ) -> (KlibIrArena, KlibIrTypeId) {
        let mut arena = KlibIrArena::default();
        let argument = simple(&mut arena, parameter(owner, 0), Vec::new());
        let class = KlibIrSymbol {
            kind: KlibIrSymbolKind::Class,
            signature: KlibIrSignature::Public(class),
        };
        let application = simple(
            &mut arena,
            class,
            vec![KlibIrTypeArgument::Type {
                variance: KlibIrVariance::Invariant,
                ty: argument,
            }],
        );
        (arena, application)
    }

    #[test]
    fn a_foreign_class_type_parameter_reads_as_its_erasure() {
        let bodies = stdlib();
        let (arena, application) = consumer(atomic_array());
        let mut types = KlibTypeParameters::default();
        bind(&mut types, &arena, &bodies, "stdlib").expect("binds the foreign type parameter");
        assert_eq!(
            semantic_type(&arena, &types, application),
            Ok(Ty::obj_args(
                "kotlin/concurrent/AtomicArray",
                &[Ty::nullable(Ty::obj("kotlin/Any"))]
            ))
        );
        // A value of it is adapted to each use, as a value of its own formal is not.
        assert!(types.binds_erasure(&parameter(atomic_array(), 0)));
        let mut own = KlibTypeParameters::default();
        assert!(own.bind(
            &parameter(atomic_array(), 0),
            Ty::nullable(Ty::obj("kotlin/Any"))
        ));
        assert!(!own.binds_erasure(&parameter(atomic_array(), 0)));
    }

    #[test]
    fn a_self_bounded_foreign_type_parameter_erases_its_bound_with_a_star() {
        let ordered = KlibPublicIdSignature::classifier(crate::types::type_name("fixture/Ordered"));
        let bodies = library(ordered.clone(), "Ordered", true);
        let (arena, application) = application_of(ordered.clone(), ordered);
        let mut types = KlibTypeParameters::default();
        bind(&mut types, &arena, &bodies, "stdlib").expect("binds the foreign type parameter");
        let star = Ty::obj_args(
            "fixture/Ordered",
            &[Ty::star_projection(Ty::nullable(Ty::obj("kotlin/Any")))],
        );
        assert_eq!(
            semantic_type(&arena, &types, application),
            Ok(Ty::obj_args("fixture/Ordered", &[star]))
        );
    }

    #[test]
    fn a_foreign_function_type_parameter_reads_as_its_erasure() {
        let fill = holder().member_function("fill", "fill(){0§<kotlin.Number>}");
        let bodies = generic_function(fill.clone());
        let (arena, application) = application_of(holder(), fill);
        let mut types = KlibTypeParameters::default();
        bind(&mut types, &arena, &bodies, "stdlib").expect("binds the foreign type parameter");
        assert_eq!(
            semantic_type(&arena, &types, application),
            Ok(Ty::obj_args("fixture/Holder", &[Ty::obj("kotlin/Number")]))
        );
    }

    #[test]
    fn a_function_class_type_parameter_reads_as_its_erasure() {
        // No library declares `kotlin.Function1`; its `R` is the compiler's unbounded formal.
        let function =
            KlibPublicIdSignature::classifier(crate::types::type_name("kotlin/Function1"));
        let mut arena = KlibIrArena::default();
        let result = simple(&mut arena, parameter(function, 1), Vec::new());
        let mut types = KlibTypeParameters::default();
        bind(&mut types, &arena, &stdlib(), "stdlib").expect("binds the function class formal");
        assert_eq!(
            semantic_type(&arena, &types, result),
            Ok(Ty::nullable(Ty::obj("kotlin/Any")))
        );
    }

    #[test]
    fn a_type_parameter_its_own_arena_declares_is_left_to_its_declaration() {
        let bodies = stdlib();
        let (mut arena, application) = consumer(atomic_array());
        arena.push_class(KlibIrClass {
            base: base(KlibIrSymbol {
                kind: KlibIrSymbolKind::Class,
                signature: KlibIrSignature::Public(atomic_array()),
            }),
            name: "AtomicArray".to_owned(),
            this_receiver: None,
            type_parameters: vec![KlibIrTypeParameter {
                base: base(parameter(atomic_array(), 0)),
                name: "T".to_owned(),
                supertypes: Vec::new(),
            }],
            supertypes: Vec::new(),
            members: Vec::new(),
            value_class_representation: None,
            sealed_subclasses: Vec::new(),
        });
        let mut types = KlibTypeParameters::default();
        bind(&mut types, &arena, &bodies, "stdlib").expect("leaves it to its declaration");
        assert!(!types.binds(&parameter(atomic_array(), 0)));
        assert_eq!(
            semantic_type(&arena, &types, application),
            Err(KlibBodyDeclineReason::UnsupportedType(
                "a type parameter its declaration does not bind"
            ))
        );
    }

    #[test]
    fn a_type_parameter_of_an_undeclared_owner_stays_unbound() {
        let bodies = stdlib();
        let missing = KlibPublicIdSignature::classifier(crate::types::type_name("fixture/Missing"));
        let (arena, application) = consumer(missing);
        let mut types = KlibTypeParameters::default();
        bind(&mut types, &arena, &bodies, "stdlib").expect("leaves it unbound");
        assert_eq!(
            semantic_type(&arena, &types, application),
            Err(KlibBodyDeclineReason::UnsupportedType(
                "a type parameter its declaration does not bind"
            ))
        );
    }
}
