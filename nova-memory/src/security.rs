use crate::types::{MemoryCandidate, MemorySource, MemoryType, Persistence, Sensitivity};

/// Conservative credential detection. This is intentionally a crude, local,
/// application-level rule set: model output is never trusted as a security
/// boundary. Anything that looks like a credential is rejected outright.
pub fn contains_secret(text: &str) -> bool {
    let lower = text.to_lowercase();
    const SECRET_MARKERS: &[&str] = &[
        "password",
        "passwd",
        "api key",
        "api_key",
        "apikey",
        "access token",
        "auth token",
        "refresh token",
        "private key",
        "secret key",
        "client secret",
        "bearer ",
        "authorization:",
        "sk-",
        "ghp_",
        "gho_",
        "github_pat_",
        "xoxb-",
        "xoxp-",
        "akia",
    ];
    if SECRET_MARKERS.iter().any(|m| lower.contains(m)) {
        return true;
    }

    // Detect long assignment values such as `TOKEN=abc123...` without a regex.
    for part in text.split(|c: char| c.is_whitespace() || c == ',' || c == ';') {
        let Some((key, value)) = part.split_once('=') else {
            continue;
        };
        let key = key.to_lowercase();
        if !(key.contains("token")
            || key.contains("secret")
            || key.contains("key")
            || key.contains("pass"))
        {
            continue;
        }
        let value = value.trim_matches(|c: char| c == '"' || c == '\'' || c == '`');
        if value.len() >= 20 && !value.contains(char::is_whitespace) && has_digit_and_letter(value)
        {
            return true;
        }
    }
    false
}

fn has_digit_and_letter(value: &str) -> bool {
    value.chars().any(|c| c.is_ascii_digit()) && value.chars().any(|c| c.is_ascii_alphabetic())
}

#[derive(Debug, Clone, Default)]
pub struct ConversationAnalysis {
    pub candidates: Vec<MemoryCandidate>,
    pub blocked_sensitive: usize,
}

/// Deterministic, local memory detection/classification. It only proposes
/// memories when a message contains an explicit durable-information signal.
pub fn analyze_conversation(messages: &[(String, String)]) -> ConversationAnalysis {
    let mut analysis = ConversationAnalysis::default();
    for (role, content) in messages {
        for sentence in split_sentences(content) {
            let Some(candidate) = classify(sentence, role) else {
                continue;
            };
            if candidate.blocked {
                analysis.blocked_sensitive += 1;
            }
            analysis.candidates.push(candidate);
        }
    }
    analysis
}

fn split_sentences(text: &str) -> Vec<String> {
    let mut result = Vec::new();
    for raw in text.split(|c: char| c == '\n' || c == '.' || c == '!' || c == '?') {
        let sentence = raw
            .trim()
            .trim_matches(['`', '*', '_', '-'].as_ref())
            .trim()
            .to_string();
        if sentence.len() < 12 || sentence.starts_with("```") {
            continue;
        }
        if sentence.to_lowercase().starts_with("attach") {
            continue;
        }
        result.push(sentence);
    }
    result
}

fn classify(sentence: String, role: &str) -> Option<MemoryCandidate> {
    let lower = sentence.to_lowercase();
    let blocked = contains_secret(&sentence);
    let uncertain = [
        "maybe", "i think", "probably", "not sure", "might", "perhaps",
    ]
    .iter()
    .any(|p| lower.contains(p));
    let personal_marker = [
        "my name is",
        "i work as",
        "my timezone",
        "my time zone",
        "i live in",
        "my email",
        "my phone",
        "my birthday",
    ]
    .iter()
    .any(|p| lower.contains(p));
    let preference = [
        "i prefer",
        "i like",
        "i don't like",
        "my favorite",
        "my favourite",
        "always use",
        "please use",
        "from now on",
        "keep responses",
        "keep answers",
    ]
    .iter()
    .any(|p| lower.contains(p));
    let project = [
        "we decided",
        "i decided",
        "architecture",
        "this project",
        "tech stack",
        "database schema",
        "roadmap",
        "phase 3",
        "use sqlite",
        "use ollama",
    ]
    .iter()
    .any(|p| lower.contains(p));
    let procedural = [
        "my workflow",
        "my routine",
        "the steps are",
        "workflow is",
        "process is",
        "when i ask",
        "every time i",
    ]
    .iter()
    .any(|p| lower.contains(p));
    let short_term = ["for now", "this session", "today only", "temporarily"]
        .iter()
        .any(|p| lower.contains(p));
    let episodic = [
        "we shipped",
        "we launched",
        "we completed",
        "today i",
        "yesterday i",
    ]
    .iter()
    .any(|p| lower.contains(p));
    let assistant_decision = [
        "we decided",
        "we'll use",
        "we will use",
        "confirmed decision",
    ]
    .iter()
    .any(|p| lower.contains(p));

    let (memory_type, category, tags, confidence) = if preference {
        (
            MemoryType::Profile,
            "preferences",
            vec!["preference".to_string()],
            0.9,
        )
    } else if project {
        (
            MemoryType::Project,
            "projects",
            vec!["project".to_string(), "decision".to_string()],
            0.85,
        )
    } else if procedural {
        (
            MemoryType::Procedural,
            "workflows",
            vec!["workflow".to_string()],
            0.8,
        )
    } else if personal_marker {
        (
            MemoryType::Profile,
            "profile",
            vec!["profile".to_string()],
            0.8,
        )
    } else if short_term {
        (
            MemoryType::ShortTerm,
            "notes",
            vec!["temporary".to_string()],
            0.75,
        )
    } else if episodic {
        (
            MemoryType::Episodic,
            "conversations",
            vec!["event".to_string()],
            0.7,
        )
    } else {
        return None;
    };

    // Model-generated text is treated as inferred and always needs approval.
    let from_assistant = role.eq_ignore_ascii_case("assistant");
    if from_assistant && !assistant_decision {
        return None;
    }
    let source = if from_assistant {
        MemorySource::Inferred
    } else {
        MemorySource::User
    };
    let sensitivity = if blocked {
        Sensitivity::Sensitive
    } else if personal_marker || uncertain || from_assistant {
        Sensitivity::Personal
    } else {
        Sensitivity::Ordinary
    };
    let persistence = if short_term {
        Persistence::Temporary
    } else {
        Persistence::Persistent
    };
    let requires_approval = sensitivity != Sensitivity::Ordinary || from_assistant || uncertain;

    Some(MemoryCandidate {
        content: sentence,
        memory_type,
        category: category.to_string(),
        tags,
        source,
        confidence,
        sensitivity,
        persistence,
        requires_approval,
        blocked,
        block_reason: if blocked {
            Some("credential-like content is never retained".to_string())
        } else {
            None
        },
    })
}

#[cfg(test)]
mod tests {
    use super::{analyze_conversation, contains_secret};

    #[test]
    fn blocks_credentials() {
        assert!(contains_secret("my api key is sk-abc123DEF456ghi789XYZ"));
        assert!(contains_secret("password = hunter2Sup3rSecret"));
        assert!(!contains_secret("I prefer short answers"));
    }

    #[test]
    fn only_classifies_explicit_signals() {
        let analysis = analyze_conversation(&[
            ("user".into(), "How is the weather today?".into()),
            (
                "user".into(),
                "I prefer concise answers with bullet points.".into(),
            ),
        ]);
        assert_eq!(analysis.candidates.len(), 1);
        assert_eq!(analysis.candidates[0].category, "preferences");
        assert!(!analysis.candidates[0].blocked);
    }

    #[test]
    fn sensitive_candidate_is_blocked() {
        let analysis = analyze_conversation(&[(
            "user".into(),
            "From now on my api key is sk-abc123DEF456ghi789XYZ".into(),
        )]);
        assert!(analysis.candidates.iter().any(|c| c.blocked));
        assert!(analysis.blocked_sensitive > 0);
    }
}
