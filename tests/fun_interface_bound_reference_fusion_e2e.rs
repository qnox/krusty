//! A bound function reference converted to a fun interface is one class.
//!
//! kotlinc fuses the reference with its conversion: the class implements the interface and
//! `FunctionAdapter`, stores the bound receiver as `$tmp0`, calls the target itself, and reflects a
//! `FunctionReferenceImpl` bound to that receiver as its delegate. No reference class and no
//! wrapper around it is written.

use super::common;

const SOURCE: &str = include_str!("box_regressions/funInterfaceBoundReferenceFusion.kt");

#[test]
fn a_bound_reference_converted_to_a_fun_interface_is_one_class() {
    common::assert_classes_identical_to_kotlinc(
        "FunInterfaceBoundReferenceFusion",
        SOURCE,
        &[
            "FunInterfaceBoundReferenceFusionKt",
            "FunInterfaceBoundReferenceFusionKt$box$n1$1",
            "FunInterfaceBoundReferenceFusionKt$box$1",
            "FunInterfaceBoundReferenceFusionKt$box$2",
            "FunInterfaceBoundReferenceFusionKt$box$a1$1",
            "FunInterfaceBoundReferenceFusionKt$box$3",
            "FunInterfaceBoundReferenceFusionKt$box$4",
            "FunInterfaceBoundReferenceFusionKt$box$5",
            "FunInterfaceBoundReferenceFusionKt$box$o1$1",
            "FunInterfaceBoundReferenceFusionKt$box$6",
            "O",
        ],
    );
}
