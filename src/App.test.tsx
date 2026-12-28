import { cleanup, render, screen } from "@testing-library/react";
import { afterEach, describe, expect, it } from "vitest";
import App from "./App";
import { resetAppStore, useAppStore } from "./store/appStore";

describe("App", () => {
  afterEach(() => {
    cleanup();
    resetAppStore();
  });

  it("renders the cuadisk heading", () => {
    render(<App />);
    expect(screen.getByRole("heading", { name: "cuadisk" })).toBeInTheDocument();
  });

  it("unconditionally prevents default browser reload on bare F5", () => {
    render(<App />);

    // No active tab
    const noTabEvent = new KeyboardEvent("keydown", { key: "F5", cancelable: true });
    window.dispatchEvent(noTabEvent);
    expect(noTabEvent.defaultPrevented).toBe(true);

    // Scanning tab
    useAppStore.getState().openScanTab({ scanId: "scan-1", targets: ["D:\\Work"] });
    const scanningEvent = new KeyboardEvent("keydown", { key: "F5", cancelable: true });
    window.dispatchEvent(scanningEvent);
    expect(scanningEvent.defaultPrevented).toBe(true);

    // Snapshot tab
    useAppStore.getState().completeScan({
      scanId: "scan-1",
      rootPath: "D:\\Work",
      targets: ["D:\\Work"],
      mode: "win32",
      rootId: 0,
      totalFiles: 1,
      totalFolders: 0,
      totalLogicalBytes: 10,
      totalAllocatedBytes: 10,
      elapsedMs: 1,
      hasFilter: false,
      isSnapshot: true,
    });
    const snapshotEvent = new KeyboardEvent("keydown", { key: "F5", cancelable: true });
    window.dispatchEvent(snapshotEvent);
    expect(snapshotEvent.defaultPrevented).toBe(true);
  });
});
