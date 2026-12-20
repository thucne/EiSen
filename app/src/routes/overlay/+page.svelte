<script lang="ts">
  import { onMount } from "svelte";
  import { invoke, convertFileSrc } from "@tauri-apps/api/core";
  import { emit, listen, type UnlistenFn } from "@tauri-apps/api/event";
  import { getCurrentWindow } from "@tauri-apps/api/window";
  import { isWindowsUserAgent } from "$lib/hotkeyOptions";
  import {
    ArrowDownUp, ArrowUpRight, CircleHelp, Copy, Download, Edit3, Highlighter,
    PencilRuler, Pin, Redo2, ScanText, Square, Type, Undo2, X,
  } from "@lucide/svelte";
  import Toast from "$lib/components/Toast.svelte";
  import { i18n, initLang, lang } from "$lib/i18n";
  import { showFeedback, type CaptureSession, type SaveResult } from "$lib/api";

  import {
    clampVirtualShift,
    computeAnchorToolbarPosition,
    computeOutputPixelSize,
    intersectRect,
    localToVirtual,
    oppositeCorner,
    resolveAnchorDisplayIndex,
    resolveBadgeDisplayIndex,
    selectionRect,
    virtualToLocalRect,
    type Corner,
    type OverlayDisplay,
    type Point,
    type Rect,
  } from "$lib/overlay/geometry";
  import { drawQuickMarks, rasterizeQuickMarks, type QuickMark, type QuickTool } from "$lib/overlay/annotations";
  import { quickTools, overlayLabels } from "$lib/overlay/labels";
  import WindowPicker from "$lib/components/WindowPicker.svelte";
  import { takeHintShowing } from "$lib/overlay/hintBudget";

  /** Minimum confirmable selection. Below this, the drag is treated as a
   *  stray click: the selection resets but the capture session survives. */
  const MIN_SELECTION_PX = 10;

  type Interaction = "idle" | "drawing" | "moving" | "resizing";

  interface ParsedCaptureReady {
    targetLabel: string | null;
    sessionId: string | null;
    displayIndex: number;
    display: OverlayDisplay | null;
    allDisplays: OverlayDisplay[];
    path: string;
    scale: number;
    isCursorDisplay: boolean;
  }

  interface SelectionSyncPayload {
    sessionId: string | null;
    sourceDisplayIndex: number;
    start: Point;
    current: Point;
    interaction: Interaction;
    selectionConfirmed: boolean;
    anchorDisplayIndex: number;
    shiftDown: boolean;
    spaceDown: boolean;
  }

  function viewport(): { width: number; height: number } {
    return {
      width: typeof window !== "undefined" ? window.innerWidth : 1920,
      height: typeof window !== "undefined" ? window.innerHeight : 1080,
    };
  }

  function readDisplayInfo(raw: unknown): OverlayDisplay | null {
    if (!raw || typeof raw !== "object") return null;
    const d = raw as Record<string, unknown>;
    const vr = d.virtualRect as Record<string, unknown> | undefined;
    if (!vr || typeof d.id !== "string" || typeof d.index !== "number") return null;
    if (
      typeof vr.left !== "number" ||
      typeof vr.top !== "number" ||
      typeof vr.width !== "number" ||
      typeof vr.height !== "number"
    ) {
      return null;
    }
    const scale = typeof d.scale === "number" && Number.isFinite(d.scale) && d.scale > 0 ? d.scale : 1;
    const cssPerVirtual =
      typeof d.cssPerVirtual === "number" && Number.isFinite(d.cssPerVirtual) && d.cssPerVirtual > 0
        ? d.cssPerVirtual
        : 1;
    const pixelsPerVirtual =
      typeof d.pixelsPerVirtual === "number" && Number.isFinite(d.pixelsPerVirtual) && d.pixelsPerVirtual > 0
        ? d.pixelsPerVirtual
        : scale;
    return {
      id: d.id,
      index: d.index,
      virtualRect: { left: vr.left, top: vr.top, width: vr.width, height: vr.height },
      scale,
      cssPerVirtual,
      pixelsPerVirtual,
      isPrimary: Boolean(d.isPrimary),
    };
  }

  function readCaptureReady(payload: unknown): ParsedCaptureReady | null {
    if (typeof payload === "string" && payload.length > 0) {
      return {
        targetLabel: null,
        sessionId: null,
        displayIndex: 0,
        display: null,
        allDisplays: [],
        path: payload,
        scale: 1,
        isCursorDisplay: true,
      };
    }
    if (!payload || typeof payload !== "object") return null;
    const record = payload as Record<string, unknown>;
    if (typeof record.path !== "string" || record.path.length === 0) return null;
    const scale =
      typeof record.scale === "number" && Number.isFinite(record.scale) && record.scale > 0
        ? record.scale
        : 1;
    const parsedDisplays = Array.isArray(record.allDisplays)
      ? record.allDisplays.map(readDisplayInfo).filter((d): d is OverlayDisplay => d !== null)
      : [];
    const display = readDisplayInfo(record.display);
    const displayIndex =
      typeof record.displayIndex === "number" && Number.isInteger(record.displayIndex)
        ? record.displayIndex
        : 0;
    const targetLabel =
      typeof record.targetLabel === "string" && record.targetLabel.length > 0
        ? record.targetLabel
        : null;
    const sessionId = typeof record.sessionId === "string" ? record.sessionId : null;
    const isCursorDisplay =
      typeof record.isCursorDisplay === "boolean" ? record.isCursorDisplay : true;
    return {
      targetLabel,
      sessionId,
      displayIndex,
      display,
      allDisplays: parsedDisplays,
      path: record.path,
      scale,
      isCursorDisplay,
    };
  }

  let viewportEl = $state<HTMLElement | null>(null);
  let imageSrc = $state<string | null>(null);
  let showHint = $state(false);
  let captureScale = $state(1);
  let sessionId = $state<string | null>(null);
  let displayIndex = $state(0);
  let allDisplays = $state<OverlayDisplay[]>([]);
  let isCursorDisplay = $state(true);
  let anchorDisplayIndex = $state(0);
  let interaction = $state<Interaction>("idle");
  let resizeAnchor = $state<Point | null>(null);
  let selectionConfirmed = $state(false);
  /** Selection endpoints in Virtual Desktop coordinates. */
  let start = $state<Point>({ x: 0, y: 0 });
  let current = $state<Point>({ x: 0, y: 0 });
  /** Last pointer position in this overlay window's local CSS coordinates. */
  let lastPointer = $state<Point>({ x: 0, y: 0 });
  let shiftDown = $state(false);
  let spaceDown = $state(false);
  const quickIcons = { arrow: ArrowUpRight, rect: Square, text: Type, highlight: Highlighter };
  const modKey = typeof navigator !== "undefined" && isWindowsUserAgent(navigator.userAgent) ? "Ctrl+" : "⌘";
  let expanded = $state(false);
  let tool = $state<QuickTool | null>(null);
  let marks = $state<QuickMark[]>([]);
  let redoMarks = $state<QuickMark[]>([]);
  let draft = $state<QuickMark | null>(null);
  let drawingMark = false;
  let textAt = $state<Point | null>(null);
  let textValue = $state("");
  let markCanvas = $state<HTMLCanvasElement | null>(null);
  let canvasWidth = $state(1920);
  let canvasHeight = $state(1080);
  let marksApplied = false;
  let pickingWindow = $state(false);
  let help = $state(false);

  $effect(() => {
    const canvas = markCanvas;
    const display = currentDisplay;
    void canvasWidth; void canvasHeight;
    const all = draft ? [...marks, draft] : marks;
    if (!canvas) return;
    const ctx = canvas.getContext("2d");
    if (!ctx) return;
    ctx.clearRect(0, 0, canvas.width, canvas.height);
    drawQuickMarks(ctx, all, display.virtualRect, canvas.width, canvas.height);
  });

  function focusText(node: HTMLInputElement) { node.focus(); }
  function resetMarks() {
    expanded = false; tool = null; marks = []; redoMarks = []; draft = null; drawingMark = false;
    textAt = null; textValue = ""; marksApplied = false; help = false; pickingWindow = false;
  }
  function syncMarks() {
    if (allDisplays.length > 1) void emit("overlay-quick-marks", {
      sessionId, sourceDisplayIndex: displayIndex, marks: $state.snapshot(marks), draft: draft ? $state.snapshot(draft) : null, tool
    }).catch(() => {});
  }
  function addMark(mark: QuickMark) {
    marks = [...marks, mark]; redoMarks = []; marksApplied = false; syncMarks();
  }
  function undoMark() {
    if (!marks.length || committed) return;
    redoMarks = [...redoMarks, marks[marks.length - 1]];
    marks = marks.slice(0, -1); syncMarks();
  }
  function redoMark() {
    if (!redoMarks.length || committed) return;
    marks = [...marks, redoMarks[redoMarks.length - 1]];
    redoMarks = redoMarks.slice(0, -1); syncMarks();
  }
  function chooseTool(next: QuickTool) {
    if (committed) return;
    expanded = true;
    tool = tool === next ? null : next;
    textAt = null; draft = null; syncMarks();
  }
  function setQuickTools(open: boolean) {
    expanded = open;
    if (!expanded) {
      tool = null;
      drawingMark = false;
      draft = null;
      help = false;
      syncMarks();
    }
  }

  function finishText() {
    if (textAt && textValue.trim()) addMark({ tool: "text", start: textAt, end: textAt, text: textValue.trim() });
    textAt = null; textValue = "";
  }
  let syncRafId: number | null = null;

  const currentDisplay = $derived.by<OverlayDisplay>(() => {
    if (allDisplays[displayIndex]) return allDisplays[displayIndex];
    const vp = viewport();
    const scale = Number.isFinite(captureScale) && captureScale > 0 ? captureScale : 1;
    return {
      id: "0",
      index: 0,
      virtualRect: { left: 0, top: 0, width: vp.width, height: vp.height },
      scale,
      cssPerVirtual: 1,
      pixelsPerVirtual: scale,
      isPrimary: true,
    };
  });

  const displayList = $derived(allDisplays.length > 0 ? allDisplays : [currentDisplay]);

  const aspectLock = $derived(
    shiftDown && (interaction === "drawing" || interaction === "resizing"),
  );

  const activeVirtualRect = $derived.by(() => {
    if (interaction === "idle" && !selectionConfirmed) return null;
    return selectionRect(start, current, aspectLock);
  });

  const localSlice = $derived.by(() => {
    if (!activeVirtualRect) return null;
    const inter = intersectRect(activeVirtualRect, currentDisplay.virtualRect);
    return inter ? virtualToLocalRect(inter, currentDisplay) : null;
  });

  const localFrameRect = $derived.by(() => {
    if (!activeVirtualRect || !localSlice) return null;
    return virtualToLocalRect(activeVirtualRect, currentDisplay);
  });

  const sizeLabel = $derived.by(() => {
    if (!activeVirtualRect) return "";
    const px = computeOutputPixelSize(activeVirtualRect, displayList, captureScale);
    return `${px.width} × ${px.height} px`;
  });

  const showSizeBadge = $derived.by(() => {
    if (!activeVirtualRect || !localSlice) return false;
    if (displayList.length <= 1) return true;
    return resolveBadgeDisplayIndex(activeVirtualRect, displayList, anchorDisplayIndex) === displayIndex;
  });

  let t = $derived($i18n);
  let labels = $derived(overlayLabels($lang));
  function toolLabel(tool: QuickTool) { return t.tools[tool === "rect" ? "rectangle" : tool]; }
  const expandTip = $derived(expanded ? t.actions.collapseToolbar : t.actions.expandToolbar);
  let toast = $state<{ message: string; kind: "ok" | "err" } | null>(null);
  let captureReadyAt = 0;
  let loggedFirstPointer = false;
  let captureVersion = 0;
  let sourcePath: string | null = null;
  let pending = $state(false);
  let committed = $state<CaptureSession | null>(null);

  function logOverlayTiming(stage: string, extra = "") {
    if (!import.meta.env.DEV) return;
    console.log(`[eisen:timing] ${stage}${extra}`);
  }

  function showToast(message: string, kind: "ok" | "err") {
    toast = { message, kind };
  }

  const tooltipPos = $derived.by(() => {
    if (!localSlice) return { x: 0, y: 0 };
    return {
      x: Math.max(10, localSlice.left),
      y: Math.max(10, localSlice.top - 28),
    };
  });

  let toolbarEl = $state<HTMLElement | null>(null);
  let toolbarWidth = $state(360);
  let toolbarHeight = $state(42);

  $effect(() => {
    const el = toolbarEl;
    if (!el || typeof ResizeObserver === "undefined") return;
    const observer = new ResizeObserver(() => {
      toolbarWidth = el.offsetWidth;
      toolbarHeight = el.offsetHeight;
    });
    observer.observe(el);
    return () => observer.disconnect();
  });

  const showToolbar = $derived.by(() => {
    if (!activeVirtualRect || !(selectionConfirmed || activeVirtualRect.width > 20)) return false;
    if (displayList.length <= 1) return true;
    return displayIndex === anchorDisplayIndex;
  });

  const toolbarPos = $derived.by(() => {
    if (!activeVirtualRect) return { x: 0, y: 0, inside: false };
    return computeAnchorToolbarPosition(activeVirtualRect, currentDisplay, toolbarWidth, toolbarHeight);
  });

  function cancelPendingSyncRaf() {
    if (syncRafId !== null && typeof cancelAnimationFrame === "function") {
      cancelAnimationFrame(syncRafId);
      syncRafId = null;
    }
  }

  function emitSyncNow() {
    cancelPendingSyncRaf();
    if (allDisplays.length <= 1) return;
    const payload: SelectionSyncPayload = {
      sessionId,
      sourceDisplayIndex: displayIndex,
      start: { ...start },
      current: { ...current },
      interaction,
      selectionConfirmed,
      anchorDisplayIndex,
      shiftDown,
      spaceDown,
    };
    Promise.resolve(emit("overlay-selection-sync", payload)).catch(() => {});
  }

  function scheduleSync() {
    if (allDisplays.length <= 1) return;
    if (typeof requestAnimationFrame !== "function") {
      emitSyncNow();
      return;
    }
    if (syncRafId !== null) return;
    syncRafId = requestAnimationFrame(() => {
      syncRafId = null;
      emitSyncNow();
    });
  }

  function clearOverlayState() {
    cancelPendingSyncRaf();
    resetMarks();
    imageSrc = null;
    committed = null;
    sourcePath = null;
    sessionId = null;
    selectionConfirmed = false;
    interaction = "idle";
    resizeAnchor = null;
    start = { x: 0, y: 0 };
    current = { x: 0, y: 0 };
  }

  function emitOverlayReset(targetSessionId: string | null) {
    if (allDisplays.length <= 1) return;
    Promise.resolve(emit("overlay-reset", targetSessionId)).catch(() => {});
  }

  async function hideOverlay() {
    const prevSessionId = sessionId;
    clearOverlayState();
    emitOverlayReset(prevSessionId);
    try {
      const w = getCurrentWindow();
      await w.hide();
    } catch (err) {
      console.error("hide failed:", err);
    }
  }

  function basename(path: string): string {
    return path.split(/[\\/]/).pop() ?? path;
  }

  async function revealOverlay() {
    try {
      await getCurrentWindow().show();
    } catch (err) {
      console.error("show failed:", err);
    }
  }

  async function commit(rect: Rect, target: "editor" | "copy" | "save" | "ocr" | "pin" | "scroll") {
    if (pending || (target === "scroll" && (marks.length || draft || textAt))) return;
    const version = captureVersion;
    pending = true;
    try {
      const anchorDisplayId =
        allDisplays[anchorDisplayIndex]?.id ??
        (allDisplays.length > 0 ? currentDisplay.id : undefined);
      const session = committed ?? await invoke<CaptureSession>("cmd_commit_region", {
        rect,
        openEditor: false,
        holdEditor: target === "editor" || target === "scroll",
        ...(sourcePath ? { sourcePath } : {}),
        ...(sessionId ? { sessionId } : {}),
        ...(sessionId && anchorDisplayId ? { anchorDisplayId } : {}),
      });
      if (version !== captureVersion) return;
      committed = session;
      if (marks.length && !marksApplied) {
        const bytes = await rasterizeQuickMarks(convertFileSrc(session.path), $state.snapshot(marks), rect);
        await invoke("cmd_apply_annotations", { capturePath: session.path, bytes: Array.from(bytes) });
        marksApplied = true;
      }
      const source = { capturePath: session.path };
      if (target === "pin") {
        await invoke("cmd_pin_image", { capturePath: session.path });
        await hideOverlay();
      } else if (target === "scroll") {
        await invoke("cmd_start_scroll", source);
        const old = sessionId; clearOverlayState(); emitOverlayReset(old);
      } else if (target === "copy") {
        await invoke("cmd_copy", source);
        if (version !== captureVersion) return;
        await hideOverlay();
        if (version === captureVersion) void showFeedback(t.toasts.copied);
      } else if (target === "save") {
        const r = await invoke<SaveResult>("cmd_save", source);
        if (version !== captureVersion) return;
        await hideOverlay();
        if (version === captureVersion) {
          void showFeedback(`${t.toasts.saved}: ${basename(r.path)}`, "ok", r.path);
        }
      } else if (target === "ocr") {
        const text = await invoke<string>("cmd_extract_text", { ...source, copyToClipboard: true });
        if (version !== captureVersion) return;
        if (text.trim()) {
          await hideOverlay();
          if (version === captureVersion) void showFeedback(t.ocr.copied);
        } else {
          showToast(t.ocr.noText, "err");
          await revealOverlay();
        }
      } else {
        await invoke("cmd_open_in_editor", { path: session.path, committed: true });
        if (version !== captureVersion) return;
        const prevSessionId = sessionId;
        clearOverlayState();
        emitOverlayReset(prevSessionId);
      }
    } catch (err) {
      if (version === captureVersion) {
        showToast(`${t.overlay.actionFailed}: ${err}`, "err");
        await revealOverlay();
      }
    } finally {
      if (version === captureVersion) pending = false;
    }
  }

  async function cancelCapture() {
    if (pending) return;
    const version = captureVersion;
    pending = true;
    try {
      const path = committed?.path ?? sourcePath;
      if (path) await invoke("cmd_cancel_capture", { sourcePath: path });
      else await invoke("cmd_cancel_capture");
      if (version === captureVersion) await hideOverlay();
    } catch (err) {
      console.error("cmd_cancel_capture failed:", err);
    } finally {
      if (version === captureVersion) pending = false;
    }
  }

  function panBy(dxVirtual: number, dyVirtual: number) {
    const r = selectionRect(start, current, false);
    const next = clampVirtualShift(r, dxVirtual, dyVirtual, displayList);
    start = { x: next.left, y: next.top };
    current = { x: next.left + next.width, y: next.top + next.height };
  }

  function beginResize(e: PointerEvent, corner: Corner) {
    if (e.button !== 0 || !activeVirtualRect || pending || committed) return;
    e.stopPropagation();
    e.preventDefault();
    resizeAnchor = oppositeCorner(activeVirtualRect, corner);
    start = resizeAnchor;
    current = localToVirtual({ x: e.clientX, y: e.clientY }, currentDisplay);
    interaction = "resizing";
    selectionConfirmed = true;
    lastPointer = { x: e.clientX, y: e.clientY };
    viewportEl?.setPointerCapture?.(e.pointerId);
    emitSyncNow();
  }

  function beginMove(e: PointerEvent) {
    if (tool || e.button !== 0 || !selectionConfirmed || pending || committed) return;
    e.stopPropagation();
    e.preventDefault();
    interaction = "moving";
    lastPointer = { x: e.clientX, y: e.clientY };
    viewportEl?.setPointerCapture?.(e.pointerId);
    emitSyncNow();
  }

  function onPointerDown(e: PointerEvent) {
    if (pending) return;
    if (!loggedFirstPointer && captureReadyAt > 0) {
      loggedFirstPointer = true;
      logOverlayTiming(
        "first pointerdown",
        ` ${Math.round(performance.now() - captureReadyAt)}ms after capture-ready`,
      );
    }
    if (e.button !== 0) {
      void cancelCapture();
      return;
    }
    if ((e.target as HTMLElement).closest(".floating-toolbar, .quick-text, .quick-help, .quick-extra, .quick-picker, button, input")) return;
    if (tool && selectionConfirmed && activeVirtualRect && !committed) {
      const pt = localToVirtual({ x: e.clientX, y: e.clientY }, currentDisplay);
      const r = activeVirtualRect;
      if (pt.x < r.left || pt.y < r.top || pt.x > r.left + r.width || pt.y > r.top + r.height) return;
      if (tool === "text") { textAt = pt; textValue = ""; return; }
      drawingMark = true;
      draft = { tool, start: pt, end: pt };
      (e.currentTarget as HTMLElement).setPointerCapture?.(e.pointerId);
      syncMarks(); return;
    }
    if (committed) return;

    const virtualPt = localToVirtual({ x: e.clientX, y: e.clientY }, currentDisplay);
    interaction = "drawing";
    selectionConfirmed = false;
    anchorDisplayIndex = displayIndex;
    start = virtualPt;
    current = virtualPt;
    lastPointer = { x: e.clientX, y: e.clientY };
    shiftDown = e.shiftKey;
    (e.currentTarget as HTMLElement).setPointerCapture?.(e.pointerId);
    emitSyncNow();
  }

  function onPointerMove(e: PointerEvent) {
    if (drawingMark && draft && activeVirtualRect) {
      const p = localToVirtual({ x: e.clientX, y: e.clientY }, currentDisplay);
      const r = activeVirtualRect;
      draft = { ...draft, end: { x: Math.max(r.left, Math.min(r.left + r.width, p.x)), y: Math.max(r.top, Math.min(r.top + r.height, p.y)) } };
      syncMarks(); return;
    }
    if (interaction === "idle") return;
    shiftDown = e.shiftKey;
    const k = currentDisplay.cssPerVirtual > 0 ? currentDisplay.cssPerVirtual : 1;
    const dxVirtual = (e.clientX - lastPointer.x) / k;
    const dyVirtual = (e.clientY - lastPointer.y) / k;
    if (interaction === "moving" || spaceDown) {
      panBy(dxVirtual, dyVirtual);
    } else {
      current = localToVirtual({ x: e.clientX, y: e.clientY }, currentDisplay);
    }
    lastPointer = { x: e.clientX, y: e.clientY };
    scheduleSync();
  }

  function onPointerUp(e: PointerEvent) {
    if (drawingMark && draft) { const mark = draft; drawingMark = false; draft = null; addMark(mark); return; }
    if (interaction === "idle") return;
    const wasDrawing = interaction === "drawing";
    const wasResizing = interaction === "resizing";
    const wasMoving = interaction === "moving";
    const endPtLocal =
      Number.isFinite(e.clientX) && Number.isFinite(e.clientY) && (e.clientX !== 0 || e.clientY !== 0)
        ? { x: e.clientX, y: e.clientY }
        : lastPointer;
    const endVirtual = localToVirtual(endPtLocal, currentDisplay);

    if (wasDrawing || wasResizing) {
      const rect = selectionRect(start, current, aspectLock);
      start = { x: rect.left, y: rect.top };
      current = { x: rect.left + rect.width, y: rect.top + rect.height };
    }
    interaction = "idle";
    spaceDown = false;
    const rect = selectionRect(start, current, false);
    if (wasDrawing) {
      if (rect.width >= MIN_SELECTION_PX && rect.height >= MIN_SELECTION_PX) {
        selectionConfirmed = true;
        anchorDisplayIndex = resolveAnchorDisplayIndex(endVirtual, rect, displayList, displayIndex);
      } else {
        selectionConfirmed = false;
        start = { x: 0, y: 0 };
        current = { x: 0, y: 0 };
      }
    } else if (wasResizing || wasMoving) {
      anchorDisplayIndex = resolveAnchorDisplayIndex(endVirtual, rect, displayList, displayIndex);
    }
    emitSyncNow();
  }

  function inTextField(target: EventTarget | null) {
    return target instanceof HTMLElement && !!target.closest("input, textarea, [contenteditable=true]");
  }

  // WKWebView can route Edit → Copy through a clipboard event instead of keydown.
  function outputSelection(e: Event, action: "copy" | "save") {
    const rect = activeVirtualRect;
    if (!rect || pickingWindow || inTextField(e.target) ||
        (!selectionConfirmed && (rect.width < MIN_SELECTION_PX || rect.height < MIN_SELECTION_PX))) return;
    e.preventDefault();
    if (!pending && !drawingMark && !(e instanceof KeyboardEvent && e.repeat)) void commit(rect, action);
  }

  function onKeyDown(e: KeyboardEvent) {
    if (e.isComposing) return;
    if (inTextField(e.target)) {
      if (!(e.target as HTMLElement).closest(".quick-text")) return;
      if (e.key === "Enter") { e.preventDefault(); finishText(); }
      else if (e.key === "Escape") { e.preventDefault(); textAt = null; }
      return;
    }
    const key = e.key.toLowerCase();
    const mod = e.metaKey || e.ctrlKey;
    if (mod && !e.altKey && !e.shiftKey && (key === "c" || key === "s")) {
      outputSelection(e, key === "c" ? "copy" : "save");
      return;
    }
    if (pending) return;
    if (pickingWindow) { if (e.key === "Escape" || e.key.toLowerCase() === "w") { e.preventDefault(); pickingWindow = false; } return; }
    if (e.key === "Escape" && help) { help = false; return; }
    if (e.key === "Escape" && (expanded || tool)) { e.preventDefault(); setQuickTools(false); return; }
    if (e.key === "?") { e.preventDefault(); help = !help; return; }
    if (!mod && !e.altKey && key === "w" && !selectionConfirmed && interaction === "idle") { e.preventDefault(); pickingWindow = true; return; }
    if (selectionConfirmed && (e.metaKey || e.ctrlKey) && e.key.toLowerCase() === "z") {
      e.preventDefault(); if (e.shiftKey) redoMark(); else undoMark(); return;
    }
    if (selectionConfirmed && (e.metaKey || e.ctrlKey) && e.key.toLowerCase() === "y") { e.preventDefault(); redoMark(); return; }
    if (e.metaKey || e.ctrlKey || e.altKey) return;
    if (e.key === "Escape") {
      e.preventDefault();
      void cancelCapture();
      return;
    }
    if (e.key === " " && interaction === "drawing") {
      e.preventDefault();
      spaceDown = true;
      emitSyncNow();
      return;
    }
    if (selectionConfirmed && !committed && e.key.startsWith("Arrow")) {
      const k = currentDisplay.cssPerVirtual > 0 ? currentDisplay.cssPerVirtual : 1;
      const step = (e.shiftKey ? 10 : 1) / k;
      const d =
        e.key === "ArrowLeft" ? { x: -step, y: 0 } :
        e.key === "ArrowRight" ? { x: step, y: 0 } :
        e.key === "ArrowUp" ? { x: 0, y: -step } :
        e.key === "ArrowDown" ? { x: 0, y: step } : null;
      if (d) {
        e.preventDefault();
        panBy(d.x, d.y);
        const rect = selectionRect(start, current, false);
        anchorDisplayIndex = resolveAnchorDisplayIndex(null, rect, displayList, anchorDisplayIndex);
        emitSyncNow();
        return;
      }
    }
    if (e.key === "Shift") {
      shiftDown = true;
    }
    if (activeVirtualRect && (selectionConfirmed || activeVirtualRect.width >= 10)) {
      const quick = quickTools.find(item => item.key === key);
      if (quick && selectionConfirmed) {
        e.preventDefault(); chooseTool(quick.tool); return;
      }
      if (key === "p") { e.preventDefault(); void commit(activeVirtualRect, "pin"); }
      else if (key === "enter" || key === "c" || key === "s") {
        outputSelection(e, key === "s" ? "save" : "copy");
      } else if (key === "e") {
        e.preventDefault();
        void commit(activeVirtualRect, "editor");
      } else if (key === "o") {
        e.preventDefault();
        void commit(activeVirtualRect, "ocr");
      }
    }
  }

  function onKeyUp(e: KeyboardEvent) {
    if (e.key === "Shift") shiftDown = false;
    if (e.key === " ") spaceDown = false;
  }

  onMount(() => {
    canvasWidth = window.innerWidth; canvasHeight = window.innerHeight;
    let disposed = false;
    let unsubs: UnlistenFn[] = [];
    let currentWindowLabel = "";
    try {
      currentWindowLabel = getCurrentWindow().label ?? "";
    } catch {
      currentWindowLabel = "";
    }
    const windowTarget = currentWindowLabel
      ? { target: { kind: "WebviewWindow" as const, label: currentWindowLabel } }
      : undefined;

    void initLang();

    void Promise.all([
      listen("capture-ready", (event) => {
        const ready = readCaptureReady(event.payload);
        if (!ready) return;
        if (ready.targetLabel && currentWindowLabel && ready.targetLabel !== currentWindowLabel) {
          return;
        }
        cancelPendingSyncRaf();
        resetMarks();
        captureVersion += 1;
        sourcePath = ready.path;
        sessionId = ready.sessionId;
        displayIndex = ready.displayIndex;
        allDisplays = ready.allDisplays.length > 0
          ? ready.allDisplays
          : [
              {
                id: String(ready.displayIndex),
                index: ready.displayIndex,
                virtualRect: { left: 0, top: 0, width: viewport().width, height: viewport().height },
                scale: ready.scale,
                cssPerVirtual: 1,
                pixelsPerVirtual: ready.scale,
                isPrimary: ready.displayIndex === 0,
              },
            ];
        isCursorDisplay = ready.isCursorDisplay;
        anchorDisplayIndex = ready.displayIndex;
        pending = false;
        committed = null;
        captureReadyAt = performance.now();
        loggedFirstPointer = false;
        logOverlayTiming("capture-ready listener");
        captureScale = ready.scale;
        imageSrc = convertFileSrc(ready.path);
        showHint = ready.isCursorDisplay ? takeHintShowing() : false;
        interaction = "idle";
        resizeAnchor = null;
        selectionConfirmed = false;
        start = { x: 0, y: 0 };
        current = { x: 0, y: 0 };
        toast = null;
      }, windowTarget),

      listen<unknown>("fullscreen-ready", ({ payload }) => {
        const rec = payload && typeof payload === "object" ? (payload as Record<string, unknown>) : null;
        if (rec && typeof rec.sessionId === "string" && sessionId && rec.sessionId !== sessionId) {
          return;
        }
        const rect =
          rec && rec.rect && typeof rec.rect === "object"
            ? (rec.rect as Rect)
            : currentDisplay.virtualRect;
        start = { x: rect.left, y: rect.top };
        current = { x: rect.left + rect.width, y: rect.top + rect.height };
        interaction = "idle";
        selectionConfirmed = true;
        if (rec && typeof rec.anchorDisplayIndex === "number") {
          anchorDisplayIndex = rec.anchorDisplayIndex;
        } else {
          anchorDisplayIndex = displayIndex;
        }
      }, windowTarget),

      listen<unknown>("region-ready", ({ payload }) => {
        if (!payload || typeof payload !== "object") return;
        const rec = payload as Record<string, unknown>;
        if (typeof rec.sessionId === "string" && sessionId && rec.sessionId !== sessionId) {
          return;
        }
        const rect =
          rec.rect && typeof rec.rect === "object"
            ? (rec.rect as Rect)
            : (payload as Rect);
        if (
          typeof rect.left !== "number" ||
          typeof rect.top !== "number" ||
          typeof rect.width !== "number" ||
          typeof rect.height !== "number"
        ) {
          return;
        }
        start = { x: rect.left, y: rect.top };
        current = { x: rect.left + rect.width, y: rect.top + rect.height };
        interaction = "idle";
        selectionConfirmed = true;
        if (typeof rec.anchorDisplayIndex === "number") {
          anchorDisplayIndex = rec.anchorDisplayIndex;
        } else {
          anchorDisplayIndex = resolveAnchorDisplayIndex(null, rect, displayList, displayIndex);
        }
      }, windowTarget),

      listen<{ sessionId: string | null; sourceDisplayIndex: number; marks: QuickMark[]; draft: QuickMark | null; tool: QuickTool | null }>("overlay-quick-marks", ({ payload }) => {
        if (payload.sessionId !== sessionId || payload.sourceDisplayIndex === displayIndex) return;
        marks = payload.marks; draft = payload.draft; tool = payload.tool;
        if (tool) expanded = true;
      }),
      listen<SelectionSyncPayload>("overlay-selection-sync", ({ payload }) => {
        if (!payload || typeof payload !== "object") return;
        if (payload.sessionId !== sessionId || payload.sourceDisplayIndex === displayIndex) return;
        start = payload.start;
        current = payload.current;
        interaction = payload.interaction;
        selectionConfirmed = payload.selectionConfirmed;
        anchorDisplayIndex = payload.anchorDisplayIndex;
        shiftDown = payload.shiftDown;
        spaceDown = payload.spaceDown;
      }),

      listen<string | null>("overlay-reset", ({ payload }) => {
        if (payload == null || payload === sessionId) {
          clearOverlayState();
        }
      }),

      listen<string | null>("capture-cancel", ({ payload }) => {
        if (payload == null || payload === sourcePath || payload === committed?.path) {
          void cancelCapture();
        }
      }, windowTarget),
    ]).then((resolved) => {
      if (disposed) {
        resolved.forEach((un) => un());
        return;
      }
      unsubs = resolved;
      Promise.resolve(invoke("cmd_overlay_mounted")).catch(() => {});
    });

    return () => {
      disposed = true;
      cancelPendingSyncRaf();
      unsubs.forEach((un) => un());
    };
  });
</script>

<svelte:window oncopy={(e) => outputSelection(e, "copy")} onkeydowncapture={onKeyDown} onkeyup={onKeyUp}
  onresize={() => { canvasWidth = window.innerWidth; canvasHeight = window.innerHeight; }} />

<!-- svelte-ignore a11y_no_static_element_interactions -->
<div
  bind:this={viewportEl}
  class="overlay-viewport"
  onpointerdown={onPointerDown}
  onpointermove={onPointerMove}
  onpointerup={onPointerUp}
  onpointercancel={() => { if (drawingMark) { drawingMark = false; draft = null; syncMarks(); } }}
  oncontextmenu={(e) => {
    e.preventDefault();
    void cancelCapture();
  }}
>
  <!-- Single Full Screen Captured Image for this monitor -->
  {#if imageSrc}
    <img
      class="full-screen-img"
      src={imageSrc}
      alt=""
      draggable="false"
      onload={() => {
        if (captureReadyAt > 0) {
          logOverlayTiming(
            "backdrop img onload",
            ` ${Math.round(performance.now() - captureReadyAt)}ms after capture-ready`,
          );
        }
      }}
    />
  {/if}

  <!-- The dim alone says the screen is frozen and ready for a drag. -->
  {#if imageSrc && !activeVirtualRect}
    <div class="ready-dim"></div>
  {/if}

  <!-- Usage hint for the first captures only, shown on the cursor display -->
  {#if imageSrc && showHint && isCursorDisplay && !activeVirtualRect}
    <div class="capture-hint">
      <span>{t.overlay.hint}</span>
    </div>
  {/if}

  <!-- Dimming mask overlay around selection cutout -->
  {#if activeVirtualRect && localSlice && localFrameRect}
    <!-- Top Dimmer -->
    <div class="dimmer-box" style="top:0;left:0;width:100vw;height:{localSlice.top}px"></div>
    <!-- Bottom Dimmer -->
    <div class="dimmer-box" style="top:{localSlice.top + localSlice.height}px;left:0;width:100vw;bottom:0"></div>
    <!-- Left Dimmer -->
    <div class="dimmer-box" style="top:{localSlice.top}px;left:0;width:{localSlice.left}px;height:{localSlice.height}px"></div>
    <!-- Right Dimmer -->
    <div class="dimmer-box" style="top:{localSlice.top}px;left:{localSlice.left + localSlice.width}px;right:0;height:{localSlice.height}px"></div>

    <!-- Clear Crop Selection Frame & Handles (clipped cleanly at viewport edge) -->
    <!-- svelte-ignore a11y_no_static_element_interactions -->
    <div
      class="crop-frame"
      style="left:{localFrameRect.left}px;top:{localFrameRect.top}px;width:{localFrameRect.width}px;height:{localFrameRect.height}px"
      onpointerdown={beginMove}
      ondblclick={() => commit(activeVirtualRect, "copy")}
    >
      {#if !tool}
      <div class="handle nw" onpointerdown={(e) => beginResize(e, "nw")}></div>
      <div class="handle ne" onpointerdown={(e) => beginResize(e, "ne")}></div>
      <div class="handle sw" onpointerdown={(e) => beginResize(e, "sw")}></div>
      <div class="handle se" onpointerdown={(e) => beginResize(e, "se")}></div>
      {/if}
    </div>
  {:else if activeVirtualRect}
    <!-- Selection lies entirely on other display(s): keep this display dimmed -->
    <div class="dimmer-box" style="inset:0"></div>
  {/if}

  {#if activeVirtualRect && localSlice && (marks.length || draft)}
    <canvas bind:this={markCanvas} width={canvasWidth} height={canvasHeight} class="quick-canvas"
      style="clip-path:inset({localSlice.top}px {Math.max(0, canvasWidth - localSlice.left - localSlice.width)}px {Math.max(0, canvasHeight - localSlice.top - localSlice.height)}px {localSlice.left}px)"></canvas>
  {/if}
  {#if textAt}
    {@const local = virtualToLocalRect({ left: textAt.x, top: textAt.y, width: 1, height: 1 }, currentDisplay)}
    <input class="quick-text" style="left:{local.left}px;top:{local.top}px" placeholder={labels.text} bind:value={textValue}
      use:focusText onblur={finishText} />
  {/if}

  <!-- Dimension Tooltip Badge (rendered on one display only) -->
  {#if activeVirtualRect && showSizeBadge}
    <div
      class="size-badge"
      style="left:{tooltipPos.x}px;top:{tooltipPos.y}px"
    >
      {sizeLabel}
    </div>
  {/if}

  <!-- Attached Floating Action Toolbar (rendered on anchor display only) -->
  {#if activeVirtualRect && showToolbar}
    <!-- svelte-ignore a11y_no_static_element_interactions -->
    <div
      bind:this={toolbarEl}
      class="floating-toolbar animate-slide"
      class:toolbar-inside={toolbarPos.inside}
      style="left:{toolbarPos.x}px;top:{toolbarPos.y}px"
      onpointerdown={(e) => e.stopPropagation()}
    >
      {#if expanded}
        <div class="toolbar-row tools">
          {#each quickTools as item}
            {@const tip = toolLabel(item.tool) + " (" + item.key.toUpperCase() + ")"}
            <button type="button" class="action-btn" class:chosen={tool === item.tool}
              aria-pressed={tool === item.tool} data-tip={tip} aria-label={tip}
              disabled={pending || !!committed} onclick={() => chooseTool(item.tool)}>
              {#if item.tool === "redact"}
                <svg width="17" height="17" viewBox="0 0 16 16" aria-hidden="true">
                  <rect x="1.5" y="4" width="13" height="8" rx="1" fill="currentColor" />
                </svg>
              {:else}
                {@const Icon = quickIcons[item.tool]}
                <Icon size={17} />
              {/if}
            </button>
          {/each}
          <div class="divider"></div>
          <button type="button" class="action-btn" data-tip={t.actions.undo + " (" + modKey + "Z)"} aria-label={t.actions.undo}
            disabled={!marks.length || !!committed} onclick={undoMark}><Undo2 size={17} /></button>
          <button type="button" class="action-btn" data-tip={t.actions.redo} aria-label={t.actions.redo}
            disabled={!redoMarks.length || !!committed} onclick={redoMark}><Redo2 size={17} /></button>
          <div class="divider"></div>
          <button type="button" class="action-btn" data-tip={labels.help + " (?)"} aria-label={labels.help + " (?)"}
            aria-expanded={help} onclick={() => help = !help}><CircleHelp size={17} /></button>
        </div>
      {/if}
      <div class="toolbar-row">
        <button type="button" class="action-btn danger" data-tip={t.actions.cancel + " (Esc)"}
          aria-label={t.actions.cancel + " (Esc)"} disabled={pending} onclick={cancelCapture}><X size={17} /></button>
        <div class="divider"></div>
        <button type="button" class="action-btn" class:chosen={expanded} aria-expanded={expanded}
          data-tip={expandTip} aria-label={expandTip} disabled={pending || !!committed} onclick={() => setQuickTools(!expanded)}>
          <PencilRuler size={17} />
        </button>
        <button type="button" class="action-btn" data-tip={labels.pin + " (P)"} aria-label={labels.pin + " (P)"}
          disabled={pending} onclick={() => commit(activeVirtualRect, "pin")}><Pin size={17} /></button>
        <button type="button" class="action-btn" data-tip={labels.scroll} aria-label={labels.scroll}
          disabled={pending || !!marks.length} onclick={() => commit(activeVirtualRect, "scroll")}><ArrowDownUp size={17} /></button>
        <button type="button" class="action-btn" data-tip={t.actions.extractText + " (O)"} aria-label={t.actions.extractText + " (O)"}
          disabled={pending} onclick={() => commit(activeVirtualRect, "ocr")}><ScanText size={17} /></button>
        <div class="divider"></div>
        <button type="button" class="action-btn" data-tip={t.actions.saveFile + " (" + modKey + "S)"} aria-label={t.actions.saveFile + " (S)"}
          disabled={pending} onclick={() => commit(activeVirtualRect, "save")}><Download size={17} /></button>
        <button type="button" class="action-btn" data-tip={t.overlay.openEditor + " (E)"} aria-label={t.overlay.openEditor}
          disabled={pending} onclick={() => commit(activeVirtualRect, "editor")}>
          <Edit3 size={16} /><span>{t.actions.edit}</span>
        </button>
        <button type="button" class="action-btn primary" data-tip={t.overlay.copyToClipboard + " (" + modKey + "C / Enter)"}
          aria-label={t.overlay.copyToClipboard + " (Enter / DblClick)"} aria-keyshortcuts="Meta+C Control+C Enter C"
          disabled={pending} onclick={() => commit(activeVirtualRect, "copy")}>
          <Copy size={16} /><span>{t.actions.copy}</span>
        </button>
      </div>
    </div>
  {/if}

  {#if pickingWindow}
    <div class="quick-picker"><WindowPicker display={currentDisplay} onclose={() => pickingWindow = false}
      ondone={() => { pickingWindow = false; const old = sessionId; clearOverlayState(); emitOverlayReset(old); }} /></div>
  {:else if imageSrc && isCursorDisplay && !activeVirtualRect}
    <div class="quick-launch">
    <button class="quick-extra" onclick={() => pickingWindow = true}>{labels.window} (W)</button>
    <button class="quick-extra" aria-label={labels.help} onclick={() => help = !help}><CircleHelp size={16} /></button>
    </div>
  {/if}
  {#if help}
    <div class="quick-help">
      <strong>{labels.shortcuts}</strong>
      <p>{labels.drawing}</p>
      <p>{labels.actions}</p>
      <p>{labels.undo}</p>
      <button onclick={() => help = false}>{t.actions.close}</button>
    </div>
  {/if}
  {#if toast}
    <Toast message={toast.message} kind={toast.kind} onexpire={() => (toast = null)} />
  {/if}
</div>

<style>
  :global(html),
  :global(body) {
    margin: 0;
    padding: 0;
    width: 100vw;
    height: 100vh;
    overflow: hidden;
    background: transparent;
    user-select: none;
    -webkit-user-select: none;
  }

  .overlay-viewport {
    position: relative;
    width: 100vw;
    height: 100vh;
    cursor: crosshair;
    overflow: hidden;
  }

  .quick-canvas { position:absolute; inset:0; width:100%; height:100%; pointer-events:none; z-index:8; }
  .quick-text { position:absolute; z-index:30; color:white; background:#181a24; border:1px solid #6366f1; padding:5px; }

  .quick-extra, .quick-help { z-index:30; color:white; background:#181a24; border:1px solid #555; border-radius:8px; padding:8px 12px; }
  .quick-launch { position:absolute; bottom:24px; left:24px; display:flex; gap:6px; z-index:30; }
  .quick-extra { display:inline-flex; align-items:center; height:34px; }
  .quick-help button { background:#34384a; color:white; padding:6px 12px; border-radius:6px; }
  .quick-help p { margin:8px 0; }
  .quick-help { position:absolute; top:20px; right:20px; font-size:13px; cursor:default; }
  .ready-dim {
    position: absolute;
    inset: 0;
    background: rgba(0, 0, 0, 0.2);
    pointer-events: none;
    animation: ready-dim-in 120ms ease-out;
  }

  @keyframes ready-dim-in {
    from {
      opacity: 0;
    }
  }

  /* Bottom center clears the menu bar and notch; bottom inset clears the Dock. */
  .capture-hint {
    position: absolute;
    bottom: 96px;
    left: 50%;
    transform: translateX(-50%);
    padding: 8px 18px;
    border-radius: 20px;
    background: rgba(15, 16, 21, 0.88);
    backdrop-filter: blur(12px);
    border: 1px solid rgba(255, 255, 255, 0.15);
    box-shadow: 0 8px 24px rgba(0, 0, 0, 0.4);
    color: #f8fafc;
    font-size: 13px;
    font-weight: 500;
    pointer-events: none;
    z-index: 100;
    animation: capture-hint-life 2.4s ease-out forwards;
  }

  @keyframes capture-hint-life {
    0% {
      opacity: 0;
    }
    8%,
    80% {
      opacity: 1;
    }
    100% {
      opacity: 0;
    }
  }

  @media (prefers-reduced-motion: reduce) {
    .ready-dim {
      animation: none;
    }

    .capture-hint {
      animation: capture-hint-life-reduced 2.4s step-end forwards;
    }
  }

  @keyframes capture-hint-life-reduced {
    0% {
      opacity: 1;
    }
    100% {
      opacity: 0;
    }
  }

  .full-screen-img {
    position: absolute;
    top: 0;
    left: 0;
    width: 100vw;
    height: 100vh;
    object-fit: fill;
    pointer-events: none;
  }

  .dimmer-box {
    position: absolute;
    background: rgba(0, 0, 0, 0.48);
    pointer-events: none;
  }

  .crop-frame {
    position: absolute;
    outline: 2px solid var(--accent-primary, #6366f1);
    outline-offset: -1px;
    cursor: move;
  }

  .handle {
    position: absolute;
    width: 10px;
    height: 10px;
    background: #ffffff;
    border: 1.5px solid var(--accent-primary, #6366f1);
    border-radius: 2px;
    pointer-events: auto;
  }
  .handle::before {
    content: "";
    position: absolute;
    inset: -6px;
  }
  .handle.nw { top: -5px; left: -5px; cursor: nwse-resize; }
  .handle.ne { top: -5px; right: -5px; cursor: nesw-resize; }
  .handle.sw { bottom: -5px; left: -5px; cursor: nesw-resize; }
  .handle.se { bottom: -5px; right: -5px; cursor: nwse-resize; }

  .size-badge {
    position: absolute;
    background: rgba(15, 16, 21, 0.92);
    color: #f8fafc;
    font-family: var(--font-mono, monospace);
    font-size: 11px;
    font-weight: 500;
    padding: 3px 8px;
    border-radius: 6px;
    border: 1px solid rgba(255, 255, 255, 0.12);
    box-shadow: 0 4px 12px rgba(0, 0, 0, 0.4);
    pointer-events: none;
    white-space: nowrap;
    z-index: 10;
  }

  .floating-toolbar {
    position: absolute;
    display: flex;
    align-items: center;
    flex-direction: column;
    width: max-content;
    max-width: calc(100vw - 32px);
    padding: 5px;
    background: rgba(21, 23, 34, 0.98);
    backdrop-filter: blur(16px);
    -webkit-backdrop-filter: blur(16px);
    border: 1px solid rgba(255, 255, 255, 0.15);
    border-radius: 12px;
    box-shadow: 0 12px 32px rgba(0, 0, 0, 0.6);
    z-index: 20;
    cursor: default;
    overflow: visible;
    animation: toolbar-slide-in 0.15s ease-out both;
  }

  /* When the toolbar is rendered *inside* the crop area, give it a stronger
     border so it visually separates from the screenshot underneath */
  .floating-toolbar.toolbar-inside {
    border-color: rgba(99, 102, 241, 0.45);
    box-shadow: 0 12px 32px rgba(0, 0, 0, 0.8), 0 0 0 1px rgba(99, 102, 241, 0.25);
  }

  @keyframes toolbar-slide-in {
    from { opacity: 0; transform: translateY(6px) scale(0.97); }
    to   { opacity: 1; transform: translateY(0)  scale(1);    }
  }

  .toolbar-row {
    display: flex;
    align-items: center;
    justify-content: center;
    gap: 3px;
    width: 100%;
  }
  .toolbar-row.tools {
    padding-bottom: 5px;
    margin-bottom: 5px;
    border-bottom: 1px solid var(--border-glass-light);
  }
  .toolbar-row > :first-child::after { left: 0; transform: none; }
  .toolbar-row > :last-child::after { left: auto; right: 0; transform: none; }
  .divider {
    width: 1px;
    height: 16px;
    background: rgba(255, 255, 255, 0.15);
    margin: 0 3px;
  }

  .action-btn {
    display: inline-flex;
    align-items: center;
    justify-content: center;
    gap: 6px;
    height: 30px;
    min-width: 30px;
    padding: 0 9px;
    border-radius: 8px;
    background: transparent;
    color: #cbd5e1;
    font-size: 12px;
    font-weight: 600;
    cursor: pointer;
    border: none;
  }

  .action-btn:not(:has(span)) { width: 30px; padding: 0; }
  .action-btn:disabled { opacity: .38; cursor: default; }
  .action-btn:focus-visible, .quick-extra:focus-visible { outline: 2px solid var(--control-focus); }
  .action-btn.chosen { background: #41456f; color: #e0e7ff; }
  @media (max-width: 450px) {
    .toolbar-row { gap: 1px; }
    .action-btn span { display: none; }
    .action-btn { padding: 0; }
    .divider { margin: 0 1px; }
  }
  .action-btn:enabled:not(.primary, .chosen):hover {
    background: rgba(255, 255, 255, 0.1);
    color: #ffffff;
  }

  .action-btn.primary {
    background: var(--control-accent);
    color: #ffffff;
    box-shadow: inset 0 1px rgba(255,255,255,.14);
  }

  .action-btn.primary:hover {
    filter: brightness(1.1);
  }

  .action-btn.danger:hover {
    background: rgba(239, 68, 68, 0.2);
    color: #f87171;
  }
</style>
