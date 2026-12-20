<script lang="ts">
  import { initLang, lang } from "$lib/i18n";
  import { overlayLabels } from "$lib/overlay/labels";
  import { onMount } from "svelte";
  import { invoke, convertFileSrc } from "@tauri-apps/api/core";
  import { listen, type UnlistenFn } from "@tauri-apps/api/event";
  import { getCurrentWindow } from "@tauri-apps/api/window";

  let labels = $derived(overlayLabels($lang));
  let src = $state("");
  let label = "";
  let opacity = $state(1);
  let through = $state(false);
  let error = $state("");
  let imageWidth = 1;
  let imageHeight = 1;
  let resizing = false;
  let initialX = 0;
  let initialWidth = 0;
  let dragOrigin: { x: number; y: number } | null = null;

  async function run(command: string, args: Record<string, unknown> = {}) {
    try { error = ""; return await invoke(command, { label, ...args }); }
    catch (e) { error = String(e); return undefined; }
  }

  async function setThrough() {
    const next = !through;
    try { await invoke("cmd_pin_click_through", { label, enabled: next }); through = next; }
    catch (e) { error = String(e); }
  }

  function resizeStart(e: PointerEvent) {
    e.preventDefault(); e.stopPropagation();
    resizing = true; initialX = e.screenX; initialWidth = window.innerWidth;
    (e.currentTarget as HTMLElement).setPointerCapture(e.pointerId);
  }
  function resizeMove(e: PointerEvent) {
    if (dragOrigin && Math.hypot(e.screenX - dragOrigin.x, e.screenY - dragOrigin.y) > 4) {
      dragOrigin = null; void run("cmd_pin_drag");
    }
    if (!resizing) return;
    const width = Math.max(40, Math.min(8192, initialWidth + e.screenX - initialX));
    const height = Math.max(40, Math.min(8192, width * imageHeight / imageWidth));
    void run("cmd_pin_resize", { width, height });
  }
  async function copy() {
    try {
      const path = await invoke<string>("cmd_pin_file");
      await invoke("cmd_copy_path", { path });
    } catch (e) { error = String(e); }
  }
  onMount(() => {
    void initLang();
    label = getCurrentWindow().label;
    let disposed = false;
    const listeners: UnlistenFn[] = [];
    void invoke<string>("cmd_pin_file").then(path => { if (!disposed) src = convertFileSrc(path); }).catch(e => error = String(e));
    void Promise.all([
      listen<number>("pin-opacity", e => opacity = e.payload),
      listen("pin-recovered", () => through = false),
    ]).then(ls => { if (disposed) ls.forEach(f => f()); else listeners.push(...ls); });
    return () => { disposed = true; listeners.forEach(f => f()); };
  });
</script>

<svelte:window onpointermove={resizeMove} onpointerup={() => { resizing = false; dragOrigin = null; }} onpointercancel={() => { resizing = false; dragOrigin = null; }} />
<div class="pin">
  {#if src}
    <img src={src} alt={labels.image} draggable="false" style:opacity
      onload={(e) => { const image = e.currentTarget as HTMLImageElement; imageWidth = image.naturalWidth; imageHeight = image.naturalHeight; }}
      ondblclick={() => run("cmd_pin_edit")}
      onpointerdown={(e) => { if (e.button === 0) dragOrigin = { x: e.screenX, y: e.screenY }; }} />
  {/if}
  <div class="controls">
    <button title={labels.edit} onclick={() => run("cmd_pin_edit")}>{labels.edit}</button>
    <button title={labels.copy} onclick={copy}>{labels.copy}</button>
    <input aria-label={labels.opacity} title={labels.opacity} type="range" min="0.1" max="1" step="0.05" value={opacity} oninput={e => opacity = e.currentTarget.valueAsNumber} />
    <button title={labels.throughHelp} onclick={setThrough}>{labels.through}</button>
    <button title={labels.close} onclick={() => run("cmd_pin_close")}>×</button>
  </div>
  <button class="resize" aria-label={labels.resize} onpointerdown={resizeStart}>◢</button>
  {#if error}<div class="error">{error}</div>{/if}
</div>
<style>
  :global(html), :global(body) { margin:0; width:100%; height:100%; overflow:hidden; background:transparent; }
  .pin { position:relative; width:100vw; height:100vh; overflow:hidden; }
  img { width:100%; height:100%; object-fit:contain; user-select:none; }
  .controls { position:absolute; top:0; left:0; right:0; display:flex; flex-wrap:wrap; align-items:center; gap:4px; padding:4px; background:#161820e8; opacity:0; }
  .pin:hover .controls, .controls:focus-within { opacity:1; }
  button { cursor:pointer; color:white; background:#303343; border:0; border-radius:4px; padding:4px; }
  input { min-width:30px; width:65px; }
  .resize { position:absolute; bottom:0; right:0; cursor:nwse-resize; opacity:0; }
  .pin:hover .resize, .resize:focus { opacity:1; }
  .error { position:absolute; bottom:0; background:#831c1c; color:white; font:12px sans-serif; }
</style>
