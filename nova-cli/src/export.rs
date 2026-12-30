//! Writing a chat to a Markdown file.

use std::io::Write;
use std::path::PathBuf;

use crate::client::SavedChat;
use crate::text::{clean, clean_line};

/// The name the user typed, or one made from the title.
pub fn file_name(typed: &str, title: &str) -> String {
    if !typed.is_empty() {
        return if typed.contains('.') {
            typed.to_string()
        } else {
            format!("{typed}.md")
        };
    }
    let words: Vec<String> = title
        .to_lowercase()
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .map(String::from)
        .collect();
    match words.join("-").as_str() {
        "" => "nova-chat.md".to_string(),
        name => format!("{name}.md"),
    }
}

pub fn markdown(chat: &SavedChat) -> String {
    let mut out = format!("# {}\n", clean_line(&chat.title));
    for message in &chat.messages {
        let content = clean(message["content"].as_str().unwrap_or(""));
        if content.trim().is_empty() {
            continue;
        }
        let name = if message["role"] == "assistant" {
            clean_line(message["source"]["model"].as_str().unwrap_or("NOVA"))
        } else {
            "You".to_string()
        };
        out.push_str(&format!("\n## {name}\n\n{}\n", content.trim()));
    }
    out
}

/// Create the file, readable only by this user. Never replaces one.
pub fn write(name: &str, text: &str) -> Result<PathBuf, String> {
    let folder = std::env::current_dir().map_err(|e| e.to_string())?;
    let path = folder.join(name);
    let problem = |error: std::io::Error| {
        if error.kind() == std::io::ErrorKind::AlreadyExists {
            format!("{name} already exists. Use another name: /export other-name")
        } else {
            format!("{} could not be written: {error}", path.display())
        }
    };
    let mut file = nova_platform::fs::private_file_options()
        .create_new(true)
        .open(&path)
        .map_err(problem)?;
    file.write_all(text.as_bytes()).map_err(problem)?;
    Ok(path)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn names_come_from_the_title_or_the_user() {
        assert_eq!(file_name("", "What is a nova? / Å"), "what-is-a-nova-å.md");
        assert_eq!(file_name("", "../../???"), "nova-chat.md");
        assert_eq!(file_name("notes", "x"), "notes.md");
        assert_eq!(file_name("notes.txt", "x"), "notes.txt");
    }

    #[test]
    fn writes_every_message_and_never_overwrites() {
        let chat = SavedChat {
            title: "Sea".into(),
            messages: vec![
                json!({ "role": "user", "content": "hi" }),
                json!({ "role": "assistant", "content": "**hello**", "source": { "model": "qwen" } }),
                json!({ "role": "assistant", "content": "" }),
            ],
            ..SavedChat::default()
        };
        let text = markdown(&chat);
        assert_eq!(text, "# Sea\n\n## You\n\nhi\n\n## qwen\n\n**hello**\n");
        let path = std::env::temp_dir().join(format!("nova-cli-export-{}.md", std::process::id()));
        let _ = std::fs::remove_file(&path);
        write(path.to_str().unwrap(), &text).unwrap();
        assert!(write(path.to_str().unwrap(), "other")
            .unwrap_err()
            .contains("already exists"));
        assert_eq!(std::fs::read_to_string(&path).unwrap(), text);
        std::fs::remove_file(path).unwrap();
    }
}
