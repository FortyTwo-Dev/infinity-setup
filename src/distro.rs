use std::fs;

/// Return the ordered candidate distribution ids for the current machine, as
/// read from `/etc/os-release`. The first entry is the primary `ID`; the
/// following entries are the space-separated `ID_LIKE` values (fallbacks, e.g.
/// "ubuntu debian" for Pop!_OS).
pub fn detect_candidates() -> Vec<String> {
    let content = fs::read_to_string("/etc/os-release").ok();
    match content {
        Some(content) => candidates_from_content(&content),
        None => Vec::new(),
    }
}

/// Resolve candidate ids from the raw contents of an `os-release` file.
pub fn candidates_from_content(content: &str) -> Vec<String> {
    let mut id = None;
    let mut id_like = None;

    for line in content.lines() {
        let Some((key, value)) = line.split_once('=') else {
            continue;
        };
        let value = value.trim_matches('"').trim();
        match key {
            "ID" => id = Some(value.to_string()),
            "ID_LIKE" => id_like = Some(value.to_string()),
            _ => {}
        }
    }

    let mut candidates = Vec::new();
    if let Some(id) = id {
        candidates.push(id);
    }
    if let Some(like) = id_like {
        candidates.extend(like.split_whitespace().map(str::to_string));
    }
    candidates
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_id_and_id_like() {
        let content = "NAME=\"Pop!_OS\"\nID=pop\nID_LIKE=\"ubuntu debian\"\n";
        assert_eq!(
            candidates_from_content(content),
            vec![
                "pop".to_string(),
                "ubuntu".to_string(),
                "debian".to_string()
            ]
        );
    }

    #[test]
    fn single_id() {
        let content = "NAME=\"Fedora Linux\"\nID=fedora\n";
        assert_eq!(candidates_from_content(content), vec!["fedora".to_string()]);
    }

    #[test]
    fn no_id_returns_empty() {
        assert!(candidates_from_content("NAME=\"x\"\n").is_empty());
    }
}
