import { useEffect, useId, useMemo, useRef, useState } from "react";
import {
  Bookmark,
  ChevronDown,
  ChevronRight,
  FolderOpen,
  KeyRound,
  Loader2,
  Lock,
  Server,
  Terminal,
  Trash2,
  X,
} from "lucide-react";
import { t } from "../lib/i18n";
import { isTauriRuntime, listSshHosts, pickOpenFile } from "../lib/ipc";
import { useAppStore } from "../store/appStore";
import type { SshConfigHost, SshTargetConfig } from "../types/api";

export interface SshConnectModalProps {
  open: boolean;
  onClose: () => void;
  onConnect: (config: SshTargetConfig) => Promise<void> | void;
}

export interface SavedSshServer {
  id: string;
  label: string;
  host: string;
  user?: string;
  port?: number;
  identityFile?: string;
  remotePath: string;
  oneFileSystem: boolean;
  readOnly: boolean;
}

const SAVED_SSH_STORAGE_KEY = "cuadisk.savedSshServers.v1";
const PATH_PRESETS = ["/", "/var", "/var/www", "/home", "/tmp"] as const;

function loadSavedServers(): SavedSshServer[] {
  try {
    const raw = window.localStorage.getItem(SAVED_SSH_STORAGE_KEY);
    if (!raw) return [];
    const parsed = JSON.parse(raw);
    if (!Array.isArray(parsed)) return [];
    return parsed.filter(
      (item): item is SavedSshServer =>
        Boolean(item) &&
        typeof item.id === "string" &&
        typeof item.host === "string" &&
        item.host.trim().length > 0,
    );
  } catch {
    return [];
  }
}

function persistSavedServers(list: SavedSshServer[]): void {
  try {
    window.localStorage.setItem(SAVED_SSH_STORAGE_KEY, JSON.stringify(list));
  } catch {
    // Ignore storage quota errors
  }
}

export function formatSshCommandFromFields(fields: {
  host: string;
  user?: string;
  port?: string | number | null;
  identityFile?: string;
}): string {
  const host = fields.host.trim();
  if (!host) return "";
  const parts: string[] = ["ssh"];
  if (fields.identityFile?.trim()) {
    const key = fields.identityFile.trim();
    parts.push("-i", /\s/.test(key) ? `"${key}"` : key);
  }
  const portStr = fields.port ? String(fields.port).trim() : "";
  if (portStr && portStr !== "22") {
    parts.push("-p", portStr);
  }
  const dest = fields.user?.trim() ? `${fields.user.trim()}@${host}` : host;
  parts.push(dest);
  return parts.join(" ");
}

export function parseSshCommandInput(raw: string): {
  host?: string;
  user?: string;
  port?: string;
  identityFile?: string;
} | null {
  const trimmed = raw.trim();
  if (!trimmed) return null;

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
  const platform = useAppStore((s) => s.platform);
  const isPosixHost = platform.pathSeparator === "/";
  const titleId = useId();
  const quickId = useId();
  const hostId = useId();
  const userId = useId();
  const portId = useId();
  const identityId = useId();
  const pathId = useId();
  const xdevId = useId();
  const readOnlyId = useId();
  const saveId = useId();

  const quickInputRef = useRef<HTMLInputElement | null>(null);

  const [savedServers, setSavedServers] = useState<SavedSshServer[]>([]);
  const [configHosts, setConfigHosts] = useState<SshConfigHost[]>([]);
  const [loadingHosts, setLoadingHosts] = useState(false);

  const [quickInput, setQuickInput] = useState("");
  const [manualOpen, setManualOpen] = useState(false);
  const [host, setHost] = useState("");
  const [user, setUser] = useState("");
  const [portText, setPortText] = useState("");
  const [identityFile, setIdentityFile] = useState("");
  const [remotePath, setRemotePath] = useState("/");
  const [oneFileSystem, setOneFileSystem] = useState(true);
  const [readOnly, setReadOnly] = useState(true);
  const [saveForNext, setSaveForNext] = useState(true);
  const [saveLabel, setSaveLabel] = useState("");
  const [submitting, setSubmitting] = useState(false);

  useEffect(() => {
    if (!open) return;
    setSavedServers(loadSavedServers());
    quickInputRef.current?.focus();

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
          if (!cancelled) setConfigHosts(hosts);
        })
        .catch(() => {
          if (!cancelled) setConfigHosts([]);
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

  const parsedSummary = useMemo(() => {
    const cleanHost = host.trim();
    if (!cleanHost) return null;
    const dest = user.trim() ? `${user.trim()}@${cleanHost}` : cleanHost;
    const portSuffix = portText.trim() && portText.trim() !== "22" ? `:${portText.trim()}` : "";
    const keyName = identityFile.trim()
      ? identityFile.trim().split(/[\\/]/).pop() ?? identityFile.trim()
      : null;
    return { dest: `${dest}${portSuffix}`, keyName };
  }, [host, identityFile, portText, user]);

  if (!open) return null;

  const syncQuickFromFields = (next: {
    host: string;
    user: string;
    portText: string;
    identityFile: string;
  }) => {
    setQuickInput(
      formatSshCommandFromFields({
        host: next.host,
        user: next.user,
        port: next.portText,
        identityFile: next.identityFile,
      }),
    );
  };

  const handleQuickInputChange = (val: string) => {
    setQuickInput(val);
    const parsed = parseSshCommandInput(val);
    if (parsed) {
      setHost(parsed.host ?? "");
      setUser(parsed.user ?? "");
      setPortText(parsed.port ?? "");
      setIdentityFile(parsed.identityFile ?? "");
    } else if (!val.trim()) {
      setHost("");
      setUser("");
      setPortText("");
      setIdentityFile("");
    }
  };

  const applySavedServer = (item: SavedSshServer) => {
    const nextPort = item.port ? String(item.port) : "";
    setHost(item.host);
    setUser(item.user ?? "");
    setPortText(nextPort);
    setIdentityFile(item.identityFile ?? "");
    setRemotePath(item.remotePath || "/");
    setOneFileSystem(item.oneFileSystem);
    setReadOnly(item.readOnly);
    setSaveLabel(item.label);
    syncQuickFromFields({
      host: item.host,
      user: item.user ?? "",
      portText: nextPort,
      identityFile: item.identityFile ?? "",
    });
  };

  const removeSavedServer = (id: string) => {
    const next = savedServers.filter((s) => s.id !== id);
    setSavedServers(next);
    persistSavedServers(next);
  };

  const applyConfigHost = (item: SshConfigHost) => {
    const nextPort = item.port ? String(item.port) : "";
    setHost(item.alias);
    setUser(item.user ?? "");
    setPortText(nextPort);
    setIdentityFile(item.identityFile ?? "");
    setSaveLabel(item.alias);
    setQuickInput(item.alias);
  };

  const handleBrowseKey = async () => {
    if (!isTauriRuntime() || typeof pickOpenFile !== "function") return;
    try {
      const picked = await pickOpenFile("SSH Private Key", "*");
      if (picked) {
        setIdentityFile(picked);
        syncQuickFromFields({ host, user, portText, identityFile: picked });
      }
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
    const cleanUser = user.trim() || null;
    const cleanKey = identityFile.trim() || null;
    const cleanPath = remotePath.trim() || "/";

    if (saveForNext) {
      const idKey = `${cleanUser ?? ""}@${cleanHost}:${validPort ?? 22}:${cleanPath}`.toLowerCase();
      const defaultLabel = cleanUser ? `${cleanUser}@${cleanHost}` : cleanHost;
      const entry: SavedSshServer = {
        id: idKey,
        label: saveLabel.trim() || defaultLabel,
        host: cleanHost,
        user: cleanUser ?? undefined,
        port: validPort ?? undefined,
        identityFile: cleanKey ?? undefined,
        remotePath: cleanPath,
        oneFileSystem,
        readOnly,
      };
      const updated = [entry, ...savedServers.filter((s) => s.id !== idKey)].slice(0, 20);
      setSavedServers(updated);
      persistSavedServers(updated);
    }

    setSubmitting(true);
    try {
      await onConnect({
        host: cleanHost,
        user: cleanUser,
        port: validPort,
        identityFile: cleanKey,
        remotePath: cleanPath,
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
        style={{ width: 540, maxWidth: "calc(100vw - 32px)" }}
      >
        <div
          className="flex items-start justify-between gap-2 px-4 py-3"
          style={{ borderBottom: "1px solid var(--border-subtle)" }}
        >
          <div className="flex flex-col gap-0.5 min-w-0">
            <div className="flex items-center gap-2">
              <Server size={15} style={{ color: "var(--accent-text)", flexShrink: 0 }} />
              <h2 id={titleId} className="m-0 text-[13.5px] font-semibold">
                {t(locale, "ssh.modalTitle")}
              </h2>
            </div>
            <p className="m-0 text-[11px]" style={{ color: "var(--text-muted)" }}>
              {platform.os !== "windows"
                ? t(locale, "ssh.modalSubtitlePosix")
                : t(locale, "ssh.modalSubtitle")}
            </p>
          </div>
          <button
            type="button"
            className="fluent-tab-close shrink-0"
            aria-label={t(locale, "settings.close")}
            onClick={onClose}
          >
            <X size={14} />
          </button>
        </div>

        <form onSubmit={(e) => void handleSubmit(e)} className="flex flex-col gap-3 p-4">
          {savedServers.length > 0 && (
            <section className="flex flex-col gap-1.5">
              <div className="flex items-center gap-1.5 text-[11px] font-semibold" style={{ color: "var(--text-muted)" }}>
                <Bookmark size={11} style={{ color: "var(--accent-text)" }} />
                <span>{t(locale, "ssh.savedServers")}</span>
              </div>
              <div
                className="flex flex-col gap-1 overflow-y-auto rounded p-1.5"
                style={{
                  maxHeight: 120,
                  background: "var(--bg-input)",
                  border: "1px solid var(--border-subtle)",
                }}
              >
                {savedServers.map((item) => {
                  const selected =
                    host.trim().toLowerCase() === item.host.toLowerCase() &&
                    (user.trim() || "") === (item.user ?? "");
                  return (
                    <div
                      key={item.id}
                      className="flex items-center gap-1 rounded px-2 py-1"
                      style={{
                        border: "1px solid transparent",
                        borderColor: selected ? "var(--border-focus)" : "transparent",
                        background: selected ? "var(--bg-row-selected)" : "transparent",
                      }}
                    >
                      <button
                        type="button"
                        className="flex flex-1 items-center justify-between gap-2 min-w-0 border-0 bg-transparent p-0 text-left text-[11.5px] cursor-pointer text-inherit"
                        onClick={() => applySavedServer(item)}
                      >
                        <span className="flex items-center gap-2 min-w-0">
                          <Server size={12} style={{ color: "var(--accent-text)", flexShrink: 0 }} />
                          <span className="font-semibold truncate">{item.label}</span>
                          <span
                            className="truncate text-[10.5px]"
                            style={{ color: "var(--text-muted)", fontFamily: "var(--font-mono)" }}
                          >
                            {item.remotePath}
                          </span>
                        </span>
                        {item.identityFile && (
                          <span className="fluent-badge shrink-0" title={item.identityFile}>
                            <KeyRound size={10} />
                            Key
                          </span>
                        )}
                      </button>
                      <button
                        type="button"
                        className="fluent-tab-close shrink-0"
                        aria-label={t(locale, "ssh.removeSaved")}
                        title={t(locale, "ssh.removeSaved")}
                        onClick={() => removeSavedServer(item.id)}
                      >
                        <Trash2 size={11} />
                      </button>
                    </div>
                  );
                })}
              </div>
            </section>
          )}

          {configHosts.length > 0 && (
            <section className="flex flex-col gap-1.5">
              <div className="flex items-center justify-between text-[11px] font-semibold" style={{ color: "var(--text-muted)" }}>
                <span>{t(locale, "ssh.configHosts")}</span>
                {loadingHosts && <Loader2 size={11} className="animate-spin" />}
              </div>
              <div
                className="flex flex-col gap-1 overflow-y-auto rounded p-1.5"
                style={{
                  maxHeight: 96,
                  background: "var(--bg-input)",
                  border: "1px solid var(--border-subtle)",
                }}
              >
                {configHosts.map((item) => {
                  const selected = host.trim().toLowerCase() === item.alias.toLowerCase();
                  return (
                    <button
                      key={item.alias}
                      type="button"
                      className="flex items-center justify-between gap-2 rounded px-2 py-1 text-left text-[11.5px] cursor-pointer"
                      style={{
                        border: "1px solid transparent",
                        borderColor: selected ? "var(--border-focus)" : "transparent",
                        background: selected ? "var(--bg-row-selected)" : "transparent",
                        color: "var(--text-primary)",
                      }}
                      onClick={() => applyConfigHost(item)}
                    >
                      <span className="flex items-center gap-2 min-w-0">
                        <Terminal size={12} style={{ color: "var(--accent-text)", flexShrink: 0 }} />
                        <span className="font-semibold truncate">{item.alias}</span>
                        {item.hostName && (
                          <span
                            className="truncate text-[10.5px]"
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
            </section>
          )}

          {/* Single-box Quick SSH Command input (primary) */}
          <div className="flex flex-col gap-1.5">
            <div className="flex items-center justify-between gap-2">
              <label htmlFor={quickId} className="text-[11px] font-semibold" style={{ color: "var(--text-secondary)" }}>
                {t(locale, "ssh.quickCommandLabel")}
              </label>
              <button
                type="button"
                className="inline-flex items-center gap-1 border-0 bg-transparent p-0 text-[11px] font-medium cursor-pointer"
                style={{ color: "var(--accent-text)" }}
                aria-expanded={manualOpen}
                onClick={() => setManualOpen((o) => !o)}
              >
                {manualOpen ? <ChevronDown size={12} /> : <ChevronRight size={12} />}
                {t(locale, "ssh.manualFields")}
              </button>
            </div>
            <input
              ref={quickInputRef}
              id={quickId}
              type="text"
              className="fluent-input"
              style={{ paddingLeft: 9, fontFamily: "var(--font-mono)" }}
              placeholder={
                isPosixHost
                  ? t(locale, "ssh.quickCommandPlaceholderPosix")
                  : t(locale, "ssh.quickCommandPlaceholder")
              }
              value={quickInput}
              onChange={(e) => handleQuickInputChange(e.target.value)}
            />
            {parsedSummary && !manualOpen && (
              <div className="flex flex-wrap items-center gap-2 text-[11px]" style={{ color: "var(--text-muted)" }}>
                <span className="fluent-badge fluent-badge-accent" style={{ fontFamily: "var(--font-mono)" }}>
                  {parsedSummary.dest}
                </span>
                {parsedSummary.keyName && (
                  <span className="fluent-badge" style={{ fontFamily: "var(--font-mono)" }}>
                    <KeyRound size={10} />
                    {parsedSummary.keyName}
                  </span>
                )}
              </div>
            )}
          </div>

          {/* Collapsible Manual Fields (Host / User / Port / Identity File) */}
          {manualOpen && (
            <div
              className="flex flex-col gap-2.5 rounded p-3"
              style={{
                background: "var(--bg-surface-alt)",
                border: "1px solid var(--border-subtle)",
              }}
            >
              <div className="grid grid-cols-12 gap-2">
                <div className="col-span-6 flex flex-col gap-1">
                  <label htmlFor={hostId} className="text-[11px] font-medium" style={{ color: "var(--text-secondary)" }}>
                    {t(locale, "ssh.hostLabel")}
                  </label>
                  <input
                    id={hostId}
                    type="text"
                    className="fluent-input"
                    style={{ paddingLeft: 8 }}
                    placeholder="192.168.1.10 or prod-web"
                    value={host}
                    onChange={(e) => {
                      const nextHost = e.target.value;
                      setHost(nextHost);
                      syncQuickFromFields({ host: nextHost, user, portText, identityFile });
                    }}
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
                    placeholder="ubuntu / root"
                    value={user}
                    onChange={(e) => {
                      const nextUser = e.target.value;
                      setUser(nextUser);
                      syncQuickFromFields({ host, user: nextUser, portText, identityFile });
                    }}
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
                    onChange={(e) => {
                      const nextPort = e.target.value.replace(/[^0-9]/g, "");
                      setPortText(nextPort);
                      syncQuickFromFields({ host, user, portText: nextPort, identityFile });
                    }}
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
                    placeholder={
                      isPosixHost
                        ? t(locale, "ssh.identityPlaceholderPosix")
                        : t(locale, "ssh.identityPlaceholder")
                    }
                    value={identityFile}
                    onChange={(e) => {
                      const nextKey = e.target.value;
                      setIdentityFile(nextKey);
                      syncQuickFromFields({ host, user, portText, identityFile: nextKey });
                    }}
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
              </div>
            </div>
          )}

          <div className="flex flex-col gap-1.5">
            <label htmlFor={pathId} className="text-[11px] font-medium" style={{ color: "var(--text-secondary)" }}>
              {t(locale, "ssh.remotePathLabel")}
            </label>
            <div className="flex items-center gap-2">
              <input
                id={pathId}
                type="text"
                className="fluent-input flex-1"
                style={{ paddingLeft: 8, fontFamily: "var(--font-mono)" }}
                placeholder="/"
                value={remotePath}
                onChange={(e) => setRemotePath(e.target.value)}
              />
              <div className="flex items-center gap-1 shrink-0">
                {PATH_PRESETS.map((preset) => (
                  <button
                    key={preset}
                    type="button"
                    className={
                      remotePath.trim() === preset
                        ? "fluent-btn fluent-btn-accent-soft"
                        : "fluent-btn"
                    }
                    style={{ height: 26, padding: "0 7px", fontSize: 11, fontFamily: "var(--font-mono)" }}
                    onClick={() => setRemotePath(preset)}
                  >
                    {preset}
                  </button>
                ))}
              </div>
            </div>
          </div>

          <div className="flex flex-col gap-1.5 pt-0.5">
            <div className="flex items-center gap-2">
              <label htmlFor={saveId} className="flex items-center gap-2 text-[11.5px] cursor-pointer shrink-0">
                <input
                  id={saveId}
                  type="checkbox"
                  checked={saveForNext}
                  onChange={(e) => setSaveForNext(e.target.checked)}
                  style={{ accentColor: "var(--accent)", margin: 0 }}
                />
                <span>{t(locale, "ssh.saveProfile")}</span>
              </label>
              {saveForNext && (
                <input
                  type="text"
                  className="fluent-input flex-1"
                  style={{ height: 24, paddingLeft: 8, fontSize: 11 }}
                  placeholder={t(locale, "ssh.profileNamePlaceholder")}
                  value={saveLabel}
                  onChange={(e) => setSaveLabel(e.target.value)}
                />
              )}
            </div>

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
