import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import {
  Check,
  Copy,
  ExternalLink,
  FolderOpen,
  HardDriveDownload,
  Loader2,
  RefreshCw,
  ShieldCheck,
} from "lucide-react";
import { formatBytes, formatCount } from "../../lib/format";
import { t } from "../../lib/i18n";
import {
  getSystemBloat,
  getWindowsBloat,
  launchSystemTool,
  launchWindowsTool,
  openExplorer,
} from "../../lib/ipc";
import { useAppStore } from "../../store/appStore";
import type { BloatItemDto } from "../../types/api";

export interface WindowsBloatTabProps {
  tabId: string;
  scanId: string;
}

function optionalIpc<T extends (...args: never[]) => unknown>(getter: () => T): T | null {
  try {
    const fn = getter();
    return typeof fn === "function" ? fn : null;
  } catch {
    return null;
  }
}

export function WindowsBloatTab({ tabId, scanId }: WindowsBloatTabProps) {
  const locale = useAppStore((s) => s.locale);
  const unit = useAppStore((s) => s.unit);
  const platform = useAppStore((s) => s.platform);
  const tab = useAppStore((s) => s.tabs.find((item) => item.id === tabId) ?? null);
  const dataVersion = tab?.dataVersion ?? 0;
  const isSshTab = Boolean(tab && (tab.mode === "ssh" || tab.isSsh));
  const isMac = platform.os === "macos";

  const [items, setItems] = useState<BloatItemDto[]>([]);
  const [loading, setLoading] = useState(false);
  const [copiedId, setCopiedId] = useState<string | null>(null);

  const fetchGenRef = useRef(0);
  const copyTimerRef = useRef<number | null>(null);

  useEffect(() => {
    return () => {
      if (copyTimerRef.current !== null) {
        window.clearTimeout(copyTimerRef.current);
      }
    };
  }, []);

  const loadBloat = useCallback(async () => {
    const gen = ++fetchGenRef.current;
    setLoading(true);
    try {
      const fetchFn = optionalIpc(() => getSystemBloat) ?? getWindowsBloat;
      const result = await fetchFn(scanId || null);
      if (gen !== fetchGenRef.current) return;
      const sorted = [...result].sort((a, b) => b.bytes - a.bytes);
      setItems(sorted);
    } catch (err) {
      if (gen === fetchGenRef.current) {
        useAppStore.getState().setToastError(String(err));
      }
    } finally {
      if (gen === fetchGenRef.current) {
        setLoading(false);
      }
    }
  }, [scanId]);

  useEffect(() => {
    void loadBloat();
  }, [loadBloat, dataVersion]);

  const totalBytes = useMemo(
    () => items.reduce((sum, item) => sum + item.bytes, 0),
    [items],
  );

  const handleCopyCommand = useCallback(async (id: string, command: string) => {
    try {
      if (navigator.clipboard?.writeText) {
        await navigator.clipboard.writeText(command);
      }
      setCopiedId(id);
      if (copyTimerRef.current !== null) {
        window.clearTimeout(copyTimerRef.current);
      }
      copyTimerRef.current = window.setTimeout(() => {
        setCopiedId((cur) => (cur === id ? null : cur));
      }, 2000);
    } catch (err) {
      useAppStore.getState().setToastError(String(err));
    }
  }, []);

  const handleAction = useCallback(
    (item: BloatItemDto) => {
      const action = item.safeAction;
      if (action.kind === "copyCommand") {
        void handleCopyCommand(item.id, action.value);
      } else if (action.kind === "launchTool") {
        const launchFn = optionalIpc(() => launchSystemTool) ?? launchWindowsTool;
        launchFn(action.value).catch((err) => {
          useAppStore.getState().setToastError(String(err));
        });
      } else if (action.kind === "openPath") {
        openExplorer(action.value).catch((err) => {
          useAppStore.getState().setToastError(String(err));
        });
      }
    },
    [handleCopyCommand],
  );

  const headerBadgeLabel = isSshTab
    ? t(locale, "bloat.linuxTitle")
    : isMac
      ? t(locale, "bloat.macosTitle")
      : t(locale, "bloat.readonlyBadge");

  const openPathLabel =
    platform.fileManagerName === "Finder"
      ? t(locale, "bloat.revealInFinder")
      : t(locale, "bloat.openFolder");

  const launchToolLabel = isMac
    ? t(locale, "bloat.launchSystemTool")
    : t(locale, "bloat.launchTool");

  return (
    <div className="flex flex-1 flex-col min-h-0 min-w-0">
      {/* Total bloat summary & read-only bar */}
      <div className="fluent-pane-bar" style={{ background: "var(--bg-toolbar)" }}>
        <span className="fluent-badge fluent-badge-accent shrink-0">
          <ShieldCheck size={11} />
          {headerBadgeLabel}
        </span>

        <span
          data-testid="bloat-total-summary"
          className="num text-[11.5px] font-semibold"
          style={{ color: "var(--accent-text)", textAlign: "left" }}
        >
          {t(
            locale,
            items.length === 1 ? "bloat.totalSummarySingle" : "bloat.totalSummaryPlural",
            {
              count: formatCount(items.length),
              size: formatBytes(totalBytes, unit),
            },
          )}
        </span>

        <span
          className="text-[11px] truncate ml-2"
          style={{ color: "var(--text-muted)" }}
          title={t(locale, "bloat.readonlyNotice")}
        >
          {t(locale, "bloat.readonlyNotice")}
        </span>

        <button
          type="button"
          className="fluent-btn fluent-btn-icon ml-auto"
          style={{ width: 22, height: 22 }}
          title={t(locale, "bloat.refresh")}
          aria-label={t(locale, "bloat.refresh")}
          disabled={loading}
          onClick={() => void loadBloat()}
        >
          {loading ? <Loader2 size={12} className="animate-spin" /> : <RefreshCw size={12} />}
        </button>
      </div>

      {/* Diagnostic cards */}
      <div className="flex-1 overflow-y-auto p-3 flex flex-col gap-2.5">
        {items.length === 0 && !loading ? (
          <div
            className="rounded px-3 py-4 text-xs"
            style={{
              background: "var(--bg-surface-alt)",
              border: "1px solid var(--border-subtle)",
              color: "var(--text-muted)",
            }}
          >
            {isMac && !isSshTab ? t(locale, "bloat.emptyMacos") : t(locale, "bloat.empty")}
          </div>
        ) : (
          items.map((item) => {
            const isCopied = copiedId === item.id;
            const pct = totalBytes > 0 ? Math.min(100, (item.bytes / totalBytes) * 100) : 0;

            return (
              <div
                key={item.id}
                data-testid={`bloat-card-${item.id}`}
                className="fluent-sweeper-card"
              >
                <div className="fluent-sweeper-card-header">
                  <div className="flex items-center gap-2 min-w-0">
                    <HardDriveDownload
                      size={13}
                      style={{ color: "var(--accent-text)", flexShrink: 0 }}
                    />
                    <span className="font-semibold truncate">{item.title}</span>
                  </div>
                  <span
                    data-testid={`bloat-size-${item.id}`}
                    className="num text-[12px] font-semibold shrink-0"
                    style={{ color: "var(--text-primary)" }}
                  >
                    {item.sizeLabel ?? formatBytes(item.bytes, unit)}
                  </span>
                </div>

                {/* Proportional size bar */}
                <div
                  style={{
                    height: 3,
                    width: "100%",
                    background: "var(--bar-track)",
                  }}
                >
                  <div
                    style={{
                      height: "100%",
                      width: `${pct.toFixed(1)}%`,
                      background: "var(--accent)",
                    }}
                  />
                </div>

                <div className="p-2.5 flex flex-col gap-2">
                  <div
                    className="text-[11px] truncate"
                    style={{
                      color: "var(--text-secondary)",
                      fontFamily: "var(--font-mono)",
                      userSelect: "text",
                    }}
                    title={item.path}
                  >
                    {item.path}
                  </div>

                  <div
                    className="text-[11.5px] leading-relaxed"
                    style={{ color: "var(--text-secondary)" }}
                  >
                    {t(locale, item.explanationKey)}
                  </div>

                  <div className="flex items-center justify-between gap-2 pt-0.5 flex-wrap">
                    {item.safeAction.kind === "copyCommand" ? (
                      <code
                        className="px-2 py-0.5 rounded text-[11px] truncate max-w-full"
                        style={{
                          background: "var(--bg-input)",
                          border: "1px solid var(--border-subtle)",
                          color: "var(--text-primary)",
                          fontFamily: "var(--font-mono)",
                          userSelect: "text",
                        }}
                      >
                        {item.safeAction.value}
                      </code>
                    ) : item.safeAction.kind === "launchTool" ? (
                      <span
                        className="fluent-badge"
                        style={{ fontFamily: "var(--font-mono)" }}
                      >
                        {item.safeAction.value}
                      </span>
                    ) : (
                      <span />
                    )}

                    <button
                      type="button"
                      data-testid={`bloat-action-${item.id}`}
                      className={`fluent-btn shrink-0 ${isCopied ? "fluent-btn-ok" : ""}`}
                      style={{ height: 24, fontSize: 11 }}
                      onClick={() => handleAction(item)}
                    >
                      {item.safeAction.kind === "openPath" ? (
                        <>
                          <FolderOpen size={12} />
                          {openPathLabel}
                        </>
                      ) : item.safeAction.kind === "launchTool" ? (
                        <>
                          <ExternalLink size={12} />
                          {launchToolLabel}
                        </>
                      ) : isCopied ? (
                        <>
                          <Check size={12} />
                          {t(locale, "bloat.copied")}
                        </>
                      ) : (
                        <>
                          <Copy size={12} />
                          {t(locale, "bloat.copyCommand")}
                        </>
                      )}
                    </button>
                  </div>
                </div>
              </div>
            );
          })
        )}
      </div>
    </div>
  );
}
