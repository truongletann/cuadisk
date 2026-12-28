import { useEffect, useId, useRef, useState } from "react";
import { Archive, Copy, FolderInput, FolderOpen } from "lucide-react";
import { formatBytes, formatCount } from "../lib/format";
import { t } from "../lib/i18n";
import { copyNodes, moveNodes, pickFolder, pickSaveFile, zipNodes } from "../lib/ipc";
import { useAppStore } from "../store/appStore";
import type { BulkOpMode, BulkOpResult, ConflictPolicy, StructureMode } from "../types/api";
import { activeRowBytes } from "./gridHelpers";

export interface BulkTargetItem {
  nodeId: number;
  path: string;
  logicalSize: number;
  allocatedSize: number;
}

export interface BulkOpsModalProps {
  mode: BulkOpMode | null;
  tabId: string;
  scanId: string;
  rootPath: string;
  targets: BulkTargetItem[];
  onClose: () => void;
  onComplete?: (result: BulkOpResult) => void;
}

const MAX_PREVIEW_PATHS = 6;

export function BulkOpsModal({
  mode,
  tabId,
  scanId,
  rootPath,
  targets,
  onClose,
  onComplete,
}: BulkOpsModalProps) {
  const locale = useAppStore((s) => s.locale);
  const sizeMode = useAppStore((s) => s.sizeMode);
  const unit = useAppStore((s) => s.unit);
  const titleId = useId();
  const destInputId = useId();
  const conflictSelectId = useId();
  const structureGroupName = useId();
  const cancelRef = useRef<HTMLButtonElement | null>(null);

  const [destPath, setDestPath] = useState("");
  const [structureChoice, setStructureChoice] = useState<"preserve" | "flatten">("preserve");
  const [conflict, setConflict] = useState<ConflictPolicy>("autoRename");
  const [deleteOriginalsAfterVerify, setDeleteOriginalsAfterVerify] = useState(false);
  const [busy, setBusy] = useState(false);

  useEffect(() => {
    if (!mode || targets.length === 0) return;
    setDestPath("");
    setStructureChoice("preserve");
    setConflict("autoRename");
    setDeleteOriginalsAfterVerify(false);
    setBusy(false);
    cancelRef.current?.focus();
  }, [mode, targets]);

  useEffect(() => {
    if (!mode || targets.length === 0) return;
    const onKeyDown = (e: KeyboardEvent) => {
      if (e.key === "Escape" && !busy) {
        onClose();
      }
    };
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, [mode, targets, busy, onClose]);

  if (!mode || targets.length === 0) {
    return null;
  }

  const totalBytes = targets.reduce((sum, item) => sum + activeRowBytes(item, sizeMode), 0);
  const preview = targets.slice(0, MAX_PREVIEW_PATHS);
  const remaining = Math.max(0, targets.length - preview.length);
  const cleanRoot = rootPath && rootPath !== "[Combined]" ? rootPath : "";

  const titleKey =
    mode === "move"
      ? "bulk.moveTitle"
      : mode === "copy"
        ? "bulk.copyTitle"
        : "bulk.zipTitle";
  const confirmKey =
    mode === "move"
      ? "bulk.confirmMove"
      : mode === "copy"
        ? "bulk.confirmCopy"
        : "bulk.confirmZip";

  const handleBrowse = async () => {
    if (busy) return;
    try {
      const picked =
        mode === "zip"
          ? await pickSaveFile(
              t(locale, "bulk.defaultZipName"),
              t(locale, "bulk.zipFilterName"),
              "zip",
            )
          : await pickFolder();
      if (picked) {
        setDestPath(picked);
      }
    } catch (err) {
      useAppStore.getState().setToastError(String(err));
    }
  };

  const handleSubmit = async () => {
    const trimmedDest = destPath.trim();
    if (!trimmedDest || busy) return;

    const structure: StructureMode =
      structureChoice === "flatten" ? "flatten" : { preserveRelative: cleanRoot };
    const nodeIds = targets.map((item) => item.nodeId);

    setBusy(true);
    try {
      const result =
        mode === "move"
          ? await moveNodes({
              scanId,
              nodeIds,
              destDir: trimmedDest,
              structure,
              conflict,
            })
          : mode === "copy"
            ? await copyNodes({
                scanId,
                nodeIds,
                destDir: trimmedDest,
                structure,
                conflict,
              })
            : await zipNodes({
                scanId,
                nodeIds,
                destZip: trimmedDest,
                structure,
                deleteOriginalsAfterVerify,
              });

      const store = useAppStore.getState();
      store.setTabSummary(tabId, result.summary);
      if (result.tombstonedNodeIds.length > 0) {
        store.setSelection(tabId, [], 0);
        const activeTab = store.tabs.find((tab) => tab.id === tabId);
        if (activeTab && result.tombstonedNodeIds.includes(activeTab.activeScopeId)) {
          store.setScope(tabId, result.summary.rootId);
        }
      }

      if (result.report.errors.length > 0) {
        const [firstPath, firstErr] = result.report.errors[0];
        store.setToastError(
          t(store.locale, "bulk.partialError", {
            count: result.report.errors.length,
            first: `${firstPath}: ${firstErr}`,
          }),
        );
      }

      onComplete?.(result);
      onClose();
    } catch (err) {
      useAppStore.getState().setToastError(String(err));
    } finally {
      setBusy(false);
      useAppStore.getState().setActiveOp(null);
    }
  };

  const Icon = mode === "move" ? FolderInput : mode === "copy" ? Copy : Archive;

  return (
    <div
      className="fluent-modal-backdrop"
      onMouseDown={(e) => {
        if (e.target === e.currentTarget && !busy) {
          onClose();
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
          <Icon size={16} style={{ color: "var(--accent-text)", flexShrink: 0 }} />
          <h2 id={titleId} className="m-0 text-sm font-semibold">
            {t(locale, titleKey)}
          </h2>
        </div>

        <div className="flex flex-col gap-3 px-4 py-3">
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
            <label
              htmlFor={destInputId}
              style={{ fontSize: 10.5, color: "var(--text-muted)" }}
            >
              {t(locale, mode === "zip" ? "bulk.destZip" : "bulk.destFolder")}
            </label>
            <div className="flex items-center gap-1.5">
              <input
                id={destInputId}
                type="text"
                className="fluent-input-plain"
                placeholder={t(
                  locale,
                  mode === "zip" ? "bulk.destZipPlaceholder" : "bulk.destFolderPlaceholder",
                )}
                value={destPath}
                disabled={busy}
                onChange={(e) => setDestPath(e.target.value)}
              />
              <button
                type="button"
                className="fluent-btn shrink-0"
                disabled={busy}
                onClick={() => void handleBrowse()}
              >
                <FolderOpen size={12} />
                {t(locale, "bulk.browse")}
              </button>
            </div>
          </div>

          <div className="flex flex-col gap-1">
            <span style={{ fontSize: 10.5, color: "var(--text-muted)" }}>
              {t(locale, "bulk.structureLabel")}
            </span>
            <div className="flex flex-col gap-1">
              <label
                className="flex items-center gap-2 text-xs cursor-pointer"
                style={{ color: "var(--text-secondary)" }}
              >
                <input
                  type="radio"
                  name={structureGroupName}
                  checked={structureChoice === "preserve"}
                  disabled={busy}
                  onChange={() => setStructureChoice("preserve")}
                  style={{ accentColor: "var(--accent)", margin: 0 }}
                />
                {t(locale, "bulk.structurePreserve")}
              </label>
              <label
                className="flex items-center gap-2 text-xs cursor-pointer"
                style={{ color: "var(--text-secondary)" }}
              >
                <input
                  type="radio"
                  name={structureGroupName}
                  checked={structureChoice === "flatten"}
                  disabled={busy}
                  onChange={() => setStructureChoice("flatten")}
                  style={{ accentColor: "var(--accent)", margin: 0 }}
                />
                {t(locale, "bulk.structureFlatten")}
              </label>
            </div>
          </div>

          {mode !== "zip" ? (
            <div className="flex flex-col gap-1">
              <label
                htmlFor={conflictSelectId}
                style={{ fontSize: 10.5, color: "var(--text-muted)" }}
              >
                {t(locale, "bulk.conflictLabel")}
              </label>
              <select
                id={conflictSelectId}
                className="fluent-select"
                style={{ height: 26 }}
                value={conflict}
                disabled={busy}
                onChange={(e) => setConflict(e.target.value as ConflictPolicy)}
              >
                <option value="autoRename">{t(locale, "bulk.conflictAutoRename")}</option>
                <option value="skip">{t(locale, "bulk.conflictSkip")}</option>
                <option value="overwrite">{t(locale, "bulk.conflictOverwrite")}</option>
              </select>
            </div>
          ) : (
            <div
              className="rounded px-2.5 py-2 flex flex-col gap-1"
              style={{
                background: "var(--bg-surface-alt)",
                border: "1px solid var(--border-subtle)",
              }}
            >
              <label
                className="flex items-center gap-2 text-xs font-medium cursor-pointer"
                style={{
                  color: deleteOriginalsAfterVerify
                    ? "var(--status-danger)"
                    : "var(--text-primary)",
                }}
              >
                <input
                  type="checkbox"
                  checked={deleteOriginalsAfterVerify}
                  disabled={busy}
                  onChange={(e) => setDeleteOriginalsAfterVerify(e.target.checked)}
                  style={{ accentColor: "var(--status-danger)", margin: 0 }}
                />
                {t(locale, "bulk.deleteOriginals")}
              </label>
              <span style={{ fontSize: 10.5, color: "var(--text-muted)", paddingLeft: 20 }}>
                {t(locale, "bulk.deleteOriginalsHint")}
              </span>
            </div>
          )}

          <div className="fluent-modal-paths">
            {preview.map((item) => (
              <div key={`bulk-${item.nodeId}-${item.path}`} className="truncate" title={item.path}>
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
            onClick={onClose}
          >
            {t(locale, "bulk.cancel")}
          </button>
          <button
            type="button"
            className="fluent-btn fluent-btn-primary"
            disabled={busy || destPath.trim().length === 0}
            onClick={() => void handleSubmit()}
          >
            <Icon size={12} />
            {busy ? t(locale, "bulk.running") : t(locale, confirmKey)}
          </button>
        </div>
      </div>
    </div>
  );
}
