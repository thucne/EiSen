import { fireEvent, render, screen, waitFor, within } from "@testing-library/svelte";
import { tick } from "svelte";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

const h = vi.hoisted(() => ({
  invoke: vi.fn(),
  listeners: new Map<string, (e: { payload: unknown }) => void>(),
}));

vi.mock("@tauri-apps/api/core", () => ({
  invoke: h.invoke,
  convertFileSrc: (p: string) => `asset://localhost/${encodeURIComponent(p)}`,
}));
vi.mock("@tauri-apps/api/event", () => ({
  listen: (event: string, cb: (e: { payload: unknown }) => void) => {
    h.listeners.set(event, cb);
    return Promise.resolve(() => h.listeners.delete(event));
  },
}));
vi.mock("$app/navigation", () => ({ goto: vi.fn().mockResolvedValue(undefined) }));

import HubPage from "./+page.svelte";
import { en } from "$lib/i18n/en";
import type { LibraryItem, LibrarySnapshot } from "$lib/library/api";
import { libraryLabels } from "$lib/library/labels";

class TestObserver {
  static pending: Array<() => void> = [];
  constructor(private notify: IntersectionObserverCallback) {}
  observe(element: Element) {
    TestObserver.pending.push(() => this.notify(
      [{ isIntersecting: true, target: element } as IntersectionObserverEntry],
      this as unknown as IntersectionObserver,
    ));
  }
  disconnect() {}
}

const labels = libraryLabels.en;
const CFG = { lang: "En", save_dir: "/tmp", launch_at_login: false, hotkey: "DoubleOption" };

function configOk(cmd: string): boolean {
  return cmd === "cmd_get_config";
}

function item(filename: string): LibraryItem {
  return {
    path: `/capture/${filename}`,
    filename,
    version: "123-8",
    createdAt: Date.UTC(2026, 11, 12),
    sourceApp: "com.apple.Safari",
    pinned: false,
    favorite: false,
    collections: [],
    managedCopy: false,
    canTrash: true,
  };
}

function snapshot(items: LibraryItem[]): LibrarySnapshot {
  return {
    items,
    apps: ["com.apple.Safari"],
    collections: ["Work"],
    settings: {
      ocrEnabled: false,
      rememberCopies: false,
      privateMode: false,
      excludedApps: [],
      maxAgeDays: null,
      maxItems: 500,
      maxSizeMib: null,
    },
  };
}

function mockHub(overrides: (command: string, args: unknown) => unknown = () => undefined) {
  h.invoke.mockImplementation(async (command: string, args: unknown) => {
    const overridden = overrides(command, args);
    if (overridden !== undefined) return overridden;
    if (configOk(command)) return CFG;
    if (command === "cmd_library_list") return snapshot([]);
    return undefined;
  });
}

beforeEach(() => {
  h.invoke.mockReset();
  h.listeners.clear();
  vi.stubGlobal("IntersectionObserver", undefined);
  mockHub();
});

afterEach(() => vi.unstubAllGlobals());

describe("capture library", () => {
  it("retains unsaved settings across panel switches and saves only on submit", async () => {
    render(HubPage);
    const settings = await screen.findByRole("button", { name: labels.librarySettings });
    await fireEvent.click(settings);
    await fireEvent.click(screen.getByRole("switch", { name: labels.ocrEnabled }));
    await fireEvent.input(screen.getByLabelText(labels.excludedApps), { target: { value: " com.example.app " } });
    await fireEvent.click(screen.getByRole("button", { name: labels.shortcuts }));
    expect(settings).toHaveAttribute("aria-expanded", "false");
    expect(screen.queryByRole("switch")).not.toBeInTheDocument();
    expect(h.invoke).not.toHaveBeenCalledWith("cmd_library_update_settings", expect.anything());
    await fireEvent.click(settings);
    expect(screen.getByRole("switch", { name: labels.ocrEnabled })).toBeChecked();
    await fireEvent.click(screen.getByRole("button", { name: labels.saveSettings }));
    await waitFor(() => expect(settings).toHaveAttribute("aria-expanded", "false"));
    expect(h.invoke).toHaveBeenCalledWith("cmd_library_update_settings", {
      settings: { ...snapshot([]).settings, ocrEnabled: true, excludedApps: ["com.example.app"] },
    });
    expect(settings).toHaveFocus();
  });

  it("keeps active filters visible when collapsed and clears them independently of pins", async () => {
    render(HubPage);
    await screen.findByText(en.settings.emptyHistory);
    const filters = screen.getByRole("button", { name: labels.filters });
    const pin = screen.getByRole("button", { name: labels.pinned });
    await fireEvent.click(pin);
    await fireEvent.click(filters);
    await fireEvent.input(screen.getByLabelText(labels.from), { target: { value: "2026-12-01" } });
    await fireEvent.click(filters);
    expect(filters).toHaveTextContent(labels.filters + " (1)");
    expect(screen.getByLabelText(labels.from)).not.toBeVisible();
    await fireEvent.click(filters);
    await fireEvent.click(screen.getByRole("button", { name: labels.clearFilters }));
    expect(screen.getByLabelText(labels.from)).toHaveValue("");
    expect(pin).toHaveAttribute("aria-pressed", "true");
  });

  it("gets the initial snapshot after subscribing and renders cache thumbnails", async () => {
    mockHub((command) => {
      if (command === "cmd_library_list") {
        expect(h.listeners.has("library-changed")).toBe(true);
        return snapshot([item("one.png"), item("two.png")]);
      }
      if (command === "cmd_library_thumbnail") return "/cache/thumb.png";
    });
    render(HubPage);
    expect(await screen.findByText("one.png", { selector: ".filename" })).toBeInTheDocument();
    expect(screen.getByText("two.png", { selector: ".filename" })).toBeInTheDocument();
    expect(screen.getByText(en.hub.itemCount.replace("{n}", "2"))).toBeInTheDocument();
    await waitFor(() => {
      const src = document.querySelector(".history-card img")?.getAttribute("src");
      expect(src).toBe("asset://localhost/%2Fcache%2Fthumb.png");
    });
  });

  it("starts thumbnail work only after visibility and caps simultaneous requests", async () => {
    TestObserver.pending = [];
    const show = TestObserver.pending;
    vi.stubGlobal("IntersectionObserver", TestObserver);
    const complete: Array<(file: string) => void> = [];
    mockHub((command) => {
      if (command === "cmd_library_list") return snapshot(["a.png", "b.png", "c.png", "d.png"].map(item));
      if (command === "cmd_library_thumbnail") return new Promise<string>((resolve) => complete.push(resolve));
    });
    render(HubPage);
    await screen.findByText("d.png", { selector: ".filename" });
    expect(show).toHaveLength(4);
    expect(complete).toHaveLength(0);
    show.forEach((notify) => notify());
    expect(complete).toHaveLength(3);
    complete[0]("/cache/a.png");
    await waitFor(() => expect(complete).toHaveLength(4));
    complete.slice(1).forEach((resolve) => resolve("/cache/thumb.png"));
    await tick();
  });

  it("keeps the latest search result when an earlier request completes late", async () => {
    let resolveOlder!: (response: LibrarySnapshot) => void;
    mockHub((command, args) => {
      if (command !== "cmd_library_list") return;
      const text = (args as { query: { text: string } }).query.text;
      if (text === "older") return new Promise<LibrarySnapshot>((resolve) => { resolveOlder = resolve; });
      return snapshot(text ? [item("latest.png")] : []);
    });
    render(HubPage);
    await screen.findByText(en.settings.emptyHistory);
    const search = screen.getByRole("searchbox", { name: labels.search });
    await fireEvent.input(search, { target: { value: "older" } });
    await waitFor(() => expect(resolveOlder).toBeTypeOf("function"));
    await fireEvent.input(search, { target: { value: "latest" } });
    await screen.findByText("latest.png", { selector: ".filename" });
    resolveOlder(snapshot([item("stale.png")]));
    await tick();
    expect(screen.queryByText("stale.png")).not.toBeInTheDocument();
  });

  it("keeps failed thumbnail cards on their placeholder", async () => {
    mockHub((command) => {
      if (command === "cmd_library_list") return snapshot([item("one.png")]);
      if (command === "cmd_library_thumbnail") throw new Error("unavailable");
    });
    render(HubPage);
    await screen.findByText("one.png", { selector: ".filename" });
    await waitFor(() => expect(h.invoke).toHaveBeenCalledWith("cmd_library_thumbnail", {
      path: "/capture/one.png", version: "123-8",
    }));
    expect(document.querySelector(".history-card img")).toBeNull();
  });

  it("dispatches pinning and gallery removal through the library metadata API", async () => {
    const capture = item("one.png");
    let items = [capture];
    mockHub((command, args) => {
      if (command === "cmd_library_list") return snapshot(items);
      if (command === "cmd_library_update_item") {
        const { action } = args as { action: { kind: string } };
        if (action.kind === "pin") items = [{ ...capture, pinned: true }];
        if (action.kind === "remove") items = [];
      }
    });
    render(HubPage);
    await fireEvent.click(await screen.findByRole("button", { name: labels.pin }));
    expect(await screen.findByRole("button", { name: labels.unpin })).toHaveAttribute("aria-pressed", "true");
    await fireEvent.click(screen.getByText(labels.options));
    await fireEvent.click(screen.getByRole("button", { name: labels.remove }));
    await screen.findByText(en.settings.emptyHistory);
    expect(h.invoke).toHaveBeenCalledWith("cmd_library_update_item", {
      path: capture.path, action: { kind: "remove" },
    });
    expect(h.invoke).not.toHaveBeenCalledWith("cmd_library_trash", expect.anything());
  });

  it("preserves the gallery when a removal fails", async () => {
    mockHub((command) => {
      if (command === "cmd_library_list") return snapshot([item("first.png"), item("second.png")]);
      if (command === "cmd_library_update_item") throw new Error("write failed");
    });
    render(HubPage);
    await screen.findByText("first.png", { selector: ".filename" });
    const first = screen.getByText("first.png", { selector: ".filename" }).closest("article")!;
    await fireEvent.click(within(first).getByText(labels.options));
    await fireEvent.click(within(first).getByRole("button", { name: labels.remove }));
    await screen.findByText("Error: write failed");
    expect(Array.from(document.querySelectorAll(".filename"), (card) => card.textContent)).toEqual([
      "first.png", "second.png",
    ]);
  });

  it("requires confirmation before requesting system Trash", async () => {
    const capture = item("one.png");
    mockHub((command) => {
      if (command === "cmd_library_list") return snapshot([capture]);
    });
    render(HubPage);
    await screen.findByText("one.png", { selector: ".filename" });
    await fireEvent.click(screen.getByText(labels.options));
    await fireEvent.click(screen.getByRole("button", { name: labels.trash }));
    expect(screen.getByRole("dialog", { name: labels.trashTitle })).toBeInTheDocument();
    expect(h.invoke).not.toHaveBeenCalledWith("cmd_library_trash", expect.anything());
    const dialog = screen.getByRole("dialog", { name: labels.trashTitle });
    await fireEvent.click(dialog.querySelector<HTMLButtonElement>(".danger")!);
    await waitFor(() => expect(h.invoke).toHaveBeenCalledWith("cmd_library_trash", {
      path: capture.path, version: capture.version,
    }));
  });

  it("opens the keyboard palette and copies its selected capture with Enter", async () => {
    mockHub((command) => {
      if (command === "cmd_library_list") return snapshot([item("one.png")]);
    });
    render(HubPage);
    await screen.findByText("one.png", { selector: ".filename" });
    await fireEvent.keyDown(window, { key: "k", metaKey: true });
    const dialog = screen.getByRole("dialog", { name: labels.openSearch });
    const input = dialog.querySelector("input")!;
    await fireEvent.keyDown(input, { key: "Enter" });
    await waitFor(() => expect(h.invoke).toHaveBeenCalledWith("cmd_copy_path", { path: "/capture/one.png" }));
  });

  it("does not copy a stale palette selection while its newer search is pending", async () => {
    mockHub((command, args) => {
      if (command !== "cmd_library_list") return;
      return (args as { query: { text: string } }).query.text
        ? new Promise<LibrarySnapshot>(() => {})
        : snapshot([item("one.png")]);
    });
    render(HubPage);
    await screen.findByText("one.png", { selector: ".filename" });
    await fireEvent.keyDown(window, { key: "k", metaKey: true });
    const dialog = screen.getByRole("dialog", { name: labels.openSearch });
    const input = dialog.querySelector("input")!;
    await fireEvent.input(input, { target: { value: "new query" } });
    await fireEvent.keyDown(input, { key: "Enter" });
    expect(h.invoke).not.toHaveBeenCalledWith("cmd_copy_path", expect.anything());
  });

  it("supports timer arrow navigation, Escape and clicking outside without starting capture", async () => {
    render(HubPage);
    const button = screen.getByRole("button", { name: labels.captureTimer });
    await fireEvent.keyDown(button, { key: "ArrowDown" });
    await tick();
    expect(document.activeElement?.textContent?.trim()).toBe(labels.seconds.replace("{n}", "3"));
    await fireEvent.keyDown(document.activeElement!, { key: "ArrowUp" });
    await tick();
    expect(document.activeElement?.textContent?.trim()).toBe(labels.seconds.replace("{n}", "10"));
    await fireEvent.keyDown(document.activeElement!, { key: "Escape" });
    expect(button.getAttribute("aria-expanded")).toBe("false");
    expect(document.activeElement).toBe(button);
    await fireEvent.click(button);
    await fireEvent.pointerDown(document.body);
    expect(button.getAttribute("aria-expanded")).toBe("false");
    expect(h.invoke.mock.calls.some(([cmd]) => cmd === "cmd_capture_after")).toBe(false);
  });

  it("closes the timer with Escape even when the WebView kept focus on the page", async () => {
    render(HubPage);
    const timer = screen.getByRole("button", { name: labels.captureTimer });
    await fireEvent.click(timer);
    await fireEvent.keyDown(document.body, { key: "Escape" });
    expect(timer.getAttribute("aria-expanded")).toBe("false");
    expect(document.activeElement).toBe(timer);
  });

  it("dispatches the chosen delay from the capture timer", async () => {
    render(HubPage);
    await fireEvent.click(screen.getByRole("button", { name: labels.captureTimer }));
    await fireEvent.click(screen.getByRole("button", { name: labels.seconds.replace("{n}", "5") }));
    expect(h.invoke).toHaveBeenCalledWith("cmd_capture_after", { seconds: 5 });
  });
});

describe("permission banner", () => {
  const CFG = { lang: "En", save_dir: "/tmp", launch_at_login: false, hotkey: "DoubleOption" };

  function mockPermission(result: boolean | "reject") {
    h.invoke.mockImplementation((cmd: string) => {
      if (cmd === "cmd_get_config") return Promise.resolve(CFG);
      if (cmd === "cmd_screen_permission") {
        return result === "reject"
          ? Promise.reject(new Error("probe failed"))
          : Promise.resolve(result);
      }
      return Promise.resolve(undefined);
    });
  }

  it("shows no banner when Screen Recording is granted", async () => {
    mockPermission(true);
    render(HubPage);
    await waitFor(() => {
      expect(h.invoke).toHaveBeenCalledWith("cmd_screen_permission");
    });
    expect(screen.queryByText(en.permission.title)).not.toBeInTheDocument();
  });

  it("shows the banner when Screen Recording is denied", async () => {
    mockPermission(false);
    render(HubPage);
    expect(
      await screen.findByText(en.permission.title),
    ).toBeInTheDocument();
    expect(screen.getByText(en.permission.body)).toBeInTheDocument();
    expect(screen.getByText(en.permission.afterGrant)).toBeInTheDocument();
  });

  it("invokes cmd_open_screen_settings from the CTA", async () => {
    mockPermission(false);
    render(HubPage);
    fireEvent.click(await screen.findByRole("button", { name: en.permission.cta }));
    await waitFor(() => {
      expect(h.invoke).toHaveBeenCalledWith("cmd_open_screen_settings");
    });
  });

  it("shows no banner when the permission probe fails", async () => {
    mockPermission("reject");
    render(HubPage);
    await waitFor(() => {
      expect(h.invoke).toHaveBeenCalledWith("cmd_screen_permission");
    });
    expect(screen.queryByText(en.permission.title)).not.toBeInTheDocument();
  });

  it("displays version badge in hub header", async () => {
    mockHub((command) => command === "cmd_get_app_version" ? "2.0.0" : undefined);
    render(HubPage);
    await waitFor(() => {
      expect(screen.getByText("v2.0.0")).toBeInTheDocument();
    });
  });
});

describe("update banner and tray check", () => {
  it("shows available update banner when supported and installs or dismisses", async () => {
    h.invoke.mockImplementation((cmd: string) => {
      if (configOk(cmd)) {
        return Promise.resolve({ lang: "En", save_dir: "/tmp", launch_at_login: false, hotkey: "DoubleOption" });
      }
      if (cmd === "cmd_updater_status") {
        return Promise.resolve({
          supported: true,
          state: "available",
          update: { version: "1.2.1", notes: "New features" },
          error: null,
          progress: null,
        });
      }
      return Promise.resolve(undefined);
    });

    render(HubPage);
    expect(await screen.findByText("EiSen v1.2.1 is ready")).toBeInTheDocument();

    await fireEvent.click(screen.getByRole("button", { name: en.updates.installNow }));
    await waitFor(() => expect(h.invoke).toHaveBeenCalledWith("cmd_install_update"));

    await fireEvent.click(screen.getByRole("button", { name: en.updates.later }));
    expect(screen.queryByText("EiSen v1.2.1 is ready")).not.toBeInTheDocument();
  });

  it("hides update banner when unsupported and responds to tray check-updates", async () => {
    h.invoke.mockImplementation((cmd: string) => {
      if (configOk(cmd)) {
        return Promise.resolve({ lang: "En", save_dir: "/tmp", launch_at_login: false, hotkey: "DoubleOption" });
      }
      if (cmd === "cmd_updater_status") {
        return Promise.resolve({
          supported: false,
          state: "available",
          update: { version: "1.2.1", notes: null },
          error: null,
          progress: null,
        });
      }
      if (cmd === "cmd_check_for_update") {
        return Promise.resolve({ supported: true, state: "up_to_date", update: null, error: null, progress: null });
      }
      return Promise.resolve(undefined);
    });

    render(HubPage);
    await tick();
    expect(screen.queryByText("EiSen v1.2.1 is ready")).not.toBeInTheDocument();

    h.listeners.get("check-updates")?.({ payload: null });
    await waitFor(() => expect(h.invoke).toHaveBeenCalledWith("cmd_check_for_update"));
    expect(await screen.findByText(en.updates.upToDate)).toBeInTheDocument();
  });
});
