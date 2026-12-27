use regex::Regex;
use std::sync::LazyLock;

/// Describes why content was flagged as sensitive.
pub enum SensitiveMatch {
    ApiKey(&'static str),
    PrivateKey,
    CreditCard,
    JwtToken,
    Password,
}

impl SensitiveMatch {
    pub fn label(&self) -> &'static str {
        match self {
            SensitiveMatch::ApiKey(provider) => provider,
            SensitiveMatch::PrivateKey => "Private Key",
            SensitiveMatch::CreditCard => "Credit Card",
            SensitiveMatch::JwtToken => "JWT Token",
            SensitiveMatch::Password => "Possible Password",
        }
    }
}

// API key patterns
static RE_AWS_KEY: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)AKIA[0-9A-Z]{16}").unwrap());
static RE_GITHUB_TOKEN: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"gh[pousr]_[A-Za-z0-9_]{36,}").unwrap());
static RE_GITHUB_FINE_GRAINED: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"github_pat_[A-Za-z0-9_]{20,}").unwrap());
static RE_OPENAI_KEY: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"sk-[A-Za-z0-9_-]{20,}").unwrap());
static RE_STRIPE_KEY: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)(sk_live_|pk_live_|sk_test_|pk_test_)[A-Za-z0-9]{20,}").unwrap()
});
static RE_SLACK_TOKEN: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"xox[baprs]-[0-9A-Za-z\-]{10,}").unwrap());
static RE_GOOGLE_KEY: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"AIza[0-9A-Za-z_-]{35}").unwrap());
static RE_GITLAB_TOKEN: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"glpat-[A-Za-z0-9_-]{20,}").unwrap());
static RE_GENERIC_API: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)(api[_-]?key|api[_-]?secret|access[_-]?token)\s*[:=]\s*\S{10,}").unwrap()
});

// Private keys
static RE_PRIVATE_KEY: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"-----BEGIN\s+(RSA\s+|EC\s+|DSA\s+|OPENSSH\s+)?PRIVATE\s+KEY-----").unwrap()
});

// Credit card numbers (Visa, MasterCard, Amex, Discover)
static RE_CREDIT_CARD: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"\b(?:4[0-9]{12}(?:[0-9]{3})?|5[1-5][0-9]{14}|3[47][0-9]{13}|6(?:011|5[0-9]{2})[0-9]{12})\b")
        .unwrap()
});
// With spaces/dashes
static RE_CREDIT_CARD_SPACED: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"\b(?:4[0-9]{3}[\s-]?[0-9]{4}[\s-]?[0-9]{4}[\s-]?[0-9]{4}|5[1-5][0-9]{2}[\s-]?[0-9]{4}[\s-]?[0-9]{4}[\s-]?[0-9]{4})\b")
        .unwrap()
});

// JWT tokens
static RE_JWT: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"eyJ[A-Za-z0-9_-]{10,}\.eyJ[A-Za-z0-9_-]{10,}\.[A-Za-z0-9_-]{10,}").unwrap()
});

// Password-like strings: short, no spaces, mixed chars
static RE_PASSWORD: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^[^\s]{8,40}$").unwrap());
static RE_PASSWORD_COMPLEXITY: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"[!@#$%^&*()\+\-=\[\]{};:\\|,.<>/?]").unwrap());

/// Checks whether clipboard content looks like sensitive data.
pub fn detect_sensitive(content: &str) -> Option<SensitiveMatch> {
    let trimmed = content.trim();

    if RE_AWS_KEY.is_match(trimmed) {
        return Some(SensitiveMatch::ApiKey("AWS Key"));
    }
    if RE_GITHUB_TOKEN.is_match(trimmed) || RE_GITHUB_FINE_GRAINED.is_match(trimmed) {
        return Some(SensitiveMatch::ApiKey("GitHub Token"));
    }
    if RE_OPENAI_KEY.is_match(trimmed) {
        return Some(SensitiveMatch::ApiKey("OpenAI Key"));
    }
    if RE_STRIPE_KEY.is_match(trimmed) {
        return Some(SensitiveMatch::ApiKey("Stripe Key"));
    }
    if RE_SLACK_TOKEN.is_match(trimmed) {
        return Some(SensitiveMatch::ApiKey("Slack Token"));
    }
    if RE_GOOGLE_KEY.is_match(trimmed) {
        return Some(SensitiveMatch::ApiKey("Google API Key"));
    }
    if RE_GITLAB_TOKEN.is_match(trimmed) {
        return Some(SensitiveMatch::ApiKey("GitLab Token"));
    }
    if RE_GENERIC_API.is_match(trimmed) {
        return Some(SensitiveMatch::ApiKey("API Key"));
    }

    if RE_PRIVATE_KEY.is_match(trimmed) {
        return Some(SensitiveMatch::PrivateKey);
    }

    if RE_JWT.is_match(trimmed) {
        return Some(SensitiveMatch::JwtToken);
    }

    // Credit cards (only check short content)
    if trimmed.lines().count() <= 2 {
        let digits_only: String = trimmed.chars().filter(|c| c.is_ascii_digit()).collect();
        if (RE_CREDIT_CARD.is_match(&digits_only) || RE_CREDIT_CARD_SPACED.is_match(trimmed))
            && luhn_check(&digits_only)
        {
            return Some(SensitiveMatch::CreditCard);
        }
    }

    // Password-like: single line, 8-40 chars, letters + digits + special chars
    if trimmed.lines().count() == 1 && RE_PASSWORD.is_match(trimmed) {
        let has_letter = trimmed.chars().any(|c| c.is_alphabetic());
        let has_digit = trimmed.chars().any(|c| c.is_ascii_digit());
        let has_special = RE_PASSWORD_COMPLEXITY.is_match(trimmed);
        let complexity = [has_letter, has_digit, has_special]
            .iter()
            .filter(|&&x| x)
            .count();

        if complexity >= 3 && !looks_like_normal_text(trimmed) {
            return Some(SensitiveMatch::Password);
        }
    }

    None
}

fn luhn_check(number: &str) -> bool {
    if number.len() < 13 || number.len() > 19 {
        return false;
    }
    let mut sum = 0u32;
    let mut double = false;
    for ch in number.chars().rev() {
        let Some(d) = ch.to_digit(10) else {
            return false;
        };
        let val = if double {
            let v = d * 2;
            if v > 9 {
                v - 9
            } else {
                v
            }
        } else {
            d
        };
        sum += val;
        double = !double;
    }
    sum.is_multiple_of(10)
}

fn looks_like_normal_text(s: &str) -> bool {
    if s.starts_with("http://") || s.starts_with("https://") || s.starts_with("ftp://") {
        return true;
    }
    if s.starts_with('/') || s.starts_with("~/") || s.contains(":\\") {
        return true;
    }
    if s.contains('@') && s.contains('.') && !s.contains(' ') {
        return true;
    }
    s.starts_with("sudo ")
        || s.starts_with("cd ")
        || s.starts_with("ls ")
        || s.starts_with("git ")
        || s.starts_with("cargo ")
        || s.starts_with("npm ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_api_keys_and_tokens() {
        assert!(detect_sensitive("AKIAIOSFODNN7EXAMPLE").is_some());
        assert!(detect_sensitive("ghp_ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghij123456").is_some());
        assert!(detect_sensitive("github_pat_ABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789").is_some());
        assert!(detect_sensitive("AIzaSyABCDEFGHIJKLMNOPQRSTUVWXYZ0123456").is_some());
        assert!(detect_sensitive("glpat-ABCDEFGHIJKLMNOPQRSTUVWX").is_some());
        assert!(detect_sensitive("api_key=abcdefghijklmnop").is_some());
    }

    #[test]
    fn detects_jwt_private_key_and_card() {
        assert!(
            detect_sensitive("eyJhbGciOiJIUzI1NiJ9.eyJzdWIiOiIxMjM0NTY3ODkwIn0.abcdef123456")
                .is_some()
        );
        assert!(detect_sensitive("-----BEGIN RSA PRIVATE KEY-----\nMIIE...").is_some());
        assert!(detect_sensitive("4111 1111 1111 1111").is_some());
    }

    #[test]
    fn detects_password_like_strings() {
        assert!(detect_sensitive("P@ssw0rd!2024").is_some());
    }

    #[test]
    fn allows_normal_text_and_urls() {
        assert!(detect_sensitive("Hello world, this is normal text").is_none());
        assert!(detect_sensitive("https://github.com/user/repo").is_none());
    }
}
