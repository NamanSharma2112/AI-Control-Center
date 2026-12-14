//! Agents installed inside WSL on Windows.
//!
//! Plenty of people run Claude Code, Codex or Gemini CLI inside WSL rather
//! than on Windows itself. Their state then lives in the Linux home folder,
//! which Windows reaches as `\\wsl.localhost\<distro>\home\<user>\.claude`.
//! When an agent's folder is missing on Windows, the app looks there.
//!
//! Only distributions that are already running are looked at: touching a
//! stopped one's files would start it, and a utility must not boot a Linux
//! VM behind your back. What is found is remembered, so a distribution that
//! stops later does not make the agent vanish from Settings.

// Off Windows only the tests use the discovery helpers.
#![cfg_attr(not(windows), allow(dead_code))]

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{LazyLock, Mutex};

/// Agent id → its state folder inside WSL.
static FOUND: LazyLock<Mutex<HashMap<String, PathBuf>>> = LazyLock::new(Default::default);

/// The WSL folder found for an agent, if any.
pub(super) fn found(provider: &str) -> Option<PathBuf> {
    FOUND.lock().unwrap().get(provider).cloned()
}

/// Decodes `wsl.exe -l -q` output: UTF-16LE (with or without a byte-order
/// mark), one distribution per line.
pub(super) fn parse_distro_list(bytes: &[u8]) -> Vec<String> {
    let units: Vec<u16> = bytes
        .chunks_exact(2)
        .map(|c| u16::from_le_bytes([c[0], c[1]]))
        .collect();
    String::from_utf16_lossy(&units)
        .trim_start_matches('\u{feff}')
        .lines()
        .map(|l| l.trim().trim_matches('\0').to_string())
        .filter(|l| !l.is_empty())
        .collect()
}

/// Looks for `<dir>/<sessions>` in every home folder under a distribution's
/// root (`/home/*` and `/root`).
pub(super) fn find_in_homes(distro_root: &Path, dir: &str, sessions: &str) -> Option<PathBuf> {
    let mut homes: Vec<PathBuf> = std::fs::read_dir(distro_root.join("home"))
        .map(|entries| entries.flatten().map(|e| e.path()).take(50).collect())
        .unwrap_or_default();
    homes.sort();
    homes.push(distro_root.join("root"));
    homes
        .into_iter()
        .map(|home| home.join(dir))
        .find(|state| state.join(sessions).is_dir())
}

/// The agents the app reads, with their folder and sessions subfolder.
pub(super) const AGENTS: [(&str, &str, &str); 3] = [
    ("claude-code", ".claude", "projects"),
    ("codex", ".codex", "sessions"),
    ("gemini-cli", ".gemini", "tmp"),
];

/// Records what the running distributions hold. Returns whether anything new
/// was found.
pub(super) fn record(distro_roots: &[PathBuf]) -> bool {
    let mut found = FOUND.lock().unwrap();
    let mut changed = false;
    for (id, dir, sessions) in AGENTS {
        if found.contains_key(id) {
            continue;
        }
        if let Some(path) = distro_roots
            .iter()
            .find_map(|r| find_in_homes(r, dir, sessions))
        {
            found.insert(id.to_string(), path);
            changed = true;
        }
    }
    changed
}

/// Starts looking, once now and then every minute, for agents in running
/// WSL distributions. Calls `on_found` when something new turns up. Does
/// nothing on macOS and Linux.
pub fn start(on_found: impl Fn() + Send + 'static) {
    #[cfg(windows)]
    std::thread::spawn(move || loop {
        let roots: Vec<PathBuf> = running_distros()
            .into_iter()
            .map(|d| PathBuf::from(format!(r"\\wsl.localhost\{d}")))
            .collect();
        if !roots.is_empty() && record(&roots) {
            on_found();
        }
        std::thread::sleep(std::time::Duration::from_secs(60));
    });
    #[cfg(not(windows))]
    let _ = on_found;
}

#[cfg(windows)]
fn running_distros() -> Vec<String> {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    std::process::Command::new("wsl.exe")
        .args(["--list", "--running", "--quiet"])
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .ok()
        .filter(|o| o.status.success())
        .map(|o| parse_distro_list(&o.stdout))
        .unwrap_or_default()
        .into_iter()
        // Docker Desktop's own distributions hold no agents.
        .filter(|d| !d.starts_with("docker-desktop"))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn utf16(s: &str, bom: bool) -> Vec<u8> {
        let mut out = Vec::new();
        if bom {
            out.extend_from_slice(&[0xff, 0xfe]);
        }
        for unit in s.encode_utf16() {
            out.extend_from_slice(&unit.to_le_bytes());
        }
        out
    }

    #[test]
    fn reads_wsl_list_output() {
        assert_eq!(
            parse_distro_list(&utf16("Ubuntu\r\nDebian\r\n", false)),
            ["Ubuntu", "Debian"]
        );
        assert_eq!(
            parse_distro_list(&utf16("Ubuntu-24.04\r\n\r\n", true)),
            ["Ubuntu-24.04"]
        );
        assert!(parse_distro_list(&[]).is_empty());
    }

    #[test]
    fn finds_an_agent_in_a_home_folder() {
        let distro = std::env::temp_dir().join(format!("acc-wsl-{}", std::process::id()));
        fs::create_dir_all(distro.join("home/alex/.claude/projects/app")).unwrap();
        fs::create_dir_all(distro.join("home/sam")).unwrap();
        fs::create_dir_all(distro.join("root/.gemini/tmp")).unwrap();
        assert_eq!(
            find_in_homes(&distro, ".claude", "projects"),
            Some(distro.join("home/alex/.claude"))
        );
        assert_eq!(
            find_in_homes(&distro, ".gemini", "tmp"),
            Some(distro.join("root/.gemini"))
        );
        assert_eq!(find_in_homes(&distro, ".codex", "sessions"), None);

        assert!(record(std::slice::from_ref(&distro)));
        assert_eq!(found("claude-code"), Some(distro.join("home/alex/.claude")));
        // Nothing new the second time.
        assert!(!record(std::slice::from_ref(&distro)));
        FOUND.lock().unwrap().clear();
    }
}
