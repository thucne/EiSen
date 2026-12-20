import { fireEvent, render, screen, waitFor } from "@testing-library/svelte";
import { tick } from "svelte";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { setLang } from "$lib/i18n";
import type { Block, RecognitionSnapshot } from "$lib/editor/recognition";

const invokeMock = vi.fn();

vi.mock("@tauri-apps/api/core", () => ({
  invoke: (...args: unknown[]) => invokeMock(...args),
}));

import ReadPanel from "./ReadPanel.svelte";

const sampleBlocks: Block[] = [
  {
    x: 0.05,
    y: 0.1,
    width: 0.6,
    height: 0.08,
    text: "Hello ops@example.com https://example.com/docs #6366f1",
    qr: false,
  },
  {
    x: 0.05,
    y: 0.3,
    width: 0.5,
    height: 0.08,
    text: "Plain selectable sentence",
    qr: false,
  },
  {
    x: 0.65,
    y: 0.5,
    width: 0.25,
    height: 0.25,
    text: "QR-PAYLOAD-12345",
    qr: true,
  },
];

const sampleFrame = { x: 40, y: 20, width: 200, height: 100 };

function makeSnapshot(): RecognitionSnapshot {
  return {
    bytes: new Uint8Array([137, 80, 78, 71, 13, 10, 26, 10]),
    frame: sampleFrame,
  };
}

let showModalSpy: ReturnType<typeof vi.fn>;
let closeSpy: ReturnType<typeof vi.fn>;
let createObjectURLSpy: ReturnType<typeof vi.fn>;
let revokeObjectURLSpy: ReturnType<typeof vi.fn>;
let fetchSpy: ReturnType<typeof vi.fn>;
const originalUserAgent = navigator.userAgent;

function setUserAgent(ua: string) {
  Object.defineProperty(navigator, "userAgent", {
    value: ua,
    configurable: true,
  });
}

beforeEach(() => {
  setLang("en");
  invokeMock.mockReset();
  invokeMock.mockImplementation((cmd: string) => {
    if (cmd === "cmd_recognize") return Promise.resolve(sampleBlocks);
    if (cmd === "cmd_write_text") return Promise.resolve();
    return Promise.resolve();
  });

  showModalSpy = vi.fn(function (this: HTMLDialogElement) {
    this.setAttribute("open", "");
  });
  closeSpy = vi.fn(function (this: HTMLDialogElement) {
    this.removeAttribute("open");
    this.dispatchEvent(new Event("close"));
  });
  Object.defineProperty(HTMLDialogElement.prototype, "showModal", {
    value: showModalSpy,
    configurable: true,
  });
  Object.defineProperty(HTMLDialogElement.prototype, "close", {
    value: closeSpy,
    configurable: true,
  });

  createObjectURLSpy = vi.fn(() => "blob:read-panel-test");
  revokeObjectURLSpy = vi.fn();
  vi.stubGlobal("URL", {
    ...URL,
    createObjectURL: createObjectURLSpy,
    revokeObjectURL: revokeObjectURLSpy,
  });
  fetchSpy = vi.fn(() => {
    throw new Error("Remote network requests are forbidden");
  });
  vi.stubGlobal("fetch", fetchSpy);
  setUserAgent("Mozilla/5.0 (Macintosh; Intel Mac OS X 14_0)");
});

afterEach(() => {
  setUserAgent(originalUserAgent);
  vi.unstubAllGlobals();
});

describe("ReadPanel", () => {
  it("opens once as native modal without redundant ARIA, requires confirmation, and guards double close/redact", async () => {
    const close = vi.fn();
    const cover = vi.fn();
    const view = render(ReadPanel, {
      props: {
        snapshot: async () => makeSnapshot(),
        close,
        cover,
      },
    });

    const dialog = view.container.querySelector("dialog")!;
    expect(dialog.hasAttribute("role")).toBe(false);
    expect(dialog.hasAttribute("aria-modal")).toBe(false);
    expect(showModalSpy).toHaveBeenCalledTimes(1);

    await waitFor(() => expect(screen.getByText("Plain selectable sentence")).toBeTruthy());
    // Sensitive suggestions (email line + QR line) are pre-checked, never auto-redacted.
    expect(cover).not.toHaveBeenCalled();

    const redactBtn = screen.getByRole("button", { name: /Redact selected lines \(2\)/ });
    await fireEvent.click(redactBtn);
    await fireEvent.click(redactBtn);

    expect(cover).toHaveBeenCalledTimes(1);
    expect(cover).toHaveBeenCalledWith([sampleBlocks[0], sampleBlocks[2]], sampleFrame);

    view.unmount();
    expect(revokeObjectURLSpy).toHaveBeenCalledWith("blob:read-panel-test");

    const secondClose = vi.fn();
    const view2 = render(ReadPanel, {
      props: {
        snapshot: async () => makeSnapshot(),
        close: secondClose,
        cover: vi.fn(),
      },
    });
    await waitFor(() => expect(screen.getByRole("button", { name: "Close OCR panel" })).toBeTruthy());
    const closeBtn = screen.getByRole("button", { name: "Close OCR panel" });
    await fireEvent.click(closeBtn);
    await fireEvent.click(closeBtn);
    expect(secondClose).toHaveBeenCalledTimes(1);
    view2.unmount();
  });

  it("ignores stale snapshot errors after unmount", async () => {
    let rejectSnap!: (err: unknown) => void;
    const snapshot = () =>
      new Promise<RecognitionSnapshot>((_, reject) => {
        rejectSnap = reject;
      });
    const view = render(ReadPanel, {
      props: { snapshot, close: vi.fn(), cover: vi.fn() },
    });
    view.unmount();
    rejectSnap(new Error("late failure"));
    await Promise.resolve();
    await tick();
    expect(invokeMock).not.toHaveBeenCalledWith("cmd_recognize", expect.anything());
  });

  it("copies individual email, URL, and color matches with one click and renders no links", async () => {
    const view = render(ReadPanel, {
      props: { snapshot: async () => makeSnapshot(), close: vi.fn(), cover: vi.fn() },
    });
    await waitFor(() => expect(screen.getByRole("button", { name: /Copy Email: ops@example\.com/ })).toBeTruthy());
    expect(view.container.querySelectorAll("a")).toHaveLength(0);

    await fireEvent.click(screen.getByRole("button", { name: /Copy Email: ops@example\.com/ }));
    expect(invokeMock).toHaveBeenCalledWith("cmd_write_text", { text: "ops@example.com" });

    await fireEvent.click(screen.getByRole("button", { name: /Copy URL: https:\/\/example\.com\/docs/ }));
    expect(invokeMock).toHaveBeenCalledWith("cmd_write_text", { text: "https://example.com/docs" });
    expect(screen.getByRole("status").textContent).toContain("not opened");

    const colorBtn = screen.getByRole("button", { name: /Copy Color: #6366f1/ });
    expect(colorBtn.querySelector(".color-swatch")).toBeTruthy();
    await fireEvent.click(colorBtn);
    expect(invokeMock).toHaveBeenCalledWith("cmd_write_text", { text: "#6366f1" });
    expect(fetchSpy).not.toHaveBeenCalled();

    // Line text itself is not a button, and context menu is never prevented.
    const lineText = screen.getByText("Plain selectable sentence");
    expect(lineText.closest("button")).toBeNull();
    const ctxEvent = new MouseEvent("contextmenu", { bubbles: true, cancelable: true });
    lineText.dispatchEvent(ctxEvent);
    expect(ctxEvent.defaultPrevented).toBe(false);

    view.unmount();
  });

  it("preserves copy-all formatted output and copies individual lines", async () => {
    render(ReadPanel, {
      props: { snapshot: async () => makeSnapshot(), close: vi.fn(), cover: vi.fn() },
    });
    await waitFor(() => expect(screen.getByText("Plain selectable sentence")).toBeTruthy());

    await fireEvent.click(screen.getByRole("button", { name: "Copy all" }));
    expect(invokeMock).toHaveBeenCalledWith("cmd_write_text", {
      text: sampleBlocks.map((b) => b.text).join("\n"),
    });

    await fireEvent.click(screen.getByRole("button", { name: "Copy line: Plain selectable sentence" }));
    expect(invokeMock).toHaveBeenCalledWith("cmd_write_text", {
      text: "Plain selectable sentence",
    });

    const formatSelect = screen.getByLabelText("Format") as HTMLSelectElement;
    await fireEvent.change(formatSelect, { target: { value: "table" } });
    await fireEvent.click(screen.getByRole("button", { name: "Copy all" }));
    expect(invokeMock).toHaveBeenLastCalledWith("cmd_write_text", {
      text: expect.stringContaining("Plain selectable sentence"),
    });
  });

  it("guides macOS Translate locally, blocks QR/URL selections, and supports Windows Copy for translation", async () => {
    const view = render(ReadPanel, {
      props: { snapshot: async () => makeSnapshot(), close: vi.fn(), cover: vi.fn() },
    });
    await waitFor(() => expect(screen.getByRole("textbox", { name: "Recognized text output" })).toBeTruthy());
    expect(view.container.textContent).toContain("right-click → Translate");

    const textarea = screen.getByRole("textbox", { name: "Recognized text output" }) as HTMLTextAreaElement;
    const translateBtn = screen.getByRole("button", { name: "Copy for translation" });

    // Empty selection -> guides user, does not write clipboard.
    await fireEvent.click(translateBtn);
    expect(screen.getByRole("status").textContent).toContain("Select text");
    expect(invokeMock).not.toHaveBeenCalledWith("cmd_write_text", expect.anything());

    // URL selection -> blocked.
    const urlStart = textarea.value.indexOf("https://example.com/docs");
    textarea.focus();
    textarea.setSelectionRange(urlStart, urlStart + "https://example.com/docs".length);
    await fireEvent.select(textarea);
    await fireEvent.click(translateBtn);
    expect(screen.getByRole("status").textContent).toContain("URLs are kept local");
    expect(invokeMock).not.toHaveBeenCalledWith("cmd_write_text", expect.anything());

    // QR payload selection -> blocked.
    const qrStart = textarea.value.indexOf("QR-PAYLOAD-12345");
    textarea.setSelectionRange(qrStart, qrStart + "QR-PAYLOAD-12345".length);
    await fireEvent.select(textarea);
    await fireEvent.click(translateBtn);
    expect(screen.getByRole("status").textContent).toContain("QR content is kept local");
    expect(invokeMock).not.toHaveBeenCalledWith("cmd_write_text", expect.anything());

    // Plain selection -> copied locally only.
    const plainStart = textarea.value.indexOf("Plain selectable sentence");
    textarea.setSelectionRange(plainStart, plainStart + "Plain selectable sentence".length);
    await fireEvent.select(textarea);
    await fireEvent.click(translateBtn);
    expect(invokeMock).toHaveBeenCalledWith("cmd_write_text", { text: "Plain selectable sentence" });
    expect(fetchSpy).not.toHaveBeenCalled();

    view.unmount();

    // Windows copy switches to Copy for Translation instructions.
    setUserAgent("Mozilla/5.0 (Windows NT 10.0; Win64; x64)");
    setLang("vi");
    const winView = render(ReadPanel, {
      props: { snapshot: async () => makeSnapshot(), close: vi.fn(), cover: vi.fn() },
    });
    await waitFor(() => expect(winView.container.textContent).toContain("Sao chép để dịch"));
    expect(winView.container.textContent).toContain("Công cụ dịch quyết định cách xử lý văn bản");
    expect(winView.container.textContent).not.toContain("macOS");
    winView.unmount();
  });
});
