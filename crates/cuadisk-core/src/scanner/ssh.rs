use std::collections::HashMap;
use std::io::{BufRead, BufReader};
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::time::Instant;

use serde::{Deserialize, Serialize};

use crate::bloat::{BloatAction, BloatItemDto};
use crate::scanner::{ScanCancelToken, ScanProgress, TopChildPreview};
use crate::store::{NodeFlags, NodeId, ScanMode, ScanStore};
use crate::{BatchOpReport, CoreError, CoreResult};

#[cfg(windows)]
use std::os::windows::process::CommandExt;

#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

const PROGRESS_INTERVAL_MS: u64 = 120;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SshTargetConfig {
    pub host: String,
    #[serde(default)]
    pub user: Option<String>,
    #[serde(default)]
    pub port: Option<u16>,
    #[serde(default)]
    pub identity_file: Option<String>,
    #[serde(default = "default_remote_path")]
    pub remote_path: String,
    #[serde(default = "default_true")]
    pub one_file_system: bool,
    #[serde(default = "default_true")]
    pub read_only: bool,
}

fn default_remote_path() -> String {
    "/".to_owned()
}

fn default_true() -> bool {
    true
}

impl SshTargetConfig {
    pub fn destination(&self) -> String {
        let host = self.host.trim();
        match self.user.as_deref().map(str::trim).filter(|u| !u.is_empty()) {
            Some(user) => format!("{user}@{host}"),
            None => host.to_owned(),
        }
    }

    pub fn display_target(&self) -> String {
        let path = normalize_posix_path(&self.remote_path);
        format!("ssh://{}:{}", self.destination(), path)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SshConfigHost {
    pub alias: String,
    pub host_name: Option<String>,
    pub user: Option<String>,
    pub port: Option<u16>,
    pub identity_file: Option<String>,
}

pub fn posix_single_quote(input: &str) -> String {
    let mut out = String::with_capacity(input.len() + 2);
    out.push('\'');
    for ch in input.chars() {
        if ch == '\'' {
            out.push_str("'\\''");
        } else {
            out.push(ch);
        }
    }
    out.push('\'');
    out
}

pub fn normalize_posix_path(raw: &str) -> String {
    let trimmed = raw.trim().replace('\\', "/");
    if trimmed.is_empty() || trimmed == "/" {
        return "/".to_owned();
    }
    let collapsed = trimmed
        .split('/')
        .filter(|seg| !seg.is_empty())
        .collect::<Vec<_>>()
        .join("/");
    if trimmed.starts_with('~') {
        if collapsed == "~" {
            "~".to_owned()
        } else {
            collapsed
        }
    } else {
        format!("/{collapsed}")
    }
}

pub fn validate_ssh_config(cfg: &SshTargetConfig) -> CoreResult<SshTargetConfig> {
    let host = cfg.host.trim();
    if host.is_empty() {
        return Err(CoreError::InvalidInput("SSH host cannot be empty".into()));
    }
    if host.starts_with('-')
        || host
            .chars()
            .any(|c| c.is_whitespace() || c.is_control() || matches!(c, ';' | '&' | '|' | '$' | '`' | '\'' | '"'))
    {
        return Err(CoreError::InvalidInput(format!(
            "invalid SSH host name: {host}"
        )));
    }

    let user = cfg
        .user
        .as_deref()
        .map(str::trim)
        .filter(|u| !u.is_empty())
        .map(|u| {
            if u.starts_with('-')
                || u.chars().any(|c| {
                    c.is_whitespace()
                        || c.is_control()
                        || matches!(c, ';' | '&' | '|' | '$' | '`' | '\'' | '"' | '@')
                })
            {
                Err(CoreError::InvalidInput(format!("invalid SSH user: {u}")))
            } else {
                Ok(u.to_owned())
            }
        })
        .transpose()?;

    if let Some(port) = cfg.port {
        if port == 0 {
            return Err(CoreError::InvalidInput("SSH port must be 1..65535".into()));
        }
    }

    let identity_file = cfg
        .identity_file
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|s| {
            if s.chars().any(|c| c.is_control()) {
                Err(CoreError::InvalidInput("invalid SSH identity file path".into()))
            } else {
                Ok(s.to_owned())
            }
        })
        .transpose()?;

    let raw_path = cfg.remote_path.trim();
    if raw_path.contains('\0') || raw_path.contains('\n') || raw_path.contains('\r') {
        return Err(CoreError::InvalidInput("invalid remote path".into()));
    }
    let remote_path = normalize_posix_path(if raw_path.is_empty() { "/" } else { raw_path });

    Ok(SshTargetConfig {
        host: host.to_owned(),
        user,
        port: cfg.port,
        identity_file,
        remote_path,
        one_file_system: cfg.one_file_system,
        read_only: cfg.read_only,
    })
}

pub fn parse_ssh_config(content: &str) -> Vec<SshConfigHost> {
    let mut hosts: Vec<SshConfigHost> = Vec::new();
    let mut active_indices: Vec<usize> = Vec::new();

    for raw_line in content.lines() {
        let without_comment = raw_line.split('#').next().unwrap_or("").trim();
        if without_comment.is_empty() {
            continue;
        }
        let (key, value) = if let Some((k, v)) = without_comment.split_once('=') {
            (k.trim(), v.trim())
        } else {
            let mut parts = without_comment.splitn(2, char::is_whitespace);
            let k = parts.next().unwrap_or("").trim();
            let v = parts.next().unwrap_or("").trim();
            (k, v)
        };
        if key.is_empty() || value.is_empty() {
            continue;
        }
        let key_lower = key.to_ascii_lowercase();
        let unquoted = value.trim_matches('"').trim_matches('\'');

        if key_lower == "host" {
            active_indices.clear();
            for pattern in value.split_whitespace() {
                let pat = pattern.trim_matches('"');
                if pat.is_empty()
                    || pat.contains('*')
                    || pat.contains('?')
                    || pat.starts_with('!')
                    || pat.starts_with('-')
                {
                    continue;
                }
                if let Some(existing) = hosts.iter().position(|h| h.alias.eq_ignore_ascii_case(pat)) {
                    active_indices.push(existing);
                } else {
                    let idx = hosts.len();
                    hosts.push(SshConfigHost {
                        alias: pat.to_owned(),
                        host_name: None,
                        user: None,
                        port: None,
                        identity_file: None,
                    });
                    active_indices.push(idx);
                }
            }
            continue;
        }

        if key_lower == "match" {
            active_indices.clear();
            continue;
        }

        for &idx in &active_indices {
            let entry = &mut hosts[idx];
            match key_lower.as_str() {
                "hostname" if entry.host_name.is_none() => {
                    entry.host_name = Some(unquoted.to_owned());
                }
                "user" if entry.user.is_none() => {
                    entry.user = Some(unquoted.to_owned());
                }
                "port" if entry.port.is_none() => {
                    if let Ok(p) = unquoted.parse::<u16>() {
                        if p > 0 {
                            entry.port = Some(p);
                        }
                    }
                }
                "identityfile" if entry.identity_file.is_none() => {
                    entry.identity_file = Some(unquoted.to_owned());
                }
                _ => {}
            }
        }
    }

    hosts
}

pub fn list_ssh_config_hosts() -> Vec<SshConfigHost> {
    let home = std::env::var_os("USERPROFILE")
        .or_else(|| std::env::var_os("HOME"))
        .map(PathBuf::from);
    let Some(home_dir) = home else {
        return Vec::new();
    };
    let config_path = home_dir.join(".ssh").join("config");
    let Ok(content) = std::fs::read_to_string(config_path) else {
        return Vec::new();
    };
    parse_ssh_config(&content)
}

fn build_ssh_base_args(cfg: &SshTargetConfig, batch_mode: bool) -> Vec<String> {
    let mut args = Vec::new();
    if batch_mode {
        args.push("-o".into());
        args.push("BatchMode=yes".into());
    }
    args.push("-o".into());
    args.push("ConnectTimeout=12".into());
    args.push("-o".into());
    args.push("StrictHostKeyChecking=accept-new".into());
    if let Some(port) = cfg.port {
        args.push("-p".into());
        args.push(port.to_string());
    }
    if let Some(ref key) = cfg.identity_file {
        args.push("-i".into());
        args.push(key.clone());
    }
    args.push(cfg.destination());
    args
}

fn build_remote_scan_command(remote_path: &str, one_file_system: bool) -> String {
    let quoted = posix_single_quote(remote_path);
    let xdev = if one_file_system { " -xdev" } else { "" };
    // Try ultra-fast GNU find -printf first; fall back cleanly to python3 os.scandir on macOS/Alpine/BusyBox.
    format!(
        "P={quoted}; \
if find \"$P\" -maxdepth 0 -printf '' >/dev/null 2>&1; then \
  find \"$P\"{xdev} -printf '%y\\t%s\\t%b\\t%T@\\t%P\\n' 2>/dev/null; \
elif command -v python3 >/dev/null 2>&1; then \
  python3 -c 'import os,sys; root=os.path.abspath(sys.argv[1]); xdev=(sys.argv[2]==\"1\"); rdev=os.lstat(root).st_dev; \
def walk(cur, rel): \
  try: it=os.scandir(cur) \
  except OSError: return \
  with it: \
    for e in it: \
      try: st=e.stat(follow_symlinks=False) \
      except OSError: continue \
      rp=e.name if not rel else rel+\"/\"+e.name; \
      if e.is_symlink(): print(f\"l\\t{{st.st_size}}\\t{{getattr(st,\\\"st_blocks\\\",0)}}\\t{{int(st.st_mtime)}}\\t{{rp}}\") \
      elif e.is_dir(follow_symlinks=False): \
        if xdev and st.st_dev!=rdev: continue \
        print(f\"d\\t0\\t0\\t{{int(st.st_mtime)}}\\t{{rp}}\"); walk(e.path, rp) \
      else: print(f\"f\\t{{st.st_size}}\\t{{getattr(st,\\\"st_blocks\\\",0)}}\\t{{int(st.st_mtime)}}\\t{{rp}}\") \
walk(root, \"\")' \"$P\" \"{xdev_flag}\"; \
else \
  echo 'CUADISK_ERR: remote host requires GNU find or python3' >&2; exit 127; \
fi",
        xdev_flag = if one_file_system { "1" } else { "0" }
    )
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct ParsedRemoteEntry<'a> {
    kind: u8,
    logical_size: u64,
    allocated_size: u64,
    mtime_secs: i64,
    rel_path: &'a str,
}

fn parse_find_tsv_line(line: &str) -> Option<ParsedRemoteEntry<'_>> {
    let mut parts = line.splitn(5, '\t');
    let kind_str = parts.next()?.trim();
    let size_str = parts.next()?.trim();
    let blocks_str = parts.next()?.trim();
    let mtime_str = parts.next()?.trim();
    let rel_path = parts.next()?.trim_end_matches('\r');
    if rel_path.is_empty() {
        return None;
    }
    let kind = *kind_str.as_bytes().first()?;
    let logical_size = size_str.parse::<u64>().unwrap_or(0);
    let blocks_512 = blocks_str.parse::<u64>().unwrap_or(0);
    let allocated_size = if kind == b'd' {
        0
    } else if blocks_512 > 0 {
        blocks_512.saturating_mul(512)
    } else {
        logical_size
    };
    let mtime_secs = mtime_str
        .split('.')
        .next()
        .and_then(|s| s.parse::<i64>().ok())
        .unwrap_or(0);

    Some(ParsedRemoteEntry {
        kind,
        logical_size: if kind == b'd' { 0 } else { logical_size },
        allocated_size,
        mtime_secs,
        rel_path,
    })
}

pub fn build_store_from_ssh_lines<I, S>(
    root_path: &str,
    lines: I,
    cancel: &ScanCancelToken,
    mut on_progress: impl FnMut(ScanProgress),
) -> CoreResult<ScanStore>
where
    I: IntoIterator<Item = S>,
    S: AsRef<str>,
{
    let mut store = ScanStore::new(root_path, ScanMode::Ssh);
    let root_id = store.root_id();
    let mut dir_map: HashMap<String, NodeId> = HashMap::new();
    let mut top_bytes: HashMap<String, (u64, bool)> = HashMap::new();

    let start = Instant::now();
    let mut last_emit_ms = 0u64;
    let mut files_scanned = 0u64;
    let mut folders_scanned = 0u64;
    let mut bytes_scanned = 0u64;

    for raw in lines {
        if cancel.is_cancelled() {
            return Err(CoreError::Cancelled);
        }
        let line = raw.as_ref();
        let Some(entry) = parse_find_tsv_line(line) else {
            continue;
        };

        let rel = entry.rel_path.trim_start_matches('/');
        if rel.is_empty() {
            continue;
        }

        let (parent_rel, name) = match rel.rsplit_once('/') {
            Some((p, n)) => (p, n),
            None => ("", rel),
        };
        if name.is_empty() || name == "." || name == ".." {
            continue;
        }

        let parent_id = if parent_rel.is_empty() {
            root_id
        } else {
            ensure_dir_path(&mut store, &mut dir_map, root_id, parent_rel, &mut folders_scanned)
        };

        if entry.kind == b'd' {
            if !dir_map.contains_key(rel) {
                let id = store.add_node(
                    parent_id,
                    name,
                    NodeFlags::DIR,
                    0,
                    0,
                    entry.mtime_secs,
                    entry.mtime_secs,
                    entry.mtime_secs,
                    0,
                );
                dir_map.insert(rel.to_owned(), id);
                folders_scanned += 1;
            }
        } else {
            let mut flags = NodeFlags::empty();
            if entry.kind == b'l' {
                flags |= NodeFlags::SYMLINK;
            }
            if name.starts_with('.') {
                flags |= NodeFlags::HIDDEN;
            }
            store.add_node(
                parent_id,
                name,
                flags,
                entry.logical_size,
                entry.allocated_size,
                entry.mtime_secs,
                entry.mtime_secs,
                entry.mtime_secs,
                0,
            );
            files_scanned += 1;
            bytes_scanned = bytes_scanned.saturating_add(entry.logical_size);

            let top_seg = rel.split('/').next().unwrap_or(name);
            let is_top_dir = rel.contains('/');
            let tb = top_bytes.entry(top_seg.to_owned()).or_insert((0, is_top_dir));
            tb.0 = tb.0.saturating_add(entry.logical_size);
        }

        let elapsed_ms = start.elapsed().as_millis() as u64;
        if elapsed_ms.saturating_sub(last_emit_ms) >= PROGRESS_INTERVAL_MS {
            last_emit_ms = elapsed_ms;
            let mut preview: Vec<TopChildPreview> = top_bytes
                .iter()
                .map(|(k, &(b, is_dir))| TopChildPreview {
                    name: k.clone(),
                    bytes: b,
                    is_dir,
                })
                .collect();
            preview.sort_by(|a, b| b.bytes.cmp(&a.bytes));
            preview.truncate(8);
            on_progress(ScanProgress {
                mode: ScanMode::Ssh,
                files_scanned,
                folders_scanned,
                bytes_scanned,
                elapsed_ms,
                access_denied_count: 0,
                top_children: preview,
            });
        }
    }

    if cancel.is_cancelled() {
        return Err(CoreError::Cancelled);
    }

    store.finalize_aggregation();
    Ok(store)
}

fn ensure_dir_path(
    store: &mut ScanStore,
    dir_map: &mut HashMap<String, NodeId>,
    root_id: NodeId,
    dir_rel: &str,
    folders_scanned: &mut u64,
) -> NodeId {
    if let Some(&id) = dir_map.get(dir_rel) {
        return id;
    }
    let mut cur_parent = root_id;
    let mut acc = String::with_capacity(dir_rel.len());
    for seg in dir_rel.split('/').filter(|s| !s.is_empty()) {
        if !acc.is_empty() {
            acc.push('/');
        }
        acc.push_str(seg);
        if let Some(&existing) = dir_map.get(&acc) {
            cur_parent = existing;
        } else {
            let id = store.add_node(cur_parent, seg, NodeFlags::DIR, 0, 0, 0, 0, 0, 0);
            dir_map.insert(acc.clone(), id);
            cur_parent = id;
            *folders_scanned += 1;
        }
    }
    cur_parent
}

pub fn scan_ssh_target(
    raw_cfg: &SshTargetConfig,
    cancel: &ScanCancelToken,
    on_progress: impl FnMut(ScanProgress),
) -> CoreResult<ScanStore> {
    let cfg = validate_ssh_config(raw_cfg)?;
    let remote_cmd = build_remote_scan_command(&cfg.remote_path, cfg.one_file_system);
    let mut args = build_ssh_base_args(&cfg, true);
    args.push(remote_cmd);

    let mut cmd = Command::new("ssh");
    cmd.args(&args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    #[cfg(windows)]
    cmd.creation_flags(CREATE_NO_WINDOW);

    let mut child = cmd.spawn().map_err(|err| {
        CoreError::Other(format!(
            "failed to start ssh.exe (ensure OpenSSH Client is installed): {err}"
        ))
    })?;

    let stdout = child
        .stdout
        .take()
        .ok_or_else(|| CoreError::Other("failed to capture SSH stdout".into()))?;
    let stderr = child.stderr.take();

    let stderr_handle = std::thread::spawn(move || -> String {
        let mut buf = String::new();
        if let Some(mut se) = stderr {
            use std::io::Read;
            let _ = se.read_to_string(&mut buf);
        }
        buf
    });

    let reader = BufReader::with_capacity(64 * 1024, stdout);
    let lines = reader.lines().map_while(Result::ok);
    let store_res = build_store_from_ssh_lines(&cfg.remote_path, lines, cancel, on_progress);

    if cancel.is_cancelled() {
        let _ = child.kill();
        let _ = child.wait();
        let _ = stderr_handle.join();
        return Err(CoreError::Cancelled);
    }

    let status = child
        .wait()
        .map_err(|err| CoreError::Other(format!("failed waiting for ssh process: {err}")))?;
    let stderr_text = stderr_handle.join().unwrap_or_default();

    let store = store_res?;
    if !status.success() && store.len() <= 1 {
        let detail = stderr_text.trim();
        let hint = if detail.to_ascii_lowercase().contains("permission denied") {
            " (ensure your SSH key is loaded in ssh-agent or configured in ~/.ssh/config)"
        } else {
            ""
        };
        return Err(CoreError::Other(format!(
            "SSH scan failed (exit {}): {}{}",
            status.code().unwrap_or(-1),
            if detail.is_empty() {
                "remote command returned error"
            } else {
                detail
            },
            hint
        )));
    }

    Ok(store)
}

pub fn is_protected_linux_path(raw: &str) -> bool {
    let norm = normalize_posix_path(raw);
    if !norm.starts_with('/') {
        return true;
    }
    if norm.split('/').any(|seg| seg == "..") {
        return true;
    }
    matches!(
        norm.as_str(),
        "/"
            | "/bin"
            | "/boot"
            | "/dev"
            | "/etc"
            | "/home"
            | "/lib"
            | "/lib32"
            | "/lib64"
            | "/mnt"
            | "/opt"
            | "/proc"
            | "/root"
            | "/run"
            | "/sbin"
            | "/srv"
            | "/sys"
            | "/tmp"
            | "/usr"
            | "/var"
            | "/var/lib"
            | "/var/log"
            | "/var/www"
    )
}

pub fn delete_ssh_paths(
    raw_cfg: &SshTargetConfig,
    paths: &[String],
) -> CoreResult<BatchOpReport> {
    let cfg = validate_ssh_config(raw_cfg)?;
    if cfg.read_only {
        return Err(CoreError::InvalidInput(
            "SSH tab is in read-only mode. Unlock Remote Delete to remove files.".into(),
        ));
    }

    let mut report = BatchOpReport::default();
    for raw_path in paths {
        let norm = normalize_posix_path(raw_path);
        if is_protected_linux_path(&norm) {
            report.errors.push((
                raw_path.clone(),
                "blocked: protected Linux root/system directory".into(),
            ));
            continue;
        }
        let quoted = posix_single_quote(&norm);
        let remote_cmd = format!("rm -rf -- {quoted}");
        let mut args = build_ssh_base_args(&cfg, true);
        args.push(remote_cmd);

        let mut cmd = Command::new("ssh");
        cmd.args(&args).stdin(Stdio::null());
        #[cfg(windows)]
        cmd.creation_flags(CREATE_NO_WINDOW);

        match cmd.output() {
            Ok(out) if out.status.success() => {
                report.succeeded += 1;
            }
            Ok(out) => {
                let err_msg = String::from_utf8_lossy(&out.stderr).trim().to_owned();
                report.errors.push((
                    norm,
                    if err_msg.is_empty() {
                        format!("remote rm failed with exit {}", out.status.code().unwrap_or(-1))
                    } else {
                        err_msg
                    },
                ));
            }
            Err(err) => {
                report
                    .errors
                    .push((norm, format!("failed to run ssh delete: {err}")));
            }
        }
    }

    Ok(report)
}

pub fn inspect_ssh_bloat(raw_cfg: &SshTargetConfig) -> CoreResult<Vec<BloatItemDto>> {
    let cfg = validate_ssh_config(raw_cfg)?;
    let probe = "\
du_b() { [ -e \"$1\" ] && du -sb \"$1\" 2>/dev/null | awk '{print $1}' || echo 0; }; \
printf 'journal\\t/var/log/journal\\t%s\\n' \"$(du_b /var/log/journal)\"; \
printf 'apt\\t/var/cache/apt/archives\\t%s\\n' \"$(du_b /var/cache/apt/archives)\"; \
printf 'dnf\\t/var/cache/dnf\\t%s\\n' \"$(du_b /var/cache/dnf)\"; \
printf 'varlog\\t/var/log\\t%s\\n' \"$(du_b /var/log)\"; \
printf 'tmp\\t/tmp\\t%s\\n' \"$(du_b /tmp)\"; \
printf 'docker\\t/var/lib/docker\\t%s\\n' \"$(du_b /var/lib/docker)\"; \
printf 'usercache\\t~/.cache\\t%s\\n' \"$(du_b \"$HOME/.cache\")\"";

    let mut args = build_ssh_base_args(&cfg, true);
    args.push(probe.to_owned());

    let mut cmd = Command::new("ssh");
    cmd.args(&args).stdin(Stdio::null());
    #[cfg(windows)]
    cmd.creation_flags(CREATE_NO_WINDOW);

    let out = cmd
        .output()
        .map_err(|err| CoreError::Other(format!("failed to probe Linux bloat via SSH: {err}")))?;

    let stdout = String::from_utf8_lossy(&out.stdout);
    let mut items = Vec::new();
    for line in stdout.lines() {
        let mut parts = line.splitn(3, '\t');
        let Some(id) = parts.next() else { continue };
        let Some(path) = parts.next() else { continue };
        let bytes = parts
            .next()
            .and_then(|s| s.trim().parse::<u64>().ok())
            .unwrap_or(0);
        if bytes == 0 {
            continue;
        }
        let (title, explanation_key, cleanup_cmd) = match id {
            "docker" => (
                "Docker Storage (/var/lib/docker)",
                "bloat.explain.linuxDocker",
                "docker system df && docker system prune -af",
            ),
            "journal" => (
                "Systemd Journal Logs",
                "bloat.explain.linuxJournal",
                "sudo journalctl --disk-usage && sudo journalctl --vacuum-size=200M",
            ),
            "apt" => (
                "APT Package Cache",
                "bloat.explain.linuxApt",
                "sudo apt-get clean && sudo apt-get autoremove -y",
            ),
            "dnf" => (
                "DNF / YUM Package Cache",
                "bloat.explain.linuxDnf",
                "sudo dnf clean all",
            ),
            "varlog" => (
                "System & Application Logs (/var/log)",
                "bloat.explain.linuxVarLog",
                "sudo du -sh /var/log/* | sort -hr | head -n 20",
            ),
            "tmp" => (
                "Linux Temp (/tmp)",
                "bloat.explain.linuxTmp",
                "sudo find /tmp -type f -mtime +7 -ls",
            ),
            "usercache" => (
                "User Cache (~/.cache)",
                "bloat.explain.linuxUserCache",
                "du -sh ~/.cache/* | sort -hr | head -n 20",
            ),
            _ => continue,
        };
        items.push(BloatItemDto {
            id: format!("linux-{id}"),
            title: title.to_owned(),
            path: path.to_owned(),
            bytes,
            size_label: None,
            explanation_key: explanation_key.to_owned(),
            safe_action: BloatAction::CopyCommand(cleanup_cmd.to_owned()),
        });
    }
    items.sort_by(|a, b| b.bytes.cmp(&a.bytes));
    Ok(items)
}

pub fn open_ssh_terminal(raw_cfg: &SshTargetConfig, remote_dir: &str) -> CoreResult<()> {
    let cfg = validate_ssh_config(raw_cfg)?;
    let clean_dir = normalize_posix_path(remote_dir);
    let quoted_dir = posix_single_quote(&clean_dir);
    let remote_cmd = format!("cd {quoted_dir} && exec \"${{SHELL:-/bin/sh}}\" -l");

    let mut ssh_args = build_ssh_base_args(&cfg, false);
    ssh_args.insert(0, "-t".into());
    ssh_args.push(remote_cmd);

    #[cfg(windows)]
    {
        if Command::new("wt.exe")
            .arg("ssh")
            .args(&ssh_args)
            .spawn()
            .is_ok()
        {
            return Ok(());
        }
        Command::new("cmd.exe")
            .args(["/c", "start", "ssh"])
            .args(&ssh_args)
            .spawn()
            .map_err(|err| CoreError::Other(format!("failed to open SSH terminal: {err}")))?;
        Ok(())
    }

    #[cfg(target_os = "macos")]
    {
        crate::platform::macos::file_ops::open_ssh_terminal_macos(&ssh_args)
    }

    #[cfg(not(any(windows, target_os = "macos")))]
    {
        let _ = ssh_args;
        Err(CoreError::Other(
            "open_ssh_terminal is only supported on Windows and macOS".into(),
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_ssh_config_extracts_hosts_and_skips_wildcards() {
        let sample = r#"
# Global defaults
Host *
    ServerAliveInterval 60

Host prod-vps web1
    HostName 203.0.113.10
    User deploy
    Port 2222
    IdentityFile ~/.ssh/id_ed25519

Host staging
    HostName=198.51.100.7
    User ubuntu
"#;
        let hosts = parse_ssh_config(sample);
        assert_eq!(hosts.len(), 3);
        assert_eq!(hosts[0].alias, "prod-vps");
        assert_eq!(hosts[0].host_name.as_deref(), Some("203.0.113.10"));
        assert_eq!(hosts[0].user.as_deref(), Some("deploy"));
        assert_eq!(hosts[0].port, Some(2222));
        assert_eq!(hosts[0].identity_file.as_deref(), Some("~/.ssh/id_ed25519"));
        assert_eq!(hosts[1].alias, "web1");
        assert_eq!(hosts[2].alias, "staging");
        assert_eq!(hosts[2].host_name.as_deref(), Some("198.51.100.7"));
    }

    #[test]
    fn validate_ssh_config_blocks_option_injection_and_bad_paths() {
        let bad = SshTargetConfig {
            host: "-oProxyCommand=calc".into(),
            user: None,
            port: None,
            identity_file: None,
            remote_path: "/var".into(),
            one_file_system: true,
            read_only: true,
        };
        assert!(validate_ssh_config(&bad).is_err());

        let good = SshTargetConfig {
            host: "prod-vps".into(),
            user: Some("root".into()),
            port: Some(22),
            identity_file: None,
            remote_path: "/var/www/".into(),
            one_file_system: true,
            read_only: true,
        };
        let valid = validate_ssh_config(&good).unwrap();
        assert_eq!(valid.remote_path, "/var/www");
    }

    #[test]
    fn posix_single_quote_escapes_embedded_quotes_safely() {
        assert_eq!(posix_single_quote("/var/www"), "'/var/www'");
        assert_eq!(
            posix_single_quote("/tmp/it's $(rm -rf /)"),
            "'/tmp/it'\\''s $(rm -rf /)'"
        );
    }

    #[test]
    fn protected_linux_paths_blocks_root_and_critical_system_dirs() {
        assert!(is_protected_linux_path("/"));
        assert!(is_protected_linux_path("/etc"));
        assert!(is_protected_linux_path("/var/log"));
        assert!(is_protected_linux_path("/var/www/../etc"));
        assert!(!is_protected_linux_path("/var/www/old-app/node_modules"));
        assert!(!is_protected_linux_path("/tmp/build-cache"));
    }

    #[test]
    fn build_store_from_ssh_lines_aggregates_posix_paths_and_sizes() {
        let lines = [
            "d\t0\t0\t1700000000\tapp",
            "f\t1024\t8\t1700000100\tapp/index.js",
            "d\t0\t0\t1700000050\tapp/node_modules",
            "f\t4096\t16\t1700000200\tapp/node_modules/pkg.bin",
            "f\t512\t4\t1700000300\tlogs/access.log",
        ];
        let cancel = ScanCancelToken::new();
        let store = build_store_from_ssh_lines("/var/www", lines, &cancel, |_| {}).unwrap();
        assert_eq!(store.scan_mode(), ScanMode::Ssh);
        let root = store.node(store.root_id());
        assert_eq!(root.logical_size, 1024 + 4096 + 512);
        assert_eq!(root.allocated_size, 8 * 512 + 16 * 512 + 4 * 512);
        assert_eq!(root.file_count, 3);
        assert_eq!(root.folder_count, 3); // app, node_modules, logs

        let children: Vec<String> = store
            .children_of(store.root_id())
            .map(|id| store.node_path(id))
            .collect();
        assert!(children.contains(&"/var/www/app".to_owned()));
        assert!(children.contains(&"/var/www/logs".to_owned()));
    }
}
