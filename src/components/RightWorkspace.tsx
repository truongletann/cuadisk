import {
  BarChart3,
  Clock,
  CopyCheck,
  FileText,
  FolderTree,
  HardDriveDownload,
  PieChart,
  Search,
  Sparkles,
  Users,
} from "lucide-react";
import { t } from "../lib/i18n";
import { useAppStore } from "../store/appStore";
import type { ViewTab } from "../types/api";
import { AgeTab } from "./tabs/AgeTab";
import { ChartsTab } from "./tabs/ChartsTab";
import { DetailsTab } from "./tabs/DetailsTab";
import { DevSweeperTab } from "./tabs/DevSweeperTab";
import { DuplicatesTab } from "./tabs/DuplicatesTab";
import { ExtensionsTab } from "./tabs/ExtensionsTab";
import { FileViewTab } from "./tabs/FileViewTab";
import { SearchTab } from "./tabs/SearchTab";
import { UsersTab } from "./tabs/UsersTab";

export interface RightWorkspaceProps {
  tabId: string;
  scanId: string;
  scopeNodeId: number;
  rootId: number;
}

interface ViewTabMeta {
  id: ViewTab;
  labelKey: string;
  Icon: typeof FolderTree;
  upcomingTask?: string;
}

const VIEW_TABS: ViewTabMeta[] = [
  { id: "details", labelKey: "tab.details", Icon: FolderTree },
  { id: "fileView", labelKey: "tab.fileView", Icon: FileText },
  { id: "charts", labelKey: "tab.charts", Icon: PieChart },
  { id: "extensions", labelKey: "tab.extensions", Icon: BarChart3 },
  { id: "age", labelKey: "tab.age", Icon: Clock },
  { id: "users", labelKey: "tab.users", Icon: Users },
  { id: "search", labelKey: "tab.search", Icon: Search },
  { id: "duplicates", labelKey: "tab.duplicates", Icon: CopyCheck },
  { id: "devSweeper", labelKey: "tab.devSweeper", Icon: Sparkles },
  { id: "windowsBloat", labelKey: "tab.windowsBloat", Icon: HardDriveDownload, upcomingTask: "Task 14" },
];

export function RightWorkspace({ tabId, scanId, scopeNodeId, rootId }: RightWorkspaceProps) {
  const locale = useAppStore((s) => s.locale);
  const activeView = useAppStore((s) => s.activeView);
  const setActiveView = useAppStore((s) => s.setActiveView);
  const rootPath = useAppStore(
    (s) => s.tabs.find((tab) => tab.id === tabId)?.rootPath ?? "",
  );

  const currentMeta = VIEW_TABS.find((tab) => tab.id === activeView) ?? VIEW_TABS[0];

  return (
    <section className="fluent-split-right">
      <div
        className="fluent-viewbar"
        role="tablist"
        aria-label="Analysis views"
        style={{ overflowX: "auto" }}
      >
        {VIEW_TABS.map(({ id, labelKey, Icon }) => (
          <button
            key={id}
            type="button"
            role="tab"
            aria-selected={activeView === id}
            className="fluent-viewtab"
            data-active={activeView === id}
            onClick={() => setActiveView(id)}
          >
            <Icon size={12} />
            {t(locale, labelKey)}
          </button>
        ))}
      </div>

      {activeView === "details" ? (
        <DetailsTab
          tabId={tabId}
          scanId={scanId}
          scopeNodeId={scopeNodeId}
          rootId={rootId}
        />
      ) : activeView === "fileView" ? (
        <FileViewTab
          tabId={tabId}
          scanId={scanId}
          scopeNodeId={scopeNodeId}
          rootId={rootId}
        />
      ) : activeView === "charts" ? (
        <ChartsTab
          tabId={tabId}
          scanId={scanId}
          scopeNodeId={scopeNodeId}
          rootId={rootId}
        />
      ) : activeView === "extensions" ? (
        <ExtensionsTab
          tabId={tabId}
          scanId={scanId}
          scopeNodeId={scopeNodeId}
          rootId={rootId}
        />
      ) : activeView === "age" ? (
        <AgeTab
          tabId={tabId}
          scanId={scanId}
          scopeNodeId={scopeNodeId}
          rootId={rootId}
        />
      ) : activeView === "users" ? (
        <UsersTab
          tabId={tabId}
          scanId={scanId}
          scopeNodeId={scopeNodeId}
          rootId={rootId}
        />
      ) : activeView === "search" ? (
        <SearchTab
          tabId={tabId}
          scanId={scanId}
          scopeNodeId={scopeNodeId}
          rootId={rootId}
        />
      ) : activeView === "duplicates" ? (
        <DuplicatesTab
          tabId={tabId}
          scanId={scanId}
          scopeNodeId={scopeNodeId}
          rootId={rootId}
        />
      ) : activeView === "devSweeper" ? (
        <DevSweeperTab
          tabId={tabId}
          scanId={scanId}
          scopeNodeId={scopeNodeId}
          rootId={rootId}
        />
      ) : (
        <div className="flex flex-1 flex-col items-center justify-center gap-2 p-6">
          <currentMeta.Icon size={24} style={{ color: "var(--accent-text)", opacity: 0.75 }} />
          <div className="text-xs font-semibold" style={{ color: "var(--text-primary)" }}>
            {t(locale, currentMeta.labelKey)}
          </div>
          <div className="text-[11px]" style={{ color: "var(--text-secondary)" }}>
            {t(locale, "scan.scopeRoot")}: {rootPath}
          </div>
          <div className="text-[11px]" style={{ color: "var(--text-muted)" }}>
            {t(locale, "placeholder.upcoming", {
              view: t(locale, currentMeta.labelKey),
              task: currentMeta.upcomingTask ?? "upcoming task",
            })}
          </div>
        </div>
      )}
    </section>
  );
}
