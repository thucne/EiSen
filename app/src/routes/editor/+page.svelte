<script lang="ts">
  import { onMount, tick } from "svelte";
  import { convertFileSrc, invoke } from "@tauri-apps/api/core";
  import { listen } from "@tauri-apps/api/event";
  import { getCurrentWindow } from "@tauri-apps/api/window";
  import { get } from "svelte/store";
  import * as api from "$lib/api";
  import logoMark from "$lib/assets/eisen-mark-reversed.svg";
  import Toast from "$lib/components/Toast.svelte";
  import EyedropperLoupe from "$lib/editor/EyedropperLoupe.svelte";
  import TextMarker from "$lib/editor/TextMarker.svelte";
  import {
    arrowHeadPoints,
    arrowShaftEnd,
    bbox,
    clampTextPlacement,
    drawableStrokePoints,
    smoothPathD,
    hitTest,
    isCompactInk,
    penArrowHead,
    stepBadgeAppearance,
    sweepErasePoints,
    TEXT_FONT_FAMILY,
    TEXT_MIN_WIDTH,
    textDisplayWidth,
    textBoxHeight,
    type DrawTool,
    type Element,
    type Point,
    type Rect,
    type RedactPattern,
    type ResizeHandle,
    type ShapeElement,
    type TextElement,
    type Tool,
  } from "$lib/editor/elements";
  import {
    mosaicTileColor,
    normalizeOpaqueColor,
    redactPalette,
  } from "$lib/editor/redact";
  import {
    buildLoupeGrid,
    loupeSourceRect,
    getSamplingCanvas,
    type PixelBlock,
  } from "$lib/editor/loupe";
  import {
    normalizeExportScale,
    renderAnnotatedPng,
  } from "$lib/editor/exportPipeline";
  import {
    neighborSize,
    resolveShortcut,
    sizeOptionsFor,
  } from "$lib/editor/keyboardShortcuts";
  import { createSessionLoader, decodeEditorImage, watchFocusReload } from "$lib/editor/session";
  import { createCloseGuard } from "$lib/editor/closeGuard";
  import {
    cropFromDrag,
    cropGesture,
    effectiveCrop,
    hasPendingCropChange,
    isValidCrop,
    moveCrop,
    resizeCrop,
    storedCrop,
  } from "$lib/editor/crop";
  import { extractEditorTextWithSnapshot } from "$lib/editor/ocr";
  import {
    HANDLE_R,
    cornerHandles,
    deleteButtonPosition,
    handleAt as handleAtPoint,
    shouldBeginResize,
    sizeControlVisible,
    stampHitIntent,
    textBodyIntent,
    textDragArmed,
  } from "$lib/editor/pointer";
  import {
    beginDraw,
    beginErase,
    beginMove,
    beginResize,
    beginTextEdit,
    cancelMove,
    canRedo,
    canUndo,
    color,
    crop,
    editingId,
    elements,
    endDraw,
    endErase,
    endMove,
    endResize,
    endTextEdit,
    eraseAt,
    extendDraw,
    hasEdits,
    penSmoothing,
    moveTo,
    redactColor,
    redactPattern,
    redo,
    remove,
    reset,
    resizeTo,
    select,
    selectedId,
    setColor,
    setCrop,
    setRedactColor,
    setRedactPattern,
    setStrokeSize,
    setTool,
    setText,
    nudgeSelection,
    strokeSize,
    tool,
    undo,
  } from "$lib/editor/store";
  import { isWindowsUserAgent } from "$lib/hotkeyOptions";
  import { i18n, initLang } from "$lib/i18n";
  import { Copy, CopyCheck, Download, ScanText, X, Paintbrush } from "@lucide/svelte";
  import EditorToolbar from "./EditorToolbar.svelte";
  import AppearancePanel from "./AppearancePanel.svelte";
  import { appearanceBackground, appearanceLayout, clampZoom, composeAppearance, defaultAppearance, type Appearance } from "$lib/editor/appearance";
  import { editorLabels } from "$lib/editor/labels";
  import ReadPanel from "./ReadPanel.svelte";
  import {
    cropFrameForExport,
    extractPasteImageFile,
    isEditablePasteTarget,
    MAX_PASTE_IMAGE_BYTES,
    toRect,
    type Block,
    type RecognitionSnapshot,
  } from "$lib/editor/recognition";
  import { lang } from "$lib/i18n";

  const headerCopy = {
    en: {
      toolbar: "Editor actions",
      viewGroup: "View and appearance",
      ocrGroup: "Text recognition",
      outputGroup: "Export",
      ocrPlusTitle: "Select text, QR and redact",
      pasteTooLarge: "Image exceeds 96 MiB",
      redactedCount: (n: number) => (n === 1 ? "Redacted 1 line" : `Redacted ${n} lines`),
    },
    vi: {
      toolbar: "Thao tác trình sửa",
      viewGroup: "Hiển thị và giao diện",
      ocrGroup: "Nhận dạng văn bản",
      outputGroup: "Xuất ảnh",
      ocrPlusTitle: "Chọn chữ, QR và che thông tin",
      pasteTooLarge: "Ảnh vượt quá 96 MiB",
      redactedCount: (n: number) => `Đã che ${n} dòng`,
    },
  } as const;

  const t = $derived($i18n);
  const ui = $derived(headerCopy[$lang]);
  let modKey = $state("Cmd");

  let imageSrc = $state<string | null>(null);
  let canvasW = $state(0);
  let canvasH = $state(0);
  let exportScale = $state(1);
  let loadError = $state<string | null>(null);
  let toast = $state<{ message: string; kind: "ok" | "err" } | null>(null);
  let textHeights = $state<Record<number, number>>({});
  let textWidths = $state<Record<number, number>>({});
  let svgEl = $state<SVGSVGElement | undefined>();
  let eraserBadge = $state<Point | null>(null);

  function purgeTextHeight(id: number) {
    let needH = id in textHeights;
    let needW = id in textWidths;
    if (needH) {
      const next = { ...textHeights };
      delete next[id];
      textHeights = next;
    }
    if (needW) {
      const nextW = { ...textWidths };
      delete nextW[id];
      textWidths = nextW;
    }
  }



  // OCR state
  let isExtractingText = $state(false);
  let isExporting = $state(false);
  let replacingSession = $state(false);
  let fitToWindow = $state(true);
  let manualZoom = $state<number | null>(null);
  let appearance = $state<Appearance>({ ...defaultAppearance });
  let showAppearance = $state(false);
  const labels = $derived(editorLabels[$lang]);
  let viewportWidth = $state(0);
  let viewportHeight = $state(0);
  let deviceScale = $state(1);

  // Eyedropper Loupe state
  let loupeVisible = $state(false);
  let loupeClientPos = $state({ x: 0, y: 0 });
  let loupeColorHex = $state("#000000");
  let loupePixels = $state<string[][]>([]);
  let samplingCtx: CanvasRenderingContext2D | null = null;

  // Interactive popovers & collapse state
  let showColors = $state(false);
  let showSizes = $state(false);
  let showRedactPatterns = $state(false);
  let eyedropperTargetsRedact = $state(false);
  let isCollapsed = $state(false);

  type DragState =
    | { kind: "draw"; id: number }
    | { kind: "move"; id: number; start: Point; editIfClick?: boolean }
    | { kind: "resize"; id: number; handle: ResizeHandle; start: Point }
    | { kind: "erase"; last: Point }
    | { kind: "placeText"; start: Point }
    | { kind: "crop"; gesture: ResizeHandle | "move" | "draw"; start: Point; original: Rect };
  let drag = $state<DragState | null>(null);
  let lastPointer = $state<Point | null>(null);
  /** The crop being adjusted while the Crop tool is active. */
  let reading = $state(false);
  let readSessionId = 0;
  let activeReadSession = $state(0);
  let isPastingImage = $state(false);
  let cropDraft = $state<Rect | null>(null);
  const actionsBusy = $derived(
    !imageSrc || !!loadError || isExtractingText || isExporting || replacingSession || isPastingImage,
  );
  const fullImage = $derived<Rect>({ x: 0, y: 0, width: canvasW, height: canvasH });
  /** The whole image shows while adjusting, so a crop can be widened again. */
  const viewRect = $derived<Rect>($tool === "crop" ? fullImage : ($crop ?? fullImage));
  const previewAppearance = $derived($tool === "crop" ? { ...appearance, enabled: false } : appearance);
  const layout = $derived(appearanceLayout(viewRect.width, viewRect.height, previewAppearance));
  const actualScale = $derived(exportScale / deviceScale);
  const viewScale = $derived(
    manualZoom != null ? actualScale * manualZoom :
    fitToWindow && layout.width > 0 && layout.height > 0 && viewportWidth > 64 && viewportHeight > 172
      ? Math.min(actualScale, (viewportWidth - 64) / layout.width, (viewportHeight - 172) / layout.height)
      : actualScale,
  );
  const zoomPercent = $derived(Math.round(viewScale / actualScale * 100));

  function readDeviceScale() {
    deviceScale = window.devicePixelRatio || 1;
  }

  const selected = $derived($elements.find((e) => e.id === $selectedId) ?? null);
  type RedactionElement = ShapeElement & { kind: "redact" };
  const selectedRedact = $derived<RedactionElement | null>(
    selected?.kind === "redact" ? (selected as RedactionElement) : null,
  );
  const redactMode = $derived(
    $tool === "redact" ||
      selectedRedact != null ||
      ($tool === "eyedropper" && eyedropperTargetsRedact),
  );
  const activeColor = $derived(
    redactMode ? normalizeOpaqueColor(selectedRedact?.color ?? $redactColor) : $color,
  );
  const activeRedactPattern = $derived<RedactPattern>(
    selectedRedact?.redactPattern ?? $redactPattern,
  );
  const redactionElements = $derived(
    $elements.filter((element): element is RedactionElement => element.kind === "redact"),
  );
  const patternedRedactions = $derived(
    redactionElements.filter((r) => (r.redactPattern ?? "solid") !== "solid"),
  );
  function redactSvgFill(el: RedactionElement): string {
    return (el.redactPattern ?? "solid") === "solid"
      ? normalizeOpaqueColor(el.color)
      : `url(#redact-pat-${el.id})`;
  }
  const redactionCountBeforeBlur = $derived.by(() => {
    const counts = new Map<number, number>();
    let count = 0;
    for (const element of $elements) {
      if (element.kind === "blur") counts.set(element.id, count);
      if (element.kind === "redact") count++;
    }
    return counts;
  });
  function redactionsBeforeBlur(el: Element): RedactionElement[] {
    return redactionElements.slice(0, redactionCountBeforeBlur.get(el.id) ?? 0);
  }
  const selectedBox = $derived(selected ? bbox(selected) : null);
  const sizeControl = $derived(sizeControlVisible($tool, selected?.kind));
  const sizeTool = $derived(
    selected?.kind === "text" || selected?.kind === "step"
      ? selected.kind
      : $tool
  );

  $effect(() => {
    if (!sizeControl) showSizes = false;
  });
  $effect(() => {
    if (!redactMode) showRedactPatterns = false;
  });
  const editingTextEl = $derived(
    $editingId != null
      ? (($elements.find((e) => e.id === $editingId && e.kind === "text") as TextElement | undefined) ?? null)
      : null,
  );
  // Single source of truth for text frame size: measured width hugged via
  // textDisplayWidth, height = max(estimated wrap, measured). Used by both
  // the FO attrs and the handle overlay so editing/selected never jump.
  function textFrame(el: TextElement): { foW: number; foH: number } {
    const measuredW = textWidths[el.id] ?? 0;
    const foW = textDisplayWidth(measuredW, el.x, canvasW, el.width);
    const estimated = textBoxHeight(el.text, el.size, foW);
    const foH = textHeights[el.id] ?? estimated;
    return { foW, foH };
  }
  const handles = $derived.by(() => {
    const textEl = editingTextEl ?? (selected?.kind === "text" ? (selected as TextElement) : null);
    if (textEl) {
      const { foW, foH } = textFrame(textEl);
      return cornerHandles({ x: textEl.x, y: textEl.y, width: foW, height: foH });
    }
    if (
      selected &&
      selectedBox &&
      (selected.kind === "ellipse" || selected.kind === "rectangle" || selected.kind === "blur" || selected.kind === "redact" || selected.kind === "step")
    ) {
      return cornerHandles(selectedBox);
    }
    return [];
  });
  // Same rect as the dashed frame + handles + delete, so they cannot drift apart.
  const chromeBox = $derived.by(() => {
    if (!selected) return null;
    if (selected.kind === "text") {
      const { foW, foH } = textFrame(selected);
      return { x: selected.x, y: selected.y, width: foW, height: foH };
    }
    return selectedBox;
  });
  const textChrome = $derived.by(() => {
    const textEl = editingTextEl ?? (selected?.kind === "text" ? (selected as TextElement) : null);
    if (!textEl) return null;
    const { foW, foH } = textFrame(textEl);
    return { id: textEl.id, x: textEl.x, y: textEl.y, width: foW, height: foH };
  });

  const loadSession = createSessionLoader({
    api: { getLastCapture: () => api.getEditorSession() },
    toFileSrc: convertFileSrc,
    prepare: ({ fileSrc }) => decodeEditorImage(fileSrc),
    onLoaded: async ({ path, width, height, scale, fileSrc }) => {
      readSessionId++;
      reading = false;
      canvasW = width;
      canvasH = height;
      exportScale = scale;
      imageSrc = fileSrc;
      loadError = null;
      cropDraft = null;
      reset();
      await tick();
      await invoke("cmd_editor_ready", { path });
    },
    onError: (message) => {
      loadError = message;
      void tick().then(() => invoke("cmd_editor_ready", { path: null })).catch(console.error);
    },
  });

  /** Pick up the Settings choice, which may change while the editor stays open. */
  function refreshPenSmoothing() {
    void api.getConfig().then(
      (cfg) => penSmoothing.set(cfg.pen_smoothing ?? "Medium"),
      () => {},
    );
  }

  onMount(() => {
    try { appearance = { ...appearance, keepOpen: localStorage.getItem("eisen.editor.keepOpen") === "true" }; } catch { /* storage unavailable */ }
    modKey = isWindowsUserAgent(navigator.userAgent) ? "Ctrl" : "Cmd";
    readDeviceScale();
    void initLang();
    refreshPenSmoothing();
    void loadSession(true);
    const un = watchFocusReload(getCurrentWindow(), () => {
      refreshPenSmoothing();
      if (reading) return;
      return loadSession();
    });
    const unClose = getCurrentWindow().onCloseRequested((event) => {
      if (exportedAndClosing) return;
      if (isExporting || isExtractingText || reading || isPastingImage) {
        event.preventDefault();
        return;
      }
      const unsaved = appearance.enabled || get(hasEdits) || get(editingId) != null;
      if (closeGuard.allowClose(unsaved)) return;
      event.preventDefault();
      showToast(get(i18n).editor.discardWarning, "err");
    });
    const unReplace = listen("editor-replace-request", () => {
      if (replacingSession || isExporting || isExtractingText || reading || hasUnsavedEdits()) {
        showToast(get(i18n).editor.keptOpen, "ok");
        return;
      }
      replacingSession = true;
      void api.adoptEditorSession().then(
        () => loadSession(true),
        (err) => showToast(String(err), "err"),
      ).finally(() => { replacingSession = false; });
    });
    return () => {
      void un.then((fn) => fn());
      void unClose.then((fn) => fn());
      void unReplace.then((fn) => fn());
    };
  });

  function updateAppearance(value: Appearance) {
    appearance = value;
    try { localStorage.setItem("eisen.editor.keepOpen", String(value.keepOpen)); } catch { /* storage unavailable */ }
  }

  function zoomBy(factor: number) {
    manualZoom = clampZoom(viewScale / actualScale * factor);
    fitToWindow = false;
  }
  function toggleFit() {
    if (manualZoom != null) { manualZoom = null; fitToWindow = true; }
    else fitToWindow = !fitToWindow;
  }
  function zoomGestures(node: HTMLElement) {
    const touches = new Map<number, { x: number; y: number }>();
    let distance = 0;
    const measure = () => {
      const [a, b] = [...touches.values()];
      return a && b ? Math.hypot(a.x - b.x, a.y - b.y) : 0;
    };
    function wheel(e: WheelEvent) {
      if (!imageSrc) return;
      e.preventDefault();
      zoomBy(Math.exp(-Math.max(-100, Math.min(100, e.deltaY)) * 0.003));
    }
    function down(e: PointerEvent) {
      if (e.pointerType !== "touch") return;
      touches.set(e.pointerId, { x: e.clientX, y: e.clientY });
      if (touches.size === 2) {
        cancelDrag();
        distance = measure();
        e.preventDefault();
        e.stopPropagation();
      }
    }
    function move(e: PointerEvent) {
      if (!touches.has(e.pointerId)) return;
      touches.set(e.pointerId, { x: e.clientX, y: e.clientY });
      if (touches.size >= 2) {
        const next = measure();
        if (distance > 0 && next > 0) zoomBy(next / distance);
        distance = next;
        e.preventDefault();
        e.stopPropagation();
      }
    }
    function up(e: PointerEvent) {
      touches.delete(e.pointerId);
      distance = measure();
    }
    node.addEventListener("wheel", wheel, { passive: false });
    node.addEventListener("pointerdown", down, true);
    node.addEventListener("pointermove", move, true);
    node.addEventListener("pointerup", up, true);
    node.addEventListener("pointercancel", up, true);
    return { destroy() {
      node.removeEventListener("wheel", wheel);
      node.removeEventListener("pointerdown", down, true);
      node.removeEventListener("pointermove", move, true);
      node.removeEventListener("pointerup", up, true);
      node.removeEventListener("pointercancel", up, true);
    } };
  }

  async function prepareSampling(src: string, w: number, h: number) {
    const target = await getSamplingCanvas(src, w, h);
    if (target) samplingCtx = target.ctx;
  }

  function sampleLoupePixels(clientX: number, clientY: number, p: Point) {
    loupeClientPos = { x: clientX, y: clientY };
    if (!samplingCtx || canvasW === 0 || canvasH === 0) return;

    const px = Math.round(p.x);
    const py = Math.round(p.y);
    const radius = 5;

    const { sx, sy, sw, sh } = loupeSourceRect(px, py, radius, canvasW, canvasH);

    let block: PixelBlock | null = null;
    if (sw > 0 && sh > 0) {
      try {
        block = samplingCtx.getImageData(sx, sy, sw, sh);
      } catch {
        block = null;
      }
    }

    const grid = buildLoupeGrid(block, px, py, radius, canvasW, canvasH);

    if (px >= 0 && px < canvasW && py >= 0 && py < canvasH) {
      loupeColorHex = grid[radius][radius];
    }

    loupePixels = grid;
    loupeVisible = true;
  }

  function hasUnsavedEdits(): boolean {
    return appearance.enabled || get(hasEdits) || get(editingId) != null || cropDraft != null;
  }

  function headerToolbarNav(node: HTMLElement) {
    if (typeof HTMLElement !== "undefined" && "focusGroup" in HTMLElement.prototype) {
      return;
    }
    const items = () => Array.from(node.querySelectorAll<HTMLButtonElement>("button"));
    const syncInitial = () => {
      const list = items();
      if (!list.length) return;
      const active =
        list.find((b) => b === document.activeElement) ??
        list.find((b) => b.tabIndex === 0) ??
        list[0];
      list.forEach((b) => { b.tabIndex = b === active ? 0 : -1; });
    };
    const onFocusIn = (e: FocusEvent) => {
      const target = e.target;
      if (!(target instanceof HTMLButtonElement)) return;
      const list = items();
      if (!list.includes(target)) return;
      list.forEach((b) => { b.tabIndex = b === target ? 0 : -1; });
    };
    const onToolbarKeyDown = (e: KeyboardEvent) => {
      const list = items();
      const idx = list.indexOf(document.activeElement as HTMLButtonElement);
      if (idx === -1 || !list.length) return;
      const rtl = getComputedStyle(node).direction === "rtl";
      let next = -1;
      if (e.key === "ArrowRight") next = (idx + (rtl ? -1 : 1) + list.length) % list.length;
      else if (e.key === "ArrowLeft") next = (idx + (rtl ? 1 : -1) + list.length) % list.length;
      else if (e.key === "Home") next = 0;
      else if (e.key === "End") next = list.length - 1;
      if (next === -1) return;
      e.preventDefault();
      list.forEach((b, i) => { b.tabIndex = i === next ? 0 : -1; });
      list[next].focus();
    };
    syncInitial();
    const observer =
      typeof MutationObserver !== "undefined"
        ? new MutationObserver(() => syncInitial())
        : null;
    observer?.observe(node, { childList: true, subtree: true });
    node.addEventListener("focusin", onFocusIn);
    node.addEventListener("keydown", onToolbarKeyDown);
    return {
      destroy() {
        observer?.disconnect();
        node.removeEventListener("focusin", onFocusIn);
        node.removeEventListener("keydown", onToolbarKeyDown);
      },
    };
  }

  async function onPaste(e: ClipboardEvent) {
    if (isEditablePasteTarget(e.target)) return;
    const file = extractPasteImageFile(e);
    if (!file) return;
    if (reading || replacingSession || isExporting || isExtractingText || isPastingImage) {
      e.preventDefault();
      return;
    }
    if (hasUnsavedEdits()) {
      e.preventDefault();
      showToast(get(i18n).editor.keptOpen, "ok");
      return;
    }
    if (file.size === 0) return;
    e.preventDefault();
    if (file.size > MAX_PASTE_IMAGE_BYTES) {
      showToast(ui.pasteTooLarge, "err");
      return;
    }
    isPastingImage = true;
    try {
      const buffer = await file.arrayBuffer();
      if (reading || replacingSession || isExporting || isExtractingText || hasUnsavedEdits()) {
        showToast(get(i18n).editor.keptOpen, "ok");
        return;
      }
      await invoke("cmd_import_image", { bytes: Array.from(new Uint8Array(buffer)) });
    } catch (err) {
      showToast(String(err), "err");
    } finally {
      isPastingImage = false;
    }
  }

  async function copyExtractedText() {
    if (!imageSrc || loadError || replacingSession || isExporting || reading || isPastingImage) return;
    if (isExtractingText) return;
    isExtractingText = true;
    try {
      // Read what would be exported, so a crop or Redact block hides text from OCR too.
      const text = await extractEditorTextWithSnapshot({
        hasRenderedChanges:
          appearance.enabled || get(hasEdits) || hasPendingCropChange(cropDraft, get(crop), canvasW, canvasH),
        extractPinned: api.extractEditorText,
        renderSnapshot: exportRenderedBytes,
        extractRendered: api.extractTextBytes,
      });
      if (!text || text.trim().length === 0) {
        showToast(t.ocr.noText, "err");
      } else {
        await navigator.clipboard.writeText(text);
        showToast(t.ocr.copied, "ok");
      }
    } catch (err) {
      console.error("OCR extraction failed:", err);
      showToast(`${t.ocr.errorPrefix}: ${err}`, "err");
    } finally {
      isExtractingText = false;
    }
  }

  function applyAspectLock(shift: boolean) {
    if (!drag || !lastPointer) return;
    if (drag.kind === "draw") extendDraw(drag.id, lastPointer, shift);
    else if (drag.kind === "resize") resizeTo(drag.id, lastPointer, canvasW, shift);
  }

  function svgPoint(e: PointerEvent): Point {
    const rect = svgEl?.getBoundingClientRect();
    if (!rect || rect.width === 0) return { x: 0, y: 0 };
    const scaleX = canvasW / rect.width;
    const scaleY = canvasH / rect.height;
    return {
      x: (e.clientX - rect.left) * scaleX,
      y: (e.clientY - rect.top) * scaleY,
    };
  }

  function onHandlePointerDown(e: PointerEvent, handle: ResizeHandle) {
    if (e.button !== 0) return;
    e.stopPropagation();
    const target = editingTextEl ?? selected;
    if (
      !target ||
      !shouldBeginResize({ handle, tool: $tool, targetKind: target.kind })
    ) {
      return;
    }
    (e.currentTarget as HTMLElement).setPointerCapture(e.pointerId);
    const p = svgPoint(e);
    drag = { kind: "resize", id: target.id, handle, start: p };
    beginResize(target.id, handle, p);
  }

  function onCropPointerDown(e: PointerEvent, p: Point) {
    const original = cropDraft ?? fullImage;
    (e.currentTarget as SVGSVGElement).setPointerCapture(e.pointerId);
    drag = { kind: "crop", gesture: cropGesture(original, p), start: p, original };
  }

  function onCropPointerMove(d: Extract<DragState, { kind: "crop" }>, p: Point) {
    if (d.gesture === "draw") {
      cropDraft = cropFromDrag(d.start, p, canvasW, canvasH);
    } else if (d.gesture === "move") {
      cropDraft = moveCrop(d.original, p.x - d.start.x, p.y - d.start.y, canvasW, canvasH);
    } else {
      cropDraft = resizeCrop(d.original, d.gesture, p, canvasW, canvasH);
    }
  }

  /** Keeps the adjusted rect and leaves the tool. */
  function applyCrop() {
    if (cropDraft) setCrop(storedCrop(cropDraft, canvasW, canvasH));
    cropDraft = null;
    setTool("select");
  }

  function cancelCrop() {
    drag = null;
    cropDraft = null;
    setTool("select");
  }

  function onPointerDown(e: PointerEvent) {
    if (e.button !== 0) return;
    const p = svgPoint(e);
    if ($tool === "crop") {
      onCropPointerDown(e, p);
      return;
    }
    const handle = handleAtPoint(handles, p);
    const resizeTarget = editingTextEl ?? selected;
    if (
      handle &&
      resizeTarget &&
      shouldBeginResize({ handle, tool: $tool, targetKind: resizeTarget.kind })
    ) {
      (e.currentTarget as SVGSVGElement).setPointerCapture(e.pointerId);
      drag = { kind: "resize", id: resizeTarget.id, handle, start: p };
      beginResize(resizeTarget.id, handle, p);
      return;
    }
    // TextMarker stops pointerdown propagation for interior drags (caret,
    // text selection), so reaching here means a click outside the editing
    // surface. Guard the HTML overlay path, otherwise commit below.
    if (editingTextEl) {
      if ((e.target as HTMLElement | null)?.closest?.(".text-marker.editing")) return;
    }
    if ($editingId != null) {
      commitText();
      // Clicking outside a text edit returns to view mode (cursor back to
      // select) instead of staying in text-creation mode.
      if ($tool === "text") setTool("select");
    }

    showColors = false;
    showSizes = false;
    showRedactPatterns = false;

    if ($tool === "eyedropper") {
      copyPickedColor();
      return;
    }

    if ($tool === "eraser") {
      (e.currentTarget as SVGSVGElement).setPointerCapture(e.pointerId);
      beginErase();
      const hit = hitTest($elements, p);
      if (hit) {
        eraseAt(hit.id);
        purgeTextHeight(hit.id);
      }
      // Pressing empty space erases nothing (no remove-last shortcut):
      // the gesture stays open so press-then-sweep still deletes markers
      // the pointer moves across. An empty gesture reclaims its snapshot.
      drag = { kind: "erase", last: p };
      return;
    }

    if ($tool === "select") {
      (e.currentTarget as SVGSVGElement).setPointerCapture(e.pointerId);
      const hit = hitTest($elements, p);
      if (hit) {
        drag = {
          kind: "move",
          id: hit.id,
          start: p,
          editIfClick: hit.kind === "text" && textBodyIntent($tool) != null,
        };
        beginMove(hit.id, p);
      } else {
        select(null);
      }
      return;
    }

    if ($tool === "text" || $tool === "step") {
      const hit = hitTest($elements, p);
      const intent = stampHitIntent($tool, hit?.kind ?? null);
      if (intent === "move" && hit) {
        (e.currentTarget as SVGSVGElement).setPointerCapture(e.pointerId);
        drag = {
          kind: "move",
          id: hit.id,
          start: p,
          editIfClick: hit.kind === "text",
        };
        beginMove(hit.id, p);
      } else if ($tool === "text") {
        e.preventDefault();
        (e.currentTarget as SVGSVGElement).setPointerCapture(e.pointerId);
        drag = { kind: "placeText", start: p };
      } else {
        (e.currentTarget as SVGSVGElement).setPointerCapture(e.pointerId);
        const id = beginDraw("step", p);
        drag = { kind: "draw", id };
      }
      return;
    }

    (e.currentTarget as SVGSVGElement).setPointerCapture(e.pointerId);
    const id = beginDraw($tool as DrawTool, p);
    drag = { kind: "draw", id };
  }

  function onPointerMove(e: PointerEvent) {
    const p = svgPoint(e);
    if (drag?.kind === "crop") {
      onCropPointerMove(drag, p);
      return;
    }
    if ($tool === "eyedropper") {
      sampleLoupePixels(e.clientX, e.clientY, p);
      return;
    }
    if ($tool === "eraser") {
      eraserBadge = p;
    }
    lastPointer = p;
    if (!drag) return;
    if (drag.kind === "draw") extendDraw(drag.id, p, e.shiftKey);
    else if (drag.kind === "placeText") {
      // Pointer position tracked via lastPointer
    }
    else if (drag.kind === "move") {
      if (drag.editIfClick && !textDragArmed(drag.start, p)) return;
      if (drag.editIfClick) drag.editIfClick = false;
      moveTo(drag.id, p);
    }
    else if (drag.kind === "erase") {
      for (const q of sweepErasePoints(drag.last, p)) {
        const hit = hitTest($elements, q);
        if (hit) {
          eraseAt(hit.id);
          purgeTextHeight(hit.id);
        }
      }
      drag.last = p;
    }
    else resizeTo(drag.id, p, canvasW, e.shiftKey);
  }

  function onPointerUp(e?: PointerEvent) {
    if (!drag) return;
    if (drag.kind === "crop") {
      if (cropDraft && !isValidCrop(cropDraft)) cropDraft = drag.original;
    }
    else if (drag.kind === "draw") endDraw(drag.id);
    else if (drag.kind === "placeText") {
      const p = e ? svgPoint(e) : (lastPointer ?? drag.start);
      const minX = Math.min(drag.start.x, p.x);
      const dragW = Math.abs(p.x - drag.start.x);
      const effectiveW = Math.max(TEXT_MIN_WIDTH, dragW);
      const bounds = clampTextPlacement({ x: minX, y: Math.min(drag.start.y, p.y) }, canvasW, effectiveW);
      beginDraw("text", { x: bounds.x, y: bounds.y }, bounds.width);
    }
    else if (drag.kind === "move") {
      if (drag.editIfClick) {
        const id = drag.id;
        cancelMove();
        beginTextEdit(id);
      } else {
        endMove();
      }
    }
    else if (drag.kind === "erase") endErase();
    else endResize();
    drag = null;
  }

  function cancelDrag() {
    if (!drag) return;
    if (drag.kind === "crop") {
      cropDraft = drag.original;
    } else if (drag.kind === "erase") {
      if (endErase()) undo();
    } else if (drag.kind === "placeText") {
      // Gesture cancelled before text creation
    } else if (drag.kind === "move" && drag.editIfClick) {
      cancelMove();
    } else {
      if (drag.kind === "move") endMove();
      else if (drag.kind === "resize") endResize();
      undo();
    }
    drag = null;
  }

  function commitText() {
    const id = $editingId;
    endTextEdit();
    if (id != null && !$elements.some((e) => e.id === id)) {
      purgeTextHeight(id);
    }
  }

  const closeGuard = createCloseGuard();
  let exportedAndClosing = false;

  /** Every close path goes through the guard in `onCloseRequested`. */
  function closeEditor() {
    void getCurrentWindow().close();
  }

  function showToast(message: string, kind: "ok" | "err") {
    toast = { message, kind };
  }

  /** The result has left the editor, so nothing is lost by closing it. */
  function finishExport(message: string, path: string | null = null) {
    if (appearance.keepOpen) {
      showToast(message, "ok");
      return;
    }
    void api.showFeedback(message, "ok", path);
    exportedAndClosing = true;
    closeEditor();
  }

  function basename(path: string): string {
    return path.split(/[\\/]/).pop() ?? path;
  }

  function openReadPanel() {
    if (reading || isExtractingText || isExporting || replacingSession || isPastingImage || !imageSrc || loadError) return;
    commitIfEditing();
    cancelDrag();
    showAppearance = false;
    showColors = false;
    showSizes = false;
    showRedactPatterns = false;
    readSessionId++;
    activeReadSession = readSessionId;
    reading = true;
  }

  function closeReadPanel() {
    readSessionId++;
    reading = false;
  }

  function coverBlocks(rows: Block[], frame: Rect, sessionId: number) {
    if (!reading || sessionId !== activeReadSession) return;
    readSessionId++;
    reading = false;
    if (!rows.length) return;
    if ($tool === "crop") applyCrop();
    let applied = 0;
    for (const row of rows) {
      const r = toRect(row, frame);
      if (r.width < 1 || r.height < 1) continue;
      const id = beginDraw("redact", { x: r.x, y: r.y });
      extendDraw(id, { x: r.x + r.width, y: r.y + r.height });
      endDraw(id);
      if (get(elements).some((el) => el.id === id)) applied++;
    }
    if (applied > 0) {
      showToast(ui.redactedCount(applied), "ok");
    }
  }

  async function captureRecognitionSnapshot(): Promise<RecognitionSnapshot> {
    if (!imageSrc || !canvasW || !canvasH) throw new Error("Canvas image not ready");
    if ($editingId != null) commitText();
    const exportElements = get(elements);
    const currentCrop = effectiveCrop(cropDraft, get(crop), canvasW, canvasH);
    const frame = cropFrameForExport(currentCrop, canvasW, canvasH, exportScale);
    const bytes = await renderAnnotatedPng({
      imageSrc,
      canvasW,
      canvasH,
      exportScale,
      svgEl: svgEl ?? null,
      getElements: () => exportElements,
      crop: currentCrop,
    });
    return { bytes, frame };
  }

  async function exportRenderedBytes(withBackground = true): Promise<Uint8Array> {
    if (!imageSrc || !canvasW || !canvasH) throw new Error("Canvas image not ready");
    if ($editingId != null) commitText();
    const exportElements = get(elements);
    const exportAppearance = { ...appearance };
    const currentCrop = effectiveCrop(cropDraft, get(crop), canvasW, canvasH);
    const bytes = await renderAnnotatedPng({
      imageSrc,
      canvasW,
      canvasH,
      exportScale,
      svgEl: svgEl ?? null,
      getElements: () => exportElements,
      crop: currentCrop,
    });
    if (!withBackground) return bytes;
    return composeAppearance(bytes, currentCrop?.width ?? canvasW, currentCrop?.height ?? canvasH,
      normalizeExportScale(exportScale), exportAppearance);
  }

  async function doAction(kind: "copy" | "save" | "copyAndSave") {
    if (!imageSrc || loadError || replacingSession || isExporting || isExtractingText || reading || isPastingImage) return;
    isExporting = true;
    try {
      commitIfEditing();
      if ($tool === "crop") applyCrop();
      if (!get(hasEdits) && !appearance.enabled) {
        if (kind === "copy") {
          await api.copyEditor();
          finishExport(t.toasts.copied);
        } else if (kind === "save") {
          const r = await api.saveEditor();
          finishExport(`${t.toasts.saved}: ${basename(r.path)}`, r.path);
        } else if (kind === "copyAndSave") {
          const r = await api.copyAndSaveEditor();
          finishExport(`${t.toasts.copiedAndSaved}: ${basename(r.path)}`, r.path);
        }
      } else {
        const bytes = await exportRenderedBytes();
        if (kind === "copy") {
          await api.copyBytes(bytes);
          finishExport(t.toasts.copied);
        } else if (kind === "save") {
          const r = await api.saveBytes(bytes);
          finishExport(`${t.toasts.saved}: ${basename(r.path)}`, r.path);
        } else if (kind === "copyAndSave") {
          const r = await api.copyAndSaveBytes(bytes);
          finishExport(`${t.toasts.copiedAndSaved}: ${basename(r.path)}`, r.path);
        }
      }
    } catch (err) {
      showToast(String(err), "err");
    } finally {
      isExporting = false;
    }
  }

  function onKeyDown(e: KeyboardEvent) {
    if (reading) return;
    const target = e.target as HTMLElement | null;
    if (
      target?.closest("[data-editor-header-toolbar]") &&
      (e.key === "ArrowLeft" || e.key === "ArrowRight" || e.key === "Home" || e.key === "End")
    ) {
      return;
    }
    const inField = !!target?.closest("input, select, textarea, [contenteditable=true]");
    if (inField && target?.closest("[data-appearance-panel]")) {
      if (e.key === "Escape") { e.preventDefault(); showAppearance = false; }
      return;
    }
    if (!inField && $editingId == null && !e.metaKey && !e.ctrlKey && imageSrc &&
      (e.key === "+" || e.key === "=" || e.key === "-" || e.key === "0")) {
      e.preventDefault();
      if (e.key === "0") { manualZoom = null; fitToWindow = true; }
      else zoomBy(e.key === "-" ? 1 / 1.2 : 1.2);
      return;
    }
    if ($tool === "crop" && e.key === "Enter") {
      e.preventDefault();
      applyCrop();
      return;
    }
    if (e.key === "Shift") applyAspectLock(true);
    const action = resolveShortcut(e, { tool: $tool, editing: $editingId != null });
    if (!action) return;
    switch (action.kind) {
      case "undo":
        e.preventDefault();
        if ($editingId != null) commitText();
        if ($tool === "crop") cancelCrop();
        undo();
        break;
      case "redo":
        e.preventDefault();
        if ($editingId != null) commitText();
        if ($tool === "crop") cancelCrop();
        redo();
        break;
      case "output":
        e.preventDefault();
        void doAction(action.output);
        break;
      case "pickEyedropperColor":
        e.preventDefault();
        copyPickedColor();
        break;
      case "escape": {
        e.preventDefault();
        if (showAppearance) { showAppearance = false; break; }
        if (showColors || showSizes || showRedactPatterns) {
          showColors = false;
          showSizes = false;
          showRedactPatterns = false;
          break;
        }
        if (drag) cancelDrag();
        else if ($tool === "crop") cancelCrop();
        else if ($editingId != null) commitText();
        else if ($selectedId != null) select(null);
        else closeEditor();
        break;
      }
      case "deleteSelection": {
        const id = $selectedId;
        if (id != null) {
          remove(id);
          purgeTextHeight(id);
        }
        break;
      }
      case "shrinkSize":
      case "growSize": {
        if (!sizeControl) break;
        e.preventDefault();
        const next = neighborSize(
          sizeOptionsFor($tool),
          $strokeSize,
          action.kind === "shrinkSize" ? -1 : 1,
        );
        if (next != null) pickSize(next);
        break;
      }
      case "selectTool":
        e.preventDefault();
        useTool(action.tool);
        break;
      case "nudge":
        e.preventDefault();
        nudgeSelection(action.dx, action.dy);
        break;
    }
  }

  function pickColor(c: string) {
    commitIfEditing();
    if (redactMode) setRedactColor(c);
    else setColor(c);
  }

  function pickRedactPattern(p: RedactPattern) {
    commitIfEditing();
    setRedactPattern(p);
  }

  function copyPickedColor() {
    pickColor(loupeColorHex);
    void navigator.clipboard.writeText(loupeColorHex);
    showToast(t.eyedropper.copied.replace("{hex}", loupeColorHex), "ok");
  }

  function pickSize(n: number) {
    commitIfEditing();
    setStrokeSize(n);
  }

  function useTool(t: Tool) {
    commitIfEditing();
    if ($tool === "crop" && t !== "crop") applyCrop();
    if (t === "crop" && $tool !== "crop") {
      select(null);
      cropDraft = $crop ?? fullImage;
    }
    if (t === "eyedropper") {
      eyedropperTargetsRedact = $tool === "redact" || selectedRedact != null;
    } else {
      eyedropperTargetsRedact = false;
    }
    setTool(t);
    if (t === "eyedropper" && imageSrc && canvasW > 0 && canvasH > 0) {
      void prepareSampling(imageSrc, canvasW, canvasH);
    }
  }

  function commitIfEditing() {
    if ($editingId != null) commitText();
  }

  function onKeyUp(e: KeyboardEvent) {
    if (e.key === "Shift") applyAspectLock(false);
  }
</script>

<svelte:window onkeydown={onKeyDown} onkeyup={onKeyUp} onresize={readDeviceScale} onpaste={onPaste} />

<main class="editor-layout">
  <!-- Glassmorphic Header with Output Actions -->
  <header class="editor-header">
    <div class="brand">
      <img src={logoMark} alt="EiSen" class="app-logo" />
      <span class="title">EiSen {t.editor.title}</span>
      {#if canvasW > 0}
        {@const shown = cropDraft ?? viewRect}
        <span class="dimensions">{Math.round(shown.width)} × {Math.round(shown.height)}</span>
      {/if}
    </div>

    <!-- Output Actions (Accessible Toolbar, Wraps Gracefully at 680px) -->
    <div
      class="header-actions"
      role="toolbar"
      aria-label={ui.toolbar}
      data-editor-header-toolbar
      use:headerToolbarNav
      {...({ focusgroup: "toolbar wrap" } as Record<string, string>)}
    >
      {#if imageSrc && !loadError}
        <div class="action-group" role="group" aria-label={ui.viewGroup}>
          <button
            type="button"
            class="tb-btn icon-only"
            title={labels.zoomOut}
            aria-label={labels.zoomOut}
            onclick={() => zoomBy(1 / 1.2)}
          >−</button>
          <button
            type="button"
            class="tb-btn text-btn zoom-btn"
            title={fitToWindow ? t.editor.actualSize : t.editor.fitToWindow}
            aria-label={`${zoomPercent}% — ${fitToWindow ? t.editor.actualSize : t.editor.fitToWindow}`}
            onclick={toggleFit}
          >{zoomPercent}%</button>
          <button
            type="button"
            class="tb-btn icon-only"
            title={labels.zoomIn}
            aria-label={labels.zoomIn}
            onclick={() => zoomBy(1.2)}
          >+</button>
          <button
            type="button"
            class="tb-btn accent icon-only"
            title={labels.appearance}
            aria-label={labels.appearance}
            aria-expanded={showAppearance}
            aria-pressed={showAppearance}
            onclick={() => { showAppearance = !showAppearance; }}
          >
            <Paintbrush size={15} aria-hidden="true" />
          </button>
        </div>
        <span class="v-divider" role="separator" aria-orientation="vertical"></span>
      {/if}

      <div class="action-group" role="group" aria-label={ui.ocrGroup}>
        <button
          type="button"
          class="tb-btn accent icon-only {isExtractingText ? 'loading' : ''}"
          title={`${t.actions.extractText} (OCR)`}
          aria-label={t.actions.extractText}
          aria-disabled={actionsBusy ? "true" : undefined}
          onclick={copyExtractedText}
        >
          <ScanText size={15} aria-hidden="true" />
        </button>

        <button
          type="button"
          class="tb-btn text-btn"
          title={ui.ocrPlusTitle}
          aria-label={`OCR+ — ${ui.ocrPlusTitle}`}
          aria-haspopup="dialog"
          aria-expanded={reading}
          aria-disabled={actionsBusy ? "true" : undefined}
          onclick={openReadPanel}
        >OCR+</button>
      </div>

      <span class="v-divider" role="separator" aria-orientation="vertical"></span>

      <div class="action-group" role="group" aria-label={ui.outputGroup}>
        <button
          type="button"
          class="tb-btn accent icon-only"
          title={`${t.actions.copy} (${modKey}+C)`}
          aria-label={t.actions.copy}
          aria-disabled={actionsBusy ? "true" : undefined}
          onclick={() => doAction("copy")}
        >
          <Copy size={15} aria-hidden="true" />
        </button>

        <button
          type="button"
          class="tb-btn accent icon-only"
          title={t.actions.copyAndSave}
          aria-label={t.actions.copyAndSave}
          aria-disabled={actionsBusy ? "true" : undefined}
          onclick={() => doAction("copyAndSave")}
        >
          <CopyCheck size={15} aria-hidden="true" />
        </button>

        <button
          type="button"
          class="tb-btn primary"
          title={`${t.actions.saveFile} (${modKey}+S)`}
          aria-label={t.actions.saveFile}
          aria-disabled={actionsBusy ? "true" : undefined}
          onclick={() => doAction("save")}
        >
          <Download size={15} aria-hidden="true" />
          <span>{t.actions.save}</span>
        </button>
      </div>

      <span class="v-divider" role="separator" aria-orientation="vertical"></span>

      <button
        type="button"
        class="icon-btn close-btn"
        title={`${t.actions.close} (Esc)`}
        aria-label={t.actions.close}
        onclick={closeEditor}
      >
        <X size={16} aria-hidden="true" />
      </button>
    </div>
  </header>

  {#if reading}
    {@const sessionId = activeReadSession}
    {#key sessionId}
      <ReadPanel
        snapshot={captureRecognitionSnapshot}
        close={closeReadPanel}
        cover={(rows, frame) => coverBlocks(rows, frame, sessionId)}
      />
    {/key}
  {/if}

  <!-- Editor Canvas Area -->
  <div class="canvas-viewport" use:zoomGestures bind:clientWidth={viewportWidth} bind:clientHeight={viewportHeight}>
    {#if loadError}
      <div class="load-error animate-fade">
        <p>{t.toasts.loadFailed}</p>
        <p class="detail">{loadError}</p>
        <button class="btn-primary" onclick={closeEditor}>{t.actions.dismiss}</button>
      </div>
    {:else if imageSrc}
      <div class="appearance-frame" style="width:{layout.width * viewScale}px;height:{layout.height * viewScale}px;background:{previewAppearance.enabled ? appearanceBackground(previewAppearance) : 'transparent'}">
      <div class="canvas-frame" class:decorated={previewAppearance.enabled}
        style="width:{viewRect.width * viewScale}px;height:{viewRect.height * viewScale}px;left:{layout.x * viewScale}px;top:{layout.y * viewScale}px;border-radius:{previewAppearance.enabled ? layout.radius * viewScale : 4}px;{previewAppearance.enabled ? `box-shadow: 0 ${layout.shadow * viewScale / 4}px ${layout.shadow * viewScale}px rgba(0,0,0,.4)` : ''}">
      <div
        class="canvas-container"
        style="width:{canvasW}px;height:{canvasH}px;left:{-viewRect.x * viewScale}px;top:{-viewRect.y * viewScale}px;transform:scale({viewScale})"
        oncontextmenu={(e) => e.preventDefault()}
        role="img"
      >
        <svg
          bind:this={svgEl}
          class="canvas tool-{$tool}"
          width={canvasW}
          height={canvasH}
          viewBox="0 0 {canvasW} {canvasH}"
          onpointerdown={onPointerDown}
          onpointermove={onPointerMove}
          onpointerup={onPointerUp}
          onpointercancel={cancelDrag}
          onpointerleave={() => { loupeVisible = false; eraserBadge = null; }}
          role="img"
          aria-label={t.editor.canvasLabel}
        >
          <defs>
            <filter id="pixel-blur" x="0" y="0" width="100%" height="100%">
              <feGaussianBlur stdDeviation="8" />
            </filter>
            {#each patternedRedactions as r (r.id)}
              {@const pat = r.redactPattern ?? "solid"}
              {@const pal = redactPalette(r.color)}
              {#if pat === "stripes" || pat === "crosshatch"}
                <pattern id="redact-pat-{r.id}" width="12" height="12" patternUnits="userSpaceOnUse" patternTransform="rotate(45)">
                  <rect width="12" height="12" fill={pal.base} />
                  <rect x="0" y="0" width="4" height="12" fill={pal.stripe} />
                  {#if pat === "crosshatch"}
                    <rect x="0" y="0" width="12" height="4" fill={pal.stripe} />
                  {/if}
                </pattern>
              {:else if pat === "mosaic"}
                <pattern id="redact-pat-{r.id}" width="32" height="32" patternUnits="userSpaceOnUse">
                  <rect width="32" height="32" fill={pal.base} />
                  {#each [0, 1, 2, 3] as row}
                    {#each [0, 1, 2, 3] as col}
                      <rect
                        x={col * 8}
                        y={row * 8}
                        width="8"
                        height="8"
                        fill={mosaicTileColor(r.id, col, row, pal.mosaicShades)}
                      />
                    {/each}
                  {/each}
                </pattern>
              {/if}
            {/each}
          </defs>

          <!-- Captured Base Image -->
          <image class="bg-base-image" href={imageSrc} width={canvasW} height={canvasH} />

          <!-- Rendered Annotations -->
          {#each $elements as el (el.id)}
            {#if el.kind === "text"}
              {@const { foW, foH } = textFrame(el)}
              <foreignObject
                data-el-id={el.id}
                x={el.x}
                y={el.y}
                width={foW}
                height={foH}
                overflow="visible"
                pointer-events={el.id === $editingId ? "all" : "none"}
              >
                <div xmlns="http://www.w3.org/1999/xhtml" style="position: relative; width: 100%; height: 100%; overflow: visible;">
                  <TextMarker
                    element={el}
                    editing={el.id === $editingId}
                    oninputtext={(t) => {
                      setText(el.id, t);
                    }}
                    oncommit={() => {
                      commitText();
                      if ($tool === "text") setTool("select");
                    }}
                    onMeasure={({ width, height }) => {
                      if (textWidths[el.id] !== width) {
                        const nextW = { ...textWidths };
                        nextW[el.id] = width;
                        textWidths = nextW;
                      }
                      if (textHeights[el.id] !== height) textHeights[el.id] = height;
                    }}
                  />
                </div>
              </foreignObject>
            {:else if el.kind === "step"}
              {@const badge = stepBadgeAppearance(el)}
              <g data-el-id={el.id} transform="translate({el.x}, {el.y})">
                <circle
                  r={badge.r}
                  fill={el.color}
                  stroke={badge.ring}
                  stroke-width={badge.strokeWidth}
                />
                <text
                  class="step-digit"
                  x="0"
                  y={badge.textY}
                  text-anchor="middle"
                  dominant-baseline="alphabetic"
                  fill={badge.glyph}
                  font-size={badge.fontSize}
                  font-weight="700"
                  font-family={TEXT_FONT_FAMILY}
                  style="line-height:1;font-variant-numeric:lining-nums tabular-nums"
                  >{el.stepNumber}</text
                >
              </g>
            {:else if el.kind === "arrow"}
              {@const shaft = arrowShaftEnd(el)}
              <line
                data-el-id={el.id}
                x1={el.x1}
                y1={el.y1}
                x2={shaft.x}
                y2={shaft.y}
                stroke={el.color}
                stroke-width={el.size}
                stroke-linecap="round"
              />
              <polygon data-el-id={el.id} points={arrowHeadPoints(el)} fill={el.color} />
            {:else if el.kind === "ellipse"}
              <ellipse
                data-el-id={el.id}
                cx={el.x + el.width / 2}
                cy={el.y + el.height / 2}
                rx={Math.max(0.5, el.width / 2)}
                ry={Math.max(0.5, el.height / 2)}
                stroke={el.color}
                stroke-width={el.size}
                fill="none"
              />
            {:else if el.kind === "rectangle"}
              <rect
                data-el-id={el.id}
                x={el.x}
                y={el.y}
                width={el.width}
                height={el.height}
                stroke={el.color}
                stroke-width={el.size}
                fill="none"
                rx={4}
              />
            {:else if el.kind === "blur"}
              <g class="blur-group" clip-path="url(#clip-{el.id})">
                <clipPath id="clip-{el.id}">
                  <rect x={el.x} y={el.y} width={el.width} height={el.height} rx={4} />
                </clipPath>
                <svg
                  x={el.x}
                  y={el.y}
                  width={Math.max(1, el.width)}
                  height={Math.max(1, el.height)}
                  viewBox="{el.x} {el.y} {Math.max(1, el.width)} {Math.max(1, el.height)}"
                >
                  <g filter="url(#pixel-blur)">
                    <image href={imageSrc} width={canvasW} height={canvasH} />
                    {#each redactionElements as redact (redact.id)}
                      <rect
                        x={redact.x}
                        y={redact.y}
                        width={redact.width}
                        height={redact.height}
                        fill={normalizeOpaqueColor(redact.color)}
                        opacity="1"
                      />
                    {/each}
                  </g>
                  {#each redactionsBeforeBlur(el) as redact (redact.id)}
                    <rect
                      x={redact.x}
                      y={redact.y}
                      width={redact.width}
                      height={redact.height}
                      fill={redactSvgFill(redact)}
                      fill-opacity="1"
                      opacity="1"
                    />
                  {/each}
                </svg>
              </g>
              <rect
                data-el-id={el.id}
                x={el.x}
                y={el.y}
                width={el.width}
                height={el.height}
                stroke="rgba(255, 255, 255, 0.4)"
                stroke-width="1.5"
                stroke-dasharray="4 4"
                fill="none"
                rx={4}
              />
            {:else if el.kind === "redact"}
              <rect
                data-el-id={el.id}
                x={el.x}
                y={el.y}
                width={el.width}
                height={el.height}
                fill={redactSvgFill(el as RedactionElement)}
                fill-opacity="1"
                opacity="1"
              />
            {:else if el.kind === "pen"}
              <path
                data-el-id={el.id}
                d={smoothPathD(drawableStrokePoints(el.points))}
                stroke={el.color}
                stroke-width={el.size}
                stroke-linecap="round"
                stroke-linejoin="round"
                fill="none"
              />
            {:else if el.kind === "highlight"}
              <path
                data-el-id={el.id}
                d={smoothPathD(drawableStrokePoints(el.points))}
                stroke={el.color}
                stroke-width={el.size}
                stroke-linecap="round"
                stroke-linejoin="round"
                opacity={0.5}
                fill="none"
              />
            {:else if el.kind === "penArrow"}
              {@const head = penArrowHead(el)}
              {@const pts = drawableStrokePoints(head ? head.points : el.points)}
              <path
                data-el-id={el.id}
                d={smoothPathD(pts)}
                stroke={el.color}
                stroke-width={el.size}
                stroke-linecap="round"
                stroke-linejoin="round"
                fill="none"
              />
              {#if head}
                <polygon data-el-id={el.id} points={head.headPoints} fill={el.color} />
              {/if}
            {/if}
          {/each}

          <!-- Shape selection box only. Text chrome is HTML so the dashed
               frame, handles, and delete share one box (incl. while editing). -->
          {#if chromeBox && selected && selected.kind !== "text" && !isCompactInk(selected)}
            <rect
              class="selection-box"
              x={chromeBox.x}
              y={chromeBox.y}
              width={chromeBox.width}
              height={chromeBox.height}
            />
          {/if}
        </svg>

        {#if textChrome}
          <div
            class="text-chrome"
            style="left:{textChrome.x}px;top:{textChrome.y}px;width:{textChrome.width}px;height:{textChrome.height}px"
          >
            {#each cornerHandles({ x: 0, y: 0, width: textChrome.width, height: textChrome.height }) as h (h.handle)}
              <div
                class="handle-html {h.handle}"
                role="button"
                tabindex="-1"
                style="left:{h.x - HANDLE_R / 2}px;top:{h.y - HANDLE_R / 2}px;width:{HANDLE_R}px;height:{HANDLE_R}px"
                onpointerdown={(e) => onHandlePointerDown(e, h.handle)}
                onpointermove={onPointerMove}
                onpointerup={onPointerUp}
              ></div>
            {/each}
            <button
              class="el-delete"
              title={t.editor.deleteHint}
              onpointerdown={(e) => e.stopPropagation()}
              onclick={() => {
                const id = textChrome.id;
                remove(id);
                purgeTextHeight(id);
                endTextEdit();
                select(null);
              }}
            >
              <X size={10} strokeWidth={2.5} />
            </button>
          </div>
        {/if}

        {#if handles.length > 0 && !textChrome}
          {#each handles as h (h.handle)}
            <div
              class="handle-html {h.handle}"
              role="button"
              tabindex="-1"
              style="left:{h.x - HANDLE_R / 2}px;top:{h.y - HANDLE_R / 2}px;width:{HANDLE_R}px;height:{HANDLE_R}px"
              onpointerdown={(e) => onHandlePointerDown(e, h.handle)}
              onpointermove={onPointerMove}
              onpointerup={onPointerUp}
            ></div>
          {/each}
        {/if}

        {#if $tool === "eraser" && eraserBadge}
          <svg
            class="eraser-badge"
            style="left:{eraserBadge.x - 10}px;top:{eraserBadge.y - 10}px"
            width="20"
            height="20"
            viewBox="0 0 20 20"
            aria-hidden="true"
          >
            <path d="M17.6,10.2 L13.6,3.3 L2.4,9.8 L6.4,16.7 Z" fill="#f8fafc" stroke="#cbd5e1" stroke-width="1" />
            <path d="M17.6,10.2 L13.6,3.3 L9.1,5.9 L13.1,12.8 Z" fill="#f472b6" />
          </svg>
        {/if}
        <!-- Selection delete affordance: click to remove the selected marker -->
        {#if chromeBox && selected && selected.kind !== "text" && !isCompactInk(selected)}
          {@const del = deleteButtonPosition(chromeBox, { w: canvasW, h: canvasH })}
          <button
            class="el-delete"
            style="left:{del.left}px;top:{del.top}px"
            title={t.editor.deleteHint}
            onpointerdown={(e) => e.stopPropagation()}
            onclick={() => {
              if (selected) {
                const id = selected.id;
                remove(id);
                purgeTextHeight(id);
                select(null);
              }
            }}
          >
            <X size={10} strokeWidth={2.5} />
          </button>
        {/if}

        {#if cropDraft}
          <div class="crop-dim" style="left:0;top:0;width:100%;height:{cropDraft.y}px"></div>
          <div class="crop-dim" style="left:0;top:{cropDraft.y + cropDraft.height}px;width:100%;bottom:0"></div>
          <div class="crop-dim" style="left:0;top:{cropDraft.y}px;width:{cropDraft.x}px;height:{cropDraft.height}px"></div>
          <div class="crop-dim" style="left:{cropDraft.x + cropDraft.width}px;top:{cropDraft.y}px;right:0;height:{cropDraft.height}px"></div>
          <div
            class="crop-frame"
            style="left:{cropDraft.x}px;top:{cropDraft.y}px;width:{cropDraft.width}px;height:{cropDraft.height}px"
          ></div>
          {#each cornerHandles(cropDraft) as h (h.handle)}
            <div
              class="crop-handle"
              style="left:{h.x - HANDLE_R / 2}px;top:{h.y - HANDLE_R / 2}px;width:{HANDLE_R}px;height:{HANDLE_R}px"
            ></div>
          {/each}
        {/if}
      </div>
      </div>
      </div>
    {/if}
  </div>

  {#if cropDraft}
    <div class="crop-bar">
      <button class="tb-btn" onclick={cancelCrop}>{t.editor.cropCancel}</button>
      <button class="tb-btn" onclick={() => (cropDraft = fullImage)}>{t.editor.cropReset}</button>
      <button class="tb-btn primary" onclick={applyCrop}>{t.editor.cropApply}</button>
    </div>
  {/if}

  {#if showAppearance}
    <AppearancePanel value={appearance} lang={$lang} onchange={updateAppearance} onerror={(message) => showToast(message, "err")} />
  {/if}

  <!-- Toast Notification Popup -->
  {#if toast}
    <Toast message={toast.message} kind={toast.kind} onexpire={() => (toast = null)} />
  {/if}

  <!-- Sleek Fully Responsive & Collapsible Floating Toolbar -->
  <EditorToolbar
    tool={$tool}
    color={activeColor}
    strokeSize={$strokeSize}
    canUndo={$canUndo}
    canRedo={$canRedo}
    collapsed={isCollapsed}
    showColors={showColors}
    showSizes={showSizes}
    sizeControl={sizeControl}
    sizeTool={sizeTool}
    redactPattern={activeRedactPattern}
    showRedactPattern={redactMode}
    showRedactPatterns={showRedactPatterns}
    modKey={modKey}
    onselect={useTool}
    onpickcolor={(c) => { pickColor(c); showColors = false; }}
    onpicksize={(n) => { pickSize(n); showSizes = false; }}
    onpickredactpattern={(p) => { pickRedactPattern(p); showRedactPatterns = false; }}
    onundo={undo}
    onredo={redo}
    ontogglecolors={() => { showColors = !showColors; showSizes = false; showRedactPatterns = false; }}
    ontogglesizes={() => { showSizes = !showSizes; showColors = false; showRedactPatterns = false; }}
    ontoggleredactpatterns={() => { showRedactPatterns = !showRedactPatterns; showColors = false; showSizes = false; }}
    ontogglecollapsed={(v) => { isCollapsed = v; showColors = false; showSizes = false; showRedactPatterns = false; }}
  />

  <!-- Magnifying Eyedropper Loupe -->
  <EyedropperLoupe
    x={loupeClientPos.x}
    y={loupeClientPos.y}
    visible={loupeVisible && $tool === "eyedropper"}
    colorHex={loupeColorHex}
    pixels={loupePixels}
  />
</main>

<style>
  :global(html),
  :global(body) {
    margin: 0;
    padding: 0;
    background: transparent;
    overflow: hidden;
    width: 100vw;
    height: 100vh;
  }

  .editor-layout {
    position: relative;
    display: flex;
    flex-direction: column;
    width: 100vw;
    height: 100vh;
    background: transparent;
    overflow: hidden;
  }

  .editor-header {
    min-height: 44px;
    height: auto;
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 8px;
    padding: 6px 14px;
    background: rgba(18, 20, 29, 0.85);
    backdrop-filter: blur(14px);
    border-bottom: 1px solid rgba(255, 255, 255, 0.08);
    z-index: 20;
    flex-shrink: 0;
  }

  .brand {
    display: flex;
    align-items: center;
    gap: 8px;
    min-width: 0;
    flex-shrink: 0;
  }

  .app-logo {
    width: 22px;
    height: 22px;
    border-radius: 5px;
    object-fit: contain;
    filter: drop-shadow(0 2px 6px rgba(0, 0, 0, 0.4));
    flex-shrink: 0;
  }

  .title {
    font-size: 13px;
    font-weight: 600;
    color: #f8fafc;
    white-space: nowrap;
  }

  .dimensions {
    font-family: var(--font-mono, monospace);
    font-size: 11px;
    color: #94a3b8;
    background: rgba(255, 255, 255, 0.06);
    padding: 2px 6px;
    border-radius: 4px;
    white-space: nowrap;
  }

  .header-actions {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    justify-content: flex-end;
    gap: 4px;
    min-width: 0;
  }

  .action-group {
    display: inline-flex;
    align-items: center;
    gap: 4px;
    flex-shrink: 0;
  }

  .editor-header button:focus-visible {
    outline: 2px solid #818cf8;
    outline-offset: 2px;
  }

  .icon-btn {
    display: inline-flex;
    align-items: center;
    justify-content: center;
    min-inline-size: 28px;
    min-block-size: 28px;
    border-radius: 6px;
    background: transparent;
    color: #94a3b8;
    flex-shrink: 0;
  }

  @media (max-width: 810px) {
    .editor-header {
      padding: 6px 10px;
      gap: 6px;
    }
    .editor-header .dimensions,
    .editor-header .title {
      display: none;
    }
    .editor-header .header-actions,
    .editor-header .action-group {
      gap: 3px;
    }
    .editor-header .tb-btn.primary {
      padding: 0 9px;
    }
  }

  .icon-btn:hover {
    background: rgba(255, 255, 255, 0.1);
    color: #ffffff;
  }

  .canvas-viewport {
    flex: 1;
    display: flex;
    flex-direction: column;
    align-items: center;
    overflow: auto;
    padding: 32px 32px 140px 32px;
    background: radial-gradient(circle at center, rgba(21, 23, 34, 0.55) 0%, rgba(11, 12, 16, 0.28) 100%);
  }

  .appearance-frame {
    position: relative;
    margin: 0 auto;
    flex-shrink: 0;
    touch-action: none;
  }

  .canvas-frame {
    position: absolute;
    box-shadow: 0 16px 40px rgba(0, 0, 0, 0.7), 0 0 0 1px rgba(255, 255, 255, 0.1);
    border-radius: 4px;
    overflow: hidden;
    flex-shrink: 0;
  }

  .canvas-frame.decorated { box-shadow: none; }

  .canvas-container {
    position: absolute;
    transform-origin: top left;
  }

  /* The canvas below takes every crop gesture; this is only what it draws. */
  .crop-dim,
  .crop-frame,
  .crop-handle {
    position: absolute;
    pointer-events: none;
  }

  .crop-dim {
    background: rgba(0, 0, 0, 0.55);
  }

  .crop-frame {
    box-sizing: border-box;
    border: 1px solid #ffffff;
  }

  .crop-handle {
    background: #ffffff;
    border-radius: 2px;
    box-shadow: 0 0 0 1px rgba(0, 0, 0, 0.5);
  }

  .crop-bar {
    position: fixed;
    top: 64px;
    left: 50%;
    transform: translateX(-50%);
    z-index: 40;
    display: flex;
    gap: 6px;
    padding: 6px;
    border-radius: 10px;
    border: 1px solid rgba(255, 255, 255, 0.14);
    background: rgba(15, 16, 21, 0.94);
    white-space: nowrap;
  }

  .crop-bar .tb-btn {
    width: auto;
    padding: 0 10px;
  }

  .canvas {
    display: block;
    touch-action: none;
  }

  .step-digit {
    line-height: 1;
    font-variant-numeric: lining-nums tabular-nums;
  }

  .canvas.tool-select { cursor: default; }
  .canvas.tool-eraser { cursor: none; }
  .canvas:not(.tool-select):not(.tool-eraser) { cursor: crosshair; }

  .selection-box {
    stroke: #6366f1;
    stroke-width: 1.5;
    fill: none;
    stroke-dasharray: 4 4;
    pointer-events: none;
  }

  .text-chrome {
    position: absolute;
    pointer-events: none;
    z-index: 14;
    outline: 1.5px dashed #6366f1;
    outline-offset: 0;
  }

  .text-chrome .el-delete {
    left: 50%;
    top: 0;
    transform: translate(-50%, -50%);
  }

  .handle-html {
    position: absolute;
    background: #6366f1;
    border: 1.5px solid #ffffff;
    border-radius: 2px;
    pointer-events: auto;
    touch-action: none;
    z-index: 15;
    box-shadow: 0 1px 4px rgba(0, 0, 0, 0.4);
    cursor: nwse-resize;
  }

  .handle-html.ne,
  .handle-html.sw {
    cursor: nesw-resize;
  }

  .el-delete {
    position: absolute;
    width: 18px;
    height: 18px;
    display: inline-flex;
    align-items: center;
    justify-content: center;
    border-radius: 50%;
    background: #ef4444;
    color: #ffffff;
    border: 1.5px solid #ffffff;
    box-shadow: 0 2px 8px rgba(0, 0, 0, 0.5);
    z-index: 26;
    cursor: pointer;
    padding: 0;
  }

  .el-delete:hover {
    background: #dc2626;
  }

  .eraser-badge {
    position: absolute;
    pointer-events: none;
    z-index: 30;
    filter: drop-shadow(0 1px 2px rgba(0, 0, 0, 0.5));
  }

  /* Header-only button styles. The floating toolbar's full style set lives
   * in EditorToolbar.svelte; these copies stay scoped for the header row
   * (shared .tb-btn look, no global leakage). */
  .v-divider {
    width: 0;
    height: 16px;
    border-inline-start: 1px solid rgba(255, 255, 255, 0.16);
    margin: 0 2px;
    flex-shrink: 0;
  }

  .tb-btn {
    min-inline-size: 28px;
    min-block-size: 28px;
    padding: 0 6px;
    display: inline-flex;
    align-items: center;
    justify-content: center;
    border-radius: 6px;
    background: transparent;
    color: #cbd5e1;
    font-size: 12px;
    font-weight: 600;
    flex-shrink: 0;
    white-space: nowrap;
  }

  .tb-btn.icon-only {
    padding: 0 4px;
  }

  .tb-btn.text-btn {
    min-inline-size: 40px;
    padding: 0 7px;
  }

  .tb-btn.zoom-btn {
    font-variant-numeric: tabular-nums;
  }

  .tb-btn[aria-disabled="true"] {
    opacity: 0.45;
    cursor: not-allowed;
  }

  .tb-btn:hover {
    background: rgba(255, 255, 255, 0.12);
    color: #ffffff;
  }

  .tb-btn.accent {
    background: rgba(255, 255, 255, 0.06);
    border: 1px solid rgba(255, 255, 255, 0.1);
  }
  .tb-btn.accent:hover {
    background: rgba(255, 255, 255, 0.15);
  }

  .tb-btn.primary {
    padding: 0 12px;
    display: inline-flex;
    align-items: center;
    gap: 6px;
    background: var(--accent-gradient, linear-gradient(135deg, #6366f1, #a855f7));
    color: #ffffff;
    box-shadow: 0 4px 12px rgba(99, 102, 241, 0.35);
  }

  .tb-btn.primary:hover {
    filter: brightness(1.1);
  }

  @media (pointer: coarse) {
    .editor-header .tb-btn,
    .editor-header .icon-btn {
      min-inline-size: 40px;
      min-block-size: 40px;
    }
  }
</style>
