import type { UiLang } from "$lib/i18n";
import type { QuickTool } from "./annotations";

export const quickTools: { tool: QuickTool; key: string; symbol: string }[] = [
  { tool: "arrow", key: "a", symbol: "↗" },
  { tool: "rect", key: "r", symbol: "▭" },
  { tool: "redact", key: "k", symbol: "■" },
  { tool: "text", key: "t", symbol: "T" },
  { tool: "highlight", key: "h", symbol: "▰" },
];

const labels = {
  en: {
    pin: "Pin to screen", scroll: "Scrolling capture", help: "Help", window: "Select window",
    shortcuts: "Capture shortcuts", drawing: "A Arrow · R Rectangle · K Redact · T Text · H Highlight",
    actions: "Enter Copy · S Save · E Edit · O OCR · P Pin · W Window",
    undo: "⌘/Ctrl Z Undo · Shift ⌘/Ctrl Z Redo · Esc Cancel",
    copy: "Copy", edit: "Edit", close: "Close", opacity: "Opacity", through: "Pass clicks",
    throughHelp: "Pass clicks. Restore from the tray.", resize: "Resize pin", image: "Pinned capture", text: "Text",
  },
  vi: {
    pin: "Ghim lên màn hình", scroll: "Chụp cuộn", help: "Trợ giúp", window: "Chọn cửa sổ",
    shortcuts: "Phím tắt chụp", drawing: "A Mũi tên · R Hình chữ nhật · K Che · T Chữ · H Tô sáng",
    actions: "Enter Sao chép · S Lưu · E Sửa · O OCR · P Ghim · W Cửa sổ",
    undo: "⌘/Ctrl Z Hoàn tác · Shift ⌘/Ctrl Z Làm lại · Esc Hủy",
    copy: "Sao chép", edit: "Sửa", close: "Đóng", opacity: "Độ trong suốt", through: "Cho nhấp xuyên",
    throughHelp: "Cho nhấp xuyên. Khôi phục từ khay hệ thống.", resize: "Đổi kích thước", image: "Ảnh đã ghim", text: "Văn bản",
  },
};
export function overlayLabels(language: UiLang) { return labels[language]; }
