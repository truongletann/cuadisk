import { Camera, FileSpreadsheet, Folder, HardDrive, Layers, Plus, Server, X } from "lucide-react";
import { formatBytes } from "../lib/format";
import { t } from "../lib/i18n";
import { useAppStore } from "../store/appStore";

export interface ScanTabsProps {
  onCloseTab: (tabId: string, scanId: string) => void;
  onNewScan: () => void;
}

export function ScanTabs({ onCloseTab, onNewScan }: ScanTabsProps) {
  const tabs = useAppStore((s) => s.tabs);
  const activeTabId = useAppStore((s) => s.activeTabId);
  const setActiveTab = useAppStore((s) => s.setActiveTab);
  const sizeMode = useAppStore((s) => s.sizeMode);
  const unit = useAppStore((s) => s.unit);
  const locale = useAppStore((s) => s.locale);

  if (tabs.length === 0) {
    return null;
  }

  return (
    <nav className="fluent-tabbar" role="tablist" aria-label="Open scan tabs">
      {tabs.map((tab) => {
        const active = tab.id === activeTabId;
        const totalBytes = tab.summary
          ? sizeMode === "allocated"
            ? tab.summary.totalAllocatedBytes
            : tab.summary.totalLogicalBytes
          : (tab.progress?.bytesScanned ?? 0);

        const isCombined = tab.targets.length > 1 || tab.mode === "combined";
        const isDrive =
          !isCombined && /^[a-zA-Z]:\\?$/.test(tab.targets[0]?.trim() ?? tab.rootPath);

        return (
          <div
            key={tab.id}
            role="tab"
            tabIndex={active ? 0 : -1}
            aria-selected={active}
            className="fluent-tab"
            data-active={active}
            title={tab.targets.join(", ") || tab.rootPath}
            onClick={() => setActiveTab(tab.id)}
            onKeyDown={(e) => {
              if (e.key === "Enter" || e.key === " ") {
                e.preventDefault();
                setActiveTab(tab.id);
              }
            }}
          >
            <span className="status-dot" data-state={tab.status} />
            {tab.mode === "ssh" || tab.isSsh ? (
              <Server size={12} style={{ color: "var(--accent-text)", flexShrink: 0 }} />
            ) : tab.mode === "importedCsv" ? (
              <FileSpreadsheet size={12} style={{ color: "var(--accent-text)", flexShrink: 0 }} />
            ) : tab.isSnapshot ? (
              <Camera size={12} style={{ color: "var(--accent-text)", flexShrink: 0 }} />
            ) : isCombined ? (
              <Layers size={12} style={{ color: "var(--accent-text)", flexShrink: 0 }} />
            ) : isDrive ? (
              <HardDrive size={12} style={{ color: "var(--text-secondary)", flexShrink: 0 }} />
            ) : (
              <Folder size={12} style={{ color: "var(--text-secondary)", flexShrink: 0 }} />
            )}
            <span className="overflow-hidden text-ellipsis">{tab.label}</span>
            {tab.mode === "ssh" || tab.isSsh ? (
              <span className="fluent-badge fluent-badge-accent">
                {t(locale, "ssh.badge")}
              </span>
            ) : tab.mode === "importedCsv" ? (
              <span className="fluent-badge fluent-badge-accent">
                {t(locale, "csv.badge")}
              </span>
            ) : tab.isSnapshot ? (
              <span className="fluent-badge fluent-badge-accent">
                {t(locale, "snapshot.badge")}
              </span>
            ) : null}
            {totalBytes > 0 && (
              <span
                className="num"
                style={{ fontSize: 10.5, color: "var(--text-muted)", marginLeft: 2 }}
              >
                {formatBytes(totalBytes, unit)}
              </span>
            )}
            <button
              type="button"
              className="fluent-tab-close"
              aria-label={`${t(locale, "action.closeTab")} ${tab.label}`}
              title={t(locale, "action.closeTab")}
              onClick={(e) => {
                e.stopPropagation();
                onCloseTab(tab.id, tab.scanId);
              }}
            >
              <X size={11} />
            </button>
          </div>
        );
      })}

      <button
        type="button"
        className="fluent-tab-close"
        style={{ alignSelf: "center", marginLeft: 2, width: 22, height: 22 }}
        title={t(locale, "action.newScan")}
        aria-label={t(locale, "action.newScan")}
        onClick={onNewScan}
      >
        <Plus size={13} />
      </button>
    </nav>
  );
}
