/// Lightweight, local, heuristic content classification (no network, no AI).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Url,
    Email,
    Path,
    Color,
    Number,
    Code,
    Text,
}

impl Kind {
    pub fn emoji(self) -> &'static str {
        match self {
            Self::Url => "🔗",
            Self::Email => "📧",
            Self::Path => "📁",
            Self::Color => "🎨",
            Self::Number => "🔢",
            Self::Code => "💻",
            Self::Text => "📝",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Url => "URL",
            Self::Email => "Email address",
            Self::Path => "File path",
            Self::Color => "Color",
            Self::Number => "Number",
            Self::Code => "Code or command",
            Self::Text => "Text",
        }
    }
}

pub fn classify(text: &str) -> Kind {
    let text = text.trim();
    if text.is_empty() {
        return Kind::Text;
    }
    let lower = text.to_ascii_lowercase();

    if ["http://", "https://", "ftp://", "www."]
        .iter()
        .any(|prefix| lower.starts_with(prefix))
    {
        return Kind::Url;
    }
    if is_email(text) {
        return Kind::Email;
    }
    if is_path(text) {
        return Kind::Path;
    }
    if is_color(text) {
        return Kind::Color;
    }
    if is_number(text) {
        return Kind::Number;
    }
    if is_code(text) {
        return Kind::Code;
    }
    Kind::Text
}

fn is_email(s: &str) -> bool {
    if s.chars().any(char::is_whitespace) || s.matches('@').count() != 1 {
        return false;
    }
    let Some((user, domain)) = s.split_once('@') else {
        return false;
    };
    !user.is_empty() && domain.contains('.') && !domain.starts_with('.') && !domain.ends_with('.')
}

fn is_path(s: &str) -> bool {
    s.starts_with('/') || s.starts_with("~/") || s.starts_with("./") || s.starts_with("../")
}

fn is_color(s: &str) -> bool {
    let Some(hex) = s.strip_prefix('#') else {
        return false;
    };
    matches!(hex.len(), 3 | 4 | 6 | 8) && hex.chars().all(|c| c.is_ascii_hexdigit())
}

fn is_number(s: &str) -> bool {
    if s.len() > 32 || !s.chars().any(|c| c.is_ascii_digit()) {
        return false;
    }
    let Some(first) = s.chars().next() else {
        return false;
    };
    (first.is_ascii_digit() || matches!(first, '+' | '-' | '.')) && s.parse::<f64>().is_ok()
}

fn is_code(s: &str) -> bool {
    const COMMAND_STARTS: &[&str] = &[
        "$ ", "> ", "#!", "#include", "<?xml", "SELECT ", "INSERT ", "UPDATE ", "package ",
        "import ", "from ", "const ", "let ", "fn ", "def ", "class ", "use ", "curl ", "sudo ",
        "git ", "ls ", "cd ", "cargo ", "npm ", "pip ", "docker ", "ssh ", "make ", "python ",
        "node ",
    ];
    if COMMAND_STARTS.iter().any(|prefix| s.starts_with(prefix)) {
        return true;
    }
    const STRONG: &[&str] = &["=>", "::", ";\n", "{\n", "}\n", "</", "()", "{}", "[]"];
    if STRONG.iter().any(|needle| s.contains(needle)) {
        return true;
    }
    s.lines().any(|line| {
        let line = line.trim_end();
        line.ends_with(';') || line.ends_with('{') || line.ends_with('}')
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classifies_common_content() {
        assert_eq!(classify("https://example.com/a?b=1"), Kind::Url);
        assert_eq!(classify("user@example.com"), Kind::Email);
        assert_eq!(classify("/usr/local/bin"), Kind::Path);
        assert_eq!(classify("~/notes.txt"), Kind::Path);
        assert_eq!(classify("#1e293b"), Kind::Color);
        assert_eq!(classify("-42.5"), Kind::Number);
        assert_eq!(classify("fn main() {}"), Kind::Code);
        assert_eq!(classify("git status"), Kind::Code);
        assert_eq!(classify("Hello world, just some text."), Kind::Text);
    }

    #[test]
    fn does_not_misclassify_plain_text() {
        assert_eq!(classify("plan for tomorrow"), Kind::Text);
        assert_eq!(classify("version 2 of the document"), Kind::Text);
    }
}
