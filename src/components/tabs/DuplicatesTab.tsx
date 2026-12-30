import { useCallback, useEffect, useId, useMemo, useRef, useState } from "react";
import {
  AlertTriangle,
  CopyCheck,
  FolderInput,
  FolderOpen,
  Link2,
  Loader2,
  Play,
  Square,
  Trash2,
} from "lucide-react";
import { formatBytes, formatCount, formatDate } from "../../lib/format";
import { t } from "../../lib/i18n";
import {
  cancelDuplicateScan,
  dedupHardlink,
  deleteNodes,
  onDupProgress,
  openExplorer,
  smartSelectDuplicates,
  startDuplicateScan,
} from "../../lib/ipc";
import { useAppStore } from "../../store/appStore";
import type {
  BulkOpMode,
  DeleteMode,
  DuplicateGroupDto,
  DuplicateProgressEvent,
  HardlinkGroupRequest,
  SmartSelectRule,
} from "../../types/api";
import { BulkOpsModal, type BulkTargetItem } from "../BulkOpsModal";
import { ConfirmDeleteModal, type DeletePreviewTarget } from "../ContextMenu";

export interface DuplicatesTabProps {
  tabId: string;
  scanId: string;
  scopeNodeId: number;
  rootId?: number;
}

type MinSizeUnit = "b" | "kb" | "mb" | "gb";

const UNIT_MULTIPLIERS: Record<MinSizeUnit, number> = {
  b: 1,
  kb: 1024,
  mb: 1024 * 1024,
  gb: 1024 * 1024 * 1024,
};

function parseMinSizeBytes(raw: string, unit: MinSizeUnit): number {
  const num = Number(raw.trim());
  if (!Number.isFinite(num) || num <= 0) {
    return 0;
  }
  return Math.floor(num * UNIT_MULTIPLIERS[unit]);
}

function stageLabelKey(stage: number): string {
  if (stage === 1) return "dup.stage1";
  if (stage === 2) return "dup.stage2";
  return "dup.stage3";
}

interface AllCopiesWarningModalProps {
  groups: DuplicateGroupDto[];
  mode: DeleteMode | null;
  busy: boolean;
  onCancel: () => void;
  onConfirm: () => void;
}

function AllCopiesWarningModal({
  groups,
  mode,
  busy,
  onCancel,
  onConfirm,
}: AllCopiesWarningModalProps) {
  const locale = useAppStore((s) => s.locale);
  const platform = useAppStore((s) => s.platform);
  const titleId = useId();
  const cancelRef = useRef<HTMLButtonElement | null>(null);

  useEffect(() => {
    if (!mode || groups.length === 0) return;
    cancelRef.current?.focus();
    const onKeyDown = (e: KeyboardEvent) => {
      if (e.key === "Escape" && !busy) {
        onCancel();
      }
    };
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, [busy, groups.length, mode, onCancel]);

  if (!mode || groups.length === 0) {
    return null;
  }

  const modeLabel =
    mode === "permanent"
      ? t(locale, "dup.allCopiesModePermanent")
      : platform.trashName === "Trash"
        ? t(locale, "dup.allCopiesModeTrash")
        : t(locale, "dup.allCopiesModeRecycle");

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
            {t(locale, "dup.allCopiesTitle")}
          </h2>
        </div>

        <div className="flex flex-col gap-3 px-4 py-3">
          <p className="m-0 text-xs" style={{ color: "var(--text-secondary)" }}>
            {t(locale, "dup.allCopiesBody", {
              count: formatCount(groups.length),
              mode: modeLabel,
            })}
          </p>

          <div className="fluent-modal-paths">
            {groups.slice(0, 12).map((group) => (
              <div key={group.hashHex} className="mb-1.5 last:mb-0">
                <div className="font-semibold" style={{ color: "var(--status-danger)" }}>
                  #{group.hashHex.slice(0, 12)} ({group.paths.length})
                </div>
                {group.paths.slice(0, 4).map((p) => (
                  <div key={p} className="truncate pl-2" title={p}>
                    {p}
                  </div>
                ))}
                {group.paths.length > 4 && (
                  <div className="pl-2" style={{ color: "var(--text-muted)" }}>
                    {t(locale, "delete.moreItems", {
                      count: formatCount(group.paths.length - 4),
                    })}
                  </div>
                )}
              </div>
            ))}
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
            {busy ? t(locale, "delete.deleting") : t(locale, "dup.allCopiesConfirm")}
          </button>
        </div>
      </div>
    </div>
  );
}

export function DuplicatesTab({ tabId, scanId, scopeNodeId }: DuplicatesTabProps) {
  const locale = useAppStore((s) => s.locale);
  const unit = useAppStore((s) => s.unit);
  const platform = useAppStore((s) => s.platform);
  const isApfsClone = platform.dedupStrategy === "apfsClone";
  const openManagerLabel =
    platform.fileManagerName === "Finder"
      ? t(locale, "ctx.revealFinder")
      : t(locale, "ctx.openExplorer");
  const isSshTab = useAppStore((s) => {
    const tb = s.tabs.find((tab) => tab.id === tabId);
    return Boolean(tb && (tb.mode === "ssh" || tb.isSsh));
  });

  const [minSizeText, setMinSizeText] = useState("1");
  const [minSizeUnit, setMinSizeUnit] = useState<MinSizeUnit>("mb");

  const [groups, setGroups] = useState<DuplicateGroupDto[]>([]);
  const [hasScanned, setHasScanned] = useState(false);
  const [scanning, setScanning] = useState(false);
  const [progress, setProgress] = useState<DuplicateProgressEvent | null>(null);
  const [checkedIds, setCheckedIds] = useState<Record<number, boolean>>({});
  const [statusNotice, setStatusNotice] = useState<string | null>(null);
  const [busyOp, setBusyOp] = useState(false);
  const [selecting, setSelecting] = useState(false);

  const [pendingPermanent, setPendingPermanent] = useState<DeletePreviewTarget[] | null>(null);
  const [allCopiesModalMode, setAllCopiesModalMode] = useState<DeleteMode | null>(null);
  const [bulkMode, setBulkMode] = useState<BulkOpMode | null>(null);
  const rootPath = useAppStore(
    (s) => s.tabs.find((tab) => tab.id === tabId)?.rootPath ?? "",
  );

  const scanGenRef = useRef(0);
  const isScanningRef = useRef(false);

  useEffect(() => {
    setGroups([]);
    setHasScanned(false);
    setScanning(false);
    setProgress(null);
    setCheckedIds({});
    setStatusNotice(null);
    setPendingPermanent(null);
    setAllCopiesModalMode(null);
    return () => {
      scanGenRef.current += 1;
      if (isScanningRef.current) {
        isScanningRef.current = false;
        void cancelDuplicateScan(scanId).catch(() => {});
      }
    };
  }, [scanId, scopeNodeId]);

  useEffect(() => {
    let active = true;
    let unlisten: (() => void) | null = null;
    onDupProgress((evt) => {
      if (!active || evt.scanId !== scanId) return;
      setProgress(evt);
    })
      .then((fn) => {
        if (active) {
          unlisten = fn;
        } else {
          fn();
        }
      })
      .catch(() => {});
    return () => {
      active = false;
      unlisten?.();
    };
  }, [scanId]);

  const handleScan = useCallback(async () => {
    const gen = ++scanGenRef.current;
    const minSize = parseMinSizeBytes(minSizeText, minSizeUnit);
    isScanningRef.current = true;
    setScanning(true);
    setStatusNotice(null);
    setProgress({ scanId, stage: 1, processed: 0, total: 0 });
    try {
      const found = await startDuplicateScan({
        scanId,
        scopeNodeId,
        minSize,
      });
      if (gen !== scanGenRef.current) return;
      setGroups(found);
      setCheckedIds({});
      setHasScanned(true);
    } catch (err) {
      if (gen !== scanGenRef.current) return;
      const msg = String(err);
      if (msg.toLowerCase().includes("cancelled")) {
        setStatusNotice(t(useAppStore.getState().locale, "dup.cancelled"));
      } else {
        useAppStore.getState().setToastError(msg);
      }
    } finally {
      if (gen === scanGenRef.current) {
        isScanningRef.current = false;
        setScanning(false);
        setProgress(null);
      }
    }
  }, [minSizeText, minSizeUnit, scanId, scopeNodeId]);

  const handleStop = useCallback(() => {
    cancelDuplicateScan(scanId).catch(() => {});
  }, [scanId]);

  const handleSmartSelect = useCallback(
    async (rule: SmartSelectRule) => {
      if (groups.length === 0 || scanning || busyOp) return;
      setSelecting(true);
      setStatusNotice(null);
      try {
        const selectedNodeIds = await smartSelectDuplicates({
          scanId,
          groups,
          rule,
        });
        const next: Record<number, boolean> = {};
        for (const id of selectedNodeIds) {
          next[id] = true;
        }
        setCheckedIds(next);
      } catch (err) {
        useAppStore.getState().setToastError(String(err));
      } finally {
        setSelecting(false);
      }
    },
    [busyOp, groups, scanId, scanning],
  );

  const toggleNode = (nodeId: number) => {
    setCheckedIds((prev) => {
      if (prev[nodeId]) {
        const next = { ...prev };
        delete next[nodeId];
        return next;
      }
      return { ...prev, [nodeId]: true };
    });
  };

  const clearSelection = () => setCheckedIds({});

  const summaryStats = useMemo(() => {
    let totalFiles = 0;
    let wastedBytes = 0;
    let selectedCount = 0;
    let selectedBytes = 0;
    const fullySelectedGroups: DuplicateGroupDto[] = [];
    const hardlinkGroups: HardlinkGroupRequest[] = [];
    const selectedTargets: DeletePreviewTarget[] = [];

    for (const group of groups) {
      totalFiles += group.nodeIds.length;
      wastedBytes += group.wastedBytes;
      const checked: number[] = [];
      const kept: number[] = [];

      for (let i = 0; i < group.nodeIds.length; i += 1) {
        const id = group.nodeIds[i];
        const path = group.paths[i] ?? "";
        if (checkedIds[id]) {
          checked.push(id);
          selectedCount += 1;
          selectedBytes += group.fileSize;
          selectedTargets.push({
            nodeId: id,
            path,
            logicalSize: group.fileSize,
            allocatedSize: group.fileSize,
          });
        } else {
          kept.push(id);
        }
      }

      if (checked.length > 0 && kept.length === 0) {
        fullySelectedGroups.push(group);
      } else if (checked.length > 0 && kept.length > 0) {
        hardlinkGroups.push({
          masterNodeId: kept[0],
          duplicateNodeIds: checked,
        });
      }
    }

    return {
      totalFiles,
      wastedBytes,
      selectedCount,
      selectedBytes,
      fullySelectedGroups,
      hardlinkGroups,
      selectedTargets,
    };
  }, [checkedIds, groups]);

  const selectedBulkTargets = useMemo(
    () =>
      summaryStats.selectedTargets.filter(
        (item): item is BulkTargetItem => item.nodeId != null,
      ),
    [summaryStats.selectedTargets],
  );

  const pruneRemovedNodes = useCallback((removedIds: number[]) => {
    if (removedIds.length === 0) return;
    const removedSet = new Set(removedIds);
    setGroups((prev) =>
      prev
        .map((group) => {
          const nextNodeIds: number[] = [];
          const nextPaths: string[] = [];
          const nextMtimes: number[] = [];
          for (let i = 0; i < group.nodeIds.length; i += 1) {
            const id = group.nodeIds[i];
            if (!removedSet.has(id)) {
              nextNodeIds.push(id);
              nextPaths.push(group.paths[i] ?? "");
              nextMtimes.push(group.modifiedSecs[i] ?? 0);
            }
          }
          return {
            ...group,
            nodeIds: nextNodeIds,
            paths: nextPaths,
            modifiedSecs: nextMtimes,
            wastedBytes: group.fileSize * Math.max(0, nextNodeIds.length - 1),
          };
        })
        .filter((group) => group.nodeIds.length >= 2),
    );
    setCheckedIds((prev) => {
      const next = { ...prev };
      for (const id of removedIds) {
        delete next[id];
      }
      return next;
    });
  }, []);

  const executeDelete = useCallback(
    async (targets: DeletePreviewTarget[], mode: DeleteMode) => {
      const nodeIds = targets
        .map((item) => item.nodeId)
        .filter((id): id is number => id !== null);
      if (nodeIds.length === 0) return;

      setBusyOp(true);
      setStatusNotice(null);
      try {
        const result = await deleteNodes({
          scanId,
          nodeIds,
          mode,
        });
        const store = useAppStore.getState();
        store.setTabSummary(tabId, result.summary);

        if (result.report.errors.length > 0) {
          const [firstPath, firstErr] = result.report.errors[0];
          store.setToastError(
            t(store.locale, "delete.partialError", {
              count: result.report.errors.length,
              first: `${firstPath}: ${firstErr}`,
            }),
          );
        }

        pruneRemovedNodes(result.tombstonedNodeIds);
      } catch (err) {
        useAppStore.getState().setToastError(String(err));
      } finally {
        setBusyOp(false);
        setPendingPermanent(null);
        setAllCopiesModalMode(null);
        useAppStore.getState().setActiveOp(null);
      }
    },
    [pruneRemovedNodes, scanId, tabId],
  );

  const requestDelete = (mode: DeleteMode) => {
    if (summaryStats.selectedTargets.length === 0 || busyOp || scanning) return;
    if (summaryStats.fullySelectedGroups.length > 0) {
      setAllCopiesModalMode(mode);
      return;
    }
    if (mode === "permanent") {
      setPendingPermanent(summaryStats.selectedTargets);
    } else {
      void executeDelete(summaryStats.selectedTargets, "recycleBin");
    }
  };

  const formatGroupNames = useCallback((items: DuplicateGroupDto[]) => {
    return items
      .map((g) => `#${g.hashHex.slice(0, 12)} (${g.paths.map((p) => p.split(/[/\\]/).pop() || p).join(", ")})`)
      .join("; ");
  }, []);

  const handleHardlinkDedup = useCallback(async () => {
    if (summaryStats.selectedCount === 0 || busyOp || scanning) {
      return;
    }
    if (summaryStats.fullySelectedGroups.length > 0) {
      const store = useAppStore.getState();
      const msg = t(
        store.locale,
        store.platform.dedupStrategy === "apfsClone"
          ? "dup.apfsCloneBlockedAllGroups"
          : "dup.hardlinkBlockedAllGroups",
        {
          groups: formatGroupNames(summaryStats.fullySelectedGroups),
        },
      );
      setStatusNotice(msg);
      store.setToastError(msg);
      return;
    }
    if (summaryStats.hardlinkGroups.length === 0) {
      return;
    }
    setBusyOp(true);
    setStatusNotice(null);
    try {
      const result = await dedupHardlink({
        scanId,
        groups: summaryStats.hardlinkGroups,
      });
      const store = useAppStore.getState();
      store.setTabSummary(tabId, result.summary);

      if (result.report.succeeded > 0) {
        setStatusNotice(
          t(
            store.locale,
            store.platform.dedupStrategy === "apfsClone"
              ? "dup.apfsCloneSuccess"
              : "dup.hardlinkSuccess",
            {
              count: formatCount(result.report.succeeded),
              size: formatBytes(result.report.freedBytes, unit),
            },
          ),
        );
      }
      if (result.report.errors.length > 0) {
        const [firstPath, firstErr] = result.report.errors[0];
        store.setToastError(
          t(
            store.locale,
            store.platform.dedupStrategy === "apfsClone"
              ? "dup.apfsClonePartialError"
              : "dup.hardlinkPartialError",
            {
              count: result.report.errors.length,
              first: `${firstPath}: ${firstErr}`,
            },
          ),
        );
      }
      pruneRemovedNodes(result.dedupedNodeIds);
    } catch (err) {
      useAppStore.getState().setToastError(String(err));
    } finally {
      setBusyOp(false);
      useAppStore.getState().setActiveOp(null);
    }
  }, [
    busyOp,
    formatGroupNames,
    pruneRemovedNodes,
    scanId,
    scanning,
    summaryStats.fullySelectedGroups,
    summaryStats.hardlinkGroups,
    summaryStats.selectedCount,
    tabId,
    unit,
  ]);

  const progressPct =
    progress && progress.total > 0
      ? Math.min(100, Math.round((progress.processed / progress.total) * 100))
      : 0;

  if (isSshTab) {
    return (
      <div className="flex flex-1 flex-col items-center justify-center gap-2 p-6 text-center">
        <CopyCheck size={22} style={{ color: "var(--text-muted)" }} />
        <div className="text-xs font-medium" style={{ color: "var(--text-secondary)" }}>
          {platform.os === "windows"
            ? t(locale, "ssh.localOnlyNotice")
            : t(locale, "ssh.localOnlyNoticeGeneric")}
        </div>
      </div>
    );
  }

  return (
    <div className="flex flex-1 flex-col min-h-0 min-w-0">
      {/* Controls bar: minSize + Scan/Stop + Smart-Select presets */}
      <div
        className="fluent-pane-bar"
        style={{ height: "auto", minHeight: 34, padding: "5px 8px", flexWrap: "wrap" }}
      >
        <div className="flex items-center gap-1.5">
          <label
            htmlFor="dup-min-size-input"
            className="text-[11px]"
            style={{ color: "var(--text-secondary)" }}
          >
            {t(locale, "dup.minSize")}
          </label>
          <input
            id="dup-min-size-input"
            type="number"
            min={0}
            step="any"
            aria-label={t(locale, "dup.minSize")}
            value={minSizeText}
            onChange={(e) => setMinSizeText(e.target.value)}
            disabled={scanning}
            style={{
              width: 68,
              height: 22,
              padding: "0 6px",
              fontSize: 11.5,
              borderRadius: "var(--radius-sm)",
              border: "1px solid var(--border-subtle)",
              background: "var(--bg-input)",
              color: "var(--text-primary)",
            }}
          />
          <select
            aria-label={t(locale, "dup.minSizeUnit")}
            value={minSizeUnit}
            onChange={(e) => setMinSizeUnit(e.target.value as MinSizeUnit)}
            disabled={scanning}
            style={{
              height: 22,
              fontSize: 11,
              borderRadius: "var(--radius-sm)",
              border: "1px solid var(--border-subtle)",
              background: "var(--bg-input)",
              color: "var(--text-primary)",
              padding: "0 4px",
            }}
          >
            <option value="b">B</option>
            <option value="kb">KB</option>
            <option value="mb">MB</option>
            <option value="gb">GB</option>
          </select>

          {scanning ? (
            <button
              type="button"
              className="fluent-btn fluent-btn-danger"
              style={{ height: 22, fontSize: 11 }}
              onClick={handleStop}
            >
              <Square size={10} />
              {t(locale, "action.stop")}
            </button>
          ) : (
            <button
              type="button"
              className="fluent-btn fluent-btn-primary"
              style={{ height: 22, fontSize: 11 }}
              disabled={busyOp}
              onClick={() => void handleScan()}
            >
              <Play size={10} />
              {t(locale, "action.scan")}
            </button>
          )}
        </div>

        <span className="fluent-status-sep" />

        <div className="flex items-center gap-1 flex-wrap" role="group" aria-label={t(locale, "dup.smartSelectLabel")}>
          <button
            type="button"
            className="fluent-chip"
            disabled={groups.length === 0 || scanning || busyOp || selecting}
            onClick={() => void handleSmartSelect({ rule: "keepNewest" })}
          >
            {t(locale, "dup.keepNewest")}
          </button>
          <button
            type="button"
            className="fluent-chip"
            disabled={groups.length === 0 || scanning || busyOp || selecting}
            onClick={() => void handleSmartSelect({ rule: "keepOldest" })}
          >
            {t(locale, "dup.keepOldest")}
          </button>
          <button
            type="button"
            className="fluent-chip"
            disabled={groups.length === 0 || scanning || busyOp || selecting}
            onClick={() => void handleSmartSelect({ rule: "keepShortestPath" })}
          >
            {t(locale, "dup.keepShortest")}
          </button>
          {summaryStats.selectedCount > 0 && (
            <button
              type="button"
              className="fluent-chip"
              disabled={scanning || busyOp}
              onClick={clearSelection}
            >
              {t(locale, "dup.clearSelection")}
            </button>
          )}
        </div>
      </div>

      {/* Action & summary bar */}
      <div
        className="fluent-pane-bar"
        style={{ background: "var(--bg-toolbar)", height: "auto", minHeight: 32, padding: "4px 8px", flexWrap: "wrap" }}
      >
        <div className="flex items-center gap-3 text-[11px]" style={{ color: "var(--text-secondary)" }}>
          <span data-testid="dup-summary-groups" className="num" style={{ textAlign: "left" }}>
            {t(locale, "dup.summaryGroups", {
              groups: formatCount(groups.length),
              files: formatCount(summaryStats.totalFiles),
              wasted: formatBytes(summaryStats.wastedBytes, unit),
            })}
          </span>
          {summaryStats.selectedCount > 0 && (
            <span
              data-testid="dup-summary-selected"
              className="num font-semibold"
              style={{
                textAlign: "left",
                color:
                  summaryStats.fullySelectedGroups.length > 0
                    ? "var(--status-danger)"
                    : "var(--accent-text)",
              }}
            >
              {t(locale, "dup.summarySelected", {
                count: formatCount(summaryStats.selectedCount),
                size: formatBytes(summaryStats.selectedBytes, unit),
              })}
            </span>
          )}
        </div>

        <div className="flex items-center gap-1.5 ml-auto flex-wrap">
          <button
            type="button"
            className="fluent-btn"
            style={{ height: 22, fontSize: 11 }}
            disabled={summaryStats.selectedCount === 0 || busyOp || scanning}
            onClick={() => requestDelete("recycleBin")}
          >
            <Trash2 size={11} />
            {platform.trashName === "Trash"
              ? t(locale, "dup.actionTrash")
              : t(locale, "dup.actionRecycle")}
          </button>
          <button
            type="button"
            className="fluent-btn fluent-btn-danger"
            style={{ height: 22, fontSize: 11 }}
            disabled={summaryStats.selectedCount === 0 || busyOp || scanning}
            onClick={() => requestDelete("permanent")}
          >
            <Trash2 size={11} />
            {t(locale, "dup.actionPermanent")}
          </button>
          <button
            type="button"
            className="fluent-btn fluent-btn-ok"
            style={{ height: 22, fontSize: 11 }}
            title={
              summaryStats.fullySelectedGroups.length > 0
                ? t(
                    locale,
                    isApfsClone
                      ? "dup.apfsCloneBlockedAllGroups"
                      : "dup.hardlinkBlockedAllGroups",
                    {
                      groups: formatGroupNames(summaryStats.fullySelectedGroups),
                    },
                  )
                : isApfsClone
                  ? t(locale, "dup.actionApfsCloneTooltip")
                  : t(locale, "dup.actionHardlink")
            }
            disabled={summaryStats.selectedCount === 0 || busyOp || scanning}
            onClick={() => void handleHardlinkDedup()}
          >
            <Link2 size={11} />
            {isApfsClone ? t(locale, "dup.actionApfsClone") : t(locale, "dup.actionHardlink")}
          </button>
          <button
            type="button"
            className="fluent-btn"
            style={{ height: 22, fontSize: 11 }}
            disabled={summaryStats.selectedCount === 0 || busyOp || scanning}
            title={t(locale, "search.bulkMove")}
            onClick={() => setBulkMode("move")}
          >
            <FolderInput size={11} />
            {t(locale, "search.bulkMove")}
          </button>
        </div>
      </div>

      {/* 3-stage progress bar */}
      {scanning && progress && (
        <div
          className="px-3 py-2 flex flex-col gap-1"
          style={{
            background: "var(--bg-surface-alt)",
            borderBottom: "1px solid var(--border-subtle)",
          }}
        >
          <div className="flex items-center justify-between text-[11px]">
            <span className="flex items-center gap-1.5 font-medium" style={{ color: "var(--text-primary)" }}>
              <Loader2 size={11} className="animate-spin" style={{ color: "var(--accent-text)" }} />
              {t(locale, stageLabelKey(progress.stage))}
            </span>
            <span className="num" style={{ color: "var(--text-muted)" }}>
              {t(locale, "dup.progressCount", {
                processed: formatCount(progress.processed),
                total: formatCount(progress.total),
              })}
            </span>
          </div>
          <div
            role="progressbar"
            aria-valuemin={0}
            aria-valuemax={100}
            aria-valuenow={progressPct}
            style={{
              height: 4,
              width: "100%",
              borderRadius: 2,
              background: "var(--border-subtle)",
              overflow: "hidden",
            }}
          >
            <div
              style={{
                height: "100%",
                width: `${progress.total > 0 ? progressPct : 25}%`,
                background: "var(--accent)",
                transition: "width 120ms ease",
              }}
            />
          </div>
        </div>
      )}

      {/* Status notice */}
      {statusNotice && (
        <div
          className="px-3 py-1.5 text-[11px]"
          style={{
            background: "var(--bg-surface-alt)",
            borderBottom: "1px solid var(--border-subtle)",
            color: "var(--text-secondary)",
          }}
        >
          {statusNotice}
        </div>
      )}

      {/* Warning banner when all copies in any group are checked */}
      {summaryStats.fullySelectedGroups.length > 0 && (
        <div
          role="alert"
          className="px-3 py-1.5 flex items-center gap-2 text-[11px]"
          style={{
            background: "rgba(232, 72, 85, 0.12)",
            borderBottom: "1px solid var(--status-danger)",
            color: "var(--status-danger)",
          }}
        >
          <AlertTriangle size={12} style={{ flexShrink: 0 }} />
          <span>
            {t(
              locale,
              isApfsClone
                ? "dup.apfsCloneBlockedAllGroups"
                : "dup.hardlinkBlockedAllGroups",
              {
                groups: formatGroupNames(summaryStats.fullySelectedGroups),
              },
            )}
          </span>
        </div>
      )}

      {/* Grouped duplicate list */}
      <div className="flex-1 overflow-y-auto p-3 flex flex-col gap-3">
        {groups.length === 0 && !scanning ? (
          <div
            className="flex flex-1 flex-col items-center justify-center gap-2 rounded px-4 py-8 text-center text-xs"
            style={{
              background: "var(--bg-surface-alt)",
              border: "1px solid var(--border-subtle)",
              color: "var(--text-muted)",
            }}
          >
            <CopyCheck size={22} style={{ opacity: 0.6 }} />
            <span>{hasScanned ? t(locale, "dup.emptyDone") : t(locale, "dup.emptyIdle")}</span>
          </div>
        ) : (
          groups.map((group) => {
            const allChecked =
              group.nodeIds.length > 0 && group.nodeIds.every((id) => Boolean(checkedIds[id]));
            return (
              <div
                key={group.hashHex}
                className="fluent-sweeper-card"
                style={allChecked ? { borderColor: "var(--status-danger)" } : undefined}
              >
                <div className="fluent-sweeper-card-header">
                  <div className="flex items-center gap-2 min-w-0">
                    <span
                      className="fluent-badge fluent-badge-accent shrink-0"
                      style={{ fontFamily: "var(--font-mono)" }}
                      title={group.hashHex}
                    >
                      {group.hashHex.slice(0, 12)}
                    </span>
                    <span className="text-[11px] font-medium shrink-0">
                      {t(locale, "dup.copies", { count: formatCount(group.nodeIds.length) })}
                    </span>
                    <span className="num text-[11px] shrink-0" style={{ color: "var(--text-muted)" }}>
                      {formatBytes(group.fileSize, unit)}
                    </span>
                    {allChecked && (
                      <span
                        className="fluent-badge shrink-0"
                        style={{
                          background: "rgba(232, 72, 85, 0.16)",
                          color: "var(--status-danger)",
                        }}
                      >
                        {t(locale, "dup.allSelectedBadge")}
                      </span>
                    )}
                  </div>
                  <span className="num text-[11px] font-semibold shrink-0" style={{ color: "var(--status-warn)" }}>
                    {t(locale, "dup.wasted", { size: formatBytes(group.wastedBytes, unit) })}
                  </span>
                </div>

                <div>
                  {group.nodeIds.map((nodeId, idx) => {
                    const path = group.paths[idx] ?? "";
                    const mtime = group.modifiedSecs[idx] ?? 0;
                    const checked = Boolean(checkedIds[nodeId]);
                    return (
                      <div
                        key={nodeId}
                        className="fluent-sweeper-row"
                        data-checked={checked}
                      >
                        <input
                          type="checkbox"
                          aria-label={path}
                          checked={checked}
                          onChange={() => toggleNode(nodeId)}
                          style={{ accentColor: "var(--accent)", margin: 0, flexShrink: 0 }}
                        />
                        {!checked && (
                          <span className="fluent-badge shrink-0" style={{ color: "var(--status-ok, #3fb950)" }}>
                            {t(locale, "dup.keepBadge")}
                          </span>
                        )}
                        <span
                          className="flex-1 truncate"
                          style={{
                            color: "var(--text-secondary)",
                            fontFamily: "var(--font-mono)",
                            fontSize: 11,
                          }}
                          title={path}
                        >
                          {path}
                        </span>
                        <span className="text-[11px] shrink-0" style={{ color: "var(--text-muted)" }}>
                          {mtime > 0 ? formatDate(mtime) : ""}
                        </span>
                        <span className="num font-semibold shrink-0" style={{ minWidth: 74 }}>
                          {formatBytes(group.fileSize, unit)}
                        </span>
                        <button
                          type="button"
                          className="fluent-btn fluent-btn-icon"
                          style={{ width: 22, height: 22 }}
                          title={openManagerLabel}
                          aria-label={`${openManagerLabel} ${path}`}
                          onClick={() => {
                            openExplorer(path).catch((err) => {
                              useAppStore.getState().setToastError(String(err));
                            });
                          }}
                        >
                          <FolderOpen size={11} />
                        </button>
                      </div>
                    );
                  })}
                </div>
              </div>
            );
          })
        )}
      </div>

      {/* Explicit warning when deleting ALL copies of any group */}
      <AllCopiesWarningModal
        groups={summaryStats.fullySelectedGroups}
        mode={allCopiesModalMode}
        busy={busyOp}
        onCancel={() => {
          if (!busyOp) setAllCopiesModalMode(null);
        }}
        onConfirm={() => {
          if (allCopiesModalMode) {
            void executeDelete(summaryStats.selectedTargets, allCopiesModalMode);
          }
        }}
      />

      {/* Normal permanent delete confirmation (when at least 1 copy per group stays) */}
      <ConfirmDeleteModal
        targets={pendingPermanent}
        busy={busyOp}
        onCancel={() => {
          if (!busyOp) setPendingPermanent(null);
        }}
        onConfirm={() => {
          if (pendingPermanent) {
            void executeDelete(pendingPermanent, "permanent");
          }
        }}
      />

      <BulkOpsModal
        mode={bulkMode}
        tabId={tabId}
        scanId={scanId}
        rootPath={rootPath}
        targets={selectedBulkTargets}
        onClose={() => setBulkMode(null)}
        onComplete={(result) => {
          pruneRemovedNodes(result.tombstonedNodeIds);
        }}
      />
    </div>
  );
}
