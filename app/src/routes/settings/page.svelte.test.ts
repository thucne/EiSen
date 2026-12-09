import { fireEvent, render, screen, waitFor } from "@testing-library/svelte";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

const h = vi.hoisted(() => ({
  invoke: vi.fn(),
  enable: vi.fn(),
  disable: vi.fn(),
}));

vi.mock("@tauri-apps/api/core", () => ({ invoke: h.invoke }));
vi.mock("@tauri-apps/api/event", () => ({
  listen: () => Promise.resolve(() => {}),
}));
vi.mock("@tauri-apps/plugin-autostart", () => ({
  enable: h.enable,
  disable: h.disable,
}));
vi.mock("@tauri-apps/plugin-dialog", () => ({
  open: vi.fn().mockResolvedValue(undefined),
}));
vi.mock("$app/navigation", () => ({
  goto: vi.fn().mockResolvedValue(undefined),
}));

import { get } from "svelte/store";
import { i18n, setLang } from "$lib/i18n";
import { vi as viDict } from "$lib/i18n/vi";
import SettingsPage from "./+page.svelte";

const CFG = {
  lang: "En",
  save_dir: "/tmp/captures",
  launch_at_login: false,
  hotkey: "DoubleOption",
  play_sounds: true,
  show_thumbnail: true,
  thumbnail_duration: 1.5,
  pen_smoothing: "Medium",
};

beforeEach(() => {
  setLang("en");
  h.invoke.mockReset();
  h.enable.mockReset().mockResolvedValue(undefined);
  h.disable.mockReset().mockResolvedValue(undefined);
  h.invoke.mockImplementation((cmd: string) => {
    if (cmd === "cmd_get_config") return Promise.resolve(CFG);
    return Promise.resolve(undefined); // cmd_set_config and initLang's call
  });
});

const originalUserAgent = navigator.userAgent;

function deferred<T>() {
  let resolve!: (value: T) => void;
  let reject!: (reason?: unknown) => void;
  const promise = new Promise<T>((res, rej) => {
    resolve = res;
    reject = rej;
  });
  return { promise, resolve, reject };
}

afterEach(() => {
  Object.defineProperty(navigator, "userAgent", {
    configurable: true,
    value: originalUserAgent,
  });
});

describe("settings autostart toggle contract", () => {
  it("enables autostart then persists launch_at_login=true", async () => {
    render(SettingsPage);
    const toggle = (await screen.findByRole("checkbox", { name: "Launch at login" })) as HTMLInputElement;
    toggle.checked = true;
    fireEvent.change(toggle);
    await waitFor(() => expect(h.enable).toHaveBeenCalledTimes(1));
    await waitFor(() => {
      expect(h.invoke).toHaveBeenCalledWith("cmd_set_config", {
        cfg: { ...CFG, launch_at_login: true },
      });
    });
    expect(h.disable).not.toHaveBeenCalled();
  });

  it("disables autostart then persists launch_at_login=false", async () => {
    render(SettingsPage);
    const toggle = (await screen.findByRole("checkbox", { name: "Launch at login" })) as HTMLInputElement;
    toggle.checked = false;
    fireEvent.change(toggle);
    await waitFor(() => expect(h.disable).toHaveBeenCalledTimes(1));
    await waitFor(() => {
      expect(h.invoke).toHaveBeenCalledWith("cmd_set_config", {
        cfg: { ...CFG, launch_at_login: false },
      });
    });
    expect(h.enable).not.toHaveBeenCalled();
  });

  it("restores the previous OS state when enabling autostart cannot be persisted", async () => {
    h.invoke.mockImplementation((cmd: string) => {
      if (cmd === "cmd_get_config") return Promise.resolve(CFG);
      if (cmd === "cmd_set_config") return Promise.reject("persist failed");
      return Promise.resolve(undefined);
    });
    render(SettingsPage);
    const toggle = (await screen.findByRole("checkbox", { name: "Launch at login" })) as HTMLInputElement;
    toggle.checked = true;
    fireEvent.change(toggle);

    await waitFor(() => {
      expect(h.enable).toHaveBeenCalledTimes(1);
      expect(h.disable).toHaveBeenCalledTimes(1);
      expect(screen.getByRole("status")).toHaveTextContent("persist failed");
    });
    expect(toggle.checked).toBe(false);
    const setConfigCall = h.invoke.mock.calls.findIndex(([cmd]) => cmd === "cmd_set_config");
    expect(h.enable.mock.invocationCallOrder[0]).toBeLessThan(
      h.invoke.mock.invocationCallOrder[setConfigCall],
    );
    expect(h.disable.mock.invocationCallOrder[0]).toBeGreaterThan(
      h.invoke.mock.invocationCallOrder[setConfigCall],
    );
  });

  it("restores autostart when disabling it cannot be persisted", async () => {
    h.invoke.mockImplementation((cmd: string) => {
      if (cmd === "cmd_get_config") return Promise.resolve({ ...CFG, launch_at_login: true });
      if (cmd === "cmd_set_config") return Promise.reject("persist failed");
      return Promise.resolve(undefined);
    });
    render(SettingsPage);
    const toggle = (await screen.findByRole("checkbox", { name: "Launch at login" })) as HTMLInputElement;
    toggle.checked = false;
    fireEvent.change(toggle);

    await waitFor(() => {
      expect(h.disable).toHaveBeenCalledTimes(1);
      expect(h.enable).toHaveBeenCalledTimes(1);
      expect(screen.getByRole("status")).toHaveTextContent("persist failed");
    });
    expect(toggle.checked).toBe(true);
  });

  it("toggles sound effects and persists play_sounds=false", async () => {
    render(SettingsPage);
    const toggle = (await screen.findByRole("checkbox", { name: "Sound effects" })) as HTMLInputElement;
    expect(toggle.checked).toBe(true);
    toggle.checked = false;
    fireEvent.change(toggle);
    await waitFor(() => {
      expect(h.invoke).toHaveBeenCalledWith("cmd_set_config", {
        cfg: { ...CFG, play_sounds: false },
      });
    });
  });
});

describe("serialized config updates", () => {
  it("saves rapid changes in order using the latest confirmed snapshot", async () => {
    const firstWrite = deferred<typeof CFG>();
    const snapshots: typeof CFG[] = [];
    h.invoke.mockImplementation((cmd: string, args?: { cfg?: typeof CFG }) => {
      if (cmd === "cmd_get_config") return Promise.resolve(CFG);
      if (cmd === "cmd_set_config") {
        const snapshot = args?.cfg ?? CFG;
        snapshots.push(snapshot);
        return snapshots.length === 1 ? firstWrite.promise : Promise.resolve(snapshot);
      }
      return Promise.resolve(undefined);
    });
    render(SettingsPage);
    const sound = (await screen.findByRole("checkbox", { name: "Sound effects" })) as HTMLInputElement;
    const duration = (await screen.findByRole("combobox", { name: "Thumbnail duration" })) as HTMLSelectElement;
    sound.checked = false;
    fireEvent.change(sound);
    fireEvent.change(duration, { target: { value: "3" } });

    await waitFor(() => expect(snapshots).toHaveLength(1));
    expect(snapshots[0]).toEqual({ ...CFG, play_sounds: false });
    firstWrite.resolve(snapshots[0]);
    await waitFor(() => expect(snapshots).toHaveLength(2));
    expect(snapshots[1]).toEqual({
      ...CFG,
      play_sounds: false,
      thumbnail_duration: 3,
    });
  });

  it("queues reset behind a pending settings save", async () => {
    const firstWrite = deferred<typeof CFG>();
    const calls: string[] = [];
    h.invoke.mockImplementation((cmd: string) => {
      if (cmd === "cmd_get_config") return Promise.resolve(CFG);
      if (cmd === "cmd_set_config") {
        calls.push(cmd);
        return firstWrite.promise;
      }
      if (cmd === "cmd_reset_config") {
        calls.push(cmd);
        return Promise.resolve(CFG);
      }
      return Promise.resolve(undefined);
    });
    render(SettingsPage);
    const sound = (await screen.findByRole("checkbox", { name: "Sound effects" })) as HTMLInputElement;
    sound.checked = false;
    fireEvent.change(sound);
    await waitFor(() => expect(calls).toEqual(["cmd_set_config"]));

    fireEvent.click(await screen.findByRole("button", { name: "Reset to defaults" }));
    expect(calls).toEqual(["cmd_set_config"]);
    firstWrite.resolve({ ...CFG, play_sounds: false });

    await waitFor(() => expect(calls).toEqual(["cmd_set_config", "cmd_reset_config"]));
  });
});

describe("hotkey save failures", () => {
  it("restores the previous selection when cmd_set_config rejects", async () => {
    h.invoke.mockImplementation((cmd: string) => {
      if (cmd === "cmd_get_config") return Promise.resolve(CFG);
      if (cmd === "cmd_set_config") {
        return Promise.reject("hotkey re-register failed: taken; restored previous shortcut");
      }
      return Promise.resolve(undefined);
    });
    render(SettingsPage);
    const selects = await screen.findAllByRole("combobox");
    const hotkeySelect = selects.find((el) =>
      [...(el as HTMLSelectElement).options].some((o) => o.value === "DoubleOption"),
    ) as HTMLSelectElement;
    expect(hotkeySelect.value).toBe("DoubleOption");
    await fireEvent.change(hotkeySelect, { target: { value: "CmdShift4Mac" } });
    await waitFor(() => {
      expect(hotkeySelect.value).toBe("DoubleOption");
    });
    expect(screen.getByRole("status")).toHaveTextContent(
      "hotkey re-register failed: taken; restored previous shortcut",
    );
  });

  it("keeps the new selection when cmd_set_config succeeds", async () => {
    render(SettingsPage);
    const selects = await screen.findAllByRole("combobox");
    const hotkeySelect = selects.find((el) =>
      [...(el as HTMLSelectElement).options].some((o) => o.value === "DoubleOption"),
    ) as HTMLSelectElement;
    await fireEvent.change(hotkeySelect, { target: { value: "CmdShift4Mac" } });
    await waitFor(() => {
      expect(h.invoke).toHaveBeenCalledWith("cmd_set_config", {
        cfg: { ...CFG, hotkey: "CmdShift4Mac" },
      });
    });
    expect(hotkeySelect.value).toBe("CmdShift4Mac");
    expect(screen.getByRole("status")).toHaveTextContent("Settings saved");
  });
});

describe("hotkey presets on macOS", () => {
  function hotkeySelect(): HTMLSelectElement {
    const selects = screen.getAllByRole("combobox");
    const found = selects.find((el) =>
      [...(el as HTMLSelectElement).options].some((o) => o.value === "DoubleOption"),
    );
    if (!found) throw new Error("hotkey select not found");
    return found as HTMLSelectElement;
  }

  it("does not list PrtScnWin on a default config", async () => {
    render(SettingsPage);
    const select = await waitFor(() => hotkeySelect());
    const values = [...select.options].map((o) => o.value);
    expect(values).not.toContain("PrtScnWin");
    expect(values).toContain("PrtScMac");
  });

  it("keeps PrtScnWin visible when it is already persisted", async () => {
    h.invoke.mockImplementation((cmd: string) => {
      if (cmd === "cmd_get_config") {
        return Promise.resolve({ ...CFG, hotkey: "PrtScnWin" });
      }
      return Promise.resolve(undefined);
    });
    render(SettingsPage);
    const select = await waitFor(() => hotkeySelect());
    expect(select.value).toBe("PrtScnWin");
    const values = [...select.options].map((o) => o.value);
    expect(values).toContain("PrtScnWin");
    expect(values).toContain("DoubleOption");
  });
});

describe("hotkey presets on Windows", () => {
  it("normalizes a legacy macOS preset and exposes the collision fallback", async () => {
    Object.defineProperty(navigator, "userAgent", {
      configurable: true,
      value: "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36",
    });
    render(SettingsPage);

    const select = await waitFor(() => screen.getAllByRole("combobox")[1] as HTMLSelectElement);
    await waitFor(() => expect(select.value).toBe("PrtScnWin"));
    expect([...select.options].map((option) => option.value)).toEqual([
      "PrtScnWin",
      "CtrlShift5Win",
    ]);
    await waitFor(() => {
      expect(h.invoke).toHaveBeenCalledWith("cmd_set_config", {
        cfg: { ...CFG, hotkey: "PrtScnWin" },
      });
    });
  });
});

describe("language", () => {
  function langSelect(): HTMLSelectElement {
    const selects = screen.getAllByRole("combobox");
    const found = selects.find((el) =>
      [...(el as HTMLSelectElement).options].some((o) => o.value === "Vi"),
    );
    if (!found) throw new Error("language select not found");
    return found as HTMLSelectElement;
  }

  it("persists Vi and switches the dictionary when Tiếng Việt is selected", async () => {
    render(SettingsPage);
    const select = await waitFor(() => langSelect());
    expect(select.value).toBe("En");
    await fireEvent.change(select, { target: { value: "Vi" } });
    await waitFor(() => {
      expect(h.invoke).toHaveBeenCalledWith("cmd_set_config", {
        cfg: { ...CFG, lang: "Vi" },
      });
    });
    expect(select.value).toBe("Vi");
    expect(get(i18n).settings.title).toBe(viDict.settings.title);
    expect(screen.getByRole("heading", { level: 1 })).toHaveTextContent("EiSen — Cài đặt");
    expect(screen.getByRole("status")).toHaveTextContent(viDict.settings.saved);
  });

  it("keeps English when cmd_set_config rejects a language change", async () => {
    h.invoke.mockImplementation((cmd: string) => {
      if (cmd === "cmd_get_config") return Promise.resolve(CFG);
      if (cmd === "cmd_set_config") return Promise.reject("persist failed");
      return Promise.resolve(undefined);
    });
    render(SettingsPage);
    const select = await waitFor(() => langSelect());
    await fireEvent.change(select, { target: { value: "Vi" } });
    await waitFor(() => {
      expect(select.value).toBe("En");
    });
    expect(get(i18n).settings.title).toBe("Settings");
    expect(screen.getByRole("status")).toHaveTextContent("persist failed");
  });

  it("applies cmd_reset_config lang instead of hardcoding English", async () => {
    h.invoke.mockImplementation((cmd: string) => {
      if (cmd === "cmd_get_config") return Promise.resolve(CFG);
      if (cmd === "cmd_reset_config") {
        return Promise.resolve({ ...CFG, lang: "Vi" });
      }
      return Promise.resolve(undefined);
    });
    render(SettingsPage);
    const reset = await screen.findByRole("button", { name: "Reset to defaults" });
    await fireEvent.click(reset);
    await waitFor(() => {
      expect(h.invoke).toHaveBeenCalledWith("cmd_reset_config");
    });
    expect(get(i18n).settings.title).toBe(viDict.settings.title);
    await waitFor(() =>
      expect(screen.getByRole("heading", { level: 1 })).toHaveTextContent("EiSen — Cài đặt"),
    );
  });

  it("renders version information from cmd_get_app_version", async () => {
    h.invoke.mockImplementation((cmd: string) => {
      if (cmd === "cmd_get_config") return Promise.resolve(CFG);
      if (cmd === "cmd_get_app_version") return Promise.resolve("0.2.6");
      return Promise.resolve(undefined);
    });
    render(SettingsPage);
    await waitFor(() => {
      expect(screen.getByText("v0.2.6")).toBeInTheDocument();
      expect(screen.getByText(/EiSen v0\.2\.6/)).toBeInTheDocument();
    });
  });

  it("persists thumbnail duration when changed in settings", async () => {
    render(SettingsPage);
    const select = (await screen.findByRole("combobox", {
      name: "Thumbnail duration",
    })) as HTMLSelectElement;
    expect(select.value).toBe("1.5");
    await fireEvent.change(select, { target: { value: "3" } });
    await waitFor(() => {
      expect(h.invoke).toHaveBeenCalledWith("cmd_set_config", {
        cfg: { ...CFG, thumbnail_duration: 3 },
      });
    });
  });
});

describe("updates section", () => {
  it("hides the updates row when updater is unsupported (e.g. Microsoft Store MSIX)", async () => {
    h.invoke.mockImplementation((cmd: string) => {
      if (cmd === "cmd_get_config") return Promise.resolve({ ...CFG, auto_check_updates: true });
      if (cmd === "cmd_updater_status") {
        return Promise.resolve({ supported: false, state: "idle", update: null, error: null, progress: null });
      }
      return Promise.resolve(undefined);
    });
    render(SettingsPage);
    await screen.findByRole("button", { name: "Reset to defaults" });
    expect(screen.queryByRole("button", { name: "Check for updates" })).not.toBeInTheDocument();
    expect(screen.queryByRole("checkbox", { name: "Automatically check for updates" })).not.toBeInTheDocument();
  });

  it("renders updates controls when supported, toggles auto_check_updates, and checks for updates", async () => {
    h.invoke.mockImplementation((cmd: string) => {
      if (cmd === "cmd_get_config") return Promise.resolve({ ...CFG, auto_check_updates: true });
      if (cmd === "cmd_updater_status") {
        return Promise.resolve({ supported: true, state: "idle", update: null, error: null, progress: null });
      }
      if (cmd === "cmd_check_for_update") {
        return Promise.resolve({
          supported: true,
          state: "available",
          update: { version: "1.2.1", notes: "Bug fixes" },
          error: null,
          progress: null,
        });
      }
      return Promise.resolve(undefined);
    });
    render(SettingsPage);

    const toggle = (await screen.findByRole("checkbox", {
      name: "Automatically check for updates",
    })) as HTMLInputElement;
    expect(toggle.checked).toBe(true);
    toggle.checked = false;
    fireEvent.change(toggle);
    await waitFor(() => {
      expect(h.invoke).toHaveBeenCalledWith("cmd_set_config", {
        cfg: { ...CFG, auto_check_updates: false },
      });
    });

    await fireEvent.click(screen.getByRole("button", { name: "Check for updates" }));
    await waitFor(() => expect(h.invoke).toHaveBeenCalledWith("cmd_check_for_update"));
    expect(await screen.findByRole("button", { name: "Install & restart" })).toBeInTheDocument();
    expect(screen.getByText("EiSen v1.2.1 is available")).toBeInTheDocument();
  });
});
