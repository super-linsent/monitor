//! 命令输出脱敏（S-05）：回传 LLM 前替换常见敏感模式
use once_cell::sync::Lazy;

struct Rule {
    re: regex::Regex,
    label: &'static str,
}

static RULES: Lazy<Vec<Rule>> = Lazy::new(|| {
    let defs: Vec<(&str, &'static str)> = vec![
        // key=value 形式
        (r#"(?i)(password|passwd|pwd|token|api[_-]?key|secret|access[_-]?key|private[_-]?key)\s*[=:]\s*['"]?[^\s'";,}]{4,}"#, "$1=<REDACTED>"),
        // OpenAI 风格 key
        (r"sk-[A-Za-z0-9_\-]{10,}", "sk-<REDACTED>"),
        // Bearer
        (r"(?i)Bearer\s+[A-Za-z0-9._\-]{8,}", "Bearer <REDACTED>"),
        // AWS
        (r"(?i)AKIA[0-9A-Z]{16}", "AKIA<REDACTED>"),
        // 私钥块
        (r"(?s)-----BEGIN [A-Z ]*PRIVATE KEY-----.*?-----END [A-Z ]*PRIVATE KEY-----", "<PRIVATE_KEY_REDACTED>"),
        // 数据库 URL 中的密码
        (r#"(?i)(mysql|postgres(ql)?|mongodb(\+srv)?|redis)://[^:\s]+:[^@\s]+@"#, "$1://<USER>:<REDACTED>@"),
    ];
    defs.into_iter()
        .filter_map(|(p, label)| regex::Regex::new(p).ok().map(|re| Rule { re, label }))
        .collect()
});

pub fn sanitize(text: &str) -> String {
    let mut out = text.to_string();
    for rule in RULES.iter() {
        out = rule.re.replace_all(&out, rule.label.to_string()).to_string();
    }
    out
}

/// 截断超长输出
pub fn truncate(text: &str, max_bytes: usize) -> String {
    if text.len() <= max_bytes {
        return text.to_string();
    }
    let mut end = max_bytes;
    while end > 0 && !text.is_char_boundary(end) {
        end -= 1;
    }
    format!("{}…[输出已截断，共 {} 字节]", &text[..end], text.len())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_sanitize() {
        let s = sanitize("mysql -u root -pSecret123 -h db");
        assert!(s.contains("REDACTED") || !s.contains("Secret123"), "got: {s}");
        let s2 = sanitize("api_key = sk-abcdefghij1234567890");
        assert!(!s2.contains("abcdefghij"));
        let s3 = sanitize("-----BEGIN RSA PRIVATE KEY-----\nMIIE\n-----END RSA PRIVATE KEY-----");
        assert!(s3.contains("REDACTED"));
    }
}
