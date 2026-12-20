<script lang="ts">
  import { onMount } from "svelte";
  import { invoke } from "@tauri-apps/api/core";
  import type { Rect } from "$lib/editor/elements";
  import { isWindowsUserAgent } from "$lib/hotkeyOptions";
  import { lang } from "$lib/i18n";
  import {
    clampNormalizedRect,
    evaluateTranslationSelection,
    formatted,
    isSafeCssColor,
    sensitive,
    uniqueMatches,
    type Block,
    type Format,
    type MatchKind,
    type RecognitionSnapshot,
  } from "$lib/editor/recognition";

  const copyLabels = {
    en: {
      title: "Read text and QR codes",
      close: "Close (Esc)",
      closeLabel: "Close OCR panel",
      loading: "Reading…",
      noResults: "No text or QR codes found.",
      copied: "Copied",
      copiedEmail: "Email copied",
      copiedUrl: "URL copied (not opened)",
      copiedColor: "Color copied",
      copiedForTranslation: "Selection copied locally for translation",
      format: "Format",
      text: "Text",
      code: "Code",
      table: "Table · TSV",
      copyAll: "Copy all",
      copyLine: "Copy",
      copyLineLabel: "Copy line",
      outputLabel: "Recognized text output",
      previewAlt: "Preview of recognized image region",
      previewLabel: "Recognized image preview",
      boxHint: "Click to copy text",
      reviewWarning: "Review each line before redacting. OCR can miss private information.",
      redactLine: "Select line for redaction",
      redactSelected: "Redact selected lines",
      detectedMatches: "Detected items in line",
      email: "Email",
      url: "URL",
      color: "Color",
      copyItem: "Copy",
      translateSection: "Translation",
      translateHintMac: "Select text, then right-click → Translate (macOS built-in). Your translator controls how the text is processed.",
      translateHintWin: "Select text to copy locally for your translator. Your translator controls how the text is processed.",
      copyForTranslation: "Copy for translation",
      selectFirst: "Select text in the output box or line list first.",
      blockedQr: "QR content is kept local and is never sent for translation.",
      blockedUrl: "Selections containing URLs are kept local and are never sent for translation.",
      linesLabel: "Recognized lines",
    },
    vi: {
      title: "Đọc chữ và mã QR",
      close: "Đóng (Esc)",
      closeLabel: "Đóng bảng OCR",
      loading: "Đang đọc…",
      noResults: "Không tìm thấy chữ hoặc QR.",
      copied: "Đã sao chép",
      copiedEmail: "Đã sao chép email",
      copiedUrl: "Đã sao chép URL (không tự mở)",
      copiedColor: "Đã sao chép mã màu",
      copiedForTranslation: "Đã sao chép đoạn chọn cục bộ để dịch",
      format: "Định dạng",
      text: "Chữ",
      code: "Code",
      table: "Bảng · TSV",
      copyAll: "Sao chép tất cả",
      copyLine: "Sao chép",
      copyLineLabel: "Sao chép dòng",
      outputLabel: "Văn bản nhận dạng",
      previewAlt: "Bản xem trước vùng ảnh đã nhận dạng",
      previewLabel: "Bản xem trước ảnh nhận dạng",
      boxHint: "Bấm để sao chép chữ",
      reviewWarning: "Kiểm tra từng dòng trước khi che. OCR có thể bỏ sót thông tin.",
      redactLine: "Chọn dòng để che",
      redactSelected: "Che các dòng đã chọn",
      detectedMatches: "Mục phát hiện trong dòng",
      email: "Email",
      url: "URL",
      color: "Màu",
      copyItem: "Sao chép",
      translateSection: "Dịch văn bản",
      translateHintMac: "Chọn đoạn chữ rồi nhấp chuột phải → Dịch (macOS). Công cụ dịch quyết định cách xử lý văn bản.",
      translateHintWin: "Chọn đoạn chữ để sao chép cục bộ sang công cụ dịch của bạn. Công cụ dịch quyết định cách xử lý văn bản.",
      copyForTranslation: "Sao chép để dịch",
      selectFirst: "Hãy chọn một đoạn chữ trong ô văn bản hoặc danh sách dòng trước.",
      blockedQr: "Nội dung mã QR chỉ giữ cục bộ và không bao giờ gửi để dịch.",
      blockedUrl: "Đoạn chọn chứa URL chỉ giữ cục bộ và không bao giờ gửi để dịch.",
      linesLabel: "Các dòng nhận dạng",
    },
  } as const;

  let {
    snapshot,
    close,
    cover,
  }: {
    snapshot: () => Promise<RecognitionSnapshot>;
    close: () => void;
    cover: (rows: Block[], frame: Rect) => void;
  } = $props();

  const ui = $derived(copyLabels[$lang]);
  const isWindows = $derived(typeof navigator !== "undefined" && isWindowsUserAgent(navigator.userAgent));

  let blocks = $state<Block[]>([]);
  let selected = $state<number[]>([]);
  let busy = $state(true);
  let info = $state("");
  let mode = $state<Format>("text");
  let image = $state("");
  let current = $state(-1);
  let output = $state("");
  let capturedFrame = $state<Rect | null>(null);
  let applying = $state(false);
  let selection = $state<{ text: string; fromQr: boolean }>({ text: "", fromQr: false });

  $effect(() => {
    output = formatted(blocks, mode);
  });

  const translationState = $derived(
    evaluateTranslationSelection(selection.text, blocks, selection.fromQr),
  );

  let dialog = $state<HTMLDialogElement | undefined>();
  let outputEl = $state<HTMLTextAreaElement | undefined>();
  let translateBtnEl = $state<HTMLButtonElement | undefined>();
  let closeNotified = false;
  let objectUrl = "";

  function clearTransientState() {
    blocks = [];
    selected = [];
    output = "";
    image = "";
    capturedFrame = null;
    current = -1;
    selection = { text: "", fromQr: false };
    info = "";
  }

  function finishClose() {
    if (closeNotified) return;
    closeNotified = true;
    clearTransientState();
    close();
  }

  function requestClose() {
    if (closeNotified) return;
    if (dialog?.open) {
      dialog.close();
      if (!closeNotified) finishClose();
    } else {
      finishClose();
    }
  }

  function isNodeInQr(node: Node | null): boolean {
    if (!node) return false;
    const el = node.nodeType === Node.ELEMENT_NODE ? (node as Element) : node.parentElement;
    return Boolean(el?.closest('[data-ocr-qr="true"]'));
  }

  function rangeTouchesQr(sel: Selection): boolean {
    if (!dialog || sel.rangeCount === 0) return false;
    const range = sel.getRangeAt(0);
    if (typeof range.intersectsNode !== "function") return false;
    const qrNodes = dialog.querySelectorAll('[data-ocr-qr="true"]');
    for (const node of qrNodes) {
      try {
        if (range.intersectsNode(node)) return true;
      } catch {
        // ignore detached nodes
      }
    }
    return false;
  }

  function readLiveSelection(): { text: string; fromQr: boolean } {
    if (outputEl && document.activeElement === outputEl) {
      const start = outputEl.selectionStart ?? 0;
      const end = outputEl.selectionEnd ?? 0;
      return {
        text: end > start ? outputEl.value.slice(start, end) : "",
        fromQr: false,
      };
    }
    const sel = window.getSelection();
    if (!sel || sel.isCollapsed || sel.rangeCount === 0 || !dialog) {
      return { text: "", fromQr: false };
    }
    const anchor = sel.anchorNode;
    const focus = sel.focusNode;
    const inside = (anchor != null && dialog.contains(anchor)) || (focus != null && dialog.contains(focus));
    if (!inside) return { text: "", fromQr: false };
    return {
      text: sel.toString(),
      fromQr: isNodeInQr(anchor) || isNodeInQr(focus) || rangeTouchesQr(sel),
    };
  }

  function syncSelection(preserveForTranslateButton = false) {
    if (preserveForTranslateButton && translateBtnEl && document.activeElement === translateBtnEl) {
      return;
    }
    const live = readLiveSelection();
    if (live.text) {
      selection = live;
      return;
    }
    if (preserveForTranslateButton && outputEl) {
      const start = outputEl.selectionStart ?? 0;
      const end = outputEl.selectionEnd ?? 0;
      if (end > start) {
        selection = { text: outputEl.value.slice(start, end), fromQr: false };
        return;
      }
    }
    selection = { text: "", fromQr: false };
  }

  function syncTextareaSelection() {
    if (!outputEl) return;
    const start = outputEl.selectionStart ?? 0;
    const end = outputEl.selectionEnd ?? 0;
    selection = {
      text: end > start ? outputEl.value.slice(start, end) : "",
      fromQr: false,
    };
  }

  function onSelectionChange() {
    syncSelection(true);
  }

  onMount(() => {
    if (dialog && !dialog.open) {
      dialog.showModal();
    }
    document.addEventListener("selectionchange", onSelectionChange);
    let active = true;
    snapshot()
      .then(async (snap) => {
        if (!active) return;
        capturedFrame = snap.frame;
        objectUrl = URL.createObjectURL(new Blob([new Uint8Array(snap.bytes)], { type: "image/png" }));
        image = objectUrl;
        const rows = await invoke<Block[]>("cmd_recognize", { bytes: Array.from(snap.bytes) });
        if (!active) return;
        blocks = rows;
        selected = rows.flatMap((b, i) => (sensitive(b) ? [i] : []));
        if (!rows.length) info = ui.noResults;
      })
      .catch((e) => {
        if (active) info = String(e);
      })
      .finally(() => {
        if (active) busy = false;
      });
    return () => {
      active = false;
      document.removeEventListener("selectionchange", onSelectionChange);
      if (objectUrl) {
        URL.revokeObjectURL(objectUrl);
        objectUrl = "";
      }
      clearTransientState();
    };
  });

  function kindLabel(kind: MatchKind): string {
    if (kind === "email") return ui.email;
    if (kind === "url") return ui.url;
    return ui.color;
  }

  function matchCopiedLabel(kind: MatchKind): string {
    if (kind === "email") return ui.copiedEmail;
    if (kind === "url") return ui.copiedUrl;
    return ui.copiedColor;
  }

  async function copy(text: string, doneMessage?: string) {
    try {
      await invoke("cmd_write_text", { text });
      info = doneMessage ?? ui.copied;
    } catch (e) {
      info = String(e);
    }
  }

  async function handleTranslationHandoff() {
    const live = readLiveSelection();
    const candidate = live.text ? live : selection;
    const verdict = evaluateTranslationSelection(candidate.text, blocks, candidate.fromQr);
    if (!verdict.ok) {
      info =
        verdict.reason === "qr"
          ? ui.blockedQr
          : verdict.reason === "url"
            ? ui.blockedUrl
            : ui.selectFirst;
      return;
    }
    await copy(verdict.text, ui.copiedForTranslation);
  }

  function toggle(i: number) {
    selected = selected.includes(i) ? selected.filter((n) => n !== i) : [...selected, i];
  }

  function applyRedaction() {
    if (applying || closeNotified || !capturedFrame || !selected.length) return;
    const chosen = selected.map((i) => blocks[i]).filter((b): b is Block => b != null);
    if (!chosen.length) return;
    applying = true;
    const frame = capturedFrame;
    closeNotified = true;
    cover(chosen, frame);
    clearTransientState();
  }
</script>

<dialog
  bind:this={dialog}
  aria-labelledby="read-panel-title"
  onclose={finishClose}
>
  <header class="panel-header">
    <h1 id="read-panel-title">{ui.title}</h1>
    <span class="status-text" role="status" aria-live="polite">{busy ? ui.loading : info}</span>
    <button type="button" class="close-btn" aria-label={ui.closeLabel} onclick={requestClose}>
      {ui.close}
    </button>
  </header>

  <div class="split">
    <div class="preview" role="region" aria-label={ui.previewLabel}>
      {#if image}
        <div class="image">
          <img src={image} alt={ui.previewAlt} />
          {#each blocks as b, i (i)}
            {@const rect = clampNormalizedRect(b)}
            {#if rect}
              <button
                type="button"
                class="box"
                class:active={current === i}
                class:marked={selected.includes(i)}
                title={`${b.qr ? "QR · " : ""}${b.text} — ${ui.boxHint}`}
                aria-label={`${b.qr ? "QR: " : ""}${b.text} — ${ui.boxHint}`}
                style:left="{rect.x * 100}%"
                style:top="{rect.y * 100}%"
                style:width="{rect.width * 100}%"
                style:height="{rect.height * 100}%"
                onfocus={() => (current = i)}
                onpointerenter={() => (current = i)}
                onclick={() => copy(b.text)}
              ></button>
            {/if}
          {/each}
        </div>
      {/if}
    </div>

    <section class="panel-controls">
      <div class="toolbar-row">
        <label class="visually-hidden" for="read-panel-mode">{ui.format}</label>
        <select id="read-panel-mode" bind:value={mode}>
          <option value="text">{ui.text}</option>
          <option value="code">{ui.code}</option>
          <option value="table">{ui.table}</option>
        </select>
        <button type="button" disabled={!output} onclick={() => copy(output)}>{ui.copyAll}</button>
      </div>

      <label class="visually-hidden" for="read-panel-output">{ui.outputLabel}</label>
      <textarea
        id="read-panel-output"
        bind:this={outputEl}
        bind:value={output}
        spellcheck="false"
        onselect={syncTextareaSelection}
        onkeyup={syncTextareaSelection}
        onmouseup={syncTextareaSelection}
        oninput={syncTextareaSelection}
      ></textarea>

      <div class="translate-bar" role="group" aria-label={ui.translateSection}>
        <p class="translate-hint">
          {isWindows ? ui.translateHintWin : ui.translateHintMac}
        </p>
        <button
          bind:this={translateBtnEl}
          type="button"
          class="translate-btn"
          aria-disabled={!translationState.ok ? "true" : undefined}
          onpointerdown={(e) => {
            if (e.button === 0) e.preventDefault();
          }}
          onclick={handleTranslationHandoff}
        >
          {ui.copyForTranslation}
        </button>
      </div>

      <p id="read-panel-warning" class="warning-text">{ui.reviewWarning}</p>

      <div class="lines" role="region" aria-label={ui.linesLabel}>
        {#each blocks as b, i (i)}
          {@const matches = uniqueMatches(b.text)}
          <div
            class="line-row"
            class:highlight={i === current}
            role="group"
            aria-label={`${b.qr ? "QR: " : ""}${b.text}`}
            onpointerenter={() => (current = i)}
          >
            <div class="line-main">
              <label class="check-label">
                <input
                  type="checkbox"
                  checked={selected.includes(i)}
                  aria-label={`${ui.redactLine}: ${b.qr ? "QR · " : ""}${b.text}`}
                  onchange={() => toggle(i)}
                />
              </label>
              <div class="line-content">
                <div class="line-head">
                  {#if b.qr}
                    <span class="qr-badge" data-ocr-qr="true">QR</span>
                  {/if}
                  <span
                    class="line-text"
                    data-ocr-qr={b.qr ? "true" : undefined}
                    onfocusin={() => (current = i)}
                  >{b.text}</span>
                </div>
                {#if matches.length > 0}
                  <div class="matches" role="group" aria-label={ui.detectedMatches}>
                    {#each matches as m (`${m.kind}:${m.value}`)}
                      <button
                        type="button"
                        class="match-chip match-{m.kind}"
                        title={`${ui.copyItem} ${kindLabel(m.kind)}: ${m.value}`}
                        aria-label={`${ui.copyItem} ${kindLabel(m.kind)}: ${m.value}`}
                        onclick={() => copy(m.value, matchCopiedLabel(m.kind))}
                      >
                        {#if m.kind === "color" && isSafeCssColor(m.value)}
                          <span class="color-swatch" style:background-color={m.value} aria-hidden="true"></span>
                        {/if}
                        <span class="match-kind">{kindLabel(m.kind)}</span>
                        <span class="match-value">{m.value}</span>
                      </button>
                    {/each}
                  </div>
                {/if}
              </div>
              <button
                type="button"
                class="copy-line-btn"
                title={`${ui.copyLineLabel}: ${b.text}`}
                aria-label={`${ui.copyLineLabel}: ${b.text}`}
                onfocus={() => (current = i)}
                onclick={() => copy(b.text)}
              >{ui.copyLine}</button>
            </div>
          </div>
        {/each}
      </div>

      <button
        type="button"
        class="btn-primary redact-btn"
        aria-describedby="read-panel-warning"
        disabled={!selected.length || applying}
        onclick={applyRedaction}
      >
        {ui.redactSelected} ({selected.length})
      </button>
    </section>
  </div>
</dialog>

<style>
  dialog {
    width: min(96vw, 1150px);
    height: min(92vh, 900px);
    max-width: calc(100vw - 16px);
    max-height: calc(100vh - 16px);
    margin: auto;
    background: #191c25;
    color: #f8fafc;
    border: 1px solid rgba(255, 255, 255, 0.2);
    border-radius: 16px;
    padding: 14px;
    font-size: 13px;
    box-sizing: border-box;
    container: read-panel / inline-size;
  }

  dialog[open] {
    display: flex;
    flex-direction: column;
    gap: 12px;
  }

  dialog:modal {
    overscroll-behavior: contain;
  }

  dialog::backdrop {
    background: rgba(13, 17, 25, 0.7);
    overflow: hidden;
    overscroll-behavior: contain;
  }

  .visually-hidden:where(:not(:focus-within, :active)) {
    position: absolute;
    clip-path: inset(50%);
    overflow: hidden;
    width: 1px;
    height: 1px;
    margin: -1px;
    padding: 0;
    border: 0;
    white-space: nowrap;
  }

  .panel-header {
    display: flex;
    flex-wrap: wrap;
    gap: 8px 12px;
    align-items: center;
    justify-content: space-between;
    flex-shrink: 0;
  }

  .panel-header h1 {
    margin: 0;
    font-size: 14px;
    font-weight: 700;
    line-height: 1.3;
    text-wrap: balance;
  }

  .status-text {
    flex: 1 1 140px;
    min-inline-size: 0;
    color: #cbd5e1;
    font-size: 12px;
    overflow-wrap: break-word;
    user-select: text;
    -webkit-user-select: text;
  }

  .close-btn {
    white-space: nowrap;
    flex-shrink: 0;
  }

  .split {
    flex: 1;
    min-height: 0;
    display: grid;
    grid-template-columns: minmax(0, 1.15fr) minmax(280px, 0.85fr);
    gap: 14px;
  }

  .preview {
    min-height: 0;
    min-width: 0;
    overflow: auto;
    border-radius: 10px;
    background: rgba(11, 13, 19, 0.65);
    border: 1px solid rgba(255, 255, 255, 0.08);
    padding: 8px;
  }

  .image {
    position: relative;
    width: 100%;
    max-width: 100%;
    line-height: 0;
  }

  .image img {
    display: block;
    width: 100%;
    height: auto;
    max-inline-size: 100%;
  }

  .box {
    position: absolute;
    padding: 0;
    min-inline-size: 0;
    min-block-size: 0;
    border: 1px solid #4c92ff;
    background: rgba(76, 146, 255, 0.14);
    border-radius: 2px;
    cursor: pointer;
  }

  .marked {
    background: rgba(255, 114, 96, 0.27);
    border-color: #ff7260;
  }

  .box:hover,
  .active {
    background: rgba(70, 140, 255, 0.34);
  }

  .panel-controls {
    display: flex;
    flex-direction: column;
    min-height: 0;
    min-width: 0;
    gap: 8px;
  }

  .toolbar-row {
    display: flex;
    flex-wrap: wrap;
    gap: 8px;
    align-items: center;
    flex-shrink: 0;
  }

  textarea,
  select,
  button {
    background: rgba(255, 255, 255, 0.06);
    color: inherit;
    padding: 6px 10px;
    border: 1px solid rgba(255, 255, 255, 0.16);
    border-radius: 6px;
    min-block-size: 28px;
    font-family: inherit;
    font-size: 12px;
  }

  button:focus-visible,
  select:focus-visible,
  textarea:focus-visible,
  input:focus-visible,
  .box:focus-visible {
    outline: 2px solid #818cf8;
    outline-offset: 2px;
  }

  select {
    flex: 1 1 120px;
    min-inline-size: 0;
    background: #282d39;
  }

  button:disabled,
  button[aria-disabled="true"] {
    opacity: 0.52;
    cursor: not-allowed;
  }

  textarea {
    resize: vertical;
    flex: 0 0 auto;
    height: 112px;
    min-height: 68px;
    max-height: 36vh;
    font: 12px/1.5 var(--font-mono, monospace);
    user-select: text;
    -webkit-user-select: text;
    width: 100%;
    box-sizing: border-box;
  }

  .translate-bar {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 6px 10px;
    padding: 7px 9px;
    border-radius: 8px;
    background: rgba(255, 255, 255, 0.04);
    border: 1px solid rgba(255, 255, 255, 0.1);
    flex-shrink: 0;
  }

  .translate-hint {
    flex: 1 1 180px;
    margin: 0;
    color: #cbd5e1;
    font-size: 11px;
    line-height: 1.4;
    text-wrap: pretty;
    user-select: text;
    -webkit-user-select: text;
  }

  .translate-btn {
    flex-shrink: 0;
    white-space: nowrap;
  }

  .warning-text {
    color: #cbd5e1;
    font-size: 12px;
    line-height: 1.4;
    margin: 0;
    text-wrap: pretty;
    flex-shrink: 0;
    user-select: text;
    -webkit-user-select: text;
  }

  .lines {
    flex: 1 1 auto;
    min-height: 100px;
    overflow: auto;
    display: flex;
    flex-direction: column;
    gap: 6px;
    padding-right: 2px;
  }

  .line-row {
    border-radius: 8px;
    background: rgba(255, 255, 255, 0.04);
    border: 1px solid rgba(255, 255, 255, 0.08);
    padding: 6px;
  }

  .line-row.highlight {
    background: rgba(70, 140, 255, 0.18);
    border-color: rgba(129, 140, 248, 0.55);
  }

  .line-main {
    display: flex;
    align-items: flex-start;
    gap: 6px;
    min-width: 0;
  }

  .check-label {
    display: inline-flex;
    align-items: center;
    justify-content: center;
    min-inline-size: 24px;
    min-block-size: 24px;
    flex-shrink: 0;
    cursor: pointer;
  }

  .check-label input[type="checkbox"] {
    width: 15px;
    height: 15px;
    margin: 0;
    cursor: pointer;
  }

  .line-content {
    flex: 1 1 auto;
    min-width: 0;
    display: flex;
    flex-direction: column;
    gap: 5px;
  }

  .line-head {
    display: flex;
    align-items: baseline;
    flex-wrap: wrap;
    gap: 6px;
    min-width: 0;
  }

  .qr-badge {
    display: inline-block;
    padding: 1px 5px;
    border-radius: 4px;
    font-size: 10px;
    font-weight: 700;
    letter-spacing: 0.03em;
    background: rgba(245, 158, 11, 0.22);
    border: 1px solid rgba(245, 158, 11, 0.55);
    color: #fcd34d;
    flex-shrink: 0;
  }

  .line-text {
    flex: 1 1 120px;
    min-width: 0;
    user-select: text;
    -webkit-user-select: text;
    cursor: text;
    line-height: 1.45;
    overflow-wrap: anywhere;
    color: #f8fafc;
  }

  .copy-line-btn {
    flex-shrink: 0;
    padding: 4px 8px;
    font-size: 11px;
    min-inline-size: 44px;
    white-space: nowrap;
  }

  .matches {
    display: flex;
    flex-wrap: wrap;
    gap: 4px;
  }

  .match-chip {
    display: inline-flex;
    align-items: center;
    gap: 5px;
    padding: 3px 7px;
    min-block-size: 24px;
    max-inline-size: 100%;
    border-radius: 999px;
    font-size: 11px;
    background: rgba(99, 102, 241, 0.14);
    border: 1px solid rgba(129, 140, 248, 0.35);
    color: #e2e8f0;
  }

  .match-chip.match-url {
    background: rgba(6, 182, 212, 0.14);
    border-color: rgba(34, 211, 238, 0.35);
  }

  .match-chip.match-color {
    background: rgba(255, 255, 255, 0.08);
    border-color: rgba(255, 255, 255, 0.24);
  }

  .color-swatch {
    width: 11px;
    height: 11px;
    border-radius: 3px;
    border: 1px solid rgba(255, 255, 255, 0.45);
    flex-shrink: 0;
  }

  .match-kind {
    font-weight: 700;
    opacity: 0.85;
    flex-shrink: 0;
  }

  .match-value {
    overflow-wrap: anywhere;
    font-family: var(--font-mono, monospace);
    text-align: left;
  }

  .redact-btn {
    flex-shrink: 0;
    width: 100%;
    min-block-size: 34px;
    font-weight: 600;
    background: var(--accent-gradient, linear-gradient(135deg, #6366f1, #a855f7));
    border-color: transparent;
    color: #ffffff;
  }

  @container read-panel (inline-size <= 640px) {
    .split {
      grid-template-columns: minmax(0, 1fr);
      overflow: auto;
      align-content: start;
    }

    .preview {
      max-block-size: 36vh;
    }

    .panel-controls {
      overflow: visible;
    }

    .lines {
      min-height: 120px;
      max-block-size: 40vh;
    }
  }

  @media (pointer: coarse) {
    button,
    select,
    .check-label {
      min-block-size: 40px;
    }

    .check-label {
      min-inline-size: 40px;
    }
  }
</style>
