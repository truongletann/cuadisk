import { ArrowLeft, ArrowRight, ArrowUp, Folder, LayoutGrid, Lock, LockOpen, Terminal } from "lucide-react";
import { formatBytes, formatCount } from "../lib/format";
import { t } from "../lib/i18n";
import { isTauriRuntime, openSshTerminal, setSshReadOnly } from "../lib/ipc";
import { useAppStore, type ScanTabState } from "../store/appStore";

export interface ScopeBarProps {
  tab: ScanTabState;
}

export function ScopeBar({ tab }: ScopeBarProps) {
  const locale = useAppStore((s) => s.locale);
  const unit = useAppStore((s) => s.unit);
  const treemapDockOpen = useAppStore((s) => s.treemapDockOpen);
  const toggleTreemapDock = useAppStore((s) => s.toggleTreemapDock);
  const navigateBack = useAppStore((s) => s.navigateBack);
  const navigateForward = useAppStore((s) => s.navigateForward);

  const rootId = tab.summary?.rootId ?? 0;
  const isSshTab = tab.mode === "ssh" || tab.isSsh;
  const canBack = tab.scopeHistoryIdx > 0;
  const canForward = tab.scopeHistoryIdx < tab.scopeHistory.length - 1;
  const canUp = tab.activeScopeId !== rootId;

  const currentPath =
    tab.scopePaths[tab.activeScopeId] ?? tab.rootPath ?? tab.label;

  const handleToggleSshReadOnly = async () => {
    const next = !tab.sshReadOnly;
    useAppStore.getState().setTabSshReadOnly(tab.id, next);
    if (!isTauriRuntime() || typeof setSshReadOnly !== "function") return;
    try {
      const confirmed = await setSshReadOnly(tab.scanId, next);
      useAppStore.getState().setTabSshReadOnly(tab.id, confirmed);
    } catch (err) {
      useAppStore.getState().setTabSshReadOnly(tab.id, !next);
      useAppStore.getState().setToastError(String(err));
    }
  };

  const handleOpenSshTerm = () => {
    if (!isTauriRuntime() || typeof openSshTerminal !== "function") return;
    openSshTerminal(tab.scanId, currentPath).catch((err) => {
      useAppStore.getState().setToastError(String(err));
    });
  };

  const handleUp = () => {
    if (!canUp) return;
    const parentId = tab.scopeParents[tab.activeScopeId] ?? rootId;
    useAppStore.getState().setScope(tab.id, parentId);
  };

  return (
    <div className="fluent-scopebar" role="navigation" aria-label="Scope navigation">
      <div className="flex items-center gap-1 flex-shrink-0">
        <button
          type="button"
          className="fluent-btn fluent-btn-icon"
          style={{ width: 24, height: 22 }}
          disabled={!canBack}
          title={t(locale, "scope.back")}
          aria-label={t(locale, "scope.back")}
          onClick={() => navigateBack(tab.id)}
        >
          <ArrowLeft size={12} />
        </button>
        <button
          type="button"
          className="fluent-btn fluent-btn-icon"
          style={{ width: 24, height: 22 }}
          disabled={!canForward}
          title={t(locale, "scope.forward")}
          aria-label={t(locale, "scope.forward")}
          onClick={() => navigateForward(tab.id)}
        >
          <ArrowRight size={12} />
        </button>
        <button
          type="button"
          className="fluent-btn fluent-btn-icon"
          style={{ width: 24, height: 22 }}
          disabled={!canUp}
          title={`${t(locale, "scope.up")} (Alt+Up)`}
          aria-label={t(locale, "scope.up")}
          onClick={handleUp}
        >
          <ArrowUp size={12} />
        </button>
      </div>

      <div className="fluent-scope-path" title={currentPath}>
        <Folder size={12} style={{ color: "var(--accent-text)", flexShrink: 0 }} />
        <span className="truncate">{currentPath}</span>
      </div>

      {tab.summary && (
        <div className="fluent-scope-stats">
          <span>
            <span style={{ color: "var(--text-muted)" }}>{t(locale, "col.size")}:</span>{" "}
            <strong className="num">{formatBytes(tab.summary.totalLogicalBytes, unit)}</strong>
          </span>
          <span className="fluent-status-sep" />
          <span>
            <span style={{ color: "var(--text-muted)" }}>{t(locale, "col.allocated")}:</span>{" "}
            <strong className="num">{formatBytes(tab.summary.totalAllocatedBytes, unit)}</strong>
          </span>
          <span className="fluent-status-sep" />
          <span>
            <span style={{ color: "var(--text-muted)" }}>{t(locale, "col.files")}:</span>{" "}
            <strong className="num">{formatCount(tab.summary.totalFiles)}</strong>
          </span>
          <span className="fluent-status-sep" />
          <span>
            <span style={{ color: "var(--text-muted)" }}>{t(locale, "col.folders")}:</span>{" "}
            <strong className="num">{formatCount(tab.summary.totalFolders)}</strong>
          </span>
        </div>
      )}

      {isSshTab && (
        <div className="flex items-center gap-1.5 flex-shrink-0">
          <button
            type="button"
            className={tab.sshReadOnly ? "fluent-btn fluent-btn-ok" : "fluent-btn fluent-btn-warn"}
            style={{ height: 22, padding: "0 8px", fontSize: 11 }}
            title={t(locale, "ssh.unlockTooltip")}
            onClick={() => void handleToggleSshReadOnly()}
          >
            {tab.sshReadOnly ? <Lock size={11} /> : <LockOpen size={11} />}
            {t(locale, tab.sshReadOnly ? "ssh.readOnlyLocked" : "ssh.deleteUnlocked")}
          </button>
          <button
            type="button"
            className="fluent-btn"
            style={{ height: 22, padding: "0 8px", fontSize: 11 }}
            title={t(locale, "ssh.openTerminal")}
            onClick={handleOpenSshTerm}
          >
            <Terminal size={11} />
            {t(locale, "ssh.openTerminal")}
          </button>
        </div>
      )}

      <button
        type="button"
        className={treemapDockOpen ? "fluent-btn fluent-btn-accent-soft" : "fluent-btn"}
        style={{ height: 22, padding: "0 8px", fontSize: 11, flexShrink: 0 }}
        aria-pressed={treemapDockOpen}
        title={t(locale, treemapDockOpen ? "scope.treemapDockHide" : "scope.treemapDockShow")}
        onClick={toggleTreemapDock}
      >
        <LayoutGrid size={12} />
        {t(locale, "scope.treemapDock")}
      </button>
    </div>
  );
}
