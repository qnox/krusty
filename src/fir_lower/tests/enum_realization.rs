//! The shared enum realization ([`crate::backend::enums`]) over whole programs lowered from
//! source: what it makes of each enum, and every use it rewrites. The pass's own tests build their
//! IR by hand; these keep the source forms (a secondary constructor, a constant with a body, a
//! companion, and function, constructor and annotation defaults) at the lowering boundary.

use crate::ir::{Callee, ClassId, ExprId, FunId, IrConst, IrExpr, IrFile};
use crate::types::{type_name, Ty, TypeName};

fn lowered(source: &str) -> IrFile {
    let mut ir = super::lower_single_source_with_jvm_stdlib(source, "Enums");
    crate::backend::enums::realize(
        &mut ir,
        crate::backend::enums::Contract::KotlinNative,
        None,
        &mut crate::backend::DependencyExportSignatures::default(),
    )
    .expect("the Native contract builds its own list");
    ir
}

fn entries_type(classifier: TypeName) -> Ty {
    Ty::obj_args("kotlin/enums/EnumEntries", &[Ty::obj_name(classifier)])
}

/// Every function default and every constructor default (primary and secondary) of the file.
fn defaults(ir: &IrFile) -> Vec<ExprId> {
    let mut defaults: Vec<ExprId> = (0..ir.functions.len())
        .map(|function| FunId::try_from(function).expect("too many functions"))
        .filter_map(|function| ir.param_defaults(function))
        .flatten()
        .flatten()
        .copied()
        .collect();
    for class in &ir.classes {
        if class.has_primary_ctor {
            if let Some(primary) = ir.class_ctor_defaults_name(class.fq_name_id()) {
                defaults.extend(primary.iter().flatten().copied());
            }
        }
        for constructor in &class.secondary_ctors {
            defaults.extend(constructor.defaults.iter().flatten().copied());
        }
    }
    defaults
}

const COLORS: &str = "\
enum class Color(val rgb: Int = 0) {
    RED(1), GREEN, BLUE(3) { override fun bright() = true };
    constructor(text: String) : this(text.length)
    open fun bright() = false
    companion object { val first = RED }
}

enum class Shade { LIGHT, DARK }

fun box(): String {
    val c = Color.GREEN
    val all = Color.values()
    val found = Color.valueOf(\"RED\")
    val list = Color.entries
    return if (c == Color.GREEN && all.size == 3 && found == Color.RED && list.size == 3) \"OK\" else \"fail\"
}
";

fn class(ir: &IrFile, name: &str) -> ClassId {
    ir.class_id_by_name(type_name(name))
        .expect("the class is lowered")
}

fn function(ir: &IrFile, name: &str) -> FunId {
    ir.functions
        .iter()
        .position(|function| function.name == name)
        .unwrap_or_else(|| panic!("no function `{name}`")) as FunId
}

fn body(ir: &IrFile, function: FunId) -> ExprId {
    ir.functions[function as usize]
        .body
        .expect("a realized function has a body")
}

fn statements(ir: &IrFile, block: ExprId) -> Vec<ExprId> {
    match ir.expr(block) {
        IrExpr::Block { stmts, .. } => stmts.clone(),
        other => panic!("not a block: {other:?}"),
    }
}

/// The emitted expressions of `ir` that are still one of the four enum use nodes.
fn remaining_uses(ir: &IrFile) -> usize {
    crate::ir::emitted_body_roots(ir)
        .into_iter()
        .flat_map(|root| crate::ir::value_namespace_expressions(ir, root))
        .filter(|&expression| {
            matches!(
                ir.expr(expression),
                IrExpr::EnumEntry { .. }
                    | IrExpr::EnumValues { .. }
                    | IrExpr::EnumValueOf { .. }
                    | IrExpr::EnumEntries { .. }
            )
        })
        .count()
}

/// The initializer's guarded build and the handler's statements: `if (!initialized) try { build }
/// catch (t: Throwable) { reset; throw t }`.
fn initializer_parts(ir: &IrFile, initializer: FunId) -> (Vec<ExprId>, Vec<ExprId>, u32) {
    let [when] = statements(ir, body(ir, initializer))[..] else {
        panic!("the initializer is one guarded build");
    };
    let IrExpr::When { branches, .. } = ir.expr(when) else {
        panic!("the build is guarded by the flag");
    };
    let [(Some(_), guarded)] = branches[..] else {
        panic!("one guarded branch and no else");
    };
    let IrExpr::Try { body, catches, .. } = ir.expr(guarded) else {
        panic!("the build is protected");
    };
    let [catch] = &catches[..] else {
        panic!("one handler");
    };
    assert_eq!(catch.ty, Ty::obj_name(type_name("kotlin/Throwable")));
    (statements(ir, *body), statements(ir, catch.body), catch.var)
}

#[test]
fn every_use_of_an_enum_of_this_file_is_realized() {
    let ir = lowered(COLORS);
    assert_eq!(remaining_uses(&ir), 0);
    let color = class(&ir, "Color");
    let shade = class(&ir, "Shade");
    assert_eq!(
        ir.enum_initializers.get(&color),
        Some(&function(&ir, "Color$initEntries"))
    );
    assert_eq!(
        ir.enum_initializers.get(&shade),
        Some(&function(&ir, "Shade$initEntries"))
    );
}

/// The constants an initializer's build constructs, in order: each one's published slot, name,
/// ordinal and construction.
fn constructed(ir: &IrFile, build: &[ExprId]) -> Vec<(u32, String, u32, ExprId)> {
    build
        .iter()
        .filter_map(|&statement| match ir.expr(statement) {
            IrExpr::EnumConstant {
                name,
                ordinal,
                construction,
                published,
                ..
            } => Some((
                published.expect("a constant is published before it is constructed"),
                name.to_string(),
                *ordinal,
                *construction,
            )),
            _ => None,
        })
        .collect()
}

#[test]
fn the_initializer_publishes_every_constant_then_constructs_each_then_entries_then_the_companion() {
    let ir = lowered(COLORS);
    let initializer = function(&ir, "Color$initEntries");
    let (build, reset, caught) = initializer_parts(&ir, initializer);

    // The flag first, so a constructor reaching back into the enum does not start it again.
    let IrExpr::SetStatic { index: flag, value } = ir.expr(build[0]) else {
        panic!("the flag is set first");
    };
    assert!(matches!(
        ir.expr(*value),
        IrExpr::Const(IrConst::Boolean(true))
    ));

    // Then every constant allocated and published, before any constructor runs: an instance of
    // the enum, or of the constant's body subclass.
    let subclass = ir.classes[class(&ir, "Color") as usize].enum_entries[2]
        .subclass
        .expect("BLUE has a body");
    let published: Vec<(u32, crate::types::TypeName)> = build[1..4]
        .iter()
        .map(|&statement| match ir.expr(statement) {
            IrExpr::SetStatic { index, value } => match ir.expr(*value) {
                IrExpr::EnumAllocation { instance, .. } => (*index, *instance),
                other => panic!("a constant's allocation: {other:?}"),
            },
            other => panic!("a constant's publication: {other:?}"),
        })
        .collect();
    let instances: Vec<_> = published.iter().map(|(_, instance)| *instance).collect();
    assert_eq!(
        instances,
        [type_name("Color"), type_name("Color"), subclass]
    );

    // Then each constructed in place, in declaration order.
    let constants = constructed(&ir, &build[4..]);
    let names: Vec<(&str, u32)> = constants
        .iter()
        .map(|(_, name, ordinal, _)| (name.as_str(), *ordinal))
        .collect();
    assert_eq!(names, [("RED", 0), ("GREEN", 1), ("BLUE", 2)]);
    let slots: Vec<u32> = constants.iter().map(|(slot, ..)| *slot).collect();
    let publications: Vec<u32> = published.iter().map(|(slot, _)| *slot).collect();
    assert_eq!(slots, publications);

    // `RED(1)` supplies its argument, `GREEN` leaves it to its default, and `BLUE` is built
    // through its body's subclass, which carries the arguments itself.
    let IrExpr::New {
        internal,
        args,
        ctor_params,
        defaults,
        ..
    } = ir.expr(constants[0].3)
    else {
        panic!("a constant is a construction");
    };
    assert_eq!(
        (*internal, args.len(), ctor_params, &defaults[..]),
        (type_name("Color"), 1, &None, &[][..])
    );
    let IrExpr::New { args, defaults, .. } = ir.expr(constants[1].3) else {
        panic!("a constant is a construction");
    };
    assert_eq!((args.len(), &defaults[..]), (0, &[0][..]));
    let IrExpr::New { internal, args, .. } = ir.expr(constants[2].3) else {
        panic!("a constant is a construction");
    };
    assert_eq!((*internal, args.len()), (subclass, 0));

    // After the constants: the entries list over their slots, then the companion.
    let tail = &build[build.len() - 2..];
    let IrExpr::SetStatic {
        index: entries,
        value,
    } = ir.expr(tail[0])
    else {
        panic!("entries follow the constants");
    };
    let IrExpr::EnumEntriesList { values, .. } = ir.expr(*value) else {
        panic!("the entries list");
    };
    assert_eq!(array_slots(&ir, *values), slots);
    assert!(matches!(
        ir.expr(tail[1]),
        IrExpr::SingletonValue { classifier }
            if ir.classes[class(&ir, "Color") as usize].companion_class == Some(*classifier)
    ));

    // A failure withdraws everything and rethrows what it caught.
    let cleared: Vec<(u32, bool)> = reset[..reset.len() - 1]
        .iter()
        .map(|&statement| match ir.expr(statement) {
            IrExpr::SetStatic { index, value } => (
                *index,
                matches!(ir.expr(*value), IrExpr::Const(IrConst::Null)),
            ),
            other => panic!("the reset only writes slots: {other:?}"),
        })
        .collect();
    let mut expected = vec![(*flag, false)];
    expected.extend(slots.iter().map(|&slot| (slot, true)));
    expected.push((*entries, true));
    assert_eq!(cleared, expected);
    let IrExpr::Throw { operand } = ir.expr(reset[reset.len() - 1]) else {
        panic!("the reset rethrows");
    };
    assert!(matches!(ir.expr(*operand), IrExpr::GetValue(var) if *var == caught));
}

/// The slots a `values` array reads, in order.
fn array_slots(ir: &IrFile, array: ExprId) -> Vec<u32> {
    let IrExpr::Vararg {
        elements, spreads, ..
    } = ir.expr(array)
    else {
        panic!("a fresh array literal");
    };
    assert!(spreads.iter().all(|spread| !spread));
    elements
        .iter()
        .map(|&element| match ir.expr(element) {
            IrExpr::GetStatic(slot) => *slot,
            other => panic!("an element reads a slot: {other:?}"),
        })
        .collect()
}

fn calls_initializer(ir: &IrFile, statement: ExprId, initializer: FunId) -> bool {
    matches!(
        ir.expr(statement),
        IrExpr::Call { callee, args, .. }
            if matches!(**callee, Callee::Local { function, .. } if function == initializer)
                && args.is_empty()
    )
}

#[test]
fn values_and_value_of_build_the_enum_first() {
    let ir = lowered(COLORS);
    let initializer = function(&ir, "Shade$initEntries");

    let (build, ..) = initializer_parts(&ir, initializer);
    let slots: Vec<u32> = constructed(&ir, &build)
        .iter()
        .map(|(slot, ..)| *slot)
        .collect();

    // A fresh array, each constant stored at its own ordinal, visiting them in name order, as
    // Kotlin/Native's `valuesForEnum` does over its name-sorted `VALUES`.
    let values = statements(&ir, body(&ir, function(&ir, "Shade$values")));
    assert!(calls_initializer(&ir, values[0], initializer));
    let IrExpr::Variable {
        index: array,
        init: Some(fresh),
        ..
    } = ir.expr(values[1])
    else {
        panic!("values() declares its array");
    };
    assert!(matches!(
        ir.expr(*fresh),
        IrExpr::NewArray { size, .. } if matches!(ir.expr(*size), IrExpr::Const(IrConst::Int(2)))
    ));
    let stored: Vec<u32> = values[2..values.len() - 1]
        .iter()
        .map(|&statement| match ir.expr(statement) {
            IrExpr::Call {
                callee,
                dispatch_receiver: Some(target),
                args,
            } => {
                assert!(matches!(
                    **callee,
                    Callee::Intrinsic {
                        operation: crate::ir::IrIntrinsic::ArraySet,
                        ..
                    }
                ));
                assert!(matches!(ir.expr(*target), IrExpr::GetValue(index) if index == array));
                let [ordinal, element] = args[..] else {
                    panic!("a store of one element at an index");
                };
                let IrExpr::Call {
                    callee,
                    dispatch_receiver: Some(constant),
                    ..
                } = ir.expr(ordinal)
                else {
                    panic!("the index is the constant's ordinal");
                };
                assert!(matches!(
                    **callee,
                    Callee::Intrinsic {
                        operation: crate::ir::IrIntrinsic::EnumOrdinal,
                        ..
                    }
                ));
                let (IrExpr::GetStatic(read), IrExpr::GetStatic(slot)) =
                    (ir.expr(*constant), ir.expr(element))
                else {
                    panic!("the constant is read from its slot");
                };
                assert_eq!(read, slot);
                *slot
            }
            other => panic!("an element store: {other:?}"),
        })
        .collect();
    assert_eq!(stored, [slots[1], slots[0]], "DARK, then LIGHT");
    assert!(matches!(
        ir.expr(values[values.len() - 1]),
        IrExpr::Return(Some(answer)) if matches!(ir.expr(*answer), IrExpr::GetValue(index) if index == array)
    ));

    let value_of = function(&ir, "Shade$valueOf");
    assert_eq!(ir.functions[value_of as usize].params, [Ty::String]);
    let statements = statements(&ir, body(&ir, value_of));
    assert!(calls_initializer(&ir, statements[0], initializer));
    let IrExpr::Return(Some(selected)) = ir.expr(statements[1]) else {
        panic!("valueOf answers the selected constant");
    };
    let IrExpr::When { branches, .. } = ir.expr(*selected) else {
        panic!("a comparison per constant");
    };
    let compared: Vec<String> = branches
        .iter()
        .filter_map(|(condition, _)| *condition)
        .map(|condition| match ir.expr(condition) {
            IrExpr::Equality { lhs, rhs, .. } => {
                assert!(matches!(ir.expr(*lhs), IrExpr::GetValue(0)));
                match ir.expr(*rhs) {
                    IrExpr::Const(IrConst::String(text)) => text.to_lossy(),
                    other => panic!("compared with a name: {other:?}"),
                }
            }
            other => panic!("an equality: {other:?}"),
        })
        .collect();
    assert_eq!(compared, ["LIGHT", "DARK"]);
    let (None, missing) = branches[branches.len() - 1] else {
        panic!("the last branch is the failure");
    };
    assert!(matches!(
        ir.expr(missing),
        IrExpr::NoSuchEnumConstant { name, .. } if matches!(ir.expr(*name), IrExpr::GetValue(0))
    ));
}

#[test]
fn a_constant_read_builds_the_enum_and_reads_its_slot() {
    let ir = lowered(
        "enum class Shade { LIGHT, DARK }\n\
         fun box(): String = if (Shade.DARK.ordinal == 1) \"OK\" else \"fail\"\n",
    );
    let initializer = function(&ir, "Shade$initEntries");
    let reads: Vec<(Vec<ExprId>, ExprId)> = crate::ir::emitted_body_roots(&ir)
        .into_iter()
        .filter(|&root| root == body(&ir, function(&ir, "box")))
        .flat_map(|root| crate::ir::value_namespace_expressions(&ir, root))
        .filter_map(|expression| match ir.expr(expression) {
            IrExpr::Block {
                stmts,
                value: Some(value),
            } if matches!(ir.expr(*value), IrExpr::GetStatic(_)) => Some((stmts.clone(), *value)),
            _ => None,
        })
        .collect();
    let [(stmts, value)] = &reads[..] else {
        panic!("one constant read: {reads:?}");
    };
    // The call is made only while the enum is not built.
    let IrExpr::When { branches, .. } = ir.expr(stmts[0]) else {
        panic!("the read tests the enum's flag first");
    };
    assert!(
        matches!(&branches[..], [(Some(_), build)] if calls_initializer(&ir, *build, initializer))
    );
    let (build, ..) = initializer_parts(&ir, initializer);
    let dark = constructed(&ir, &build)
        .iter()
        .find_map(|(slot, name, ..)| (name == "DARK").then_some(*slot))
        .expect("DARK has a slot");
    assert!(matches!(ir.expr(*value), IrExpr::GetStatic(slot) if *slot == dark));
}

#[test]
fn an_enum_another_file_declares_keeps_its_use_nodes() {
    let mut ir = crate::fir_lower::tests::lower_single_source_with_jvm_stdlib(
        "enum class Shade { LIGHT }\nfun box(): String = \"OK\"\n",
        "Enums",
    );
    let elsewhere = ir.add_expr(IrExpr::EnumEntry {
        classifier: type_name("other/Elsewhere"),
        name: "ONE".into(),
        self_receiver: None,
    });
    let root = body(&ir, function(&ir, "box"));
    let IrExpr::Block { stmts, .. } = &mut ir.exprs[root as usize] else {
        panic!("box has a block body");
    };
    stmts.push(elsewhere);
    crate::backend::enums::realize(
        &mut ir,
        crate::backend::enums::Contract::KotlinNative,
        None,
        &mut crate::backend::DependencyExportSignatures::default(),
    )
    .expect("the Native contract builds its own list");
    assert!(matches!(ir.expr(elsewhere), IrExpr::EnumEntry { .. }));
}

/// `enumEntries<E>()`, once inline specialization has named the enum, calls the same `entries`
/// getter as `E.entries`, which runs the initializer and answers the list it stored.
#[test]
fn the_enum_entries_intrinsic_calls_the_entries_getter() {
    let mut ir = crate::fir_lower::tests::lower_single_source_with_jvm_stdlib(
        "enum class Shade { LIGHT, DARK }\nfun box(): String = \"OK\"\n",
        "Enums",
    );
    let shade = type_name("Shade");
    let intrinsic = ir.add_expr(IrExpr::Call {
        callee: Box::new(Callee::Intrinsic {
            operation: crate::ir::IrIntrinsic::EnumEntries {
                classifier: Ty::obj_name(shade),
            },
            ret: entries_type(shade),
        }),
        dispatch_receiver: None,
        args: Vec::new(),
    });
    let root = body(&ir, function(&ir, "box"));
    let IrExpr::Block { stmts, .. } = &mut ir.exprs[root as usize] else {
        panic!("box has a block body");
    };
    stmts.push(intrinsic);
    crate::backend::enums::realize(
        &mut ir,
        crate::backend::enums::Contract::KotlinNative,
        None,
        &mut crate::backend::DependencyExportSignatures::default(),
    )
    .expect("the Native contract builds its own list");

    let initializer = function(&ir, "Shade$initEntries");
    let (build, ..) = initializer_parts(&ir, initializer);
    let entries = build
        .iter()
        .find_map(|&statement| match ir.expr(statement) {
            IrExpr::SetStatic { index, value }
                if matches!(ir.expr(*value), IrExpr::EnumEntriesList { .. }) =>
            {
                Some(*index)
            }
            _ => None,
        })
        .expect("the entries are stored");
    let getter = function(&ir, "Shade$entries");
    assert!(matches!(
        ir.expr(intrinsic),
        IrExpr::Call { callee, .. }
            if matches!(&**callee, Callee::Local { function, .. } if *function == getter)
    ));
    let [build, answer] = statements(&ir, body(&ir, getter))[..] else {
        panic!("the getter builds the enum, then answers the list");
    };
    assert!(calls_initializer(&ir, build, initializer));
    let IrExpr::Return(Some(value)) = ir.expr(answer) else {
        panic!("the getter answers the list");
    };
    assert!(matches!(ir.expr(*value), IrExpr::GetStatic(slot) if *slot == entries));
}

/// A default is evaluated by the target, in an entry or a constructor's frame, so an enum constant
/// it reads is realized like one in a body.
#[test]
fn defaults_reading_a_constant_are_realized() {
    let ir = lowered(
        "enum class Shade { LIGHT, DARK }\n\
         fun pick(shade: Shade = Shade.DARK) = shade\n\
         class Holder(val shade: Shade = Shade.LIGHT)\n\
         annotation class Tagged(val shade: Shade = Shade.DARK)\n\
         fun box(): String = if (pick() == Holder().shade) \"fail\" else \"OK\"\n",
    );
    let defaults = defaults(&ir);
    assert_eq!(defaults.len(), 3);
    let reads: Vec<bool> = defaults
        .iter()
        .map(|&default| {
            crate::ir::value_namespace_expressions(&ir, default)
                .into_iter()
                .any(|expression| matches!(ir.expr(expression), IrExpr::EnumEntry { .. }))
        })
        .collect();
    assert_eq!(reads, [false, false, false]);
}
