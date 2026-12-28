import { useEffect, useRef, useState } from "react";
import {
  Camera,
  ChevronDown,
  Download,
  Filter,
  FolderOpen,
  HardDrive,
  Moon,
  Play,
  RotateCw,
  Settings,
  ShieldAlert,
  ShieldCheck,
  Square,
  Sun,
} from "lucide-react";
import { buildTabLabel, formatBytes } from "../lib/format";
import { t } from "../lib/i18n";
import { getActiveTab, useAppStore } from "../store/appStore";
import type { UnitMode } from "../types/api";

export interface ToolbarProps {
  onScan: (targets?: string[]) => void;
  onStop: (scanId: string) => void;
  onRescan: (scanId: string) => void;
  onPickFolder: () => void;
  onRelaunchAdmin: () => void;
  onFilterSubmit?: (text: string) => void;
  onExportClick?: () => void;
  onSnapshotClick?: () => void;
  onSettingsClick?: () => void;
  dropdownOpenSignal?: number;
}

function capacityLevel(percentUsed: number): "ok" | "warn" | "danger" {
  if (percentUsed >= 90) return "danger";
  if (percentUsed >= 75) return "warn";
  return "ok";
}

export function Toolbar({
  onScan,
  onStop,
  onRescan,
  onPickFolder,
  onRelaunchAdmin,
  onFilterSubmit,
  onExportClick,
  onSnapshotClick,
  onSettingsClick,
  dropdownOpenSignal = 0,
}: ToolbarProps) {
  const drives = useAppStore((s) => s.drives);
  const selectedTargets = useAppStore((s) => s.selectedTargets);
  const toggleTarget = useAppStore((s) => s.toggleTarget);
  const sizeMode = useAppStore((s) => s.sizeMode);
  const setSizeMode = useAppStore((s) => s.setSizeMode);
  const unit = useAppStore((s) => s.unit);
  const setUnit = useAppStore((s) => s.setUnit);
  const theme = useAppStore((s) => s.theme);
  const toggleTheme = useAppStore((s) => s.toggleTheme);
  const locale = useAppStore((s) => s.locale);
  const toggleLocale = useAppStore((s) => s.toggleLocale);
  const isElevated = useAppStore((s) => s.isElevated);
  const filterBarText = useAppStore((s) => s.filterBarText);
  const setFilterBarText = useAppStore((s) => s.setFilterBarText);
  const activeTab = useAppStore(getActiveTab);

  const [dropdownOpen, setDropdownOpen] = useState(false);
  const dropdownRef = useRef<HTMLDivElement>(null);

  useEffect(() => {
    if (dropdownOpenSignal > 0) {
      setDropdownOpen(true);
    }
  }, [dropdownOpenSignal]);

  useEffect(() => {
    if (!dropdownOpen) return;
    function onPointerDown(e: MouseEvent) {
      if (dropdownRef.current && !dropdownRef.current.contains(e.target as Node)) {
        setDropdownOpen(false);
      }
    }
    function onKeyDown(e: KeyboardEvent) {
      if (e.key === "Escape") {
        setDropdownOpen(false);
      }
    }
    document.addEventListener("mousedown", onPointerDown);
    document.addEventListener("keydown", onKeyDown);
    return () => {
      document.removeEventListener("mousedown", onPointerDown);
      document.removeEventListener("keydown", onKeyDown);
    };
  }, [dropdownOpen]);

  const isScanning = activeTab?.status === "scanning";
  const canRescan = Boolean(activeTab && activeTab.status !== "scanning");
  const canScan = selectedTargets.length > 0;

  const customTargets = selectedTargets.filter(
    (target) => !drives.some((d) => d.root.toLowerCase() === target.toLowerCase()),
  );

  const targetSummary =
    selectedTargets.length === 0
      ? t(locale, "toolbar.selectTarget")
      : selectedTargets.length === 1
        ? buildTabLabel(selectedTargets)
        : t(locale, "toolbar.selectedCount", { count: selectedTargets.length });

  return (
    <header className="fluent-toolbar" role="toolbar" aria-label="cuadisk toolbar">
      <div className="relative" ref={dropdownRef}>
        <button
          type="button"
          className="fluent-btn"
          style={{ minWidth: 158, justifyContent: "space-between" }}
          onClick={() => setDropdownOpen((open) => !open)}
          aria-expanded={dropdownOpen}
          aria-haspopup="listbox"
        >
          <span className="flex items-center gap-1.5 overflow-hidden text-ellipsis">
            <HardDrive size={13} className="shrink-0" style={{ color: "var(--accent-text)" }} />
            <span className="overflow-hidden text-ellipsis">{targetSummary}</span>
          </span>
          <ChevronDown size={12} style={{ color: "var(--text-muted)" }} />
        </button>

        {dropdownOpen && (
          <div className="fluent-popover" role="listbox" aria-multiselectable="true">
            <div
              style={{
                padding: "3px 6px 6px",
                fontSize: 10.5,
                color: "var(--text-muted)",
                borderBottom: "1px solid var(--border-subtle)",
                marginBottom: 4,
              }}
            >
              {t(locale, "toolbar.combinedHint")}
            </div>

            {drives.length === 0 && customTargets.length === 0 && (
              <div
                style={{
                  padding: "8px 6px",
                  fontSize: 11.5,
                  color: "var(--text-muted)",
                }}
              >
                {t(locale, "empty.noDrives")}
              </div>
            )}

            <div className="flex flex-col gap-0.5" style={{ maxHeight: 280, overflowY: "auto" }}>
              {drives.map((drive) => {
                const checked = selectedTargets.some(
                  (item) => item.toLowerCase() === drive.root.toLowerCase(),
                );
                const used = Math.max(0, drive.totalBytes - drive.freeBytes);
                const usedPct =
                  drive.totalBytes > 0 ? Math.min(100, (used / drive.totalBytes) * 100) : 0;

                return (
                  <label
                    key={drive.root}
                    className="flex cursor-pointer flex-col gap-1 rounded px-2 py-1.5"
                    style={{
                      background: checked ? "var(--bg-row-selected)" : "transparent",
                    }}
                  >
                    <div className="flex items-center justify-between gap-2">
                      <span className="flex items-center gap-1.5 overflow-hidden">
                        <input
                          type="checkbox"
                          checked={checked}
                          onChange={() => toggleTarget(drive.root)}
                          style={{ accentColor: "var(--accent)", margin: 0 }}
                        />
                        <span style={{ fontWeight: 600 }}>{drive.root}</span>
                        {drive.label && (
                          <span
                            className="overflow-hidden text-ellipsis whitespace-nowrap"
                            style={{ color: "var(--text-secondary)" }}
                          >
                            {drive.label}
                          </span>
                        )}
                      </span>
                      <span className="flex items-center gap-1 shrink-0">
                        <span className="fluent-badge">{drive.fsType || "FS"}</span>
                        {drive.mftEligible && (
                          <span className="fluent-badge fluent-badge-accent">
                            {t(locale, "badge.mftEligible")}
                          </span>
                        )}
                      </span>
                    </div>

                    <div className="fluent-capacity-track">
                      <div
                        className="fluent-capacity-fill"
                        data-level={capacityLevel(usedPct)}
                        style={{ width: `${usedPct}%` }}
                      />
                    </div>
                    <div
                      className="flex justify-between"
                      style={{ fontSize: 10.5, color: "var(--text-muted)" }}
                    >
                      <span className="num" style={{ textAlign: "left" }}>
                        {t(locale, "toolbar.freeOf", {
                          free: formatBytes(drive.freeBytes, unit),
                          total: formatBytes(drive.totalBytes, unit),
                        })}
                      </span>
                      <span className="num">{usedPct.toFixed(0)}%</span>
                    </div>
                  </label>
                );
              })}

              {customTargets.map((folder) => (
                <label
                  key={folder}
                  className="flex cursor-pointer items-center gap-2 rounded px-2 py-1.5"
                  style={{ background: "var(--bg-row-selected)" }}
                >
                  <input
                    type="checkbox"
                    checked
                    onChange={() => toggleTarget(folder)}
                    style={{ accentColor: "var(--accent)", margin: 0 }}
                  />
                  <FolderOpen size={13} style={{ color: "var(--accent-text)", flexShrink: 0 }} />
                  <span className="overflow-hidden text-ellipsis whitespace-nowrap" title={folder}>
                    {folder}
                  </span>
                </label>
              ))}
            </div>

            <div
              className="mt-1 flex items-center justify-between gap-2 pt-1.5"
              style={{ borderTop: "1px solid var(--border-subtle)" }}
            >
              <button
                type="button"
                className="fluent-btn"
                onClick={() => {
                  setDropdownOpen(false);
                  onPickFolder();
                }}
              >
                <FolderOpen size={13} />
                {t(locale, "action.browseFolder")}
              </button>
              <button
                type="button"
                className="fluent-btn fluent-btn-primary"
                disabled={!canScan}
                onClick={() => {
                  setDropdownOpen(false);
                  onScan();
                }}
              >
                <Play size={12} />
                {t(locale, "action.scan")}
              </button>
            </div>
          </div>
        )}
      </div>

      <button
        type="button"
        className="fluent-btn fluent-btn-icon"
        title={t(locale, "action.browseFolder")}
        aria-label={t(locale, "action.browseFolder")}
        onClick={onPickFolder}
      >
        <FolderOpen size={13} />
      </button>

      <button
        type="button"
        className="fluent-btn fluent-btn-primary"
        disabled={!canScan}
        onClick={() => onScan()}
      >
        <Play size={12} />
        {t(locale, "action.scan")}
      </button>

      {isScanning && activeTab ? (
        <button
          type="button"
          className="fluent-btn fluent-btn-danger"
          onClick={() => onStop(activeTab.scanId)}
        >
          <Square size={11} />
          {t(locale, "action.stop")}
        </button>
      ) : (
        <button
          type="button"
          className="fluent-btn"
          disabled={!canRescan}
          onClick={() => activeTab && onRescan(activeTab.scanId)}
        >
          <RotateCw size={12} />
          {t(locale, "action.rescan")}
        </button>
      )}

      <div className="fluent-divider" />

      {isElevated ? (
        <span className="fluent-btn fluent-btn-ok" title="NTFS MFT direct volume read enabled">
          <ShieldCheck size={13} />
          {t(locale, "badge.adminMft")}
        </span>
      ) : (
        <button
          type="button"
          className="fluent-btn fluent-btn-warn"
          onClick={onRelaunchAdmin}
          title={t(locale, "action.relaunchAdmin")}
        >
          <ShieldAlert size={13} />
          {t(locale, "action.relaunchAdmin")}
        </button>
      )}

      <div className="fluent-divider" />

      <div className="fluent-segmented" role="group" aria-label="Size mode">
        <button
          type="button"
          className="fluent-segmented-item"
          data-active={sizeMode === "logical"}
          onClick={() => setSizeMode("logical")}
        >
          {t(locale, "size.logical")}
        </button>
        <button
          type="button"
          className="fluent-segmented-item"
          data-active={sizeMode === "allocated"}
          onClick={() => setSizeMode("allocated")}
        >
          {t(locale, "size.allocated")}
        </button>
      </div>

      <select
        className="fluent-select"
        aria-label="Unit"
        value={unit}
        onChange={(e) => setUnit(e.target.value as UnitMode)}
      >
        <option value="auto">{t(locale, "unit.auto")}</option>
        <option value="gb">{t(locale, "unit.gb")}</option>
        <option value="mb">{t(locale, "unit.mb")}</option>
        <option value="kb">{t(locale, "unit.kb")}</option>
      </select>

      <div className="relative flex-1" style={{ minWidth: 120, maxWidth: 260 }}>
        <Filter
          size={12}
          style={{
            position: "absolute",
            left: 8,
            top: "50%",
            transform: "translateY(-50%)",
            color: "var(--text-muted)",
            pointerEvents: "none",
          }}
        />
        <input
          type="text"
          className="fluent-input"
          value={filterBarText}
          disabled={!onFilterSubmit}
          placeholder={t(locale, "toolbar.filterPlaceholder")}
          title={onFilterSubmit ? undefined : t(locale, "toolbar.filterHook")}
          onChange={(e) => setFilterBarText(e.target.value)}
          onKeyDown={(e) => {
            if (e.key === "Enter" && onFilterSubmit) {
              onFilterSubmit(filterBarText);
            }
          }}
        />
      </div>

      <div className="flex items-center gap-1 ml-auto">
        <button
          type="button"
          className="fluent-btn fluent-btn-icon"
          disabled={!onExportClick}
          title={t(locale, "toolbar.exportHook")}
          aria-label={t(locale, "action.export")}
          onClick={onExportClick}
        >
          <Download size={13} />
        </button>
        <button
          type="button"
          className="fluent-btn fluent-btn-icon"
          disabled={!onSnapshotClick}
          title={t(locale, "toolbar.snapshotHook")}
          aria-label={t(locale, "action.snapshot")}
          onClick={onSnapshotClick}
        >
          <Camera size={13} />
        </button>
        <button
          type="button"
          className="fluent-btn fluent-btn-icon"
          disabled={!onSettingsClick}
          title={t(locale, "toolbar.settingsHook")}
          aria-label={t(locale, "action.settings")}
          onClick={onSettingsClick}
        >
          <Settings size={13} />
        </button>

        <div className="fluent-divider" />

        <button
          type="button"
          className="fluent-btn"
          style={{ minWidth: 36, padding: "0 6px", fontWeight: 600, fontSize: 11 }}
          title={t(locale, "action.switchLang")}
          aria-label={t(locale, "action.switchLang")}
          onClick={toggleLocale}
        >
          {locale.toUpperCase()}
        </button>
        <button
          type="button"
          className="fluent-btn fluent-btn-icon"
          title={theme === "dark" ? t(locale, "action.themeLight") : t(locale, "action.themeDark")}
          aria-label={
            theme === "dark" ? t(locale, "action.themeLight") : t(locale, "action.themeDark")
          }
          onClick={toggleTheme}
        >
          {theme === "dark" ? <Sun size={13} /> : <Moon size={13} />}
        </button>
      </div>
    </header>
  );
}
