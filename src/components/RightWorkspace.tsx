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
import { WindowsBloatTab } from "./tabs/WindowsBloatTab";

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
  { id: "windowsBloat", labelKey: "tab.windowsBloat", Icon: HardDriveDownload },
];

export function RightWorkspace({ tabId, scanId, scopeNodeId, rootId }: RightWorkspaceProps) {
  const locale = useAppStore((s) => s.locale);
  const platform = useAppStore((s) => s.platform);
  const activeView = useAppStore((s) => s.activeView);
  const setActiveView = useAppStore((s) => s.setActiveView);

  return (
    <section className="fluent-split-right">
      <div
        className="fluent-viewbar"
        role="tablist"
        aria-label="Analysis views"
        style={{ overflowX: "auto" }}
      >
        {VIEW_TABS.map(({ id, labelKey, Icon }, idx) => {
          const resolvedLabelKey =
            id === "windowsBloat" && platform.os !== "windows" ? "tab.systemBloat" : labelKey;
          return (
            <span key={id} className="inline-flex items-center">
              {idx === 3 && <span className="fluent-viewbar-sep" aria-hidden="true" />}
              <button
                type="button"
                role="tab"
                aria-selected={activeView === id}
                className="fluent-viewtab"
                data-active={activeView === id}
                onClick={() => setActiveView(id)}
              >
                <Icon size={12} />
                {t(locale, resolvedLabelKey)}
              </button>
            </span>
          );
        })}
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
        <WindowsBloatTab tabId={tabId} scanId={scanId} />
      )}
    </section>
  );
}
