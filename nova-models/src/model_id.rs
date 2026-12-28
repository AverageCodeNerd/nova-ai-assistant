//! Model identifiers shared by the API, the registry, and the frontend.
//!
//! Plain names are Ollama models, exactly as before (`qwen2.5:7b`,
//! `hf.co/user/model`). Cloud models carry their provider id as a prefix:
//! `anthropic/claude-sonnet-5-5`, `openai/gpt-5`,
//! `openrouter/meta-llama/llama-3`, `custom:lm-studio/qwen`. The id is split on the first `/`
//! only, because upstream model names may contain `/`.

pub const ANTHROPIC: &str = "anthropic";
pub const OPENAI: &str = "openai";
pub const OPENROUTER: &str = "openrouter";
pub const CUSTOM_PREFIX: &str = "custom:";

/// Where a model id points.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ModelTarget<'a> {
    /// An Ollama model on this computer.
    Local(&'a str),
    /// A model of a cloud provider: `provider` is the provider id, `model` the
    /// provider's own model name.
    Cloud { provider: &'a str, model: &'a str },
}

/// True for `anthropic`, `openai`, `openrouter`, and well-formed `custom:<slug>` ids.
pub fn is_cloud_provider_id(id: &str) -> bool {
    matches!(id, ANTHROPIC | OPENAI | OPENROUTER) || custom_slug(id).is_some()
}

/// The `<slug>` of a `custom:<slug>` provider id, if well formed: 1–32
/// characters of lowercase letters, digits, and `-`, not starting with `-`.
pub fn custom_slug(id: &str) -> Option<&str> {
    let slug = id.strip_prefix(CUSTOM_PREFIX)?;
    let valid = !slug.is_empty()
        && slug.len() <= 32
        && !slug.starts_with('-')
        && slug
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-');
    valid.then_some(slug)
}

/// Classify a model id. Anything without a known cloud provider prefix is a
/// local model, so existing names keep their meaning.
pub fn parse_model_id(id: &str) -> ModelTarget<'_> {
    if let Some((prefix, model)) = id.split_once('/') {
        if is_cloud_provider_id(prefix) && !model.trim().is_empty() {
            return ModelTarget::Cloud {
                provider: prefix,
                model,
            };
        }
    }
    ModelTarget::Local(id)
}

/// The id NOVA shows for a cloud provider's model.
pub fn cloud_model_id(provider: &str, model: &str) -> String {
    format!("{provider}/{model}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plain_and_namespaced_ollama_names_stay_local() {
        for name in [
            "qwen2.5:7b",
            "hf.co/user/model:Q4",
            "library/llama3",
            "anthropic",
            "openai/",
        ] {
            assert_eq!(parse_model_id(name), ModelTarget::Local(name), "{name}");
        }
    }

    #[test]
    fn cloud_ids_split_on_the_first_slash_only() {
        assert_eq!(
            parse_model_id("anthropic/claude-sonnet-5-5"),
            ModelTarget::Cloud {
                provider: "anthropic",
                model: "claude-sonnet-5-5"
            }
        );
        assert_eq!(
            parse_model_id("custom:openrouter/meta-llama/llama-3"),
            ModelTarget::Cloud {
                provider: "custom:openrouter",
                model: "meta-llama/llama-3"
            }
        );
        assert_eq!(
            parse_model_id("openrouter/openai/gpt-5"),
            ModelTarget::Cloud {
                provider: "openrouter",
                model: "openai/gpt-5"
            }
        );
        assert_eq!(cloud_model_id("openai", "gpt-5"), "openai/gpt-5");
    }

    #[test]
    fn custom_ids_must_be_well_formed() {
        assert_eq!(custom_slug("custom:lm-studio"), Some("lm-studio"));
        for bad in [
            "custom:",
            "custom:-x",
            "custom:Open",
            "custom:a/b",
            "custom:a b",
            "other:x",
        ] {
            assert!(!is_cloud_provider_id(bad), "{bad}");
        }
        assert!(custom_slug(&format!("custom:{}", "a".repeat(33))).is_none());
        assert_eq!(
            parse_model_id("custom:Bad/x"),
            ModelTarget::Local("custom:Bad/x")
        );
    }
}
