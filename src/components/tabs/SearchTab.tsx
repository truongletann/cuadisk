import { useCallback, useEffect, useId, useMemo, useRef, useState } from "react";
import type { KeyboardEvent as ReactKeyboardEvent, MouseEvent as ReactMouseEvent } from "react";
import { useVirtualizer } from "@tanstack/react-virtual";
import {
  Archive,
  ArrowDown,
  ArrowUp,
  Copy,
  File,
  Folder,
  FolderInput,
  Loader2,
  RotateCcw,
  Search,
  SlidersHorizontal,
  Trash2,
} from "lucide-react";
import {
  buildToolbarFilterSpec,
  parseByteSize,
  type NodeKindFilter,
  type SizeUnitOption,
} from "../../lib/filter";
import { formatBytes, formatCount, formatDate, formatPercent } from "../../lib/format";
import { t } from "../../lib/i18n";
import { searchNodes } from "../../lib/ipc";
import { useAppStore } from "../../store/appStore";
import {
  NODE_FLAGS,
  type DateField,
  type FilterSpec,
  type NodeRowDto,
  type SearchPreset,
  type SortColumn,
  type SortDir,
} from "../../types/api";
import { BulkOpsModal } from "../BulkOpsModal";
import { ConfirmDeleteModal, ContextMenu, useNodeOperations } from "../ContextMenu";
import {
  ROW_HEIGHT,
  computeMultiSelect,
  isEditableTarget,
  observeViewportRect,
  startColumnResize,
  sumSelectedBytes,
} from "../gridHelpers";

export interface SearchTabProps {
  tabId: string;
  scanId: string;
  scopeNodeId: number;
  rootId?: number;
}

interface ColDef {
  key: SortColumn;
  labelKey: string;
  defaultWidth: number;
  minWidth: number;
  align: "left" | "right";
}

const COLUMNS: ColDef[] = [
  { key: "name", labelKey: "col.name", defaultWidth: 200, minWidth: 110, align: "left" },
  { key: "path", labelKey: "col.path", defaultWidth: 280, minWidth: 140, align: "left" },
  { key: "extension", labelKey: "col.extension", defaultWidth: 64, minWidth: 48, align: "left" },
  { key: "size", labelKey: "col.size", defaultWidth: 90, minWidth: 68, align: "right" },
  { key: "allocated", labelKey: "col.allocated", defaultWidth: 90, minWidth: 68, align: "right" },
  { key: "percent", labelKey: "col.percent", defaultWidth: 68, minWidth: 50, align: "right" },
  { key: "modified", labelKey: "col.modified", defaultWidth: 124, minWidth: 94, align: "left" },
  { key: "attributes", labelKey: "col.attributes", defaultWidth: 68, minWidth: 50, align: "left" },
];

const PRESETS: Array<{ id: SearchPreset; labelKey: string }> = [
  { id: "largest", labelKey: "search.preset.largest" },
  { id: "oldest", labelKey: "search.preset.oldest" },
  { id: "temp", labelKey: "search.preset.temp" },
  { id: "custom", labelKey: "search.preset.custom" },
];

const ATTR_OPTIONS: Array<{ flag: number; labelKey: string }> = [
  { flag: NODE_FLAGS.HIDDEN, labelKey: "search.attr.hidden" },
  { flag: NODE_FLAGS.SYSTEM, labelKey: "search.attr.system" },
  { flag: NODE_FLAGS.COMPRESSED, labelKey: "search.attr.compressed" },
  { flag: NODE_FLAGS.SPARSE, labelKey: "search.attr.sparse" },
  { flag: NODE_FLAGS.READONLY, labelKey: "search.attr.readonly" },
];

const PAGE_SIZE = 500;
const SECS_PER_DAY = 86_400;

interface SearchQueryParams {
  preset: SearchPreset;
  spec: FilterSpec;
  sortBy: SortColumn;
  sortDir: SortDir;
}

export function SearchTab({ tabId, scanId, scopeNodeId, rootId = 0 }: SearchTabProps) {
  const locale = useAppStore((s) => s.locale);
  const platform = useAppStore((s) => s.platform);
  const sizeMode = useAppStore((s) => s.sizeMode);
  const unit = useAppStore((s) => s.unit);
  const density = useAppStore((s) => s.density);
  const rowHeight = density === "comfortable" ? 34 : ROW_HEIGHT;
  const tabMeta = useAppStore((s) => s.tabs.find((tab) => tab.id === tabId) ?? null);
  const dataVersion = tabMeta?.dataVersion ?? 0;
  const isSshTab = Boolean(tabMeta && (tabMeta.mode === "ssh" || tabMeta.isSsh));
  const isSshLocked = isSshTab && Boolean(tabMeta?.sshReadOnly ?? true);
  const isSnapshotTab = Boolean(tabMeta?.isSnapshot);
  const trashLabel =
    platform.trashName === "Trash"
      ? t(locale, "ctx.moveToTrash")
      : t(locale, "ctx.recycleBin");

  const globInputId = useId();
  const regexInputId = useId();
  const minSizeInputId = useId();
  const maxSizeInputId = useId();
  const dateFieldId = useId();
  const minAgeInputId = useId();
  const maxAgeInputId = useId();

  const [preset, setPreset] = useState<SearchPreset>("largest");
  const [builderOpen, setBuilderOpen] = useState(false);

  const [globsText, setGlobsText] = useState("");
  const [regexText, setRegexText] = useState("");
  const [minSizeText, setMinSizeText] = useState("");
  const [minSizeUnit, setMinSizeUnit] = useState<SizeUnitOption>("mb");
  const [maxSizeText, setMaxSizeText] = useState("");
  const [maxSizeUnit, setMaxSizeUnit] = useState<SizeUnitOption>("mb");
  const [dateField, setDateField] = useState<DateField>("modified");
  const [minAgeDays, setMinAgeDays] = useState("");
  const [maxAgeDays, setMaxAgeDays] = useState("");
  const [kindFilter, setKindFilter] = useState<NodeKindFilter>("all");
  const [requiredFlagsMask, setRequiredFlagsMask] = useState(0);

  const [committed, setCommitted] = useState<SearchQueryParams>({
    preset: "largest",
    spec: {},
    sortBy: "size",
    sortDir: "desc",
  });

  const [rows, setRows] = useState<NodeRowDto[]>([]);
  const [total, setTotal] = useState(0);
  const [loading, setLoading] = useState(false);
  const [selectedIds, setSelectedIds] = useState<number[]>([]);
  const [colWidths, setColWidths] = useState<Record<string, number>>(() => {
    const initial: Record<string, number> = {};
    for (const col of COLUMNS) initial[col.key] = col.defaultWidth;
    return initial;
  });

  const scrollRef = useRef<HTMLDivElement | null>(null);
  const anchorRef = useRef<number | null>(null);
  const fetchGenRef = useRef(0);

  const ops = useNodeOperations({
    tabId,
    scanId,
    rootId,
    onAfterDelete: () => {
      setSelectedIds([]);
      anchorRef.current = null;
    },
  });

  const buildCurrentSpec = useCallback((): FilterSpec => {
    const base = buildToolbarFilterSpec({
      text: globsText,
      regex: regexText,
      minSizeText,
      minSizeUnit,
      kindFilter,
    });
    const maxSize = parseByteSize(maxSizeText, maxSizeUnit);
    const nowSecs = Math.floor(Date.now() / 1000);
    const minAge = minAgeDays.trim() ? Number(minAgeDays.trim()) : null;
    const maxAge = maxAgeDays.trim() ? Number(maxAgeDays.trim()) : null;
    const maxDateSecs =
      minAge !== null && Number.isFinite(minAge) && minAge >= 0
        ? nowSecs - Math.round(minAge * SECS_PER_DAY)
        : null;
    const minDateSecs =
      maxAge !== null && Number.isFinite(maxAge) && maxAge >= 0
        ? nowSecs - Math.round(maxAge * SECS_PER_DAY)
        : null;

    return {
      ...base,
      maxSize,
      dateField,
      minDateSecs,
      maxDateSecs,
      requiredFlags: requiredFlagsMask > 0 ? requiredFlagsMask : undefined,
    };
  }, [
    globsText,
    regexText,
    minSizeText,
    minSizeUnit,
    maxSizeText,
    maxSizeUnit,
    dateField,
    minAgeDays,
    maxAgeDays,
    kindFilter,
    requiredFlagsMask,
  ]);

  const loadPage = useCallback(
    async (offset: number, append: boolean, gen: number) => {
      setLoading(true);
      try {
        const page = await searchNodes({
          scanId,
          scopeNodeId,
          preset: committed.preset,
          searchSpec: committed.spec,
          sortBy: committed.sortBy,
          sortDir: committed.sortDir,
          sizeMode,
          offset,
          limit: PAGE_SIZE,
        });
        if (gen !== fetchGenRef.current) return;
        setRows((prev) => (append ? [...prev, ...page.items] : page.items));
        setTotal(page.total);
      } catch (err) {
        if (gen === fetchGenRef.current) {
          useAppStore.getState().setToastError(String(err));
        }
      } finally {
        if (gen === fetchGenRef.current) {
          setLoading(false);
        }
      }
    },
    [scanId, scopeNodeId, committed, sizeMode],
  );

  useEffect(() => {
    setSelectedIds([]);
    anchorRef.current = null;
  }, [scanId, scopeNodeId, committed]);

  useEffect(() => {
    const gen = ++fetchGenRef.current;
    void loadPage(0, false, gen);
  }, [loadPage, dataVersion]);

  useEffect(() => {
    if (selectedIds.length === 0) return;
    useAppStore
      .getState()
      .setSelection(tabId, selectedIds, sumSelectedBytes(rows, selectedIds, sizeMode));
  }, [sizeMode, rows, selectedIds, tabId]);

  const selectedSet = useMemo(() => new Set(selectedIds), [selectedIds]);
  const selectedRows = useMemo(
    () => rows.filter((row) => selectedSet.has(row.nodeId)),
    [rows, selectedSet],
  );

  const applySelection = useCallback(
    (nextIds: number[]) => {
      setSelectedIds(nextIds);
      useAppStore
        .getState()
        .setSelection(tabId, nextIds, sumSelectedBytes(rows, nextIds, sizeMode));
    },
    [rows, sizeMode, tabId],
  );

  const handleSelectPreset = (nextPreset: SearchPreset) => {
    setPreset(nextPreset);
    if (nextPreset === "custom") {
      setBuilderOpen(true);
    }
    const nextSortBy: SortColumn =
      nextPreset === "oldest"
        ? dateField === "created"
          ? "created"
          : dateField === "accessed"
            ? "accessed"
            : "modified"
        : nextPreset === "largest" || nextPreset === "temp"
          ? "size"
          : committed.sortBy;
    const nextSortDir: SortDir = nextPreset === "oldest" ? "asc" : "desc";
    setCommitted({
      preset: nextPreset,
      spec: buildCurrentSpec(),
      sortBy: nextSortBy,
      sortDir: nextSortDir,
    });
  };

  const handleRunSearch = () => {
    setCommitted((prev) => ({
      ...prev,
      preset,
      spec: buildCurrentSpec(),
    }));
  };

  const handleResetFilters = () => {
    setGlobsText("");
    setRegexText("");
    setMinSizeText("");
    setMinSizeUnit("mb");
    setMaxSizeText("");
    setMaxSizeUnit("mb");
    setDateField("modified");
    setMinAgeDays("");
    setMaxAgeDays("");
    setKindFilter("all");
    setRequiredFlagsMask(0);
    setCommitted((prev) => ({
      ...prev,
      preset,
      spec: {},
    }));
  };

  const handleSort = (col: ColDef) => {
    setCommitted((prev) => {
      if (prev.sortBy === col.key) {
        return { ...prev, sortDir: prev.sortDir === "asc" ? "desc" : "asc" };
      }
      return {
        ...prev,
        sortBy: col.key,
        sortDir: col.align === "right" ? "desc" : "asc",
      };
    });
  };

  const handleRowClick = (event: ReactMouseEvent, index: number) => {
    const { nextIds, nextAnchor } = computeMultiSelect(
      event,
      index,
      rows,
      selectedIds,
      anchorRef.current,
    );
    anchorRef.current = nextAnchor;
    applySelection(nextIds);
  };

  const handleKeyDown = (event: ReactKeyboardEvent<HTMLDivElement>) => {
    if (isEditableTarget(event.target)) return;

    if ((event.ctrlKey || event.metaKey) && event.key.toLowerCase() === "a") {
      event.preventDefault();
      applySelection(rows.map((r) => r.nodeId));
      return;
    }

    if (event.key === "Delete" && selectedRows.length > 0) {
      event.preventDefault();
      if (event.shiftKey) {
        ops.requestPermanentDelete(selectedRows);
      } else {
        ops.requestRecycleBin(selectedRows);
      }
      return;
    }

    if (event.key === "ArrowDown" || event.key === "ArrowUp") {
      if (rows.length === 0) return;
      event.preventDefault();
      const currentIdx = anchorRef.current ?? -1;
      const nextIdx =
        event.key === "ArrowDown"
          ? Math.min(rows.length - 1, currentIdx + 1)
          : Math.max(0, currentIdx <= 0 ? 0 : currentIdx - 1);
      anchorRef.current = nextIdx;
      applySelection([rows[nextIdx].nodeId]);
      virtualizer.scrollToIndex(nextIdx);
    }
  };

  const virtualizer = useVirtualizer({
    count: rows.length,
    getScrollElement: () => scrollRef.current,
    estimateSize: () => rowHeight,
    overscan: 10,
    initialRect: { width: 900, height: 540 },
    observeElementRect: observeViewportRect,
  });

  useEffect(() => {
    virtualizer.measure();
  }, [rowHeight, virtualizer]);

  const totalWidth = useMemo(
    () => COLUMNS.reduce((acc, col) => acc + (colWidths[col.key] ?? col.defaultWidth), 0),
    [colWidths],
  );
  const remaining = Math.max(0, total - rows.length);
  const showBuilder = builderOpen || preset === "custom";
  const selectedTotalBytes = useMemo(
    () => sumSelectedBytes(rows, selectedIds, sizeMode),
    [rows, selectedIds, sizeMode],
  );

  return (
    <div className="flex flex-1 flex-col min-h-0 min-w-0">
      {/* Preset & bulk action bar */}
      <div
        className="fluent-pane-bar"
        style={{ height: "auto", minHeight: 34, padding: "5px 8px", flexWrap: "wrap" }}
      >
        <div className="flex items-center gap-1 flex-wrap" role="group" aria-label="Search presets">
          {PRESETS.map((item) => (
            <button
              key={item.id}
              type="button"
              className="fluent-chip"
              data-active={preset === item.id}
              onClick={() => handleSelectPreset(item.id)}
            >
              {t(locale, item.labelKey)}
            </button>
          ))}
        </div>

        <button
          type="button"
          className="fluent-btn"
          style={{ height: 22, fontSize: 11 }}
          aria-expanded={showBuilder}
          onClick={() => setBuilderOpen((open) => !open)}
        >
          <SlidersHorizontal size={12} />
          {t(locale, "search.filtersToggle")}
        </button>

        <div className="flex items-center gap-1 ml-auto flex-wrap">
          {selectedRows.length > 0 && (
            <span className="num text-[11px] mr-1" style={{ color: "var(--accent-text)" }}>
              {t(locale, "status.selected", {
                count: formatCount(selectedRows.length),
                size: formatBytes(selectedTotalBytes, unit),
              })}
            </span>
          )}

          {!isSshTab && (
            <button
              type="button"
              className="fluent-btn"
              style={{ height: 22, fontSize: 11 }}
              disabled={selectedRows.length === 0 || ops.isDeleting || isSnapshotTab}
              onClick={() => ops.requestRecycleBin(selectedRows)}
            >
              <Trash2 size={11} />
              {trashLabel}
            </button>
          )}

          <button
            type="button"
            className="fluent-btn fluent-btn-danger"
            style={{ height: 22, fontSize: 11 }}
            disabled={selectedRows.length === 0 || ops.isDeleting || isSshLocked || isSnapshotTab}
            title={isSshLocked ? t(locale, "ssh.unlockToDeleteHint") : undefined}
            onClick={() => ops.requestPermanentDelete(selectedRows)}
          >
            <Trash2 size={11} />
            {t(locale, "ctx.deletePermanent")}
          </button>

          {!isSshTab && (
            <>
              <span className="fluent-status-sep" />

              <button
                type="button"
                className="fluent-btn"
                style={{ height: 22, fontSize: 11 }}
                disabled={selectedRows.length === 0 || ops.isDeleting || isSnapshotTab}
                title={t(locale, "search.bulkMove")}
                onClick={() => ops.requestBulkMove(selectedRows)}
              >
                <FolderInput size={11} />
                {t(locale, "search.bulkMove")}
              </button>
              <button
                type="button"
                className="fluent-btn"
                style={{ height: 22, fontSize: 11 }}
                disabled={selectedRows.length === 0 || ops.isDeleting || isSnapshotTab}
                title={t(locale, "search.bulkCopy")}
                onClick={() => ops.requestBulkCopy(selectedRows)}
              >
                <Copy size={11} />
                {t(locale, "search.bulkCopy")}
              </button>
              <button
                type="button"
                className="fluent-btn"
                style={{ height: 22, fontSize: 11 }}
                disabled={selectedRows.length === 0 || ops.isDeleting || isSnapshotTab}
                title={t(locale, "search.bulkZip")}
                onClick={() => ops.requestBulkZip(selectedRows)}
              >
                <Archive size={11} />
                {t(locale, "search.bulkZip")}
              </button>
            </>
          )}

          <span className="fluent-status-sep" />

          <span
            className="flex items-center gap-1.5 text-[11px]"
            style={{ color: "var(--text-muted)" }}
          >
            {loading && <Loader2 size={12} className="animate-spin" />}
            <span className="num">
              {t(locale, "fileView.shownOf", {
                shown: formatCount(rows.length),
                total: formatCount(total),
              })}
            </span>
          </span>
        </div>
      </div>

      {/* Multi-rule filter builder */}
      {showBuilder && (
        <div
          className="fluent-filter-panel"
          onKeyDown={(e) => {
            if (e.key === "Enter") {
              e.preventDefault();
              handleRunSearch();
            }
          }}
        >
          <div className="grid grid-cols-4 gap-2">
            <div className="flex flex-col gap-0.5">
              <label
                htmlFor={globInputId}
                className="text-[10.5px]"
                style={{ color: "var(--text-muted)" }}
              >
                {t(locale, "search.globsLabel")}
              </label>
              <input
                id={globInputId}
                type="text"
                className="fluent-input-plain"
                placeholder={t(locale, "search.globsPlaceholder")}
                value={globsText}
                onChange={(e) => setGlobsText(e.target.value)}
              />
            </div>

            <div className="flex flex-col gap-0.5">
              <label
                htmlFor={regexInputId}
                className="text-[10.5px]"
                style={{ color: "var(--text-muted)" }}
              >
                {t(locale, "search.regexLabel")}
              </label>
              <input
                id={regexInputId}
                type="text"
                className="fluent-input-plain"
                placeholder={t(locale, "search.regexPlaceholder")}
                value={regexText}
                onChange={(e) => setRegexText(e.target.value)}
              />
            </div>

            <div className="flex flex-col gap-0.5">
              <label
                htmlFor={minSizeInputId}
                className="text-[10.5px]"
                style={{ color: "var(--text-muted)" }}
              >
                {t(locale, "search.minSizeLabel")}
              </label>
              <div className="flex items-center gap-1">
                <input
                  id={minSizeInputId}
                  type="number"
                  min={0}
                  className="fluent-input-plain"
                  value={minSizeText}
                  onChange={(e) => setMinSizeText(e.target.value)}
                />
                <select
                  aria-label="Min size unit"
                  className="fluent-select"
                  style={{ height: 24 }}
                  value={minSizeUnit}
                  onChange={(e) => setMinSizeUnit(e.target.value as SizeUnitOption)}
                >
                  <option value="kb">KB</option>
                  <option value="mb">MB</option>
                  <option value="gb">GB</option>
                </select>
              </div>
            </div>

            <div className="flex flex-col gap-0.5">
              <label
                htmlFor={maxSizeInputId}
                className="text-[10.5px]"
                style={{ color: "var(--text-muted)" }}
              >
                {t(locale, "search.maxSizeLabel")}
              </label>
              <div className="flex items-center gap-1">
                <input
                  id={maxSizeInputId}
                  type="number"
                  min={0}
                  className="fluent-input-plain"
                  value={maxSizeText}
                  onChange={(e) => setMaxSizeText(e.target.value)}
                />
                <select
                  aria-label="Max size unit"
                  className="fluent-select"
                  style={{ height: 24 }}
                  value={maxSizeUnit}
                  onChange={(e) => setMaxSizeUnit(e.target.value as SizeUnitOption)}
                >
                  <option value="kb">KB</option>
                  <option value="mb">MB</option>
                  <option value="gb">GB</option>
                </select>
              </div>
            </div>
          </div>

          <div className="flex items-end justify-between gap-3 flex-wrap">
            <div className="flex items-end gap-2 flex-wrap">
              <div className="flex flex-col gap-0.5">
                <label
                  htmlFor={dateFieldId}
                  className="text-[10.5px]"
                  style={{ color: "var(--text-muted)" }}
                >
                  {t(locale, "search.dateFieldLabel")}
                </label>
                <select
                  id={dateFieldId}
                  className="fluent-select"
                  style={{ height: 24 }}
                  value={dateField}
                  onChange={(e) => setDateField(e.target.value as DateField)}
                >
                  <option value="modified">{t(locale, "age.modified")}</option>
                  <option value="created">{t(locale, "age.created")}</option>
                  <option value="accessed">{t(locale, "age.accessed")}</option>
                </select>
              </div>

              <div className="flex flex-col gap-0.5" style={{ width: 96 }}>
                <label
                  htmlFor={minAgeInputId}
                  className="text-[10.5px]"
                  style={{ color: "var(--text-muted)" }}
                >
                  {t(locale, "search.minAgeLabel")}
                </label>
                <input
                  id={minAgeInputId}
                  type="number"
                  min={0}
                  className="fluent-input-plain"
                  value={minAgeDays}
                  onChange={(e) => setMinAgeDays(e.target.value)}
                />
              </div>

              <div className="flex flex-col gap-0.5" style={{ width: 96 }}>
                <label
                  htmlFor={maxAgeInputId}
                  className="text-[10.5px]"
                  style={{ color: "var(--text-muted)" }}
                >
                  {t(locale, "search.maxAgeLabel")}
                </label>
                <input
                  id={maxAgeInputId}
                  type="number"
                  min={0}
                  className="fluent-input-plain"
                  value={maxAgeDays}
                  onChange={(e) => setMaxAgeDays(e.target.value)}
                />
              </div>

              <div className="flex flex-col gap-0.5">
                <span className="text-[10.5px]" style={{ color: "var(--text-muted)" }}>
                  {t(locale, "search.typeLabel")}
                </span>
                <div className="fluent-segmented" style={{ height: 24 }} role="group" aria-label={t(locale, "search.typeLabel")}>
                  {(
                    [
                      ["all", "search.typeAll"],
                      ["files", "search.typeFiles"],
                      ["folders", "search.typeFolders"],
                    ] as const
                  ).map(([val, key]) => (
                    <button
                      key={val}
                      type="button"
                      className="fluent-segmented-item"
                      style={{ height: 18 }}
                      data-active={kindFilter === val}
                      onClick={() => setKindFilter(val)}
                    >
                      {t(locale, key)}
                    </button>
                  ))}
                </div>
              </div>

              <div className="flex flex-col gap-0.5">
                <span className="text-[10.5px]" style={{ color: "var(--text-muted)" }}>
                  {t(locale, "search.attrsLabel")}
                </span>
                <div className="flex items-center gap-2.5 h-6">
                  {ATTR_OPTIONS.map(({ flag, labelKey }) => {
                    const checked = (requiredFlagsMask & flag) !== 0;
                    return (
                      <label
                        key={flag}
                        className="flex items-center gap-1 text-[11px] cursor-pointer"
                        style={{ color: "var(--text-secondary)" }}
                      >
                        <input
                          type="checkbox"
                          checked={checked}
                          onChange={() =>
                            setRequiredFlagsMask((mask) =>
                              (mask & flag) !== 0 ? mask & ~flag : mask | flag,
                            )
                          }
                          style={{ accentColor: "var(--accent)", margin: 0 }}
                        />
                        {t(locale, labelKey)}
                      </label>
                    );
                  })}
                </div>
              </div>
            </div>

            <div className="flex items-center gap-1.5">
              <button type="button" className="fluent-btn" onClick={handleResetFilters}>
                <RotateCcw size={12} />
                {t(locale, "search.reset")}
              </button>
              <button
                type="button"
                className="fluent-btn fluent-btn-primary"
                onClick={handleRunSearch}
              >
                <Search size={12} />
                {t(locale, "search.run")}
              </button>
            </div>
          </div>
        </div>
      )}

      {/* Virtualized paginated results grid */}
      <div
        className="fluent-grid-wrap"
        role="table"
        aria-label={t(locale, "tab.search")}
        tabIndex={0}
        onKeyDown={handleKeyDown}
      >
        <div ref={scrollRef} className="fluent-grid-scroll">
          <div style={{ minWidth: totalWidth }}>
            <div className="fluent-grid-header" role="row">
              {COLUMNS.map((col) => {
                const width = colWidths[col.key] ?? col.defaultWidth;
                const activeSort = committed.sortBy === col.key;
                return (
                  <div
                    key={col.key}
                    role="columnheader"
                    className="fluent-grid-hcell"
                    data-align={col.align}
                    style={{ width }}
                    onClick={() => handleSort(col)}
                  >
                    <span className="truncate">{t(locale, col.labelKey)}</span>
                    {activeSort &&
                      (committed.sortDir === "asc" ? (
                        <ArrowUp size={10} />
                      ) : (
                        <ArrowDown size={10} />
                      ))}
                    <div
                      className="fluent-col-resizer"
                      onClick={(e) => e.stopPropagation()}
                      onMouseDown={(e) =>
                        startColumnResize(e, width, col.minWidth, (nextWidth) =>
                          setColWidths((prev) => ({ ...prev, [col.key]: nextWidth })),
                        )
                      }
                    />
                  </div>
                );
              })}
            </div>

            {rows.length === 0 && !loading ? (
              <div
                className="px-4 py-8 text-center text-xs"
                style={{ color: "var(--text-muted)" }}
              >
                {t(locale, "search.empty")}
              </div>
            ) : (
              <div
                style={{
                  height: `${virtualizer.getTotalSize()}px`,
                  width: "100%",
                  position: "relative",
                }}
              >
                {virtualizer.getVirtualItems().map((vRow) => {
                  const row = rows[vRow.index];
                  if (!row) return null;
                  const isSelected = selectedSet.has(row.nodeId);
                  const pctWidth = Math.min(100, Math.max(0, row.percentOfParent));

                  return (
                    <div
                      key={row.nodeId}
                      role="row"
                      data-node-id={row.nodeId}
                      data-selected={isSelected}
                      className="fluent-grid-row"
                      style={{
                        position: "absolute",
                        top: 0,
                        left: 0,
                        width: "100%",
                        height: `${vRow.size}px`,
                        transform: `translateY(${vRow.start}px)`,
                      }}
                      onClick={(e) => handleRowClick(e, vRow.index)}
                      onContextMenu={(e) => {
                        const alreadySelected = selectedSet.has(row.nodeId);
                        const targets = alreadySelected ? selectedRows : [row];
                        if (!alreadySelected) {
                          anchorRef.current = vRow.index;
                          applySelection([row.nodeId]);
                        }
                        ops.openContextMenu(e, row, targets);
                      }}
                    >
                      <div
                        className="tree-pct-bar"
                        aria-hidden="true"
                        style={{ width: `${pctWidth}%` }}
                      />

                      <div
                        role="cell"
                        className="fluent-grid-cell"
                        style={{ width: colWidths.name }}
                        title={row.name}
                      >
                        {row.isDir ? (
                          <Folder
                            size={13}
                            style={{ color: "var(--accent-text)", marginRight: 6, flexShrink: 0 }}
                          />
                        ) : (
                          <File
                            size={13}
                            style={{ color: "var(--text-muted)", marginRight: 6, flexShrink: 0 }}
                          />
                        )}
                        <span className="fluent-grid-cell-text">{row.name}</span>
                      </div>

                      <div
                        role="cell"
                        className="fluent-grid-cell"
                        style={{ width: colWidths.path, color: "var(--text-secondary)" }}
                        title={row.path}
                      >
                        <span className="fluent-grid-cell-text">{row.path}</span>
                      </div>

                      <div
                        role="cell"
                        className="fluent-grid-cell"
                        style={{
                          width: colWidths.extension,
                          color: "var(--text-muted)",
                          fontFamily: "var(--font-mono)",
                        }}
                      >
                        {row.extension ? `.${row.extension}` : "—"}
                      </div>

                      <div
                        role="cell"
                        className="fluent-grid-cell"
                        data-align="right"
                        style={{
                          width: colWidths.size,
                          fontWeight: sizeMode === "logical" ? 600 : 400,
                        }}
                      >
                        {formatBytes(row.logicalSize, unit)}
                      </div>

                      <div
                        role="cell"
                        className="fluent-grid-cell"
                        data-align="right"
                        style={{
                          width: colWidths.allocated,
                          fontWeight: sizeMode === "allocated" ? 600 : 400,
                          color: "var(--text-secondary)",
                        }}
                      >
                        {formatBytes(row.allocatedSize, unit)}
                      </div>

                      <div
                        role="cell"
                        className="fluent-grid-cell"
                        data-align="right"
                        style={{ width: colWidths.percent, color: "var(--text-secondary)" }}
                      >
                        {formatPercent(row.percentOfParent)}
                      </div>

                      <div
                        role="cell"
                        className="fluent-grid-cell"
                        style={{ width: colWidths.modified, color: "var(--text-secondary)" }}
                      >
                        {formatDate(row.mtimeSecs)}
                      </div>

                      <div
                        role="cell"
                        className="fluent-grid-cell"
                        style={{
                          width: colWidths.attributes,
                          color: "var(--text-muted)",
                          fontFamily: "var(--font-mono)",
                        }}
                      >
                        {row.attributes || "—"}
                      </div>
                    </div>
                  );
                })}
              </div>
            )}

            {remaining > 0 && (
              <div className="flex justify-center py-2">
                <button
                  type="button"
                  className="fluent-btn"
                  disabled={loading}
                  onClick={() => void loadPage(rows.length, true, fetchGenRef.current)}
                >
                  {t(locale, "fileView.loadMore", { remaining: formatCount(remaining) })}
                </button>
              </div>
            )}
          </div>
        </div>
      </div>

      <ContextMenu
        menu={ops.contextMenu}
        rootId={rootId}
        onClose={ops.closeContextMenu}
        onOpenExplorer={ops.handleOpenExplorer}
        onOpenTerminal={ops.handleOpenTerminal}
        onCopyPath={ops.handleCopyPath}
        onShowProperties={ops.handleShowProperties}
        onRescanFolder={ops.handleRescanFolder}
        onMove={ops.requestBulkMove}
        onCopy={ops.requestBulkCopy}
        onZip={ops.requestBulkZip}
        onRecycleBin={ops.requestRecycleBin}
        onDeletePermanent={ops.requestPermanentDelete}
      />

      <ConfirmDeleteModal
        targets={ops.pendingDelete}
        busy={ops.isDeleting}
        onCancel={ops.cancelPermanentDelete}
        onConfirm={ops.confirmPermanentDelete}
      />

      <BulkOpsModal
        mode={ops.bulkMode}
        tabId={tabId}
        scanId={scanId}
        rootPath={ops.rootPath}
        targets={ops.bulkTargets}
        onClose={ops.closeBulkModal}
        onComplete={ops.handleBulkComplete}
      />
    </div>
  );
}
