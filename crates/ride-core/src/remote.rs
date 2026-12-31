use serde::{Deserialize, Serialize};
use std::io::Write;
use std::process::{Command, Stdio};

/// POSIX single-quote escaping helper for safe remote shell arguments.
pub fn shell_quote(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('\'');
    for ch in s.chars() {
        if ch == '\'' {
            out.push_str("'\\''");
        } else {
            out.push(ch);
        }
    }
    out.push('\'');
    out
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SshTarget {
    pub user: Option<String>,
    pub host: String,
    pub port: Option<u16>,
    pub path: String,
}

impl SshTarget {
    /// Parses an SSH workspace specifier in any of these formats:
    /// - `ssh://[user@]host[:port]/path`
    /// - `user@host:/path`
    /// - `host:/path`
    pub fn parse(spec: &str) -> Result<Self, String> {
        let trimmed = spec.trim();
        if trimmed.is_empty() {
            return Err("SSH target cannot be empty".to_string());
        }

        if let Some(rest) = trimmed.strip_prefix("ssh://") {
            let (authority, path) = match rest.find('/') {
                Some(idx) => (&rest[..idx], &rest[idx..]),
                None => (rest, "/"),
            };
            if authority.is_empty() {
                return Err(format!("Missing host in SSH URL: '{spec}'"));
            }

            let (user, host_port) = match authority.rsplit_once('@') {
                Some((u, hp)) => {
                    if u.is_empty() || u.chars().any(char::is_whitespace) {
                        return Err(format!("Invalid user in SSH URL: '{spec}'"));
                    }
                    (Some(u.to_string()), hp)
                }
                None => (None, authority),
            };

            let (host, port) = match host_port.rsplit_once(':') {
                Some((h, p_str)) => {
                    let p: u16 = p_str
                        .parse()
                        .map_err(|_| format!("Invalid port '{p_str}' in SSH URL: '{spec}'"))?;
                    if p == 0 {
                        return Err(format!("Port cannot be 0 in SSH URL: '{spec}'"));
                    }
                    (h, Some(p))
                }
                None => (host_port, None),
            };

            Self::validate_host(host, spec)?;
            return Ok(Self {
                user,
                host: host.to_string(),
                port,
                path: path.to_string(),
            });
        }

        let Some((lhs, path)) = trimmed.split_once(':') else {
            return Err(format!(
                "Invalid SSH target '{spec}': expected 'ssh://[user@]host[:port]/path' or '[user@]host:/path'"
            ));
        };
        if path.is_empty() {
            return Err(format!("Missing remote path in SSH target: '{spec}'"));
        }

        let (user, host) = match lhs.rsplit_once('@') {
            Some((u, h)) => {
                if u.is_empty() || u.chars().any(char::is_whitespace) {
                    return Err(format!("Invalid user in SSH target: '{spec}'"));
                }
                (Some(u.to_string()), h)
            }
            None => (None, lhs),
        };

        Self::validate_host(host, spec)?;
        Ok(Self {
            user,
            host: host.to_string(),
            port: None,
            path: path.to_string(),
        })
    }

    fn validate_host(host: &str, spec: &str) -> Result<(), String> {
        if host.is_empty()
            || host.starts_with('-')
            || host.chars().any(|c| c.is_whitespace() || c == '/' || c == ':')
        {
            return Err(format!("Invalid host '{host}' in SSH target: '{spec}'"));
        }
        Ok(())
    }

    /// Returns the `[user@]host` destination argument passed to `ssh`.
    pub fn ssh_destination(&self) -> String {
        match &self.user {
            Some(u) => format!("{u}@{}", self.host),
            None => self.host.clone(),
        }
    }

    /// Formats the target back into a canonical parseable specifier string.
    pub fn display_spec(&self) -> String {
        let dest = self.ssh_destination();
        if let Some(port) = self.port {
            let norm_path = if self.path.starts_with('/') {
                self.path.clone()
            } else {
                format!("/{}", self.path)
            };
            format!("ssh://{dest}:{port}{norm_path}")
        } else {
            format!("{dest}:{}", self.path)
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RemoteEntry {
    pub name: String,
    pub path: String,
    pub is_dir: bool,
}

#[derive(Debug, Clone)]
pub struct RemoteWorkspace {
    pub target: SshTarget,
}

impl RemoteWorkspace {
    pub fn new(target: SshTarget) -> Self {
        Self { target }
    }

    pub fn from_spec(spec: &str) -> Result<Self, String> {
        Ok(Self::new(SshTarget::parse(spec)?))
    }

    fn build_ssh_command(&self) -> Command {
        let mut cmd = Command::new("ssh");
        cmd.args(["-o", "BatchMode=yes", "-o", "ConnectTimeout=5"]);
        if let Some(port) = self.target.port {
            cmd.args(["-p", &port.to_string()]);
        }
        cmd.arg("--");
        cmd.arg(self.target.ssh_destination());
        cmd
    }

    fn resolve_remote_path(&self, path: &str) -> String {
        if path.is_empty() || path == "." {
            return self.target.path.clone();
        }
        if path.starts_with('/') {
            return path.to_string();
        }
        let base = self.target.path.trim_end_matches('/');
        format!("{base}/{path}")
    }

    /// Executes an arbitrary command on the remote host via `ssh`.
    pub fn run_command(&self, remote_cmd: &str) -> Result<String, String> {
        let output = self
            .build_ssh_command()
            .arg(remote_cmd)
            .output()
            .map_err(|e| format!("Failed to spawn ssh: {e}"))?;

        if output.status.success() {
            Ok(String::from_utf8_lossy(&output.stdout).to_string())
        } else {
            let code = output.status.code().unwrap_or(-1);
            let stderr = String::from_utf8_lossy(&output.stderr);
            Err(format!("ssh exited with code {code}: {}", stderr.trim()))
        }
    }

    /// Lists entries in a remote directory (relative to workspace root, or absolute).
    pub fn list_dir(&self, path: Option<&str>) -> Result<Vec<RemoteEntry>, String> {
        let dir = self.resolve_remote_path(path.unwrap_or(""));
        let remote_cmd = format!("ls -1Ap -- {}", shell_quote(&dir));
        let stdout = self.run_command(&remote_cmd)?;
        let base = dir.trim_end_matches('/');
        let mut entries = Vec::new();
        for line in stdout.lines() {
            let raw = line.trim_end_matches('\r');
            if raw.is_empty() || raw == "./" || raw == "../" {
                continue;
            }
            let (is_dir, name) = if let Some(stripped) = raw.strip_suffix('/') {
                (true, stripped.to_string())
            } else {
                (false, raw.to_string())
            };
            let full_path = if base.is_empty() {
                format!("/{name}")
            } else {
                format!("{base}/{name}")
            };
            entries.push(RemoteEntry {
                name,
                path: full_path,
                is_dir,
            });
        }
        Ok(entries)
    }

    /// Reads a UTF-8 file from the remote workspace.
    pub fn read_file(&self, path: &str) -> Result<String, String> {
        let full = self.resolve_remote_path(path);
        let remote_cmd = format!("cat -- {}", shell_quote(&full));
        self.run_command(&remote_cmd)
    }

    /// Writes `content` to a file in the remote workspace via `ssh` stdin piping.
    pub fn write_file(&self, path: &str, content: &str) -> Result<(), String> {
        let full = self.resolve_remote_path(path);
        let remote_cmd = format!("cat > {}", shell_quote(&full));
        let mut child = self
            .build_ssh_command()
            .arg(remote_cmd)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|e| format!("Failed to spawn ssh: {e}"))?;

        if let Some(mut stdin) = child.stdin.take() {
            stdin
                .write_all(content.as_bytes())
                .map_err(|e| format!("Failed to stream file content over ssh: {e}"))?;
        }

        let output = child
            .wait_with_output()
            .map_err(|e| format!("Failed waiting for ssh write_file: {e}"))?;

        if output.status.success() {
            Ok(())
        } else {
            let code = output.status.code().unwrap_or(-1);
            let stderr = String::from_utf8_lossy(&output.stderr);
            Err(format!("ssh write_file exited with code {code}: {}", stderr.trim()))
        }
    }

    /// Returns the active git branch of the remote workspace, or `None` if not a git repo.
    pub fn git_branch(&self) -> Result<Option<String>, String> {
        let remote_cmd = format!(
            "git -C {} rev-parse --abbrev-ref HEAD 2>/dev/null || true",
            shell_quote(&self.target.path)
        );
        let out = self.run_command(&remote_cmd)?;
        let branch = out.trim();
        if branch.is_empty() {
            Ok(None)
        } else {
            Ok(Some(branch.to_string()))
        }
    }
}
