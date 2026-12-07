//! The arity of the physical JVM interface a Kotlin function type erases to.

use super::Classpath;
use crate::types::{type_name, Ty};

impl Classpath {
    /// Arity of a physical JVM function interface. The numbered runtime interfaces are identified
    /// by the JVM mapping's own table, so a classpath that carries no copy of them (a mock runtime
    /// compiles none: kotlinc takes function types from the builtins) pairs a function-typed
    /// parameter with its method like one that does. Any other interface is read from its
    /// declaration: the marker superinterface establishes the classifier family and the unique
    /// `invoke` descriptor establishes its parameter count.
    pub(super) fn function_classifier_arity(&self, ty: Ty) -> Option<usize> {
        let internal = ty.non_null().obj_internal()?;
        if let Some(arity) = crate::jvm::names::numbered_function_interface_arity(internal) {
            return Some(arity);
        }
        let class = self.find_name(internal)?;
        if !class.interfaces.contains_name(type_name("kotlin/Function")) {
            return None;
        }
        let mut invokes = class
            .methods
            .iter()
            .filter(|method| method.name == "invoke" && !method.is_static());
        let invoke = invokes.next()?;
        if invokes.next().is_some() {
            return None;
        }
        crate::jvm::names::parse_method_descriptor(&invoke.descriptor)
            .map(|(parameters, _)| parameters.len())
    }
}

#[cfg(test)]
mod tests {
    use super::super::test_support::test_temp_dir;
    use super::*;
    use crate::libraries::Callables;
    use crate::symbol_source::{SymbolNamespace, SymbolSource};
    use crate::types::Visibility;

    /// The stdlib's builtins and the `kotlin.StandardKt` facade parts, without any
    /// `kotlin/jvm/functions` class: what the compiler test runtime ships for `run` and `with`.
    fn classpath_without_function_interfaces() -> Option<std::path::PathBuf> {
        let jar = crate::toolchain::stdlib_jar()?;
        let directory = test_temp_dir("no-function-interfaces");
        let mut archive = zip::ZipArchive::new(std::fs::File::open(jar).ok()?).ok()?;
        for index in 0..archive.len() {
            let mut entry = archive.by_index(index).ok()?;
            let name = entry.name().ok()?.into_owned();
            let wanted = name.ends_with(".kotlin_builtins")
                || (name.starts_with("kotlin/StandardKt") && name.ends_with(".class"));
            if !wanted {
                continue;
            }
            let target = directory.join(&name);
            std::fs::create_dir_all(target.parent()?).ok()?;
            let mut bytes = Vec::new();
            std::io::Read::read_to_end(&mut entry, &mut bytes).ok()?;
            std::fs::write(target, bytes).ok()?;
        }
        Some(directory)
    }

    #[test]
    fn a_numbered_function_interface_has_its_arity_without_a_class_file() {
        let Some(directory) = classpath_without_function_interfaces() else {
            return;
        };
        let classpath = Classpath::new(vec![directory]);
        for arity in 0..=22 {
            let interface = Ty::obj(&crate::jvm::names::function_interface_internal_name(arity));
            assert_eq!(classpath.function_classifier_arity(interface), Some(arity));
        }
        assert_eq!(
            classpath.function_classifier_arity(Ty::obj("kotlin/jvm/functions/FunctionN")),
            None
        );
        assert_eq!(
            classpath.function_classifier_arity(Ty::obj("kotlin/Any")),
            None
        );
    }

    #[test]
    fn an_inline_only_function_keeps_its_declared_visibility_without_function_interfaces() {
        let Some(directory) = classpath_without_function_interfaces() else {
            return;
        };
        let classpath = std::rc::Rc::new(Classpath::new(vec![directory]));
        let libraries = crate::jvm::jvm_libraries::JvmLibraries::new(classpath).expect("provider");
        let symbols = libraries.symbols(SymbolNamespace::Package(type_name("kotlin")), "run");
        let visibilities: Vec<Visibility> = match &symbols.callables {
            Callables::Functions(_) | Callables::Both { .. } => symbols
                .callables
                .functions()
                .iter()
                .map(|function| function.visibility)
                .collect(),
            _ => Vec::new(),
        };
        assert_eq!(
            visibilities,
            vec![Visibility::Public; 2],
            "run(block) and T.run(block) are public in Kotlin; no private JVM method stands in for either"
        );
    }
}
