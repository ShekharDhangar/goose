pub mod db_tests;
pub mod path_guard_tests;
pub mod redact_tests;
pub mod server_tests;

#[cfg(test)]
mod registration_tests {
    use crate::BUILTIN_EXTENSIONS;

    #[test]
    fn dokimi_extension_is_registered() {
        assert!(
            BUILTIN_EXTENSIONS.contains_key("dokimi"),
            "dokimi must be registered in BUILTIN_EXTENSIONS"
        );
    }
}
