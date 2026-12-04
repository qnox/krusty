//! kotlinc's `NegatedJumpsMethodTransformer`: a conditional jump over a `goto`,
//! `if<cond> L; goto E; L:`, becomes the negated jump to the `goto`'s target, `if<!cond> E; L:`.
//!
//! kotlinc requires the `goto` to be the jump's next node and the jump's label the `goto`'s next
//! one. Its labels are normalized first, and ASM only creates a label something refers to, so a
//! label no jump, switch, line number, protected range or local variable names does not separate
//! the three here, and labels standing together count as one.
//!
//! A label a jump, line number, protected range or local variable named when the method arrived
//! stays a node of kotlinc's list however its references change, so `retained` labels keep
//! separating the three even once the `goto` passes have redirected every jump away from them.
//!
//! A jump or `goto` to a `pinned` label is left alone (see `redundant_gotos`).

use std::collections::BTreeSet;

use crate::jvm::method_node::{Insn, LabelId, MethodNode, Node};

const GOTO: u8 = 0xa7;

fn negated(op: u8) -> Option<u8> {
    Some(match op {
        // `ifeq`/`ifne`, `iflt`/`ifge`, `ifgt`/`ifle`, `if_icmpeq`/`if_icmpne`, …: pairs of
        // consecutive opcodes starting at an odd one.
        0x99..=0xa6 if op % 2 == 1 => op + 1,
        0x99..=0xa6 => op - 1,
        0xc6 => 0xc7,
        0xc7 => 0xc6,
        _ => return None,
    })
}

/// The `goto`'s target and position when the conditional jump at node `at` is one to negate.
fn negatable(
    method: &MethodNode,
    at: usize,
    pinned: &BTreeSet<LabelId>,
    retained: &BTreeSet<LabelId>,
) -> Option<(LabelId, usize)> {
    let nodes = &method.nodes;
    let Node::Insn(Insn::Jump { op, target: over }) = nodes[at] else {
        return None;
    };
    negated(op)?;
    if pinned.contains(&over) {
        return None;
    }
    let goto = at
        + 1
        + nodes[at + 1..]
            .iter()
            .position(|node| !matches!(node, Node::Label(_)))?;
    let Node::Insn(Insn::Jump {
        op: GOTO,
        target: to,
    }) = nodes[goto]
    else {
        return None;
    };
    if pinned.contains(&to) {
        return None;
    }
    if goto > at + 1 {
        let referenced = method.referenced_labels();
        let separated = nodes[at + 1..goto]
            .iter()
            .any(|node| matches!(node, Node::Label(label) if referenced.contains(label) || retained.contains(label)));
        if separated {
            return None;
        }
    }
    // The jump's own label is the node right after the `goto`: kotlinc compares that node with the
    // jump's label. Labels the method arrived with that stand together are one node, so those
    // never separate them, but a label named by anything, or one the method arrived with, stands
    // between them as a node of its own when only one of the two is a label the optimizer made
    // (the label after a threaded comparison).
    let referenced = method.referenced_labels();
    let mut follows = false;
    for node in &nodes[goto + 1..] {
        match node {
            Node::Label(label) if *label == over => {
                follows = true;
                break;
            }
            Node::Label(label)
                if (referenced.contains(label) || retained.contains(label))
                    && !(retained.contains(label) && retained.contains(&over)) =>
            {
                break
            }
            Node::Label(_) => {}
            Node::Line { .. } | Node::Insn(_) => break,
        }
    }
    follows.then_some((to, goto))
}

/// Negate every conditional jump over a `goto` in `method`, leaving jumps to a `pinned` label
/// alone and treating `retained` labels as nodes in the way; `true` when anything changed.
pub(crate) fn negate(
    method: &mut MethodNode,
    pinned: &BTreeSet<LabelId>,
    retained: &BTreeSet<LabelId>,
) -> bool {
    let mut changed = false;
    let mut at = 0;
    while at + 1 < method.nodes.len() {
        if let Some((to, goto)) = negatable(method, at, pinned, retained) {
            let Node::Insn(Insn::Jump { op, .. }) = method.nodes[at] else {
                unreachable!("negatable returns only for a jump");
            };
            method.nodes[at] = Node::Insn(Insn::Jump {
                op: negated(op).expect("negatable checked the opcode"),
                target: to,
            });
            method.nodes.remove(goto);
            changed = true;
        }
        at += 1;
    }
    changed
}

#[cfg(test)]
mod tests {
    use super::*;

    const IFNULL: u8 = 0xc6;
    const IFNONNULL: u8 = 0xc7;
    const IFEQ: u8 = 0x99;

    /// `insns` with a label before each and one past the end; `Err((op, k))` jumps to label `k`.
    fn body(insns: &[Result<u8, (u8, usize)>]) -> (MethodNode, Vec<LabelId>) {
        let mut method = MethodNode::new(0x0009, "f", "(Ljava/lang/Object;)Ljava/lang/Object;");
        let labels: Vec<LabelId> = (0..=insns.len()).map(|_| method.new_label()).collect();
        for (k, insn) in insns.iter().enumerate() {
            method.nodes.push(Node::Label(labels[k]));
            method.nodes.push(Node::Insn(match *insn {
                Ok(op) => Insn::Op(op),
                Err((op, to)) => Insn::Jump {
                    op,
                    target: labels[to],
                },
            }));
        }
        method.nodes.push(Node::Label(labels[insns.len()]));
        (method, labels)
    }

    fn null_check() -> (MethodNode, Vec<LabelId>) {
        // `…; dup; ifnull 3; goto 5; 3: pop; 4: aconst_null; 5: areturn`
        body(&[
            Ok(0x59),
            Err((IFNULL, 3)),
            Err((GOTO, 5)),
            Ok(0x57),
            Ok(0x01),
            Ok(0xb0),
        ])
    }

    #[test]
    fn a_null_check_over_a_goto_becomes_its_negation() {
        let (mut method, labels) = null_check();
        assert!(negate(&mut method, &BTreeSet::new(), &BTreeSet::new()));
        let insns: Vec<Insn> = method.instructions().cloned().collect();
        assert_eq!(
            insns,
            vec![
                Insn::Op(0x59),
                Insn::Jump {
                    op: IFNONNULL,
                    target: labels[5],
                },
                Insn::Op(0x57),
                Insn::Op(0x01),
                Insn::Op(0xb0),
            ]
        );
    }

    #[test]
    fn a_line_number_on_the_goto_keeps_both() {
        let (mut method, labels) = null_check();
        let at = method
            .nodes
            .iter()
            .position(|node| *node == Node::Label(labels[2]))
            .expect("placed");
        method.nodes.insert(
            at + 1,
            Node::Line {
                line: 7,
                start: labels[2],
            },
        );
        assert!(!negate(&mut method, &BTreeSet::new(), &BTreeSet::new()));
    }

    #[test]
    fn an_unreferenced_label_between_them_does_not_separate_them() {
        // The `goto`'s own label is named by nothing, as ASM would not have created it.
        let (mut method, _) = null_check();
        assert!(negate(&mut method, &BTreeSet::new(), &BTreeSet::new()));
    }

    #[test]
    fn a_label_the_method_arrived_with_still_separates_them() {
        // The `goto`'s own label was named by an earlier jump the `goto` passes have since
        // redirected, but kotlinc's list still holds its node between the jump and the `goto`.
        let (mut method, labels) = null_check();
        assert!(!negate(
            &mut method,
            &BTreeSet::new(),
            &BTreeSet::from([labels[2]])
        ));
    }

    #[test]
    fn a_jump_over_a_goto_to_a_pinned_label_is_kept() {
        let (mut method, labels) = null_check();
        assert!(!negate(
            &mut method,
            &BTreeSet::from([labels[5]]),
            &BTreeSet::new()
        ));
        let (mut method, labels) = null_check();
        assert!(!negate(
            &mut method,
            &BTreeSet::from([labels[3]]),
            &BTreeSet::new()
        ));
    }

    #[test]
    fn a_jump_whose_target_is_not_right_after_the_goto_is_kept() {
        let (mut method, _) = body(&[
            Ok(0x1a),
            Err((IFEQ, 4)),
            Err((GOTO, 5)),
            Ok(0x04),
            Ok(0xac),
            Ok(0xb1),
        ]);
        assert!(!negate(&mut method, &BTreeSet::new(), &BTreeSet::new()));
    }

    /// `if<cond> over; goto exit; <labels>; over:` with `labels` between the `goto` and `over`.
    fn jump_over_goto_before(labels_between: usize) -> (MethodNode, Vec<LabelId>, LabelId) {
        let mut method = MethodNode::new(0x0009, "f", "(I)I");
        let (exit, over) = (method.new_label(), method.new_label());
        let between: Vec<LabelId> = (0..labels_between).map(|_| method.new_label()).collect();
        method.nodes.push(Node::Insn(Insn::Jump {
            op: IFEQ,
            target: over,
        }));
        method.nodes.push(Node::Insn(Insn::Jump {
            op: GOTO,
            target: exit,
        }));
        method
            .nodes
            .extend(between.iter().map(|label| Node::Label(*label)));
        method.nodes.push(Node::Label(over));
        method.nodes.push(Node::Insn(Insn::Op(0x04)));
        method.nodes.push(Node::Label(exit));
        method.nodes.push(Node::Insn(Insn::Op(0xac)));
        (method, between, over)
    }

    #[test]
    fn arrival_labels_standing_together_are_one_node() {
        let (mut method, between, over) = jump_over_goto_before(2);
        let arrived = BTreeSet::from([between[0], between[1], over]);
        assert!(negate(&mut method, &BTreeSet::new(), &arrived));
    }

    #[test]
    fn a_label_made_after_arrival_is_a_node_apart_from_an_arrival_label() {
        // The label a threaded `goto` jumps to is made by the optimizer; the labels the method
        // arrived with before it stay separate nodes, so kotlinc's next-node test fails.
        let (mut method, between, _) = jump_over_goto_before(2);
        let arrived = BTreeSet::from([between[0], between[1]]);
        assert!(!negate(&mut method, &BTreeSet::new(), &arrived));
    }
}
