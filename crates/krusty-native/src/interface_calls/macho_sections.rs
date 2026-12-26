//! Mach-O section spellings for linker-only interface records.

use super::{
    function_implementations_section, DEPENDENCY_IMPLEMENTATIONS_SECTION, IDENTITIES_SECTION,
    IMPLEMENTATIONS_SECTION,
};

pub(crate) const MODULE_SECTION: &str = "__DATA,__kt_modid";

pub(crate) fn output_section(logical: &str) -> Option<&'static str> {
    if logical == function_implementations_section() {
        Some("__DATA,__kt_fnimpl")
    } else if in_namespace(logical, IMPLEMENTATIONS_SECTION) {
        Some("__DATA,__kt_ifimpl")
    } else if in_namespace(logical, IDENTITIES_SECTION) {
        Some("__DATA,__kt_ifids")
    } else if logical == DEPENDENCY_IMPLEMENTATIONS_SECTION {
        Some("__DATA,__kt_ifdep")
    } else {
        None
    }
}

pub(crate) fn logical_section(physical: &str, namespace: Option<&str>) -> Option<String> {
    match physical {
        "__kt_ifimpl" => Some(format!("{IMPLEMENTATIONS_SECTION}.{}", namespace?)),
        "__kt_ifids" => Some(format!("{IDENTITIES_SECTION}.{}", namespace?)),
        "__kt_fnimpl" => Some(function_implementations_section()),
        "__kt_ifdep" => Some(DEPENDENCY_IMPLEMENTATIONS_SECTION.to_owned()),
        _ => None,
    }
}

fn in_namespace(section: &str, prefix: &str) -> bool {
    section
        .strip_prefix(prefix)
        .and_then(|suffix| suffix.strip_prefix('.'))
        .is_some_and(|namespace| !namespace.is_empty())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn short_sections_preserve_the_logical_module_names() {
        let namespace = "a_very_long_2d_module_5f_name";
        let numbered = format!("{IMPLEMENTATIONS_SECTION}.{namespace}");
        let identities = format!("{IDENTITIES_SECTION}.{namespace}");
        let function = function_implementations_section();
        for (logical, physical) in [
            (numbered.as_str(), "__kt_ifimpl"),
            (identities.as_str(), "__kt_ifids"),
            (function.as_str(), "__kt_fnimpl"),
            (DEPENDENCY_IMPLEMENTATIONS_SECTION, "__kt_ifdep"),
        ] {
            assert!(physical.len() <= 16);
            assert_eq!(
                output_section(logical),
                Some(format!("__DATA,{physical}").as_str())
            );
            assert_eq!(
                logical_section(physical, Some(namespace)).as_deref(),
                Some(logical)
            );
        }
        assert!(logical_section("__kt_ifimpl", None).is_none());
        assert!(logical_section("__kt_fnimpl", None).is_some());
        assert!(logical_section("__text", Some(namespace)).is_none());
    }
}
