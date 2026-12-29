use super::anonymous_object::MalformedType;
use super::class_roles::RegeneratedClass;
use super::*;
use crate::jvm::bytecode_passes::coroutines::markers::inline_call_marker;
use crate::jvm::method_node::{Category, Constant, LabelId, LocalVariable, TryCatchBlock};

const ACC_STATIC: u16 = 0x0008;

fn op(op: u8) -> Node {
    Node::Insn(Insn::Op(op))
}

fn var(op: u8, slot: u16) -> Node {
    Node::Insn(Insn::Var { op, slot })
}

fn temporaries(categories: &[Category]) -> Parameters {
    Parameters {
        parameters: categories
            .iter()
            .map(|&category| Parameter {
                category,
                binding: Binding::Temporary,
            })
            .collect(),
        captured: Vec::new(),
        capture_owners: Vec::new(),
        non_inline_suspend: Vec::new(),
    }
}

/// Objects are regenerated only by the call-site tests.
struct NoObjects;

impl AnonymousObjects for NoObjects {
    fn regenerate(
        &mut self,
        _class: &str,
        _desc: &str,
        _lambdas: &[ObjectLambda<'_>],
        _suspend_values: &[usize],
        _prior_classes: &[(String, String)],
    ) -> Result<RegeneratedObject, InlineError> {
        panic!("a body without anonymous objects regenerates none")
    }
}

/// A classpath that declares none of the classes a body names an anonymous object.
struct NoClasses;

impl ClassRoles for NoClasses {
    fn regenerated_class(&self, _internal: &str) -> Option<RegeneratedClass> {
        None
    }
}

/// A classpath whose class files declare exactly these classes anonymous.
struct AnonymousClasses(&'static [&'static str]);

impl ClassRoles for AnonymousClasses {
    fn regenerated_class(&self, internal: &str) -> Option<RegeneratedClass> {
        self.0
            .contains(&internal)
            .then_some(RegeneratedClass::AnonymousObject)
    }
}

/// A classpath whose class files declare exactly these classes SAM wrappers.
struct SamWrapperClasses(&'static [&'static str]);

impl ClassRoles for SamWrapperClasses {
    fn regenerated_class(&self, internal: &str) -> Option<RegeneratedClass> {
        self.0
            .contains(&internal)
            .then_some(RegeneratedClass::SamWrapper)
    }
}

const OBJECTS: AnonymousClasses = AnonymousClasses(&["lib/A$f$1", "lib/B$f$2"]);

/// Lines left as the callee's own.
struct OwnLines;

impl SourceLines for OwnLines {
    fn map(&mut self, line: u16) -> Option<u16> {
        Some(line)
    }
    fn synthetic(&mut self) -> Option<u16> {
        None
    }
    fn call_site(&self) -> Option<u16> {
        None
    }
}

/// [`inline`] of a call without lambdas, its lines left as the callee's.
fn inline_plain(
    callee: &MethodNode,
    parameters: &Parameters,
    inline_only: bool,
    frame_base: u16,
    reified_arguments: &crate::jvm::reified_arguments::ReifiedArguments,
) -> Result<MethodNode, InlineError> {
    inline(
        callee,
        parameters,
        &[],
        inline_only,
        frame_base,
        reified_arguments,
        InliningContext {
            lines: &mut OwnLines,
            classes: &NoClasses,
            objects: &mut NoObjects,
            enum_entries: &mut crate::jvm::reified_arguments::NoEnumEntriesReads,
            scopes: None,
            keep_finally_markers: false,
            enclosing_expansions: 0,
            coroutine_transformed: false,
        },
    )
}

fn local(name: &str, desc: &str, start: LabelId, end: LabelId, slot: u16) -> LocalVariable {
    LocalVariable {
        name: name.to_string(),
        desc: desc.to_string(),
        start,
        end,
        slot,
    }
}

/// `inline fun f(x: Int): Int { val y = x + 1; return y }` as kotlinc compiles it, with its
/// `$i$f$f` marker in slot 1 and `y` in slot 2.
fn plus_one() -> MethodNode {
    let mut node = MethodNode::new(ACC_STATIC, "f", "(I)I");
    let (start, body, end) = (node.new_label(), node.new_label(), node.new_label());
    node.nodes = vec![
        Node::Label(start),
        Node::Line { line: 3, start },
        op(0x03),
        var(0x36, 1),
        Node::Label(body),
        Node::Line {
            line: 4,
            start: body,
        },
        var(0x15, 0),
        op(0x04),
        op(0x60),
        var(0x36, 2),
        var(0x15, 2),
        op(0xac),
        Node::Label(end),
    ];
    node.local_variables = vec![
        local("x", "I", start, end, 0),
        local("$i$f$f", "I", body, end, 1),
        local("y", "I", body, end, 2),
    ];
    node.max_locals = 3;
    node
}

#[test]
fn a_body_moves_above_its_temporaries_and_renames_its_locals() {
    let inlined = inline_plain(
        &plus_one(),
        &temporaries(&[Category::Int]),
        false,
        5,
        &Default::default(),
    )
    .expect("inlines");
    let instructions: Vec<&Insn> = inlined.instructions().collect();
    assert_eq!(
        instructions,
        vec![
            &Insn::Op(0x00),
            &Insn::Op(0x03),
            &Insn::Var { op: 0x36, slot: 6 },
            &Insn::Var { op: 0x15, slot: 5 },
            &Insn::Op(0x04),
            &Insn::Op(0x60),
            &Insn::Var { op: 0x36, slot: 7 },
            &Insn::Var { op: 0x15, slot: 7 },
            &Insn::Op(0x00),
            &Insn::Jump {
                op: 0xa7,
                target: match inlined.nodes.last() {
                    Some(Node::Label(end)) => *end,
                    other => panic!("the inlined code ends with its end label, not {other:?}"),
                },
            },
        ]
    );
    let locals: Vec<(&str, u16)> = inlined
        .local_variables
        .iter()
        .map(|local| (local.name.as_str(), local.slot))
        .collect();
    assert_eq!(locals, vec![("x$iv", 5), ("$i$f$f", 6), ("y$iv", 7)]);
    let lines: Vec<u16> = inlined
        .nodes
        .iter()
        .filter_map(|node| match node {
            Node::Line { line, .. } => Some(*line),
            _ => None,
        })
        .collect();
    assert_eq!(lines, vec![3, 4]);
}

#[test]
fn an_inline_only_body_loses_its_debug_information_and_unloads_its_marker() {
    let inlined = inline_plain(
        &plus_one(),
        &temporaries(&[Category::Int]),
        true,
        5,
        &Default::default(),
    )
    .expect("inlines");
    assert!(inlined.local_variables.is_empty());
    assert!(!inlined
        .nodes
        .iter()
        .any(|node| matches!(node, Node::Line { .. })));
    let instructions: Vec<&Insn> = inlined.instructions().take(6).collect();
    // With the variable table gone, kotlinc's temporaries pass over the body runs before its
    // fake-variable cleanup: the marker store is a temporary nobody loads and becomes a `pop`
    // (the caller's stack peephole drops the pair later), and `y`'s store and load fold.
    assert_eq!(
        instructions,
        vec![
            &Insn::Op(0x00),
            &Insn::Op(0x03),
            &Insn::Op(0x57),
            &Insn::Var { op: 0x15, slot: 5 },
            &Insn::Op(0x04),
            &Insn::Op(0x60),
        ]
    );
}

#[test]
fn a_parameter_bound_to_a_caller_local_reads_it_and_keeps_no_entry() {
    let parameters = Parameters {
        parameters: vec![Parameter {
            category: Category::Int,
            binding: Binding::CallerLocal {
                slot: 2,
                category: Category::Int,
                checkcast: None,
            },
        }],
        captured: Vec::new(),
        capture_owners: Vec::new(),
        non_inline_suspend: Vec::new(),
    };
    let inlined =
        inline_plain(&plus_one(), &parameters, false, 5, &Default::default()).expect("inlines");
    let instructions: Vec<&Insn> = inlined.instructions().take(4).collect();
    assert_eq!(
        instructions,
        vec![
            &Insn::Op(0x00),
            &Insn::Op(0x03),
            &Insn::Var { op: 0x36, slot: 5 },
            &Insn::Var { op: 0x15, slot: 2 },
        ]
    );
    let names: Vec<&str> = inlined
        .local_variables
        .iter()
        .map(|l| l.name.as_str())
        .collect();
    assert_eq!(names, vec!["$i$f$f", "y$iv"]);
}

#[test]
fn an_own_local_follows_zero_temporaries_at_frame_zero() {
    let parameters = Parameters {
        parameters: vec![Parameter {
            category: Category::Int,
            binding: Binding::CallerLocal {
                slot: 2,
                category: Category::Int,
                checkcast: None,
            },
        }],
        captured: Vec::new(),
        capture_owners: Vec::new(),
        non_inline_suspend: Vec::new(),
    };
    let inlined =
        inline_plain(&plus_one(), &parameters, false, 0, &Default::default()).expect("inlines");
    let locals: Vec<(&str, u16)> = inlined
        .local_variables
        .iter()
        .map(|local| (local.name.as_str(), local.slot))
        .collect();
    assert_eq!(locals, vec![("$i$f$f", 0), ("y$iv", 1)]);
}

#[test]
fn a_return_under_other_values_stores_its_value_and_pops_the_rest() {
    // iconst_1; lconst_0; iconst_2; ireturn — a long and an int under the returned int.
    let mut node = MethodNode::new(ACC_STATIC, "g", "()I");
    node.nodes = vec![op(0x04), op(0x09), op(0x05), op(0xac)];
    node.max_locals = 0;
    let inlined =
        inline_plain(&node, &Parameters::default(), true, 4, &Default::default()).expect("inlines");
    let instructions: Vec<&Insn> = inlined.instructions().collect();
    assert_eq!(
        &instructions[1..4],
        &[&Insn::Op(0x04), &Insn::Op(0x09), &Insn::Op(0x05)]
    );
    assert_eq!(
        &instructions[4..8],
        &[
            &Insn::Var { op: 0x36, slot: 4 },
            &Insn::Op(0x58),
            &Insn::Op(0x57),
            &Insn::Var { op: 0x15, slot: 4 },
        ]
    );
}

#[test]
fn dead_code_and_parameter_checks_are_removed() {
    // aload_0; ldc "s"; checkNotNullParameter; aload_0; areturn; <dead> aconst_null; areturn
    let mut node = MethodNode::new(ACC_STATIC, "h", "(Ljava/lang/String;)Ljava/lang/String;");
    let handler = node.new_label();
    let (start, end) = (node.new_label(), node.new_label());
    node.nodes = vec![
        var(0x19, 0),
        Node::Insn(Insn::Ldc(Constant::String("s".into()))),
        Node::Insn(Insn::Method {
            op: 0xb8,
            owner: "kotlin/jvm/internal/Intrinsics".into(),
            name: "checkNotNullParameter".into(),
            desc: "(Ljava/lang/Object;Ljava/lang/String;)V".into(),
            interface: false,
        }),
        var(0x19, 0),
        op(0xb0),
        Node::Label(start),
        op(0x01),
        op(0xb0),
        Node::Label(end),
        Node::Label(handler),
    ];
    node.try_catch_blocks = vec![TryCatchBlock {
        start,
        end,
        handler,
        catch_type: None,
    }];
    node.max_locals = 1;
    let inlined = inline_plain(
        &node,
        &temporaries(&[Category::Reference]),
        true,
        0,
        &Default::default(),
    )
    .expect("inlines");
    let instructions: Vec<&Insn> = inlined.instructions().collect();
    assert_eq!(
        instructions[..2],
        [&Insn::Op(0x00), &Insn::Var { op: 0x19, slot: 0 }]
    );
    assert_eq!(instructions.len(), 4, "{instructions:?}");
    assert!(inlined.try_catch_blocks.is_empty());
}

/// `inline fun f(): String { try { try { throw E() } catch (e: Throwable) { throw E() } } catch
/// (e: Throwable) { return "" } }`: both tries open on a line, and each handler is reached only by
/// the exception its range throws.
#[test]
fn a_handler_reached_only_by_an_exception_survives() {
    let mut node = MethodNode::new(ACC_STATIC, "f", "()Ljava/lang/String;");
    let [outer, inner, inner_handler, outer_handler] = [(); 4].map(|()| node.new_label());
    let throw = || {
        [
            Node::Insn(Insn::Type {
                op: 0xbb,
                class: "java/lang/Exception".into(),
            }),
            op(0x59),
            method(0xb7, "java/lang/Exception", "<init>", "()V"),
            op(0xbf),
        ]
    };
    node.nodes = vec![
        Node::Label(outer),
        Node::Line {
            line: 3,
            start: outer,
        },
        op(0x00),
        Node::Label(inner),
        Node::Line {
            line: 4,
            start: inner,
        },
        op(0x00),
    ];
    node.nodes.extend(throw());
    node.nodes
        .extend([Node::Label(inner_handler), var(0x3a, 0)]);
    node.nodes.extend(throw());
    node.nodes.extend([
        Node::Label(outer_handler),
        var(0x3a, 0),
        Node::Insn(Insn::Ldc(Constant::String("".into()))),
        op(0xb0),
    ]);
    let block = |start, end, handler| TryCatchBlock {
        start,
        end,
        handler,
        catch_type: Some("java/lang/Throwable".into()),
    };
    node.try_catch_blocks = vec![
        block(inner, inner_handler, inner_handler),
        block(outer, outer_handler, outer_handler),
    ];
    node.max_locals = 1;
    let inlined =
        inline_plain(&node, &temporaries(&[]), false, 0, &Default::default()).expect("inlines");
    let instructions: Vec<&Insn> = inlined.instructions().collect();
    // The leading nop, the two try nops, three instructions of each `throw E()` and its athrow,
    // two catch stores, the ldc and the return turned into a jump to the end.
    assert_eq!(instructions.len(), 16, "{instructions:?}");
    assert_eq!(inlined.try_catch_blocks.len(), 2);
    let positions = preparation::label_positions(&inlined);
    for block in &inlined.try_catch_blocks {
        let start = positions[block.start.index()].expect("a placed start");
        assert_eq!(inlined.nodes[start + 1], op(0x00), "{:?}", inlined.nodes);
    }
}

#[test]
fn arguments_are_read_in_place_only_when_loaded_first_and_once() {
    let mut node = MethodNode::new(ACC_STATIC, "p", "(ILjava/lang/Object;)V");
    node.nodes = vec![
        var(0x15, 0),
        var(0x19, 1),
        var(0x19, 1),
        op(0x57),
        op(0x57),
        op(0xb1),
    ];
    assert!(can_inline_arguments_in_place(&node));
    node.nodes = vec![var(0x19, 1), var(0x15, 0), op(0x57), op(0x57), op(0xb1)];
    assert!(!can_inline_arguments_in_place(&node));

    node.nodes = vec![
        Node::Insn(Insn::Type {
            op: 0xbb,
            class: "Sample".into(),
        }),
        op(0x59),
        var(0x15, 0),
        var(0x19, 1),
        op(0xb1),
    ];
    assert!(can_inline_arguments_in_place(&node));
}

#[test]
fn a_loop_or_a_handler_needs_an_empty_stack() {
    let mut node = MethodNode::new(ACC_STATIC, "l", "()V");
    let head = node.new_label();
    node.nodes = vec![
        Node::Label(head),
        Node::Insn(Insn::Jump {
            op: 0xa7,
            target: head,
        }),
    ];
    assert!(requires_empty_stack_on_entry(&node));
    assert!(!requires_empty_stack_on_entry(&plus_one()));
}

#[test]
fn intrinsic_rewrites_require_the_exact_jvm_method_shape() {
    let method = |name: &str, desc: &str, interface: bool| {
        Node::Insn(Insn::Method {
            op: 0xb8,
            owner: "kotlin/jvm/internal/Intrinsics".into(),
            name: name.into(),
            desc: desc.into(),
            interface,
        })
    };

    let mut reified = MethodNode::new(ACC_STATIC, "r", "()V");
    // The exact marker is not refused here: the anonymous class it guards is copied and the
    // marker is removed. A different descriptor or an interface call is not that marker.
    reified.nodes = vec![method("needClassReification", "()V", false)];
    assert_eq!(unsupported_shape(&reified), None);
    reified.nodes = vec![method("needClassReification", "(I)V", false)];
    assert_eq!(unsupported_shape(&reified), None);
    reified.nodes = vec![method("needClassReification", "()V", true)];
    assert_eq!(unsupported_shape(&reified), None);

    let mut null_check = MethodNode::new(ACC_STATIC, "n", "(Ljava/lang/Object;)V");
    null_check.nodes = vec![
        var(0x19, 0),
        Node::Insn(Insn::Ldc(Constant::String("value".into()))),
        method(
            "checkNotNullParameter",
            "(Ljava/lang/Object;Ljava/lang/String;)V",
            false,
        ),
        var(0x19, 0),
        op(0x57),
        op(0xb1),
    ];
    assert!(can_inline_arguments_in_place(&null_check));
    null_check.nodes[2] = method("checkNotNullParameter", "()V", false);
    assert!(!can_inline_arguments_in_place(&null_check));
    null_check.nodes[2] = method(
        "checkNotNullParameter",
        "(Ljava/lang/Object;Ljava/lang/String;)V",
        true,
    );
    assert!(!can_inline_arguments_in_place(&null_check));
}

fn method(op: u8, owner: &str, name: &str, desc: &str) -> Node {
    Node::Insn(Insn::Method {
        op,
        owner: owner.to_string().into(),
        name: name.to_string().into(),
        desc: desc.to_string().into(),
        interface: op == 0xb9,
    })
}

fn checkcast(class: &str) -> Node {
    Node::Insn(Insn::Type {
        op: 0xc0,
        class: class.to_string().into(),
    })
}

/// `inline fun f(block: (Int) -> Int): Int = block(1)` as kotlinc compiles it.
fn apply_to_one() -> MethodNode {
    let mut node = MethodNode::new(ACC_STATIC, "f", "(Lkotlin/jvm/functions/Function1;)I");
    let (start, end) = (node.new_label(), node.new_label());
    node.nodes = vec![
        Node::Label(start),
        Node::Line { line: 7, start },
        var(0x19, 0),
        op(0x04),
        method(
            0xb8,
            "java/lang/Integer",
            "valueOf",
            "(I)Ljava/lang/Integer;",
        ),
        method(
            0xb9,
            "kotlin/jvm/functions/Function1",
            "invoke",
            "(Ljava/lang/Object;)Ljava/lang/Object;",
        ),
        checkcast("java/lang/Number"),
        method(0xb6, "java/lang/Number", "intValue", "()I"),
        op(0xac),
        Node::Label(end),
    ];
    node.local_variables = vec![local(
        "block",
        "Lkotlin/jvm/functions/Function1;",
        start,
        end,
        0,
    )];
    node.max_locals = 1;
    node.max_stack = 2;
    node
}

/// `{ it + base }`, capturing an `Int` `base`: its parameter in slot 0, the captured value in 1.
fn plus_captured() -> Lambda {
    let mut node = MethodNode::new(ACC_STATIC, "f$lambda", "(II)I");
    let (start, end) = (node.new_label(), node.new_label());
    node.nodes = vec![
        Node::Label(start),
        Node::Line { line: 2, start },
        var(0x15, 0),
        var(0x15, 1),
        op(0x60),
        op(0xac),
        Node::Label(end),
    ];
    node.local_variables = vec![local("it", "I", start, end, 0)];
    node.max_locals = 2;
    node.max_stack = 2;
    Lambda {
        node,
        parameter_types: vec!["I".to_string()],
        return_type: "I".to_string(),
        value_class_parameters: vec![None],
        value_class_return: None,
        captured: 0..1,
        capture_names: vec![Some("$base".to_string())],
        default_class: None,
        suspend: false,
        generated_return_landing: false,
    }
}

#[test]
fn an_invoke_of_an_inline_lambda_becomes_the_lambdas_body() {
    let parameters = Parameters {
        parameters: vec![Parameter {
            category: Category::Reference,
            binding: Binding::Lambda(0),
        }],
        captured: vec![Parameter {
            category: Category::Int,
            binding: Binding::CallerLocal {
                slot: 2,
                category: Category::Int,
                checkcast: None,
            },
        }],
        capture_owners: vec![0],
        non_inline_suspend: Vec::new(),
    };
    assert_eq!(
        super::keeps_lambda_as_value(&apply_to_one(), &parameters, &NoClasses),
        Ok(false)
    );
    let inlined = inline(
        &apply_to_one(),
        &parameters,
        &[plus_captured()],
        false,
        5,
        &Default::default(),
        InliningContext {
            lines: &mut OwnLines,
            classes: &NoClasses,
            objects: &mut NoObjects,
            enum_entries: &mut crate::jvm::reified_arguments::NoEnumEntriesReads,
            scopes: None,
            keep_finally_markers: false,
            enclosing_expansions: 0,
            coroutine_transformed: false,
        },
    )
    .expect("inlines");
    let instructions: Vec<Node> = inlined
        .instructions()
        .filter(|insn| !matches!(insn, Insn::Jump { .. }))
        .cloned()
        .map(Node::Insn)
        .collect();
    assert_eq!(
        instructions,
        vec![
            op(0x00),
            op(0x04),
            method(
                0xb8,
                "java/lang/Integer",
                "valueOf",
                "(I)Ljava/lang/Integer;"
            ),
            // The argument, coerced back to the lambda's `Int` and stored above the body's
            // parameters (the lambda and its captured value), then the lambda's body reading it
            // and the caller's `base`, bracketed for FixStack.
            checkcast("java/lang/Number"),
            method(0xb6, "java/lang/Number", "intValue", "()I"),
            var(0x36, 5),
            inline_call_marker(true),
            var(0x15, 5),
            var(0x15, 2),
            op(0x60),
            op(0x00),
            method(
                0xb8,
                "java/lang/Integer",
                "valueOf",
                "(I)Ljava/lang/Integer;"
            ),
            inline_call_marker(false),
            checkcast("java/lang/Number"),
            method(0xb6, "java/lang/Number", "intValue", "()I"),
            op(0x00),
        ]
    );
    let locals: Vec<(&str, u16)> = inlined
        .local_variables
        .iter()
        .map(|local| (local.name.as_str(), local.slot))
        .collect();
    assert_eq!(locals, vec![("it", 5)]);
    let lines: Vec<u16> = inlined
        .nodes
        .iter()
        .filter_map(|node| match node {
            Node::Line { line, .. } => Some(*line),
            _ => None,
        })
        .collect();
    // The body's line, the lambda's, and the body's again after the lambda.
    assert_eq!(lines, vec![7, 2, 7]);
}

#[test]
fn a_lambda_passed_to_another_call_is_not_inlined() {
    // `inline fun f(block: (Int) -> Int) = keep(block)`: the lambda leaves as a value.
    let mut callee = MethodNode::new(ACC_STATIC, "f", "(Lkotlin/jvm/functions/Function1;)V");
    let start = callee.new_label();
    callee.nodes = vec![
        Node::Label(start),
        var(0x19, 0),
        method(
            0xb8,
            "Keeper",
            "keep",
            "(Lkotlin/jvm/functions/Function1;)V",
        ),
        op(0xb1),
    ];
    callee.max_locals = 1;
    callee.max_stack = 1;
    let parameters = Parameters {
        parameters: vec![Parameter {
            category: Category::Reference,
            binding: Binding::Lambda(0),
        }],
        captured: vec![Parameter {
            category: Category::Int,
            binding: Binding::CallerLocal {
                slot: 2,
                category: Category::Int,
                checkcast: None,
            },
        }],
        capture_owners: vec![0],
        non_inline_suspend: Vec::new(),
    };
    // The route is decided from this fact before the body is inlined.
    assert_eq!(
        super::keeps_lambda_as_value(&callee, &parameters, &NoClasses),
        Ok(true)
    );
    let inlined = inline(
        &callee,
        &parameters,
        &[plus_captured()],
        false,
        5,
        &Default::default(),
        InliningContext {
            lines: &mut OwnLines,
            classes: &NoClasses,
            objects: &mut NoObjects,
            enum_entries: &mut crate::jvm::reified_arguments::NoEnumEntriesReads,
            scopes: None,
            keep_finally_markers: false,
            enclosing_expansions: 0,
            coroutine_transformed: false,
        },
    );
    assert_eq!(inlined.err(), Some(InlineError::LambdaParameterAccess));
}

/// `inline fun f(block: (Int) -> Int): Int = 10 + block(1)`: the invoke finds `10` under it.
fn ten_plus_apply_to_one() -> MethodNode {
    let mut node = apply_to_one();
    let first_load = node
        .nodes
        .iter()
        .position(|node| matches!(node, Node::Insn(Insn::Var { op: 0x19, .. })))
        .expect("the lambda is loaded");
    node.nodes.insert(
        first_load,
        Node::Insn(Insn::Int {
            op: 0x10,
            operand: 10,
        }),
    );
    let result = node
        .nodes
        .iter()
        .position(|node| matches!(node, Node::Insn(Insn::Op(0xac))))
        .expect("the result is returned");
    node.nodes.insert(result, op(0x60));
    node.max_stack = 3;
    node
}

#[test]
fn a_lambda_invoked_over_a_stacked_value_is_bracketed_for_fix_stack() {
    let parameters = Parameters {
        parameters: vec![Parameter {
            category: Category::Reference,
            binding: Binding::Lambda(0),
        }],
        captured: vec![Parameter {
            category: Category::Int,
            binding: Binding::CallerLocal {
                slot: 2,
                category: Category::Int,
                checkcast: None,
            },
        }],
        capture_owners: vec![0],
        non_inline_suspend: Vec::new(),
    };
    let inlined = inline(
        &ten_plus_apply_to_one(),
        &parameters,
        &[plus_captured()],
        false,
        5,
        &Default::default(),
        InliningContext {
            lines: &mut OwnLines,
            classes: &NoClasses,
            objects: &mut NoObjects,
            enum_entries: &mut crate::jvm::reified_arguments::NoEnumEntriesReads,
            scopes: None,
            keep_finally_markers: false,
            enclosing_expansions: 0,
            coroutine_transformed: false,
        },
    )
    .expect("inlines");
    let instructions: Vec<Node> = inlined
        .instructions()
        .filter(|insn| !matches!(insn, Insn::Jump { .. }))
        .cloned()
        .map(Node::Insn)
        .collect();
    // `MethodInliner` brackets the lambda for the caller's FixStack, which saves the `10` the body
    // left under the invoke; the stack is followed as FixStack will leave it: empty inside the
    // bracket, the `10` back under the lambda's result after it.
    assert_eq!(
        instructions,
        vec![
            op(0x00),
            Node::Insn(Insn::Int {
                op: 0x10,
                operand: 10
            }),
            op(0x04),
            method(
                0xb8,
                "java/lang/Integer",
                "valueOf",
                "(I)Ljava/lang/Integer;"
            ),
            checkcast("java/lang/Number"),
            method(0xb6, "java/lang/Number", "intValue", "()I"),
            var(0x36, 5),
            inline_call_marker(true),
            var(0x15, 5),
            var(0x15, 2),
            op(0x60),
            op(0x00),
            method(
                0xb8,
                "java/lang/Integer",
                "valueOf",
                "(I)Ljava/lang/Integer;"
            ),
            inline_call_marker(false),
            checkcast("java/lang/Number"),
            method(0xb6, "java/lang/Number", "intValue", "()I"),
            op(0x60),
            op(0x00),
        ]
    );
    let shapes = crate::jvm::method_node::stack_shapes(&inlined).expect("the stack is followed");
    let around = |marker: &Node| {
        let at = inlined
            .nodes
            .iter()
            .position(|node| node == marker)
            .expect("the marker is placed");
        (shapes[at].clone(), shapes[at + 1].clone())
    };
    assert_eq!(
        around(&inline_call_marker(true)),
        (Some(vec![Category::Int]), Some(vec![]))
    );
    assert_eq!(
        around(&inline_call_marker(false)),
        (
            Some(vec![Category::Reference]),
            Some(vec![Category::Int, Category::Reference])
        )
    );
}

/// Regenerates the `n`th object as `Main$g$$inlined$f$n` with an `n`-`int` constructor, recording
/// what it was asked to copy.
#[derive(Default)]
struct NumberingObjects {
    asked: Vec<(String, String)>,
    singletons: Vec<String>,
    same_module: bool,
}

impl AnonymousObjects for NumberingObjects {
    fn same_module(&self) -> bool {
        self.same_module
    }

    fn regenerate(
        &mut self,
        class: &str,
        desc: &str,
        lambdas: &[ObjectLambda<'_>],
        _suspend_values: &[usize],
        _prior_classes: &[(String, String)],
    ) -> Result<RegeneratedObject, InlineError> {
        self.asked.push((class.to_string(), desc.to_string()));
        let n = self.asked.len();
        Ok(RegeneratedObject {
            name: format!("Main$g$$inlined$f${n}"),
            constructor_desc: format!("({})V", "I".repeat(n)),
            lambda_order: (0..lambdas.len()).collect(),
            reified_parameters_remain: false,
        })
    }

    fn regenerate_singleton(
        &mut self,
        class: &str,
        _prior_classes: &[(String, String)],
    ) -> Result<RegeneratedObject, InlineError> {
        self.singletons.push(class.to_string());
        let n = self.singletons.len();
        Ok(RegeneratedObject {
            name: format!("Main$g$$inlined$f${n}"),
            constructor_desc: "()V".to_string(),
            lambda_order: Vec::new(),
            reified_parameters_remain: false,
        })
    }
}

fn new(class: &str) -> Node {
    Node::Insn(Insn::Type {
        op: 0xbb,
        class: class.to_string().into(),
    })
}

fn init(owner: &str, desc: &str) -> Node {
    Node::Insn(Insn::Method {
        op: 0xb7,
        owner: owner.to_string().into(),
        name: "<init>".to_string().into(),
        desc: desc.to_string().into(),
        interface: false,
    })
}

/// The class each `new` and the owner and descriptor of each `<init>` call in `node`.
fn constructions(node: &MethodNode) -> Vec<String> {
    node.instructions()
        .filter_map(|insn| match insn {
            Insn::Type { op: 0xbb, class } => Some(format!("new {class}")),
            Insn::Method {
                owner, name, desc, ..
            } if name == "<init>" => Some(format!("init {owner}{desc}")),
            _ => None,
        })
        .collect()
}

#[test]
fn a_nested_construction_pairs_each_new_with_the_call_that_initializes_it() {
    // `A(B())`: A's `new` comes first, B's constructor call first.
    let mut node = MethodNode::new(ACC_STATIC, "f", "()V");
    node.nodes = vec![
        new("lib/A$f$1"),
        op(0x59),
        new("lib/B$f$2"),
        op(0x59),
        init("lib/B$f$2", "()V"),
        init("lib/A$f$1", "(Ljava/lang/Object;)V"),
        op(0x57),
        op(0xb1),
    ];
    let mut objects = NumberingObjects::default();
    object_regeneration::regenerate_objects(
        &mut node,
        &Parameters::default(),
        &[],
        &OBJECTS,
        &mut objects,
    )
    .expect("regenerates");
    assert_eq!(
        objects.asked,
        [
            ("lib/A$f$1".to_string(), "(Ljava/lang/Object;)V".to_string()),
            ("lib/B$f$2".to_string(), "()V".to_string()),
        ]
    );
    assert_eq!(
        constructions(&node),
        [
            "new Main$g$$inlined$f$1",
            "new Main$g$$inlined$f$2",
            "init Main$g$$inlined$f$2(II)V",
            "init Main$g$$inlined$f$1(I)V",
        ]
    );
}

#[test]
fn a_same_module_body_reuses_an_object_only_its_reification_marker_regenerates() {
    // `A()` then `needClassReification(); B()`: kotlinc's `shouldRegenerate(sameModule = true)`.
    let mut node = MethodNode::new(ACC_STATIC, "f", "()V");
    node.nodes = vec![
        new("lib/A$f$1"),
        op(0x59),
        init("lib/A$f$1", "()V"),
        op(0x57),
        Node::Insn(Insn::Method {
            op: 0xb8,
            owner: "kotlin/jvm/internal/Intrinsics".to_string().into(),
            name: "needClassReification".to_string().into(),
            desc: "()V".to_string().into(),
            interface: false,
        }),
        new("lib/B$f$2"),
        op(0x59),
        init("lib/B$f$2", "()V"),
        op(0x57),
        op(0xb1),
    ];
    let mut objects = NumberingObjects {
        same_module: true,
        ..NumberingObjects::default()
    };
    object_regeneration::regenerate_objects(
        &mut node,
        &Parameters::default(),
        &[],
        &OBJECTS,
        &mut objects,
    )
    .expect("regenerates");
    assert_eq!(
        objects.asked,
        [("lib/B$f$2".to_string(), "()V".to_string())]
    );
    assert_eq!(
        constructions(&node),
        [
            "new lib/A$f$1",
            "init lib/A$f$1()V",
            "new Main$g$$inlined$f$1",
            "init Main$g$$inlined$f$1(I)V",
        ]
    );
}

/// An ordinary allocation between the marker and the anonymous object does not consume the marker:
/// the anonymous object is still the one specialized, not reused.
#[test]
fn an_ordinary_allocation_leaves_the_reification_marker_to_the_anonymous_object() {
    let mut node = MethodNode::new(ACC_STATIC, "f", "()V");
    node.nodes = vec![
        reification_marker(),
        new("lib/Plain"),
        op(0x59),
        init("lib/Plain", "()V"),
        op(0x57),
        new("lib/B$f$2"),
        op(0x59),
        init("lib/B$f$2", "()V"),
        op(0x57),
        op(0xb1),
    ];
    let mut objects = NumberingObjects {
        same_module: true,
        ..NumberingObjects::default()
    };
    object_regeneration::regenerate_objects(
        &mut node,
        &Parameters::default(),
        &[],
        &OBJECTS,
        &mut objects,
    )
    .expect("regenerates");
    assert_eq!(
        objects.asked,
        [("lib/B$f$2".to_string(), "()V".to_string())]
    );
    assert_eq!(
        constructions(&node),
        [
            "new lib/Plain",
            "init lib/Plain()V",
            "new Main$g$$inlined$f$1",
            "init Main$g$$inlined$f$1(I)V",
        ]
    );
}

/// An ordinary singleton load between the marker and the anonymous object does not consume the
/// marker either.
#[test]
fn an_ordinary_singleton_leaves_the_reification_marker_to_the_anonymous_object() {
    let mut node = MethodNode::new(ACC_STATIC, "f", "()V");
    node.nodes = vec![
        reification_marker(),
        instance_load("lib/Plain"),
        op(0x57),
        new("lib/B$f$2"),
        op(0x59),
        init("lib/B$f$2", "()V"),
        op(0x57),
        op(0xb1),
    ];
    let mut objects = NumberingObjects {
        same_module: true,
        ..NumberingObjects::default()
    };
    object_regeneration::regenerate_objects(
        &mut node,
        &Parameters::default(),
        &[],
        &OBJECTS,
        &mut objects,
    )
    .expect("regenerates");
    assert_eq!(
        objects.asked,
        [("lib/B$f$2".to_string(), "()V".to_string())]
    );
    assert_eq!(
        constructions(&node),
        ["new Main$g$$inlined$f$1", "init Main$g$$inlined$f$1(I)V"]
    );
}

#[test]
fn two_outstanding_instances_of_one_class_each_get_their_own_copy() {
    // `A(A())` of one original class: the inner instance is initialized first.
    let mut node = MethodNode::new(ACC_STATIC, "f", "()V");
    node.nodes = vec![
        new("lib/A$f$1"),
        op(0x59),
        new("lib/A$f$1"),
        op(0x59),
        init("lib/A$f$1", "()V"),
        init("lib/A$f$1", "(Ljava/lang/Object;)V"),
        op(0x57),
        op(0xb1),
    ];
    let mut objects = NumberingObjects::default();
    object_regeneration::regenerate_objects(
        &mut node,
        &Parameters::default(),
        &[],
        &OBJECTS,
        &mut objects,
    )
    .expect("regenerates");
    assert_eq!(
        objects.asked,
        [
            ("lib/A$f$1".to_string(), "(Ljava/lang/Object;)V".to_string()),
            ("lib/A$f$1".to_string(), "()V".to_string()),
        ]
    );
    assert_eq!(
        constructions(&node),
        [
            "new Main$g$$inlined$f$1",
            "new Main$g$$inlined$f$2",
            "init Main$g$$inlined$f$2(II)V",
            "init Main$g$$inlined$f$1(I)V",
        ]
    );
}

#[test]
fn a_constructor_call_without_its_new_is_refused() {
    let mut node = MethodNode::new(ACC_STATIC, "f", "(Ljava/lang/Object;)V");
    node.max_locals = 1;
    node.nodes = vec![var(0x19, 0), init("lib/A$f$1", "()V"), op(0xb1)];
    assert_eq!(
        object_regeneration::regenerate_objects(
            &mut node,
            &Parameters::default(),
            &[],
            &OBJECTS,
            &mut NumberingObjects::default()
        ),
        Err(InlineError::UnpairedAnonymousObject)
    );
}

#[test]
fn a_new_no_constructor_call_initializes_is_refused() {
    let mut node = MethodNode::new(ACC_STATIC, "f", "()V");
    node.nodes = vec![new("lib/A$f$1"), op(0x57), op(0xb1)];
    assert_eq!(
        object_regeneration::regenerate_objects(
            &mut node,
            &Parameters::default(),
            &[],
            &OBJECTS,
            &mut NumberingObjects::default()
        ),
        Err(InlineError::UnpairedAnonymousObject)
    );
}

#[test]
fn a_malformed_descriptor_at_the_call_site_declines_the_regeneration() {
    let mut node = MethodNode::new(ACC_STATIC, "f", "()V");
    node.nodes = vec![
        new("lib/A$f$1"),
        op(0x59),
        init("lib/A$f$1", "()V"),
        op(0x01),
        Node::Insn(Insn::Field {
            op: 0xb5,
            owner: "lib/A$f$1".to_string().into(),
            name: "x".to_string().into(),
            desc: "Llib/A$f$1".to_string().into(),
        }),
        op(0xb1),
    ];
    assert_eq!(
        object_regeneration::regenerate_objects(
            &mut node,
            &Parameters::default(),
            &[],
            &OBJECTS,
            &mut NumberingObjects::default()
        ),
        Err(InlineError::Regeneration(RegenerationError::Malformed(
            MalformedType("Llib/A$f$1".to_string())
        )))
    );
}

/// A class is regenerated because its class file declares it anonymous, not because its name ends
/// in `$<number>`: a body constructing a class the classpath declares otherwise keeps its `new`.
#[test]
fn a_class_spelled_like_an_anonymous_object_is_not_regenerated() {
    let mut node = MethodNode::new(ACC_STATIC, "f", "()V");
    node.nodes = vec![
        new("lib/A$f$1"),
        op(0x59),
        init("lib/A$f$1", "()V"),
        op(0x57),
        op(0xb1),
    ];
    assert!(!constructs_regenerated_object(&node, &NoClasses));
    let mut objects = NumberingObjects::default();
    object_regeneration::regenerate_objects(
        &mut node,
        &Parameters::default(),
        &[],
        &NoClasses,
        &mut objects,
    )
    .expect("keeps the construction");
    assert!(objects.asked.is_empty());
    assert_eq!(constructions(&node), ["new lib/A$f$1", "init lib/A$f$1()V"]);
}

#[test]
fn a_sam_wrapper_is_a_constructed_copy_but_not_an_anonymous_singleton() {
    const WRAPPER: &str = "lib/LibKt$sam$i$java_util_function_Supplier$0";
    let classes = SamWrapperClasses(&[WRAPPER]);
    let mut construction = MethodNode::new(ACC_STATIC, "f", "()V");
    construction.nodes = vec![
        new(WRAPPER),
        op(0x59),
        init(WRAPPER, "()V"),
        op(0x57),
        op(0xb1),
    ];
    assert!(constructs_regenerated_object(&construction, &classes));
    let mut objects = NumberingObjects::default();
    object_regeneration::regenerate_objects(
        &mut construction,
        &Parameters::default(),
        &[],
        &classes,
        &mut objects,
    )
    .expect("copies the SAM wrapper construction");
    assert_eq!(objects.asked, [(WRAPPER.to_string(), "()V".to_string())]);

    let mut singleton = MethodNode::new(ACC_STATIC, "f", "()V");
    singleton.nodes = vec![instance_load(WRAPPER), op(0x57), op(0xb1)];
    object_regeneration::regenerate_objects(
        &mut singleton,
        &Parameters::default(),
        &[],
        &classes,
        &mut objects,
    )
    .expect("leaves a SAM wrapper INSTANCE load alone");
    assert!(objects.singletons.is_empty());
    assert!(singleton.instructions().any(
        |insn| matches!(insn, Insn::Field { owner, name, .. } if owner == WRAPPER && name == "INSTANCE")
    ));
}

/// Only a `new` constructs: a `checkcast` to a regenerated class names it without building one.
#[test]
fn a_cast_to_a_regenerated_class_is_not_a_construction() {
    const WRAPPER: &str = "lib/LibKt$sam$i$java_util_function_Supplier$0";
    let classes = SamWrapperClasses(&[WRAPPER]);
    let mut node = MethodNode::new(ACC_STATIC, "f", "(Ljava/lang/Object;)V");
    node.nodes = vec![
        Node::Insn(Insn::Var { op: 0x19, slot: 0 }),
        Node::Insn(Insn::Type {
            op: 0xc0,
            class: WRAPPER.to_string().into(),
        }),
        op(0x57),
        op(0xb1),
    ];
    assert!(!constructs_regenerated_object(&node, &classes));
}

fn reification_marker() -> Node {
    Node::Insn(Insn::Method {
        op: 0xb8,
        owner: "kotlin/jvm/internal/Intrinsics".into(),
        name: "needClassReification".into(),
        desc: "()V".into(),
        interface: false,
    })
}

fn instance_load(owner: &str) -> Node {
    Node::Insn(Insn::Field {
        op: 0xb2,
        owner: owner.to_string().into(),
        name: "INSTANCE".to_string().into(),
        desc: format!("L{owner};").into(),
    })
}

/// `getstatic INSTANCE` of an anonymous object is copied, and the `needClassReification` that
/// preceded it is removed once that copy is the only class the body names.
#[test]
fn an_anonymous_singleton_is_copied_and_the_reification_marker_goes() {
    let mut node = MethodNode::new(ACC_STATIC, "f", "()V");
    node.nodes = vec![reification_marker(), instance_load("lib/A$f$1"), op(0xb1)];
    let mut objects = NumberingObjects::default();
    object_regeneration::regenerate_objects(
        &mut node,
        &Parameters::default(),
        &[],
        &AnonymousClasses(&["lib/A$f$1"]),
        &mut objects,
    )
    .expect("copies the singleton");
    assert_eq!(objects.singletons, ["lib/A$f$1"]);
    let fields: Vec<String> = node
        .instructions()
        .filter_map(|insn| match insn {
            Insn::Field {
                owner, name, desc, ..
            } if name == "INSTANCE" => Some(format!("{owner} {desc}")),
            _ => None,
        })
        .collect();
    assert_eq!(
        fields,
        ["Main$g$$inlined$f$1 LMain$g$$inlined$f$1;".to_string()]
    );
    assert!(!node.instructions().any(|insn| {
        matches!(insn, Insn::Method { name, .. } if name == "needClassReification")
    }));
}

/// A marker whose object the class roles do not authenticate as an anonymous object names one this
/// stage cannot copy: its reified operations would stay unspecialized and throw, so the inline is
/// refused.
#[test]
fn a_reified_class_left_in_place_refuses_the_inline() {
    struct Marked;
    impl ClassRoles for Marked {
        fn regenerated_class(&self, _internal: &str) -> Option<RegeneratedClass> {
            None
        }
    }
    let mut node = MethodNode::new(ACC_STATIC, "f", "()V");
    node.nodes = vec![reification_marker(), instance_load("lib/Kept"), op(0xb1)];
    assert_eq!(
        object_regeneration::regenerate_objects(
            &mut node,
            &Parameters::default(),
            &[],
            &Marked,
            &mut NumberingObjects::default(),
        ),
        Err(InlineError::UnreifiedClass)
    );
}

/// A class literal between the marker and the object it marks does not consume the marker
/// (kotlinc's `awaitClassReification` waits for the next anonymous object), so an unauthenticated
/// object after it still refuses the inline.
#[test]
fn a_reified_class_left_in_place_behind_an_intervening_reference_refuses_the_inline() {
    struct Marked;
    impl ClassRoles for Marked {
        fn regenerated_class(&self, _internal: &str) -> Option<RegeneratedClass> {
            None
        }
    }
    let mut node = MethodNode::new(ACC_STATIC, "f", "()V");
    node.nodes = vec![
        reification_marker(),
        Node::Insn(Insn::Ldc(Constant::Class("lib/Unrelated".into()))),
        op(0x57),
        instance_load("lib/Marked"),
        op(0xb1),
    ];
    assert_eq!(
        object_regeneration::regenerate_objects(
            &mut node,
            &Parameters::default(),
            &[],
            &Marked,
            &mut NumberingObjects::default(),
        ),
        Err(InlineError::UnreifiedClass)
    );
}

#[test]
fn inline_caller_keeps_spliced_finally_markers() {
    use crate::jvm::bytecode_passes::coroutines::markers::{
        int_constant_insn, is_finally_marker, INLINE_MARKER_CLASS,
    };

    let marker = |name: &str| {
        Node::Insn(Insn::Method {
            op: 0xb8,
            owner: INLINE_MARKER_CLASS.to_string().into(),
            name: name.to_string().into(),
            desc: "(I)V".to_string().into(),
            interface: false,
        })
    };
    let mut callee = MethodNode::new(ACC_STATIC, "f", "()V");
    callee.nodes = vec![
        Node::Insn(int_constant_insn(1)),
        marker("finallyStart"),
        op(0x00),
        Node::Insn(int_constant_insn(1)),
        marker("finallyEnd"),
        op(0xb1),
    ];

    let stripped = inline(
        &callee,
        &Parameters::default(),
        &[],
        false,
        0,
        &Default::default(),
        InliningContext {
            lines: &mut OwnLines,
            classes: &NoClasses,
            objects: &mut NoObjects,
            enum_entries: &mut crate::jvm::reified_arguments::NoEnumEntriesReads,
            scopes: None,
            keep_finally_markers: false,
            enclosing_expansions: 0,
            coroutine_transformed: false,
        },
    )
    .expect("inlines without finally markers");
    assert_eq!(
        stripped
            .nodes
            .iter()
            .filter(|node| is_finally_marker(node))
            .count(),
        0
    );

    let kept = inline(
        &callee,
        &Parameters::default(),
        &[],
        false,
        0,
        &Default::default(),
        InliningContext {
            lines: &mut OwnLines,
            classes: &NoClasses,
            objects: &mut NoObjects,
            enum_entries: &mut crate::jvm::reified_arguments::NoEnumEntriesReads,
            scopes: None,
            keep_finally_markers: true,
            enclosing_expansions: 0,
            coroutine_transformed: false,
        },
    )
    .expect("inlines keeping finally markers");
    assert_eq!(
        kept.nodes
            .iter()
            .filter(|node| is_finally_marker(node))
            .count(),
        2
    );
}

#[test]
fn inline_lambda_coerces_nullable_and_non_null_value_classes_around_invoke() {
    let mut callee = MethodNode::new(
        ACC_STATIC,
        "apply",
        "(Ljava/lang/Object;Lkotlin/jvm/functions/Function1;)Ljava/lang/Object;",
    );
    let (start, end) = (callee.new_label(), callee.new_label());
    callee.nodes = vec![
        Node::Label(start),
        Node::Line { line: 10, start },
        var(0x19, 1),
        var(0x19, 0),
        method(
            0xb9,
            "kotlin/jvm/functions/Function1",
            "invoke",
            "(Ljava/lang/Object;)Ljava/lang/Object;",
        ),
        op(0xb0),
        Node::Label(end),
    ];
    callee.local_variables = vec![
        local("x", "Ljava/lang/Object;", start, end, 0),
        local("block", "Lkotlin/jvm/functions/Function1;", start, end, 1),
    ];
    callee.max_locals = 2;
    callee.max_stack = 2;

    let build_lambda = |nullable: bool| {
        let mut node = MethodNode::new(
            ACC_STATIC,
            "apply$lambda",
            "(Ljava/lang/String;)Ljava/lang/String;",
        );
        let (l_start, l_end) = (node.new_label(), node.new_label());
        node.nodes = vec![
            Node::Label(l_start),
            Node::Line {
                line: 20,
                start: l_start,
            },
            var(0x19, 0),
            op(0xb0),
            Node::Label(l_end),
        ];
        node.max_locals = 1;
        node.max_stack = 1;
        Lambda {
            node,
            parameter_types: vec!["Ljava/lang/String;".to_string()],
            return_type: "Ljava/lang/String;".to_string(),
            value_class_parameters: vec![Some(ValueClassCoercion {
                class: "Name".to_string(),
                nullable,
            })],
            value_class_return: Some(ValueClassCoercion {
                class: "Name".to_string(),
                nullable,
            }),
            captured: 0..0,
            capture_names: Vec::new(),
            default_class: None,
            suspend: false,
            generated_return_landing: false,
        }
    };

    let parameters = Parameters {
        parameters: vec![
            Parameter {
                category: Category::Reference,
                binding: Binding::Temporary,
            },
            Parameter {
                category: Category::Reference,
                binding: Binding::Lambda(0),
            },
        ],
        captured: Vec::new(),
        capture_owners: Vec::new(),
        non_inline_suspend: Vec::new(),
    };

    let nullable_inlined = inline(
        &callee,
        &parameters,
        &[build_lambda(true)],
        false,
        0,
        &Default::default(),
        InliningContext {
            lines: &mut OwnLines,
            classes: &NoClasses,
            objects: &mut NoObjects,
            enum_entries: &mut crate::jvm::reified_arguments::NoEnumEntriesReads,
            scopes: None,
            keep_finally_markers: false,
            enclosing_expansions: 0,
            coroutine_transformed: false,
        },
    )
    .expect("nullable value-class lambda inlines");

    let insns: Vec<&Insn> = nullable_inlined.instructions().collect();
    let ifnull_positions: Vec<(usize, LabelId)> = insns
        .iter()
        .enumerate()
        .filter_map(|(i, insn)| match insn {
            Insn::Jump { op: 0xc6, target } => Some((i, *target)),
            _ => None,
        })
        .collect();
    assert_eq!(ifnull_positions.len(), 2);

    // Parameter coercion before astore:
    // checkcast Name; dup; ifnull L_null; invokevirtual Name.unbox-impl; goto L_done; [L_null:] pop; aconst_null
    let (param_ifnull, param_null_label) = ifnull_positions[0];
    assert_eq!(
        insns[param_ifnull - 2],
        &Insn::Type {
            op: 0xc0,
            class: "Name".to_string().into()
        }
    );
    assert_eq!(insns[param_ifnull - 1], &Insn::Op(0x59)); // dup
    assert_eq!(
        insns[param_ifnull + 1],
        &Insn::Method {
            op: 0xb6,
            owner: "Name".to_string().into(),
            name: "unbox-impl".to_string().into(),
            desc: "()Ljava/lang/String;".to_string().into(),
            interface: false,
        }
    );
    assert!(matches!(
        insns[param_ifnull + 2],
        Insn::Jump { op: 0xa7, .. }
    ));
    assert_eq!(insns[param_ifnull + 3], &Insn::Op(0x57)); // pop
    assert_eq!(insns[param_ifnull + 4], &Insn::Op(0x01)); // aconst_null
    let pop_node_idx = nullable_inlined
        .nodes
        .iter()
        .position(|n| matches!(n, Node::Insn(Insn::Op(0x57))))
        .expect("param pop present");
    assert_eq!(
        nullable_inlined.nodes[pop_node_idx - 1],
        Node::Label(param_null_label)
    );

    // Result coercion after body:
    // dup; ifnull L_null; invokestatic Name.box-impl; goto L_done; [L_null:] pop; aconst_null
    let (ret_ifnull, _) = ifnull_positions[1];
    assert_eq!(insns[ret_ifnull - 1], &Insn::Op(0x59)); // dup
    assert_eq!(
        insns[ret_ifnull + 1],
        &Insn::Method {
            op: 0xb8,
            owner: "Name".to_string().into(),
            name: "box-impl".to_string().into(),
            desc: "(Ljava/lang/String;)LName;".to_string().into(),
            interface: false,
        }
    );
    assert!(matches!(insns[ret_ifnull + 2], Insn::Jump { op: 0xa7, .. }));
    assert_eq!(insns[ret_ifnull + 3], &Insn::Op(0x57)); // pop
    assert_eq!(insns[ret_ifnull + 4], &Insn::Op(0x01)); // aconst_null

    let non_null_inlined = inline(
        &callee,
        &parameters,
        &[build_lambda(false)],
        false,
        0,
        &Default::default(),
        InliningContext {
            lines: &mut OwnLines,
            classes: &NoClasses,
            objects: &mut NoObjects,
            enum_entries: &mut crate::jvm::reified_arguments::NoEnumEntriesReads,
            scopes: None,
            keep_finally_markers: false,
            enclosing_expansions: 0,
            coroutine_transformed: false,
        },
    )
    .expect("non-null value-class lambda inlines");
    assert!(
        !non_null_inlined
            .instructions()
            .any(|insn| matches!(insn, Insn::Jump { op: 0xc6, .. } | Insn::Op(0x01))),
        "non-null value-class coercion must not emit null guards"
    );
    assert!(non_null_inlined.instructions().any(|insn| {
        matches!(
            insn,
            Insn::Method { op: 0xb6, owner, name, .. } if owner == "Name" && name == "unbox-impl"
        )
    }));
    assert!(non_null_inlined.instructions().any(|insn| {
        matches!(
            insn,
            Insn::Method { op: 0xb8, owner, name, .. } if owner == "Name" && name == "box-impl"
        )
    }));
}
