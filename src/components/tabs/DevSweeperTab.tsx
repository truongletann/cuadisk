import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import {
  ChevronDown,
  ChevronRight,
  FolderOpen,
  HardDrive,
  Loader2,
  Package,
  RefreshCw,
  Trash2,
} from "lucide-react";
import { formatBytes, formatCount, formatDate } from "../../lib/format";
import { t } from "../../lib/i18n";
import { deleteNodes, getDevSweeperItems, openExplorer } from "../../lib/ipc";
import { useAppStore } from "../../store/appStore";
import type { DeleteMode, DevArtifactDto, SizeMode } from "../../types/api";
import { ConfirmDeleteModal, type DeletePreviewTarget } from "../ContextMenu";

export interface DevSweeperTabProps {
  tabId: string;
  scanId: string;
  scopeNodeId: number;
  rootId?: number;
}

type CategoryKey = "all" | "node_modules" | "target" | "web" | "venv" | "build";

const STALE_PILLS: Array<{ days: number; labelKey: string }> = [
  { days: 0, labelKey: "sweeper.staleAll" },
  { days: 14, labelKey: "sweeper.stale14" },
  { days: 30, labelKey: "sweeper.stale30" },
  { days: 90, labelKey: "sweeper.stale90" },
];

const CATEGORY_PILLS: Array<{ key: CategoryKey; labelKey: string }> = [
  { key: "all", labelKey: "sweeper.catAll" },
  { key: "node_modules", labelKey: "sweeper.catNodeModules" },
  { key: "target", labelKey: "sweeper.catTarget" },
  { key: "web", labelKey: "sweeper.catWeb" },
  { key: "venv", labelKey: "sweeper.catVenv" },
  { key: "build", labelKey: "sweeper.catBuild" },
];

const WEB_KINDS = new Set([".next", ".nuxt", ".svelte-kit", ".turbo", ".parcel-cache", ".wrangler"]);
const VENV_KINDS = new Set([".venv", "venv", "__pycache__", ".pytest_cache", ".mypy_cache"]);
const BUILD_KINDS = new Set(["build", "dist", ".gradle", "bin", "obj"]);

function matchesCategory(kind: string, category: CategoryKey): boolean {
  if (category === "all") return true;
  if (category === "node_modules") return kind === "node_modules";
  if (category === "target") return kind === "target";
  if (category === "web") return WEB_KINDS.has(kind);
  if (category === "venv") return VENV_KINDS.has(kind);
  if (category === "build") return BUILD_KINDS.has(kind);
  return true;
}

function artifactBytes(item: DevArtifactDto, sizeMode: SizeMode): number {
  return sizeMode === "allocated" ? item.allocatedSize : item.logicalSize;
}

interface ProjectGroup {
  projectName: string;
  projectPath: string;
  items: DevArtifactDto[];
  totalBytes: number;
}

export function DevSweeperTab({ tabId, scanId, scopeNodeId }: DevSweeperTabProps) {
  const locale = useAppStore((s) => s.locale);
  const platform = useAppStore((s) => s.platform);
  const sizeMode = useAppStore((s) => s.sizeMode);
  const unit = useAppStore((s) => s.unit);
  const tabMeta = useAppStore((s) => s.tabs.find((tab) => tab.id === tabId) ?? null);
  const dataVersion = tabMeta?.dataVersion ?? 0;
  const isSshTab = Boolean(tabMeta && (tabMeta.mode === "ssh" || tabMeta.isSsh));
  const isSshLocked = isSshTab && Boolean(tabMeta?.sshReadOnly ?? true);
  const isSnapshotTab = Boolean(tabMeta?.isSnapshot);
  const trashLabel =
    platform.trashName === "Trash"
      ? t(locale, "ctx.moveToTrash")
      : t(locale, "ctx.recycleBin");
  const openFileManagerLabel =
    platform.fileManagerName === "Finder"
      ? t(locale, "ctx.revealFinder")
      : t(locale, "ctx.openExplorer");

  const [minStaleDays, setMinStaleDays] = useState(0);
  const [category, setCategory] = useState<CategoryKey>("all");
  const [includeGlobalCaches, setIncludeGlobalCaches] = useState(true);
  const [globalExpanded, setGlobalExpanded] = useState(true);

  const [items, setItems] = useState<DevArtifactDto[]>([]);
  const [checkedPaths, setCheckedPaths] = useState<Record<string, boolean>>({});
  const [loading, setLoading] = useState(false);
  const [deleting, setDeleting] = useState(false);
  const [pendingPermanent, setPendingPermanent] = useState<DevArtifactDto[] | null>(null);

  const fetchGenRef = useRef(0);
  const seenPathsRef = useRef<Set<string>>(new Set());

  const loadItems = useCallback(async () => {
    const gen = ++fetchGenRef.current;
    setLoading(true);
    try {
      const list = await getDevSweeperItems({
        scanId,
        scopeNodeId,
        staleDays: minStaleDays,
        includeGlobalCaches,
      });
      if (gen !== fetchGenRef.current) return;
      setItems(list);
      setCheckedPaths((prev) => {
        const next: Record<string, boolean> = {};
        for (const item of list) {
          if (seenPathsRef.current.has(item.artifactPath)) {
            next[item.artifactPath] = prev[item.artifactPath] ?? !item.isGlobalCache;
          } else {
            seenPathsRef.current.add(item.artifactPath);
            // Global Dev Caches are ALWAYS unchecked by default for safety.
            next[item.artifactPath] = !item.isGlobalCache;
          }
        }
        return next;
      });
    } catch (err) {
      if (gen === fetchGenRef.current) {
        useAppStore.getState().setToastError(String(err));
      }
    } finally {
      if (gen === fetchGenRef.current) {
        setLoading(false);
      }
    }
  }, [scanId, scopeNodeId, minStaleDays, includeGlobalCaches]);

  useEffect(() => {
    seenPathsRef.current.clear();
    setCheckedPaths({});
  }, [scanId, scopeNodeId]);

  useEffect(() => {
    void loadItems();
  }, [loadItems, dataVersion]);

  const visibleProjectItems = useMemo(
    () => items.filter((item) => !item.isGlobalCache && matchesCategory(item.kind, category)),
    [items, category],
  );

  const globalItems = useMemo(
    () => (includeGlobalCaches ? items.filter((item) => item.isGlobalCache) : []),
    [items, includeGlobalCaches],
  );

  const projectGroups = useMemo<ProjectGroup[]>(() => {
    const byProject = new Map<string, ProjectGroup>();
    for (const item of visibleProjectItems) {
      let group = byProject.get(item.projectPath);
      if (!group) {
        group = {
          projectName: item.projectName,
          projectPath: item.projectPath,
          items: [],
          totalBytes: 0,
        };
        byProject.set(item.projectPath, group);
      }
      group.items.push(item);
      group.totalBytes += artifactBytes(item, sizeMode);
    }
    return Array.from(byProject.values());
  }, [visibleProjectItems, sizeMode]);

  const selectedItems = useMemo(() => {
    const combined = [...visibleProjectItems, ...globalItems];
    return combined.filter((item) => Boolean(checkedPaths[item.artifactPath]));
  }, [visibleProjectItems, globalItems, checkedPaths]);

  const reclaimableBytes = useMemo(
    () => selectedItems.reduce((sum, item) => sum + artifactBytes(item, sizeMode), 0),
    [selectedItems, sizeMode],
  );

  const globalTotalBytes = useMemo(
    () => globalItems.reduce((sum, item) => sum + artifactBytes(item, sizeMode), 0),
    [globalItems, sizeMode],
  );

  const toggleItem = (artifactPath: string) => {
    setCheckedPaths((prev) => ({
      ...prev,
      [artifactPath]: !prev[artifactPath],
    }));
  };

  const setAllProjectChecked = (checked: boolean) => {
    setCheckedPaths((prev) => {
      const next = { ...prev };
      for (const item of visibleProjectItems) {
        next[item.artifactPath] = checked;
      }
      return next;
    });
  };

  const runDelete = useCallback(
    async (targets: DevArtifactDto[], mode: DeleteMode) => {
      if (targets.length === 0) return;
      const nodeIds: number[] = [];
      const extraPaths: string[] = [];
      for (const item of targets) {
        if (item.nodeId !== null) {
          nodeIds.push(item.nodeId);
        } else {
          extraPaths.push(item.artifactPath);
        }
      }

      setDeleting(true);
      try {
        const result = await deleteNodes({
          scanId,
          nodeIds,
          extraPaths,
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

        const failedPaths = new Set(result.report.errors.map(([p]) => p.toLowerCase()));
        setCheckedPaths((prev) => {
          const next = { ...prev };
          for (const item of targets) {
            if (!failedPaths.has(item.artifactPath.toLowerCase())) {
              delete next[item.artifactPath];
              seenPathsRef.current.delete(item.artifactPath);
            }
          }
          return next;
        });

        // For off-store global caches, refresh list explicitly in case summary didn't touch store nodes.
        if (extraPaths.length > 0) {
          await loadItems();
        }
      } catch (err) {
        useAppStore.getState().setToastError(String(err));
      } finally {
        setDeleting(false);
        setPendingPermanent(null);
        useAppStore.getState().setActiveOp(null);
      }
    },
    [loadItems, scanId, tabId],
  );

  const modalTargets = useMemo<DeletePreviewTarget[] | null>(() => {
    if (!pendingPermanent) return null;
    return pendingPermanent.map((item) => ({
      nodeId: item.nodeId,
      path: item.artifactPath,
      logicalSize: item.logicalSize,
      allocatedSize: item.allocatedSize,
    }));
  }, [pendingPermanent]);

  return (
    <div className="flex flex-1 flex-col min-h-0 min-w-0">
      {/* Filter pills & batch clean bar */}
      <div
        className="fluent-pane-bar"
        style={{ height: "auto", minHeight: 34, padding: "5px 8px", flexWrap: "wrap" }}
      >
        <div className="flex items-center gap-1" role="group" aria-label="Stale age">
          {STALE_PILLS.map((pill) => (
            <button
              key={pill.days}
              type="button"
              className="fluent-chip"
              data-active={minStaleDays === pill.days}
              onClick={() => setMinStaleDays(pill.days)}
            >
              {t(locale, pill.labelKey)}
            </button>
          ))}
        </div>

        <span className="fluent-status-sep" />

        <div className="flex items-center gap-1 flex-wrap" role="group" aria-label="Artifact category">
          {CATEGORY_PILLS.map((pill) => (
            <button
              key={pill.key}
              type="button"
              className="fluent-chip"
              data-active={category === pill.key}
              onClick={() => setCategory(pill.key)}
            >
              {t(locale, pill.labelKey)}
            </button>
          ))}
        </div>

        {!isSshTab && (
          <>
            <span className="fluent-status-sep" />

            <label
              className="flex items-center gap-1.5 text-[11px] cursor-pointer"
              style={{ color: "var(--text-secondary)" }}
            >
              <input
                type="checkbox"
                checked={includeGlobalCaches}
                onChange={(e) => setIncludeGlobalCaches(e.target.checked)}
                style={{ accentColor: "var(--accent)", margin: 0 }}
              />
              {t(locale, "sweeper.includeGlobal")}
            </label>
          </>
        )}

        <button
          type="button"
          className="fluent-btn fluent-btn-icon ml-auto"
          style={{ width: 22, height: 22 }}
          title={t(locale, "sweeper.refresh")}
          aria-label={t(locale, "sweeper.refresh")}
          disabled={loading}
          onClick={() => void loadItems()}
        >
          {loading ? <Loader2 size={12} className="animate-spin" /> : <RefreshCw size={12} />}
        </button>
      </div>

      {/* Reclaimable summary & actions */}
      <div className="fluent-pane-bar" style={{ background: "var(--bg-toolbar)" }}>
        <button
          type="button"
          className="fluent-btn"
          style={{ height: 22, fontSize: 11 }}
          disabled={visibleProjectItems.length === 0}
          onClick={() => setAllProjectChecked(true)}
        >
          {t(locale, "sweeper.selectAll")}
        </button>
        <button
          type="button"
          className="fluent-btn"
          style={{ height: 22, fontSize: 11 }}
          disabled={visibleProjectItems.length === 0}
          onClick={() => setAllProjectChecked(false)}
        >
          {t(locale, "sweeper.deselectAll")}
        </button>

        <span
          data-testid="sweeper-reclaimable-total"
          className="num text-[11.5px] font-semibold ml-2"
          style={{ color: "var(--accent-text)", textAlign: "left" }}
        >
          {t(
            locale,
            selectedItems.length === 1
              ? "sweeper.reclaimableSingle"
              : "sweeper.reclaimablePlural",
            {
              count: formatCount(selectedItems.length),
              size: formatBytes(reclaimableBytes, unit),
            },
          )}
        </span>

        <div className="flex items-center gap-1.5 ml-auto">
          {!isSshTab && (
            <button
              type="button"
              className="fluent-btn"
              style={{ height: 22, fontSize: 11 }}
              disabled={selectedItems.length === 0 || deleting || isSnapshotTab}
              onClick={() => void runDelete(selectedItems, "recycleBin")}
            >
              <Trash2 size={11} />
              {trashLabel}
            </button>
          )}
          <button
            type="button"
            className="fluent-btn fluent-btn-danger"
            style={{ height: 22, fontSize: 11 }}
            disabled={selectedItems.length === 0 || deleting || isSshLocked || isSnapshotTab}
            title={isSshLocked ? t(locale, "ssh.unlockToDeleteHint") : undefined}
            onClick={() => setPendingPermanent(selectedItems)}
          >
            <Trash2 size={11} />
            {t(locale, "ctx.deletePermanent")}
          </button>
        </div>
      </div>

      {/* Scrollable artifact groups */}
      <div className="flex-1 overflow-y-auto p-3 flex flex-col gap-3">
        <div className="flex flex-col gap-2">
          <div
            className="text-[11px] font-semibold uppercase tracking-wide"
            style={{ color: "var(--text-muted)" }}
          >
            {t(locale, "sweeper.projectSection")} ({formatCount(visibleProjectItems.length)})
          </div>

          {projectGroups.length === 0 && !loading ? (
            <div
              className="rounded px-3 py-4 text-xs"
              style={{
                background: "var(--bg-surface-alt)",
                border: "1px solid var(--border-subtle)",
                color: "var(--text-muted)",
              }}
            >
              {t(locale, "sweeper.emptyProjects")}
            </div>
          ) : (
            projectGroups.map((group) => (
              <div key={group.projectPath} className="fluent-sweeper-card">
                <div className="fluent-sweeper-card-header">
                  <div className="flex items-center gap-2 min-w-0">
                    <Package size={13} style={{ color: "var(--accent-text)", flexShrink: 0 }} />
                    <span className="font-semibold truncate">{group.projectName}</span>
                    <span
                      className="text-[11px] truncate"
                      style={{ color: "var(--text-muted)" }}
                      title={group.projectPath}
                    >
                      {group.projectPath}
                    </span>
                  </div>
                  <span className="num text-[11px] font-semibold shrink-0">
                    {formatBytes(group.totalBytes, unit)}
                  </span>
                </div>

                <div>
                  {group.items.map((item) => {
                    const checked = Boolean(checkedPaths[item.artifactPath]);
                    const bytes = artifactBytes(item, sizeMode);
                    return (
                      <div
                        key={item.artifactPath}
                        className="fluent-sweeper-row"
                        data-checked={checked}
                      >
                        <input
                          type="checkbox"
                          aria-label={item.artifactPath}
                          checked={checked}
                          onChange={() => toggleItem(item.artifactPath)}
                          style={{ accentColor: "var(--accent)", margin: 0, flexShrink: 0 }}
                        />
                        <span className="fluent-badge fluent-badge-accent shrink-0">
                          {item.kind}
                        </span>
                        <span
                          className="flex-1 truncate"
                          style={{ color: "var(--text-secondary)", fontFamily: "var(--font-mono)", fontSize: 11 }}
                          title={item.artifactPath}
                        >
                          {item.artifactPath}
                        </span>
                        <span
                          className="text-[11px] shrink-0"
                          style={{ color: item.staleDays >= 30 ? "var(--status-warn)" : "var(--text-muted)" }}
                          title={formatDate(item.lastSourceActivitySecs)}
                        >
                          {item.staleDays === 0
                            ? t(locale, "sweeper.staleToday")
                            : t(locale, "sweeper.staleDays", { days: item.staleDays })}
                        </span>
                        <span className="num font-semibold shrink-0" style={{ minWidth: 74 }}>
                          {formatBytes(bytes, unit)}
                        </span>
                        {!isSshTab && (
                          <button
                            type="button"
                            className="fluent-btn fluent-btn-icon"
                            style={{ width: 22, height: 22 }}
                            title={openFileManagerLabel}
                            aria-label={`${openFileManagerLabel} ${item.artifactPath}`}
                            onClick={() => {
                              openExplorer(item.artifactPath).catch((err) => {
                                useAppStore.getState().setToastError(String(err));
                              });
                            }}
                          >
                            <FolderOpen size={11} />
                          </button>
                        )}
                      </div>
                    );
                  })}
                </div>
              </div>
            ))
          )}
        </div>

        {/* Collapsible Global Dev Caches section (unchecked by default) */}
        {!isSshTab && includeGlobalCaches && (
          <div className="fluent-sweeper-card">
            <button
              type="button"
              className="fluent-sweeper-card-header w-full border-0 text-left cursor-pointer"
              aria-expanded={globalExpanded}
              onClick={() => setGlobalExpanded((exp) => !exp)}
            >
              <div className="flex items-center gap-2 min-w-0">
                {globalExpanded ? <ChevronDown size={13} /> : <ChevronRight size={13} />}
                <HardDrive size={13} style={{ color: "var(--status-warn)", flexShrink: 0 }} />
                <span className="font-semibold">
                  {t(locale, "sweeper.globalSection")} ({formatCount(globalItems.length)})
                </span>
                <span className="text-[11px] truncate" style={{ color: "var(--text-muted)" }}>
                  {t(locale, "sweeper.globalWarning")}
                </span>
              </div>
              <span className="num text-[11px] font-semibold shrink-0">
                {formatBytes(globalTotalBytes, unit)}
              </span>
            </button>

            {globalExpanded && (
              <div>
                {globalItems.length === 0 ? (
                  <div
                    className="px-3 py-3 text-xs"
                    style={{ color: "var(--text-muted)" }}
                  >
                    {t(locale, "sweeper.emptyGlobal")}
                  </div>
                ) : (
                  globalItems.map((item) => {
                    const checked = Boolean(checkedPaths[item.artifactPath]);
                    const bytes = artifactBytes(item, sizeMode);
                    return (
                      <div
                        key={item.artifactPath}
                        className="fluent-sweeper-row"
                        data-checked={checked}
                      >
                        <input
                          type="checkbox"
                          aria-label={`${item.projectName} ${item.artifactPath}`}
                          checked={checked}
                          onChange={() => toggleItem(item.artifactPath)}
                          style={{ accentColor: "var(--accent)", margin: 0, flexShrink: 0 }}
                        />
                        <span className="fluent-badge fluent-badge-warn shrink-0">
                          {item.kind}
                        </span>
                        <span className="font-medium shrink-0">{item.projectName}</span>
                        <span
                          className="flex-1 truncate"
                          style={{ color: "var(--text-secondary)", fontFamily: "var(--font-mono)", fontSize: 11 }}
                          title={item.artifactPath}
                        >
                          {item.artifactPath}
                        </span>
                        <span className="num font-semibold shrink-0" style={{ minWidth: 74 }}>
                          {formatBytes(bytes, unit)}
                        </span>
                        {!isSshTab && (
                          <button
                            type="button"
                            className="fluent-btn fluent-btn-icon"
                            style={{ width: 22, height: 22 }}
                            title={openFileManagerLabel}
                            aria-label={`${openFileManagerLabel} ${item.artifactPath}`}
                            onClick={() => {
                              openExplorer(item.artifactPath).catch((err) => {
                                useAppStore.getState().setToastError(String(err));
                              });
                            }}
                          >
                            <FolderOpen size={11} />
                          </button>
                        )}
                      </div>
                    );
                  })
                )}
              </div>
            )}
          </div>
        )}
      </div>

      <ConfirmDeleteModal
        targets={modalTargets}
        busy={deleting}
        onCancel={() => {
          if (!deleting) setPendingPermanent(null);
        }}
        onConfirm={() => {
          if (pendingPermanent) {
            void runDelete(pendingPermanent, "permanent");
          }
        }}
      />
    </div>
  );
}
