use once_cell::sync::Lazy;
use regex::Regex;

struct RedactRule {
    pattern: Regex,
    replacement: &'static str,
}

fn kv_rule(pattern_fmt: &str, keys: &str, replacement: &'static str) -> RedactRule {
    RedactRule {
        pattern: Regex::new(&pattern_fmt.replace("{}", keys)).expect("redact pattern"),
        replacement,
    }
}

const SECRET_KEYS: &str = "password|passwd|pwd|api[_-]?key|token|bearer|secret";

static REDACT_RULES: Lazy<Vec<RedactRule>> = Lazy::new(|| {
    let k = SECRET_KEYS;
    vec![
        // KEY=VALUE, KEY="QUOTED VALUE", KEY='QUOTED' (env files, properties)
        kv_rule(r#"(?i)((?:{})\s*=\s*)("[^"]*"|'[^']*'|\S+)"#, k, "${1}****"),
        // "KEY": "VALUE" or KEY: "VALUE" (JSON/YAML with quoted value)
        kv_rule(r#"(?i)("?(?:{})"?\s*:\s*)"([^"]*)""#, k, "${1}\"****\""),
        // KEY: VALUE (YAML/header with unquoted value)
        kv_rule(r#"(?i)("?(?:{})"?\s*:\s*)([^"'\s\n]+)"#, k, "${1}****"),
        // ://user:password@host (connection URLs)
        RedactRule {
            pattern: Regex::new(r"(://[^:]+:)([^@]+)(@)").expect("url pattern"),
            replacement: "${1}****${3}",
        },
        // Authorization: Bearer/Basic TOKEN
        RedactRule {
            pattern: Regex::new(r"(?i)(Authorization:\s*(?:Bearer|Basic)\s+)(\S+)")
                .expect("auth pattern"),
            replacement: "${1}****",
        },
    ]
});

pub fn redact_secrets(content: &str) -> String {
    let mut result = content.to_string();
    for rule in REDACT_RULES.iter() {
        result = rule
            .pattern
            .replace_all(&result, rule.replacement)
            .into_owned();
    }
    result
}
