import { useEffect, useId, useRef, useState } from "react";
import { FolderOpen, KeyRound, Loader2, Lock, Server, Terminal, X } from "lucide-react";
import { t } from "../lib/i18n";
import { isTauriRuntime, listSshHosts, pickOpenFile } from "../lib/ipc";
import { useAppStore } from "../store/appStore";
import type { SshConfigHost, SshTargetConfig } from "../types/api";

export interface SshConnectModalProps {
  open: boolean;
  onClose: () => void;
  onConnect: (config: SshTargetConfig) => Promise<void> | void;
}

const PATH_PRESETS = ["/", "/var", "/var/www", "/home", "/tmp"] as const;

export function parseSshCommandInput(raw: string): {
  host?: string;
  user?: string;
  port?: string;
  identityFile?: string;
} | null {
  const trimmed = raw.trim();
  if (!trimmed) return null;
  // Trigger when pasting a full `ssh ...` command or `user@host` string
  const looksLikeCmd = /^ssh\s+/i.test(trimmed) || /\s-[ip]\s+/i.test(trimmed);
  if (!looksLikeCmd && trimmed.includes("@") && !/\s/.test(trimmed)) {
    const [u, h] = trimmed.split("@");
    if (u && h) return { user: u, host: h };
    return null;
  }
  if (!looksLikeCmd) return null;

  // Tokenize respecting single/double quotes (preserving Windows backslashes)
  const tokens: string[] = [];
  const re = /"([^"]+)"|'([^']+)'|(\S+)/g;
  let m: RegExpExecArray | null;
  while ((m = re.exec(trimmed)) !== null) {
    tokens.push(m[1] ?? m[2] ?? m[3]);
  }
  if (tokens.length === 0) return null;
  let idx = tokens[0].toLowerCase() === "ssh" || tokens[0].toLowerCase() === "ssh.exe" ? 1 : 0;

  let host: string | undefined;
  let user: string | undefined;
  let port: string | undefined;
  let identityFile: string | undefined;

  while (idx < tokens.length) {
    const tok = tokens[idx];
    if (tok === "-i" && idx + 1 < tokens.length) {
      identityFile = tokens[idx + 1];
      idx += 2;
      continue;
    }
    if (tok === "-p" && idx + 1 < tokens.length) {
      port = tokens[idx + 1].replace(/[^0-9]/g, "");
      idx += 2;
      continue;
    }
    if (tok === "-l" && idx + 1 < tokens.length) {
      user = tokens[idx + 1];
      idx += 2;
      continue;
    }
    if ((tok === "-o" || tok === "-J" || tok === "-F") && idx + 1 < tokens.length) {
      idx += 2;
      continue;
    }
    if (tok.startsWith("-")) {
      idx += 1;
      continue;
    }
    if (!host) {
      if (tok.includes("@")) {
        const [u, h] = tok.split("@");
        if (u) user = u;
        if (h) host = h;
      } else {
        host = tok;
      }
    }
    idx += 1;
  }

  return host || user || port || identityFile ? { host, user, port, identityFile } : null;
}

export function SshConnectModal({ open, onClose, onConnect }: SshConnectModalProps) {
  const locale = useAppStore((s) => s.locale);
  const titleId = useId();
  const hostId = useId();
  const userId = useId();
  const portId = useId();
  const identityId = useId();
  const pathId = useId();
  const xdevId = useId();
  const readOnlyId = useId();

  const hostInputRef = useRef<HTMLInputElement | null>(null);

  const [savedHosts, setSavedHosts] = useState<SshConfigHost[]>([]);
  const [loadingHosts, setLoadingHosts] = useState(false);
  const [host, setHost] = useState("");
  const [user, setUser] = useState("");
  const [portText, setPortText] = useState("");
  const [identityFile, setIdentityFile] = useState("");
  const [remotePath, setRemotePath] = useState("/");
  const [oneFileSystem, setOneFileSystem] = useState(true);
  const [readOnly, setReadOnly] = useState(true);
  const [submitting, setSubmitting] = useState(false);

  useEffect(() => {
    if (!open) return;
    hostInputRef.current?.focus();
    const onKeyDown = (e: KeyboardEvent) => {
      if (e.key === "Escape") {
        e.preventDefault();
        onClose();
      }
    };
    window.addEventListener("keydown", onKeyDown);

    let cancelled = false;
    if (isTauriRuntime() && typeof listSshHosts === "function") {
      setLoadingHosts(true);
      listSshHosts()
        .then((hosts) => {
          if (!cancelled) setSavedHosts(hosts);
        })
        .catch(() => {
          if (!cancelled) setSavedHosts([]);
        })
        .finally(() => {
          if (!cancelled) setLoadingHosts(false);
        });
    }

    return () => {
      cancelled = true;
      window.removeEventListener("keydown", onKeyDown);
    };
  }, [open, onClose]);

  if (!open) return null;

  const applyHostPreset = (item: SshConfigHost) => {
    setHost(item.alias);
    setUser(item.user ?? "");
    setPortText(item.port ? String(item.port) : "");
    setIdentityFile(item.identityFile ?? "");
  };

  const handleHostChange = (val: string) => {
    const parsed = parseSshCommandInput(val);
    if (parsed) {
      if (parsed.host !== undefined) setHost(parsed.host);
      if (parsed.user !== undefined) setUser(parsed.user);
      if (parsed.port !== undefined) setPortText(parsed.port);
      if (parsed.identityFile !== undefined) setIdentityFile(parsed.identityFile);
      return;
    }
    setHost(val);
  };

  const handleBrowseKey = async () => {
    if (!isTauriRuntime() || typeof pickOpenFile !== "function") return;
    try {
      const picked = await pickOpenFile("SSH Private Key", "*");
      if (picked) setIdentityFile(picked);
    } catch (err) {
      useAppStore.getState().setToastError(String(err));
    }
  };

  const handleSubmit = async (e: React.FormEvent) => {
    e.preventDefault();
    const cleanHost = host.trim();
    if (!cleanHost || submitting) return;

    const parsedPort = portText.trim() ? Number(portText.trim()) : null;
    const validPort =
      parsedPort !== null && Number.isInteger(parsedPort) && parsedPort >= 1 && parsedPort <= 65535
        ? parsedPort
        : null;

    setSubmitting(true);
    try {
      await onConnect({
        host: cleanHost,
        user: user.trim() || null,
        port: validPort,
        identityFile: identityFile.trim() || null,
        remotePath: remotePath.trim() || "/",
        oneFileSystem,
        readOnly,
      });
      onClose();
    } finally {
      setSubmitting(false);
    }
  };

  return (
    <div
      className="fluent-modal-backdrop"
      role="presentation"
      onMouseDown={(e) => {
        if (e.target === e.currentTarget && !submitting) onClose();
      }}
    >
      <div
        role="dialog"
        aria-modal="true"
        aria-labelledby={titleId}
        className="fluent-modal"
        style={{ width: 520, maxWidth: "calc(100vw - 32px)" }}
      >
        <div
          className="flex items-center justify-between gap-2 px-4 py-3"
          style={{ borderBottom: "1px solid var(--border-subtle)" }}
        >
          <div className="flex items-center gap-2">
            <Server size={15} style={{ color: "var(--accent-text)" }} />
            <h2 id={titleId} className="m-0 text-[13.5px] font-semibold">
              {t(locale, "ssh.modalTitle")}
            </h2>
          </div>
          <button
            type="button"
            className="fluent-tab-close"
            aria-label={t(locale, "settings.close")}
            onClick={onClose}
          >
            <X size={14} />
          </button>
        </div>

        <form onSubmit={(e) => void handleSubmit(e)} className="flex flex-col gap-3.5 p-4">
          <div className="text-[11.5px]" style={{ color: "var(--text-secondary)" }}>
            {t(locale, "ssh.modalSubtitle")}
          </div>

          <section className="flex flex-col gap-1.5">
            <div className="flex items-center justify-between text-[11px] font-semibold" style={{ color: "var(--text-muted)" }}>
              <span>{t(locale, "ssh.configHosts")}</span>
              {loadingHosts && <Loader2 size={11} className="animate-spin" />}
            </div>

            {savedHosts.length > 0 ? (
              <div
                className="flex flex-col gap-1 overflow-y-auto rounded p-1.5"
                style={{
                  maxHeight: 132,
                  background: "var(--bg-input)",
                  border: "1px solid var(--border-subtle)",
                }}
              >
                {savedHosts.map((item) => {
                  const selected = host.trim().toLowerCase() === item.alias.toLowerCase();
                  return (
                    <button
                      key={item.alias}
                      type="button"
                      className="flex items-center justify-between gap-2 rounded px-2 py-1.5 text-left text-[11.5px] cursor-pointer"
                      style={{
                        border: "1px solid transparent",
                        borderColor: selected ? "var(--border-focus)" : "transparent",
                        background: selected ? "var(--bg-row-selected)" : "transparent",
                        color: "var(--text-primary)",
                      }}
                      onClick={() => applyHostPreset(item)}
                    >
                      <span className="flex items-center gap-2 min-w-0">
                        <Terminal size={12} style={{ color: "var(--accent-text)", flexShrink: 0 }} />
                        <span className="font-semibold truncate">{item.alias}</span>
                        {item.hostName && (
                          <span
                            className="truncate text-[11px]"
                            style={{ color: "var(--text-muted)", fontFamily: "var(--font-mono)" }}
                          >
                            {item.user ? `${item.user}@` : ""}
                            {item.hostName}
                            {item.port ? `:${item.port}` : ""}
                          </span>
                        )}
                      </span>
                      {item.identityFile && (
                        <span className="fluent-badge shrink-0" title={item.identityFile}>
                          <KeyRound size={10} />
                          Key
                        </span>
                      )}
                    </button>
                  );
                })}
              </div>
            ) : (
              <div
                className="rounded px-2.5 py-2 text-[11px]"
                style={{
                  background: "var(--bg-surface-alt)",
                  border: "1px solid var(--border-subtle)",
                  color: "var(--text-muted)",
                }}
              >
                {t(locale, "ssh.noConfigHosts")}
              </div>
            )}
          </section>

          <div className="grid grid-cols-12 gap-2.5">
            <div className="col-span-6 flex flex-col gap-1">
              <label htmlFor={hostId} className="text-[11px] font-medium" style={{ color: "var(--text-secondary)" }}>
                {t(locale, "ssh.hostLabel")}
              </label>
              <input
                ref={hostInputRef}
                id={hostId}
                type="text"
                className="fluent-input"
                style={{ paddingLeft: 8 }}
                placeholder="prod-vps, 192.168.31.190, or paste ssh -i ..."
                value={host}
                onChange={(e) => handleHostChange(e.target.value)}
                required
              />
            </div>

            <div className="col-span-4 flex flex-col gap-1">
              <label htmlFor={userId} className="text-[11px] font-medium" style={{ color: "var(--text-secondary)" }}>
                {t(locale, "ssh.userLabel")}
              </label>
              <input
                id={userId}
                type="text"
                className="fluent-input"
                style={{ paddingLeft: 8 }}
                placeholder="root / ubuntu"
                value={user}
                onChange={(e) => setUser(e.target.value)}
              />
            </div>

            <div className="col-span-2 flex flex-col gap-1">
              <label htmlFor={portId} className="text-[11px] font-medium" style={{ color: "var(--text-secondary)" }}>
                {t(locale, "ssh.portLabel")}
              </label>
              <input
                id={portId}
                type="text"
                inputMode="numeric"
                className="fluent-input"
                style={{ paddingLeft: 8, fontFamily: "var(--font-mono)" }}
                placeholder="22"
                value={portText}
                onChange={(e) => setPortText(e.target.value.replace(/[^0-9]/g, ""))}
              />
            </div>
          </div>

          <div className="flex flex-col gap-1">
            <label htmlFor={identityId} className="text-[11px] font-medium" style={{ color: "var(--text-secondary)" }}>
              {t(locale, "ssh.identityLabel")}
            </label>
            <div className="flex items-center gap-1.5">
              <input
                id={identityId}
                type="text"
                className="fluent-input flex-1"
                style={{ paddingLeft: 8, fontFamily: "var(--font-mono)" }}
                placeholder={t(locale, "ssh.identityPlaceholder")}
                value={identityFile}
                onChange={(e) => setIdentityFile(e.target.value)}
              />
              <button
                type="button"
                className="fluent-btn shrink-0"
                onClick={() => void handleBrowseKey()}
              >
                <FolderOpen size={12} />
                {t(locale, "bulk.browse")}
              </button>
            </div>
            <div className="text-[10.5px]" style={{ color: "var(--text-muted)" }}>
              {t(locale, "ssh.pasteHint")}
            </div>
          </div>

          <div className="flex flex-col gap-1.5">
            <label htmlFor={pathId} className="text-[11px] font-medium" style={{ color: "var(--text-secondary)" }}>
              {t(locale, "ssh.remotePathLabel")}
            </label>
            <input
              id={pathId}
              type="text"
              className="fluent-input"
              style={{ paddingLeft: 8, fontFamily: "var(--font-mono)" }}
              placeholder="/"
              value={remotePath}
              onChange={(e) => setRemotePath(e.target.value)}
            />
            <div className="flex flex-wrap items-center gap-1.5">
              {PATH_PRESETS.map((preset) => (
                <button
                  key={preset}
                  type="button"
                  className={
                    remotePath.trim() === preset
                      ? "fluent-btn fluent-btn-accent-soft"
                      : "fluent-btn"
                  }
                  style={{ height: 22, padding: "0 8px", fontSize: 11, fontFamily: "var(--font-mono)" }}
                  onClick={() => setRemotePath(preset)}
                >
                  {preset}
                </button>
              ))}
            </div>
          </div>

          <div className="flex flex-col gap-2 pt-1">
            <label htmlFor={xdevId} className="flex items-center gap-2 text-[11.5px] cursor-pointer">
              <input
                id={xdevId}
                type="checkbox"
                checked={oneFileSystem}
                onChange={(e) => setOneFileSystem(e.target.checked)}
                style={{ accentColor: "var(--accent)", margin: 0 }}
              />
              <span>{t(locale, "ssh.oneFileSystem")}</span>
            </label>

            <label htmlFor={readOnlyId} className="flex items-center gap-2 text-[11.5px] cursor-pointer">
              <input
                id={readOnlyId}
                type="checkbox"
                checked={readOnly}
                onChange={(e) => setReadOnly(e.target.checked)}
                style={{ accentColor: "var(--accent)", margin: 0 }}
              />
              <Lock size={12} style={{ color: "var(--status-ok-text)", flexShrink: 0 }} />
              <span>{t(locale, "ssh.readOnlyDefault")}</span>
            </label>
          </div>

          <div
            className="flex items-center justify-end gap-2 pt-3"
            style={{ borderTop: "1px solid var(--border-subtle)" }}
          >
            <button type="button" className="fluent-btn" onClick={onClose} disabled={submitting}>
              {t(locale, "delete.cancel")}
            </button>
            <button
              type="submit"
              className="fluent-btn fluent-btn-primary"
              disabled={!host.trim() || submitting}
            >
              {submitting ? <Loader2 size={12} className="animate-spin" /> : <Server size={12} />}
              {t(locale, "ssh.connectButton")}
            </button>
          </div>
        </form>
      </div>
    </div>
  );
}
