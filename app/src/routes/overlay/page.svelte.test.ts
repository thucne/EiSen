import { fireEvent, render, screen, waitFor } from "@testing-library/svelte";
import { tick } from "svelte";
import { beforeEach, describe, expect, it, vi } from "vitest";

const h = vi.hoisted(() => ({
  invoke: vi.fn(),
  emit: vi.fn().mockResolvedValue(undefined),
  hide: vi.fn().mockResolvedValue(undefined),
  show: vi.fn().mockResolvedValue(undefined),
  windowLabel: "overlay-0",
  listeners: new Map<string, (e: { payload: unknown }) => void>(),
  listenerOptions: new Map<string, unknown>(),
}));

vi.mock("@tauri-apps/api/core", () => ({
  invoke: h.invoke,
  convertFileSrc: (p: string) => `asset://localhost/${encodeURIComponent(p)}`,
}));

vi.mock("@tauri-apps/api/event", () => ({
  emit: h.emit,
  listen: (event: string, cb: (e: { payload: unknown }) => void, options?: unknown) => {
    h.listeners.set(event, cb);
    h.listenerOptions.set(event, options);
    return Promise.resolve(() => {
      h.listeners.delete(event);
      h.listenerOptions.delete(event);
    });
  },
}));

vi.mock("@tauri-apps/api/window", () => ({
  getCurrentWindow: () => ({ label: h.windowLabel, hide: h.hide, show: h.show }),
}));

import OverlayPage from "./+page.svelte";
import { en } from "$lib/i18n/en";
import { HINT_CAPTURES } from "$lib/overlay/hintBudget";

function emit(event: string, payload: unknown = null): void {
  const cb = h.listeners.get(event);
  if (!cb) throw new Error(`no listener registered for ${event}`);
  cb({ payload });
}

function toolbarBtn(name: string) {
  return screen.getByRole("button", { name });
}

beforeEach(() => {
  h.invoke.mockReset();
  h.emit.mockClear();
  h.hide.mockClear();
  h.show.mockClear();
  h.windowLabel = "overlay-0";
  h.listeners.clear();
  h.listenerOptions.clear();
  Element.prototype.setPointerCapture ??= vi.fn();
  Element.prototype.releasePointerCapture ??= vi.fn();
});

function fullscreenSession() {
  return {
    path: "/tmp/eisen-region.png",
    rect: { left: 0, top: 0, width: 100, height: 80 },
    scale: 1,
  };
}

describe("capture trigger while the overlay is open", () => {
  it("cancels the capture and hides the overlay", async () => {
    h.invoke.mockResolvedValue(undefined);
    render(OverlayPage);
    await waitFor(() => expect(h.listeners.has("capture-cancel")).toBe(true));
    emit("capture-cancel");
    await waitFor(() => expect(h.invoke).toHaveBeenCalledWith("cmd_cancel_capture"));
    await waitFor(() => expect(h.hide).toHaveBeenCalled());
  });
});

describe("repeat capture", () => {
  it("selects the previous region so Enter copies exactly that rect", async () => {
    const rect = { left: 30, top: 40, width: 120, height: 90 };
    h.invoke.mockResolvedValue({ path: "/tmp/eisen-region.png", rect, scale: 1 });
    render(OverlayPage);
    await waitFor(() => expect(h.listeners.has("region-ready")).toBe(true));
    emit("capture-ready", { path: "/tmp/eisen-full.png", scale: 1 });
    emit("region-ready", rect);
    await tick();
    expect(toolbarBtn(en.overlay.openEditor)).toBeTruthy();
    fireEvent.keyDown(window, { key: "Enter" });
    await waitFor(() => {
      expect(h.invoke.mock.calls.some(([cmd]) => cmd === "cmd_commit_region")).toBe(true);
    });
    const [, args] = h.invoke.mock.calls.find(([cmd]) => cmd === "cmd_commit_region")!;
    expect(args.rect).toEqual(rect);
  });
});

describe("overlay IPC contract", () => {
  it("opens the exact committed image and keeps the previous editor hidden during commit", async () => {
    h.invoke.mockResolvedValue(fullscreenSession());
    render(OverlayPage);
    await waitFor(() => expect(h.listeners.has("fullscreen-ready")).toBe(true));
    emit("fullscreen-ready"); // pre-selects the viewport; avoids pointer-drag simulation
    await tick();
    fireEvent.click(toolbarBtn(en.overlay.openEditor));
    await waitFor(() => {
      expect(h.invoke.mock.calls.some(([cmd]) => cmd === "cmd_commit_region")).toBe(true);
    });
    const [, args] = h.invoke.mock.calls.find(([cmd]) => cmd === "cmd_commit_region")!;
    expect(Object.keys(args).sort()).toEqual(["holdEditor", "openEditor", "rect"]);
    expect(args.openEditor).toBe(false);
    expect(args.holdEditor).toBe(true);
    expect(args.rect.width).toBeGreaterThan(0);
    expect(h.invoke).toHaveBeenCalledWith("cmd_open_in_editor", {
      path: fullscreenSession().path,
      committed: true,
    });
  });

  it("extracts text from the exact committed capture and copies the result", async () => {
    h.invoke.mockImplementation((cmd: string) =>
      cmd === "cmd_commit_region"
        ? Promise.resolve(fullscreenSession())
        : cmd === "cmd_extract_text"
          ? Promise.resolve("hello world")
          : Promise.resolve(undefined),
    );
    render(OverlayPage);
    await waitFor(() => expect(h.listeners.has("fullscreen-ready")).toBe(true));
    emit("fullscreen-ready");
    await tick();
    fireEvent.click(toolbarBtn(`${en.actions.extractText} (O)`));
    await waitFor(() => {
      expect(h.invoke.mock.calls.some(([cmd]) => cmd === "cmd_extract_text")).toBe(true);
    });
    expect(h.invoke).toHaveBeenCalledWith("cmd_extract_text", {
      capturePath: fullscreenSession().path,
      copyToClipboard: true,
    });
  });

  it("uses instant data-tip labels instead of delayed native title", async () => {
    h.invoke.mockResolvedValue(fullscreenSession());
    render(OverlayPage);
    await waitFor(() => expect(h.listeners.has("fullscreen-ready")).toBe(true));
    emit("fullscreen-ready");
    await tick();
    const ocr = toolbarBtn(`${en.actions.extractText} (O)`);
    expect(ocr.getAttribute("data-tip")).toBe(`${en.actions.extractText} (O)`);
    expect(ocr.getAttribute("title")).toBeNull();
  });

  it("orders cancel apart from actions, with copy last as the default", async () => {
    h.invoke.mockResolvedValue(fullscreenSession());
    const { container } = render(OverlayPage);
    await waitFor(() => expect(h.listeners.has("fullscreen-ready")).toBe(true));
    emit("fullscreen-ready");
    await tick();
    const labels = [...container.querySelectorAll(".floating-toolbar button")].map((btn) =>
      btn.getAttribute("aria-label"),
    );
    expect(labels).toEqual([
      `${en.actions.cancel} (Esc)`,
      en.actions.expandToolbar, "Pin to screen (P)", "Scrolling capture",
      `${en.actions.extractText} (O)`,
      `${en.actions.saveFile} (S)`,
      en.overlay.openEditor,
      `${en.overlay.copyToClipboard} (Enter / DblClick)`,
    ]);
    const copy = toolbarBtn(`${en.overlay.copyToClipboard} (Enter / DblClick)`);
    expect(copy.classList.contains("primary")).toBe(true);
  });

  it.each([
    { key: "c", metaKey: true },
    { key: "c", ctrlKey: true },
    { key: "c" },
  ])("copies exactly the selected region once with %o", async (shortcut) => {
    h.invoke.mockImplementation(async (cmd) => cmd === "cmd_commit_region" ? fullscreenSession() : undefined);
    render(OverlayPage);
    await waitFor(() => expect(h.listeners.has("region-ready")).toBe(true));
    const rect = { left: 30, top: 40, width: 120, height: 90 };
    emit("capture-ready", { path: "/tmp/full.png", scale: 1 });
    emit("region-ready", rect);
    await tick();
    const event = new KeyboardEvent("keydown", { ...shortcut, bubbles: true, cancelable: true });
    toolbarBtn(en.overlay.openEditor).dispatchEvent(event);
    expect(event.defaultPrevented).toBe(true);
    window.dispatchEvent(new Event("copy", { cancelable: true }));
    await waitFor(() => expect(h.hide).toHaveBeenCalledTimes(1));
    expect(h.invoke).toHaveBeenCalledWith("cmd_commit_region", expect.objectContaining({ rect, openEditor: false }));
    expect(h.invoke.mock.calls.filter(([cmd]) => cmd === "cmd_copy")).toEqual([
      ["cmd_copy", { capturePath: fullscreenSession().path }],
    ]);
    expect(h.invoke.mock.calls.some(([cmd]) => ["cmd_save", "cmd_open_in_editor"].includes(cmd))).toBe(false);
  });

  it("accepts a native copy event without keydown only when a selection exists", async () => {
    h.invoke.mockResolvedValue(fullscreenSession());
    render(OverlayPage);
    await waitFor(() => expect(h.listeners.has("fullscreen-ready")).toBe(true));
    expect(window.dispatchEvent(new Event("copy", { cancelable: true }))).toBe(true);
    emit("fullscreen-ready");
    await tick();
    expect(window.dispatchEvent(new Event("copy", { cancelable: true }))).toBe(false);
    await waitFor(() => expect(h.invoke).toHaveBeenCalledWith("cmd_copy", { capturePath: fullscreenSession().path }));
  });

  it("preserves native copy in quick text and leaves unrelated shortcuts alone", async () => {
    h.invoke.mockResolvedValue(fullscreenSession());
    const { container } = render(OverlayPage);
    await waitFor(() => expect(h.listeners.has("fullscreen-ready")).toBe(true));
    emit("fullscreen-ready");
    await tick();
    await fireEvent.keyDown(window, { key: "c", altKey: true, ctrlKey: true });
    await fireEvent.keyDown(window, { key: "t" });
    await fireEvent.pointerDown(container.querySelector(".crop-frame")!, { button: 0, clientX: 70, clientY: 50 });
    const input = screen.getByRole("textbox");
    expect(await fireEvent.keyDown(input, { key: "c", metaKey: true })).toBe(true);
    expect(input.dispatchEvent(new Event("copy", { bubbles: true, cancelable: true }))).toBe(true);
    expect(h.invoke.mock.calls.some(([cmd]) => cmd === "cmd_commit_region")).toBe(false);
  });

  it("keeps the annotation row optional and Cmd+S available after closing it", async () => {
    h.invoke.mockResolvedValue(fullscreenSession());
    render(OverlayPage);
    await waitFor(() => expect(h.listeners.has("fullscreen-ready")).toBe(true));
    emit("fullscreen-ready");
    await tick();
    await fireEvent.click(toolbarBtn(en.actions.expandToolbar));
    expect(toolbarBtn("Rectangle (R)").querySelector("svg")).toBeTruthy();
    await fireEvent.click(toolbarBtn("Rectangle (R)"));
    expect(toolbarBtn("Rectangle (R)").getAttribute("aria-pressed")).toBe("true");
    await fireEvent.keyDown(window, { key: "Escape" });
    expect(screen.queryByRole("button", { name: "Rectangle (R)" })).toBeNull();
    await fireEvent.keyDown(window, { key: "s", metaKey: true });
    await waitFor(() => expect(h.invoke).toHaveBeenCalledWith("cmd_save", { capturePath: fullscreenSession().path }));
  });

  it("copies on Enter even when another toolbar button is focused", async () => {
    h.invoke.mockImplementation((cmd: string) =>
      cmd === "cmd_commit_region"
        ? Promise.resolve(fullscreenSession())
        : Promise.resolve(undefined),
    );
    render(OverlayPage);
    await waitFor(() => expect(h.listeners.has("fullscreen-ready")).toBe(true));
    emit("fullscreen-ready");
    await tick();
    toolbarBtn(`${en.actions.extractText} (O)`).focus();
    fireEvent.keyDown(window, { key: "Enter" });
    await waitFor(() => {
      expect(h.invoke.mock.calls.some(([cmd]) => cmd === "cmd_copy")).toBe(true);
    });
    expect(h.invoke.mock.calls.some(([cmd]) => cmd === "cmd_extract_text")).toBe(false);
    expect(h.invoke.mock.calls.some(([cmd]) => cmd === "cmd_cancel_capture")).toBe(false);
  });
});

describe("overlay feedback", () => {
  it("confirms a copy in the feedback window once the overlay is hidden", async () => {
    h.invoke.mockImplementation((cmd: string) =>
      cmd === "cmd_commit_region"
        ? Promise.resolve(fullscreenSession())
        : Promise.resolve(undefined),
    );
    render(OverlayPage);
    await waitFor(() => expect(h.listeners.has("fullscreen-ready")).toBe(true));
    emit("fullscreen-ready");
    await tick();
    fireEvent.click(toolbarBtn(`${en.overlay.copyToClipboard} (Enter / DblClick)`));
    await waitFor(() =>
      expect(h.invoke).toHaveBeenCalledWith("cmd_show_feedback", {
        message: en.toasts.copied,
        kind: "ok",
        path: null,
      }),
    );
    expect(h.hide).toHaveBeenCalled();
    expect(h.show).not.toHaveBeenCalled();
  });

  it("shows an error toast containing the command failure", async () => {
    h.invoke.mockImplementation((cmd: string) => {
      if (cmd === "cmd_commit_region") return Promise.resolve(fullscreenSession());
      if (cmd === "cmd_copy") return Promise.reject(new Error("clipboard busy"));
      return Promise.resolve(undefined);
    });
    render(OverlayPage);
    await waitFor(() => expect(h.listeners.has("fullscreen-ready")).toBe(true));
    emit("fullscreen-ready");
    await tick();
    fireEvent.click(toolbarBtn(`${en.overlay.copyToClipboard} (Enter / DblClick)`));
    const toast = await screen.findByText(new RegExp(en.overlay.actionFailed));
    expect(toast.textContent).toMatch(/clipboard busy/);
    expect(h.hide).not.toHaveBeenCalled();
    await waitFor(() => expect(h.show).toHaveBeenCalled());
  });

  it("allows copying the same region after OCR returns no text", async () => {
    h.invoke.mockImplementation((cmd: string) =>
      cmd === "cmd_commit_region"
        ? Promise.resolve(fullscreenSession())
        : cmd === "cmd_extract_text"
          ? Promise.resolve("")
          : Promise.resolve(undefined),
    );
    render(OverlayPage);
    await waitFor(() => expect(h.listeners.has("fullscreen-ready")).toBe(true));
    emit("fullscreen-ready");
    await tick();
    fireEvent.click(toolbarBtn(`${en.actions.extractText} (O)`));
    expect(await screen.findByText(en.ocr.noText)).toBeTruthy();
    expect(h.hide).not.toHaveBeenCalled();
    await waitFor(() => expect(h.show).toHaveBeenCalled());
    await waitFor(() => {
      expect(toolbarBtn(`${en.overlay.copyToClipboard} (Enter / DblClick)`)).not.toBeDisabled();
    });
    fireEvent.click(toolbarBtn(`${en.overlay.copyToClipboard} (Enter / DblClick)`));
    await waitFor(() => expect(h.invoke).toHaveBeenCalledWith("cmd_copy", {
      capturePath: fullscreenSession().path,
    }));
    expect(h.invoke.mock.calls.filter(([cmd]) => cmd === "cmd_commit_region")).toHaveLength(1);
  });

  it("shows the OCR success message after the native clipboard command", async () => {
    h.invoke.mockImplementation((cmd: string) =>
      cmd === "cmd_commit_region"
        ? Promise.resolve(fullscreenSession())
        : cmd === "cmd_extract_text"
          ? Promise.resolve("hello world")
          : Promise.resolve(undefined),
    );
    render(OverlayPage);
    await waitFor(() => expect(h.listeners.has("fullscreen-ready")).toBe(true));
    emit("fullscreen-ready");
    await tick();
    fireEvent.click(toolbarBtn(`${en.actions.extractText} (O)`));
    await waitFor(() =>
      expect(h.invoke).toHaveBeenCalledWith("cmd_show_feedback", {
        message: en.ocr.copied,
        kind: "ok",
        path: null,
      }),
    );
    expect(h.invoke).toHaveBeenCalledWith("cmd_extract_text", {
      capturePath: fullscreenSession().path,
      copyToClipboard: true,
    });
    expect(h.hide).toHaveBeenCalled();
  });
});

describe("overlay ready signal", () => {
  async function capture() {
    const view = render(OverlayPage);
    await waitFor(() => expect(h.listeners.has("capture-ready")).toBe(true));
    emit("capture-ready", { path: "/tmp/eisen-full.png", scale: 2 });
    await tick();
    return view;
  }

  beforeEach(() => {
    const values = new Map<string, string>();
    Object.defineProperty(window, "localStorage", {
      value: {
        getItem: (key: string) => values.get(key) ?? null,
        setItem: (key: string, value: string) => values.set(key, value),
      },
      configurable: true,
    });
  });

  it("dims the screen and shows the hint once the capture is ready", async () => {
    const { container } = await capture();
    expect(container.querySelector(".ready-dim")).toBeTruthy();
    expect(screen.getByText(en.overlay.hint)).toBeTruthy();
  });

  it("shows nothing before a capture exists", async () => {
    const { container } = render(OverlayPage);
    await tick();
    expect(container.querySelector(".ready-dim")).toBeNull();
    expect(screen.queryByText(en.overlay.hint)).toBeNull();
  });

  it("drops the dim and hint when a drag starts", async () => {
    const { container } = await capture();
    fireEvent.pointerDown(container.querySelector(".overlay-viewport")!, {
      button: 0,
      clientX: 50,
      clientY: 50,
    });
    await tick();
    expect(container.querySelector(".ready-dim")).toBeNull();
    expect(screen.queryByText(en.overlay.hint)).toBeNull();
  });

  it("keeps the dim but stops the hint after the first captures", async () => {
    for (let i = 0; i < HINT_CAPTURES; i++) {
      const { unmount } = await capture();
      unmount();
    }
    const { container } = await capture();
    expect(container.querySelector(".ready-dim")).toBeTruthy();
    expect(screen.queryByText(en.overlay.hint)).toBeNull();
  });
});

describe("overlay selection editing", () => {
  async function mountOverlay() {
    const view = render(OverlayPage);
    await waitFor(() => expect(h.listeners.has("capture-ready")).toBe(true));
    emit("capture-ready");
    await tick();
    return view;
  }

  it("does not cancel the capture on a stray click", async () => {
    const { container } = await mountOverlay();
    const viewport = container.querySelector(".overlay-viewport")!;
    fireEvent.pointerDown(viewport, { button: 0, clientX: 50, clientY: 50 });
    fireEvent.pointerUp(viewport, { button: 0, clientX: 50, clientY: 50 });
    await tick();
    expect(h.invoke.mock.calls.some(([cmd]) => cmd === "cmd_cancel_capture")).toBe(false);
    expect(container.querySelector(".crop-frame")).toBeNull();
  });

  it("still cancels on Escape", async () => {
    await mountOverlay();
    fireEvent.keyDown(window, { key: "Escape" });
    await waitFor(() => {
      expect(h.invoke.mock.calls.some(([cmd]) => cmd === "cmd_cancel_capture")).toBe(true);
    });
  });

  it("confirms a real drag and reports its size", async () => {
    const { container } = await mountOverlay();
    const viewport = container.querySelector(".overlay-viewport")!;
    fireEvent.pointerDown(viewport, { button: 0, clientX: 100, clientY: 100 });
    fireEvent.pointerMove(viewport, { clientX: 300, clientY: 250 });
    fireEvent.pointerUp(viewport, { button: 0, clientX: 300, clientY: 250 });
    await tick();
    expect(screen.getByText("200 × 150 px")).toBeTruthy();
  });

  it("reports physical pixels when the capture scale is 2", async () => {
    const { container } = render(OverlayPage);
    await waitFor(() => expect(h.listeners.has("capture-ready")).toBe(true));
    emit("capture-ready", { path: "/tmp/eisen-full.png", scale: 2 });
    await tick();
    const viewport = container.querySelector(".overlay-viewport")!;
    fireEvent.pointerDown(viewport, { button: 0, clientX: 100, clientY: 100 });
    fireEvent.pointerMove(viewport, { clientX: 300, clientY: 250 });
    fireEvent.pointerUp(viewport, { clientX: 300, clientY: 250 });
    await tick();
    expect(screen.getByText("400 × 300 px")).toBeTruthy();
  });

  it("nudges a confirmed selection with arrow keys", async () => {
    const { container } = await mountOverlay();
    const viewport = container.querySelector(".overlay-viewport")!;
    fireEvent.pointerDown(viewport, { button: 0, clientX: 100, clientY: 100 });
    fireEvent.pointerMove(viewport, { clientX: 300, clientY: 250 });
    fireEvent.pointerUp(viewport, { button: 0, clientX: 300, clientY: 250 });
    await tick();
    const frame = () => container.querySelector(".crop-frame") as HTMLElement;
    expect(frame().style.left).toBe("100px");
    fireEvent.keyDown(window, { key: "ArrowRight" });
    await tick();
    expect(frame().style.left).toBe("101px");
    fireEvent.keyDown(window, { key: "ArrowRight", shiftKey: true });
    await tick();
    expect(frame().style.left).toBe("111px");
  });

  it("does not square a confirmed selection when Shift is held to nudge", async () => {
    const { container } = await mountOverlay();
    const viewport = container.querySelector(".overlay-viewport")!;
    fireEvent.pointerDown(viewport, { button: 0, clientX: 100, clientY: 100 });
    fireEvent.pointerMove(viewport, { clientX: 300, clientY: 250 });
    fireEvent.pointerUp(viewport, { button: 0, clientX: 300, clientY: 250 });
    await tick();
    expect(screen.getByText("200 × 150 px")).toBeTruthy();
    fireEvent.keyDown(window, { key: "Shift" });
    await tick();
    expect(screen.getByText("200 × 150 px")).toBeTruthy();
    fireEvent.keyDown(window, { key: "ArrowRight", shiftKey: true });
    await tick();
    const frame = container.querySelector(".crop-frame") as HTMLElement;
    expect(frame.style.left).toBe("110px");
    expect(screen.getByText("200 × 150 px")).toBeTruthy();
  });

  it("still squares while drawing with Shift held", async () => {
    const { container } = await mountOverlay();
    const viewport = container.querySelector(".overlay-viewport")!;
    fireEvent.pointerDown(viewport, { button: 0, clientX: 100, clientY: 100 });
    fireEvent.pointerMove(viewport, { clientX: 200, clientY: 150, shiftKey: true });
    fireEvent.pointerUp(viewport, { button: 0, clientX: 200, clientY: 150, shiftKey: true });
    await tick();
    expect(screen.getByText("100 × 100 px")).toBeTruthy();
  });

  it("cannot nudge the selection out of the viewport", async () => {
    const { container } = await mountOverlay();
    const viewport = container.querySelector(".overlay-viewport")!;
    fireEvent.pointerDown(viewport, { button: 0, clientX: 0, clientY: 100 });
    fireEvent.pointerMove(viewport, { clientX: 200, clientY: 250 });
    fireEvent.pointerUp(viewport, { button: 0, clientX: 200, clientY: 250 });
    await tick();
    for (let i = 0; i < 5; i++) {
      fireEvent.keyDown(window, { key: "ArrowLeft" });
    }
    await tick();
    const left = parseFloat((container.querySelector(".crop-frame") as HTMLElement).style.left);
    expect(left).toBeGreaterThanOrEqual(0);
  });
});

describe("multi-monitor overlay synchronization", () => {
  const twoDisplays = [
    {
      id: "disp-0",
      index: 0,
      virtualRect: { left: 0, top: 0, width: 1000, height: 800 },
      scale: 2,
      cssPerVirtual: 1,
      pixelsPerVirtual: 2,
      isPrimary: true,
    },
    {
      id: "disp-1",
      index: 1,
      virtualRect: { left: 1000, top: 0, width: 1200, height: 900 },
      scale: 1,
      cssPerVirtual: 1,
      pixelsPerVirtual: 1,
      isPrimary: false,
    },
  ];

  it("projects spanning selections from another overlay and hides duplicate toolbar/badge", async () => {
    h.invoke.mockResolvedValue(fullscreenSession());
    const { container } = render(OverlayPage);
    await waitFor(() => expect(h.listeners.has("overlay-selection-sync")).toBe(true));

    // Act as secondary display (disp-1, x >= 1000), while cursor/drag started on disp-0
    emit("capture-ready", {
      sessionId: "cap-7",
      displayIndex: 1,
      display: twoDisplays[1],
      allDisplays: twoDisplays,
      path: "/tmp/eisen-full-1.png",
      scale: 1,
      isCursorDisplay: false,
    });
    await tick();

    // Secondary non-cursor display does not render the ready hint
    expect(screen.queryByText(en.overlay.hint)).toBeNull();

    // Receive synced drag spanning [900..1300, 100..300] anchored on disp-1 (drag released on disp-1)
    emit("overlay-selection-sync", {
      sessionId: "cap-7",
      sourceDisplayIndex: 0,
      start: { x: 900, y: 100 },
      current: { x: 1300, y: 300 },
      interaction: "idle",
      selectionConfirmed: true,
      anchorDisplayIndex: 1,
      shiftDown: false,
      spaceDown: false,
    });
    await tick();

    // Frame on disp-1 starts at -100px (clipped at viewport edge), width 400px
    const frame = container.querySelector(".crop-frame") as HTMLElement;
    expect(frame).toBeTruthy();
    expect(frame.style.left).toBe("-100px");
    expect(frame.style.width).toBe("400px");

    // Top-left corner (900, 100) is on disp-0, so size badge renders ONLY on disp-0 (not disp-1)
    expect(container.querySelector(".size-badge")).toBeNull();
    // Anchor is disp-1, so floating toolbar renders here
    expect(container.querySelector(".floating-toolbar")).toBeTruthy();

    fireEvent.click(toolbarBtn(`${en.overlay.copyToClipboard} (Enter / DblClick)`));
    await waitFor(() => {
      expect(h.invoke.mock.calls.some(([cmd]) => cmd === "cmd_commit_region")).toBe(true);
    });
    const [, args] = h.invoke.mock.calls.find(([cmd]) => cmd === "cmd_commit_region")!;
    expect(args.rect).toEqual({ left: 900, top: 100, width: 400, height: 200 });
    expect(args.sessionId).toBe("cap-7");
    expect(args.anchorDisplayId).toBe("disp-1");
  });

  it("broadcasts overlay-selection-sync when dragging from display 0 across to display 1", async () => {
    const { container } = render(OverlayPage);
    await waitFor(() => expect(h.listeners.has("capture-ready")).toBe(true));

    emit("capture-ready", {
      sessionId: "cap-8",
      displayIndex: 0,
      display: twoDisplays[0],
      allDisplays: twoDisplays,
      path: "/tmp/eisen-full-0.png",
      scale: 2,
      isCursorDisplay: true,
    });
    await tick();

    const viewport = container.querySelector(".overlay-viewport")!;
    fireEvent.pointerDown(viewport, { button: 0, clientX: 850, clientY: 100 });
    fireEvent.pointerMove(viewport, { clientX: 1150, clientY: 250 });
    fireEvent.pointerUp(viewport, { button: 0, clientX: 1150, clientY: 250 });
    await tick();

    // Size badge shows mixed-DPI output at 2x scale: (300*2) x (150*2) = 600 x 300 px
    expect(screen.getByText("600 × 300 px")).toBeTruthy();
    // Drag ended at virtual x=1150 (on disp-1), so toolbar moves to disp-1 and is hidden on disp-0
    expect(container.querySelector(".floating-toolbar")).toBeNull();
    expect(h.emit).toHaveBeenCalledWith(
      "overlay-selection-sync",
      expect.objectContaining({
        sessionId: "cap-8",
        sourceDisplayIndex: 0,
        anchorDisplayIndex: 1,
        selectionConfirmed: true,
      }),
    );
  });

  it("targets per-window lifecycle events to this WebviewWindow and leaves sync/reset global", async () => {
    h.windowLabel = "overlay-0";
    render(OverlayPage);
    await waitFor(() => expect(h.listeners.has("overlay-reset")).toBe(true));

    const expectedTarget = { target: { kind: "WebviewWindow", label: "overlay-0" } };
    expect(h.listenerOptions.get("capture-ready")).toEqual(expectedTarget);
    expect(h.listenerOptions.get("fullscreen-ready")).toEqual(expectedTarget);
    expect(h.listenerOptions.get("region-ready")).toEqual(expectedTarget);
    expect(h.listenerOptions.get("capture-cancel")).toEqual(expectedTarget);
    expect(h.listenerOptions.get("overlay-selection-sync")).toBeUndefined();
    expect(h.listenerOptions.get("overlay-reset")).toBeUndefined();
  });

  it("ignores stray capture-ready payloads aimed at another overlay window", async () => {
    const macAndBetterDisplay = [
      {
        id: "1",
        index: 0,
        virtualRect: { left: 0, top: 0, width: 1512, height: 982 },
        scale: 2,
        cssPerVirtual: 1,
        pixelsPerVirtual: 2,
        isPrimary: true,
      },
      {
        id: "4",
        index: 1,
        virtualRect: { left: -1280, top: 0, width: 1280, height: 720 },
        scale: 1,
        cssPerVirtual: 1,
        pixelsPerVirtual: 1,
        isPrimary: false,
      },
    ];
    h.windowLabel = "overlay-0";
    const { container } = render(OverlayPage);
    await waitFor(() => expect(h.listeners.has("capture-ready")).toBe(true));

    emit("capture-ready", {
      targetLabel: "overlay-0",
      sessionId: "cap-9",
      displayIndex: 0,
      display: macAndBetterDisplay[0],
      allDisplays: macAndBetterDisplay,
      path: "/tmp/eisen-full-0.png",
      scale: 2,
      isCursorDisplay: true,
    });
    // Stray payload meant for overlay-1 must not overwrite overlay-0's state
    emit("capture-ready", {
      targetLabel: "overlay-1",
      sessionId: "cap-9",
      displayIndex: 1,
      display: macAndBetterDisplay[1],
      allDisplays: macAndBetterDisplay,
      path: "/tmp/eisen-full-1.png",
      scale: 1,
      isCursorDisplay: false,
    });
    await tick();

    const img = container.querySelector(".full-screen-img") as HTMLImageElement;
    expect(img.getAttribute("src")).toContain(encodeURIComponent("/tmp/eisen-full-0.png"));
    expect(img.getAttribute("src")).not.toContain(encodeURIComponent("/tmp/eisen-full-1.png"));

    const viewport = container.querySelector(".overlay-viewport")!;
    fireEvent.pointerDown(viewport, { button: 0, clientX: 100, clientY: 100 });
    fireEvent.pointerMove(viewport, { clientX: 1400, clientY: 900 });
    fireEvent.pointerUp(viewport, { button: 0, clientX: 1400, clientY: 900 });
    await tick();

    expect(screen.getByText("2600 × 1600 px")).toBeTruthy();
    const frame = container.querySelector(".crop-frame") as HTMLElement;
    expect(frame.style.left).toBe("100px");
    expect(frame.style.top).toBe("100px");
    expect(frame.style.width).toBe("1300px");
    expect(frame.style.height).toBe("800px");

    const dimmers = [...container.querySelectorAll(".dimmer-box")] as HTMLElement[];
    expect(dimmers).toHaveLength(4);
    expect(dimmers[0].style.height).toBe("100px");
    expect(dimmers[1].style.top).toBe("900px");
    expect(dimmers[2].style.width).toBe("100px");
    expect(dimmers[2].style.height).toBe("800px");
    expect(dimmers[3].style.left).toBe("1400px");
    expect(dimmers[3].style.height).toBe("800px");
  });

  it("clears image and selection state on a sibling overlay when overlay-reset matches sessionId", async () => {
    h.windowLabel = "overlay-1";
    const { container } = render(OverlayPage);
    await waitFor(() => expect(h.listeners.has("overlay-reset")).toBe(true));

    emit("capture-ready", {
      targetLabel: "overlay-1",
      sessionId: "cap-10",
      displayIndex: 1,
      display: twoDisplays[1],
      allDisplays: twoDisplays,
      path: "/tmp/eisen-full-1.png",
      scale: 1,
      isCursorDisplay: false,
    });
    emit("overlay-selection-sync", {
      sessionId: "cap-10",
      sourceDisplayIndex: 0,
      start: { x: 900, y: 100 },
      current: { x: 1300, y: 300 },
      interaction: "idle",
      selectionConfirmed: true,
      anchorDisplayIndex: 1,
      shiftDown: false,
      spaceDown: false,
    });
    await tick();

    expect(container.querySelector(".full-screen-img")).toBeTruthy();
    expect(container.querySelector(".crop-frame")).toBeTruthy();

    // Unrelated sessionId must leave overlay intact
    emit("overlay-reset", "cap-other");
    await tick();
    expect(container.querySelector(".full-screen-img")).toBeTruthy();
    expect(container.querySelector(".crop-frame")).toBeTruthy();

    emit("overlay-reset", "cap-10");
    await tick();
    expect(container.querySelector(".full-screen-img")).toBeNull();
    expect(container.querySelector(".crop-frame")).toBeNull();
  });
});

describe("quick annotation controls", () => {
  it("selects tools and exposes undo and redo after a selection", async () => {
    h.invoke.mockResolvedValue(undefined);
    render(OverlayPage);
    await waitFor(() => expect(h.listeners.has("region-ready")).toBe(true));
    emit("capture-ready", { path: "/tmp/eisen-full.png", scale: 1 });
    emit("region-ready", { left: 30, top: 40, width: 120, height: 90 });
    await tick();
    await fireEvent.keyDown(window, { key: "a" });
    await waitFor(() => expect(screen.getByRole("button", { name: "Arrow (A)" }).classList.contains("chosen")).toBe(true));
    expect((screen.getByRole("button", { name: "Undo" }) as HTMLButtonElement).disabled).toBe(true);
    await fireEvent.keyDown(window, { key: "?" });
    expect(screen.getByText("Capture shortcuts")).toBeTruthy();
  });
});
