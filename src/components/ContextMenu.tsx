import { useCallback, useEffect, useId, useLayoutEffect, useRef, useState } from "react";
import type { MouseEvent as ReactMouseEvent } from "react";
import {
  AlertTriangle,
  Archive,
  Copy,
  FolderInput,
  FolderOpen,
  Info,
  Layers,
  RefreshCw,
  Terminal,
  Trash2,
} from "lucide-react";
import { formatBytes, formatCount } from "../lib/format";
import { t } from "../lib/i18n";
import {
  deleteNodes,
  openExplorer,
  openSshTerminal,
  openTerminal,
  rescanBranch,
  showProperties,
} from "../lib/ipc";
import { useAppStore } from "../store/appStore";
import type { BulkOpMode, BulkOpResult, DeleteMode, NodeRowDto } from "../types/api";
import { activeRowBytes, getParentDir } from "./gridHelpers";

export interface ContextMenuState {
  x: number;
  y: number;
  primary: NodeRowDto;
  targets: NodeRowDto[];
}

export interface ContextMenuProps {
  menu: ContextMenuState | null;
  rootId: number;
  onClose: () => void;
  onOpenExplorer: (target: NodeRowDto) => void;
  onOpenTerminal: (target: NodeRowDto) => void;
  onCopyPath: (targets: NodeRowDto[]) => void;
  onShowProperties: (target: NodeRowDto) => void;
  onRescanFolder: (target: NodeRowDto) => void;
  onMove?: (targets: NodeRowDto[]) => void;
  onCopy?: (targets: NodeRowDto[]) => void;
  onZip?: (targets: NodeRowDto[]) => void;
  onRecycleBin: (targets: NodeRowDto[]) => void;
  onDeletePermanent: (targets: NodeRowDto[]) => void;
}

export function ContextMenu({
  menu,
  rootId,
  onClose,
  onOpenExplorer,
  onOpenTerminal,
  onCopyPath,
  onShowProperties,
  onRescanFolder,
  onMove,
  onCopy,
  onZip,
  onRecycleBin,
  onDeletePermanent,
}: ContextMenuProps) {
  const locale = useAppStore((s) => s.locale);
  const platform = useAppStore((s) => s.platform);
  const activeTab = useAppStore((s) => s.tabs.find((tb) => tb.id === s.activeTabId));
  const isSshTab = Boolean(activeTab && (activeTab.mode === "ssh" || activeTab.isSsh));
  const isSshLocked = isSshTab && Boolean(activeTab?.sshReadOnly ?? true);
  const isSnapshotTab = Boolean(activeTab?.isSnapshot);
  const menuRef = useRef<HTMLDivElement | null>(null);
  const [pos, setPos] = useState<{ left: number; top: number }>({ left: 0, top: 0 });

  useLayoutEffect(() => {
    if (!menu) return;
    const el = menuRef.current;
    const width = el?.offsetWidth || 230;
    const height = el?.offsetHeight || 220;
    const maxX = Math.max(4, window.innerWidth - width - 6);
    const maxY = Math.max(4, window.innerHeight - height - 6);
    setPos({
      left: Math.min(Math.max(4, menu.x), maxX),
      top: Math.min(Math.max(4, menu.y), maxY),
    });
  }, [menu]);

  useEffect(() => {
    if (!menu) return;
    const onPointerDown = (e: MouseEvent) => {
      if (menuRef.current && !menuRef.current.contains(e.target as Node)) {
        onClose();
      }
    };
    const onKeyDown = (e: KeyboardEvent) => {
      if (e.key === "Escape") {
        onClose();
      }
    };
    const onScroll = () => onClose();

    window.addEventListener("mousedown", onPointerDown);
    window.addEventListener("keydown", onKeyDown);
    window.addEventListener("scroll", onScroll, true);
    window.addEventListener("resize", onScroll);
    return () => {
      window.removeEventListener("mousedown", onPointerDown);
      window.removeEventListener("keydown", onKeyDown);
      window.removeEventListener("scroll", onScroll, true);
      window.removeEventListener("resize", onScroll);
    };
  }, [menu, onClose]);

  if (!menu) {
    return null;
  }

  const deletable = menu.targets.filter((item) => item.nodeId !== rootId);
  const deleteDisabled = deletable.length === 0 || isSnapshotTab;
  const permanentDisabled = deleteDisabled || isSshLocked;
  const openManagerLabel =
    platform.fileManagerName === "Finder"
      ? t(locale, "ctx.revealFinder")
      : t(locale, "ctx.openExplorer");
  const propertiesLabel =
    platform.os === "macos" ? t(locale, "ctx.getInfo") : t(locale, "ctx.properties");
  const trashLabel =
    platform.trashName === "Trash"
      ? t(locale, "ctx.moveToTrash")
      : t(locale, "ctx.recycleBin");

  return (
    <div
      ref={menuRef}
      role="menu"
      className="fluent-context-menu"
      style={{ left: pos.left, top: pos.top }}
      onContextMenu={(e) => e.preventDefault()}
    >
      {!isSshTab && (
        <button
          type="button"
          role="menuitem"
          className="fluent-menu-item"
          onClick={() => {
            onOpenExplorer(menu.primary);
            onClose();
          }}
        >
          <FolderOpen size={13} />
          <span>{openManagerLabel}</span>
        </button>
      )}

      <button
        type="button"
        role="menuitem"
        className="fluent-menu-item"
        onClick={() => {
          onOpenTerminal(menu.primary);
          onClose();
        }}
      >
        <Terminal size={13} />
        <span>{isSshTab ? t(locale, "ssh.openTerminal") : t(locale, "ctx.openTerminal")}</span>
      </button>

      <button
        type="button"
        role="menuitem"
        className="fluent-menu-item"
        onClick={() => {
          onCopyPath(menu.targets);
          onClose();
        }}
      >
        <Copy size={13} />
        <span>{t(locale, "ctx.copyPath")}</span>
      </button>

      {!isSshTab && (
        <button
          type="button"
          role="menuitem"
          className="fluent-menu-item"
          onClick={() => {
            onShowProperties(menu.primary);
            onClose();
          }}
        >
          <Info size={13} />
          <span>{propertiesLabel}</span>
        </button>
      )}

      <div className="fluent-menu-sep" role="separator" />

      <button
        type="button"
        role="menuitem"
        className="fluent-menu-item"
        disabled={isSnapshotTab}
        onClick={() => {
          onRescanFolder(menu.primary);
          onClose();
        }}
      >
        <RefreshCw size={13} />
        <span>{t(locale, "ctx.rescanFolder")}</span>
      </button>

      {!isSshTab && (onMove || onCopy || onZip) && (
        <>
          <div className="fluent-menu-sep" role="separator" />
          {onMove && (
            <button
              type="button"
              role="menuitem"
              className="fluent-menu-item"
              disabled={deleteDisabled}
              onClick={() => {
                onMove(deletable);
                onClose();
              }}
            >
              <FolderInput size={13} />
              <span>{t(locale, "ctx.moveTo")}</span>
            </button>
          )}
          {onCopy && (
            <button
              type="button"
              role="menuitem"
              className="fluent-menu-item"
              disabled={deleteDisabled}
              onClick={() => {
                onCopy(deletable);
                onClose();
              }}
            >
              <Copy size={13} />
              <span>{t(locale, "ctx.copyTo")}</span>
            </button>
          )}
          {onZip && (
            <button
              type="button"
              role="menuitem"
              className="fluent-menu-item"
              disabled={deleteDisabled}
              onClick={() => {
                onZip(deletable);
                onClose();
              }}
            >
              <Archive size={13} />
              <span>{t(locale, "ctx.zipSelected")}</span>
            </button>
          )}
        </>
      )}

      <div className="fluent-menu-sep" role="separator" />

      <button
        type="button"
        role="menuitem"
        className="fluent-menu-item"
        disabled={deleteDisabled}
        onClick={() => {
          const store = useAppStore.getState();
          const active = store.tabs.find((tb) => tb.id === store.activeTabId);
          if (active && deletable.length > 0) {
            store.stageItems(
              deletable.map((item) => ({
                scanId: active.scanId,
                nodeId: item.nodeId,
                name: item.name,
                path: item.path,
                bytes: store.sizeMode === "allocated" ? item.allocatedSize : item.logicalSize,
                isDir: item.isDir,
                flags: item.flags,
                extension: item.extension,
                isSsh: active.mode === "ssh" || active.isSsh,
              })),
            );
          }
          onClose();
        }}
      >
        <Layers size={13} style={{ color: "var(--accent-text)" }} />
        <span>{t(locale, "collector.add")}</span>
      </button>

      <div className="fluent-menu-sep" role="separator" />

      {!isSshTab && (
        <button
          type="button"
          role="menuitem"
          className="fluent-menu-item"
          disabled={deleteDisabled}
          onClick={() => {
            onRecycleBin(deletable);
            onClose();
          }}
        >
          <Trash2 size={13} />
          <span>{trashLabel}</span>
          <span className="fluent-menu-shortcut">Del</span>
        </button>
      )}

      <button
        type="button"
        role="menuitem"
        className="fluent-menu-item fluent-menu-item-danger"
        disabled={permanentDisabled}
        title={isSshLocked ? t(locale, "ssh.unlockToDeleteHint") : undefined}
        onClick={() => {
          onDeletePermanent(deletable);
          onClose();
        }}
      >
        <Trash2 size={13} />
        <span>{t(locale, "ctx.deletePermanent")}</span>
        <span className="fluent-menu-shortcut">Shift+Del</span>
      </button>
    </div>
  );
}

export interface DeletePreviewTarget {
  nodeId?: number | null;
  path: string;
  logicalSize: number;
  allocatedSize: number;
}

export interface ConfirmDeleteModalProps {
  targets: DeletePreviewTarget[] | null;
  busy?: boolean;
  onCancel: () => void;
  onConfirm: () => void;
}

const MAX_PREVIEW_PATHS = 8;

export function ConfirmDeleteModal({
  targets,
  busy = false,
  onCancel,
  onConfirm,
}: ConfirmDeleteModalProps) {
  const locale = useAppStore((s) => s.locale);
  const platform = useAppStore((s) => s.platform);
  const sizeMode = useAppStore((s) => s.sizeMode);
  const unit = useAppStore((s) => s.unit);
  const titleId = useId();
  const cancelRef = useRef<HTMLButtonElement | null>(null);

  useEffect(() => {
    if (!targets || targets.length === 0) return;
    cancelRef.current?.focus();
    const onKeyDown = (e: KeyboardEvent) => {
      if (e.key === "Escape" && !busy) {
        onCancel();
      }
    };
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, [targets, busy, onCancel]);

  if (!targets || targets.length === 0) {
    return null;
  }

  const totalBytes = targets.reduce((sum, item) => sum + activeRowBytes(item, sizeMode), 0);
  const preview = targets.slice(0, MAX_PREVIEW_PATHS);
  const remaining = Math.max(0, targets.length - preview.length);

  return (
    <div
      className="fluent-modal-backdrop"
      onMouseDown={(e) => {
        if (e.target === e.currentTarget && !busy) {
          onCancel();
        }
      }}
    >
      <div
        role="dialog"
        aria-modal="true"
        aria-labelledby={titleId}
        className="fluent-modal"
      >
        <div
          className="flex items-center gap-2 px-4 py-3"
          style={{ borderBottom: "1px solid var(--border-subtle)" }}
        >
          <AlertTriangle size={16} style={{ color: "var(--status-danger)", flexShrink: 0 }} />
          <h2 id={titleId} className="m-0 text-sm font-semibold">
            {t(locale, "delete.confirmTitle")}
          </h2>
        </div>

        <div className="flex flex-col gap-3 px-4 py-3">
          <p className="m-0 text-xs" style={{ color: "var(--text-secondary)" }}>
            {platform.trashName === "Trash"
              ? t(locale, "delete.confirmBodyMacos")
              : t(locale, "delete.confirmBody")}
          </p>

          <div className="grid grid-cols-2 gap-2">
            <div
              className="rounded px-2.5 py-1.5"
              style={{ background: "var(--bg-input)", border: "1px solid var(--border-subtle)" }}
            >
              <div style={{ fontSize: 10, color: "var(--text-muted)" }}>
                {t(locale, "delete.itemCount")}
              </div>
              <div className="num text-xs font-semibold" style={{ textAlign: "left" }}>
                {formatCount(targets.length)}
              </div>
            </div>
            <div
              className="rounded px-2.5 py-1.5"
              style={{ background: "var(--bg-input)", border: "1px solid var(--border-subtle)" }}
            >
              <div style={{ fontSize: 10, color: "var(--text-muted)" }}>
                {t(locale, "delete.totalSize")}
              </div>
              <div className="num text-xs font-semibold" style={{ textAlign: "left" }}>
                {formatBytes(totalBytes, unit)}
              </div>
            </div>
          </div>

          <div className="flex flex-col gap-1">
            <div style={{ fontSize: 10.5, color: "var(--text-muted)" }}>
              {t(locale, "delete.pathPreview")}
            </div>
            <div className="fluent-modal-paths">
              {preview.map((item) => (
                <div
                  key={item.nodeId != null ? `id-${item.nodeId}` : `path-${item.path}`}
                  className="truncate"
                  title={item.path}
                >
                  {item.path}
                </div>
              ))}
              {remaining > 0 && (
                <div className="mt-1" style={{ color: "var(--text-muted)" }}>
                  {t(locale, "delete.moreItems", { count: formatCount(remaining) })}
                </div>
              )}
            </div>
          </div>
        </div>

        <div
          className="flex items-center justify-end gap-2 px-4 py-2.5"
          style={{
            background: "var(--bg-surface-alt)",
            borderTop: "1px solid var(--border-subtle)",
          }}
        >
          <button
            ref={cancelRef}
            type="button"
            className="fluent-btn"
            disabled={busy}
            onClick={onCancel}
          >
            {t(locale, "delete.cancel")}
          </button>
          <button
            type="button"
            className="fluent-btn fluent-btn-danger"
            disabled={busy}
            onClick={onConfirm}
          >
            <Trash2 size={12} />
            {busy ? t(locale, "delete.deleting") : t(locale, "delete.confirmButton")}
          </button>
        </div>
      </div>
    </div>
  );
}

export interface UseNodeOperationsOptions {
  tabId: string;
  scanId: string;
  rootId: number;
  onAfterDelete?: (tombstonedNodeIds: number[]) => void;
}

export function useNodeOperations({
  tabId,
  scanId,
  rootId,
  onAfterDelete,
}: UseNodeOperationsOptions) {
  const [contextMenu, setContextMenu] = useState<ContextMenuState | null>(null);
  const [pendingDelete, setPendingDelete] = useState<NodeRowDto[] | null>(null);
  const [isDeleting, setIsDeleting] = useState(false);
  const [bulkMode, setBulkMode] = useState<BulkOpMode | null>(null);
  const [bulkTargets, setBulkTargets] = useState<NodeRowDto[]>([]);
  const rootPath = useAppStore(
    (s) => s.tabs.find((tab) => tab.id === tabId)?.rootPath ?? "",
  );

  const closeContextMenu = useCallback(() => setContextMenu(null), []);

  const openContextMenu = useCallback(
    (event: ReactMouseEvent, primary: NodeRowDto, targets: NodeRowDto[]) => {
      event.preventDefault();
      event.stopPropagation();
      setContextMenu({
        x: event.clientX,
        y: event.clientY,
        primary,
        targets: targets.length > 0 ? targets : [primary],
      });
    },
    [],
  );

  const runDelete = useCallback(
    async (targets: NodeRowDto[], mode: DeleteMode) => {
      const store = useAppStore.getState();
      const filtered = targets.filter((item) => item.nodeId !== rootId);
      if (filtered.length === 0) {
        store.setToastError(t(store.locale, "delete.skippedRoot"));
        return;
      }

      setIsDeleting(true);
      try {
        const result = await deleteNodes({
          scanId,
          nodeIds: filtered.map((item) => item.nodeId),
          mode,
        });

        const latest = useAppStore.getState();
        latest.setTabSummary(tabId, result.summary);
        latest.setSelection(tabId, [], 0);

        const activeTab = latest.tabs.find((tab) => tab.id === tabId);
        if (activeTab && result.tombstonedNodeIds.includes(activeTab.activeScopeId)) {
          latest.setScope(tabId, result.summary.rootId);
        }

        if (result.report.errors.length > 0) {
          const [firstPath, firstErr] = result.report.errors[0];
          latest.setToastError(
            t(latest.locale, "delete.partialError", {
              count: result.report.errors.length,
              first: `${firstPath}: ${firstErr}`,
            }),
          );
        }

        onAfterDelete?.(result.tombstonedNodeIds);
      } catch (err) {
        useAppStore.getState().setToastError(String(err));
      } finally {
        setIsDeleting(false);
        setPendingDelete(null);
        useAppStore.getState().setActiveOp(null);
      }
    },
    [onAfterDelete, rootId, scanId, tabId],
  );

  const requestPermanentDelete = useCallback(
    (targets: NodeRowDto[]) => {
      const store = useAppStore.getState();
      const tab = store.tabs.find((tb) => tb.id === tabId);
      if (tab?.isSnapshot) return;
      if (tab && (tab.mode === "ssh" || tab.isSsh) && (tab.sshReadOnly ?? true)) {
        store.setToastError(t(store.locale, "ssh.unlockToDeleteHint"));
        return;
      }
      const filtered = targets.filter((item) => item.nodeId !== rootId);
      if (filtered.length === 0) {
        store.setToastError(t(store.locale, "delete.skippedRoot"));
        return;
      }
      setPendingDelete(filtered);
    },
    [rootId, tabId],
  );

  const requestRecycleBin = useCallback(
    (targets: NodeRowDto[]) => {
      const store = useAppStore.getState();
      const tab = store.tabs.find((tb) => tb.id === tabId);
      if (tab?.isSnapshot) return;
      if (tab && (tab.mode === "ssh" || tab.isSsh)) {
        // Remote SSH servers have no Windows Recycle Bin — always route through confirmation modal
        requestPermanentDelete(targets);
        return;
      }
      void runDelete(targets, "recycleBin");
    },
    [requestPermanentDelete, runDelete, tabId],
  );

  const cancelPermanentDelete = useCallback(() => {
    if (!isDeleting) {
      setPendingDelete(null);
    }
  }, [isDeleting]);

  const confirmPermanentDelete = useCallback(() => {
    if (!pendingDelete || pendingDelete.length === 0) return;
    void runDelete(pendingDelete, "permanent");
  }, [pendingDelete, runDelete]);

  const handleOpenExplorer = useCallback((target: NodeRowDto) => {
    openExplorer(target.path).catch((err) => {
      useAppStore.getState().setToastError(String(err));
    });
  }, []);

  const handleOpenTerminal = useCallback(
    (target: NodeRowDto) => {
      const dirPath = target.isDir ? target.path : getParentDir(target.path);
      const tab = useAppStore.getState().tabs.find((tb) => tb.id === tabId);
      if (tab && (tab.mode === "ssh" || tab.isSsh) && typeof openSshTerminal === "function") {
        openSshTerminal(scanId, dirPath).catch((err) => {
          useAppStore.getState().setToastError(String(err));
        });
        return;
      }
      openTerminal(dirPath).catch((err) => {
        useAppStore.getState().setToastError(String(err));
      });
    },
    [scanId, tabId],
  );

  const handleCopyPath = useCallback((targets: NodeRowDto[]) => {
    const sep = useAppStore.getState().platform.os === "windows" ? "\r\n" : "\n";
    const text = targets.map((item) => item.path).join(sep);
    if (navigator.clipboard && typeof navigator.clipboard.writeText === "function") {
      navigator.clipboard.writeText(text).catch((err) => {
        useAppStore.getState().setToastError(String(err));
      });
    }
  }, []);

  const handleShowProperties = useCallback((target: NodeRowDto) => {
    showProperties(target.path).catch((err) => {
      useAppStore.getState().setToastError(String(err));
    });
  }, []);

  const handleRescanFolder = useCallback(
    (target: NodeRowDto) => {
      const dirNodeId = target.isDir ? target.nodeId : target.parentId;
      rescanBranch(scanId, dirNodeId)
        .then((summary) => {
          useAppStore.getState().setTabSummary(tabId, summary);
        })
        .catch((err) => {
          useAppStore.getState().setToastError(String(err));
        });
    },
    [scanId, tabId],
  );

  const requestBulkOp = useCallback(
    (mode: BulkOpMode, targets: NodeRowDto[]) => {
      const filtered = targets.filter((item) => item.nodeId !== rootId);
      if (filtered.length === 0) {
        const store = useAppStore.getState();
        store.setToastError(t(store.locale, "bulk.skippedRoot"));
        return;
      }
      setBulkTargets(filtered);
      setBulkMode(mode);
    },
    [rootId],
  );

  const requestBulkMove = useCallback(
    (targets: NodeRowDto[]) => requestBulkOp("move", targets),
    [requestBulkOp],
  );
  const requestBulkCopy = useCallback(
    (targets: NodeRowDto[]) => requestBulkOp("copy", targets),
    [requestBulkOp],
  );
  const requestBulkZip = useCallback(
    (targets: NodeRowDto[]) => requestBulkOp("zip", targets),
    [requestBulkOp],
  );

  const closeBulkModal = useCallback(() => {
    setBulkMode(null);
    setBulkTargets([]);
  }, []);

  const handleBulkComplete = useCallback(
    (result: BulkOpResult) => {
      if (result.tombstonedNodeIds.length > 0) {
        onAfterDelete?.(result.tombstonedNodeIds);
      }
    },
    [onAfterDelete],
  );

  return {
    contextMenu,
    openContextMenu,
    closeContextMenu,
    pendingDelete,
    isDeleting,
    requestRecycleBin,
    requestPermanentDelete,
    cancelPermanentDelete,
    confirmPermanentDelete,
    bulkMode,
    bulkTargets,
    rootPath,
    requestBulkMove,
    requestBulkCopy,
    requestBulkZip,
    closeBulkModal,
    handleBulkComplete,
    handleOpenExplorer,
    handleOpenTerminal,
    handleCopyPath,
    handleShowProperties,
    handleRescanFolder,
  };
}
