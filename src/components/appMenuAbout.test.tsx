import { cleanup, fireEvent, render, screen, within } from "@testing-library/react";
import { afterEach, describe, expect, it } from "vitest";
import App from "../App";
import { resetAppStore, useAppStore } from "../store/appStore";

describe("Hamburger App Menu & About/Updates Modal", () => {
  afterEach(() => {
    cleanup();
    resetAppStore();
  });

  it("opens full application menu from hamburger button and launches About, Shortcuts, Updates, and Settings", () => {
    render(<App />);

    const menuBtn = screen.getByRole("button", { name: "Menu" });
    fireEvent.click(menuBtn);

    // Menu opens (NOT Settings directly!)
    expect(screen.getByRole("menu", { name: "Application Menu" })).toBeTruthy();
    expect(screen.queryByRole("dialog")).toBeNull();

    // Contains Scan, Data, Preferences, Help, Exit entries
    expect(screen.getByRole("menuitem", { name: /Browse Folder/i })).toBeTruthy();
    expect(screen.getByRole("menuitem", { name: /Connect SSH Server/i })).toBeTruthy();
    expect(screen.getByRole("menuitem", { name: /Check for Updates/i })).toBeTruthy();
    expect(screen.getByRole("menuitem", { name: /About cuadisk/i })).toBeTruthy();
    expect(screen.getByRole("menuitem", { name: /Exit/i })).toBeTruthy();

    // Open Updates tab inside About modal
    fireEvent.click(screen.getByRole("menuitem", { name: /Check for Updates/i }));
    expect(screen.getByRole("dialog")).toBeTruthy();
    expect(screen.getByRole("tab", { name: "Updates" }).getAttribute("aria-selected")).toBe("true");
    expect(screen.getByText(/cuadisk v0\.1\.0/i)).toBeTruthy();

    // Click Check Now
    fireEvent.click(screen.getByRole("button", { name: /Check Now/i }));
    expect(screen.getByText(/Verified local portable build/i)).toBeTruthy();

    // Switch to About tab
    fireEvent.click(screen.getByRole("tab", { name: "About" }));
    expect(screen.getByText(/100% Offline/i)).toBeTruthy();

    // Switch to Shortcuts tab
    fireEvent.click(screen.getByRole("tab", { name: "Shortcuts" }));
    expect(screen.getByText("Ctrl + F")).toBeTruthy();

    // Close modal cleanly
    const dialog = screen.getByRole("dialog");
    fireEvent.click(within(dialog).getAllByRole("button", { name: "Close" })[0]);
    expect(screen.queryByRole("dialog")).toBeNull();
  });

  it("renders redesigned Launch Home screen with Local Volumes and Storage Allocation ring", () => {
    useAppStore.getState().setDrives([
      {
        root: "C:\\",
        label: "Windows",
        fsType: "NTFS",
        totalBytes: 1_000_000_000_000,
        freeBytes: 650_000_000_000,
        clusterSize: 4096,
        mftEligible: true,
      },
      {
        root: "D:\\",
        label: "DATA",
        fsType: "NTFS",
        totalBytes: 256_000_000_000,
        freeBytes: 150_000_000_000,
        clusterSize: 4096,
        mftEligible: true,
      },
    ]);

    render(<App />);
    expect(screen.getByRole("heading", { name: "cuadisk" })).toBeTruthy();
    expect(screen.getByText("Local Volumes")).toBeTruthy();
    expect(screen.getByText("Storage Allocation")).toBeTruthy();
    expect(screen.getByLabelText("Storage Allocation")).toBeTruthy();
    expect(screen.getByText("Safety Tiers & Shortcuts")).toBeTruthy();
  });
});
