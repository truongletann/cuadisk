import { useState } from "react";
import { ChevronDown, ChevronUp, HardDrive } from "lucide-react";
import { formatBytes } from "../lib/format";
import { t } from "../lib/i18n";
import { normalizePathKey } from "../lib/path";
import { useAppStore } from "../store/appStore";

export interface DrivesMiniDockProps {
  onSelectDrive: (root: string) => void;
}

function freeBarLevel(freePct: number): "ok" | "warn" | "danger" {
  if (freePct <= 10) return "danger";
  if (freePct <= 25) return "warn";
  return "ok";
}

export function DrivesMiniDock({ onSelectDrive }: DrivesMiniDockProps) {
  const drives = useAppStore((s) => s.drives);
  const locale = useAppStore((s) => s.locale);
  const unit = useAppStore((s) => s.unit);
  const tabs = useAppStore((s) => s.tabs);
  const activeTabId = useAppStore((s) => s.activeTabId);
  const [collapsed, setCollapsed] = useState(false);

  if (drives.length === 0) {
    return null;
  }

  const activeTabRoot = tabs.find((tb) => tb.id === activeTabId)?.rootPath ?? "";
  const activeRoot = activeTabRoot ? normalizePathKey(activeTabRoot) : "";

  return (
    <section
      className="drives-mini-dock"
      aria-label={t(locale, "drivesDock.title")}
    >
      <button
        type="button"
        className="drives-mini-header"
        onClick={() => setCollapsed((c) => !c)}
        aria-expanded={!collapsed}
      >
        <span className="inline-flex items-center gap-1.5 font-semibold">
          <HardDrive size={12} style={{ color: "var(--accent-text)" }} />
          {t(locale, "drivesDock.title")}
        </span>
        <span className="inline-flex items-center gap-1 text-[10.5px]" style={{ color: "var(--text-muted)" }}>
          <span className="num">{drives.length}</span>
          {collapsed ? <ChevronUp size={12} /> : <ChevronDown size={12} />}
        </span>
      </button>

      {!collapsed && (
        <div className="drives-mini-table" role="table" aria-label={t(locale, "drivesDock.title")}>
          <div className="drives-mini-thead" role="row">
            <span role="columnheader" className="flex-1">
              {t(locale, "col.name")}
            </span>
            <span role="columnheader" className="num" style={{ width: 66 }}>
              {t(locale, "drivesDock.total")}
            </span>
            <span role="columnheader" className="num" style={{ width: 66 }}>
              {t(locale, "drivesDock.free")}
            </span>
            <span role="columnheader" className="num" style={{ width: 62 }}>
              {t(locale, "drivesDock.percentFree")}
            </span>
          </div>

          <div className="drives-mini-tbody">
            {drives.map((drive) => {
              const freePct =
                drive.totalBytes > 0
                  ? Math.min(100, Math.max(0, (drive.freeBytes / drive.totalBytes) * 100))
                  : 0;
              const isCurrent =
                activeRoot !== "" && activeRoot === normalizePathKey(drive.root);
              const level = freeBarLevel(freePct);

              return (
                <button
                  key={drive.root}
                  type="button"
                  role="row"
                  className="drives-mini-row"
                  data-active={isCurrent}
                  title={`${drive.root} ${drive.label ?? ""} — ${t(locale, "drivesDock.scanHint")}`}
                  onClick={() => onSelectDrive(drive.root)}
                >
                  <span role="cell" className="flex-1 flex items-center gap-1.5 min-w-0">
                    <HardDrive size={11} style={{ color: "var(--accent-text)", flexShrink: 0 }} />
                    <span className="font-semibold truncate">{drive.root}</span>
                    {drive.label && (
                      <span
                        className="truncate text-[10.5px]"
                        style={{ color: "var(--text-muted)" }}
                      >
                        {drive.label}
                      </span>
                    )}
                  </span>
                  <span role="cell" className="num text-[11px]" style={{ width: 66, color: "var(--text-secondary)" }}>
                    {formatBytes(drive.totalBytes, unit)}
                  </span>
                  <span role="cell" className="num text-[11px]" style={{ width: 66, color: "var(--text-primary)" }}>
                    {formatBytes(drive.freeBytes, unit)}
                  </span>
                  <span role="cell" className="pct-cell-wrap" style={{ width: 62 }}>
                    <span
                      className="pct-cell-bar"
                      data-level={level}
                      style={{ width: `${freePct}%` }}
                    />
                    <span className="pct-cell-label">{Math.round(freePct)}%</span>
                  </span>
                </button>
              );
            })}
          </div>
        </div>
      )}
    </section>
  );
}
