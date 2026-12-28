import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { ArrowDown, ArrowUp, Loader2, Play, Square, Users } from "lucide-react";
import { formatBytes, formatCount, formatPercent } from "../../lib/format";
import { t } from "../../lib/i18n";
import {
  cancelOwnerScan,
  getNodesByIds,
  onOwnerProgress,
  startOwnerScan,
} from "../../lib/ipc";
import { useAppStore } from "../../store/appStore";
import type {
  NodeRowDto,
  OwnerBucketDto,
  OwnerProgressEvent,
  SortColumn,
  SortDir,
} from "../../types/api";
import { DrilldownFileGrid } from "./DrilldownFileGrid";

export interface UsersTabProps {
  tabId: string;
  scanId: string;
  scopeNodeId: number;
  rootId?: number;
}

type OwnerSortKey = "owner" | "size" | "allocated" | "percent" | "files";

const PAGE_SIZE = 500;
const BAR_CHART_LIMIT = 12;

function ownerColor(index: number): string {
  const palette = [
    "#3b82f6",
    "#10b981",
    "#8b5cf6",
    "#f59e0b",
    "#ec4899",
    "#06b6d4",
    "#f97316",
    "#6366f1",
    "#14b8a6",
    "#ef4444",
    "#84cc16",
    "#a855f7",
  ];
  return palette[index % palette.length];
}

export function UsersTab({ tabId, scanId, scopeNodeId, rootId = 0 }: UsersTabProps) {
  const locale = useAppStore((s) => s.locale);
  const sizeMode = useAppStore((s) => s.sizeMode);
  const unit = useAppStore((s) => s.unit);
  const tabMeta = useAppStore((s) => s.tabs.find((tab) => tab.id === tabId) ?? null);
  const dataVersion = tabMeta?.dataVersion ?? 0;
  const isSshTab = Boolean(tabMeta && (tabMeta.mode === "ssh" || tabMeta.isSsh));

  const [buckets, setBuckets] = useState<OwnerBucketDto[]>([]);
  const [hasScanned, setHasScanned] = useState(false);
  const [scanning, setScanning] = useState(false);
  const [progress, setProgress] = useState<OwnerProgressEvent | null>(null);
  const [statusNotice, setStatusNotice] = useState<string | null>(null);

  const [sortKey, setSortKey] = useState<OwnerSortKey>("size");
  const [sortDir, setSortDir] = useState<SortDir>("desc");

  const scopeKey = `${scanId}:${scopeNodeId}`;
  const [selectedOwnerState, setSelectedOwnerState] = useState<{
    bucket: OwnerBucketDto;
    scopeKey: string;
  } | null>(null);
  const selectedOwner =
    selectedOwnerState && selectedOwnerState.scopeKey === scopeKey
      ? selectedOwnerState.bucket
      : null;
  const selectOwner = (bucket: OwnerBucketDto) => {
    setSelectedOwnerState({ bucket, scopeKey });
  };
  const [drillRows, setDrillRows] = useState<NodeRowDto[]>([]);
  const [drillTotal, setDrillTotal] = useState(0);
  const [drillLoading, setDrillLoading] = useState(false);
  const [drillSortBy, setDrillSortBy] = useState<SortColumn>("size");
  const [drillSortDir, setDrillSortDir] = useState<SortDir>("desc");

  const scanGenRef = useRef(0);
  const isScanningRef = useRef(false);
  const drillGenRef = useRef(0);

  useEffect(() => {
    setBuckets([]);
    setHasScanned(false);
    setScanning(false);
    setProgress(null);
    setStatusNotice(null);
    setSelectedOwnerState(null);
    setDrillRows([]);
    setDrillTotal(0);

    return () => {
      scanGenRef.current += 1;
      drillGenRef.current += 1;
      if (isScanningRef.current) {
        isScanningRef.current = false;
        void cancelOwnerScan(scanId).catch(() => {});
      }
    };
  }, [scanId, scopeNodeId]);

  useEffect(() => {
    let active = true;
    let unlisten: (() => void) | null = null;
    onOwnerProgress((evt) => {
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
    isScanningRef.current = true;
    setScanning(true);
    setStatusNotice(null);
    setSelectedOwnerState(null);
    setDrillRows([]);
    setDrillTotal(0);
    setProgress({ scanId, processed: 0, total: 0 });

    try {
      const result = await startOwnerScan({
        scanId,
        scopeNodeId,
        sizeMode,
      });
      if (gen !== scanGenRef.current) return;
      setBuckets(result);
      setHasScanned(true);
    } catch (err) {
      if (gen !== scanGenRef.current) return;
      const msg = String(err);
      if (msg.toLowerCase().includes("cancelled")) {
        setStatusNotice(t(useAppStore.getState().locale, "owner.cancelled"));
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
  }, [scanId, scopeNodeId, sizeMode]);

  const handleStop = useCallback(() => {
    cancelOwnerScan(scanId).catch(() => {});
  }, [scanId]);

  const loadDrillPage = useCallback(
    async (bucket: OwnerBucketDto, offset: number, append: boolean, gen: number) => {
      if (bucket.sampleNodeIds.length === 0) {
        setDrillRows([]);
        setDrillTotal(0);
        return;
      }
      setDrillLoading(true);
      try {
        const page = await getNodesByIds({
          scanId,
          scopeNodeId,
          nodeIds: bucket.sampleNodeIds,
          sortBy: drillSortBy,
          sortDir: drillSortDir,
          sizeMode,
          offset,
          limit: PAGE_SIZE,
        });
        if (gen !== drillGenRef.current) return;
        setDrillRows((prev) => (append ? [...prev, ...page.items] : page.items));
        setDrillTotal(page.total);
      } catch (err) {
        if (gen === drillGenRef.current) {
          useAppStore.getState().setToastError(String(err));
        }
      } finally {
        if (gen === drillGenRef.current) {
          setDrillLoading(false);
        }
      }
    },
    [drillSortBy, drillSortDir, scanId, scopeNodeId, sizeMode],
  );

  useEffect(() => {
    if (!selectedOwner) return;
    const gen = ++drillGenRef.current;
    void loadDrillPage(selectedOwner, 0, false, gen);
  }, [selectedOwner, loadDrillPage, dataVersion]);

  const bucketsWithMode = useMemo(() => {
    const totalActive = buckets.reduce(
      (sum, b) => sum + (sizeMode === "allocated" ? b.allocatedSize : b.logicalSize),
      0,
    );
    return buckets.map((b) => {
      const activeBytes = sizeMode === "allocated" ? b.allocatedSize : b.logicalSize;
      const percent =
        totalActive > 0 ? Math.min(100, Math.max(0, (activeBytes / totalActive) * 100)) : b.percent;
      return { ...b, activeBytes, percent };
    });
  }, [buckets, sizeMode]);

  const sortedBuckets = useMemo(() => {
    const mult = sortDir === "asc" ? 1 : -1;
    return [...bucketsWithMode].sort((a, b) => {
      switch (sortKey) {
        case "owner":
          return mult * a.owner.localeCompare(b.owner);
        case "size":
          return mult * (a.logicalSize - b.logicalSize);
        case "allocated":
          return mult * (a.allocatedSize - b.allocatedSize);
        case "percent":
          return mult * (a.percent - b.percent);
        case "files":
          return mult * (a.fileCount - b.fileCount);
      }
    });
  }, [bucketsWithMode, sortKey, sortDir]);

  const chartBuckets = useMemo(() => {
    return [...bucketsWithMode]
      .sort((a, b) => b.activeBytes - a.activeBytes)
      .slice(0, BAR_CHART_LIMIT);
  }, [bucketsWithMode]);

  const maxChartBytes = useMemo(
    () => chartBuckets.reduce((max, b) => (b.activeBytes > max ? b.activeBytes : max), 0),
    [chartBuckets],
  );

  const totals = useMemo(() => {
    let files = 0;
    let bytes = 0;
    for (const b of bucketsWithMode) {
      files += b.fileCount;
      bytes += b.activeBytes;
    }
    return { files, bytes };
  }, [bucketsWithMode]);

  const handleSort = (key: OwnerSortKey, defaultDir: SortDir) => {
    if (sortKey === key) {
      setSortDir((d) => (d === "asc" ? "desc" : "asc"));
    } else {
      setSortKey(key);
      setSortDir(defaultDir);
    }
  };

  const renderSortArrow = (key: OwnerSortKey) => {
    if (sortKey !== key) return null;
    return sortDir === "asc" ? <ArrowUp size={10} /> : <ArrowDown size={10} />;
  };

  const progressPct =
    progress && progress.total > 0
      ? Math.min(100, Math.round((progress.processed / progress.total) * 100))
      : 0;

  if (isSshTab) {
    return (
      <div className="flex flex-1 flex-col items-center justify-center gap-2 p-6 text-center">
        <Users size={22} style={{ color: "var(--text-muted)" }} />
        <div className="text-xs font-medium" style={{ color: "var(--text-secondary)" }}>
          {t(locale, "ssh.localOnlyNotice")}
        </div>
      </div>
    );
  }

  return (
    <div className="flex flex-1 flex-col min-h-0 min-w-0">
      <div className="fluent-pane-bar">
        <Users size={12} style={{ color: "var(--accent-text)" }} />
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
            onClick={() => void handleScan()}
          >
            <Play size={10} />
            {t(locale, "owner.scanButton")}
          </button>
        )}

        {hasScanned && buckets.length > 0 && (
          <span className="num text-[11px]" style={{ color: "var(--text-secondary)" }}>
            {t(locale, "owner.summary", {
              owners: formatCount(buckets.length),
              files: formatCount(totals.files),
              size: formatBytes(totals.bytes, unit),
            })}
          </span>
        )}

        <span
          className="ml-auto flex items-center gap-2 text-[11px]"
          style={{ color: "var(--text-muted)" }}
        >
          <span>{t(locale, "owner.drillHint")}</span>
        </span>
      </div>

      {scanning && progress && (
        <div
          className="px-3 py-2 flex flex-col gap-1"
          style={{
            background: "var(--bg-surface-alt)",
            borderBottom: "1px solid var(--border-subtle)",
          }}
        >
          <div className="flex items-center justify-between text-[11px]">
            <span
              className="flex items-center gap-1.5 font-medium"
              style={{ color: "var(--text-primary)" }}
            >
              <Loader2 size={11} className="animate-spin" style={{ color: "var(--accent-text)" }} />
              {t(locale, "owner.progressLabel")}
            </span>
            <span className="num" style={{ color: "var(--text-muted)" }}>
              {t(locale, "owner.progressCount", {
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
                width: `${progressPct}%`,
                background: "var(--accent)",
                transition: "width 120ms ease",
              }}
            />
          </div>
        </div>
      )}

      {statusNotice && (
        <div
          role="status"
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

      <div className="flex flex-1 flex-col min-h-0 min-w-0">
        {!hasScanned && !scanning ? (
          <div className="flex flex-1 flex-col items-center justify-center gap-2 p-6 text-center">
            <Users size={24} style={{ color: "var(--accent-text)", opacity: 0.75 }} />
            <div className="text-xs max-w-md" style={{ color: "var(--text-secondary)" }}>
              {t(locale, "owner.emptyIdle")}
            </div>
          </div>
        ) : hasScanned && buckets.length === 0 && !scanning ? (
          <div className="py-8 text-center text-xs" style={{ color: "var(--text-muted)" }}>
            {t(locale, "owner.emptyDone")}
          </div>
        ) : (
          <>
            <div
              className="flex flex-col gap-3 p-3 overflow-y-auto"
              style={{ flex: selectedOwner ? "1 1 50%" : "1 1 100%" }}
            >
              {chartBuckets.length > 0 && (
                <div
                  className="flex flex-col gap-1.5 rounded p-2.5"
                  data-testid="owner-bar-chart"
                  style={{
                    background: "var(--bg-surface-alt)",
                    border: "1px solid var(--border-subtle)",
                  }}
                >
                  {chartBuckets.map((bucket, idx) => {
                    const widthPct =
                      maxChartBytes > 0
                        ? Math.max(
                            bucket.activeBytes > 0 ? 1 : 0,
                            (bucket.activeBytes / maxChartBytes) * 100,
                          )
                        : 0;
                    const isSelected = selectedOwner?.owner === bucket.owner;
                    return (
                      <button
                        key={bucket.owner}
                        type="button"
                        className="fluent-age-bar-row"
                        data-selected={isSelected}
                        onClick={() => selectOwner(bucket)}
                      >
                        <span
                          className="w-[170px] text-left font-mono text-[11px] font-semibold truncate shrink-0"
                          style={{ color: "var(--text-primary)" }}
                          title={bucket.owner}
                        >
                          {bucket.owner}
                        </span>
                        <div
                          className="flex-1 h-3.5 rounded overflow-hidden"
                          style={{ background: "var(--bar-track)" }}
                        >
                          <div
                            style={{
                              width: `${widthPct}%`,
                              height: "100%",
                              background: ownerColor(idx),
                              borderRadius: 2,
                              transition: "width 140ms ease",
                            }}
                          />
                        </div>
                        <span
                          className="num w-[84px] text-[11px] shrink-0"
                          style={{ color: "var(--text-primary)" }}
                        >
                          {formatBytes(bucket.activeBytes, unit)}
                        </span>
                        <span
                          className="num w-[52px] text-[11px] shrink-0"
                          style={{ color: "var(--text-muted)" }}
                        >
                          {formatPercent(bucket.percent)}
                        </span>
                      </button>
                    );
                  })}
                </div>
              )}

              <div
                className="rounded overflow-hidden"
                style={{ border: "1px solid var(--border-subtle)" }}
              >
                <div className="fluent-grid-header" role="row">
                  <div
                    role="columnheader"
                    className="fluent-grid-hcell"
                    style={{ width: 220 }}
                    onClick={() => handleSort("owner", "asc")}
                  >
                    <span>{t(locale, "owner.colOwner")}</span>
                    {renderSortArrow("owner")}
                  </div>
                  <div
                    role="columnheader"
                    className="fluent-grid-hcell"
                    data-align="right"
                    style={{ width: 110 }}
                    onClick={() => handleSort("size", "desc")}
                  >
                    <span>{t(locale, "col.size")}</span>
                    {renderSortArrow("size")}
                  </div>
                  <div
                    role="columnheader"
                    className="fluent-grid-hcell"
                    data-align="right"
                    style={{ width: 110 }}
                    onClick={() => handleSort("allocated", "desc")}
                  >
                    <span>{t(locale, "col.allocated")}</span>
                    {renderSortArrow("allocated")}
                  </div>
                  <div
                    role="columnheader"
                    className="fluent-grid-hcell"
                    data-align="right"
                    style={{ width: 85 }}
                    onClick={() => handleSort("percent", "desc")}
                  >
                    <span>{t(locale, "owner.colPercent")}</span>
                    {renderSortArrow("percent")}
                  </div>
                  <div
                    role="columnheader"
                    className="fluent-grid-hcell"
                    data-align="right"
                    style={{ width: 90 }}
                    onClick={() => handleSort("files", "desc")}
                  >
                    <span>{t(locale, "col.files")}</span>
                    {renderSortArrow("files")}
                  </div>
                </div>

                {sortedBuckets.map((bucket) => {
                  const isSelected = selectedOwner?.owner === bucket.owner;
                  const pctWidth = Math.min(100, Math.max(0, bucket.percent));
                  return (
                    <div
                      key={bucket.owner}
                      role="row"
                      data-testid={`owner-row-${bucket.owner}`}
                      data-selected={isSelected}
                      className="fluent-grid-row"
                      style={{ cursor: "pointer" }}
                      onClick={() => selectOwner(bucket)}
                    >
                      <div
                        className="tree-pct-bar"
                        aria-hidden="true"
                        style={{ width: `${pctWidth}%` }}
                      />
                      <div
                        role="cell"
                        className="fluent-grid-cell"
                        style={{ width: 220, fontFamily: "var(--font-mono)", fontWeight: 600 }}
                        title={bucket.owner}
                      >
                        <span className="fluent-grid-cell-text">{bucket.owner}</span>
                      </div>
                      <div
                        role="cell"
                        className="fluent-grid-cell"
                        data-align="right"
                        style={{
                          width: 110,
                          fontWeight: sizeMode === "logical" ? 600 : 400,
                        }}
                      >
                        {formatBytes(bucket.logicalSize, unit)}
                      </div>
                      <div
                        role="cell"
                        className="fluent-grid-cell"
                        data-align="right"
                        style={{
                          width: 110,
                          fontWeight: sizeMode === "allocated" ? 600 : 400,
                          color: "var(--text-secondary)",
                        }}
                      >
                        {formatBytes(bucket.allocatedSize, unit)}
                      </div>
                      <div
                        role="cell"
                        className="fluent-grid-cell"
                        data-align="right"
                        style={{ width: 85, color: "var(--text-secondary)" }}
                      >
                        {formatPercent(bucket.percent)}
                      </div>
                      <div
                        role="cell"
                        className="fluent-grid-cell"
                        data-align="right"
                        style={{ width: 90, color: "var(--text-secondary)" }}
                      >
                        {formatCount(bucket.fileCount)}
                      </div>
                    </div>
                  );
                })}
              </div>
            </div>

            {selectedOwner && (
              <div className="flex flex-1 min-h-0 min-w-0" style={{ flex: "1 1 50%" }}>
                <DrilldownFileGrid
                  tabId={tabId}
                  scanId={scanId}
                  rootId={rootId}
                  title={t(locale, "owner.drillTitle", { owner: selectedOwner.owner })}
                  rows={drillRows}
                  total={drillTotal}
                  loading={drillLoading}
                  sortBy={drillSortBy}
                  sortDir={drillSortDir}
                  onSortChange={(col, dir) => {
                    setDrillSortBy(col);
                    setDrillSortDir(dir);
                  }}
                  onLoadMore={() => {
                    if (selectedOwner) {
                      void loadDrillPage(
                        selectedOwner,
                        drillRows.length,
                        true,
                        drillGenRef.current,
                      );
                    }
                  }}
                  onClose={() => {
                    setSelectedOwnerState(null);
                    setDrillRows([]);
                    setDrillTotal(0);
                  }}
                />
              </div>
            )}
          </>
        )}
      </div>
    </div>
  );
}
