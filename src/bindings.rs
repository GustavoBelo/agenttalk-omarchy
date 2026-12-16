//! Reversible management of the AgentTalk binding block in Hyprland `bindings.lua`.

use std::fs;
use std::path::Path;

const START_MARKER: &str = "-- >>> agenttalk-omarchy >>>";
const END_MARKER: &str = "-- <<< agenttalk-omarchy <<<";
const REPLACED_PREFIX: &str = "-- [agenttalk-omarchy-replaced] ";

#[derive(Debug, Clone)]
pub struct BindOptions {
    pub key_combo: String,
    pub command: String,
    pub replace_existing: bool,
    pub dry_run: bool,
}

fn strip_managed_block(content: &str) -> String {
    let mut out: Vec<&str> = Vec::new();
    let mut inside = false;
    for line in content.lines() {
        if line.trim() == START_MARKER {
            inside = true;
            continue;
        }
        if inside {
            if line.trim() == END_MARKER {
                inside = false;
            }
            continue;
        }
        out.push(line);
    }
    let mut result = out.join("\n");
    if content.ends_with('\n') && !result.is_empty() {
        result.push('\n');
    }
    result
}

fn matches_existing_bind(line: &str, key_combo: &str) -> bool {
    let trimmed = line.trim_start();
    if !trimmed.starts_with("o.bind(") {
        return false;
    }
    let after = trimmed["o.bind(".len()..].trim_start();
    let expected = format!("\"{key_combo}\"");
    after.starts_with(&expected)
}

pub fn install_binding(bindings_path: &Path, opts: &BindOptions) -> Result<String, String> {
    let original = if bindings_path.exists() {
        fs::read_to_string(bindings_path)
            .map_err(|e| format!("Failed to read {}: {e}", bindings_path.display()))?
    } else {
        String::new()
    };

    let cleaned = strip_managed_block(&original);
    let mut lines: Vec<String> = cleaned.lines().map(str::to_string).collect();
    let conflicts: Vec<usize> = lines
        .iter()
        .enumerate()
        .filter(|(_, line)| matches_existing_bind(line, &opts.key_combo))
        .map(|(idx, _)| idx)
        .collect();

    if !conflicts.is_empty() && !opts.replace_existing {
        return Err(format!(
            "Existing binding for {:?} found in {}. Pass --replace-existing to comment it out reversibly, or choose another --key.",
            opts.key_combo,
            bindings_path.display()
        ));
    }

    if !conflicts.is_empty() && opts.replace_existing {
        for idx in conflicts {
            lines[idx] = format!("{REPLACED_PREFIX}{}", lines[idx]);
        }
    }

    while lines.last().is_some_and(|l| l.is_empty()) {
        lines.pop();
    }

    let mut new_content = lines.join("\n");
    if !new_content.is_empty() {
        new_content.push_str("\n\n");
    }
    new_content.push_str(START_MARKER);
    new_content.push('\n');
    new_content.push_str(&format!(
        "o.bind(\"{}\", \"AgentTalk\", \"{}\")\n",
        opts.key_combo, opts.command
    ));
    new_content.push_str(END_MARKER);
    new_content.push('\n');

    if opts.dry_run {
        return Ok(format!(
            "[dry-run] update {} with binding for {}: {}",
            bindings_path.display(),
            opts.key_combo,
            opts.command
        ));
    }

    if let Some(parent) = bindings_path.parent() {
        fs::create_dir_all(parent)
            .map_err(|e| format!("Failed to create {}: {e}", parent.display()))?;
    }
    if bindings_path.exists() {
        let mut backup_name = bindings_path
            .file_name()
            .unwrap_or_default()
            .to_os_string();
        backup_name.push(".agenttalk.bak");
        let backup_path = bindings_path.with_file_name(backup_name);
        if !backup_path.exists() {
            fs::write(&backup_path, &original)
                .map_err(|e| format!("Failed to write backup {}: {e}", backup_path.display()))?;
        }
    }

    fs::write(bindings_path, new_content)
        .map_err(|e| format!("Failed to write {}: {e}", bindings_path.display()))?;
    Ok(format!(
        "Updated {} (reversible managed block for {}).",
        bindings_path.display(),
        opts.key_combo
    ))
}

pub fn uninstall_binding(bindings_path: &Path, dry_run: bool) -> Result<String, String> {
    if !bindings_path.exists() {
        return Ok(format!("{} not found; nothing to restore.", bindings_path.display()));
    }
    let original = fs::read_to_string(bindings_path)
        .map_err(|e| format!("Failed to read {}: {e}", bindings_path.display()))?;

    let stripped = strip_managed_block(&original);
    let mut restored: Vec<String> = stripped
        .lines()
        .map(|line| {
            line.strip_prefix(REPLACED_PREFIX)
                .unwrap_or(line)
                .to_string()
        })
        .collect();

    while restored.last().is_some_and(|l| l.is_empty()) {
        restored.pop();
    }

    let mut new_content = restored.join("\n");
    if !new_content.is_empty() {
        new_content.push('\n');
    }

    if new_content == original {
        return Ok(format!(
            "No managed agenttalk-omarchy block found in {}.",
            bindings_path.display()
        ));
    }

    if dry_run {
        return Ok(format!("[dry-run] restore {}", bindings_path.display()));
    }

    fs::write(bindings_path, new_content)
        .map_err(|e| format!("Failed to write {}: {e}", bindings_path.display()))?;
    Ok(format!("Restored {}.", bindings_path.display()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn unique_temp_path(name: &str) -> std::path::PathBuf {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        std::env::temp_dir().join(format!("agenttalk-omarchy-test-{nanos}-{name}"))
    }

    #[test]
    fn install_rejects_conflict_then_replaces_and_restores_verbatim() {
        let dir = unique_temp_path("bindings");
        fs::create_dir_all(&dir).unwrap();
        let bindings = dir.join("bindings.lua");
        let original = "o.bind(\"SUPER + E\", \"Existing\", \"existing-cmd --toggle\")\n";
        fs::write(&bindings, original).unwrap();

        let conflict = install_binding(
            &bindings,
            &BindOptions {
                key_combo: "SUPER + E".into(),
                command: "agenttalk-overlay --toggle --simulate".into(),
                replace_existing: false,
                dry_run: false,
            },
        );
        assert!(conflict.is_err());
        assert_eq!(fs::read_to_string(&bindings).unwrap(), original);

        let installed = install_binding(
            &bindings,
            &BindOptions {
                key_combo: "SUPER + E".into(),
                command: "agenttalk-overlay --toggle --simulate".into(),
                replace_existing: true,
                dry_run: false,
            },
        );
        assert!(installed.is_ok());
        let updated = fs::read_to_string(&bindings).unwrap();
        assert!(updated.contains(START_MARKER));
        assert!(updated.contains(REPLACED_PREFIX));

        let restored = uninstall_binding(&bindings, false);
        assert!(restored.is_ok());
        assert_eq!(fs::read_to_string(&bindings).unwrap(), original);

        let _ = fs::remove_dir_all(&dir);
    }
}
