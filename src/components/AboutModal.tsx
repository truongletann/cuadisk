import { useEffect, useId, useState } from "react";
import {
  CheckCircle2,
  Cpu,
  HardDrive,
  Info,
  Keyboard,
  RefreshCw,
  Settings,
  ShieldCheck,
  X,
} from "lucide-react";
import appIconUrl from "../assets/app-icon.png";
import { t } from "../lib/i18n";
import { useAppStore } from "../store/appStore";

export type AboutModalTab = "about" | "shortcuts" | "updates";

export interface AboutModalProps {
  open: boolean;
  initialTab?: AboutModalTab;
  onClose: () => void;
  onOpenSettings?: () => void;
}

const APP_VERSION = "0.1.0";

function buildShortcuts(mod: string, trashName: string): Array<{ keys: string; labelKey: string }> {
  const isMac = mod === "⌘";
  return [
    { keys: `${mod} + F`, labelKey: "overview.shortcut.filter" },
    { keys: isMac ? "⌘ + ↑" : "Alt + ↑", labelKey: "overview.shortcut.upParent" },
    { keys: isMac ? "⌘ + R / F5" : "F5", labelKey: "overview.shortcut.rescan" },
    { keys: `${mod} + ,`, labelKey: "overview.shortcut.settings" },
    {
      keys: "Del",
      labelKey: trashName === "Trash" ? "overview.shortcut.trash" : "overview.shortcut.recycle",
    },
    { keys: "Shift + Del", labelKey: "overview.shortcut.permanent" },
    { keys: "Esc", labelKey: "about.shortcut.close" },
  ];
}

export function AboutModal({
  open,
  initialTab = "about",
  onClose,
  onOpenSettings,
}: AboutModalProps) {
  const locale = useAppStore((s) => s.locale);
  const platform = useAppStore((s) => s.platform);
  const diskAccess = useAppStore((s) => s.diskAccess);
  const isElevated = useAppStore((s) => s.isElevated);
  const portableMode = useAppStore((s) => s.portableMode);
  const titleId = useId();
  const [tab, setTab] = useState<AboutModalTab>(initialTab);
  const [checkedAt, setCheckedAt] = useState<string | null>(null);

  const isMac = platform.os === "macos";
  const fdaGranted = diskAccess ? diskAccess.granted : isElevated;
  const shortcuts = buildShortcuts(platform.shortcutModifier, platform.trashName);

  useEffect(() => {
    if (!open) return;
    setTab(initialTab);
    setCheckedAt(null);
    const onKeyDown = (e: KeyboardEvent) => {
      if (e.key === "Escape") {
        e.preventDefault();
        onClose();
      }
    };
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, [initialTab, onClose, open]);

  if (!open) return null;

  const privilegeGranted =
    platform.elevationModel === "fullDiskAccess" ? fdaGranted : isElevated;
  const privilegeText =
    platform.elevationModel === "fullDiskAccess"
      ? fdaGranted
        ? t(locale, "fda.ready")
        : t(locale, "fda.notGranted")
      : isElevated
        ? t(locale, "badge.adminMft")
        : t(locale, "badge.standardMode");
  const storageModeText = platform.supportsPortableMode
    ? portableMode
      ? "Portable"
      : "Standard (%APPDATA%)"
    : isMac
      ? "~/Library/Application Support/cuadisk"
      : "XDG Config";

  return (
    <div
      className="fluent-modal-backdrop"
      role="presentation"
      onMouseDown={(e) => {
        if (e.target === e.currentTarget) onClose();
      }}
    >
      <div
        role="dialog"
        aria-modal="true"
        aria-labelledby={titleId}
        className="fluent-modal"
        style={{ width: 480, maxWidth: "calc(100vw - 32px)" }}
      >
        <div
          className="flex items-center justify-between gap-2 px-4 py-3"
          style={{ borderBottom: "1px solid var(--border-subtle)" }}
        >
          <div className="flex items-center gap-2">
            <Info size={15} style={{ color: "var(--accent-text)" }} />
            <h2 id={titleId} className="m-0 text-[13.5px] font-semibold">
              {t(locale, "about.title")}
            </h2>
          </div>
          <button
            type="button"
            className="fluent-tab-close"
            aria-label={t(locale, "settings.close")}
            onClick={onClose}
          >
            <X size={14} />
          </button>
        </div>

        <div
          className="flex items-center gap-1 px-4 pt-2.5 pb-0"
          role="tablist"
          aria-label={t(locale, "about.title")}
          style={{ borderBottom: "1px solid var(--border-subtle)" }}
        >
          {(
            [
              { id: "about", labelKey: "about.tabAbout", Icon: Info },
              { id: "shortcuts", labelKey: "about.tabShortcuts", Icon: Keyboard },
              { id: "updates", labelKey: "about.tabUpdates", Icon: RefreshCw },
            ] as const
          ).map(({ id, labelKey, Icon }) => (
            <button
              key={id}
              type="button"
              role="tab"
              aria-selected={tab === id}
              className="fluent-view-tab"
              data-active={tab === id}
              onClick={() => setTab(id)}
            >
              <Icon size={12} />
              {t(locale, labelKey)}
            </button>
          ))}
        </div>

        <div className="flex flex-col gap-3.5 p-4">
          {tab === "about" && (
            <>
              <div className="flex items-center gap-3.5">
                <img
                  src={appIconUrl}
                  alt="cuadisk"
                  width={52}
                  height={52}
                  style={{ width: 52, height: 52, borderRadius: 12, flexShrink: 0 }}
                />
                <div className="min-w-0">
                  <div className="flex items-center gap-2">
                    <span className="text-[17px] font-bold tracking-tight">cuadisk</span>
                    <span className="fluent-badge fluent-badge-accent num">v{APP_VERSION}</span>
                  </div>
                  <p className="m-0 mt-0.5 text-[12px]" style={{ color: "var(--text-secondary)" }}>
                    {isMac ? t(locale, "app.taglineMacos") : t(locale, "app.tagline")}
                  </p>
                </div>
              </div>

              <div
                className="grid grid-cols-2 gap-2 rounded-lg p-3"
                style={{
                  background: "var(--bg-surface-alt)",
                  border: "1px solid var(--border-subtle)",
                }}
              >
                <div className="flex items-start gap-2">
                  <Cpu size={13} className="mt-0.5 shrink-0" style={{ color: "var(--accent-text)" }} />
                  <div>
                    <div className="text-[10.5px] font-semibold" style={{ color: "var(--text-muted)" }}>
                      {t(locale, "about.engineLabel")}
                    </div>
                    <div className="text-[11.5px] font-medium">
                      {isMac ? t(locale, "about.engineMacos") : "Rust · Tauri v2 · NTFS MFT"}
                    </div>
                  </div>
                </div>
                <div className="flex items-start gap-2">
                  <ShieldCheck
                    size={13}
                    className="mt-0.5 shrink-0"
                    style={{
                      color: privilegeGranted ? "var(--status-ok-text)" : "var(--status-warn-text)",
                    }}
                  />
                  <div>
                    <div className="text-[10.5px] font-semibold" style={{ color: "var(--text-muted)" }}>
                      {t(locale, "about.privilegeLabel")}
                    </div>
                    <div className="text-[11.5px] font-medium">{privilegeText}</div>
                  </div>
                </div>
                <div className="flex items-start gap-2">
                  <HardDrive size={13} className="mt-0.5 shrink-0" style={{ color: "var(--accent-text)" }} />
                  <div>
                    <div className="text-[10.5px] font-semibold" style={{ color: "var(--text-muted)" }}>
                      {t(locale, "about.storageMode")}
                    </div>
                    <div className="text-[11.5px] font-medium">{storageModeText}</div>
                  </div>
                </div>
                <div className="flex items-start gap-2">
                  <CheckCircle2 size={13} className="mt-0.5 shrink-0" style={{ color: "var(--status-ok-text)" }} />
                  <div>
                    <div className="text-[10.5px] font-semibold" style={{ color: "var(--text-muted)" }}>
                      {t(locale, "about.privacyLabel")}
                    </div>
                    <div className="text-[11.5px] font-medium">{t(locale, "about.privacyValue")}</div>
                  </div>
                </div>
              </div>

              <p className="m-0 text-[11.5px] leading-relaxed" style={{ color: "var(--text-secondary)" }}>
                {isMac ? t(locale, "about.descriptionMacos") : t(locale, "about.description")}
              </p>
            </>
          )}

          {tab === "shortcuts" && (
            <div className="flex flex-col gap-2">
              {shortcuts.map((item) => (
                <div
                  key={item.keys}
                  className="flex items-center justify-between gap-3 rounded px-2.5 py-1.5"
                  style={{
                    background: "var(--bg-surface-alt)",
                    border: "1px solid var(--border-subtle)",
                  }}
                >
                  <span className="text-[12px]" style={{ color: "var(--text-primary)" }}>
                    {t(locale, item.labelKey)}
                  </span>
                  <kbd className="fluent-kbd">{item.keys}</kbd>
                </div>
              ))}
            </div>
          )}

          {tab === "updates" && (
            <div className="flex flex-col gap-3">
              <div
                className="flex items-center justify-between gap-3 rounded-lg p-3"
                style={{
                  background: "var(--bg-surface-alt)",
                  border: "1px solid var(--border-subtle)",
                }}
              >
                <div className="flex items-center gap-2.5">
                  <CheckCircle2 size={18} style={{ color: "var(--status-ok-text)", flexShrink: 0 }} />
                  <div>
                    <div className="text-[12.5px] font-semibold">
                      {isMac
                        ? `cuadisk v${APP_VERSION} · macOS App Bundle`
                        : `cuadisk v${APP_VERSION} · Windows x64 Portable`}
                    </div>
                    <div className="text-[11px]" style={{ color: "var(--text-secondary)" }}>
                      {checkedAt
                        ? t(locale, isMac ? "about.updatesCheckedMacos" : "about.updatesChecked", {
                            time: checkedAt,
                          })
                        : t(
                            locale,
                            isMac ? "about.updatesOfflineNoteMacos" : "about.updatesOfflineNote",
                          )}
                    </div>
                  </div>
                </div>
                <button
                  type="button"
                  className="fluent-btn shrink-0"
                  onClick={() => setCheckedAt(new Date().toLocaleTimeString())}
                >
                  <RefreshCw size={12} />
                  {t(locale, "about.checkNow")}
                </button>
              </div>
              <p className="m-0 text-[11.5px] leading-relaxed" style={{ color: "var(--text-muted)" }}>
                {isMac ? t(locale, "about.updatesDetailMacos") : t(locale, "about.updatesDetail")}
              </p>
            </div>
          )}
        </div>

        <div
          className="flex items-center justify-between gap-2 px-4 py-2.5"
          style={{
            background: "var(--bg-surface-alt)",
            borderTop: "1px solid var(--border-subtle)",
          }}
        >
          {onOpenSettings ? (
            <button
              type="button"
              className="fluent-btn"
              onClick={() => {
                onClose();
                onOpenSettings();
              }}
            >
              <Settings size={12} />
              {t(locale, "action.settings")}
            </button>
          ) : (
            <span />
          )}
          <button type="button" className="fluent-btn fluent-btn-primary" onClick={onClose}>
            {t(locale, "settings.close")}
          </button>
        </div>
      </div>
    </div>
  );
}
