import { render, waitFor } from "@testing-library/svelte";
import type { Snippet } from "svelte";
import { beforeEach, describe, expect, it, vi } from "vitest";

const h = vi.hoisted(() => ({
  listeners: new Map<string, (event: { payload: unknown }) => void>(),
  goto: vi.fn(),
}));

vi.mock("@tauri-apps/api/event", () => ({
  listen: (event: string, callback: (event: { payload: unknown }) => void) => {
    h.listeners.set(event, callback);
    return Promise.resolve(() => h.listeners.delete(event));
  },
}));
vi.mock("$app/navigation", () => ({ goto: h.goto }));
vi.mock("$lib/i18n", () => ({ watchLang: vi.fn().mockResolvedValue(() => {}) }));

import Layout from "./+layout.svelte";

const emptyChildren = (() => undefined) as unknown as Snippet;

beforeEach(() => {
  h.listeners.clear();
  h.goto.mockReset().mockResolvedValue(undefined);
});

describe("route history handoff", () => {
  it("returns to the hub when the tray requests History", async () => {
    render(Layout, { props: { children: emptyChildren } });
    await waitFor(() => expect(h.listeners.has("show-history")).toBe(true));

    h.listeners.get("show-history")?.({ payload: undefined });
    expect(h.goto).toHaveBeenCalledWith("/");
  });

  it("marks non-overlay Windows routes with windows-surface and skips overlay/feedback", () => {
    const origUa = navigator.userAgent;
    const origPath = window.location.pathname;
    Object.defineProperty(navigator, "userAgent", {
      configurable: true,
      value: "Mozilla/5.0 (Windows NT 10.0; Win64; x64)",
    });
    try {
      document.documentElement.classList.remove("windows-surface");
      window.history.replaceState({}, "", "/");
      const hub = render(Layout, { props: { children: emptyChildren } });
      expect(document.documentElement.classList.contains("windows-surface")).toBe(true);
      hub.unmount();

      document.documentElement.classList.remove("windows-surface");
      window.history.replaceState({}, "", "/overlay");
      const ov = render(Layout, { props: { children: emptyChildren } });
      expect(document.documentElement.classList.contains("windows-surface")).toBe(false);
      ov.unmount();

      document.documentElement.classList.remove("windows-surface");
      window.history.replaceState({}, "", "/feedback");
      const fb = render(Layout, { props: { children: emptyChildren } });
      expect(document.documentElement.classList.contains("windows-surface")).toBe(false);
      fb.unmount();
    } finally {
      document.documentElement.classList.remove("windows-surface");
      window.history.replaceState({}, "", origPath);
      Object.defineProperty(navigator, "userAgent", {
        configurable: true,
        value: origUa,
      });
    }
  });

  it("prevents Cmd+Q default handling on macOS without blocking other shortcuts", () => {
    const origUa = navigator.userAgent;
    Object.defineProperty(navigator, "userAgent", {
      configurable: true,
      value: "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7)",
    });
    const view = render(Layout, { props: { children: emptyChildren } });
    try {
      const cmdQ = new KeyboardEvent("keydown", { key: "q", metaKey: true, cancelable: true });
      window.dispatchEvent(cmdQ);
      expect(cmdQ.defaultPrevented).toBe(true);

      const cmdC = new KeyboardEvent("keydown", { key: "c", metaKey: true, cancelable: true });
      window.dispatchEvent(cmdC);
      expect(cmdC.defaultPrevented).toBe(false);

      Object.defineProperty(navigator, "userAgent", {
        configurable: true,
        value: "Mozilla/5.0 (Windows NT 10.0; Win64; x64)",
      });
      const winMetaQ = new KeyboardEvent("keydown", { key: "q", metaKey: true, cancelable: true });
      window.dispatchEvent(winMetaQ);
      expect(winMetaQ.defaultPrevented).toBe(false);
    } finally {
      view.unmount();
      Object.defineProperty(navigator, "userAgent", {
        configurable: true,
        value: origUa,
      });
    }
  });
});
