import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { Clock, Loader2 } from "lucide-react";
import { formatBytes, formatCount, formatPercent } from "../../lib/format";
import { t } from "../../lib/i18n";
import { getAgeDistribution, searchNodes } from "../../lib/ipc";
import { useAppStore } from "../../store/appStore";
import type { AgeBucketDto, DateField, NodeRowDto, SortColumn, SortDir } from "../../types/api";
import { DrilldownFileGrid } from "./DrilldownFileGrid";

export interface AgeTabProps {
  tabId: string;
  scanId: string;
  scopeNodeId: number;
  rootId?: number;
}

const DATE_FIELDS: Array<{ field: DateField; labelKey: string }> = [
  { field: "modified", labelKey: "age.modified" },
  { field: "created", labelKey: "age.created" },
  { field: "accessed", labelKey: "age.accessed" },
];

const SECS_PER_DAY = 86_400;
const PAGE_SIZE = 500;

function bucketColor(index: number): string {
  const colors = [
    "#10b981",
    "#34d399",
    "#3b82f6",
    "#6366f1",
    "#8b5cf6",
    "#f59e0b",
    "#f97316",
    "#ef4444",
  ];
  return colors[index % colors.length];
}

export function AgeTab({ tabId, scanId, scopeNodeId, rootId = 0 }: AgeTabProps) {
  const locale = useAppStore((s) => s.locale);
  const sizeMode = useAppStore((s) => s.sizeMode);
  const unit = useAppStore((s) => s.unit);
  const dataVersion = useAppStore(
    (s) => s.tabs.find((tab) => tab.id === tabId)?.dataVersion ?? 0,
  );

  const [dateField, setDateField] = useState<DateField>("modified");
  const [buckets, setBuckets] = useState<AgeBucketDto[]>([]);
  const [loading, setLoading] = useState(false);

  const [selectedBucket, setSelectedBucket] = useState<AgeBucketDto | null>(null);
  const [drillRows, setDrillRows] = useState<NodeRowDto[]>([]);
  const [drillTotal, setDrillTotal] = useState(0);
  const [drillLoading, setDrillLoading] = useState(false);
  const [drillSortBy, setDrillSortBy] = useState<SortColumn>("size");
  const [drillSortDir, setDrillSortDir] = useState<SortDir>("desc");

  const distGenRef = useRef(0);
  const drillGenRef = useRef(0);

  useEffect(() => {
    const gen = ++distGenRef.current;
    setLoading(true);
    getAgeDistribution({ scanId, scopeNodeId, dateField, sizeMode })
      .then((res) => {
        if (gen !== distGenRef.current) return;
        setBuckets(res);
      })
      .catch((err) => {
        if (gen === distGenRef.current) {
          useAppStore.getState().setToastError(String(err));
        }
      })
      .finally(() => {
        if (gen === distGenRef.current) {
          setLoading(false);
        }
      });
  }, [scanId, scopeNodeId, dateField, sizeMode, dataVersion]);

  useEffect(() => {
    setSelectedBucket(null);
    setDrillRows([]);
    setDrillTotal(0);
  }, [scanId, scopeNodeId, dateField]);

  const loadDrillPage = useCallback(
    async (bucket: AgeBucketDto, offset: number, append: boolean, gen: number) => {
      setDrillLoading(true);
      try {
        const nowSecs = Math.floor(Date.now() / 1000);
        const minDateSecs =
          bucket.maxDays !== null ? nowSecs - bucket.maxDays * SECS_PER_DAY + 1 : undefined;
        const maxDateSecs =
          bucket.minDays > 0 ? nowSecs - bucket.minDays * SECS_PER_DAY : undefined;

        const page = await searchNodes({
          scanId,
          scopeNodeId,
          preset: "custom",
          searchSpec: {
            dateField,
            minDateSecs,
            maxDateSecs,
            filesOnly: true,
          },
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
    [scanId, scopeNodeId, dateField, drillSortBy, drillSortDir, sizeMode],
  );

  useEffect(() => {
    if (!selectedBucket) return;
    const gen = ++drillGenRef.current;
    void loadDrillPage(selectedBucket, 0, false, gen);
  }, [selectedBucket, loadDrillPage, dataVersion]);

  const maxBucketBytes = useMemo(
    () => buckets.reduce((max, b) => (b.bytes > max ? b.bytes : max), 0),
    [buckets],
  );

  const activeFieldLabel =
    t(locale, DATE_FIELDS.find((d) => d.field === dateField)?.labelKey ?? "age.modified");

  return (
    <div className="flex flex-1 flex-col min-h-0 min-w-0">
      <div className="fluent-pane-bar">
        <Clock size={12} style={{ color: "var(--accent-text)" }} />
        <span style={{ color: "var(--text-secondary)" }}>{t(locale, "age.dateField")}:</span>
        <div className="fluent-segmented" role="group" aria-label={t(locale, "age.dateField")}>
          {DATE_FIELDS.map(({ field, labelKey }) => (
            <button
              key={field}
              type="button"
              className="fluent-segmented-item"
              data-active={dateField === field}
              aria-pressed={dateField === field}
              onClick={() => setDateField(field)}
            >
              {t(locale, labelKey)}
            </button>
          ))}
        </div>

        <span className="ml-auto flex items-center gap-2 text-[11px]" style={{ color: "var(--text-muted)" }}>
          {loading && <Loader2 size={12} className="animate-spin" />}
          <span>{t(locale, "age.drillHint")}</span>
        </span>
      </div>

      <div className="flex flex-1 flex-col min-h-0 min-w-0">
        <div
          className="flex flex-col gap-3 p-3 overflow-y-auto"
          style={{ flex: selectedBucket ? "1 1 50%" : "1 1 100%" }}
        >
          {buckets.length === 0 && !loading ? (
            <div className="py-8 text-center text-xs" style={{ color: "var(--text-muted)" }}>
              {t(locale, "age.empty")}
            </div>
          ) : (
            <>
              <div
                className="flex flex-col gap-1.5 rounded p-2.5"
                style={{
                  background: "var(--bg-surface-alt)",
                  border: "1px solid var(--border-subtle)",
                }}
              >
                {buckets.map((bucket, idx) => {
                  const widthPct =
                    maxBucketBytes > 0 ? Math.max(bucket.bytes > 0 ? 1 : 0, (bucket.bytes / maxBucketBytes) * 100) : 0;
                  const isSelected = selectedBucket?.label === bucket.label;
                  return (
                    <button
                      key={bucket.label}
                      type="button"
                      className="fluent-age-bar-row"
                      data-selected={isSelected}
                      onClick={() => setSelectedBucket(bucket)}
                    >
                      <span
                        className="w-[56px] text-left font-mono text-[11px] font-semibold shrink-0"
                        style={{ color: "var(--text-primary)" }}
                      >
                        {bucket.label}
                      </span>
                      <div
                        className="flex-1 h-3.5 rounded overflow-hidden"
                        style={{ background: "var(--bar-track)" }}
                      >
                        <div
                          style={{
                            width: `${widthPct}%`,
                            height: "100%",
                            background: bucketColor(idx),
                            borderRadius: 2,
                            transition: "width 140ms ease",
                          }}
                        />
                      </div>
                      <span
                        className="num w-[84px] text-[11px] shrink-0"
                        style={{ color: "var(--text-primary)" }}
                      >
                        {formatBytes(bucket.bytes, unit)}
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

              <div
                className="rounded overflow-hidden"
                style={{ border: "1px solid var(--border-subtle)" }}
              >
                <div className="fluent-grid-header" role="row">
                  <div role="columnheader" className="fluent-grid-hcell" style={{ width: 120 }}>
                    {t(locale, "age.colBucket")}
                  </div>
                  <div
                    role="columnheader"
                    className="fluent-grid-hcell"
                    data-align="right"
                    style={{ width: 130 }}
                  >
                    {sizeMode === "allocated" ? t(locale, "col.allocated") : t(locale, "col.size")}
                  </div>
                  <div
                    role="columnheader"
                    className="fluent-grid-hcell"
                    data-align="right"
                    style={{ width: 100 }}
                  >
                    {t(locale, "age.colPercent")}
                  </div>
                  <div
                    role="columnheader"
                    className="fluent-grid-hcell"
                    data-align="right"
                    style={{ width: 110 }}
                  >
                    {t(locale, "col.files")}
                  </div>
                </div>

                {buckets.map((bucket, idx) => {
                  const isSelected = selectedBucket?.label === bucket.label;
                  const pctWidth = Math.min(100, Math.max(0, bucket.percent));
                  return (
                    <div
                      key={bucket.label}
                      role="row"
                      data-testid={`age-bucket-row-${bucket.label}`}
                      data-selected={isSelected}
                      className="fluent-grid-row"
                      style={{ cursor: "pointer" }}
                      onClick={() => setSelectedBucket(bucket)}
                    >
                      <div
                        className="tree-pct-bar"
                        aria-hidden="true"
                        style={{ width: `${pctWidth}%` }}
                      />
                      <div
                        role="cell"
                        className="fluent-grid-cell gap-2"
                        style={{ width: 120, fontFamily: "var(--font-mono)", fontWeight: 600 }}
                      >
                        <span
                          style={{
                            width: 8,
                            height: 8,
                            borderRadius: 2,
                            background: bucketColor(idx),
                            flexShrink: 0,
                          }}
                        />
                        {bucket.label}
                      </div>
                      <div
                        role="cell"
                        className="fluent-grid-cell"
                        data-align="right"
                        style={{ width: 130, fontWeight: 600 }}
                      >
                        {formatBytes(bucket.bytes, unit)}
                      </div>
                      <div
                        role="cell"
                        className="fluent-grid-cell"
                        data-align="right"
                        style={{ width: 100, color: "var(--text-secondary)" }}
                      >
                        {formatPercent(bucket.percent)}
                      </div>
                      <div
                        role="cell"
                        className="fluent-grid-cell"
                        data-align="right"
                        style={{ width: 110, color: "var(--text-secondary)" }}
                      >
                        {formatCount(bucket.fileCount)}
                      </div>
                    </div>
                  );
                })}
              </div>
            </>
          )}
        </div>

        {selectedBucket && (
          <div className="flex flex-1 min-h-0 min-w-0" style={{ flex: "1 1 50%" }}>
            <DrilldownFileGrid
              tabId={tabId}
              scanId={scanId}
              rootId={rootId}
              title={t(locale, "age.drillTitle", {
                bucket: selectedBucket.label,
                field: activeFieldLabel,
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
                if (selectedBucket) {
                  void loadDrillPage(selectedBucket, drillRows.length, true, drillGenRef.current);
                }
              }}
              onClose={() => {
                setSelectedBucket(null);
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
