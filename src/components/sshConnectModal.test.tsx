import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import {
  formatSshCommandFromFields,
  parseSshCommandInput,
  SshConnectModal,
} from "./SshConnectModal";

vi.mock("../lib/ipc", () => ({
  isTauriRuntime: () => false,
  listSshHosts: vi.fn().mockResolvedValue([]),
  pickOpenFile: vi.fn().mockResolvedValue(null),
}));

describe("SshConnectModal", () => {
  beforeEach(() => {
    window.localStorage.clear();
  });

  afterEach(() => {
    cleanup();
  });

  it("parses full ssh command with Windows key path, port, and user@host", () => {
    expect(
      parseSshCommandInput(
        'ssh -i "C:\\Users\\Alice Smith\\.ssh\\id_ed25519" -p 2222 ubuntu@10.0.0.5',
      ),
    ).toEqual({
      host: "10.0.0.5",
      user: "ubuntu",
      port: "2222",
      identityFile: "C:\\Users\\Alice Smith\\.ssh\\id_ed25519",
    });

    expect(
      parseSshCommandInput("ssh -i C:\\Users\\Dev\\.ssh\\server_key deploy@203.0.113.10"),
    ).toEqual({
      host: "203.0.113.10",
      user: "deploy",
      port: undefined,
      identityFile: "C:\\Users\\Dev\\.ssh\\server_key",
    });
  });

  it("formats manual fields back into a single ssh command", () => {
    expect(
      formatSshCommandFromFields({
        host: "203.0.113.10",
        user: "deploy",
        port: "2222",
        identityFile: "C:\\Users\\Dev\\.ssh\\server_key",
      }),
    ).toBe("ssh -i C:\\Users\\Dev\\.ssh\\server_key -p 2222 deploy@203.0.113.10");
  });

  it("starts with single quick SSH command input, expands manual fields on toggle, and persists saved servers locally", async () => {
    const onConnect = vi.fn().mockResolvedValue(undefined);
    const onClose = vi.fn();

    const { rerender } = render(
      <SshConnectModal open={true} onClose={onClose} onConnect={onConnect} />,
    );

    // Default state: quick command visible, manual fields collapsed
    const quickInput = screen.getByLabelText("SSH Command or Host");
    expect(quickInput).toBeTruthy();
    expect(screen.queryByLabelText("Host / Alias")).toBeNull();

    // Paste full SSH command
    fireEvent.change(quickInput, {
      target: { value: "ssh -i C:\\Users\\Dev\\.ssh\\server_key deploy@203.0.113.10" },
    });

    // Live parsed preview badge should appear
    expect(screen.getByText("deploy@203.0.113.10")).toBeTruthy();
    expect(screen.getByText("server_key")).toBeTruthy();

    // Expand manual fields and verify they are synced
    fireEvent.click(screen.getByRole("button", { name: /Manual fields/i }));
    expect((screen.getByLabelText("Host / Alias") as HTMLInputElement).value).toBe("203.0.113.10");
    expect((screen.getByLabelText("User (optional)") as HTMLInputElement).value).toBe("deploy");
    expect((screen.getByLabelText("Identity File (-i, optional)") as HTMLInputElement).value).toBe(
      "C:\\Users\\Dev\\.ssh\\server_key",
    );

    // Give it a custom label and submit
    fireEvent.change(screen.getByPlaceholderText(/Label \(optional/i), {
      target: { value: "Edge Box" },
    });
    fireEvent.click(screen.getByRole("button", { name: /Scan via SSH/i }));

    await waitFor(() => {
      expect(onConnect).toHaveBeenCalledWith({
        host: "203.0.113.10",
        user: "deploy",
        port: null,
        identityFile: "C:\\Users\\Dev\\.ssh\\server_key",
        remotePath: "/",
        oneFileSystem: true,
        readOnly: true,
      });
    });

    // Reopen modal and confirm saved server appears and can be removed
    rerender(<SshConnectModal open={false} onClose={onClose} onConnect={onConnect} />);
    rerender(<SshConnectModal open={true} onClose={onClose} onConnect={onConnect} />);

    expect(screen.getByText("Saved Servers")).toBeTruthy();
    expect(screen.getByText("Edge Box")).toBeTruthy();

    fireEvent.click(screen.getByRole("button", { name: "Remove saved server" }));
    expect(screen.queryByText("Edge Box")).toBeNull();
  });
});
