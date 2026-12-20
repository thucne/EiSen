import { fireEvent, render, screen, waitFor } from "@testing-library/svelte";
import { tick } from "svelte";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { get } from "svelte/store";
import { en } from "$lib/i18n/en";
import { setLang } from "$lib/i18n";
import { beginDraw, elements, extendDraw, endDraw, reset } from "$lib/editor/store";

const invokeMock = vi.fn();
const listenHandlers = new Map<string, (event?: unknown) => void>();
const getEditorSessionMock = vi.fn();
const getConfigMock = vi.fn();
const adoptEditorSessionMock = vi.fn();
const closeWindowMock = vi.fn();

vi.mock("@tauri-apps/api/core", () => ({
  convertFileSrc: (path: string) => `asset://${path}`,
  invoke: (...args: unknown[]) => invokeMock(...args),
}));

vi.mock("@tauri-apps/api/event", () => ({
  listen: vi.fn((event: string, cb: (event?: unknown) => void) => {
    listenHandlers.set(event, cb);
    return Promise.resolve(() => listenHandlers.delete(event));
  }),
}));

vi.mock("@tauri-apps/api/window", () => ({
  getCurrentWindow: () => ({
    onFocusChanged: vi.fn(() => Promise.resolve(() => {})),
    onCloseRequested: vi.fn(() => Promise.resolve(() => {})),
    close: closeWindowMock,
  }),
}));

vi.mock("$lib/api", () => ({
  getEditorSession: (...args: unknown[]) => getEditorSessionMock(...args),
  getConfig: (...args: unknown[]) => getConfigMock(...args),
  adoptEditorSession: (...args: unknown[]) => adoptEditorSessionMock(...args),
  copyEditor: vi.fn(() => Promise.resolve()),
  saveEditor: vi.fn(() => Promise.resolve({ path: "/tmp/out.png" })),
  copyAndSaveEditor: vi.fn(() => Promise.resolve({ path: "/tmp/out.png" })),
  copyBytes: vi.fn(() => Promise.resolve()),
  saveBytes: vi.fn(() => Promise.resolve({ path: "/tmp/out.png" })),
  copyAndSaveBytes: vi.fn(() => Promise.resolve({ path: "/tmp/out.png" })),
  extractEditorText: vi.fn(() => Promise.resolve("copied text")),
  extractTextBytes: vi.fn(() => Promise.resolve("copied text")),
  showFeedback: vi.fn(() => Promise.resolve()),
}));

vi.mock("$lib/editor/session", async (importOriginal) => {
  const actual = await importOriginal<typeof import("$lib/editor/session")>();
  return {
    ...actual,
    decodeEditorImage: vi.fn(() => Promise.resolve()),
  };
});

import EditorPage from "./+page.svelte";

function makePasteEvent(items: Array<{ kind: string; type: string; file?: File }>, files: File[] = []) {
  const event = new Event("paste", { bubbles: true, cancelable: true }) as ClipboardEvent;
  Object.defineProperty(event, "clipboardData", {
    value: {
      items: items.map((item) => ({
        kind: item.kind,
        type: item.type,
        getAsFile: () => item.file ?? null,
      })),
      files,
    },
    configurable: true,
  });
  return event;
}

beforeEach(() => {
  setLang("en");
  reset();
  listenHandlers.clear();
  invokeMock.mockReset();
  invokeMock.mockResolvedValue(undefined);
  getEditorSessionMock.mockReset();
  getEditorSessionMock.mockResolvedValue({
    path: "/tmp/capture.png",
    rect: { left: 0, top: 0, width: 400, height: 200 },
    scale: 1,
  });
  getConfigMock.mockReset();
  getConfigMock.mockResolvedValue({ lang: "En", pen_smoothing: "Medium" });
  adoptEditorSessionMock.mockReset();
  closeWindowMock.mockReset();

  Object.defineProperty(HTMLDialogElement.prototype, "showModal", {
    value: vi.fn(function (this: HTMLDialogElement) {
      this.setAttribute("open", "");
    }),
    configurable: true,
  });
  Object.defineProperty(HTMLDialogElement.prototype, "close", {
    value: vi.fn(function (this: HTMLDialogElement) {
      this.removeAttribute("open");
      this.dispatchEvent(new Event("close"));
    }),
    configurable: true,
  });
});

afterEach(() => {
  reset();
});

describe("EditorPage header & image paste", () => {
  it("renders an accessible header toolbar with named controls and roving keyboard focus", async () => {
    render(EditorPage);
    await waitFor(() => expect(screen.getByRole("button", { name: "Zoom in" })).toBeTruthy());

    const toolbar = screen.getByRole("toolbar", { name: "Editor actions" });
    expect(toolbar).toBeTruthy();

    for (const btn of toolbar.querySelectorAll("button")) {
      expect(btn.getAttribute("type")).toBe("button");
      expect(btn.getAttribute("aria-label")?.trim().length).toBeGreaterThan(0);
    }

    const ocrPlus = screen.getByRole("button", { name: /OCR\+/ });
    expect(ocrPlus.getAttribute("aria-haspopup")).toBe("dialog");
    expect(ocrPlus.getAttribute("aria-expanded")).toBe("false");

    const buttons = Array.from(toolbar.querySelectorAll<HTMLButtonElement>("button"));
    expect(buttons.filter((b) => b.tabIndex === 0)).toHaveLength(1);

    buttons[0].focus();
    await fireEvent.keyDown(buttons[0], { key: "ArrowRight" });
    expect(document.activeElement).toBe(buttons[1]);
    await fireEvent.keyDown(buttons[1], { key: "End" });
    expect(document.activeElement).toBe(buttons[buttons.length - 1]);
  });

  it("keeps plain Copy visible and exposes Copy & Save through the save arrow", async () => {
    const api = await import("$lib/api");
    render(EditorPage);
    await screen.findByRole("button", { name: "Zoom in" });
    const copy = screen.getByRole("button", { name: en.actions.copy });
    expect(copy.textContent).toContain(en.actions.copy);
    expect(screen.queryByRole("button", { name: en.actions.copyAndSave })).toBeNull();
    const toggle = screen.getByRole("button", { name: "Export" });
    await fireEvent.click(toggle);
    const choice = screen.getByRole("button", { name: en.actions.copyAndSave });
    await fireEvent.keyDown(choice, { key: "Escape" });
    expect(document.activeElement).toBe(toggle);
    expect(closeWindowMock).not.toHaveBeenCalled();
    const field = document.createElement("textarea");
    document.body.append(field);
    try {
      expect(await fireEvent.keyDown(field, { key: "c", metaKey: true })).toBe(true);
      expect(api.copyEditor).not.toHaveBeenCalled();
    } finally {
      field.remove();
    }
    await fireEvent.keyDown(window, { key: "c", metaKey: true });
    await waitFor(() => expect(api.copyEditor).toHaveBeenCalledTimes(1));
    expect(api.copyAndSaveEditor).not.toHaveBeenCalled();
  });

  it("pastes PNG/JPEG from ClipboardEvent.items only and rejects files-only or non-image items", async () => {
    render(EditorPage);
    await waitFor(() => expect(screen.getByRole("button", { name: "Zoom in" })).toBeTruthy());

    const pngBytes = new Uint8Array([137, 80, 78, 71]);
    const pngFile = new File([pngBytes], "clip.png", { type: "image/png" });

    // files-only must be ignored.
    const filesOnly = makePasteEvent([], [pngFile]);
    window.dispatchEvent(filesOnly);
    await tick();
    expect(filesOnly.defaultPrevented).toBe(false);
    expect(invokeMock).not.toHaveBeenCalledWith("cmd_import_image", expect.anything());

    // webp must be ignored.
    const webp = makePasteEvent([{ kind: "file", type: "image/webp", file: pngFile }]);
    window.dispatchEvent(webp);
    await tick();
    expect(webp.defaultPrevented).toBe(false);
    expect(invokeMock).not.toHaveBeenCalledWith("cmd_import_image", expect.anything());

    // PNG via items invokes cmd_import_image with byte array.
    const valid = makePasteEvent([
      { kind: "string", type: "text/plain" },
      { kind: "file", type: "image/png", file: pngFile },
    ]);
    window.dispatchEvent(valid);
    expect(valid.defaultPrevented).toBe(true);
    await waitFor(() =>
      expect(invokeMock).toHaveBeenCalledWith("cmd_import_image", { bytes: [137, 80, 78, 71] }),
    );
  });

  it("does not override text inputs and refuses to replace unsaved edits on paste", async () => {
    const view = render(EditorPage);
    await waitFor(() => expect(screen.getByRole("button", { name: "Zoom in" })).toBeTruthy());

    const pngFile = new File([new Uint8Array([255, 216, 255])], "clip.jpg", { type: "image/jpeg" });

    // Paste inside an input keeps default behavior and skips import.
    const input = document.createElement("input");
    view.container.appendChild(input);
    const inInput = makePasteEvent([{ kind: "file", type: "image/jpeg", file: pngFile }]);
    input.dispatchEvent(inInput);
    await tick();
    expect(inInput.defaultPrevented).toBe(false);
    expect(invokeMock).not.toHaveBeenCalledWith("cmd_import_image", expect.anything());

    // Unsaved annotation blocks image paste and preserves edits.
    const id = beginDraw("rectangle", { x: 10, y: 10 });
    extendDraw(id, { x: 60, y: 50 });
    endDraw(id);
    await tick();

    const blocked = makePasteEvent([{ kind: "file", type: "image/jpeg", file: pngFile }]);
    window.dispatchEvent(blocked);
    await tick();
    expect(blocked.defaultPrevented).toBe(true);
    expect(invokeMock).not.toHaveBeenCalledWith("cmd_import_image", expect.anything());
    expect(view.container.textContent).toContain(en.editor.keptOpen);
  });

  it("blocks image paste and avoids nudging annotations when using header toolbar arrows", async () => {
    render(EditorPage);
    await waitFor(() => expect(screen.getByRole("button", { name: "Zoom in" })).toBeTruthy());

    const id = beginDraw("rectangle", { x: 10, y: 10 });
    extendDraw(id, { x: 60, y: 50 });
    endDraw(id);
    await tick();

    const toolbar = screen.getByRole("toolbar", { name: "Editor actions" });
    const buttons = Array.from(toolbar.querySelectorAll<HTMLButtonElement>("button"));
    buttons[0].focus();
    await fireEvent.keyDown(buttons[0], { key: "ArrowRight" });
    expect(document.activeElement).toBe(buttons[1]);
    expect((get(elements)[0] as { x: number }).x).toBe(10);

    // Open OCR+ modal and confirm aria-expanded updates and paste is blocked.
    const ocrPlus = screen.getByRole("button", { name: /OCR\+/ });
    await fireEvent.click(ocrPlus);
    await tick();
    expect(ocrPlus.getAttribute("aria-expanded")).toBe("true");

    const pngFile = new File([new Uint8Array([137, 80, 78, 71])], "clip.png", { type: "image/png" });
    const whileModalOpen = makePasteEvent([{ kind: "file", type: "image/png", file: pngFile }]);
    window.dispatchEvent(whileModalOpen);
    await tick();
    expect(whileModalOpen.defaultPrevented).toBe(true);
    expect(invokeMock).not.toHaveBeenCalledWith("cmd_import_image", expect.anything());

    // Closing modal restores aria-expanded to false.
    const closeBtn = screen.getByRole("button", { name: "Close OCR panel" });
    await fireEvent.click(closeBtn);
    await tick();
    expect(ocrPlus.getAttribute("aria-expanded")).toBe("false");
  });
});
