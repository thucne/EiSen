import { fireEvent, render, screen } from "@testing-library/svelte";
import { describe, expect, it, vi } from "vitest";
import { defaultAppearance } from "$lib/editor/appearance";
import AppearancePanel from "./AppearancePanel.svelte";

describe("AppearancePanel", () => {
  it("enables the background and reports changes", async () => {
    const onchange = vi.fn();
    render(AppearancePanel, { props: { value: { ...defaultAppearance }, lang: "en", onchange, onerror: vi.fn() } });
    await fireEvent.click(screen.getByLabelText("Add background"));
    expect(onchange).toHaveBeenCalledWith({ ...defaultAppearance, enabled: true });
  });
  it("exposes localized controls and keeps the editor preference independent", async () => {
    const onchange = vi.fn();
    render(AppearancePanel, { props: { value: { ...defaultAppearance, enabled: true }, lang: "vi", onchange, onerror: vi.fn() } });
    expect(screen.getByLabelText("Tỷ lệ khung hình")).toBeTruthy();
    await fireEvent.click(screen.getByLabelText("Giữ trình chỉnh sửa sau khi sao chép hoặc lưu"));
    expect(onchange).toHaveBeenCalledWith({ ...defaultAppearance, enabled: true, keepOpen: true });
  });
});
