//! The hand-built package `demo` the body-form tests lower: a provider publishing its top-level
//! functions, the frozen selection of each, and one library serializing the bodies a test builds
//! for them, with a tree builder for those bodies and the checked FIR lowering of equivalent
//! source to compare with.

use crate::fx_hash::HashMap;

use super::super::*;
use super::{
    base, frozen_function, kotlin_class, local_symbol, lowered_body, public_symbol, render,
    validated,
};
use crate::backend::BackendCallableFact;
use crate::ir::FunId;
use crate::klib_libraries::{KlibDeclarationBodies, KlibLibraries};
use crate::libraries::KlibDeclarationSignature;
use crate::metadata::id_signature::{
    callable_signature, metadata_class_signature, CallableShape, ClassScope, DeclarationContainer,
    KlibPublicIdSignature, MetadataClass, MetadataContainer, Placement,
};
use crate::metadata::klib_ir::tree::{
    KlibIrArena, KlibIrArguments, KlibIrBody, KlibIrBranch, KlibIrExprId, KlibIrExprKind,
    KlibIrFunction, KlibIrLoop, KlibIrMember, KlibIrMemberAccess, KlibIrNullability,
    KlibIrParameter, KlibIrStatement, KlibIrType, KlibIrTypeArgument, KlibIrTypeId,
    KlibIrTypeOperator, KlibIrTypeParameter, KlibIrVariable, KlibIrVariance,
};
use crate::metadata::klib_ir::{
    KlibIrConstant, KlibIrDeclarationTree, KlibIrModuleTrees, KlibIrSignature, KlibIrSymbol,
    KlibIrSymbolKind,
};
use crate::metadata::semantic::{
    semantic_ty, KotlinFunction, KotlinFunctionTypeShape, KotlinPackage, KotlinType,
    KotlinTypeParameter, KotlinTypeParameterId,
};
use crate::types::{Ty, Visibility};

/// A type a `demo` declaration or body uses, by its Kotlin class.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum T {
    DemoBox,
    Int,
    IntArray,
    Double,
    Float,
    Long,
    UInt,
    Boolean,
    String,
    Unit,
    Nothing,
    Throwable,
    Any,
    NullableAny,
    NullableBoolean,
    NullableInt,
    NullableDouble,
    NullableString,
    /// `Nothing?`, the type of `null`.
    NullableNothing,
    /// `List<String>`.
    ListString,
    /// `List<Any?>`.
    ListNullableAny,
    /// `List<P>`.
    ListP,
    /// `ArrayList<Any?>`.
    ArrayListNullableAny,
    /// `Comparable<Any?>`.
    ComparableNullableAny,
    /// The type parameter `P : Any?` of a generic `demo` function.
    P,
    /// A nullable use of the same type parameter as `P`.
    NullableP,
    /// `Array<P>`.
    ArrayP,
    /// `Array<out String>`.
    ArrayOutString,
    /// `Array<out Any?>`.
    ArrayOutNullableAny,
    /// `CharSequence`.
    CharSequence,
    /// The type parameter `Q : Any, Q : CharSequence` of a generic `demo` function.
    Q,
    /// `Array<Q>`.
    ArrayQ,
    /// `Array<out Int>`.
    ArrayOutInt,
    /// The type parameter `P` of a generic `demo` function that also declares the unused `R : P`.
    PBoundingR,
    /// The unused type parameter `R : P` declared beside [`T::PBoundingR`].
    R,
    /// `Array<P>` of [`T::PBoundingR`].
    ArrayPBoundingR,
    /// The type parameter `P` of a generic `demo` function that also declares the unused,
    /// independent `S : CharSequence`.
    PBesideS,
    /// The unused type parameter `S : CharSequence` declared beside [`T::PBesideS`].
    S,
    /// `Array<P>` of [`T::PBesideS`].
    ArrayPBesideS,
    /// `() -> Int`, serialized as `kotlin.Function0<Int>`.
    Function0Int,
    /// `(CharSequence) -> Unit`, serialized as `kotlin.Function1<CharSequence, Unit>`.
    Function1CharSequenceUnit,
    /// `(Any) -> Unit`, serialized as `kotlin.Function1<Any, Unit>`.
    Function1AnyUnit,
    /// `CharSequence?`.
    NullableCharSequence,
    /// `(() -> Int)?`, serialized as `kotlin.Function0<Int>?`.
    NullableFunction0Int,
}

/// A generic `demo` function's type parameter: its spelling, metadata identity, serialized
/// symbol slot, complete declared upper bounds, and the unused type parameter the function
/// declares after it, if any.
struct Formal {
    name: &'static str,
    id: u64,
    slot: u32,
    bounds: &'static [T],
    peer: Option<T>,
}

impl T {
    pub(super) fn class(self) -> &'static str {
        match self {
            T::DemoBox => "Box",
            T::Int => "Int",
            T::IntArray => "IntArray",
            T::Double => "Double",
            T::Float => "Float",
            T::Long => "Long",
            T::UInt => "UInt",
            T::Boolean => "Boolean",
            T::String => "String",
            T::Unit => "Unit",
            T::Nothing => "Nothing",
            T::Throwable => "Throwable",
            T::Any => "Any",
            T::NullableAny => "Any",
            T::NullableBoolean => "Boolean",
            T::NullableInt => "Int",
            T::NullableDouble => "Double",
            T::NullableString => "String",
            T::NullableNothing => "Nothing",
            T::ListString | T::ListNullableAny | T::ListP => "List",
            T::ArrayListNullableAny => "ArrayList",
            T::ComparableNullableAny => "Comparable",
            T::ArrayP
            | T::ArrayOutString
            | T::ArrayOutNullableAny
            | T::ArrayQ
            | T::ArrayOutInt
            | T::ArrayPBoundingR
            | T::ArrayPBesideS => "Array",
            T::CharSequence | T::NullableCharSequence => "CharSequence",
            T::Function0Int | T::NullableFunction0Int => "Function0",
            T::Function1CharSequenceUnit | T::Function1AnyUnit => "Function1",
            T::P | T::NullableP | T::Q | T::PBoundingR | T::R | T::PBesideS | T::S => {
                unreachable!("a type parameter is not a class")
            }
        }
    }

    /// The package the class is declared in.
    fn package(self) -> &'static str {
        match self {
            T::DemoBox => "demo",
            T::ListString | T::ListNullableAny | T::ListP | T::ArrayListNullableAny => {
                "kotlin/collections"
            }
            _ => "kotlin",
        }
    }

    /// The type arguments of a generic class type.
    fn arguments(self) -> &'static [T] {
        match self {
            T::ListString => &[T::String],
            T::ListNullableAny | T::ArrayListNullableAny | T::ComparableNullableAny => {
                &[T::NullableAny]
            }
            T::ListP | T::ArrayP => &[T::P],
            T::ArrayOutString => &[T::String],
            T::ArrayOutNullableAny => &[T::NullableAny],
            T::ArrayQ => &[T::Q],
            T::ArrayOutInt => &[T::Int],
            T::ArrayPBoundingR => &[T::PBoundingR],
            T::ArrayPBesideS => &[T::PBesideS],
            T::Function0Int | T::NullableFunction0Int => &[T::Int],
            T::Function1CharSequenceUnit => &[T::CharSequence, T::Unit],
            T::Function1AnyUnit => &[T::Any, T::Unit],
            _ => &[],
        }
    }

    /// The variance the type argument is applied with.
    pub(super) fn variance(self) -> KlibIrVariance {
        match self {
            T::ArrayOutString | T::ArrayOutNullableAny | T::ArrayOutInt => KlibIrVariance::Out,
            _ => KlibIrVariance::Invariant,
        }
    }

    /// The type parameter this type is.
    fn formal(self) -> Option<Formal> {
        match self {
            T::P | T::NullableP => Some(Formal {
                name: "P",
                id: 0,
                slot: 900,
                bounds: &[T::NullableAny],
                peer: None,
            }),
            T::Q => Some(Formal {
                name: "Q",
                id: 1,
                slot: 901,
                bounds: &[T::Any, T::CharSequence],
                peer: None,
            }),
            T::PBoundingR => Some(Formal {
                name: "P",
                id: 0,
                slot: 900,
                bounds: &[T::NullableAny],
                peer: Some(T::R),
            }),
            T::R => Some(Formal {
                name: "R",
                id: 1,
                slot: 902,
                bounds: &[T::PBoundingR],
                peer: None,
            }),
            T::PBesideS => Some(Formal {
                name: "P",
                id: 0,
                slot: 900,
                bounds: &[T::NullableAny],
                peer: Some(T::S),
            }),
            T::S => Some(Formal {
                name: "S",
                id: 1,
                slot: 903,
                bounds: &[T::CharSequence],
                peer: None,
            }),
            _ => None,
        }
    }

    /// The type parameter this type names, itself or as its type argument.
    fn mentioned_formal(self) -> Option<Formal> {
        self.formal().or_else(|| {
            self.arguments()
                .iter()
                .find_map(|argument| argument.mentioned_formal())
        })
    }

    pub(super) fn nullable(self) -> bool {
        matches!(
            self,
            T::NullableAny
                | T::NullableBoolean
                | T::NullableInt
                | T::NullableDouble
                | T::NullableString
                | T::NullableNothing
                | T::NullableCharSequence
                | T::NullableFunction0Int
                | T::NullableP
        )
    }

    pub(super) fn kotlin(self) -> KotlinType {
        if let Some(formal) = self.formal() {
            return KotlinType::Param {
                name: formal.name.to_owned(),
                id: KotlinTypeParameterId(formal.id),
                nullable: self.nullable(),
                type_annotations: Box::default(),
            };
        }
        KotlinType::Class {
            internal: format!("{}/{}", self.package(), self.class()),
            args: self
                .arguments()
                .iter()
                .map(|argument| match self.variance() {
                    KlibIrVariance::Out => KotlinType::OutProjection(Box::new(argument.kotlin())),
                    _ => argument.kotlin(),
                })
                .collect(),
            nullable: self.nullable(),
            shape: KotlinFunctionTypeShape::default(),
        }
    }

    pub(super) fn semantic(self) -> Ty {
        // A type-parameter type carries its first declared bound.
        let bounds = self
            .mentioned_formal()
            .map(|formal| {
                (
                    KotlinTypeParameterId(formal.id),
                    formal.bounds[0].semantic(),
                )
            })
            .into_iter()
            .collect();
        semantic_ty(&self.kotlin(), &bounds)
    }

    pub(super) fn klib(self) -> KlibIrType {
        self.klib_applied(Vec::new())
    }

    /// The KLIB type of the class applied to `arguments`.
    pub(super) fn klib_applied(self, arguments: Vec<KlibIrTypeArgument>) -> KlibIrType {
        let package = self
            .package()
            .split('/')
            .map(str::to_owned)
            .collect::<Vec<_>>();
        let signature = metadata_class_signature(
            MetadataContainer {
                package: &package,
                classes: &[],
                native_interop_library: false,
            },
            MetadataClass {
                name: self.class(),
                type_params: &[],
                expect: false,
            },
        );
        KlibIrType::Simple {
            classifier: public_symbol(KlibIrSymbolKind::Class, signature),
            nullability: if self.nullable() {
                KlibIrNullability::MarkedNullable
            } else {
                KlibIrNullability::NotSpecified
            },
            arguments,
            annotations: Vec::new(),
            abbreviation: None,
        }
    }
}

/// A top-level `demo` function: its name, value parameter types and result.
pub(super) type Shape = (&'static str, &'static [T], T);

const PARAMETER_NAMES: [&str; 3] = ["a", "b", "c"];

pub(super) fn declaration((name, params, ret): Shape) -> KotlinFunction {
    KotlinFunction {
        name: name.to_owned(),
        receiver: None,
        params: params.iter().map(|param| param.kotlin()).collect(),
        ret: ret.kotlin(),
        formals: generic_formals((name, params, ret))
            .into_iter()
            .map(|formal| KotlinTypeParameter {
                id: KotlinTypeParameterId(formal.id),
                name: formal.name.to_owned(),
                bounds: formal.bounds.iter().map(|bound| bound.kotlin()).collect(),
                variance: crate::types::TypeVariance::Invariant,
                only_input: false,
                reified: false,
            })
            .collect(),
        param_names: PARAMETER_NAMES[..params.len()]
            .iter()
            .map(|name| (*name).to_owned())
            .collect(),
        param_defaults: vec![false; params.len()],
        inline_modifiers: vec![crate::types::InlineParameterModifier::None; params.len()],
        vararg: None,
        visibility: Visibility::Public,
        modality: crate::metadata::semantic::KotlinModality::Final,
        is_inline: false,
        has_reified_type_params: false,
        is_suspend: false,
        is_operator: false,
        is_infix: false,
        is_synthesized: false,
        is_expect: false,
        is_external: false,
        is_static: false,
        context_count: 0,
        context_kinds: Vec::new(),
        annotations: Vec::new(),
        annotation_applications: Vec::new(),
        return_value_status: Default::default(),
        contract: None,
        equality_bound: None,
    }
}

/// The type parameters a generic function declares, in order: the one its parameters or result
/// name, then the unused one declared after it, if any.
fn generic_formals((_, params, ret): Shape) -> Vec<Formal> {
    let Some(formal) = ret
        .mentioned_formal()
        .or_else(|| params.iter().find_map(|param| param.mentioned_formal()))
    else {
        return Vec::new();
    };
    let peer = formal.peer.and_then(T::formal);
    std::iter::once(formal).chain(peer).collect()
}

/// The serialized symbol of a generic `demo` function's type parameter.
fn type_parameter_symbol(formal: &Formal) -> KlibIrSymbol {
    local_symbol(KlibIrSymbolKind::TypeParameter, formal.slot)
}

/// The signature of a built-in operator declared in package `package`, inside `class` if any.
pub(super) fn operator(
    package: &[&str],
    class: Option<&str>,
    name: &str,
    params: &[KotlinType],
) -> OperatorSignature {
    let package = package
        .iter()
        .map(|segment| (*segment).to_owned())
        .collect::<Vec<_>>();
    let classes = class
        .map(|name| ClassScope {
            name,
            type_parameters: Vec::new(),
            expect: false,
        })
        .into_iter()
        .collect::<Vec<_>>();
    OperatorSignature(
        callable_signature(
            DeclarationContainer::<KotlinType> {
                package: &package,
                classes: &classes,
                native_interop_library: false,
            },
            &CallableShape {
                name,
                contexts: Vec::new(),
                receiver: None,
                params: params.iter().collect(),
                vararg: None,
                type_parameters: Vec::new(),
                expect: false,
                placement: Placement::Ordinary,
            },
        )
        .expect("a non-generic shape is signable"),
    )
}

/// A built-in operator's exact signature.
pub(super) struct OperatorSignature(pub(super) KlibPublicIdSignature);

pub(super) fn eqeq() -> OperatorSignature {
    let any = T::NullableAny.kotlin();
    operator(
        &["kotlin", "internal", "ir"],
        None,
        "EQEQ",
        &[any.clone(), any],
    )
}

pub(super) fn eqeqeq() -> OperatorSignature {
    let any = T::NullableAny.kotlin();
    operator(
        &["kotlin", "internal", "ir"],
        None,
        "EQEQEQ",
        &[any.clone(), any],
    )
}

pub(super) fn ieee754equals(operand: &str) -> OperatorSignature {
    let operand = KotlinType::Class {
        internal: format!("kotlin/{operand}"),
        args: Vec::new(),
        nullable: true,
        shape: KotlinFunctionTypeShape::default(),
    };
    operator(
        &["kotlin", "internal", "ir"],
        None,
        "ieee754equals",
        &[operand.clone(), operand],
    )
}

pub(super) fn not() -> OperatorSignature {
    operator(&["kotlin"], Some("Boolean"), "not", &[])
}

pub(super) fn relation(name: &str) -> OperatorSignature {
    let int = kotlin_class("Int");
    operator(
        &["kotlin", "internal", "ir"],
        None,
        name,
        &[int.clone(), int],
    )
}

/// The tree builder of one `demo` function body.
pub(super) struct Body {
    pub(super) arena: KlibIrArena,
    pub(super) types: Vec<(T, KlibIrTypeId)>,
    pub(super) function: KlibIrSymbol,
    pub(super) params: Vec<(KlibIrSymbol, T)>,
    pub(super) signatures: HashMap<&'static str, KlibPublicIdSignature>,
    /// The file-local symbol of each function the module serializes private to its file.
    pub(super) private_symbols: HashMap<&'static str, KlibIrSymbol>,
    pub(super) next_slot: u32,
    /// The serialized default of each parameter that declares one, by parameter index.
    pub(super) defaults: HashMap<usize, KlibIrExprId>,
}

impl Body {
    /// Declare `value` as the serialized default of parameter `index`.
    pub(super) fn default(&mut self, index: usize, value: KlibIrExprId) {
        self.defaults.insert(index, value);
    }

    pub(super) fn ty(&mut self, ty: T) -> KlibIrTypeId {
        if let Some((_, id)) = self.types.iter().find(|(known, _)| *known == ty) {
            return *id;
        }
        if let Some(formal) = ty.formal() {
            let id = self.arena.push_type(KlibIrType::Simple {
                classifier: type_parameter_symbol(&formal),
                nullability: if ty.nullable() {
                    KlibIrNullability::MarkedNullable
                } else {
                    KlibIrNullability::NotSpecified
                },
                arguments: Vec::new(),
                annotations: Vec::new(),
                abbreviation: None,
            });
            self.types.push((ty, id));
            return id;
        }
        let arguments = ty
            .arguments()
            .iter()
            .map(|&argument| KlibIrTypeArgument::Type {
                variance: ty.variance(),
                ty: self.ty(argument),
            })
            .collect();
        let id = self.arena.push_type(ty.klib_applied(arguments));
        self.types.push((ty, id));
        id
    }

    pub(super) fn expr(&mut self, ty: T, kind: KlibIrExprKind) -> KlibIrExprId {
        let ty = self.ty(ty);
        self.arena.push_expr(Some(ty), kind)
    }

    pub(super) fn param(&mut self, index: usize) -> KlibIrExprId {
        let (symbol, ty) = self.params[index].clone();
        self.get(&symbol, ty)
    }

    pub(super) fn get(&mut self, symbol: &KlibIrSymbol, ty: T) -> KlibIrExprId {
        self.expr(
            ty,
            KlibIrExprKind::GetValue {
                symbol: symbol.clone(),
                origin: None,
            },
        )
    }

    pub(super) fn constant(&mut self, ty: T, constant: KlibIrConstant) -> KlibIrExprId {
        self.expr(ty, KlibIrExprKind::Const(constant))
    }

    pub(super) fn int(&mut self, value: i32) -> KlibIrExprId {
        self.constant(T::Int, KlibIrConstant::Int(value))
    }

    pub(super) fn call_signature(
        &mut self,
        signature: KlibPublicIdSignature,
        arguments: Vec<KlibIrExprId>,
        origin: Option<&str>,
        ty: T,
    ) -> KlibIrExprId {
        self.expr(
            ty,
            KlibIrExprKind::Call {
                access: KlibIrMemberAccess {
                    symbol: public_symbol(KlibIrSymbolKind::Function, signature),
                    arguments: KlibIrArguments::Flat(arguments.into_iter().map(Some).collect()),
                    type_arguments: Vec::new(),
                    origin: origin.map(str::to_owned),
                },
                super_qualifier: None,
            },
        )
    }

    /// A call of the `demo` function `name`.
    pub(super) fn call(&mut self, name: &str, arguments: Vec<KlibIrExprId>, ty: T) -> KlibIrExprId {
        if let Some(symbol) = self.private_symbols.get(name).cloned() {
            return self.expr(
                ty,
                KlibIrExprKind::Call {
                    access: KlibIrMemberAccess {
                        symbol,
                        arguments: KlibIrArguments::Flat(arguments.into_iter().map(Some).collect()),
                        type_arguments: Vec::new(),
                        origin: None,
                    },
                    super_qualifier: None,
                },
            );
        }
        let signature = self.signatures[name].clone();
        self.call_signature(signature, arguments, None, ty)
    }

    /// A call of the `demo` function `name` that leaves each `None` argument to its default.
    pub(super) fn call_omitting(
        &mut self,
        name: &str,
        arguments: Vec<Option<KlibIrExprId>>,
        ty: T,
    ) -> KlibIrExprId {
        let signature = self.signatures[name].clone();
        self.expr(
            ty,
            KlibIrExprKind::Call {
                access: KlibIrMemberAccess {
                    symbol: public_symbol(KlibIrSymbolKind::Function, signature),
                    arguments: KlibIrArguments::Flat(arguments),
                    type_arguments: Vec::new(),
                    origin: None,
                },
                super_qualifier: None,
            },
        )
    }

    /// A call of the generic `demo` function `name` with the serialized type argument
    /// `type_argument` for its `P`.
    pub(super) fn generic_call(
        &mut self,
        name: &str,
        arguments: Vec<KlibIrExprId>,
        type_argument: T,
        ty: T,
    ) -> KlibIrExprId {
        self.generic_call_with(name, arguments, &[type_argument], ty)
    }

    /// A call of the generic `demo` function `name` with the serialized `type_arguments`, one for
    /// each of its type parameters in order.
    pub(super) fn generic_call_with(
        &mut self,
        name: &str,
        arguments: Vec<KlibIrExprId>,
        type_arguments: &[T],
        ty: T,
    ) -> KlibIrExprId {
        self.generic_call_omitting(
            name,
            arguments.into_iter().map(Some).collect(),
            type_arguments,
            ty,
        )
    }

    /// [`Self::generic_call_with`] leaving the arguments `None` names to their defaults.
    pub(super) fn generic_call_omitting(
        &mut self,
        name: &str,
        arguments: Vec<Option<KlibIrExprId>>,
        type_arguments: &[T],
        ty: T,
    ) -> KlibIrExprId {
        let signature = self.signatures[name].clone();
        let type_arguments = type_arguments
            .iter()
            .map(|argument| Some(self.ty(*argument)))
            .collect();
        self.expr(
            ty,
            KlibIrExprKind::Call {
                access: KlibIrMemberAccess {
                    symbol: public_symbol(KlibIrSymbolKind::Function, signature),
                    arguments: KlibIrArguments::Flat(arguments),
                    type_arguments,
                    origin: None,
                },
                super_qualifier: None,
            },
        )
    }

    pub(super) fn builtin(
        &mut self,
        operator: OperatorSignature,
        arguments: Vec<KlibIrExprId>,
        origin: Option<&str>,
    ) -> KlibIrExprId {
        self.call_signature(operator.0, arguments, origin, T::Boolean)
    }

    /// A `when` of `origin` with these condition branches and an `else`.
    pub(super) fn when_(
        &mut self,
        origin: &str,
        branches: Vec<(KlibIrExprId, KlibIrExprId)>,
        otherwise: KlibIrExprId,
        ty: T,
    ) -> KlibIrExprId {
        let condition = self.constant(T::Boolean, KlibIrConstant::Boolean(true));
        let branches = branches
            .into_iter()
            .map(|(condition, result)| KlibIrBranch { condition, result })
            .chain([KlibIrBranch {
                condition,
                result: otherwise,
            }])
            .collect();
        self.expr(
            ty,
            KlibIrExprKind::When {
                branches,
                origin: Some(origin.to_owned()),
            },
        )
    }

    /// A local variable declaration with these serialized flags and origin.
    pub(super) fn variable_with(
        &mut self,
        ty: T,
        initializer: Option<KlibIrExprId>,
        flags: u64,
        origin: &str,
    ) -> (KlibIrStatement, KlibIrSymbol) {
        self.next_slot += 1;
        let symbol = local_symbol(KlibIrSymbolKind::Variable, self.next_slot);
        let mut declaration = base(symbol.clone());
        declaration.flags = flags;
        declaration.origin = origin.to_owned();
        let ty = self.ty(ty);
        let variable = self.arena.push_variable(KlibIrVariable {
            base: declaration,
            name: format!("local{}", self.next_slot),
            ty,
            initializer,
        });
        (KlibIrStatement::Variable(variable), symbol)
    }

    pub(super) fn val(
        &mut self,
        ty: T,
        initializer: KlibIrExprId,
    ) -> (KlibIrStatement, KlibIrSymbol) {
        self.variable_with(ty, Some(initializer), 0, "DEFINED")
    }

    pub(super) fn var(
        &mut self,
        ty: T,
        initializer: KlibIrExprId,
    ) -> (KlibIrStatement, KlibIrSymbol) {
        self.variable_with(ty, Some(initializer), 0b10, "DEFINED")
    }

    pub(super) fn set(&mut self, symbol: &KlibIrSymbol, value: KlibIrExprId) -> KlibIrStatement {
        let assignment = self.expr(
            T::Unit,
            KlibIrExprKind::SetValue {
                symbol: symbol.clone(),
                value,
                origin: Some("EQ".to_owned()),
            },
        );
        KlibIrStatement::Expression(assignment)
    }

    pub(super) fn type_operator(
        &mut self,
        operator: KlibIrTypeOperator,
        argument: KlibIrExprId,
        ty: T,
    ) -> KlibIrExprId {
        let operand = self.ty(ty);
        self.expr(
            ty,
            KlibIrExprKind::TypeOperator {
                operator,
                operand,
                argument,
            },
        )
    }

    /// `try { body } catch (parameter: Throwable) { handler(parameter) }` typed `ty`.
    pub(super) fn try_catch(
        &mut self,
        body: KlibIrExprId,
        handler: impl FnOnce(&mut Self, &KlibIrSymbol) -> KlibIrExprId,
        ty: T,
    ) -> KlibIrExprId {
        let (parameter, symbol) = self.variable_with(T::Throwable, None, 0, "CATCH_PARAMETER");
        let KlibIrStatement::Variable(parameter) = parameter else {
            unreachable!("a variable declaration")
        };
        let result = handler(self, &symbol);
        self.expr(
            ty,
            KlibIrExprKind::Try {
                result: body,
                catches: vec![crate::metadata::klib_ir::tree::KlibIrCatch { parameter, result }],
                finally: None,
            },
        )
    }

    pub(super) fn throw(&mut self, value: KlibIrExprId) -> KlibIrExprId {
        self.expr(T::Nothing, KlibIrExprKind::Throw(value))
    }

    /// A `when` of `origin` with exactly these branches, an `else` included only if one of them
    /// has the constant `true` condition [`Self::otherwise`] makes.
    pub(super) fn branches(
        &mut self,
        origin: &str,
        branches: Vec<(KlibIrExprId, KlibIrExprId)>,
        ty: T,
    ) -> KlibIrExprId {
        let branches = branches
            .into_iter()
            .map(|(condition, result)| KlibIrBranch { condition, result })
            .collect();
        self.expr(
            ty,
            KlibIrExprKind::When {
                branches,
                origin: Some(origin.to_owned()),
            },
        )
    }

    /// The condition of a KLIB `else` branch.
    pub(super) fn otherwise(&mut self) -> KlibIrExprId {
        self.constant(T::Boolean, KlibIrConstant::Boolean(true))
    }

    pub(super) fn boolean(&mut self, value: bool) -> KlibIrExprId {
        self.constant(T::Boolean, KlibIrConstant::Boolean(value))
    }

    pub(super) fn string(&mut self, value: &str) -> KlibIrExprId {
        self.constant(T::String, KlibIrConstant::String(value.to_owned()))
    }

    /// A plain block of `statements`, typed `ty` as a KLIB types it by its use.
    pub(super) fn block(&mut self, statements: Vec<KlibIrStatement>, ty: T) -> KlibIrExprId {
        self.expr(
            ty,
            KlibIrExprKind::Block {
                statements,
                origin: None,
            },
        )
    }

    /// A composite of `statements`: a block whose declarations its enclosing form reads, as a
    /// KLIB serializes a `do`-`while` body.
    pub(super) fn composite(&mut self, statements: Vec<KlibIrStatement>, ty: T) -> KlibIrExprId {
        self.expr(
            ty,
            KlibIrExprKind::Composite {
                statements,
                origin: None,
            },
        )
    }

    /// The declarations of a destructuring declaration: a composite serialized with the
    /// `DESTRUCTURING_DECLARATION` origin, as older compilers wrote it.
    pub(super) fn destructuring(&mut self, statements: Vec<KlibIrStatement>) -> KlibIrExprId {
        self.expr(
            T::Unit,
            KlibIrExprKind::Composite {
                statements,
                origin: Some("DESTRUCTURING_DECLARATION".to_owned()),
            },
        )
    }

    /// `value` coerced to `Unit`, as a KLIB states a discarded value of another type.
    pub(super) fn coerced(&mut self, value: KlibIrExprId) -> KlibIrExprId {
        self.type_operator(KlibIrTypeOperator::ImplicitCoercionToUnit, value, T::Unit)
    }

    pub(super) fn concat(&mut self, parts: Vec<KlibIrExprId>) -> KlibIrExprId {
        self.expr(T::String, KlibIrExprKind::StringConcat(parts))
    }

    /// A source `while` (or, `post_test`, `do`-`while`) loop with the identity `id`.
    pub(super) fn loop_(
        &mut self,
        id: u32,
        condition: KlibIrExprId,
        body: KlibIrExprId,
        post_test: bool,
    ) -> KlibIrStatement {
        let serialized = KlibIrLoop {
            id,
            condition,
            body: Some(body),
            label: None,
            origin: Some(
                if post_test {
                    "DO_WHILE_LOOP"
                } else {
                    "WHILE_LOOP"
                }
                .to_owned(),
            ),
        };
        let kind = if post_test {
            KlibIrExprKind::DoWhile(serialized)
        } else {
            KlibIrExprKind::While(serialized)
        };
        KlibIrStatement::Expression(self.expr(T::Unit, kind))
    }

    pub(super) fn break_(&mut self, loop_id: u32) -> KlibIrExprId {
        self.expr(
            T::Nothing,
            KlibIrExprKind::Break {
                loop_id,
                label: None,
            },
        )
    }

    pub(super) fn continue_(&mut self, loop_id: u32) -> KlibIrExprId {
        self.expr(
            T::Nothing,
            KlibIrExprKind::Continue {
                loop_id,
                label: None,
            },
        )
    }

    /// The `return` of `value` as an expression rather than a statement.
    pub(super) fn return_(&mut self, value: KlibIrExprId) -> KlibIrExprId {
        let target = self.function.clone();
        self.expr(T::Nothing, KlibIrExprKind::Return { target, value })
    }

    pub(super) fn ret(&mut self, value: KlibIrExprId) -> KlibIrStatement {
        let target = self.function.clone();
        KlibIrStatement::Expression(self.expr(T::Nothing, KlibIrExprKind::Return { target, value }))
    }
}

/// A provider publishing the `demo` functions, the frozen selection of each, and one library
/// serializing the bodies `build` makes for them (by function name; `None` for a body-less one).
pub(super) struct Demo {
    pub(super) facts: HashMap<&'static str, BackendCallableFact>,
    pub(super) bodies: KlibDeclarationBodies,
}

pub(super) fn demo(
    shapes: &[Shape],
    build: impl Fn(&str, &mut Body) -> Option<Vec<KlibIrStatement>>,
) -> Demo {
    demo_in_module("demo", shapes, build)
}

/// [`demo`], declaring the functions `inline` names `inline`.
pub(super) fn demo_inlining(
    shapes: &[Shape],
    inline: &[&str],
    build: impl Fn(&str, &mut Body) -> Option<Vec<KlibIrStatement>>,
) -> Demo {
    let (facts, trees) = demo_module(
        "demo",
        shapes,
        Vec::new(),
        |_| true,
        Modifiers {
            inline,
            ..Modifiers::default()
        },
        build,
    );
    let bodies = KlibDeclarationBodies::from_libraries(vec![("demo".to_owned(), trees)])
        .expect("one library");
    Demo { facts, bodies }
}

/// [`demo_inlining`], serializing the functions `file_private` names private to their file, under
/// file-local signatures, as a library serializes a top-level `private fun`.
pub(super) fn demo_file_private_inlining(
    shapes: &[Shape],
    inline: &[&str],
    file_private: &[&str],
    build: impl Fn(&str, &mut Body) -> Option<Vec<KlibIrStatement>>,
) -> Demo {
    let (facts, trees) = demo_module(
        "demo",
        shapes,
        Vec::new(),
        |_| true,
        Modifiers {
            inline,
            file_private,
            ..Modifiers::default()
        },
        build,
    );
    let bodies = KlibDeclarationBodies::from_libraries(vec![("demo".to_owned(), trees)])
        .expect("one library");
    Demo { facts, bodies }
}

/// [`demo_inlining`], declaring the functions `suspend_inline` names `suspend inline` and
/// serializing them without a prepared expansion copy.
pub(super) fn demo_suspend_inlining(
    shapes: &[Shape],
    suspend_inline: &[&str],
    build: impl Fn(&str, &mut Body) -> Option<Vec<KlibIrStatement>>,
) -> Demo {
    let (facts, trees) = demo_module(
        "demo",
        shapes,
        Vec::new(),
        |_| true,
        Modifiers {
            inline: suspend_inline,
            suspend: suspend_inline,
            ..Modifiers::default()
        },
        build,
    );
    let bodies = KlibDeclarationBodies::from_libraries(vec![("demo".to_owned(), trees)])
        .expect("one library");
    Demo { facts, bodies }
}

/// [`demo`], declaring the last parameter of each function `vararg` names a `vararg` of `Int`.
pub(super) fn demo_varargs(
    shapes: &[Shape],
    vararg: &[&str],
    build: impl Fn(&str, &mut Body) -> Option<Vec<KlibIrStatement>>,
) -> Demo {
    let (facts, trees) = demo_module(
        "demo",
        shapes,
        Vec::new(),
        |_| true,
        Modifiers {
            vararg,
            ..Modifiers::default()
        },
        build,
    );
    let bodies = KlibDeclarationBodies::from_libraries(vec![("demo".to_owned(), trees)])
        .expect("one library");
    Demo { facts, bodies }
}

/// [`demo`], with an exact provider/archive module identity chosen by the test.
pub(super) fn demo_in_module(
    module: &str,
    shapes: &[Shape],
    build: impl Fn(&str, &mut Body) -> Option<Vec<KlibIrStatement>>,
) -> Demo {
    demo_with_module(module, shapes, Vec::new(), build)
}

/// [`demo`], with `extra` trees serialized by the same library beside the `demo` functions.
pub(super) fn demo_with(
    shapes: &[Shape],
    extra: Vec<KlibIrDeclarationTree>,
    build: impl Fn(&str, &mut Body) -> Option<Vec<KlibIrStatement>>,
) -> Demo {
    demo_with_module("demo", shapes, extra, build)
}

/// One fixture module's frozen facts and declaration trees, including `extra` class trees.
pub(super) fn module_trees(
    module: &str,
    shapes: &[Shape],
    extra: Vec<KlibIrDeclarationTree>,
    build: impl Fn(&str, &mut Body) -> Option<Vec<KlibIrStatement>>,
) -> (
    HashMap<&'static str, BackendCallableFact>,
    KlibIrModuleTrees,
) {
    demo_module(module, shapes, extra, |_| true, Modifiers::default(), build)
}

fn demo_with_module(
    module: &str,
    shapes: &[Shape],
    extra: Vec<KlibIrDeclarationTree>,
    build: impl Fn(&str, &mut Body) -> Option<Vec<KlibIrStatement>>,
) -> Demo {
    let (facts, trees) = demo_module(module, shapes, extra, |_| true, Modifiers::default(), build);
    let bodies = KlibDeclarationBodies::from_libraries(vec![(module.to_owned(), trees)])
        .expect("one library");
    Demo { facts, bodies }
}

/// Build one fixture module while serializing only `declarations`. Facts still cover every shape,
/// so a serialized body can refer to a declaration owned by another fixture module.
pub(super) fn selected_demo_module(
    module: &str,
    shapes: &[Shape],
    declarations: &[&str],
    build: impl Fn(&str, &mut Body) -> Option<Vec<KlibIrStatement>>,
) -> (
    HashMap<&'static str, BackendCallableFact>,
    KlibIrModuleTrees,
) {
    demo_module(
        module,
        shapes,
        Vec::new(),
        |name| declarations.contains(&name),
        Modifiers::default(),
        build,
    )
}

/// The functions of a fixture module declared `inline`, `suspend`, or private to their file.
#[derive(Default)]
struct Modifiers<'a> {
    inline: &'a [&'a str],
    suspend: &'a [&'a str],
    file_private: &'a [&'a str],
    /// The functions whose last parameter is a `vararg` of `Int`, packed as an `IntArray`.
    vararg: &'a [&'a str],
}

fn demo_module(
    module: &str,
    shapes: &[Shape],
    extra: Vec<KlibIrDeclarationTree>,
    serialize: impl Fn(&str) -> bool,
    modifiers: Modifiers,
    build: impl Fn(&str, &mut Body) -> Option<Vec<KlibIrStatement>>,
) -> (
    HashMap<&'static str, BackendCallableFact>,
    KlibIrModuleTrees,
) {
    let Modifiers {
        inline,
        suspend,
        file_private,
        vararg,
    } = modifiers;
    let libraries = KlibLibraries::from_named_packages(
        module,
        vec![(
            vec!["demo".to_owned()],
            KotlinPackage {
                functions: shapes
                    .iter()
                    .map(|&shape| KotlinFunction {
                        is_inline: inline.contains(&shape.0),
                        is_suspend: suspend.contains(&shape.0),
                        vararg: vararg
                            .contains(&shape.0)
                            .then(|| shape.1.len().saturating_sub(1)),
                        ..declaration(shape)
                    })
                    .collect(),
                ..KotlinPackage::default()
            },
        )],
    )
    .expect("the declarations are signable");
    let facts = shapes
        .iter()
        .map(|&(name, params, ret)| {
            let params = if !generic_formals((name, params, ret)).is_empty() {
                // A generic declaration's parameters name its declaration-owned formal.
                let symbols = crate::symbol_source::SymbolSource::symbols(
                    &libraries,
                    crate::symbol_source::SymbolNamespace::Package(crate::types::type_name("demo")),
                    name,
                );
                let [function] = symbols.callables.functions() else {
                    panic!("one generic `{name}`")
                };
                function.semantic_params().to_vec()
            } else {
                params
                    .iter()
                    .map(|param| param.semantic())
                    .collect::<Vec<_>>()
            };
            (
                name,
                frozen_function(&libraries, "demo", name, None, &params),
            )
        })
        .collect::<HashMap<_, _>>();
    let signatures = facts
        .iter()
        .map(|(name, fact)| match &fact.declaration_signature {
            Some(KlibDeclarationSignature::Public(signature)) => (*name, signature.clone()),
            _ => panic!("a top-level KLIB function freezes its public signature"),
        })
        .collect::<HashMap<_, _>>();
    // A top-level function private to its file is serialized under a file-local signature.
    let private_symbols = shapes
        .iter()
        .filter(|&&(name, _, _)| file_private.contains(&name))
        .zip(1u32..)
        .map(|(&(name, _, _), slot)| {
            (
                name,
                KlibIrSymbol {
                    kind: KlibIrSymbolKind::Function,
                    signature: KlibIrSignature::FileLocal { file: 0, slot },
                },
            )
        })
        .collect::<HashMap<_, _>>();
    let mut slot = 0;
    let trees = shapes
        .iter()
        .filter(|&&(name, _, _)| serialize(name))
        .map(|&(name, params, ret)| {
            let params_shape = params;
            let function = private_symbols.get(name).cloned().unwrap_or_else(|| {
                public_symbol(KlibIrSymbolKind::Function, signatures[name].clone())
            });
            let params = params
                .iter()
                .map(|param| {
                    slot += 1;
                    (local_symbol(KlibIrSymbolKind::ValueParameter, slot), *param)
                })
                .collect::<Vec<_>>();
            let mut body = Body {
                arena: KlibIrArena::default(),
                types: Vec::new(),
                function: function.clone(),
                params: params.clone(),
                signatures: signatures.clone(),
                private_symbols: private_symbols.clone(),
                next_slot: 1000 * slot,
                defaults: HashMap::default(),
            };
            let statements = build(name, &mut body);
            let parameters = params
                .iter()
                .zip(PARAMETER_NAMES)
                .enumerate()
                .map(|(index, ((symbol, ty), name))| KlibIrParameter {
                    base: base(symbol.clone()),
                    name: name.to_owned(),
                    ty: body.ty(*ty),
                    vararg_element_type: (vararg.contains(&name)
                        && index + 1 == params_shape.len())
                    .then(|| body.ty(T::Int)),
                    default_value: body.defaults.get(&index).copied(),
                })
                .collect();
            let return_type = body.ty(ret);
            let type_parameters = generic_formals((name, params_shape, ret))
                .into_iter()
                .map(|formal| KlibIrTypeParameter {
                    base: crate::metadata::klib_ir::tree::KlibIrDeclarationBase {
                        flags: 4, // Serialized IrFlags: invariant, non-reified.
                        ..base(type_parameter_symbol(&formal))
                    },
                    name: formal.name.to_owned(),
                    supertypes: formal.bounds.iter().map(|bound| body.ty(*bound)).collect(),
                })
                .collect();
            let mut arena = body.arena;
            let mut flags = 0;
            if inline.contains(&name) {
                flags |= crate::metadata::function_flags::IS_INLINE;
            }
            if suspend.contains(&name) {
                flags |= crate::metadata::function_flags::IS_SUSPEND;
            }
            let function = arena.push_function(KlibIrFunction {
                base: crate::metadata::klib_ir::tree::KlibIrDeclarationBase {
                    flags,
                    ..base(function)
                },
                name: name.to_owned(),
                constructor: false,
                type_parameters,
                dispatch_receiver: None,
                context_parameters: Vec::new(),
                extension_receiver: None,
                regular_parameters: parameters,
                return_type,
                overridden: Vec::new(),
                companion_extension_class: None,
                prepared_inline_file: None,
                body: statements.map(KlibIrBody::Block),
            });
            KlibIrDeclarationTree {
                arena,
                declaration: KlibIrMember::Function(function),
            }
        })
        .chain(extra)
        .collect();
    let trees = KlibIrModuleTrees::from_trees(trees).expect("one tree defines each identity once");
    (facts, trees)
}

impl Demo {
    pub(super) fn callable(&self, name: &str) -> KlibCallable<'_> {
        self.facts[name]
            .klib_body_callable()
            .expect("a demo function is signed")
    }

    /// The frozen declarations of the `demo` functions `names`.
    pub(super) fn callees(&self, names: &[&str]) -> KlibCalleeFacts<'_> {
        KlibCalleeFacts::new(names.iter().map(|name| self.callable(name)))
    }

    pub(super) fn lower(
        &self,
        unit: &mut DependencyBodyUnit,
        name: &str,
        callees: &[&str],
    ) -> Result<FunId, KlibBodyDecline> {
        let callees = self.callees(callees);
        unit.lower_function(self.callable(name), &self.bodies, &callees)
    }

    /// [`Self::lower`], with the `demo` functions `references` frozen as the exact provider
    /// declarations a callable reference may name, each under its own provider handle.
    pub(super) fn lower_referencing(
        &self,
        unit: &mut DependencyBodyUnit,
        name: &str,
        callees: &[&str],
        references: &[&str],
    ) -> Result<FunId, KlibBodyDecline> {
        let callees = KlibCalleeFacts::with_reference_declarations(
            callees.iter().map(|callee| self.callable(callee)),
            references.iter().zip(1..).map(|(reference, handle)| {
                (
                    crate::fir::ExternalCallableId::from_raw(handle),
                    self.callable(reference),
                )
            }),
        );
        unit.lower_function(self.callable(name), &self.bodies, &callees)
    }

    /// The complete decline of lowering `name` with the frozen `callees`, and proof that the unit
    /// was left empty.
    pub(super) fn declined(&self, name: &str, callees: &[&str]) -> String {
        let mut unit = DependencyBodyUnit::default();
        let decline = self
            .lower(&mut unit, name, callees)
            .expect_err("the body declines");
        assert_unit_is_empty(&unit);
        decline.to_string()
    }
}

pub(super) fn assert_unit_is_empty(unit: &DependencyBodyUnit) {
    let ir = unit.ir();
    assert!(ir.exprs.is_empty());
    assert!(ir.functions.is_empty());
    assert_eq!(ir.logical_types().count(), 0);
    assert!(ir.binding_read_stability.is_empty());
    assert!(ir.checked_return_depths.is_empty());
    assert!(ir.callable_scopes.is_empty());
    assert!(ir.negations.is_empty());
    assert!(ir.functions.is_empty());
    assert!(ir.function_facts.is_empty());
    assert!(ir.singleton_extension_unread_receivers.is_empty());
}

/// The rendered body checked FIR lowering produces for the one function of `source` named `name`
/// with `arity` parameters.
pub(super) fn source_body(source: &str, name: &str, arity: usize) -> String {
    let ir = crate::fir_lower::tests::lower_single_source_with_platform(
        source,
        "KlibBodyEquivalent",
        Box::new(crate::libraries::EmptySymbolSource),
    );
    rendered_function(&ir, name, arity)
}

/// [`source_body`] for a source that calls a builtin member, such as `Boolean.not`, the library
/// declares.
pub(super) fn source_body_with_stdlib(source: &str, name: &str, arity: usize) -> String {
    let ir =
        crate::fir_lower::tests::lower_single_source_with_jvm_stdlib(source, "KlibBodyEquivalent");
    rendered_function(&ir, name, arity)
}

/// Each published parameter default of the source function `name` of `arity` parameters, as
/// checked FIR lowering lowers `source`.
pub(super) fn source_defaults_with_stdlib(
    source: &str,
    name: &str,
    arity: usize,
) -> Vec<Option<String>> {
    let ir =
        crate::fir_lower::tests::lower_single_source_with_jvm_stdlib(source, "KlibBodyEquivalent");
    let function = source_function(&ir, name, arity);
    ir.param_defaults(function)
        .expect("the source declaration publishes its defaults")
        .iter()
        .map(|default| default.map(|default| render(&ir, default)))
        .collect()
}

fn rendered_function(ir: &crate::ir::IrFile, name: &str, arity: usize) -> String {
    let function = source_function(ir, name, arity);
    render(ir, ir.functions[function as usize].body.expect("a body"))
}

fn source_function(ir: &crate::ir::IrFile, name: &str, arity: usize) -> crate::ir::FunId {
    let functions = ir
        .source_named_functions()
        .filter(|(function, source_name)| {
            source_name.as_str() == name && ir.functions[*function as usize].params.len() == arity
        })
        .map(|(function, _)| function)
        .collect::<Vec<_>>();
    let [function] = functions.as_slice() else {
        panic!("expected one source `{name}`, found {}", functions.len());
    };
    *function
}

pub(super) fn lowered_f(demo: &Demo) -> String {
    let mut unit = DependencyBodyUnit::default();
    let f = demo
        .lower(&mut unit, "f", &[])
        .unwrap_or_else(|decline| panic!("{decline}"));
    validated(unit.ir());
    lowered_body(&unit, f)
}
