import { useEffect, useId, useRef, useState } from "react";
import { Plus, Settings, X } from "lucide-react";
import { t } from "../lib/i18n";
import { isTauriRuntime, saveSettings, setExplorerContextMenu } from "../lib/ipc";
import { useAppStore } from "../store/appStore";
import type { AppSettings, Locale, ThemeMode } from "../types/api";

export interface SettingsModalProps {
  open: boolean;
  onClose: () => void;
}

export function SettingsModal({ open, onClose }: SettingsModalProps) {
  const locale = useAppStore((s) => s.locale);
  const density = useAppStore((s) => s.density);
  const setDensity = useAppStore((s) => s.setDensity);
  const settings = useAppStore((s) => s.settings);
  const settingsPath = useAppStore((s) => s.settingsPath);
  const portableMode = useAppStore((s) => s.portableMode);

  const titleId = useId();
  const elevateId = useId();
  const explorerId = useId();
  const snapshotId = useId();
  const excludeInputId = useId();
  const closeBtnRef = useRef<HTMLButtonElement | null>(null);

  const [newPattern, setNewPattern] = useState("");
  const [busyExplorer, setBusyExplorer] = useState(false);

  useEffect(() => {
    if (!open) return;
    setNewPattern("");
    closeBtnRef.current?.focus();
    const onKeyDown = (e: KeyboardEvent) => {
      if (e.key === "Escape") {
        e.preventDefault();
        onClose();
      }
    };
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, [open, onClose]);

  if (!open) {
    return null;
  }

  const persistSettings = async (next: AppSettings) => {
    const store = useAppStore.getState();
    store.setSettings(next);
    if (!isTauriRuntime() || typeof saveSettings !== "function") {
      return;
    }
    try {
      const saved = await saveSettings(next);
      useAppStore.getState().setSettingsState(saved);
    } catch (err) {
      useAppStore.getState().setToastError(String(err));
    }
  };

  const handleLanguageChange = (language: Locale) => {
    void persistSettings({ ...settings, language });
  };

  const handleThemeChange = (theme: ThemeMode) => {
    void persistSettings({ ...settings, theme });
  };

  const handleAlwaysElevateToggle = (checked: boolean) => {
    void persistSettings({ ...settings, alwaysElevate: checked });
  };

  const handleSnapshotDefaultToggle = (checked: boolean) => {
    void persistSettings({ ...settings, snapshotIncludeAllFiles: checked });
  };

  const handleExplorerToggle = async (checked: boolean) => {
    if (busyExplorer) return;
    if (!isTauriRuntime() || typeof setExplorerContextMenu !== "function") {
      void persistSettings({ ...settings, explorerMenuEnabled: checked });
      return;
    }
    setBusyExplorer(true);
    try {
      const actual = await setExplorerContextMenu(checked);
      await persistSettings({ ...settings, explorerMenuEnabled: actual });
    } catch (err) {
      useAppStore.getState().setToastError(String(err));
    } finally {
      setBusyExplorer(false);
    }
  };

  const handleAddExclude = () => {
    const trimmed = newPattern.trim();
    if (!trimmed) return;
    if (!settings.excludePatterns.includes(trimmed)) {
      void persistSettings({
        ...settings,
        excludePatterns: [...settings.excludePatterns, trimmed],
      });
    }
    setNewPattern("");
  };

  const handleRemoveExclude = (pattern: string) => {
    void persistSettings({
      ...settings,
      excludePatterns: settings.excludePatterns.filter((p) => p !== pattern),
    });
  };

  return (
    <div
      className="fluent-modal-backdrop"
      onMouseDown={(e) => {
        if (e.target === e.currentTarget) {
          onClose();
        }
      }}
    >
      <div
        role="dialog"
        aria-modal="true"
        aria-labelledby={titleId}
        className="fluent-modal"
        style={{ maxWidth: 560 }}
      >
        <div
          className="flex items-center justify-between gap-2 px-4 py-2.5"
          style={{
            background: "var(--bg-toolbar)",
            borderBottom: "1px solid var(--border-subtle)",
          }}
        >
          <div className="flex items-center gap-2">
            <Settings size={14} style={{ color: "var(--accent-text)" }} />
            <h2 id={titleId} className="m-0 text-xs font-semibold">
              {t(locale, "settings.title")}
            </h2>
          </div>
          <button
            type="button"
            className="fluent-tab-close"
            aria-label={t(locale, "settings.close")}
            onClick={onClose}
          >
            <X size={13} />
          </button>
        </div>

        <div
          className="flex flex-col gap-3.5 px-4 py-3 text-xs"
          style={{ maxHeight: "76vh", overflowY: "auto" }}
        >
          <section className="flex flex-col gap-2">
            <div className="text-[11px] font-semibold" style={{ color: "var(--text-secondary)" }}>
              {t(locale, "settings.appearance")}
            </div>

            <div className="flex items-center justify-between gap-3">
              <span>{t(locale, "settings.language")}</span>
              <div className="fluent-segmented" role="group" aria-label={t(locale, "settings.language")}>
                <button
                  type="button"
                  className="fluent-segmented-item"
                  data-active={settings.language === "vi"}
                  onClick={() => handleLanguageChange("vi")}
                >
                  {t(locale, "settings.langVi")}
                </button>
                <button
                  type="button"
                  className="fluent-segmented-item"
                  data-active={settings.language === "en"}
                  onClick={() => handleLanguageChange("en")}
                >
                  {t(locale, "settings.langEn")}
                </button>
              </div>
            </div>

            <div className="flex items-center justify-between gap-3">
              <span>{t(locale, "settings.theme")}</span>
              <div className="fluent-segmented" role="group" aria-label={t(locale, "settings.theme")}>
                <button
                  type="button"
                  className="fluent-segmented-item"
                  data-active={settings.theme === "dark"}
                  onClick={() => handleThemeChange("dark")}
                >
                  {t(locale, "settings.themeDark")}
                </button>
                <button
                  type="button"
                  className="fluent-segmented-item"
                  data-active={settings.theme === "light"}
                  onClick={() => handleThemeChange("light")}
                >
                  {t(locale, "settings.themeLight")}
                </button>
              </div>
            </div>

            <div className="flex items-center justify-between gap-3">
              <span>{t(locale, "workspace.density")}</span>
              <div className="fluent-segmented" role="group" aria-label={t(locale, "workspace.density")}>
                <button
                  type="button"
                  className="fluent-segmented-item"
                  data-active={density === "compact"}
                  onClick={() => setDensity("compact")}
                >
                  {t(locale, "workspace.densityCompact")}
                </button>
                <button
                  type="button"
                  className="fluent-segmented-item"
                  data-active={density === "comfortable"}
                  onClick={() => setDensity("comfortable")}
                >
                  {t(locale, "workspace.densityComfortable")}
                </button>
              </div>
            </div>
          </section>

          <div className="fluent-menu-sep" style={{ margin: 0 }} />

          <section className="flex flex-col gap-2">
            <div className="text-[11px] font-semibold" style={{ color: "var(--text-secondary)" }}>
              {t(locale, "settings.scanning")}
            </div>

            <label htmlFor={elevateId} className="flex items-start gap-2 cursor-pointer">
              <input
                id={elevateId}
                type="checkbox"
                checked={settings.alwaysElevate}
                onChange={(e) => handleAlwaysElevateToggle(e.target.checked)}
                style={{ accentColor: "var(--accent)", marginTop: 2 }}
              />
              <span className="flex flex-col gap-0.5">
                <span>{t(locale, "settings.alwaysElevate")}</span>
                <span className="text-[10.5px]" style={{ color: "var(--text-muted)" }}>
                  {t(locale, "settings.alwaysElevateHint")}
                </span>
              </span>
            </label>

            <label htmlFor={explorerId} className="flex items-start gap-2 cursor-pointer">
              <input
                id={explorerId}
                type="checkbox"
                disabled={busyExplorer}
                checked={settings.explorerMenuEnabled}
                onChange={(e) => void handleExplorerToggle(e.target.checked)}
                style={{ accentColor: "var(--accent)", marginTop: 2 }}
              />
              <span className="flex flex-col gap-0.5">
                <span>{t(locale, "settings.explorerMenu")}</span>
                <span className="text-[10.5px]" style={{ color: "var(--text-muted)" }}>
                  {t(locale, "settings.explorerMenuHint")}
                </span>
              </span>
            </label>

            <label htmlFor={snapshotId} className="flex items-start gap-2 cursor-pointer">
              <input
                id={snapshotId}
                type="checkbox"
                checked={settings.snapshotIncludeAllFiles}
                onChange={(e) => handleSnapshotDefaultToggle(e.target.checked)}
                style={{ accentColor: "var(--accent)", marginTop: 2 }}
              />
              <span className="flex flex-col gap-0.5">
                <span>{t(locale, "settings.snapshotDefault")}</span>
                <span className="text-[10.5px]" style={{ color: "var(--text-muted)" }}>
                  {t(locale, "settings.snapshotDefaultHint")}
                </span>
              </span>
            </label>
          </section>

          <div className="fluent-menu-sep" style={{ margin: 0 }} />

          <section className="flex flex-col gap-1.5">
            <label
              htmlFor={excludeInputId}
              className="text-[11px] font-semibold"
              style={{ color: "var(--text-secondary)" }}
            >
              {t(locale, "settings.excludes")}
            </label>
            <div className="flex items-center gap-1.5">
              <input
                id={excludeInputId}
                type="text"
                className="fluent-input-plain"
                placeholder={t(locale, "settings.excludesPlaceholder")}
                value={newPattern}
                onChange={(e) => setNewPattern(e.target.value)}
                onKeyDown={(e) => {
                  if (e.key === "Enter") {
                    e.preventDefault();
                    handleAddExclude();
                  }
                }}
              />
              <button
                type="button"
                className="fluent-btn fluent-btn-primary"
                disabled={!newPattern.trim()}
                onClick={handleAddExclude}
              >
                <Plus size={12} />
                {t(locale, "settings.excludesAdd")}
              </button>
            </div>

            {settings.excludePatterns.length === 0 ? (
              <div className="text-[11px]" style={{ color: "var(--text-muted)" }}>
                {t(locale, "settings.excludesEmpty")}
              </div>
            ) : (
              <div
                className="flex flex-wrap gap-1.5 p-2 rounded"
                style={{
                  background: "var(--bg-input)",
                  border: "1px solid var(--border-subtle)",
                  maxHeight: 110,
                  overflowY: "auto",
                }}
              >
                {settings.excludePatterns.map((pattern) => (
                  <span
                    key={pattern}
                    className="fluent-badge"
                    style={{ height: 22, padding: "0 6px", fontFamily: "var(--font-mono)" }}
                  >
                    <span>{pattern}</span>
                    <button
                      type="button"
                      className="fluent-tab-close"
                      style={{ width: 15, height: 15 }}
                      aria-label={t(locale, "settings.excludesRemove", { pattern })}
                      onClick={() => handleRemoveExclude(pattern)}
                    >
                      <X size={10} />
                    </button>
                  </span>
                ))}
              </div>
            )}
          </section>

          <div className="fluent-menu-sep" style={{ margin: 0 }} />

          <section className="flex flex-col gap-1">
            <div className="flex items-center justify-between gap-2">
              <span className="text-[11px] font-semibold" style={{ color: "var(--text-secondary)" }}>
                {t(locale, "settings.storage")}
              </span>
              <span
                className={portableMode ? "fluent-badge fluent-badge-accent" : "fluent-badge"}
              >
                {portableMode
                  ? t(locale, "settings.modePortable")
                  : t(locale, "settings.modeStandard")}
              </span>
            </div>
            <div
              className="fluent-modal-paths"
              style={{ maxHeight: 48, userSelect: "text" }}
              title={settingsPath}
            >
              {settingsPath || "settings.json"}
            </div>
            <div className="text-[10.5px]" style={{ color: "var(--text-muted)" }}>
              {t(locale, "settings.shortcuts")}
            </div>
          </section>
        </div>

        <div
          className="flex items-center justify-end gap-2 px-4 py-2.5"
          style={{
            background: "var(--bg-surface-alt)",
            borderTop: "1px solid var(--border-subtle)",
          }}
        >
          <button
            ref={closeBtnRef}
            type="button"
            className="fluent-btn fluent-btn-primary"
            onClick={onClose}
          >
            {t(locale, "settings.close")}
          </button>
        </div>
      </div>
    </div>
  );
}
