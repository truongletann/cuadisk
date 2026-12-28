import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { ArrowDown, ArrowUp, Loader2 } from "lucide-react";
import { formatBytes, formatCount, formatPercent } from "../../lib/format";
import { t } from "../../lib/i18n";
import { getExtensionsSummary, getFileView } from "../../lib/ipc";
import { useAppStore } from "../../store/appStore";
import type { ExtensionBucketDto, NodeRowDto, SortColumn, SortDir } from "../../types/api";
import { getExtensionGroupColor } from "./ChartsTab";
import { DrilldownFileGrid } from "./DrilldownFileGrid";

export interface ExtensionsTabProps {
  tabId: string;
  scanId: string;
  scopeNodeId: number;
  rootId?: number;
}

type ExtSortKey = "extension" | "group" | "size" | "allocated" | "percent" | "files";

const PAGE_SIZE = 500;

export function ExtensionsTab({ tabId, scanId, scopeNodeId, rootId = 0 }: ExtensionsTabProps) {
  const locale = useAppStore((s) => s.locale);
  const sizeMode = useAppStore((s) => s.sizeMode);
  const unit = useAppStore((s) => s.unit);
  const dataVersion = useAppStore(
    (s) => s.tabs.find((tab) => tab.id === tabId)?.dataVersion ?? 0,
  );

  const [buckets, setBuckets] = useState<ExtensionBucketDto[]>([]);
  const [loading, setLoading] = useState(false);
  const [groupFilter, setGroupFilter] = useState<string | null>(null);
  const [sortKey, setSortKey] = useState<ExtSortKey>("size");
  const [sortDir, setSortDir] = useState<SortDir>("desc");

  const [selectedExt, setSelectedExt] = useState<string | null>(null);
  const [drillRows, setDrillRows] = useState<NodeRowDto[]>([]);
  const [drillTotal, setDrillTotal] = useState(0);
  const [drillLoading, setDrillLoading] = useState(false);
  const [drillSortBy, setDrillSortBy] = useState<SortColumn>("size");
  const [drillSortDir, setDrillSortDir] = useState<SortDir>("desc");

  const summaryGenRef = useRef(0);
  const drillGenRef = useRef(0);

  useEffect(() => {
    const gen = ++summaryGenRef.current;
    setLoading(true);
    getExtensionsSummary({ scanId, scopeNodeId, sizeMode })
      .then((res) => {
        if (gen !== summaryGenRef.current) return;
        setBuckets(res);
      })
      .catch((err) => {
        if (gen === summaryGenRef.current) {
          useAppStore.getState().setToastError(String(err));
        }
      })
      .finally(() => {
        if (gen === summaryGenRef.current) {
          setLoading(false);
        }
      });
  }, [scanId, scopeNodeId, sizeMode, dataVersion]);

  useEffect(() => {
    setSelectedExt(null);
    setDrillRows([]);
    setDrillTotal(0);
  }, [scanId, scopeNodeId]);

  const loadDrillPage = useCallback(
    async (ext: string, offset: number, append: boolean, gen: number) => {
      setDrillLoading(true);
      try {
        const query = ext ? `*.${ext}` : "-*.*";
        const page = await getFileView({
          scanId,
          scopeNodeId,
          query,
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
    [scanId, scopeNodeId, drillSortBy, drillSortDir, sizeMode],
  );

  useEffect(() => {
    if (selectedExt === null) return;
    const gen = ++drillGenRef.current;
    void loadDrillPage(selectedExt, 0, false, gen);
  }, [selectedExt, loadDrillPage, dataVersion]);

  const groupSummaries = useMemo(() => {
    const map = new Map<string, { group: string; bytes: number; files: number; percent: number }>();
    for (const b of buckets) {
      const existing = map.get(b.extensionGroup);
      if (existing) {
        existing.bytes += b.bytes;
        existing.files += b.fileCount;
        existing.percent += b.percent;
      } else {
        map.set(b.extensionGroup, {
          group: b.extensionGroup,
          bytes: b.bytes,
          files: b.fileCount,
          percent: b.percent,
        });
      }
    }
    return Array.from(map.values()).sort((a, b) => b.bytes - a.bytes);
  }, [buckets]);

  const sortedBuckets = useMemo(() => {
    const filtered = groupFilter
      ? buckets.filter((b) => b.extensionGroup === groupFilter)
      : buckets;
    const mult = sortDir === "asc" ? 1 : -1;
    return [...filtered].sort((a, b) => {
      switch (sortKey) {
        case "extension":
          return mult * a.extension.localeCompare(b.extension);
        case "group":
          return mult * a.extensionGroup.localeCompare(b.extensionGroup);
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
  }, [buckets, groupFilter, sortKey, sortDir]);

  const handleSort = (key: ExtSortKey, defaultDir: SortDir) => {
    if (sortKey === key) {
      setSortDir((d) => (d === "asc" ? "desc" : "asc"));
    } else {
      setSortKey(key);
      setSortDir(defaultDir);
    }
  };

  const renderSortArrow = (key: ExtSortKey) => {
    if (sortKey !== key) return null;
    return sortDir === "asc" ? <ArrowUp size={10} /> : <ArrowDown size={10} />;
  };

  return (
    <div className="flex flex-1 flex-col min-h-0 min-w-0">
      <div
        className="flex flex-col gap-2 px-3 py-2 shrink-0"
        data-testid="ext-group-summary"
        style={{
          background: "var(--bg-surface-alt)",
          borderBottom: "1px solid var(--border-subtle)",
        }}
      >
        <div
          className="flex h-2.5 w-full overflow-hidden rounded"
          style={{ background: "var(--bar-track)" }}
        >
          {groupSummaries.map((g) => (
            <div
              key={g.group}
              title={`${t(locale, `ext.group.${g.group}`)}: ${formatBytes(g.bytes, unit)} (${formatPercent(g.percent)})`}
              style={{
                width: `${Math.max(0.5, g.percent)}%`,
                background: getExtensionGroupColor(g.group),
                opacity: groupFilter && groupFilter !== g.group ? 0.35 : 1,
                cursor: "pointer",
              }}
              onClick={() => setGroupFilter((prev) => (prev === g.group ? null : g.group))}
            />
          ))}
        </div>

        <div className="flex items-center gap-1.5 flex-wrap">
          <button
            type="button"
            className="fluent-chip"
            data-active={groupFilter === null}
            onClick={() => setGroupFilter(null)}
          >
            {t(locale, "ext.allGroups")}
          </button>
          {groupSummaries.map((g) => (
            <button
              key={g.group}
              type="button"
              className="fluent-chip gap-1.5"
              data-active={groupFilter === g.group}
              onClick={() => setGroupFilter((prev) => (prev === g.group ? null : g.group))}
            >
              <span
                style={{
                  width: 8,
                  height: 8,
                  borderRadius: 2,
                  background: getExtensionGroupColor(g.group),
                }}
              />
              <span>{t(locale, `ext.group.${g.group}`)}</span>
              <span className="num" style={{ color: "var(--text-muted)" }}>
                {formatBytes(g.bytes, unit)}
              </span>
            </button>
          ))}
          <span className="ml-auto flex items-center gap-2 text-[11px]" style={{ color: "var(--text-muted)" }}>
            {loading && <Loader2 size={12} className="animate-spin" />}
            <span>{t(locale, "ext.drillHint")}</span>
          </span>
        </div>
      </div>

      <div className="flex flex-1 flex-col min-h-0 min-w-0">
        <div
          className="fluent-grid-wrap"
          style={{ flex: selectedExt !== null ? "1 1 50%" : "1 1 100%" }}
        >
          <div className="fluent-grid-scroll">
            <div style={{ minWidth: 620 }}>
              <div className="fluent-grid-header" role="row">
                <div
                  role="columnheader"
                  className="fluent-grid-hcell"
                  style={{ width: 130 }}
                  onClick={() => handleSort("extension", "asc")}
                >
                  <span>{t(locale, "ext.colExtension")}</span>
                  {renderSortArrow("extension")}
                </div>
                <div
                  role="columnheader"
                  className="fluent-grid-hcell"
                  style={{ width: 120 }}
                  onClick={() => handleSort("group", "asc")}
                >
                  <span>{t(locale, "ext.colGroup")}</span>
                  {renderSortArrow("group")}
                </div>
                <div
                  role="columnheader"
                  className="fluent-grid-hcell"
                  data-align="right"
                  style={{ width: 105 }}
                  onClick={() => handleSort("size", "desc")}
                >
                  <span>{t(locale, "col.size")}</span>
                  {renderSortArrow("size")}
                </div>
                <div
                  role="columnheader"
                  className="fluent-grid-hcell"
                  data-align="right"
                  style={{ width: 105 }}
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
                  <span>{t(locale, "ext.colPercent")}</span>
                  {renderSortArrow("percent")}
                </div>
                <div
                  role="columnheader"
                  className="fluent-grid-hcell"
                  data-align="right"
                  style={{ width: 85 }}
                  onClick={() => handleSort("files", "desc")}
                >
                  <span>{t(locale, "col.files")}</span>
                  {renderSortArrow("files")}
                </div>
              </div>

              {sortedBuckets.length === 0 && !loading ? (
                <div
                  className="px-4 py-8 text-center text-xs"
                  style={{ color: "var(--text-muted)" }}
                >
                  {t(locale, "ext.empty")}
                </div>
              ) : (
                sortedBuckets.map((bucket) => {
                  const isSelected = selectedExt === bucket.extension;
                  const pctWidth = Math.min(100, Math.max(0, bucket.percent));
                  const label = bucket.extension
                    ? `.${bucket.extension}`
                    : t(locale, "ext.noExtension");
                  return (
                    <div
                      key={bucket.extension || "__noext__"}
                      role="row"
                      data-selected={isSelected}
                      className="fluent-grid-row"
                      style={{ cursor: "pointer" }}
                      onClick={() => setSelectedExt(bucket.extension)}
                    >
                      <div
                        className="tree-pct-bar"
                        aria-hidden="true"
                        style={{ width: `${pctWidth}%` }}
                      />
                      <div
                        role="cell"
                        className="fluent-grid-cell"
                        style={{ width: 130, fontFamily: "var(--font-mono)", fontWeight: 600 }}
                      >
                        {label}
                      </div>
                      <div role="cell" className="fluent-grid-cell gap-1.5" style={{ width: 120 }}>
                        <span
                          style={{
                            width: 8,
                            height: 8,
                            borderRadius: 2,
                            background: getExtensionGroupColor(bucket.extensionGroup),
                            flexShrink: 0,
                          }}
                        />
                        <span>{t(locale, `ext.group.${bucket.extensionGroup}`)}</span>
                      </div>
                      <div
                        role="cell"
                        className="fluent-grid-cell"
                        data-align="right"
                        style={{
                          width: 105,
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
                          width: 105,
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
                        style={{ width: 85, color: "var(--text-secondary)" }}
                      >
                        {formatCount(bucket.fileCount)}
                      </div>
                    </div>
                  );
                })
              )}
            </div>
          </div>
        </div>

        {selectedExt !== null && (
          <div className="flex flex-1 min-h-0 min-w-0" style={{ flex: "1 1 50%" }}>
            <DrilldownFileGrid
              tabId={tabId}
              scanId={scanId}
              rootId={rootId}
              title={t(locale, "ext.drillTitle", {
                ext: selectedExt ? `*.${selectedExt}` : t(locale, "ext.noExtension"),
              })}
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
                if (selectedExt !== null) {
                  void loadDrillPage(selectedExt, drillRows.length, true, drillGenRef.current);
                }
              }}
              onClose={() => {
                setSelectedExt(null);
                setDrillRows([]);
                setDrillTotal(0);
              }}
            />
          </div>
        )}
      </div>
    </div>
  );
}
