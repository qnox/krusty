//! The compiler built-in operators a KLIB body calls.
//!
//! Kotlin's backend IR expresses a primitive relation (`a < b` on two `Int`s) or an equality
//! (`a == b`, `a === b`) as a call to a compiler built-in declaration in package
//! `kotlin.internal.ir` (Kotlin's `IrBuiltIns`), which no library declares: the compiler owns those
//! declarations. Boolean negation (`!b`) is a call to `kotlin.Boolean.not`, the language operator
//! the stdlib declares as a compiler intrinsic. This table is the closed set of these operators
//! that lowering realizes. Each entry's identity is computed by the same target-free mangler that
//! signs every library declaration, from the declaration's shape, so a body's call is joined to
//! an entry by exact signature only.

use crate::fx_hash::HashMap;

use crate::ir::IrBinOp;
use crate::metadata::id_signature::{
    callable_signature, CallableShape, ClassScope, DeclarationContainer, KlibPublicIdSignature,
    Placement, TypeParameterShape,
};
use crate::metadata::semantic::{
    semantic_ty, KotlinFunctionTypeShape, KotlinType, KotlinTypeParameterId,
};
use crate::types::Ty;

/// The package of the compiler built-in declarations.
const PACKAGE: [&str; 3] = ["kotlin", "internal", "ir"];

/// `IrBuiltIns`' relational operators, each declared as `name(arg0: T, arg1: T): Boolean` for every
/// primitive operand type below.
const RELATIONS: [(&str, IrBinOp); 4] = [
    ("less", IrBinOp::Lt),
    ("lessOrEqual", IrBinOp::Le),
    ("greater", IrBinOp::Gt),
    ("greaterOrEqual", IrBinOp::Ge),
];

/// The operand types whose relations lowering realizes, as metadata class ids.
const OPERANDS: [&str; 4] = ["kotlin/Int", "kotlin/Long", "kotlin/Float", "kotlin/Double"];

/// The numeric classes whose `toByte()` … `toDouble()` members are Kotlin's numeric conversions,
/// as metadata class ids paired with their conversion member's name.
const NUMERIC_CONVERSIONS: [(&str, &str); 6] = [
    ("kotlin/Byte", "toByte"),
    ("kotlin/Short", "toShort"),
    ("kotlin/Int", "toInt"),
    ("kotlin/Long", "toLong"),
    ("kotlin/Float", "toFloat"),
    ("kotlin/Double", "toDouble"),
];

/// The operand types of `IrBuiltIns`' `ieee754equals`, as metadata class ids.
const FLOATING_POINT: [&str; 2] = ["kotlin/Float", "kotlin/Double"];

/// A relational operator over two operands of one primitive type, answering `Boolean`.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct BuiltinRelation {
    pub(crate) operator: IrBinOp,
    pub(crate) operand: Ty,
}

/// One operator lowering realizes.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum BuiltinOperator {
    Relation(BuiltinRelation),
    /// `EQEQ(arg0: Any?, arg1: Any?): Boolean`, Kotlin's `==`.
    Equals,
    /// `EQEQEQ(arg0: Any?, arg1: Any?): Boolean`, Kotlin's `===`.
    Identical,
    /// `ieee754equals(arg0: T?, arg1: T?): Boolean` for a floating-point `T`: `==` on two
    /// operands whose static type is `T`, compared as IEEE 754 values.
    Ieee754Equals {
        operand: Ty,
    },
    /// `kotlin.isNaN()` on a floating-point extension receiver.
    IsNan {
        operand: Ty,
    },
    /// `kotlin.Boolean.not(): Boolean`, Kotlin's `!`.
    Not,
    /// `CHECK_NOT_NULL(arg0: T0?): T0` for `T0 : Any`, Kotlin's `!!`.
    CheckNotNull,
    /// A numeric class's conversion member, such as `kotlin.Long.toInt(): Int`, from the
    /// dispatch receiver's `from` to `to`.
    NumericConversion {
        from: Ty,
        to: Ty,
    },
    /// `dataClassArrayMemberToString(arg0: Any?): String` and its `HashCode` twin: the member a
    /// data class (or a value class) generates for an array property, which is the content of
    /// the array, not its identity.
    DataClassArrayMember(DataClassArrayMember),
    /// `noWhenBranchMatchedException(): Nothing`, the `else` kotlinc gives a `when` it proved
    /// exhaustive. Common IR records such a `when` as exhaustive without an `else`, and each
    /// backend fails its fall-through as Kotlin does.
    NoWhenBranchMatched,
}

/// The `Any` member a data class generates over an array property's content.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub(crate) enum DataClassArrayMember {
    ToString,
    HashCode,
}

impl DataClassArrayMember {
    pub(super) const ALL: [Self; 2] = [Self::ToString, Self::HashCode];

    /// The name of the `IrBuiltIns` operator.
    fn operator_name(self) -> &'static str {
        match self {
            Self::ToString => "dataClassArrayMemberToString",
            Self::HashCode => "dataClassArrayMemberHashCode",
        }
    }

    /// The name of the `kotlin.collections` extension that computes the same content member.
    pub(super) fn content_function(self) -> &'static str {
        match self {
            Self::ToString => "contentToString",
            Self::HashCode => "contentHashCode",
        }
    }
}

/// The built-in operators lowering realizes, by exact signature, and the signature a KLIB body
/// writer gives each operator.
pub(crate) struct IrBuiltinOperators {
    operators: HashMap<KlibPublicIdSignature, BuiltinOperator>,
    /// Each operator's declarations in declaration order. An operator a library may sign two
    /// ways is written under the first, kotlinc's own built-ins' signature.
    declared: Vec<(BuiltinOperator, KlibPublicIdSignature)>,
}

/// Whether this exact call emits a declaration edge or an existing common-IR operation.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum BuiltinCallDisposition {
    Common(BuiltinOperator),
    RetainedDeclaration,
    Dependency,
}

impl IrBuiltinOperators {
    pub(crate) fn new() -> Self {
        let package = PACKAGE.map(str::to_owned);
        let builtins = DeclarationContainer::<KotlinType> {
            package: &package,
            classes: &[],
            native_interop_library: false,
        };
        let kotlin_package = ["kotlin".to_owned()];
        let numeric_classes = NUMERIC_CONVERSIONS.map(|(owner, _)| {
            [ClassScope {
                name: owner
                    .strip_prefix("kotlin/")
                    .expect("a kotlin numeric class"),
                type_parameters: Vec::new(),
                expect: false,
            }]
        });
        let mut declared = Vec::new();
        let mut declare = |container, name, params: Vec<&KotlinType>, operator| {
            let shape = CallableShape {
                name,
                contexts: Vec::new(),
                receiver: None,
                params,
                vararg: None,
                type_parameters: Vec::new(),
                expect: false,
                placement: Placement::Ordinary,
            };
            let signature = callable_signature(container, &shape)
                .expect("a built-in operator's shape names no type parameter");
            declared.push((operator, signature));
        };
        for operand in OPERANDS {
            let operand = KotlinType::class(operand);
            for (name, operator) in RELATIONS {
                let relation = BuiltinRelation {
                    operator,
                    operand: semantic_ty(&operand, &HashMap::default()),
                };
                declare(
                    builtins,
                    name,
                    vec![&operand, &operand],
                    BuiltinOperator::Relation(relation),
                );
            }
        }
        let any = nullable("kotlin/Any");
        // A library KLIB signs these operators over `Any?`, as kotlinc's built-ins declare them.
        // The Wasm stdlib KLIBs are compiled with the built-ins of the stdlib's own sources, which
        // declare the operand as `Any`; both are the operator, under its two exact signatures.
        let non_null_any = KotlinType::class("kotlin/Any");
        for member in DataClassArrayMember::ALL {
            for operand in [&any, &non_null_any] {
                declare(
                    builtins,
                    member.operator_name(),
                    vec![operand],
                    BuiltinOperator::DataClassArrayMember(member),
                );
            }
        }
        declare(builtins, "EQEQ", vec![&any, &any], BuiltinOperator::Equals);
        declare(
            builtins,
            "noWhenBranchMatchedException",
            Vec::new(),
            BuiltinOperator::NoWhenBranchMatched,
        );
        declare(
            builtins,
            "EQEQEQ",
            vec![&any, &any],
            BuiltinOperator::Identical,
        );
        for operand in FLOATING_POINT {
            let declared = nullable(operand);
            let operand = semantic_ty(&KotlinType::class(operand), &HashMap::default());
            declare(
                builtins,
                "ieee754equals",
                vec![&declared, &declared],
                BuiltinOperator::Ieee754Equals { operand },
            );
        }
        let boolean = [ClassScope {
            name: "Boolean",
            type_parameters: Vec::new(),
            expect: false,
        }];
        let boolean = DeclarationContainer::<KotlinType> {
            package: &kotlin_package,
            classes: &boolean,
            native_interop_library: false,
        };
        declare(boolean, "not", Vec::new(), BuiltinOperator::Not);
        for ((owner, _), class) in NUMERIC_CONVERSIONS.into_iter().zip(&numeric_classes) {
            let from = semantic_ty(&KotlinType::class(owner), &HashMap::default());
            let container = DeclarationContainer::<KotlinType> {
                package: &kotlin_package,
                classes: class,
                native_interop_library: false,
            };
            for (target, name) in NUMERIC_CONVERSIONS {
                let to = semantic_ty(&KotlinType::class(target), &HashMap::default());
                declare(
                    container,
                    name,
                    Vec::new(),
                    BuiltinOperator::NumericConversion { from, to },
                );
            }
        }
        let mut declared_operators = declared;
        let kotlin = DeclarationContainer::<KotlinType> {
            package: &kotlin_package,
            classes: &[],
            native_interop_library: false,
        };
        for operand in FLOATING_POINT {
            let declared = KotlinType::class(operand);
            let shape = CallableShape {
                name: "isNaN",
                contexts: Vec::new(),
                receiver: Some(&declared),
                params: Vec::new(),
                vararg: None,
                type_parameters: Vec::new(),
                expect: false,
                placement: Placement::Ordinary,
            };
            let signature = callable_signature(kotlin, &shape)
                .expect("the floating-point extension names no type parameter");
            declared_operators.push((
                BuiltinOperator::IsNan {
                    operand: semantic_ty(&declared, &HashMap::default()),
                },
                signature,
            ));
        }
        let any = KotlinType::class("kotlin/Any");
        let operand = KotlinType::Param {
            name: "T0".to_owned(),
            id: KotlinTypeParameterId(0),
            nullable: true,
            type_annotations: Box::default(),
        };
        let shape = CallableShape {
            name: "CHECK_NOT_NULL",
            contexts: Vec::new(),
            receiver: None,
            params: vec![&operand],
            vararg: None,
            type_parameters: vec![TypeParameterShape {
                id: KotlinTypeParameterId(0),
                bounds: vec![&any],
            }],
            expect: false,
            placement: Placement::Ordinary,
        };
        let signature = callable_signature(builtins, &shape)
            .expect("`CHECK_NOT_NULL` names its own type parameter");
        declared_operators.push((BuiltinOperator::CheckNotNull, signature));
        let operators = declared_operators
            .iter()
            .map(|(operator, signature)| (signature.clone(), *operator))
            .collect();
        Self {
            operators,
            declared: declared_operators,
        }
    }

    /// The signature a body writer calls `operator` by, if it is one of this table's.
    pub(crate) fn signature(&self, operator: BuiltinOperator) -> Option<&KlibPublicIdSignature> {
        self.declared
            .iter()
            .find(|(declared, _)| *declared == operator)
            .map(|(_, signature)| signature)
    }

    /// The operator declared under exactly `signature`, if it is one of this table's.
    pub(super) fn operator(&self, signature: &KlibPublicIdSignature) -> Option<BuiltinOperator> {
        self.operators.get(signature).copied()
    }

    /// Source selections, retained exports and ambiguity matter even for compiler operations.
    /// Callers resolve the producer origin before supplying this selection; operand validation
    /// remains with actual body lowering, not dependency-graph preparation.
    pub(super) fn call_disposition<E>(
        &self,
        signature: &KlibPublicIdSignature,
        requires_declaration: impl FnOnce() -> Result<bool, E>,
    ) -> Result<BuiltinCallDisposition, E> {
        let Some(operator) = self.operator(signature) else {
            return Ok(BuiltinCallDisposition::Dependency);
        };
        Ok(if requires_declaration()? {
            BuiltinCallDisposition::RetainedDeclaration
        } else {
            BuiltinCallDisposition::Common(operator)
        })
    }
}

/// The compiler-owned empty root construction, signed by the same declaration mangler as KLIBs.
/// A recognized operation still validates every available origin/header fact before admission.
pub(super) fn root_constructor<E>(
    signature: &KlibPublicIdSignature,
    validate_known_declaration: impl FnOnce() -> Result<(), E>,
) -> Result<bool, E> {
    static ROOT: std::sync::OnceLock<KlibPublicIdSignature> = std::sync::OnceLock::new();
    let root = ROOT.get_or_init(|| {
        let package = ["kotlin".to_owned()];
        let classes = [ClassScope {
            name: "Any",
            type_parameters: Vec::new(),
            expect: false,
        }];
        callable_signature(
            DeclarationContainer::<KotlinType> {
                package: &package,
                classes: &classes,
                native_interop_library: false,
            },
            &CallableShape {
                name: "<init>",
                contexts: Vec::new(),
                receiver: None,
                params: Vec::new(),
                vararg: None,
                type_parameters: Vec::new(),
                expect: false,
                placement: Placement::Ordinary,
            },
        )
        .expect("the compiler root constructor has a closed signature")
    });
    if signature != root {
        return Ok(false);
    }
    validate_known_declaration()?;
    Ok(true)
}

/// The nullable type of the class `internal`, as the built-in declarations state their operands.
fn nullable(internal: &str) -> KotlinType {
    KotlinType::Class {
        internal: internal.to_owned(),
        args: Vec::new(),
        nullable: true,
        shape: KotlinFunctionTypeShape::default(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn common_call_disposition_preserves_selected_and_ambiguous_obligations() {
        let builtins = IrBuiltinOperators::new();
        for (signature, operator) in &builtins.operators {
            assert_eq!(
                builtins.call_disposition(signature, || Ok::<_, ()>(false)),
                Ok(BuiltinCallDisposition::Common(*operator))
            );
            assert_eq!(
                builtins.call_disposition(signature, || Ok::<_, ()>(true)),
                Ok(BuiltinCallDisposition::RetainedDeclaration)
            );
            assert_eq!(
                builtins.call_disposition(signature, || Err("ambiguous")),
                Err("ambiguous")
            );
            let foreign =
                KlibPublicIdSignature::classifier(crate::types::type_name("kotlin/Boolean"));
            assert_eq!(
                builtins.call_disposition(&foreign, || panic!("not a common operation")),
                Ok::<_, ()>(BuiltinCallDisposition::Dependency)
            );
        }
    }

    #[test]
    fn root_constructor_keeps_known_declaration_failures_mandatory() {
        let package = ["kotlin".to_owned()];
        let classes = [ClassScope {
            name: "Any",
            type_parameters: Vec::new(),
            expect: false,
        }];
        let signature = callable_signature(
            DeclarationContainer::<KotlinType> {
                package: &package,
                classes: &classes,
                native_interop_library: false,
            },
            &CallableShape {
                name: "<init>",
                contexts: Vec::new(),
                receiver: None,
                params: Vec::new(),
                vararg: None,
                type_parameters: Vec::new(),
                expect: false,
                placement: Placement::Ordinary,
            },
        )
        .unwrap();
        assert_eq!(
            root_constructor(&signature, || Ok::<(), &str>(())),
            Ok(true)
        );
        assert_eq!(
            root_constructor(&signature, || Err("ambiguous")),
            Err("ambiguous")
        );
        let foreign = KlibPublicIdSignature::classifier(crate::types::wk::any());
        assert_eq!(
            root_constructor(&foreign, || panic!("not a root operation")),
            Ok::<_, ()>(false)
        );
    }

    /// The member ids the Kotlin/Native 2.4.20 stdlib KLIB serializes for its calls to these
    /// operators.
    #[test]
    fn relations_are_signed_as_the_stdlib_calls_them() {
        let builtins = IrBuiltinOperators::new();
        let signed = builtins
            .operators
            .iter()
            .filter_map(|(signature, operator)| match operator {
                BuiltinOperator::Relation(relation) => Some((signature, relation)),
                _ => None,
            })
            .map(|(signature, relation)| {
                assert_eq!(signature.package().segments(), PACKAGE);
                assert_eq!(signature.mask(), 0);
                let [name] = signature.declaration().segments() else {
                    panic!("a built-in operator is a top-level declaration");
                };
                (
                    name.clone(),
                    relation.operand,
                    relation.operator,
                    signature.member_id().expect("a function has a member id"),
                )
            })
            .collect::<Vec<_>>();
        let stdlib = [
            ("less", Ty::Int, IrBinOp::Lt, 15_243_539_548_336_993_179),
            ("less", Ty::Long, IrBinOp::Lt, 11_229_592_551_388_186_192),
            ("less", Ty::Float, IrBinOp::Lt, 3_108_846_675_387_124_829),
            ("less", Ty::Double, IrBinOp::Lt, 6_515_268_044_613_540_054),
            ("greater", Ty::Int, IrBinOp::Gt, 10_306_676_650_683_172_728),
            ("greater", Ty::Long, IrBinOp::Gt, 14_989_184_280_288_315_174),
            ("greater", Ty::Float, IrBinOp::Gt, 9_724_039_108_225_158_906),
        ];
        for (name, operand, operator, member_id) in stdlib {
            assert!(
                signed.contains(&(name.to_owned(), operand, operator, member_id)),
                "{name}({operand:?}) is not signed {member_id}: {signed:?}"
            );
        }
        assert_eq!(signed.len(), RELATIONS.len() * OPERANDS.len());
    }

    /// The equality, negation and not-null assertion operators, with the member ids the Kotlin/Native 2.4.20 stdlib
    /// KLIB serializes for its calls to them. Which `ieee754equals` id belongs to which operand
    /// type is checked against the stdlib's own calls (`stdlib_built_in_calls_have_the_signed_operands`).
    #[test]
    fn equalities_negation_and_assertion_are_signed_as_the_stdlib_calls_them() {
        let builtins = IrBuiltinOperators::new();
        let mut signed = builtins
            .operators
            .iter()
            .filter(|(_, operator)| {
                !matches!(
                    operator,
                    BuiltinOperator::Relation(_)
                        | BuiltinOperator::IsNan { .. }
                        | BuiltinOperator::NumericConversion { .. }
                )
            })
            .map(|(signature, operator)| {
                assert_eq!(signature.mask(), 0);
                (
                    signature.package().segments().join("."),
                    signature.declaration().segments().join("."),
                    signature.member_id().expect("a function has a member id"),
                    *operator,
                )
            })
            .collect::<Vec<_>>();
        signed.sort_by_key(|(_, name, member_id, _)| (name.clone(), *member_id));
        let ieee = |operand| BuiltinOperator::Ieee754Equals { operand };
        assert_eq!(
            signed,
            [
                (
                    "kotlin".to_owned(),
                    "Boolean.not".to_owned(),
                    8_206_408_119_829_444_045,
                    BuiltinOperator::Not
                ),
                (
                    "kotlin.internal.ir".to_owned(),
                    "CHECK_NOT_NULL".to_owned(),
                    18_418_390_109_718_388_438,
                    BuiltinOperator::CheckNotNull
                ),
                (
                    "kotlin.internal.ir".to_owned(),
                    "EQEQ".to_owned(),
                    14_803_467_760_484_244_099,
                    BuiltinOperator::Equals
                ),
                (
                    "kotlin.internal.ir".to_owned(),
                    "EQEQEQ".to_owned(),
                    12_796_179_002_905_496_035,
                    BuiltinOperator::Identical
                ),
                (
                    "kotlin.internal.ir".to_owned(),
                    "dataClassArrayMemberHashCode".to_owned(),
                    1_313_450_872_384_774_067,
                    BuiltinOperator::DataClassArrayMember(DataClassArrayMember::HashCode)
                ),
                (
                    "kotlin.internal.ir".to_owned(),
                    "dataClassArrayMemberHashCode".to_owned(),
                    7_122_638_843_589_570_653,
                    BuiltinOperator::DataClassArrayMember(DataClassArrayMember::HashCode)
                ),
                (
                    "kotlin.internal.ir".to_owned(),
                    "dataClassArrayMemberToString".to_owned(),
                    6_964_999_878_285_616_846,
                    BuiltinOperator::DataClassArrayMember(DataClassArrayMember::ToString)
                ),
                (
                    "kotlin.internal.ir".to_owned(),
                    "dataClassArrayMemberToString".to_owned(),
                    11_342_481_618_934_126_410,
                    BuiltinOperator::DataClassArrayMember(DataClassArrayMember::ToString)
                ),
                (
                    "kotlin.internal.ir".to_owned(),
                    "ieee754equals".to_owned(),
                    4_100_363_687_899_162_055,
                    ieee(Ty::Double)
                ),
                (
                    "kotlin.internal.ir".to_owned(),
                    "ieee754equals".to_owned(),
                    13_180_658_955_541_877_466,
                    ieee(Ty::Float)
                ),
                (
                    "kotlin.internal.ir".to_owned(),
                    "noWhenBranchMatchedException".to_owned(),
                    4_817_835_423_198_531_271,
                    BuiltinOperator::NoWhenBranchMatched
                ),
            ]
        );
    }

    #[test]
    fn floating_is_nan_extensions_have_distinct_exact_signatures() {
        let builtins = IrBuiltinOperators::new();
        let signed = builtins
            .operators
            .iter()
            .filter_map(|(signature, operator)| match operator {
                BuiltinOperator::IsNan { operand } => Some((signature, *operand)),
                _ => None,
            })
            .collect::<Vec<_>>();
        assert_eq!(signed.len(), 2);
        assert_eq!(signed[0].0.package().segments(), ["kotlin"]);
        assert_eq!(signed[0].0.declaration().segments(), ["isNaN"]);
        assert_eq!(signed[1].0.package().segments(), ["kotlin"]);
        assert_eq!(signed[1].0.declaration().segments(), ["isNaN"]);
        assert!(signed.iter().any(|(_, operand)| *operand == Ty::Float));
        assert!(signed.iter().any(|(_, operand)| *operand == Ty::Double));
        assert_ne!(signed[0].0, signed[1].0);
    }
}
