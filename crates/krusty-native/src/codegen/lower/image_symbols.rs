//! Which symbols a function reaches are part of the one image the linker builds.
//!
//! A static link places the runtime and every generated unit in one image, so a call or an address
//! of such a symbol is a 32-bit displacement from the instruction. Cranelift only emits that form
//! for a symbol declared `colocated`; a symbol declared by import is reached through a 64-bit
//! absolute address, which costs a `movabs` before every call and every read of a global, and makes
//! every call indirect. The runtime and the generated code name all their symbols with the `kt_`
//! prefix; any other name belongs to a foreign library and keeps the absolute form.

use cranelift_codegen::ir::{ExternalName, Function, GlobalValueData};
use cranelift_module::{DataId, FuncId, Module};
use cranelift_object::ObjectModule;

/// The namespaces `cranelift-module` gives the names it declares.
const FUNCTIONS: u32 = 0;
const DATA: u32 = 1;

const IMAGE_SYMBOL_PREFIX: &str = "kt_";

/// Mark every function and data symbol of `function` that the image defines as `colocated`.
pub(super) fn mark_in_image(function: &mut Function, module: &ObjectModule) {
    let declarations = module.declarations();
    let named = |name: &ExternalName, function: &Function| -> bool {
        let ExternalName::User(reference) = name else {
            return false;
        };
        let user = &function.params.user_named_funcs()[*reference];
        let linkage_name = match user.namespace {
            FUNCTIONS => {
                let id = FuncId::from_u32(user.index);
                declarations.get_function_decl(id).linkage_name(id).into_owned()
            }
            DATA => {
                let id = DataId::from_u32(user.index);
                declarations.get_data_decl(id).linkage_name(id).into_owned()
            }
            _ => return false,
        };
        linkage_name.starts_with(IMAGE_SYMBOL_PREFIX)
    };
    let functions: Vec<_> = function
        .dfg
        .ext_funcs
        .iter()
        .filter(|(_, data)| named(&data.name, function))
        .map(|(reference, _)| reference)
        .collect();
    for reference in functions {
        function.dfg.ext_funcs[reference].colocated = true;
    }
    let symbols: Vec<_> = function
        .global_values
        .iter()
        .filter(|(_, data)| match data {
            GlobalValueData::Symbol { name, .. } => named(name, function),
            _ => false,
        })
        .map(|(value, _)| value)
        .collect();
    for value in symbols {
        if let GlobalValueData::Symbol { colocated, .. } = &mut function.global_values[value] {
            *colocated = true;
        }
    }
}
